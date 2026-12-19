use super::*;
use crate::kindle::device::{Page, Panel, Task, bytes, filename};
use hanni_desktop::layout::key;
use std::sync::atomic::Ordering;

fn amount(n: u64) -> String {
    if n >= 1_000_000_000 {
        format!("{:.2} GB", n as f64 / 1e9)
    } else if n >= 1_000_000 {
        format!("{:.2} MB", n as f64 / 1e6)
    } else {
        format!("{} KB", n.div_ceil(1000))
    }
}
fn line(message: impl Into<String>, color: Color) -> El {
    text(message.into())
        .w_full()
        .wrap_anywhere()
        .font(TextStyle::new(15., 450.))
        .color(color)
}
fn choice(id: String, title: &str, detail: &str, selected: bool, p: Theme, device: bool) -> El {
    let state = if selected { "Selected" } else { "Not selected" };
    row()
        .w_full()
        .center_y()
        .gap(10.)
        .padding(10.)
        .radius(6.)
        .key(format!("choice-{id}"))
        .role("button")
        .focusable(true)
        .press_on_return()
        .label(format!("{title}. {detail}. {state}. Toggle selection"))
        .focus_ring(2., -2., p.focus)
        .fill(if selected { p.selected } else { p.pane })
        .hover(p.line)
        .on_press(move |s: &mut State, tx: &mut Tx| {
            let set = if device {
                &mut s.device.marked
            } else {
                &mut s.device.selected
            };
            if !set.remove(&id) {
                set.insert(id.clone());
            }
            tx.announce(format!("{} selected", set.len()), rune::LiveRegion::Polite);
            tx.instant()
        })
        .child(label(if selected { "✓" } else { "□" }, 20., p.accent).w(24.))
        .child(
            col()
                .grow(1.)
                .min_w(0.)
                .shrink()
                .gap(3.)
                .child(line(title, p.ink))
                .child(line(detail, p.soft)),
        )
}

fn search(d: &Panel, p: Theme, w: f32) -> El {
    let hint = if d.page == Page::Device {
        "Search device filenames"
    } else {
        "Search title or author"
    };
    TextInput::new(&d.filter)
        .width(Some(w))
        .label(hint)
        .placeholder(hint)
        .on_edit(|s: &mut State| &mut s.device.filter)
        .build(&Kit::neutral(p.dark))
        .key("device-search")
}
fn pick(mut body: El, s: &State, w: f32, p: Theme) -> El {
    let d = &s.device;
    let books = d.filtered(&s.books);
    let n = d.selected.len();
    let conversions = d
        .picked(&s.books)
        .iter()
        .filter(|b| b.kindle_format().is_none())
        .count();
    let description = "Select TXT or EPUB books. Missing AZW3 copies are created locally before review. Originals stay in your library.";
    let select = action(
        "all-shown",
        &format!("Select shown ({})", books.len()),
        p,
        |s, tx| {
            for b in s.device.filtered(&s.books) {
                s.device.selected.insert(b.id.clone());
            }
            tx.announce(
                format!("{} selected", s.device.selected.len()),
                rune::LiveRegion::Polite,
            );
            tx.instant()
        },
    );
    let clear = action("clear-selection", "Clear selection", p, |s, tx| {
        s.device.selected.clear();
        s.device.stems.clear();
        tx.announce("Selection cleared", rune::LiveRegion::Polite);
        tx.instant()
    });
    body = body
        .child(line(description, p.soft))
        .child(search(d, p, w))
        .child(row().gap(8.).child(select).child(clear));
    if n > 0 {
        let name = if conversions > 0 {
            format!("Convert {conversions} and review {n}")
        } else {
            format!("Review {n} selected")
        };
        body = body.child(primary("prepare", &name, p, |s, tx| {
            s.device_task(Task::Prepare, tx)
        }));
    }
    if books.is_empty() {
        body = body.child(line("No matching TXT or EPUB books.", p.soft))
    }
    for b in books {
        let format = if b.kindle_format().is_none() {
            "EPUB → AZW3".into()
        } else {
            b.formats()
        };
        body = body.child(choice(
            b.id.clone(),
            &b.title,
            &format!("{} · {format}  {}", author(b), d.status(b)),
            d.selected.contains(&b.id),
            p,
            false,
        ));
    }
    body
}

