//! Toolbar and view switch of the reader.
use super::*;
use crate::{
    publisher::Layout,
    reader::{Panel, Reader},
};

macro_rules! line_icon {
    ($id:ident, $name:literal, $path:literal) => {
        static $id: rune::Icon = rune::Icon {
            name: concat!("hanni-reader-", $name),
            view: 24.,
            body: concat!(
                r#"<path fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" d=""#,
                $path,
                r#""/>"#
            ),
        };
    };
}
line_icon!(
    FIND,
    "find",
    "M10.5 4a6.5 6.5 0 1 0 0 13 6.5 6.5 0 1 0 0-13ZM15.5 15.5 20 20"
);
line_icon!(
    CONTENTS,
    "contents",
    "M9 6h11M9 12h11M9 18h11M4 6h.5M4 12h.5M4 18h.5"
);
line_icon!(
    PAGES,
    "pages",
    "M4 4h6v7H4ZM14 4h6v7h-6ZM4 15h6v5H4ZM14 15h6v5h-6Z"
);
line_icon!(BOOKMARK, "bookmark", "M6 4h12v16l-6-4-6 4Z");
static BOOKMARKED: rune::Icon = rune::Icon {
    name: "hanni-reader-bookmarked",
    view: 24.,
    body: r#"<path stroke="currentColor" stroke-width="1.8" stroke-linejoin="round" d="M6 4h12v16l-6-4-6 4Z"/>"#,
};
line_icon!(
    TOOLS,
    "tools",
    "M6 3h13v18H6ZM3.5 7.5H8M3.5 12H8M3.5 16.5H8M11.5 8h4M11.5 12h4"
);
line_icon!(
    VIEW,
    "view",
    "M4 7h8M18 7h2M4 17h2M12 17h8M15 4.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 1 0 0-5ZM9 14.5a2.5 2.5 0 1 0 0 5 2.5 2.5 0 1 0 0-5Z"
);
line_icon!(FULL, "full", "M4 9V4h5M15 4h5v5M20 15v5h-5M9 20H4v-5");
line_icon!(LEFT, "left", "M14.5 5.5 8 12l6.5 6.5");
line_icon!(RIGHT, "right", "M9.5 5.5 16 12l-6.5 6.5");
line_icon!(PAGE, "page", "M6 3h12v18H6Z");
line_icon!(
    SCROLL,
    "scroll",
    "M12 3v18M7.5 7.5 12 3l4.5 4.5M7.5 16.5 12 21l4.5-4.5"
);

