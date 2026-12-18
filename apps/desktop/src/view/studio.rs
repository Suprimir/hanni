//! A short default path, with more detailed controls one level down.
use super::*;
use crate::studio::{Page, Work};
use hanni_desktop::catalog::advanced::{PROFILES, Request, targets};
use serde_json::{Value, json};

impl State {
    pub fn studio_settings(&self) -> Value {
        let c = &self.studio;
        options::collect(&c.options, &c.fields)
    }
    fn apply_profile(&mut self, mut opts: Value, tx: &mut Tx) {
        let id = opts["profile"].as_str().unwrap_or("original");
        let formats = targets(self.studio_from());
        let target = opts["target"]
            .as_str()
            .or_else(|| PROFILES.iter().find(|p| p.0 == id).map(|p| p.2));
        if let Some(t) = target.filter(|t| formats.contains(t)) {
            self.studio.target = t.into();
        }
        if let Some(o) = opts.as_object_mut() {
            o.remove("target");
        }
        self.studio.batch.clear();
        self.studio.fields = options::seed(&opts);
        self.studio.options = opts;
        self.studio_page(Page::Start, tx);
    }
}
fn line(msg: impl Into<String>, p: Theme) -> El {
    text(msg.into())
        .w_full()
        .font(TextStyle::new(15., 430.))
        .color(p.ink)
        .wrap_anywhere()
}
fn link(id: &'static str, title: &str, page: Page, p: Theme) -> El {
    action(id, title, p, move |s, tx| s.studio_page(page, tx)).border(1., p.line)
}
pub(super) fn size(bytes: u64) -> String {
    if bytes >= 1048576 {
        format!("{:.2} MiB", bytes as f64 / 1048576.)
    } else {
        format!("{:.1} KiB", bytes as f64 / 1024.)
    }
}
fn start(s: &State, p: Theme, w: f32) -> El {
    let c = &s.studio;
    let from = s.studio_from();
    let opts = s.studio_settings();
    let profile = PROFILES
        .iter()
        .find(|x| Some(x.0) == opts["profile"].as_str())
        .map_or("Original", |x| x.1);
    let mut body = col()
        .w(w)
        .gap(13.)
        .child(
            heading(s.current().map_or("Choose a book", |b| &b.title), 25., p)
                .wrap_anywhere()
                .w(w),
        )
        .child(
            row()
                .gap(8.)
                .center_y()
                .child(link(
                    "studio-source",
                    &format!(
                        "{}  ·  {} ▾",
                        from.to_uppercase(),
                        if c.source.is_some() {
                            "Copy"
                        } else {
                            "Original"
                        }
                    ),
                    Page::Formats,
                    p,
                ))
                .child(label("→", 19., p.soft))
                .child(heading(&c.target.to_uppercase(), 23., p)),
        )
        .child(label("Output format", 14., p.soft));
    let n = ((w + 6.) / 91.).floor().max(2.) as usize;
    for chunk in targets(from).chunks(n) {
        let mut choices = row().gap(6.);
        for &ext in chunk {
            let selected = c.target == ext;
            choices = choices.child(
                action("target", &ext.to_uppercase(), p, move |s, tx| {
                    s.studio.batch.clear();
                    s.studio.target = ext.into();
                    s.studio.note.clear();
                    tx.announce(
                        format!("{} selected", ext.to_uppercase()),
                        rune::LiveRegion::Polite,
                    )
                })
                .key(format!("target-{ext}"))
                .w(84.)
                .fill(if selected { p.selected } else { p.pane })
                .border(1., if selected { p.accent } else { p.line })
                .description(if selected {
                    "Selected output"
                } else {
                    "Choose output"
                }),
            );
        }
        body = body.child(choices);
    }
    if from == "pdf" && c.target == "epub" {
        body = body.child(
            action(
                "fixed",
                if opts["fixed"] == true {
                    "Fixed pages · Switch to reflow"
                } else {
                    "Reflow text · Keep fixed pages instead"
                },
                p,
                |s, _| s.studio.options["fixed"] = json!(s.studio.options["fixed"] != true),
            )
            .border(1., p.line),
        );
    }
    body = body
        .child(link(
            "profiles",
            &format!("Profile  ·  {profile}  ▾"),
            Page::Profiles,
            p,
        ))
        .child(line(
            "A new copy will be added to this edition. The original stays unchanged.",
            p,
        ));
    if let Some((key, msg)) = options::errors(&c.fields).first() {
        body = body.child(line(format!("Check {key}: {msg}"), p));
    } else {
        body = body.child(
            row()
                .gap(8.)
                .child(primary(
                    "studio-preview",
                    "Preview",
                    p,
                    State::studio_preview,
                ))
                .child(
                    action("studio-create", "Convert", p, |s, tx| {
                        if let Some(book) = s.selected.clone() {
                            let req = Request {
                                book,
                                source: s.studio.source.clone(),
                                target: s.studio.target.clone(),
                                options: s.studio_settings(),
                            };
                            s.studio_send(Work::Enqueue(vec![req]));
                            tx.instant();
                        }
                    })
                    .border(1., p.accent),
                ),
        );
    }
    body = body
        .child(el().h(1.).fill(p.line))
        .child(heading("Customize", 20., p));
    let count = if w >= 625. {
        3
    } else if w >= 416. {
        2
    } else {
        1
    };
    let mut at = 0;
    for chunk in options::CATEGORIES.chunks(count) {
        let mut bar = row().gap(8.);
        for &title in chunk {
            let i = at;
            at += 1;
            bar = bar.child(
                action("option-section", title, p, move |s, tx| {
                    s.studio.category = i;
                    s.studio_page(Page::Settings, tx)
                })
                .key(format!("category-{i}"))
                .w((w + 8.) / count as f32 - 8.)
                .fill(p.pane)
                .border(1., p.line),
            );
        }
        body = body.child(bar);
    }
    body.child(link(
        "studio-batch",
        "Convert multiple books…",
        Page::Batch,
        p,
    ))
    .child(link(
        "studio-rules",
        "Automatic conversions…",
        Page::Rules,
        p,
    ))
    .child(action("studio-reset", "Reset settings", p, |s, tx| {
        s.studio.chapter_input = Default::default();
        s.studio.chapter_name = Default::default();
        s.apply_profile(json!({}), tx)
    }))
}
fn formats(s: &State, p: Theme, w: f32) -> El {
    let mut body = col()
        .w(w)
        .gap(12.)
        .child(heading("Files in this edition", 24., p));
    for (i, a) in s.studio.assets.iter().enumerate() {
        let kind = if a.original {
            "Original".into()
        } else {
            format!("Copy {i}")
        };
        let id = a.id.clone();
        let selected = if a.original {
            s.studio.source.is_none()
        } else {
            s.studio.source.as_ref() == Some(&id)
        };
        let ext = a.format.clone();
        let mut card = col()
            .w_full()
            .padding(12.)
            .gap(9.)
            .fill(if selected { p.selected } else { p.pane })
            .radius(7.)
            .child(heading(
                &format!("{}  ·  {kind}  ·  {}", ext.to_uppercase(), size(a.size)),
                19.,
                p,
            ));
        if let Some(info) = &a.info {
            let mut desc = format!(
                "From {}  ·  {}",
                info["source_format"]
                    .as_str()
                    .unwrap_or("original")
                    .to_uppercase(),
                info["options"]["profile"].as_str().unwrap_or("Default")
            );
            let report = &info["report"];
            if report.is_object() {
                desc += &format!(
                    "  ·  {} words  ·  {} images",
                    report["words"], report["images"]
                );
            }
            if info["parts"].as_u64().unwrap_or_default() > 1 {
                desc += &format!("  ·  Volume {} of {}", info["part"], info["parts"]);
            }
            card = card.child(line(desc, p));
            if let Some(warnings) = report["warnings"].as_array() {
                for warn in warnings.iter().filter_map(Value::as_str) {
                    card = card.child(line(warn, p))
                }
            }
        }
        let source = (!a.original).then(|| id.clone());
        let mut bar = row().gap(5.).child(
            action(
                "choose-source",
                if selected {
                    "Selected"
                } else {
                    "Use as source"
                },
                p,
                move |s, tx| {
                    s.studio.source = source.clone();
                    let targets = targets(s.studio_from());
                    if !targets.contains(&s.studio.target.as_str())
                        && let Some(first) = targets.first()
                    {
                        s.studio.target = first.to_string()
                    }
                    s.studio_page(Page::Start, tx)
                },
            )
            .key(format!("source-{i}"))
            .border(1., p.line),
        );
        {
            let read = id.clone();
            bar = bar.child(
                action("read-file", "Read", p, move |s, tx| {
                    if let Some(b) = s.current() {
                        let req = crate::reader::Request::Open(
                            b.id.clone(),
                            Some(read.clone()),
                            b.title.clone(),
                        );
                        s.studio.open = false;
                        s.reading_busy = true;
                        s.send(Job::Read(req));
                        tx.instant()
                    }
                })
                .key(format!("read-file-{i}")),
            );
        }
        card = card.child(bar);
        let export = id.clone();
        let fmt = ext.clone();
        let bytes = a.size;
        let mut bar = row().gap(4.).child(
            action("export-file", "Export", p, move |s, tx| {
                s.studio.open = false;
                s.start_export(tx);
                if let Some(e) = &mut s.export {
                    e.chosen = Some((export.clone(), fmt.clone(), bytes));
                    e.use_generated = false;
                }
            })
            .key(format!("export-file-{i}")),
        );
        #[cfg(any(target_os = "linux", windows))]
        if ext == "azw3" && s.device.usb.single() {
            let send = id.clone();
            let size = a.size;
            bar = bar.child(
                action("send-copy", "Kindle", p, move |s, tx| {
                    s.studio.open = false;
                    s.send_selected_azw(send.clone(), size, tx)
                })
                .key(format!("send-copy-{i}")),
            );
        }
        if !a.original {
            bar = bar.child(
                action("remove-file", "Remove…", p, move |s, tx| {
                    s.studio.confirm = Some(id.clone());
                    s.studio_page(Page::Confirm, tx);
                })
                .key(format!("remove-file-{i}")),
            );
        }
        body = body.child(card.child(bar));
    }
    if !s.studio.history.is_empty() {
        body = body.child(heading("Conversion history", 20., p));
        for entry in &s.studio.history {
            body = body.child(line(
                format!(
                    "{}  ·  {} UTC  ·  SHA-256 {}…",
                    entry["format"].as_str().unwrap_or_default().to_uppercase(),
                    entry["date"].as_str().unwrap_or_default(),
                    entry["hash"]
                        .as_str()
                        .unwrap_or_default()
                        .chars()
                        .take(12)
                        .collect::<String>()
                ),
                p,
            ));
        }
    }
    body
}
fn profiles(s: &State, p: Theme, w: f32) -> El {
    let mut body = col()
        .w(w)
        .gap(9.)
        .child(heading("Device profiles", 24., p))
        .child(line(
            "Choose suggested dimensions and output, then adjust settings for this book.",
            p,
        ));
    for &(id, name, to, x, y, gray) in PROFILES {
        let title = if x > 0 {
            format!(
                "{name}  ·  {} × {}{}",
                x,
                y,
                if gray { "  ·  Gray" } else { "" }
            )
        } else {
            name.into()
        };
        body = body.child(
            action("profile", &title, p, move |s, tx| {
                s.apply_profile(json!({"profile":id,"target":to}), tx)
            })
            .key(format!("profile-{id}"))
            .border(1., p.line)
            .w_full(),
        );
    }
    for (i, (name, opt)) in s.studio.profiles.iter().enumerate() {
        let o = opt.clone();
        body = body.child(
            action("my-profile", name, p, move |s, tx| {
                s.apply_profile(o.clone(), tx)
            })
            .key(format!("my-profile-{i}"))
            .fill(p.selected),
        );
    }
    body.child(
        TextInput::new(&s.studio.name)
            .label("Profile name")
            .placeholder("Name this preset")
            .width(Some(w))
            .on_edit(|s: &mut State| &mut s.studio.name)
            .build(&Kit::neutral(p.dark))
            .key("preset-name"),
    )
    .child(primary(
        "save-profile",
        "Save current settings",
        p,
        |s, _| {
            let mut opts = s.studio_settings();
            opts["target"] = json!(s.studio.target);
            s.studio_send(Work::Profile(s.studio.name.text.clone(), opts));
        },
    ))
}
fn preview(s: &State, p: Theme, w: f32) -> El {
    let c = &s.studio;
    let mut body = col().w(w).gap(11.);
    let Some(v) = &c.preview else { return body };
    let offset = c.preview_page * 640;
    let total = v
        .before
        .sample
        .chars()
        .count()
        .max(v.after.sample.chars().count())
        .div_ceil(640)
        .max(1);
    let total = if c.visual {
        c.proof.iter().flatten().map(|(_, n)| *n).max().unwrap_or(1)
    } else {
        total
    };
    body = body.child(
        action(
            "compare",
            if c.visual {
                "Compare text"
            } else {
                "Compare rendered pages"
            },
            p,
            |s, tx| {
                if s.studio.visual {
                    s.studio.visual = false;
                    s.studio.preview_page = 0;
                } else {
                    s.studio_render(0, tx)
                }
            },
        )
        .border(1., p.line),
    );
    let wide = w > 640.;
    let mut panes = if wide { row() } else { col() }.gap(12.);
    for (title, report, bytes) in [
        ("Source", &v.before, v.source_size),
        ("Result", &v.after, v.after.size),
    ] {
        let mut pane = col()
            .w(if wide { (w - 12.) / 2. } else { w })
            .gap(8.)
            .padding(14.)
            .radius(6.)
            .fill(p.pane)
            .child(heading(&format!("{title}  ·  {}", size(bytes)), 20., p))
            .child(line(
                format!(
                    "{} words  ·  {} chapters  ·  {} images",
                    report.words, report.chapters, report.images
                ),
                p,
            ));
        let side = usize::from(title == "Result");
        if c.visual
            && let Some((pixels, n)) = &c.proof[side]
        {
            let width = if wide { (w - 12.) / 2. } else { w } - 28.;
            pane = pane
                .child(label(
                    format!("Page {} of {n}", c.preview_page + 1),
                    14.,
                    p.soft,
                ))
                .child(
                    el().size(width, width * 4. / 3.)
                        .pixels_fit(pixels, SurfaceFit::Fit),
                );
        } else {
            let sample = report
                .sample
                .chars()
                .skip(offset)
                .take(640)
                .collect::<String>();
            pane = pane.child(line(
                if sample.is_empty() {
                    "No more sample text".into()
                } else {
                    sample
                },
                p,
            ));
        }
        panes = panes.child(pane);
    }
    body = body.child(panes);
    if v.changes.is_object() {
        let r = &v.changes;
        body=body.child(line(format!("Replacements: {}  ·  Joined words: {}  ·  Removed headers: {}  ·  Removed numbers: {}",r["replaced"],r["dehyphenated"],r["removed"]["headers"],r["removed"]["numbers"]),p));
        if let Some(chapters) = r["chapters"].as_array() {
            let list = chapters
                .iter()
                .take(20)
                .filter_map(|item| item["title"].as_str())
                .collect::<Vec<_>>()
                .join("  ·  ");
            if !list.is_empty() {
                body = body.child(line(list, p));
            }
        }
    }
    let mut bar = row().gap(10.).center_y();
    if offset > 0 {
        bar = bar.child(action("prev-proof", "Previous", p, |s, tx| {
            if s.studio.visual {
                s.studio_render(s.studio.preview_page - 1, tx)
            } else {
                s.studio.preview_page -= 1
            }
        }))
    }
    bar = bar.child(label(
        format!(
            "{} {} / {total}",
            if c.visual { "Page" } else { "Excerpt" },
            c.preview_page + 1
        ),
        14.,
        p.soft,
    ));
    if c.preview_page + 1 < total {
        bar = bar.child(action("next-proof", "Next", p, |s, tx| {
            if s.studio.visual {
                s.studio_render(s.studio.preview_page + 1, tx)
            } else {
                s.studio.preview_page += 1
            }
        }))
    }
    body = body.child(bar);
    for note in &v.after.warnings {
        body = body.child(line(note, p))
    }
    body.child(primary(
        "studio-save",
        &format!("Save {} copy", c.target.to_uppercase()),
        p,
        State::studio_save,
    ))
}
fn batch(s: &State, p: Theme, w: f32) -> El {
    let c = &s.studio;
    let eligible = |i: &&usize| targets(&s.books[**i].format).contains(&c.target.as_str());
    let list = s.visible.iter().filter(eligible).collect::<Vec<_>>();
    let mut body=col().w(w).gap(9.).child(heading(&format!("Batch to {}",c.target.to_uppercase()),23.,p))
        .child(line(format!("{} compatible books in the current library view. Each uses its original and your current conversion settings.",list.len()),p))
        .child(row().gap(6.).child(action("select-all","Select all",p,|s,_|{
            s.studio.batch=s.visible.iter().map(|i|&s.books[*i]).filter(|b|targets(&b.format).contains(&s.studio.target.as_str())).map(|b|b.id.clone()).collect();
        })).child(action("clear-all","Clear",p,|s,_|s.studio.batch.clear())));
    let skip = c.options["skip_existing"] != false;
    body = body.child(
        action(
            "skip",
            if skip {
                "✓ Skip existing formats"
            } else {
                "Create another copy"
            },
            p,
            move |s, _| s.studio.options["skip_existing"] = json!(!skip),
        )
        .border(1., p.line),
    );
    if !c.batch.is_empty() {
        body = body.child(primary(
            "enqueue",
            &format!("Queue {} books", c.batch.len()),
            p,
            |s, _| {
                let mut opts = s.studio_settings();
                if opts["skip_existing"].is_null() {
                    opts["skip_existing"] = json!(true)
                }
                let items = s
                    .visible
                    .iter()
                    .map(|i| &s.books[*i])
                    .filter(|b| {
                        s.studio.batch.contains(&b.id)
                            && targets(&b.format).contains(&s.studio.target.as_str())
                    })
                    .map(|b| Request {
                        book: b.id.clone(),
                        source: None,
                        target: s.studio.target.clone(),
                        options: opts.clone(),
                    })
                    .collect();
                s.studio_send(Work::Enqueue(items))
            },
        ));
    }
    body = body.child(pager(c.offset, list.len(), p));
    for i in list.into_iter().skip(c.offset).take(40) {
        let b = &s.books[*i];
        let id = b.id.clone();
        let on = c.batch.contains(&id);
        body = body.child(
            action(
                "batch-item",
                &format!(
                    "{}  {}  ·  {}",
                    if on { "✓" } else { "○" },
                    b.title,
                    b.format.to_uppercase()
                ),
                p,
                move |s, _| {
                    if !s.studio.batch.remove(&id) {
                        s.studio.batch.insert(id.clone());
                    }
                },
            )
            .key(format!("batch-{i}"))
            .fill(if on { p.selected } else { p.pane })
            .w_full(),
        );
    }
    body
}
fn pager(offset: usize, total: usize, p: Theme) -> El {
    let mut bar = row().gap(8.);
    if offset > 0 {
        bar = bar.child(action("earlier", "Previous 40", p, |s, _| {
            s.studio.offset = s.studio.offset.saturating_sub(40)
        }))
    }
    if offset + 40 < total {
        bar = bar.child(action("later", "Next 40", p, |s, _| s.studio.offset += 40))
    }
    bar
}
fn queue(s: &State, p: Theme, w: f32) -> El {
    let c = &s.studio;
    if c.jobs.is_empty() {
        return col()
            .w(w)
            .gap(12.)
            .child(heading("Queue", 23., p))
            .child(line("No conversions in the queue.", p));
    }
    let (done, total) = c.run_progress();
    let title = if total == 0 {
        "Queue".to_owned()
    } else {
        format!("Queue  ·  {done} of {total} finished")
    };
    let mut body = col().w(w).gap(11.).child(heading(&title, 23., p))
        .child(line("One conversion runs at a time. Paused items restart from the beginning. You can return to the library.",p));
    if total > 0 {
        let fraction = done as f32 / total as f32;
        body = body.child(
            row()
                .w(w)
                .h(5.)
                .fill(p.line)
                .child(el().h(5.).w(w * fraction).fill(p.accent)),
        );
        let left = c
            .jobs
            .iter()
            .filter(|t| matches!(t.state.as_str(), "running" | "pending"))
            .count();
        if c.seconds > 0. && left > 0 {
            body = body.child(label(
                format!("About {:.0} seconds remaining", left as f64 * c.seconds),
                14.,
                p.soft,
            ))
        }
    }
    for group in [["pause", "resume", "cancel"], ["retry", "clear", ""]] {
        let mut bar = row().gap(4.);
        for cmd in group.into_iter().filter(|c| !c.is_empty()) {
            let title = match cmd {
                "pause" => "Pause all",
                "resume" => "Resume",
                "cancel" => "Cancel all",
                "retry" => "Retry unfinished",
                _ => "Clear finished",
            };
            bar = bar.child(
                action("queue-action", title, p, move |s, _| {
                    s.studio_control(None, cmd)
                })
                .key(format!("queue-{cmd}"))
                .border(1., p.line),
            );
        }
        body = body.child(bar);
    }
    body = body.child(pager(c.offset, c.jobs.len(), p));
    for t in c.jobs.iter().skip(c.offset).take(40) {
        let mut card = col().padding(10.).w_full().fill(p.pane).gap(6.).child(line(
            format!(
                "{}  →  {}  ·  {}",
                t.title,
                t.request.target.to_uppercase(),
                t.state
            ),
            p,
        ));
        if !t.message.is_empty() && t.state != "done" {
            card = card.child(line(&t.message, p))
        }
        let actions: &[&str] = match t.state.as_str() {
            "running" | "pending" => &["pause", "cancel"],
            "paused" => &["resume", "cancel"],
            "failed" | "cancelled" => &["retry"],
            _ => &[],
        };
        let mut bar = row().gap(8.);
        for &cmd in actions {
            let id = t.id.clone();
            bar = bar.child(
                action("task-control", cmd, p, move |s, _| {
                    s.studio_control(Some(id.clone()), cmd)
                })
                .key(format!("{cmd}-{}", t.id)),
            );
        }
        body = body.child(card.child(bar));
    }
    body
}
fn rules(s: &State, p: Theme, w: f32) -> El {
    let mut body=col().w(w).gap(10.).child(heading("On import",24.,p))
        .child(line("Rules are off by default. A rule applies these settings to future imports of this format.",p));
    if s.studio.source.is_none() && s.studio_from() != s.studio.target {
        body = body.child(primary(
            "rule-on",
            &format!(
                "Enable {} → {}",
                s.studio_from().to_uppercase(),
                s.studio.target.to_uppercase()
            ),
            p,
            |s, _| {
                s.studio_send(Work::Rule(
                    s.studio_from().into(),
                    s.studio.target.clone(),
                    s.studio_settings(),
                ))
            },
        ));
    }
    for (from, to, _) in &s.studio.rules {
        let f = from.clone();
        body = body.child(
            action(
                "disable-rule",
                &format!("Disable {} → {}", from.to_uppercase(), to.to_uppercase()),
                p,
                move |s, _| s.studio_send(Work::Rule(f.clone(), String::new(), json!({}))),
            )
            .key(format!("disable-{from}"))
            .border(1., p.line),
        );
    }
    body
}
pub(super) fn workspace(s: &State, p: Theme, width: f32, _height: f32) -> El {
    let c = &s.studio;
    let w = (width - 36.).clamp(300., if c.page == Page::Preview { 1090. } else { 740. });
    let mut header = row()
        .w_full()
        .h(57.)
        .center_y()
        .gap(8.)
        .px(10.)
        .fill(p.pane)
        .child(action(
            "studio-back",
            if c.busy.is_some() {
                "Cancel"
            } else if c.queue_only || c.page == Page::Start {
                "‹ Library"
            } else {
                "‹ Back"
            },
            p,
            State::studio_back,
        ));
    if width > 510. {
        header = header.child(heading("Conversion", 21., p))
    }
    header = header.child(el().grow(1.));
    if c.busy.is_none() && !c.queue_only {
        header = header
            .child(link("studio-formats", "Formats", Page::Formats, p))
            .child(link("studio-jobs", "Queue", Page::Queue, p));
    }
    let mut body = col().w(w).gap(14.).py(20.);
    if !c.note.is_empty() {
        body = body.child(line(&c.note, p))
    }
    if c.busy.is_none() {
        body = body.child(match c.page {
            Page::Start => start(s, p, w),
            Page::Formats => formats(s, p, w),
            Page::Profiles => profiles(s, p, w),
            Page::Settings if c.category == 2 => col()
                .w(w)
                .gap(18.)
                .child(chapters(s, p, w))
                .child(options::panel(s, p, w)),
            Page::Settings => options::panel(s, p, w),
            Page::Preview => preview(s, p, w),
            Page::Batch => batch(s, p, w),
            Page::Queue => queue(s, p, w),
            Page::Rules => rules(s, p, w),
            Page::Confirm => col()
                .gap(12.)
                .child(heading("Remove this copy?", 24., p))
                .child(line(
                    "The original and all other formats will remain in the library.",
                    p,
                ))
                .child(primary(
                    "confirm-remove",
                    "Remove converted file",
                    p,
                    |s, _| {
                        if let (Some(book), Some(id)) =
                            (s.selected.clone(), s.studio.confirm.take())
                        {
                            s.studio_send(Work::Remove(book, id))
                        }
                    },
                )),
        });
    }
    col().w_full().h_full().fill(p.paper).child(header).child(
        col()
            .w_full()
            .grow(1.)
            .min_h(0.)
            .key("studio-scroll")
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(row().w_full().justify_center().child(body)),
    )
}

