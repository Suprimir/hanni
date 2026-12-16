//! A bounded RTF reader for text, formatting, tables and raster pictures.
//! Only display text is emitted; field instructions and objects are skipped.
use super::{Document, Result, escape};
use encoding_rs::{Encoding, WINDOWS_1252};

#[derive(Clone, Copy, PartialEq, Default)]
enum Destination {
    #[default]
    Body,
    Styles,
    Info,
    Title,
    Author,
    Picture,
    Skip,
}
#[derive(Clone, Copy)]
struct State {
    dest: Destination,
    encoding: &'static Encoding,
    style: Option<i32>,
    uc: usize,
    bold: bool,
    italic: bool,
    underline: bool,
    hidden: bool,
    in_table: bool,
    heading: i32,
}
impl Default for State {
    fn default() -> Self {
        Self {
            dest: Destination::Body,
            encoding: WINDOWS_1252,
            style: None,
            uc: 1,
            bold: false,
            italic: false,
            underline: false,
            hidden: false,
            in_table: false,
            heading: 0,
        }
    }
}

#[derive(Default)]
struct Reader {
    styles: std::collections::HashMap<i32, i32>,
    style_name: String,
    doc: Document,
    state: State,
    stack: Vec<State>,
    bytes: Vec<u8>,
    unicode: Vec<u16>,
    skip: usize,
    paragraph: String,
    heading: i32,
    row: String,
    cell: String,
    table: bool,
    picture: Vec<u8>,
    nibble: Option<u8>,
}
impl Reader {
    fn byte(&mut self, b: u8) -> Result<()> {
        if self.skip > 0 {
            self.skip -= 1;
            return Ok(());
        }
        match self.state.dest {
            Destination::Skip | Destination::Info => {}
            Destination::Picture => {
                if !b.is_ascii_whitespace() {
                    let digit = (b as char).to_digit(16).ok_or("picture hex")? as u8;
                    if let Some(high) = self.nibble.take() {
                        self.picture.push(high * 16 + digit)
                    } else {
                        self.nibble = Some(digit)
                    }
                }
            }
            _ => {
                if !self.unicode.is_empty() {
                    self.flush()
                }
                self.bytes.push(b);
            }
        }
        Ok(())
    }
    fn flush(&mut self) {
        if self.bytes.is_empty() && self.unicode.is_empty() {
            return;
        }
        let mut text = self
            .state
            .encoding
            .decode_without_bom_handling(&self.bytes)
            .0
            .into_owned();
        self.bytes.clear();
        text.push_str(&String::from_utf16_lossy(&self.unicode));
        self.unicode.clear();
        match self.state.dest {
            Destination::Styles => self.style_name.push_str(&text),
            Destination::Title => self.doc.title.push_str(&text),
            Destination::Author => self.doc.author.push_str(&text),
            Destination::Body if !self.state.hidden => {
                let mut span = escape(&text);
                for (enabled, tag) in [
                    (self.state.bold, "strong"),
                    (self.state.italic, "em"),
                    (self.state.underline, "u"),
                ] {
                    if enabled {
                        span = format!("<{tag}>{span}</{tag}>")
                    }
                }
                self.heading = self.heading.max(self.state.heading);
                self.paragraph.push_str(&span)
            }
            _ => {}
        }
    }
    fn end_paragraph(&mut self, in_cell: bool) {
        if self.paragraph.is_empty() {
            return;
        }
        let tag = match self.heading {
            1 => "h1",
            2 => "h2",
            3 => "h3",
            4 => "h4",
            5 => "h5",
            6 => "h6",
            _ => "p",
        };
        let html = format!("<{tag}>{}</{tag}>", self.paragraph);
        if in_cell {
            self.cell.push_str(&html)
        } else {
            self.close_table();
            self.doc.body.push_str(&html);
        }
        self.paragraph.clear();
        self.heading = 0;
    }
    fn close_table(&mut self) {
        if self.table {
            self.doc.body.push_str("</table>");
            self.table = false
        }
    }
    fn end_cell(&mut self) {
        self.end_paragraph(true);
        self.row.push_str(&format!("<td>{}</td>", self.cell));
        self.cell.clear();
    }
    fn end_row(&mut self) {
        if !self.cell.is_empty() || !self.paragraph.is_empty() {
            self.end_cell()
        }
        if !self.table {
            self.doc.body.push_str("<table>");
            self.table = true
        }
        self.doc.body.push_str(&format!("<tr>{}</tr>", self.row));
        self.row.clear();
    }
    fn control(&mut self, word: &str, arg: Option<i32>) -> Result<()> {
        use Destination::*;
        if word == "u" {
            if !self.bytes.is_empty() {
                self.flush()
            }
            self.unicode.push(arg.ok_or("Unicode escape")? as u16);
            self.skip = self.state.uc;
            return Ok(());
        }
        self.flush();
        if self.state.dest == Skip {
            return Ok(());
        }
        let yes = arg != Some(0);
        match word {
            "fonttbl" | "colortbl" | "listtable" | "listoverridetable" | "filetbl"
            | "generator" | "datastore" | "xmlnstbl" | "object" | "objdata" | "fldinst"
            | "footer" | "footerl" | "footerr" | "footerf" | "header" | "headerl" | "headerr"
            | "headerf" | "annotation" | "shp" | "themedata" | "nonshppict" | "pn" | "private"
            | "datafield" => self.state.dest = Skip,
            "stylesheet" => self.state.dest = Styles,
            "s" if self.state.dest == Styles => {
                self.state.style = arg;
                self.style_name.clear();
            }
            "outlinelevel" if self.state.dest == Styles => {
                self.state.heading = arg.filter(|n| (0..6).contains(n)).map_or(0, |n| n + 1)
            }
            "s" if self.state.dest == Body => {
                self.state.heading = arg
                    .and_then(|id| self.styles.get(&id).copied())
                    .unwrap_or_default()
            }
            "info" => self.state.dest = Info,
            "title" if self.state.dest == Info => self.state.dest = Title,
            "author" if self.state.dest == Info => self.state.dest = Author,
            "ansicpg" => {
                let cp = arg.ok_or("code page")?;
                self.state.encoding = if cp == 65001 {
                    encoding_rs::UTF_8
                } else {
                    Encoding::for_label(format!("windows-{cp}").as_bytes())
                        .or_else(|| Encoding::for_label(format!("cp{cp}").as_bytes()))
                        .ok_or("unsupported code page")?
                };
            }
            "uc" => self.state.uc = arg.unwrap_or(1).clamp(0, 32) as usize,
            _ if self.state.dest != Body => {}
            "pict" => {
                self.state.dest = Picture;
                self.picture.clear();
                self.nibble = None;
            }
            "b" => self.state.bold = yes,
            "i" => self.state.italic = yes,
            "v" => self.state.hidden = yes,
            "ul" => self.state.underline = yes,
            "ulnone" => self.state.underline = false,
            "plain" => {
                self.state.bold = false;
                self.state.italic = false;
                self.state.underline = false;
                self.state.hidden = false
            }
            "pard" => {
                self.state.heading = 0;
                self.state.in_table = false;
            }
            "outlinelevel" => {
                self.state.heading = arg.filter(|v| (0..6).contains(v)).map_or(0, |v| v + 1)
            }
            "par" | "page" | "sect" => self.end_paragraph(self.state.in_table),
            "line" => self.paragraph.push_str("<br/>"),
            "tab" => self.paragraph.push_str("&#160;&#160;&#160;"),
            "intbl" => self.state.in_table = yes,
            "cell" => self.end_cell(),
            "row" => {
                self.end_row();
                self.state.in_table = false
            }
            "emdash" => self.paragraph.push('—'),
            "endash" => self.paragraph.push('–'),
            "lquote" => self.paragraph.push('‘'),
            "rquote" => self.paragraph.push('’'),
            "ldblquote" => self.paragraph.push('“'),
            "rdblquote" => self.paragraph.push('”'),
            "bullet" => self.paragraph.push('•'),
            _ => {}
        }
        Ok(())
    }
    fn group_end(&mut self) -> Result<()> {
        self.flush();
        self.skip = 0;
        let outer = self.stack.pop().ok_or("extra closing brace")?;
        if self.state.dest == Destination::Styles
            && self.state.style != outer.style
            && let Some(id) = self.state.style
        {
            let level = self
                .style_name
                .trim()
                .trim_end_matches(';')
                .to_lowercase()
                .strip_prefix("heading")
                .and_then(|s| s.trim().parse::<i32>().ok())
                .filter(|n| (1..=6).contains(n))
                .unwrap_or(self.state.heading);
            if level > 0 {
                self.styles.insert(id, level);
            }
        }
        if self.state.dest == Destination::Picture
            && outer.dest != Destination::Picture
            && let Some(path) = self.doc.picture(std::mem::take(&mut self.picture))?
        {
            self.paragraph
                .push_str(&format!("<img src=\"{path}\" alt=\"\"/>"))
        }
        self.state = outer;
        Ok(())
    }
}

