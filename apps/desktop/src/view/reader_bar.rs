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
    button(id, name, p, f)
        .help(help)
        .gap(7.)
        .px(9.)
        .fill(if look.active { p.selected } else { p.paper })
        .description(if look.active { "Active" } else { help })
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
        if !l.history.is_empty() && r.panel == Panel::Text {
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
        if l.fixed && r.panel == Panel::Text && available > 620. {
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
    bar = bar.child(if fixed {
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
        // The tools panel also has it.
        if available > 380. {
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
        }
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
            |s, tx| {
                if s.reader.as_ref().is_some_and(|r| r.panel != Panel::Text) {
                    s.reading_panel(Panel::Text, tx)
                }
                s.full_reading(tx)
            },
        ));
    }
    bar
}
/// Both ways to move through fixed pages, with the current one marked.
pub(super) fn modes(l: &Layout, p: Theme) -> El {
    let mut group = row().gap(2.).padding(2.).radius(7.).fill(p.pane);
    for (id, icon, name, help, value) in [
        (
            "mode-pages",
            &PAGE,
            if l.comic { "Pages" } else { "Fit page" },
            "One page at a time · Ctrl P",
            1,
        ),
        (
            "mode-scroll",
            &SCROLL,
            if l.comic { "Vertical" } else { "Fit width" },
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
