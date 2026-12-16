use super::*;
use crate::reader::{Panel, Reader, Request};
use hanni_desktop::catalog::reading::Block;
use std::sync::atomic::Ordering;

fn contents(r: &Reader, p: Theme, width: f32) -> El {
    let mut body = col()
        .w((width - 32.).min(670.))
        .py(24.)
        .gap(5.)
        .child(heading("Contents", 26., p));
    for (i, section) in r.book.sections.iter().enumerate() {
        let start = section.start;
        let current = i == r.section();
        let caption = format!(
            "{}{} · Passage {}",
            if current { "Current: " } else { "" },
            section.title,
            start + 1
        );
        body = body.child(
            row()
                .w_full()
                .padding(12.)
                .center_y()
                .gap(12.)
                .key(format!("toc-{i}"))
                .focusable(true)
                .role("button")
                .label(caption)
                .press_on_return()
                .focus_ring(2., -2., p.focus)
                .radius(6.)
                .fill(if current { p.selected } else { p.paper })
                .hover(p.rail)
                .on_press(move |s: &mut State, tx: &mut Tx| s.jump(start, tx))
                .child(
                    text(section.title.clone())
                        .font(TextStyle::new(16., 500.))
                        .color(p.ink)
                        .grow(1.)
                        .min_w(0.)
                        .shrink()
                        .wrap_anywhere(),
                )
                .child(label((start + 1).to_string(), 14., p.soft)),
        );
    }
    col()
        .key("reading-contents")
        .grow(1.)
        .min_h(0.)
        .w_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(row().w_full().justify_center().child(body))
}

fn appearance(r: &Reader, p: Theme, width: f32) -> El {
    let pos = r.position();
    let mut body = col()
        .w((width - 32.).min(480.))
        .py(24.)
        .gap(12.)
        .child(heading("Reading settings", 26., p))
        .child(label("Text size", 14., p.soft))
        .child(
            row()
                .gap(12.)
                .center_y()
                .child(
                    action("font-smaller", "Smaller", p, |s, tx| {
                        s.appearance(|p| p.size = (p.size - 2).max(14), tx)
                    })
                    .border(1., p.line),
                )
                .child(label(pos.size.to_string(), 17., p.ink))
                .child(
                    action("font-larger", "Larger", p, |s, tx| {
                        s.appearance(|p| p.size = (p.size + 2).min(36), tx)
                    })
                    .border(1., p.line),
                ),
        )
        .child(label("Typeface", 14., p.soft));
    let mut fonts = row().gap(6.);
    for (name, sans) in [("Serif", false), ("Sans serif", true)] {
        fonts = fonts.child(
            action(name, name, p, move |s, tx| {
                s.appearance(|p| p.sans = sans, tx)
            })
            .fill(if pos.sans == sans { p.selected } else { p.pane })
            .description(if pos.sans == sans {
                "Selected"
            } else {
                "Typeface"
            }),
        );
    }
    body = body.child(fonts);
    for (title, items, selected) in [
        ("Margins", ["Narrow", "Medium", "Wide"], pos.margin),
        ("Theme", ["Paper", "Sepia", "Night"], pos.theme),
    ] {
        let mut options = row().gap(6.);
        for (i, name) in items.into_iter().enumerate() {
            let i = i as u8;
            options = options.child(
                action(name, name, p, move |s, tx| {
                    s.appearance(
                        |p| {
                            if title == "Theme" {
                                p.theme = i
                            } else {
                                p.margin = i
                            }
                        },
                        tx,
                    )
                })
                .fill(if i == selected { p.selected } else { p.pane })
                .description(if i == selected { "Selected" } else { title }),
            );
        }
        body = body.child(label(title, 14., p.soft)).child(options);
    }
    let sample = r.book.passages[pos.passage]
        .blocks
        .iter()
        .find_map(|block| match block {
            Block::Paragraph(v) => Some(v.as_str()),
            _ => None,
        })
        .unwrap_or("The next chapter begins here.");
    body = body
        .child(el().h(1.).fill(p.line))
        .child(
            text(sample.chars().take(105).collect::<String>())
                .font(typeface(r, false))
                .wrap_anywhere()
                .w_full()
                .color(p.ink),
        )
        .child(primary(
            "resume-reading",
            "Return to book",
            p,
            State::reading_back,
        ));
    col()
        .key("reading-style")
        .grow(1.)
        .min_h(0.)
        .w_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(row().w_full().justify_center().child(body))
}

