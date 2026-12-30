//! Links in the reader. One to the web opens only after the reader sees its address.
use crate::{State, publisher::Layout};
use rune::{LiveRegion, Tx};

pub const ADDRESS_ERROR: &str = "Could not open that address.";

#[derive(Debug, serde::Deserialize)]
pub struct Link {
    /// One for each line, in pixels of the frame: left, top, width and height.
    pub boxes: Vec<[f32; 4]>,
    /// The words of the page that it covers.
    pub text: String,
    pub target: Target,
}

#[derive(Debug, serde::Deserialize)]
#[serde(untagged)]
pub enum Target {
    /// A page and a point in fractions of it.
    Place(usize, f32, f32),
    Chapter {
        chapter: String,
        part: String,
    },
    Address(String),
}

impl Link {
    pub fn hint(&self) -> String {
        match &self.target {
            Target::Place(page, ..) => format!("Page {}", page + 1),
            Target::Chapter { chapter, part } => {
                if part.is_empty() {
                    chapter.clone()
                } else {
                    format!("{chapter}#{part}")
                }
            }
            Target::Address(address) => short(&Address::new(address).url),
        }
    }
}

/// The address that the reader is asked about.
#[derive(Debug, PartialEq)]
pub struct Address {
    /// Letters outside ASCII are encoded: some look like others, or change the order of the rest.
    pub url: String,
    /// The site or the person that it really goes to.
    pub to: String,
    pub mail: bool,
    /// Where the link is, to show the question away from it.
    pub y: f32,
}

impl Address {
    pub fn new(address: &str) -> Self {
        let mut url = String::new();
        for c in address.chars() {
            if c.is_ascii() {
                url.push(c)
            } else {
                for byte in c.encode_utf8(&mut [0; 4]).bytes() {
                    url.push_str(&format!("%{byte:02X}"))
                }
            }
        }
        let (scheme, rest) = url.split_once(':').unwrap_or_default();
        let mail = scheme.eq_ignore_ascii_case("mailto");
        let to = if mail {
            rest.split('?').next().unwrap_or_default()
        } else {
            // As browsers read it: a backslash is a slash, and what comes before @ is not the site.
            let rest = rest.trim_start_matches(['/', '\\']);
            let site = rest.split(['/', '\\', '?', '#']).next().unwrap_or_default();
            site.rsplit('@').next().unwrap_or_default()
        };
        Self {
            to: short(to),
            url,
            mail,
            y: 0.,
        }
    }
}

/// A long address without its middle.
pub fn short(address: &str) -> String {
    const PART: usize = 140;
    // Every address is ASCII by now.
    if address.len() <= 2 * PART + 5 {
        return address.into();
    }
    format!(
        "{} … {}",
        &address[..PART],
        &address[address.len() - PART..]
    )
}

impl Layout {
    pub fn link_at(&self, x: f32, y: f32) -> Option<usize> {
        let inside = |b: &[f32; 4]| x >= b[0] && y >= b[1] && x < b[0] + b[2] && y < b[1] + b[3];
        // If two are in the same place, the last one is on top.
        let mut links = self.page_links.iter();
        links.rposition(|link| link.boxes.iter().any(inside))
    }
    /// Go to a point of a page of a PDF. Back returns from it.
    pub fn go_to(&mut self, page: usize, x: f32, y: f32) {
        self.history.push([self.pos[0], self.pos[1], self.shift]);
        self.tools.flash = None;
        self.chosen = None;
        self.pos[0] = page as i32;
        self.pos[1] = 1_000_000_000;
        self.target = Some([x, y, 0., 0.]);
        self.request("layout", 0);
    }
}

impl State {
    pub fn press_link(&mut self, index: usize, tx: &mut Tx) {
        if self.reader.as_ref().is_none_or(|r| r.writing()) {
            return;
        }
        let Some(l) = self.layout_mut() else { return };
        l.dismiss();
        let Some(link) = l.page_links.get(index) else {
            return;
        };
        match link.target {
            Target::Place(page, x, y) if page < l.sections.len() => {
                l.go_to(page, x, y);
                tx.focus("book-page", true);
            }
            Target::Place(..) => {}
            Target::Chapter {
                ref chapter,
                ref part,
            } => {
                if let Some(index) = l.sections.iter().position(|s| s.0 == *chapter) {
                    l.follow_chapter(index, part.clone());
                    tx.focus("book-page", true);
                }
            }
            Target::Address(ref address) => {
                let mut address = Address::new(address);
                address.y = link.boxes.first().map_or(0., |b| b[1]);
                l.address = Some(address);
                tx.focus("open-address", true);
            }
        }
        tx.instant();
    }
    /// Close what is open over the page.
    pub fn close_page_menu(&mut self, tx: &mut Tx) {
        if let Some(l) = self.layout_mut() {
            l.dismiss();
        }
        tx.focus("book-page", true);
        tx.instant();
    }
    pub fn open_address(&mut self, tx: &mut Tx) {
        let Some(address) = self.layout_mut().and_then(|l| l.address.take()) else {
            return;
        };
        let opened = tx.open_url_then(&address.url, |s: &mut Self, result, tx| {
            if result.is_err() {
                s.address_failed(tx)
            }
        });
        if opened.is_err() {
            self.address_failed(tx)
        }
        tx.focus("book-page", true);
        tx.instant();
    }
    fn address_failed(&mut self, tx: &mut Tx) {
        if let Some(r) = &mut self.reader {
            r.error = Some(ADDRESS_ERROR);
        }
        tx.announce(ADDRESS_ERROR, LiveRegion::Assertive);
        tx.instant();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_question_names_the_site_that_a_browser_would_open() {
        for (address, to) in [
            ("https://example.org/a?b=https://other.org#c", "example.org"),
            ("HTTP://Example.org:8080", "Example.org:8080"),
            ("https://bank.com@evil.org/login", "evil.org"),
            ("https://bank.com:pass@evil.org", "evil.org"),
            ("https://evil.org\\@bank.com", "evil.org"),
            ("https:///evil.org/bank.com", "evil.org"),
            ("https://evil.org?@bank.com", "evil.org"),
            // A Cyrillic letter that looks like the first one of the alphabet.
            ("https://b\u{430}nk.com/", "b%D0%B0nk.com"),
            ("mailto:ana@example.org?subject=Hi", "ana@example.org"),
        ] {
            assert_eq!(Address::new(address).to, to, "{address}");
        }
        assert!(Address::new("MAILTO:ana@example.org").mail);
        // It is shown as it opens, even if it changes the direction of the text.
        assert_eq!(
            Address::new("https://a.org/\u{202e}gro").url,
            "https://a.org/%E2%80%AEgro"
        );
        let long = short(&Address::new(&format!("https://a.org/{}z", "é".repeat(900))).url);
        assert!(long.starts_with("https://a.org/") && long.ends_with('z') && long.len() < 300);
    }
}