pub(super) fn parse(data: &[u8]) -> Result<Document> {
    if !data.starts_with(b"{\\rtf1") || data.get(6).is_some_and(u8::is_ascii_digit) {
        return Err("RTF header".into());
    }
    let mut r = Reader::default();
    let mut i = 0;
    while i < data.len() {
        if r.doc.body.len() + r.paragraph.len() + r.row.len() + r.cell.len() > 32 << 20
            || r.stack.len() > 128
        {
            return Err("RTF limit".into());
        }
        let b = data[i];
        i += 1;
        match b {
            b'{' => {
                r.flush();
                r.stack.push(r.state);
            }
            b'}' => {
                r.group_end()?;
                if r.stack.is_empty() {
                    if !data[i..].iter().all(|b| b.is_ascii_whitespace() || *b == 0) {
                        return Err("trailing content".into());
                    }
                    break;
                }
            }
            b'\n' | b'\r' => {}
            b'\\' => {
                let c = *data.get(i).ok_or("escape")?;
                i += 1;
                match c {
                    b'\\' | b'{' | b'}' => r.byte(c)?,
                    b'\'' => {
                        let hex = std::str::from_utf8(data.get(i..i + 2).ok_or("byte escape")?)?;
                        r.byte(u8::from_str_radix(hex, 16)?)?;
                        i += 2;
                    }
                    b'*' => {
                        r.flush();
                        // Word wraps the preferred picture in an ignorable group.
                        if !data[i..].starts_with(br"\shppict") {
                            r.state.dest = Destination::Skip;
                        }
                    }
                    b'~' => r.byte(b' ')?,
                    b'_' => r.byte(b'-')?,
                    _ if c.is_ascii_alphabetic() => {
                        let start = i - 1;
                        while data.get(i).is_some_and(u8::is_ascii_alphabetic) {
                            i += 1
                        }
                        let word = std::str::from_utf8(&data[start..i])?;
                        let start = i;
                        if data.get(i) == Some(&b'-') {
                            i += 1
                        }
                        while data.get(i).is_some_and(u8::is_ascii_digit) {
                            i += 1
                        }
                        let arg = if i > start {
                            Some(std::str::from_utf8(&data[start..i])?.parse::<i32>()?)
                        } else {
                            None
                        };
                        if data.get(i) == Some(&b' ') {
                            i += 1
                        }
                        if word == "bin" {
                            let len = usize::try_from(arg.ok_or("binary length")?)?;
                            let bytes = data.get(i..i + len).ok_or("binary data")?;
                            if r.state.dest == Destination::Picture {
                                r.picture.extend(bytes)
                            }
                            i += len;
                        } else {
                            r.control(word, arg)?
                        }
                    }
                    _ => {}
                }
            }
            _ => r.byte(b)?,
        }
    }
    if !r.stack.is_empty() {
        return Err("unclosed group".into());
    }
    if !r.row.is_empty() || !r.cell.is_empty() {
        r.end_row()
    }
    r.end_paragraph(false);
    r.close_table();
    Ok(r.doc)
}
