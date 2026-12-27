use super::*;
use crate::publisher::Layout;
use hanni_desktop::catalog::fixed::Heading;
use rune::GrowthSpec;

fn zoom(l: &mut Layout, by: i32) {
    l.set(4, l.width_percent + by)
}
pub(super) fn controls(l: &Layout, p: Theme) -> El {
    let mode = if l.spread() {
        "Double".into()
    } else if l.pos[3] == 1 {
        "Fit page".to_string()
    } else {
        format!("{}%", l.pos[4])
    };
    row()
        .gap(6.)
        .center_y()
        .child(
            button("pdf-minus", "Zoom out", p, |s, _| {
                if let Some(l) = s.layout_mut() {
                    zoom(l, -25)
                }
            })
            .help(crate::keys("Zoom out · Ctrl −"))
            .child(label("−", 20., p.ink)),
        )
        .child(label(mode, 14., p.ink))
        .child(
            button("pdf-plus", "Zoom in", p, |s, _| {
                if let Some(l) = s.layout_mut() {
                    zoom(l, 25)
                }
            })
            .help(crate::keys("Zoom in · Ctrl +"))
            .child(label("+", 20., p.ink)),
        )
}
pub(super) fn settings(l: &Layout, p: Theme, width: f32, side: bool) -> El {
    let mut list = col()
        .w((width - 32.).min(480.))
        .gap(14.)
        .py(24.)
        .child(heading(
            if l.comic { "Comic view" } else { "PDF view" },
            24.,
            p,
        ))
        // Beside the page, the toolbar already shows them.
        .children((!side).then(|| controls(l, p)));
    if l.comic {
        list = list.child(label("Reading direction", 15., p.soft));
        for (key, name, rtl) in [
            ("left-first", "Left to right", 0),
            ("right-first", "Right to left · Manga", 1),
        ] {
            list = list.child(
                action(key, name, p, move |s, tx| {
                    if let Some(l) = s.layout_mut() {
                        l.set(6, rtl)
                    }
                    tx.announce(name, rune::LiveRegion::Polite);
                })
                .description(if l.pos[6] == rtl {
                    "Selected"
                } else {
                    "Choose reading direction"
                })
                .fill(if l.pos[6] == rtl { p.selected } else { p.pane }),
            );
        }
        list = list.child(label("Page layout", 15., p.soft));
    }
    for (key, name, mode) in [
        (
            "fit-page",
            if l.comic { "Single page" } else { "Fit page" },
            1,
        ),
        ("spread", "Double page · Cover alone", 2),
        (
            "fit-width",
            if l.comic {
                "Continuous · Webtoon"
            } else {
                "Fit width · Continuous scroll"
            },
            0,
        ),
    ] {
        if mode == 2 && !l.comic {
            continue;
        }
        let selected = if l.spread() {
            mode == 2
        } else {
            l.pos[3] == mode
        };
        list = list.child(
            action(key, name, p, move |s, tx| {
                if let Some(l) = s.layout_mut() {
                    if l.comic && mode != 0 {
                        l.comic_pages(mode == 2)
                    } else {
                        l.set(3, mode)
                    }
                }
                if s.reader.as_ref().is_some_and(|r| r.side.get()) {
                    tx.instant();
                } else {
                    s.reading_panel(crate::reader::Panel::Text, tx);
                }
            })
            .description(if selected {
                "Selected"
            } else {
                "Choose page layout"
            })
            .fill(if selected { p.selected } else { p.pane }),
        );
    }
    let help = if l.comic {
        crate::keys(
            "Ctrl+D switches single and double pages. Ctrl+P toggles continuous scrolling. Use Ctrl + / − to zoom and arrow keys to pan. Page Down always moves forward.",
        )
    } else {
        crate::keys(
            "Ctrl + / − adjusts zoom relative to page width. Use the arrow keys to pan and Page Up / Down to change pages. Ctrl+0 fits the whole page.",
        )
    };
    list = list
        .child(text(help).wrap_anywhere().w_full().color(p.soft))
        .children(
            (!side).then(|| primary("resume-reading", "Return to book", p, State::reading_back)),
        );
    col()
        .grow(1.)
        .min_h(0.)
        .w_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(row().w_full().justify_center().child(list))
}
/// The pages, and the contents too if the document has them.
pub(super) fn contents(l: &Layout, p: Theme, width: f32) -> El {
    if l.headings.is_empty() {
        return pages(l, p, width);
    }
    let mut views = row().w((width - 32.).min(670.)).gap(6.).pt(12.).pb(8.);
    for (key, name, pages) in [
        ("show-contents", "Contents", false),
        ("show-pages", "Pages", true),
    ] {
        let selected = l.show_pages == pages;
        views = views.child(
            action(key, name, p, move |s, tx| s.show_pages(pages, tx))
                .description(if selected { "Selected" } else { "" })
                .fill(if selected { p.selected } else { p.pane }),
        );
    }
    col()
        .grow(1.)
        .min_h(0.)
        .w_full()
        .child(row().w_full().justify_center().child(views))
        .child(if l.show_pages {
            pages(l, p, width)
        } else {
            headings(l, p, width)
        })
}
fn headings(l: &Layout, p: Theme, width: f32) -> El {
    let current = l.heading();
    let list = col()
        .key("headings")
        .w((width - 32.).min(670.))
        .growth(GrowthSpec::default())
        .virtual_rows(
            l.headings.len(),
            40.,
            |_: &State, i| format!("heading-{i}").into(),
            move |s: &State, i| {
                let layout = s.reader.as_ref().and_then(|r| r.layout.as_ref());
                match layout.and_then(|l| l.headings.get(i)) {
                    Some(heading) => line(heading, i, current == Some(i), p),
                    None => el(),
                }
            },
        );
    col()
        .key("reading-contents")
        .on_escape(State::panel_escape)
        .grow(1.)
        .min_h(0.)
        .w_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(row().w_full().justify_center().pb(24.).child(list))
}
fn line(heading: &Heading, index: usize, current: bool, p: Theme) -> El {
    let title = text(heading.title.clone())
        .font(TextStyle::new(
            if heading.level == 0 { 16. } else { 15. },
            500.,
        ))
        .color(if heading.place.is_some() {
            p.ink
        } else {
            p.soft
        })
        .grow(1.)
        .min_w(0.)
        .shrink()
        .wrap_anywhere();
    let line = row()
        .w_full()
        .px(12.)
        .py(9.)
        .center_y()
        .gap(12.)
        .child(el().w(heading.level.min(6) as f32 * 16.))
        .child(title);
    // Some only group the ones below.
    let Some((page, ..)) = heading.place else {
        return line;
    };
    line.role("button")
        .label(format!(
            "{}{} · Page {}",
            if current { "Current: " } else { "" },
            heading.title,
            page + 1
        ))
        .focusable(true)
        .press_on_return()
        .focus_ring(2., -2., p.focus)
        .radius(6.)
        .fill(if current { p.selected } else { p.paper })
        .hover(if current { p.selected } else { p.rail })
        .on_press(move |s: &mut State, tx: &mut Tx| s.go_heading(index, tx))
        .child(label((page + 1).to_string(), 14., p.soft))
}
fn pages(l: &Layout, p: Theme, width: f32) -> El {
    let first = l.thumb_start;
    let end = (first + 6).min(l.sections.len());
    let mut bar = row().gap(6.).center_y();
    if first > 0 {
        bar = bar.child(action("earlier-pages", "‹ Earlier", p, move |s, tx| {
            s.fixed_pages(first.saturating_sub(6), tx)
        }))
    }
    bar = bar.child(label(
        format!("{}–{} of {}", first + 1, end, l.sections.len()),
        15.,
        p.ink,
    ));
    if end < l.sections.len() {
        bar = bar.child(action("later-pages", "Later ›", p, move |s, tx| {
            s.fixed_pages(end, tx)
        }))
    }
    let input = TextInput::new(&l.page_number)
        .label("Go to page")
        .placeholder("Page number")
        .width(Some(150.))
        .on_edit(|s: &mut State| &mut s.layout_mut().unwrap().page_number)
        .on_submit(State::fixed_jump)
        .build(&Kit::neutral(false))
        .key("page-number");
    let mut body = col()
        .gap(14.)
        .py(18.)
        .child(heading("Pages", 24., p))
        .child(row().center_y().gap(8.).child(input).child(primary(
            "go-page",
            "Go",
            p,
            State::fixed_jump,
        )))
        .child(bar);
    let cols = if width >= 580. {
        3
    } else if width >= 380. {
        2
    } else {
        1
    };
    for start in (first..end).step_by(cols) {
        let mut band = row().gap(10.);
        for n in start..(start + cols).min(end) {
            let name = format!("Page {}", n + 1);
            let mut card = col()
                .key(format!("toc-{n}"))
                .role("button")
                .focusable(true)
                .press_on_return()
                .label(name.clone())
                .focus_ring(2., -2., p.focus)
                .w(166.)
                .h(226.)
                .gap(6.)
                .center()
                .radius(8.)
                .fill(p.pane)
                .hover(p.selected)
                .border(
                    if (l.section()..=l.last_displayed()).contains(&n) {
                        2.
                    } else {
                        1.
                    },
                    if (l.section()..=l.last_displayed()).contains(&n) {
                        p.accent
                    } else {
                        p.line
                    },
                )
                .on_press(move |s: &mut State, tx: &mut Tx| s.jump(n, tx));
            if let Some(img) = l.thumbs.get(n - first) {
                card = card.child(el().size(144., 182.).pixels_fit(img, SurfaceFit::Fit));
            }
            band = band.child(card.child(label(name, 15., p.ink)));
        }
        body = body.child(band);
    }
    col()
        .key("reading-contents")
        .on_escape(State::panel_escape)
        .grow(1.)
        .min_h(0.)
        .w_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(row().w_full().justify_center().child(body))
}
