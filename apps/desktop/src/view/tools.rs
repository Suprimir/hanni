use super::*;
use crate::{publisher::Layout, reader::Panel};

fn prose(text_value: &str, p: Theme) -> El {
    text(text_value.to_owned())
        .w_full()
        .font(TextStyle::new(16., 400.).lh(24.))
        .wrap_anywhere()
        .color(p.ink)
}
fn card(id: String, caption: &str, p: Theme, action: impl Fn(&mut State, &mut Tx) + 'static) -> El {
    row()
        .key(id)
        .role("button")
        .label(caption.to_owned())
        .focusable(true)
        .press_on_return()
        .focus_ring(2., -2., p.focus)
        .w_full()
        .padding(12.)
        .radius(6.)
        .fill(p.pane)
        .hover(p.selected)
        .on_press(action)
        .child(prose(caption, p))
}
/// Start, follow or stop reading the text of the whole comic.
fn volume(l: &Layout, p: Theme) -> El {
    let (caption, status) = match &l.lettering.volume {
        Some(v) => (
            format!("Stop · {} of {}", v.done, l.sections.len()),
            if v.languages.is_empty() {
                "Reading the whole book. You can keep reading.".into()
            } else {
                format!(
                    "Reading the whole book · {}. You can keep reading.",
                    v.languages
                )
            },
        ),
        None => (
            "Recognize whole book".into(),
            if l.lettering.message.is_empty() {
                "Reads every page in the background, so you can search the book. You can stop and continue later."
                    .into()
            } else {
                l.lettering.message.clone()
            },
        ),
    };
    col()
        .w_full()
        .gap(6.)
        .child(
            row().child(
                action("recognize-book", &caption, p, State::recognize_book).border(1., p.line),
            ),
        )
        .child(prose(&status, p))
}
fn menu(l: &Layout, p: Theme, w: f32) -> El {
    let t = &l.tools;
    let mut body = col()
        .w(w)
        .gap(12.)
        .py(16.)
        .child(heading("Reading tools", 25., p))
        .child(if l.comic {
            row()
                .gap(6.)
                .child(primary("tools-note", "Add page note", p, |s, tx| {
                    s.edit_mark(None, tx)
                }))
                .child(action("tools-find", "Find", p, |s, tx| {
                    s.reading_panel(Panel::Find, tx)
                }))
                .child(action("tools-dict", "Dictionary", p, |s, tx| {
                    s.reading_panel(Panel::Dictionary, tx)
                }))
        } else {
            row()
                .gap(6.)
                .child(primary("tools-find", "Find", p, |s, tx| {
                    s.reading_panel(Panel::Find, tx)
                }))
                .child(action("tools-dict", "Dictionary", p, |s, tx| {
                    s.reading_panel(Panel::Dictionary, tx)
                }))
                .child(action("tools-note", "Add note", p, |s, tx| {
                    s.edit_mark(None, tx)
                }))
        })
        .child(
            action(
                "tools-bookmark",
                if l.bookmark().is_some() {
                    "Remove bookmark"
                } else {
                    "Bookmark this page"
                },
                p,
                State::bookmark,
            )
            .border(1., p.line),
        )
        .children(l.comic.then(|| {
            col()
                .w_full()
                .gap(12.)
                .child(
                    row()
                        .gap(6.)
                        .child(
                            action(
                                "tools-recognize",
                                super::reading::recognize_label(l),
                                p,
                                State::recognize_text,
                            )
                            .border(1., p.line),
                        )
                        .child(
                            action("tools-setup", "OCR languages…", p, State::open_addons)
                                .border(1., p.line),
                        ),
                )
                .child(volume(l, p))
        }))
        .child(prose(
            if l.comic {
                "Click recognized text to take the whole bubble, or drag over the words you want. Hold Ctrl and drag to mark any area of the page."
            } else {
                "Drag to highlight, right-click a word or annotate a search result."
            },
            p,
        ))
        .child(prose(
            &if l.fixed {
                format!(
                    "{} min read · {} page turns",
                    t.book.seconds / 60,
                    t.book.turns
                )
            } else {
                format!(
                    "About {} min left in this section · {} min read · {} page turns",
                    t.minutes,
                    t.book.seconds / 60,
                    t.book.turns
                )
            },
            p,
        ))
        .child(el().h(1.).fill(p.line))
        .child(heading(
            &format!("Notebook · {}", t.book.marks.len()),
            21.,
            p,
        ));
    if t.undo.is_some() {
        body = body.child(action("undo", "Undo removal", p, |s, tx| {
            s.remove_mark(None, tx)
        }))
    }
    if t.book.marks.is_empty() {
        body = body.child(prose(
            "Your bookmarks, highlights and notes will appear here.",
            p,
        ))
    }
    let mut indices: Vec<_> = (0..t.book.marks.len()).collect();
    indices.sort_by_key(|i| {
        let m = &t.book.marks[*i];
        (m.section, m.start)
    });
    for i in indices {
        let mark = &t.book.marks[i];
        let Some(section) = l.sections.get(mark.section) else {
            continue;
        };
        let kind = ["Bookmark", "Amber", "Green", "Blue", "Rose"]
            .get(mark.color as usize)
            .unwrap_or(&"Mark");
        let mut caption = format!(
            "{kind} · {}\n{}",
            section.2,
            if mark.quote.is_empty() {
                "Marked area".into()
            } else {
                mark.quote.chars().take(180).collect::<String>()
            }
        );
        if !mark.note.is_empty() {
            caption.push_str(&format!("\nNote: {}", mark.note));
        }
        body = body
            .child(card(format!("mark-{i}"), &caption, p, move |s, tx| {
                s.go_mark(i, false, tx)
            }))
            .child(
                row()
                    .gap(10.)
                    .child(
                        action("edit-mark", "Edit", p, move |s, tx| {
                            s.edit_mark(Some(i), tx)
                        })
                        .key(format!("edit-mark-{i}")),
                    )
                    .child(
                        action("delete-mark", "Remove", p, move |s, tx| {
                            s.remove_mark(Some(i), tx)
                        })
                        .key(format!("delete-mark-{i}")),
                    ),
            );
    }
    body
}
fn find(l: &Layout, p: Theme, w: f32) -> El {
    let t = &l.tools;
    let mut body = col()
        .w(w)
        .gap(12.)
        .py(18.)
        .child(heading("Find in book", 25., p))
        .child(
            TextInput::new(&t.query)
                .label("Find in book")
                .placeholder("Word or phrase")
                .width(Some(w))
                .on_edit(|s: &mut State| &mut s.layout_mut().unwrap().tools.query)
                .on_change(|s: &mut State, _| {
                    if let Some(l) = s.layout_mut() {
                        l.tools.message.clear();
                        l.tools.hits = Default::default()
                    }
                })
                .on_submit(State::find_text)
                .build(&Kit::neutral(p.dark))
                .key("reader-find"),
        )
        .child(primary("search-book", "Find", p, State::find_text))
        .child(prose(&t.message, p))
        .children(
            // Nothing is left to read once a search covers every page.
            (l.comic
                && (l.lettering.volume.is_some() || t.message.is_empty() || t.hits.skipped > 0))
                .then(|| volume(l, p)),
        );
    for (i, m) in t.hits.hits.iter().enumerate() {
        body = body
            .child(card(
                format!("result-{i}"),
                &format!("{} · {}\n{}", i + 1, l.sections[m.section].2, m.note),
                p,
                move |s, tx| s.go_mark(i, true, tx),
            ))
            .child(
                action("highlight-hit", "Highlight or annotate", p, move |s, tx| {
                    s.highlight_hit(i, tx)
                })
                .key(format!("hit-note-{i}")),
            );
    }
    body
}
fn dictionary(l: &Layout, p: Theme, w: f32) -> El {
    col()
        .w(w)
        .gap(12.)
        .py(18.)
        .child(heading("English dictionary", 25., p))
        .child(label("WordNet 3.0 · Offline", 14., p.soft))
        .child(
            TextInput::new(&l.tools.term)
                .label("Dictionary word")
                .placeholder("Word or short phrase")
                .width(Some(w))
                .on_edit(|s: &mut State| &mut s.layout_mut().unwrap().tools.term)
                .on_change(|s: &mut State, _| {
                    if let Some(l) = s.layout_mut() {
                        l.tools.definition.clear()
                    }
                })
                .on_submit(State::define)
                .build(&Kit::neutral(p.dark))
                .key("dictionary-word"),
        )
        .child(primary("lookup", "Look up", p, State::define))
        .child(prose(&l.tools.definition, p))
}
const COLORS: [(&str, u32); 4] = [
    ("Amber", 0xffe184),
    ("Green", 0x9fe1b6),
    ("Blue", 0xa5d5ff),
    ("Rose", 0xffb7ce),
];
fn note(l: &Layout, p: Theme, w: f32) -> El {
    let Some(mark) = &l.tools.draft else {
        return col();
    };
    let mut body = col()
        .w(w)
        .gap(14.)
        .py(18.)
        .child(heading(
            if mark.color == 0 {
                "Bookmark note"
            } else {
                "Highlight & note"
            },
            25.,
            p,
        ))
        .child(prose(
            if mark.quote.is_empty() {
                "Marked area"
            } else {
                &mark.quote
            },
            p,
        ));
    if mark.color != 0 {
        let mut colors = row().gap(4.);
        for (i, (name, color)) in COLORS.into_iter().enumerate() {
            let selected = mark.color as usize == i + 1;
            colors = colors.child(
                button(name, name, p, move |s, tx| {
                    if let Some(m) = s.layout_mut().and_then(|l| l.tools.draft.as_mut()) {
                        m.color = i as u8 + 1
                    }
                    tx.announce(name, rune::LiveRegion::Polite);
                    tx.instant()
                })
                .child(label(name, 14., Color::srgb(0x202522)))
                .fill(Color::srgb(color))
                .border(
                    if selected { 3. } else { 1. },
                    if selected { p.accent } else { p.line },
                )
                .description(if selected {
                    "Selected"
                } else {
                    "Highlight color"
                }),
            );
        }
        body = body.child(colors);
    }
    body = body
        .child(
            TextInput::new(&l.tools.note)
                .label("Note")
                .placeholder("Add an optional note")
                .width(Some(w))
                .on_edit(|s: &mut State| &mut s.layout_mut().unwrap().tools.note)
                .on_submit(State::save_mark)
                .build(&Kit::neutral(p.dark))
                .key("mark-note"),
        )
        .child(
            row()
                .gap(10.)
                .child(primary("save-mark", "Save", p, State::save_mark))
                .child(action("cancel-mark", "Cancel", p, State::reading_back)),
        );
    if mark.color != 0 && (1..=128).contains(&mark.quote.len()) {
        body = body.child(action(
            "define-selection",
            "Look up selection",
            p,
            |s, tx| {
                let Some(l) = s.layout_mut() else { return };
                l.tools.term = TextEdit::new(l.tools.draft.as_ref().unwrap().quote.clone());
                s.reading_panel(Panel::Dictionary, tx);
                s.define(tx);
            },
        ));
    }
    body
}
/// Correct what recognition misread, or write what it missed.
fn correct(l: &Layout, p: Theme, w: f32) -> El {
    let Some(mark) = &l.tools.draft else {
        return col();
    };
    let missing = mark.quote.is_empty();
    col()
        .w(w)
        .gap(14.)
        .py(18.)
        .child(heading(
            if missing { "Add text" } else { "Fix text" },
            25.,
            p,
        ))
        .child(prose(
            if missing {
                "Write what this part of the page says, so you can find, select and look it up."
            } else {
                "Leave it empty to remove text that is not on the page. Removed text may return if you read the page again."
            },
            p,
        ))
        .child(
            rune_kit::TextArea::new(&l.tools.note)
                .label("Text")
                .width(Some(w))
                .auto_grow(3, 9)
                .wrap_anywhere()
                .on_submit(State::save_text)
                .on_edit(|s: &mut State| &mut s.layout_mut().unwrap().tools.note)
                .build(&Kit::neutral(p.dark))
                .key("correct-text"),
        )
        .child(
            row()
                .gap(10.)
                .child(primary("save-text", "Save", p, State::save_text))
                .child(action("cancel-text", "Cancel", p, State::reading_back)),
        )
        .child(prose(
            "What you write stays in the library, even if the page is read again. The comic file does not change.",
            p,
        ))
}
pub(super) fn view(l: &Layout, p: Theme, width: f32, panel: Panel) -> El {
    let w = (width - 36.).min(660.);
    let body = match panel {
        Panel::Notebook => menu(l, p, w),
        Panel::Find => find(l, p, w),
        Panel::Dictionary => dictionary(l, p, w),
        Panel::Note => note(l, p, w),
        Panel::Correct => correct(l, p, w),
        _ => unreachable!(),
    };
    let page = col()
        .key(format!("reading-tools-{}", panel as u8))
        .grow(1.)
        .min_h(0.)
        .w_full()
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(row().w_full().justify_center().child(body));
    if matches!(panel, Panel::Find | Panel::Dictionary) {
        // Otherwise the first Escape only leaves the text field.
        page.on_escape(State::reading_back)
    } else {
        page
    }
}