fn review_batch(mut body: El, s: &State, w: f32, p: Theme) -> El {
    let d = &s.device;
    let Some(snap) = &d.snapshot else { return body };
    let books = d.picked(&s.books);
    let mut names = std::collections::HashSet::new();
    let mut total = 0;
    let mut duplicates = false;
    let mut rows = col().w_full().gap(10.);
    for b in &books {
        let field = &d.stems[&b.id];
        let stem = &field.text;
        let name = format!("{stem}.{}", b.kindle_format().unwrap_or_default());
        let size = bytes(b);
        let status = if stem.is_empty()
            || stem.starts_with('.')
            || crate::suggested_name(stem) != *stem
            || stem.chars().any(char::is_control)
        {
            duplicates = true;
            "Enter a portable filename without extension"
        } else if !names.insert(key(&name)) {
            duplicates = true;
            "Repeated destination · edit this name"
        } else if let Some(file) = snap.find(&name) {
            if file.size == size {
                "Same name · verify before skipping"
            } else {
                "Different size · check for an interrupted copy or conflict"
            }
        } else {
            total += size;
            "Ready"
        };
        let id = b.id.clone();
        rows = rows.child(
            TextInput::new(field)
                .width(Some(w))
                .label(format!("Filename without extension for {}", b.title))
                .on_edit(move |s: &mut State| s.device.stems.get_mut(&id).unwrap())
                .build(&Kit::neutral(p.dark))
                .key(format!("stem-{}", b.id)),
        );
        rows = rows.child(line(
            format!("{name}  ·  {}  ·  {status}", amount(size)),
            p.ink,
        ));
    }
    let summary = format!(
        "{} books → Kindle / documents · {} in new files · {} free",
        books.len(),
        amount(total),
        amount(snap.free)
    );
    let message = if cfg!(windows) {
        "Matching files are verified. Conflicts and incomplete copies are kept. Keep USB connected."
    } else {
        "Matching files are verified, conflicts are kept. Only a verified interrupted copy can be replaced. Keep USB connected."
    };
    body = body
        .child(line(summary, p.ink))
        .child(line(message, p.soft));
    if duplicates || total > snap.free {
        body = body.child(line(
            if duplicates {
                "Correct the invalid or repeated filenames below."
            } else {
                "Not enough space. Select fewer books."
            },
            p.rust,
        ))
    } else {
        body = body.child(primary("send-batch", "Send and verify", p, |s, tx| {
            s.device_task(Task::Send, tx)
        }));
    }
    body.child(action("change-batch", "Change selection", p, |s, tx| {
        s.device_page(Page::Pick, tx)
    }))
    .child(rows)
}

fn inventory(mut body: El, s: &State, w: f32, p: Theme) -> El {
    let d = &s.device;
    body = body.child(
        row()
            .gap(6.)
            .child(action("device-refresh", "Refresh", p, |s, tx| {
                s.device_task(Task::Scan(false), tx)
            }))
            .child(primary("device-verify", "Verify copies", p, |s, tx| {
                s.device_task(Task::Scan(true), tx)
            })),
    );
    let Some(snap) = &d.snapshot else { return body };
    let info = format!(
        "{} free of {} · TXT and AZW3 in documents",
        amount(snap.free),
        amount(snap.capacity)
    );
    let note = "Verify copies reads files up to 64 MiB and compares them with your catalog. Removal requires verification.";
    body = body
        .child(line(info, p.ink))
        .child(line(note, p.soft))
        .child(search(d, p, w));
    let mut options = row().gap(6.).child(action(
        "device-sort",
        if d.by_size {
            "Sort by name"
        } else {
            "Largest first"
        },
        p,
        |s, tx| {
            s.device.by_size = !s.device.by_size;
            tx.instant()
        },
    ));
    if snap.verified {
        options = options.child(action(
            "remote-filter",
            if d.only_remote {
                "Show all"
            } else {
                "Device only"
            },
            p,
            |s, tx| {
                s.device.only_remote = !s.device.only_remote;
                tx.instant()
            },
        ))
    }
    body = body.child(options).child(action(
        "device-indicator",
        if d.show_status {
            "Hide library indicators"
        } else {
            "Show library indicators"
        },
        p,
        |s, tx| {
            s.device.show_status = !s.device.show_status;
            tx.instant()
        },
    ));
    if !d.marked.is_empty() {
        body = body.child(primary(
            "review-remove",
            &format!("Review removal ({})", d.marked.len()),
            p,
            |s, tx| {
                s.device.page = Page::Confirm;
                tx.focus("cancel-remove", true);
                tx.instant()
            },
        ));
    }
    let q = key(d.filter.text.trim());
    let mut files = snap
        .files
        .iter()
        .filter(|f| key(&f.name).contains(&q))
        .collect::<Vec<_>>();
    if d.by_size {
        files.sort_by_key(|f| std::cmp::Reverse(f.size))
    }
    let local_names = s
        .books
        .iter()
        .map(|b| key(&filename(b)))
        .collect::<std::collections::HashSet<_>>();
    let mut visible = 0;
    for f in files {
        let local = f.hash.as_ref().and_then(|h| snap.titles.get(h));
        if d.only_remote && (local.is_some() || f.hash.is_none()) {
            continue;
        }
        visible += 1;
        let state = if let Some(b) = local {
            format!("Verified · {b}")
        } else if f.hash.is_some() {
            "Device only · No matching catalog hash".into()
        } else if snap.verified {
            "Not verified · Empty or over 64 MiB".into()
        } else if local_names.contains(&key(&f.name)) {
            "Name match · Not verified".into()
        } else {
            "Not verified".into()
        };
        let detail = format!("{} · {state}", amount(f.size));
        body = if f.hash.is_some() {
            body.child(choice(
                f.name.clone(),
                &f.name,
                &detail,
                d.marked.contains(&f.name),
                p,
                true,
            ))
        } else {
            body.child(
                col()
                    .w_full()
                    .padding(10.)
                    .gap(3.)
                    .fill(p.pane)
                    .child(line(&f.name, p.ink))
                    .child(line(detail, p.soft)),
            )
        };
    }
    if visible == 0 {
        body = body.child(line("No matching documents.", p.soft))
    }
    body
}