struct Look {
    active: bool,
    named: bool,
}
fn tool(
    id: &'static str,
    icon: &'static rune::Icon,
    [name, help]: [&str; 2],
    look: Look,
    p: Theme,
    f: impl Fn(&mut State, &mut Tx) + 'static,
) -> El {
    let color = if look.active { p.accent } else { p.ink };
    let help = crate::keys(help);
    button(id, name, p, f)
        .help(help.clone())
        .gap(7.)
        .px(9.)
        .fill(if look.active { p.selected } else { p.paper })
        .description(if look.active { "Active".into() } else { help })
        .child(rune::icon(icon, 18.).color(color))
        .children(look.named.then(|| label(name, 14., color)))
}
/// Open a panel, or return to the book when it is already open.
fn toggle(panel: Panel) -> impl Fn(&mut State, &mut Tx) {
    move |s, tx| {
        let open = s.reader.as_ref().map(|r| r.panel);
        // The dictionary is one of the tools.
        if open == Some(panel) || (panel, open) == (Panel::Notebook, Some(Panel::Dictionary)) {
            s.reading_panel(Panel::Text, tx)
        } else {
            s.reading_panel(panel, tx)
        }
    }
}
/// The same places in the same order for every format. `available` is the bar width
/// without the format picker.
pub(super) fn tools(bar: El, r: &Reader, p: Theme, available: f32) -> El {
    let fixed = r.layout.as_ref().is_some_and(|l| l.fixed);
    let named = available > if fixed { 980. } else { 840. };
    let look = |panel| Look {
        active: r.panel == panel,
        named,
    };
    let mut bar = bar.gap(if available > 420. { 6. } else { 0. });
    if let Some(l) = &r.layout {
        if !l.history.is_empty() && r.page_active() {
            bar = bar.child(
                action("history", "Back", p, |s, _| {
                    if let Some(l) = s.layout_mut() {
                        l.back()
                    }
                })
                .help("Return to where you were · Backspace"),
            )
        }
        // Whatever comes and goes stays on the left, so the rest never moves.
        if l.fixed && r.page_active() && available > 620. {
            bar = bar.child(super::fixed::controls(l, p));
        }
        bar = bar.child(tool(
            "reader-search",
            &FIND,
            ["Find", "Find in book · Ctrl F"],
            look(Panel::Find),
            p,
            toggle(Panel::Find),
        ));
    }
    let headings = r.layout.as_ref().is_some_and(|l| !l.headings.is_empty());
    bar = bar.child(if fixed && !headings {
        tool(
            "reader-toc",
            &PAGES,
            ["Pages", "Page thumbnails · Ctrl T"],
            look(Panel::Contents),
            p,
            toggle(Panel::Contents),
        )
    } else {
        tool(
            "reader-toc",
            &CONTENTS,
            ["Contents", "Table of contents · Ctrl T"],
            look(Panel::Contents),
            p,
            toggle(Panel::Contents),
        )
    });
    if let Some(l) = &r.layout {
        let saved = l.bookmark().is_some();
        bar = bar.child(
            tool(
                "bookmark",
                if saved { &BOOKMARKED } else { &BOOKMARK },
                [
                    "Bookmark",
                    if saved {
                        "Remove bookmark · Ctrl B"
                    } else {
                        "Bookmark this page · Ctrl B"
                    },
                ],
                Look {
                    active: saved,
                    named,
                },
                p,
                State::bookmark,
            )
            .description(if saved { "Saved" } else { "Not saved" }),
        );
        bar = bar.child(tool(
            "reader-tools",
            &TOOLS,
            [
                "Tools",
                if l.comic {
                    "Notes, dictionary and text recognition · Ctrl L"
                } else {
                    "Notes, highlights and dictionary · Ctrl L"
                },
            ],
            Look {
                active: matches!(r.panel, Panel::Notebook | Panel::Dictionary),
                named,
            },
            p,
            toggle(Panel::Notebook),
        ));
    }
    let active = r.panel == Panel::Appearance;
    bar = bar.child(if fixed {
        tool(
            "reader-style",
            &VIEW,
            ["View", "Page layout and zoom · Ctrl J"],
            look(Panel::Appearance),
            p,
            toggle(Panel::Appearance),
        )
    } else {
        let color = if active { p.accent } else { p.ink };
        button("reader-style", "Style", p, toggle(Panel::Appearance))
            .help("Text size, typeface and page color · Ctrl J")
            .gap(7.)
            .px(9.)
            .fill(if active { p.selected } else { p.paper })
            .description(if active { "Active" } else { "Reading settings" })
            .child(heading("Aa", 18., p).color(color))
            .children(named.then(|| label("Style", 14., color)))
    });
    if r.layout.is_some() {
        bar = bar.child(tool(
            "full",
            &FULL,
            ["Full screen", "Full screen · F11, Escape to exit"],
            Look {
                active: false,
                named,
            },
            p,
            State::full_reading,
        ));
    }
    bar
}
/// Both ways to move through a publication, with the current one marked.
pub(super) fn modes(l: &Layout, p: Theme) -> El {
    let mut group = row().gap(2.).padding(2.).radius(7.).fill(p.pane);
    for (id, icon, name, help, value) in [
        (
            "mode-pages",
            &PAGE,
            if l.fixed && !l.comic {
                "Fit page"
            } else {
                "Pages"
            },
            "One page at a time · Ctrl P",
            1,
        ),
        (
            "mode-scroll",
            &SCROLL,
            if l.fixed && !l.comic {
                "Fit width"
            } else {
                "Continuous"
            },
            "Continuous scroll · Ctrl P",
            0,
        ),
    ] {
        let active = l.pos[3] == value;
        group = group.child(
            tool(
                id,
                icon,
                [name, help],
                Look {
                    active,
                    named: true,
                },
                p,
                move |s, _| {
                    if let Some(l) = s.layout_mut()
                        && l.pos[3] != value
                    {
                        l.set(3, value)
                    }
                },
            )
            .h(32.)
            .fill(if active { p.selected } else { p.pane }),
        );
    }
    group
}