pub(super) fn popup(l: &Layout, p: Theme) -> El {
    let t = &l.tools;
    let saved = t.editing.is_some();
    let [vw, vh] = l.size.map(|v| v as f32);
    let [x, y, w, _] = t
        .preview
        .first()
        .copied()
        .unwrap_or([vw / 2., vh / 2., 0., 0.]);
    let bottom = t.preview.last().map_or(y, |r| r[1] + r[3]);
    let copy = t.draft.as_ref().is_some_and(|m| !m.quote.trim().is_empty());
    let mut width = 205. + if saved { 58. } else { 0. } + if copy { 62. } else { 0. };
    // A narrow page keeps the essentials; looking up is also in the note panel.
    let mut fits = |wanted: bool, w: f32| {
        let shown = wanted && width + w <= vw - 8.;
        if shown {
            width += w;
        }
        shown
    };
    let fix = fits(
        l.comic && t.draft.as_ref().is_some_and(|m| !m.area.is_empty()),
        70.,
    );
    let lookup = fits(
        t.draft
            .as_ref()
            .is_some_and(|m| (1..=128).contains(&m.quote.len())),
        66.,
    );
    let left = (x + w / 2. - width / 2.).clamp(4., (vw - width - 4.).max(4.));
    let top = if y >= 60. {
        y - 58.
    } else {
        (bottom + 8.).min(vh - 54.).max(0.)
    };
    let mut bar = row()
        .key("selection-menu")
        .absolute(left, top)
        .h(50.)
        .center_y()
        .px(6.)
        .gap(2.)
        .radius(10.)
        .fill(p.pane)
        .border(1., p.soft);
    for (i, (name, color)) in COLORS.into_iter().enumerate() {
        let selected = saved && t.draft.as_ref().is_some_and(|m| m.color == i as u8 + 1);
        bar = bar.child(
            button(name, name, p, move |s, tx| {
                if let Some(m) = s.layout_mut().and_then(|l| l.tools.draft.as_mut()) {
                    m.color = i as u8 + 1;
                    s.save_mark(tx);
                }
            })
            .w(34.)
            .px(0.)
            .child(
                el().size(23., 23.)
                    .radius(12.)
                    .fill(Color::srgb(color))
                    .border(
                        if selected { 3. } else { 1. },
                        if selected { p.accent } else { p.line },
                    ),
            )
            .description(if selected {
                "Current color"
            } else {
                "Save highlight"
            }),
        );
    }
    bar = bar.child(el().size(1., 22.).fill(p.line)).child(
        action("quick-note", "Note", p, |s, tx| {
            if let Some(l) = s.layout_mut() {
                l.tools.popup = false;
            }
            s.reading_panel(Panel::Note, tx);
        })
        .px(6.),
    );
    if copy {
        bar = bar.child(
            action(
                "quick-copy",
                if t.copied { "Copied" } else { "Copy" },
                p,
                State::copy_text,
            )
            .w(60.)
            .px(0.),
        );
    }
    if lookup {
        bar = bar.child(
            action("quick-define", "Look up", p, |s, tx| {
                let Some(l) = s.layout_mut() else { return };
                let Some(mark) = &l.tools.draft else { return };
                l.tools.term = TextEdit::new(mark.quote.clone());
                s.reading_panel(Panel::Dictionary, tx);
                s.define(tx);
            })
            .px(6.),
        );
    }
    if fix {
        let missing = t.draft.as_ref().is_some_and(|m| m.quote.is_empty());
        bar = bar.child(
            action(
                "quick-fix",
                if missing { "Add text" } else { "Fix text" },
                p,
                State::edit_text,
            )
            .px(6.),
        );
    }
    if saved {
        bar = bar.child(action("quick-delete", "Delete", p, State::delete_active).px(6.));
    }
    bar
}