pub(super) fn workspace(s: &State, width: f32, p: Theme) -> El {
    let d = &s.device;
    let w = (width - 40.).clamp(240., 780.);
    let title = match d.page {
        Page::Device => "Kindle library",
        Page::Pick => "Send books",
        Page::Review => "Review transfer",
        Page::Results => "Transfer results",
        Page::Confirm => "Remove from Kindle?",
    };
    let mut body = col().w(w).py(22.).gap(12.).child(heading(title, 26., p));
    if let Some(stop) = &d.stop {
        let stopping = stop.load(Ordering::Relaxed);
        body = body
            .child(line(&d.note, p.ink))
            .child(line(
                "Keep USB connected. An active operation must finish before the queue stops.",
                p.soft,
            ))
            .child(action(
                "device-stop",
                if stopping {
                    "Stopping…"
                } else {
                    "Stop after current operation"
                },
                p,
                State::close_device,
            ));
    } else if d.mounted.is_some() {
        body = body
            .child(line(&d.note, p.ink))
            .child(primary(
                "device-connect",
                "Connect to Kindle",
                p,
                State::connect_device,
            ))
            .child(action("device-back", "Cancel", p, State::close_device));
    } else if d.page == Page::Confirm {
        let warning = format!(
            "Delete from Kindle / documents? Selected files: {}. This cannot be undone. Local books will stay in your library.",
            d.marked.len()
        );
        body = body.child(line(warning, p.rust));
        if let Some(snap) = &d.snapshot {
            for f in snap.files.iter().filter(|f| d.marked.contains(&f.name)) {
                body = body.child(line(format!("{} · {}", f.name, amount(f.size)), p.ink));
            }
        }
        body = body
            .child(action("cancel-remove", "Cancel", p, State::close_device).fill(p.selected))
            .child(
                action("confirm-remove", "Delete from Kindle", p, |s, tx| {
                    s.device_task(Task::Remove, tx)
                })
                .border(1., p.rust),
            );
    } else {
        let mut nav = row().gap(6.).child(
            action("device-back", "Back to library", p, State::close_device)
                .description(d.note.clone()),
        );
        if d.page == Page::Device {
            nav = nav.child(primary("send-many", "Send books", p, |s, tx| {
                s.device_page(Page::Pick, tx)
            }));
        } else {
            nav = nav.child(action("open-inventory", "On Kindle", p, State::open_device))
        }
        body = body.child(nav);
        if !d.note.is_empty() {
            body = body.child(line(&d.note, p.accent))
        }
        body = match d.page {
            Page::Pick => pick(body, s, w, p),
            Page::Review => review_batch(body, s, w, p),
            Page::Device => inventory(body, s, w, p),
            Page::Results => {
                body = body.child(primary(
                    "pending",
                    if d.selected.is_empty() {
                        "Select more books"
                    } else {
                        "Review pending books"
                    },
                    p,
                    |s, tx| s.device_page(Page::Pick, tx),
                ));
                for (name, note) in &d.results {
                    body = body.child(line(format!("{name} · {note}"), p.ink))
                }
                body
            }
            Page::Confirm => unreachable!(),
        };
    }
    col()
        .key(format!("device-{title}"))
        .w_full()
        .h_full()
        .fill(p.paper)
        .scroll(ScrollSpec {
            stick_bottom: false,
        })
        .child(row().w_full().justify_center().child(body))
}