/// Room at each side of the page where the pointer brings up an arrow.
const EDGE: f32 = 90.;
/// Which edge the pointer is close to: true is the right one.
pub(super) fn edge(x: f32, width: f32) -> Option<bool> {
    if x < EDGE {
        Some(false)
    } else {
        (x > width - EDGE).then_some(true)
    }
}
/// The arrow that turns the page toward the edge under the pointer. The footer and the
/// keyboard have the same actions, so it is only for the pointer.
pub(super) fn arrow(l: &Layout, p: Theme) -> Option<El> {
    let right = l.edge?;
    let forward = right != l.rtl();
    let (before, after) = l.around();
    if l.pos[3] == 0 || l.tools.popup || l.tools.dragging || !(if forward { after } else { before })
    {
        return None;
    }
    let button = row()
        .key(if right { "edge-right" } else { "edge-left" })
        .a11y_hidden()
        .size(44., 44.)
        .radius(22.)
        .center()
        .fill(p.paper)
        .border(1., p.line)
        .hover(p.selected)
        .cursor(rune::Cursor::Pointer)
        .transition(rune::Transition::opacity())
        .on_press(move |s: &mut State, tx: &mut Tx| s.turn(if forward { 1 } else { -1 }, tx))
        .child(rune::icon(if right { &RIGHT } else { &LEFT }, 22.).color(p.ink));
    let y = (l.size[1] as f32 - 44.) / 2.;
    let x = if right { l.size[0] as f32 - 58. } else { 14. };
    Some(button.absolute(x, y))
}
fn share(x: f32, width: f32) -> f32 {
    (x / width.max(1.)).clamp(0., 1.)
}
/// Reading progress. Hovering tells where a point leads and a click or drag goes there.
pub(super) fn progress(l: &Layout, p: Theme, width: f32, writing: bool) -> El {
    let done = l.progress();
    let bar = row()
        .key("reading-progress")
        .role("slider")
        .label("Reading progress")
        .a11y_value(format!("{:.0}%", done * 100.))
        .w_full()
        .h(3.)
        .fill(p.line)
        .child(el().w(width * done).h(3.).fill(p.accent));
    if writing {
        return bar;
    }
    let mut bar = bar;
    if let Some(at) = l.seek {
        let x = width * at;
        let room = (width - 16.).min(300.);
        bar = bar
            .child(el().absolute(0., -3.).w_full().h(6.).fill(p.line))
            .child(el().absolute(0., -3.).w(width * done).h(6.).fill(p.accent))
            .child(
                el().absolute((x - 6.).clamp(0., width - 12.), -6.)
                    .size(12., 12.)
                    .radius(6.)
                    .fill(p.ink),
            )
            .child(
                row()
                    .key("seek-label")
                    .absolute((x - room / 2.).clamp(8., width - room - 8.), -46.)
                    .w(room)
                    .justify_center()
                    .child(
                        row()
                            .h(30.)
                            .px(12.)
                            .min_w(0.)
                            .shrink()
                            .center()
                            .radius(6.)
                            .fill(p.pane)
                            .border(1., p.line)
                            .child(label(l.seek_label(at), 14., p.ink).min_w(0.).shrink()),
                    ),
            );
    }
    // The line is thin: the area that answers reaches a little over the page.
    bar.child(
        el().key("seek-area")
            .absolute(0., -9.)
            .w_full()
            .h(14.)
            .cursor(rune::Cursor::Pointer)
            .on_pointer_move_local(|s: &mut State, e, tx| {
                if let Some(l) = s.layout_mut() {
                    l.seek = Some(share(e.x, e.w));
                    tx.instant();
                }
            })
            .on_hover_change(|s: &mut State, inside, tx| {
                if !inside && let Some(l) = s.layout_mut() {
                    l.seek = None;
                    tx.instant();
                }
            })
            .on_drag(|s: &mut State, d, tx| {
                let Some(l) = s.layout_mut() else { return };
                let at = share(d.x, d.w);
                l.seek = (!d.cancelled()).then_some(at);
                if matches!(d.phase, rune::Phase::Up) {
                    l.seek = None;
                    if !d.cancelled() {
                        l.seek_to(at);
                        tx.focus("book-page", true);
                    }
                }
                tx.instant();
            }),
    )
}
/// What to do with the text just outlined on a comic. It leaves with the outlines.
pub(super) fn hint(l: &Layout, p: Theme) -> Option<El> {
    if l.lettering.outlines.is_empty() || l.tools.popup || l.tools.dragging {
        return None;
    }
    Some(
        row()
            .key("text-hint")
            .absolute(0., l.size[1] as f32 - 62.)
            .w(l.size[0] as f32)
            .px(12.)
            .justify_center()
            .opacity(if l.lettering.outlines_due.is_some() {
                1.
            } else {
                0.
            })
            .opacity_motion(rune::Curve::tween(0.5, rune::Easing::Linear))
            .child(
                row()
                    .h(38.)
                    .px(16.)
                    .min_w(0.)
                    .shrink()
                    .center()
                    .radius(19.)
                    .fill(p.pane)
                    .border(1., p.line)
                    .child(
                        label(
                            "Click a bubble to select its text, or drag over some words",
                            14.,
                            p.ink,
                        )
                        .min_w(0.)
                        .shrink(),
                    ),
            ),
    )
}
