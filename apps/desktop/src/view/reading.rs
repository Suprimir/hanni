use super::*;
use crate::reader::{Panel, Reader, Request};
use hanni_desktop::catalog::reading::{AUTO_THEME, Block, page_theme};
use std::sync::atomic::Ordering;

/// Narrower windows show a panel instead of the page.
const SIDE_FROM: f32 = 900.;

fn contents(r: &Reader, p: Theme, width: f32) -> El {
    if let Some(l) = &r.layout
        && l.fixed
    {
        return super::fixed::contents(l, p, width);
    }
    let mut body = col()
        .w((width - 32.).min(670.))
        .py(24.)
        .gap(5.)
        .child(heading("Contents", 26., p));
    let sections: Vec<_> = if let Some(l) = &r.layout {
        l.sections
            .iter()
            .enumerate()
            .map(|(i, s)| (i, &s.2, i == l.section()))
            .collect()
    } else {
        r.book
            .sections
            .iter()
            .enumerate()
            .map(|(i, s)| (s.start, &s.title, i == r.section()))
            .collect()
    };
    for (i, (start, title, current)) in sections.into_iter().enumerate() {
        let caption = format!(
            "{}{} · {}",
            if current { "Current: " } else { "" },
            title,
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
                    text(title.clone())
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

fn page_palette(theme: u8, app_dark: bool) -> Theme {
    let theme = page_theme(theme, app_dark);
    let mut page = palette(theme == 2);
    if theme == 1 {
        page.paper = Color::srgb(0xf6ead1);
        page.ink = Color::srgb(0x392f21);
        page.soft = Color::srgb(0x67533b);
    }
    page
}

fn page_themes(selected: Option<u8>, p: Theme) -> El {
    let mut group = row().gap(5.).center_y();
    for (value, id, name) in [
        (AUTO_THEME, "auto", "Auto"),
        (0, "light", "Paper"),
        (1, "warm", "Sepia"),
        (2, "dark", "Night"),
    ] {
        let active = selected == Some(value);
        group = group.child(
            action(id, name, p, move |s, tx| {
                if let Some(l) = s.layout_mut() {
                    l.set(7, value.into());
                    tx.announce(format!("Page theme: {name}"), rune::LiveRegion::Polite);
                    tx.instant();
                } else {
                    s.appearance(|pos| pos.theme = value, tx);
                }
            })
            .fill(if active { p.selected } else { p.pane })
            .border(1., if active { p.accent } else { p.line })
            .description(if active { "Selected" } else { "Page theme" }),
        );
    }
    col()
        .gap(5.)
        .child(label("Page theme", 14., p.soft))
        .child(group)
        .child(label(
            if selected.is_none() {
                "Choose a theme to switch from Publisher to Personal."
            } else {
                "Auto follows Hanni’s appearance."
            },
            13.,
            p.soft,
        ))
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
    let mut margins = row().gap(6.);
    for (i, name) in ["Narrow", "Medium", "Wide"].into_iter().enumerate() {
        let active = i == pos.margin as usize;
        margins = margins.child(
            action(name, name, p, move |s, tx| {
                s.appearance(|pos| pos.margin = i as u8, tx)
            })
            .fill(if active { p.selected } else { p.pane })
            .description(if active { "Selected" } else { "Margins" }),
        );
    }
    body = body
        .child(fonts)
        .child(label("Margins", 14., p.soft))
        .child(margins)
        .child(page_themes(Some(pos.theme), p));
    let preview = page_palette(pos.theme, p.dark);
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
                .color(preview.ink)
                .fill(preview.paper)
                .padding(10.),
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
    let colors = page_palette(pos.theme, p.dark);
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
                        .color(colors.ink)
                        .wrap_anywhere()
                        .selectable(true)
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
                    Some(None) => label(format!("Image unavailable · {caption}"), 16., colors.soft),
                    None => label("Loading image…", 16., colors.soft),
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
        .fill(colors.paper)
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

pub(super) fn opening(p: Theme, reader: Option<El>) -> El {
    // Let the real viewport request its first frame, including the space
    // needed for the toolbar and footer, without exposing provisional controls.
    let message = col()
        .key("reader-opening")
        .absolute(0., 0.)
        .w_full()
        .h_full()
        .fill(p.paper)
        .center()
        .child(heading("Opening book…", 24., p));
    col()
        .w_full()
        .h_full()
        .children(reader.map(|view| view.inert().a11y_hidden()))
        .child(message)
}

/// A real read-only field gives assistive technology text ranges, a caret and
/// selection. Keep the existing renderer's viewport while reading its text.
fn page_text(l: &crate::publisher::Layout, p: Theme, width: f32) -> El {
    let (previous, next) = l.around();
    let mut controls = row()
        .w_full()
        .h(52.)
        .px(10.)
        .gap(6.)
        .center_y()
        .child(
            action("close-page-text", "Back", p, State::toggle_page_text)
                .help("Return to the page · Escape or F7"),
        )
        .child(
            label(l.page_label(), 14., p.soft)
                .min_w(0.)
                .grow(1.)
                .shrink(),
        );
    if previous {
        controls = controls.child(
            action("text-previous", "Previous", p, |s, tx| s.turn(-1, tx))
                .help("Previous page · Shift+F8"),
        );
    }
    if next {
        controls = controls
            .child(action("text-next", "Next", p, |s, tx| s.turn(1, tx)).help("Next page · F8"));
    }
    let name = format!("Page text · {}", l.page_label());
    let body = if l.page_text.text.trim().is_empty() {
        label("No text is available on this page.", 18., p.ink)
            .key("page-text")
            .focusable(true)
            .focus_ring(2., 2., p.focus)
    } else {
        rune::text_input(&l.page_text, TextStyle::new(20., 400.))
            .key("page-text")
            .label(name)
            .help(
                "Read and select text. F8 for next page, Shift+F8 for previous, Escape to return.",
            )
            .read_only(true)
            // The default field handler would blur on Escape before the reader sees it.
            .on_key_preview(|s: &mut State, e, tx| {
                e.key == rune::Key::Escape && s.reading_key(&e.key, tx)
            })
            .wrap_anywhere()
            .color(p.ink)
            .focus_ring(2., 6., p.focus)
            .on_edit(|s: &mut State| &mut s.layout_mut().unwrap().page_text)
    };
    col()
        .w_full()
        .h_full()
        .fill(p.paper)
        .child(controls)
        .child(el().h(1.).fill(p.line))
        .child(
            col()
                .key("page-text-scroll")
                .grow(1.)
                .min_h(0.)
                .w_full()
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(
                    row()
                        .w_full()
                        .justify_center()
                        .py(22.)
                        .child(body.w((width - 48.).clamp(100., 760.))),
                ),
        )
}

pub(super) fn view(s: &State, r: &Reader, p: Theme, width: f32, height: f32) -> El {
    if let Some(l) = &r.layout
        && l.text_mode
    {
        return below_titlebar(s, p, page_text(l, p, width));
    }
    if let Some(l) = &r.layout
        && l.full
        && r.panel == Panel::Text
    {
        return col()
            .w_full()
            .h_full()
            .fill(p.paper)
            .child(rendered(l, p, width, false));
    }
    let side = r.layout.is_some() && width >= SIDE_FROM;
    r.side.set(side);
    let beside = side && r.panel != Panel::Text;
    let mut layer = Vec::new();
    let bar = row().w_full().h(56.).center_y().px(10.).gap(6.);
    let mut bar = titlebar(s, bar, 10.).child(action(
        "reader-back",
        if r.page_active() {
            "‹ Library"
        } else {
            "‹ Book"
        },
        p,
        |s, tx| {
            if s.reader
                .as_ref()
                .is_some_and(|r| r.panel != Panel::Text && r.page_active())
            {
                s.reading_panel(Panel::Text, tx)
            }
            s.reading_back(tx)
        },
    ));
    bar = bar.child(label(&r.title, 15., p.soft).grow(1.).shrink().min_w(0.));
    let mut header = col().w_full();
    if r.page_active() && r.files.len() > 1 {
        let options = r.files.iter().enumerate().map(|(i, file)| {
            let kind = if file.original {
                "Original".into()
            } else {
                format!("Copy {i}")
            };
            rune_kit::SelectOption::new(&file.id, file.format.to_uppercase())
                .detail(format!("{kind} · {}", super::studio::size(file.size)))
        });
        let picker = rune_kit::Select::options("reader-format", options)
            .label("Reading format")
            .help("Switch reading format")
            .current(Some(&r.selected))
            .menu_width(248.)
            .open_state(&s.format_picker, |s: &mut State| &mut s.format_picker)
            .on_choose(|s: &mut State, id, tx| s.switch_format(id, tx))
            .build(&kit(p), &mut layer);
        bar = bar.child(picker);
        if width < 600. && r.layout.is_some() {
            header = header.child(bar);
            bar = row().w_full().h(44.).center_y().justify_center().gap(6.);
        }
    }
    // While a note is being written, only its own buttons can leave it.
    if r.page_active() || r.layout.as_ref().is_none_or(|l| l.tools.draft.is_none()) {
        let picker = r.page_active() && r.files.len() > 1;
        let available = width - if picker { 100. } else { 0. };
        bar = super::reader_bar::tools(bar, r, p, available);
    }
    let mut root = col()
        .w_full()
        .h_full()
        .fill(p.paper)
        .child(header.child(bar))
        .child(el().h(1.).fill(p.line));
    if let Some(error) = r.error {
        root = root.child(label(error, 14., p.rust))
    }
    let room = if beside {
        (width * 0.32).clamp(380., 420.)
    } else {
        width
    };
    let page = || match &r.layout {
        Some(l) => rendered(
            l,
            p,
            width - if beside { room + 1. } else { 0. },
            r.writing(),
        ),
        None => passage(s, r, p, width, height),
    };
    let panel = match r.panel {
        Panel::Text => None,
        panel @ (Panel::Notebook
        | Panel::Note
        | Panel::Correct
        | Panel::Find
        | Panel::Dictionary) => Some(super::tools::view(
            r.layout.as_ref().unwrap(),
            p,
            room,
            panel,
        )),
        Panel::Contents => Some(contents(r, p, room)),
        Panel::Appearance => Some(match &r.layout {
            Some(l) => settings(l, p, room, side),
            None => appearance(r, p, room),
        }),
    };
    // The book takes its new width at once; only the panel slides, over the page.
    root.child(match panel {
        panel if side => row()
            .key("reader-row")
            .w_full()
            .grow(1.)
            .min_h(0.)
            // Until the panel arrives, its place still looks like the page. Always here,
            // behind the page, so it never has to appear.
            .children(r.layout.as_ref().map(|l| {
                col()
                    .key("reader-behind")
                    .absolute(0., 0.)
                    .w_full()
                    .h_full()
                    .child(el().w_full().grow(1.).fill(Color::srgb(l.backdrop)))
                    .child(el().h(53.))
            }))
            .child(
                col()
                    .key("reader-page")
                    .frame_motion(rune::Anim::INSTANT)
                    .grow(1.)
                    .min_w(0.)
                    .h_full()
                    .child(page()),
            )
            .children(panel.map(|panel| {
                col()
                    .key("reader-side")
                    .role("complementary")
                    .label("Reading panel")
                    .w(room + 1.)
                    .h_full()
                    .fill(p.paper)
                    .transition(rune::Transition::move_edge(rune::Edge::Trailing).fade_last(0.01))
                    .child(panel)
                    .child(el().absolute(0., 0.).w(1.).h_full().fill(p.line))
                    .child(
                        button("close-panel", "Close panel", p, State::panel_escape)
                            .help("Close · Escape")
                            .absolute(room - 46., 10.)
                            .w(36.)
                            .px(0.)
                            .child(rune::icon(&rune_kit::glyphs::CLOSE, 16.).color(p.soft)),
                    )
            })),
        None => page(),
        Some(panel) => panel,
    })
    .children(layer)
}

fn settings(l: &crate::publisher::Layout, p: Theme, width: f32, side: bool) -> El {
    if l.fixed {
        return super::fixed::settings(l, p, width, side);
    }
    let mut body = col()
        .w((width - 28.).min(480.))
        .py(16.)
        .gap(9.)
        .child(heading("Reading settings", 24., p));
    for (index, title, options) in [
        (
            2,
            "Book design",
            &[("custom", "Personal"), ("original", "Publisher")][..],
        ),
        (
            3,
            "Navigation",
            &[("scroll", "Continuous"), ("pages", "Pages")],
        ),
        (5, "Typeface", &[("serif", "Serif"), ("sans", "Sans serif")]),
        (
            6,
            "Margins",
            &[("tight", "Narrow"), ("normal", "Medium"), ("wide", "Wide")],
        ),
        (
            8,
            "Line height",
            &[
                ("compact", "Compact"),
                ("regular", "Regular"),
                ("open-lines", "Open"),
            ],
        ),
        (
            9,
            "Letter spacing",
            &[
                ("default", "Default"),
                ("loose", "Loose"),
                ("extra", "Extra"),
            ],
        ),
    ] {
        if index == 5 {
            body = body
                .child(el().h(1.).fill(p.line))
                .child(label("Text changes select Personal.", 14., p.soft))
                .child(
                    row()
                        .gap(14.)
                        .center_y()
                        .child(
                            action("font-smaller", "Smaller", p, |s, _| {
                                if let Some(l) = s.layout_mut() {
                                    l.set(4, (l.pos[4] - 2).max(14))
                                }
                            })
                            .border(1., p.line),
                        )
                        .child(label(format!("{} px", l.pos[4]), 16., p.ink))
                        .child(
                            action("font-larger", "Larger", p, |s, _| {
                                if let Some(l) = s.layout_mut() {
                                    l.set(4, (l.pos[4] + 2).min(36))
                                }
                            })
                            .border(1., p.line),
                        ),
                );
        }
        if index == 8 {
            body = body.child(page_themes((l.pos[2] == 0).then_some(l.pos[7] as u8), p));
        }
        let mut group = row().gap(5.).center_y();
        for (value, &(id, name)) in options.iter().enumerate() {
            let selected = l.pos[index] == value as i32;
            group = group.child(
                action(id, name, p, move |s, tx| {
                    if let Some(l) = s.layout_mut() {
                        l.set(index, value as i32);
                    }
                    tx.announce(format!("{title}: {name}"), rune::LiveRegion::Polite);
                    tx.instant();
                })
                .fill(if selected { p.selected } else { p.pane })
                .border(1., if selected { p.accent } else { p.line })
                .description(if selected { "Selected" } else { title }),
            );
        }
        if width >= 470. {
            body = body.child(
                row()
                    .center_y()
                    .w_full()
                    .child(label(title, 14., p.soft).w(132.))
                    .child(group),
            );
        } else {
            body = body.child(label(title, 14., p.soft)).child(group)
        }
    }
    body = body.children(
        (!side).then(|| primary("resume-reading", "Return to book", p, State::reading_back)),
    );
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

pub(super) fn recognize_label(l: &crate::publisher::Layout) -> &'static str {
    if l.lettering.job.is_some() {
        "Cancel"
    } else if l.lettering.recognized {
        "Read text again"
    } else {
        "Recognize text"
    }
}

fn rendered(l: &crate::publisher::Layout, p: Theme, width: f32, writing: bool) -> El {
    let mut surface = col()
        .key("book-page")
        .frame_motion(rune::Anim::INSTANT)
        .grow(1.)
        .min_h(0.)
        .w_full()
        .focusable(true)
        .role("document")
        .no_focus_ring()
        .label(l.page_label())
        .description(l.text.clone())
        // A palette change needs a new layout report even at the same window size.
        .child(
            el().key(if p.dark { "page-dark" } else { "page-light" })
                .absolute(0., 0.)
                .w_full()
                .h_full()
                .on_layout_tx(move |s: &mut State, rect, _| {
                    if let Some(l) = s.layout_mut() {
                        l.resize(rect[2], rect[3], p.dark);
                    }
                }),
        )
        .on_wheel(|s: &mut State, e, _| {
            if let Some(l) = s.layout_mut() {
                l.advance(-e.dy.round() as i32, true);
            }
            true
        })
        .on_pointer_move_local(move |s: &mut State, e, tx| {
            if let Some(l) = s.layout_mut() {
                let edge = super::reader_bar::edge(e.x, e.w).filter(|_| !writing);
                if edge != l.edge {
                    l.edge = edge;
                    tx.animated();
                }
            }
            if let Some(l) = s.layout_mut()
                && !l.tools.dragging
                && !l.tools.popup
            {
                let hover = l.hit(e.x, e.y);
                let text = l.comic && l.lettering.at(e.x, e.y);
                let link = l.link_at(e.x, e.y).filter(|_| hover.is_none() && !writing);
                if hover != l.tools.hover || text != l.lettering.over_text || link != l.over_link {
                    l.over_link = link;
                    l.tools.hover = hover;
                    l.lettering.over_text = text;
                    tx.instant();
                }
            }
        })
        .on_hover_change(|s: &mut State, inside, tx| {
            if !inside && let Some(l) = s.layout_mut() {
                l.tools.hover = None;
                l.over_link = None;
                l.edge = None;
                tx.animated()
            }
        })
        .on_drag(move |s: &mut State, d, tx| {
            if writing {
                return;
            }
            let Some(l) = s.layout_mut() else { return };
            if l.comic {
                // Moving the mouse while reading must not mark the art. Text responds to
                // a plain drag; an area needs Ctrl (Command on macOS) from the start.
                let area = d.press_mods().cmd;
                if !area && !l.lettering.at(d.start_x, d.start_y) {
                    return;
                }
                l.tools.area = area;
            }
            let points = [d.start_x, d.start_y, d.x, d.y];
            if l.tools.popup && d.dx.hypot(d.dy) <= 5. {
                return;
            }
            if d.cancelled() || d.dx.hypot(d.dy) <= 5. {
                l.clear_selection();
            } else if matches!(d.phase, rune::Phase::Move) {
                l.preview_selection(points);
            } else if matches!(d.phase, rune::Phase::Up) {
                l.select(points);
            }
            tx.instant();
        })
        .on_secondary_press_local(move |s: &mut State, at, _| {
            if !writing
                && let Some(l) = s.layout_mut()
                && !l.comic
            {
                l.select([at.x, at.y, at.x, at.y])
            }
        })
        .on_press(move |s: &mut State, tx: &mut Tx| {
            if !writing
                && let Some(at) = tx.press_point()
                && let Some(l) = s.layout_mut()
            {
                if l.address.is_some() {
                    s.close_page_menu(tx);
                    return;
                }
                let text = l.comic && !tx.mods().cmd && l.lettering.at(at.x, at.y);
                let selected =
                    l.tools.preview.iter().any(|&[x, y, w, h]| {
                        at.x >= x && at.y >= y && at.x < x + w && at.y < y + h
                    });
                if l.tools.popup && (!text || selected) {
                    l.dismiss();
                    tx.focus("book-page", true);
                    tx.instant();
                } else if let Some(i) = l.hit(at.x, at.y) {
                    l.open_visible(i, tx)
                } else if let Some(i) = l.link_at(at.x, at.y) {
                    s.press_link(i, tx)
                } else if text {
                    l.tools.area = false;
                    l.select([at.x, at.y, at.x, at.y])
                } else if l.comic && tx.mods().cmd {
                    // A click that was meant to start an area does not turn the page.
                } else if l.full && (at.x - at.w / 2.).abs() < at.w * 0.10 {
                    s.full_reading(tx)
                } else {
                    l.click(at.x)
                }
            }
        });
    if let Some(frame) = &l.pixels {
        // Always at the size it was drawn for. The page has a new width one frame before
        // `size` knows, and filling it would shrink the picture for that frame.
        let [w, h] = l.frame.map(|v| v as f32);
        let leaf = if w == 0. {
            el().w_full().h_full()
        } else {
            el().absolute(0., 0.).size(w, h)
        };
        if l.frame != l.size || l.motion.is_some() {
            surface = surface.fill(Color::srgb(l.backdrop));
        }
        if let Some(motion) = &l.motion {
            surface = surface.child(motion.view().on_layout_tx(|s: &mut State, _, tx| {
                if let Some(m) = s.layout_mut().and_then(|l| l.motion.as_mut()) {
                    m.start(tx)
                }
            }));
        }
        if l.motion.as_ref().is_none_or(|m| m.settling()) {
            surface = surface.child(
                leaf.frame_motion(rune::Anim::INSTANT)
                    .key(format!("leaf-{}-{}", l.section(), l.page))
                    .pixels_fit(frame, SurfaceFit::Fit)
                    .transition(rune::Transition::opacity()),
            );
        }
    }
    // Draw above the opaque page pixels, including during page turns.
    surface = surface.child(el().absolute(0., 0.).w_full().h_full().focus_ring_for(
        "book-page",
        3.,
        -3.,
        p.focus,
    ));
    for (i, &[x, y, w, h]) in l.lettering.outlines.iter().enumerate() {
        surface = surface.child(
            el().key(format!("text-{i}"))
                .absolute(x - 4., y - 4.)
                .size(w + 8., h + 8.)
                .radius(4.)
                .border(2., Color::srgb(0x3789ef).alpha(0.75))
                .opacity(if l.lettering.outlines_due.is_some() {
                    1.
                } else {
                    0.
                })
                .opacity_motion(rune::Curve::tween(0.9, rune::Easing::Linear)),
        );
    }
    for (i, [x, y, w, h]) in l.tools.preview.iter().copied().enumerate() {
        surface = surface.child(
            el().key(format!("selection-{i}"))
                .absolute(x, y)
                .size(w, h)
                .fill(if l.tools.popup && l.tools.editing.is_some() {
                    p.accent.alpha(0.10)
                } else {
                    Color::srgb(0x3789ef).alpha(0.40)
                }),
        );
    }
    if l.over_link.is_some() && !l.tools.popup && !l.tools.dragging {
        surface = surface.cursor(rune::Cursor::Pointer);
    }
    if l.lettering.over_text && !l.tools.popup {
        surface = surface.cursor(rune::Cursor::Text);
    }
    if let Some(i) = l.tools.hover
        && !l.tools.dragging
        && let Some(shown) = l.tools.visible.get(i)
    {
        surface = surface.cursor(rune::Cursor::Pointer);
        for &[x, y, w, h] in &shown.boxes {
            surface = surface
                .child(
                    el().absolute(x, y)
                        .size(w, h)
                        .fill(Color::srgb(0x123d41).alpha(0.12)),
                )
                .child(el().absolute(x, y + h - 2.).size(w, 2.).fill(p.accent));
        }
    }
    if !writing {
        surface = surface
            .children(super::links::marks(l, p))
            .children(super::links::destination(l, p))
            .children(super::reader_bar::arrow(l, p));
    }
    surface = surface.children(super::reader_bar::hint(l, p));
    if l.tools.popup {
        surface = surface.child(super::tools::popup(l, p));
    }
    if let Some(address) = &l.address {
        surface = surface.child(super::links::question(l, address, p));
    }
    let surface = col()
        .key("page-layers")
        .frame_motion(rune::Anim::INSTANT)
        .grow(1.)
        .min_h(0.)
        .w_full()
        .children(super::links::targets(l).filter(|_| !writing))
        .child(surface);
    if l.full {
        return surface;
    }
    let mut footer = row().w_full().h(50.).px(12.).center_y().gap(6.);
    // Next still goes page by page in a PDF that fits the width.
    let vertical = (l.comic || !l.fixed) && l.pos[3] == 0;
    let (has_previous, more) = l.around();
    let at_end = !more;
    if l.rtl() && !vertical && !at_end {
        footer = footer.child(action("next-page", "← Next", p, |s, tx| s.turn(1, tx)))
    }
    if has_previous && (!l.rtl() || vertical) {
        footer = footer.child(action(
            "previous-page",
            if vertical {
                "↑ Previous"
            } else {
                "← Previous"
            },
            p,
            |s, tx| s.turn(-1, tx),
        ));
    }
    let caption = if !l.lettering.message.is_empty() {
        l.lettering.message.clone()
    } else if let Some(volume) = &l.lettering.volume {
        format!(
            "{} · Reading text {}/{}",
            l.page_label(),
            volume.done,
            l.sections.len()
        )
    } else if l.fixed {
        l.page_label()
    } else if width > 540. {
        format!(
            "{}    ·    {} / {}    ·    {:.1}%",
            l.sections[l.section()].2,
            l.page,
            l.count,
            l.progress() * 100.
        )
    } else {
        format!("{} / {}", l.page, l.count)
    };
    if width > 670. {
        footer = footer.child(super::reader_bar::modes(l, p));
        if l.fixed && l.pos[4] > 100 {
            for (id, name, dx) in [
                ("pan-left", "Pan left", -160),
                ("pan-right", "Pan right", 160),
            ] {
                footer = footer.child(action(id, name, p, move |s, _| {
                    if let Some(l) = s.layout_mut() {
                        l.request("pan", dx)
                    }
                }))
            }
        }
    }
    if OCR && l.comic && width > 560. {
        footer = footer.child(if l.lettering.setup {
            action("setup-ocr", "Set up OCR…", p, State::open_addons)
        } else {
            action(
                "recognize-text",
                recognize_label(l),
                p,
                State::recognize_text,
            )
            .help(crate::keys(
                "Select, copy, highlight and look up text · Ctrl R",
            ))
            .description("Select, copy, highlight and look up text")
        });
    }
    footer = footer.child(
        row()
            .grow(1.)
            .min_w(0.)
            .shrink()
            .center()
            .child(label(caption, 14., p.soft).min_w(0.).shrink()),
    );
    if !l.comic && !writing && width >= 400. {
        footer = footer.child(
            action("show-page-text", "Page text", p, State::toggle_page_text)
                .help("Read, select and copy page text · F7"),
        );
    }
    if at_end {
        footer = footer.child(primary("finish-reading", "Done", p, State::reading_back));
    } else if !l.rtl() || vertical {
        footer = footer.child(action(
            "next-page",
            if vertical { "Next ↓" } else { "Next →" },
            p,
            |s, tx| s.turn(1, tx),
        ))
    }
    if l.rtl() && !vertical && has_previous {
        footer = footer.child(action("previous-page", "Previous →", p, |s, tx| {
            s.turn(-1, tx)
        }))
    }
    col()
        .frame_motion(rune::Anim::INSTANT)
        .grow(1.)
        .w_full()
        .min_h(0.)
        .child(surface)
        .child(super::reader_bar::progress(l, p, width, writing))
        .child(footer)
}