pub(super) fn folder(_: &mut State, tx: &mut Tx) {
    tx.open_folder(
        FileDialogOptions {
            title: "Choose comic images".into(),
            add_to_recent: false,
            ..Default::default()
        },
        |_: &mut State, result, tx| {
            if let Ok(Some(dir)) = result {
                let title = dir
                    .file_name()
                    .unwrap_or_default()
                    .to_string_lossy()
                    .to_string();
                tx.save_file(
                    FileDialogOptions {
                        title: "Save new comic archive".into(),
                        file_name: Some(format!("{title}.cbz")),
                        filters: vec![("Comic archive".into(), vec!["cbz".into()])],
                        add_to_recent: false,
                        ..Default::default()
                    },
                    move |s: &mut State, dest, _| {
                        if let Ok(Some(mut path)) = dest {
                            path.set_extension("cbz");
                            s.send(Job::Images(dir, path));
                        }
                    },
                )
            }
        },
    );
}
fn chapters(s: &State, p: Theme, w: f32) -> El {
    let c = &s.studio;
    let mut panel=col().w(w).gap(10.).child(heading("Edit contents",22.,p))
        .child(line("Enter an exact paragraph or heading from the book. Edit the index without changing the original.",p))
        .child(TextInput::new(&c.chapter_input).label("Existing paragraph or title").placeholder("Existing paragraph or title").width(Some(w)).on_edit(|s:&mut State|&mut s.studio.chapter_input).build(&Kit::neutral(p.dark)).key("chapter-text"))
        .child(TextInput::new(&c.chapter_name).label("New index label").placeholder("New index label for Rename").width(Some(w)).on_edit(|s:&mut State|&mut s.studio.chapter_name).build(&Kit::neutral(p.dark)).key("chapter-title"));
    let mut ops = vec![
        ("add", "Add"),
        ("rename", "Rename"),
        ("remove", "Remove"),
        ("level", "Nest"),
    ];
    if matches!(s.studio_from(), "txt" | "pdf") {
        ops.extend([("split", "Split before"), ("join", "Join")]);
    }
    for group in ops.chunks(3) {
        let mut bar = row().gap(5.);
        for &(op, title) in group {
            bar = bar.child(
                action("edit-chapter", title, p, move |s, tx| {
                    let c = &mut s.studio;
                    let source = c.chapter_input.text.trim();
                    if source.is_empty() || op == "rename" && c.chapter_name.text.trim().is_empty()
                    {
                        c.note = "Enter the source text and a new label for rename.".into();
                        tx.focus("chapter-text", true);
                        return;
                    }
                    let mut edit = json!({"op":op,"text":source});
                    if op == "rename" {
                        edit["title"] = json!(c.chapter_name.text.trim());
                    }
                    if op == "level" {
                        edit["level"] = json!(2);
                    }
                    if !c.options["chapters"].is_array() {
                        c.options["chapters"] = json!([]);
                    }
                    if let Some(items) = c.options["chapters"].as_array_mut() {
                        items.push(edit);
                    }
                    c.options["headings"] = json!(true);
                    c.chapter_input = Default::default();
                    c.chapter_name = Default::default();
                    c.note = "Edit added. Preview to check the new contents.".into();
                    tx.announce(c.note.clone(), rune::LiveRegion::Polite);
                })
                .key(format!("chapter-{op}"))
                .border(1., p.line),
            );
        }
        panel = panel.child(bar);
    }
    if let Some(items) = c.options["chapters"].as_array() {
        for (i, item) in items.iter().enumerate() {
            panel = panel.child(
                action(
                    "undo-edit",
                    &format!(
                        "Undo {} · {}",
                        item["op"].as_str().unwrap_or_default(),
                        item["text"].as_str().unwrap_or_default()
                    ),
                    p,
                    move |s, _| {
                        if let Some(items) = s.studio.options["chapters"].as_array_mut()
                            && i < items.len()
                        {
                            items.remove(i);
                        }
                    },
                )
                .key(format!("undo-edit-{i}"))
                .w_full(),
            );
        }
    }
    panel
}