fn typeface(r: &Reader, heading: bool) -> TextStyle {
    let pos = r.position();
    let size = f32::from(pos.size) * if heading { 1.35 } else { 1. };
    let family = if pos.sans {
        Family::Sans
    } else {
        Family::Named("Georgia, Liberation Serif, DejaVu Serif")
    };
    TextStyle::new(size, if heading { 600. } else { 400. })
        .lh(size * 1.52)
        .family(family)
}
fn passage(s: &State, r: &Reader, p: Theme, width: f32, height: f32) -> El {
    let pos = r.position();
    let page = &r.book.passages[pos.passage];
    let side = [14., 34., 62.][pos.margin as usize];
    let max = [850., 710., 570.][pos.margin as usize];
    let w = (width - 2. * side).min(max).max((width - 28.).min(230.));
    let mut body = col().w(w).py(22.).gap(f32::from(pos.size) * 0.68);
    let mut speech = Vec::new();
    for block in &page.blocks {
        match block {
            Block::Paragraph(v) | Block::Heading(v) => {
                speech.push(v.as_str());
                body = body.child(
                    text(v.clone())
                        .w_full()
                        .color(p.ink)
                        .wrap_anywhere()
                        .font(typeface(r, matches!(block, Block::Heading(_)))),
                );
            }
            Block::Image { alt, .. } => {
                let caption = if alt.is_empty() {
                    "Illustration"
                } else {
                    alt.as_str()
                };
                speech.push(caption);
                body = body.child(match &r.image {
                    Some(Some(pixels)) => el()
                        .size(w, (height - 178.).max(140.))
                        .pixels_fit(pixels, SurfaceFit::Fit)
                        .role("image")
                        .label(caption.to_owned()),
                    Some(None) => label(format!("Image unavailable · {caption}"), 16., p.soft),
                    None => label("Loading image…", 16., p.soft),
                });
            }
        }
    }
    let offset = r.offset.clone();
    let jobs = s.jobs.clone();
    let key = r.book.key.clone();
    let viewport = col()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .key(r.viewport())
        .focus_ring(1., -1., p.line)
        .focusable(true)
        .role("document")
        .label(r.location())
        .description(speech.join("\n"))
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .on_scroll_offset(move |at| {
            if !matches!(
                at.source,
                rune::ScrollSource::Direct | rune::ScrollSource::Momentum
            ) {
                return;
            }
            let y = at.offset[1].max(0.) as u32;
            let old = offset.swap(y, Ordering::Relaxed);
            if old / 48 != y / 48
                && let Some(jobs) = &jobs
            {
                let _ = jobs.send(Job::Read(Request::Save(
                    key.clone(),
                    hanni_desktop::catalog::reading::Position { offset: y, ..pos },
                )));
            }
        })
        .child(row().w_full().justify_center().child(body));
    let total = r.book.passages.len();
    let at = pos.passage + 1;
    let mut footer = row().h(54.).w_full().center_y().px(12.).gap(6.);
    if at > 1 {
        footer = footer.child(action("previous-page", "← Previous", p, |s, tx| {
            s.turn(-1, tx)
        }))
    }
    let location = if width >= 550. {
        format!(
            "{}    ·    {at} / {total}    ·    {:.1}%",
            r.book.sections[r.section()].title,
            at as f32 * 100. / total as f32
        )
    } else {
        format!("{at} / {total}")
    };
    footer = footer.child(
        row()
            .grow(1.)
            .min_w(0.)
            .shrink()
            .center()
            .child(label(location, 14., p.soft).min_w(0.).shrink()),
    );
    if at < total {
        footer = footer.child(action("next-page", "Next →", p, |s, tx| s.turn(1, tx)))
    } else {
        footer = footer.child(primary("finish-reading", "Done", p, State::reading_back))
    }
    col()
        .w_full()
        .grow(1.)
        .min_h(0.)
        .child(viewport)
        .child(
            row().w_full().h(3.).fill(p.line).child(
                el().w(width * at as f32 / total as f32)
                    .h(3.)
                    .fill(p.accent),
            ),
        )
        .child(footer)
}

pub(super) fn view(s: &State, r: &Reader, width: f32, height: f32) -> El {
    let mut p = palette(r.book.position.theme == 2);
    if r.book.position.theme == 1 {
        p.paper = Color::srgb(0xf6ead1);
        p.ink = Color::srgb(0x392f21);
        p.pane = Color::srgb(0xede0c5);
        p.line = Color::srgb(0xd7c6a7);
        p.soft = Color::srgb(0x67533b);
    }
    let mut bar = row()
        .w_full()
        .h(56.)
        .center_y()
        .px(10.)
        .gap(6.)
        .child(action(
            "reader-back",
            if r.panel == Panel::Text {
                "‹ Library"
            } else {
                "‹ Book"
            },
            p,
            State::reading_back,
        ));
    bar = bar.child(label(&r.title, 15., p.soft).grow(1.).shrink().min_w(0.));
    if r.panel == Panel::Text {
        bar = bar
            .child(action("reader-toc", "Contents", p, |s, tx| {
                s.reading_panel(Panel::Contents, tx)
            }))
            .child(
                button("reader-style", "Reading settings", p, |s, tx| {
                    s.reading_panel(Panel::Appearance, tx)
                })
                .child(heading("Aa", 20., p)),
            );
    }
    let mut root = col()
        .w_full()
        .h_full()
        .fill(p.paper)
        .child(bar)
        .child(el().h(1.).fill(p.line));
    if let Some(error) = r.error {
        root = root.child(label(error, 14., p.rust))
    }
    root.child(match r.panel {
        Panel::Contents => contents(r, p, width),
        Panel::Appearance => appearance(r, p, width),
        Panel::Text => passage(s, r, p, width, height),
    })
}
