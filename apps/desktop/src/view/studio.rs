//! A short default path, with more detailed controls one level down.
use super::*;
use crate::studio::{Page, Work};
use hanni_desktop::catalog::advanced::{PROFILES, Request, targets};
use serde_json::{Value, json};

impl State {
    pub fn studio_settings(&self) -> Value {
        let c = &self.studio;
        let mut settings = options::collect(&c.options, &c.fields);
        if !c.multiple
            && let Some(obj) = settings.as_object_mut()
        {
            obj.remove("skip_existing");
        }
        options::Scope::new(self).filter(settings)
    }
    /// The books to choose from: the ones selected in the library, or all it shows.
    fn batch_books(&self) -> Vec<&LibraryBook> {
        if self.studio.chosen.is_empty() {
            return self.visible.iter().map(|&i| &self.books[i]).collect();
        }
        let chosen = |b: &&LibraryBook| self.studio.chosen.contains(&b.id);
        self.books.iter().filter(chosen).collect()
    }
    pub(super) fn compatible_books<'a>(
        &'a self,
        target: &'a str,
    ) -> impl Iterator<Item = &'a LibraryBook> {
        self.batch_books()
            .into_iter()
            .filter(move |b| targets(&b.format).contains(&target))
    }
    fn output_formats(&self) -> Vec<&'static str> {
        if !self.studio.multiple {
            return targets(self.studio_from());
        }
        // Batch jobs always read originals, including books of other formats.
        let mut seen = std::collections::HashSet::new();
        let mut formats = Vec::new();
        for b in self.batch_books() {
            let from = b.format.as_str();
            if seen.insert(from) {
                for ext in targets(from) {
                    if !formats.contains(&ext) {
                        formats.push(ext);
                    }
                }
            }
        }
        formats
    }
    fn set_output(&mut self, target: &str) {
        if self.studio.target != target {
            self.studio.target = target.into();
            self.studio.offset = 0;
            // The selection of the library stays, for when the format changes again.
            if !self.studio.batch.is_empty() && self.studio.chosen.is_empty() {
                self.studio.batch = self
                    .compatible_books(target)
                    .filter(|b| self.studio.batch.contains(&b.id))
                    .map(|b| b.id.clone())
                    .collect();
            }
        }
    }
    fn apply_profile(&mut self, mut opts: Value, tx: &mut Tx) {
        let id = opts["profile"].as_str().unwrap_or("original");
        let formats = self.output_formats();
        let target = opts["target"]
            .as_str()
            .or_else(|| PROFILES.iter().find(|p| p.0 == id).map(|p| p.2));
        if let Some(t) = target.filter(|t| formats.contains(t)) {
            self.set_output(t);
        }
        if let Some(o) = opts.as_object_mut() {
            o.remove("target");
        }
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
    if bytes < 1024 {
        return format!("{bytes} B");
    }
    if bytes >= 1048576 {
        format!("{:.2} MiB", bytes as f64 / 1048576.)
    } else {
        format!("{:.1} KiB", bytes as f64 / 1024.)
    }
}
fn output_picker(s: &State, p: Theme, w: f32, layer: &mut Vec<El>) -> El {
    use rune_kit::{Menu, MenuItem};
    let c = &s.studio;
    let trigger = row()
        .key("output-format")
        .role("button")
        .label(format!("Output format: {}", c.target.to_uppercase()))
        .focusable(true)
        .press_on_return()
        .focus_ring(2., -2., p.focus)
        .w(w)
        .h(42.)
        .px(13.)
        .center_y()
        .radius(5.)
        .fill(p.pane)
        .border(
            1.,
            if c.outputs.is_open() {
                p.accent
            } else {
                p.line
            },
        )
        .hover(p.selected)
        .child(label(c.target.to_uppercase(), 16., p.accent).grow(1.))
        .child(label("▾", 15., p.soft));
    let mut menu = Menu::new("studio-output")
        .label("Output format")
        .trigger(trigger)
        .open_state(&c.outputs, |s: &mut State| &mut s.studio.outputs)
        .standard()
        .min_width(w)
        .surface_fill(p.paper)
        .border_color(p.line);
    if !c.outputs.is_open() {
        return menu.build_trigger(&kit(p));
    }
    for ext in s.output_formats() {
        menu = menu.item(
            MenuItem::new(ext.to_uppercase())
                .key(format!("target-{ext}"))
                .selected(c.target == ext)
                .on_select_tx(move |s: &mut State, tx| {
                    s.set_output(ext);
                    s.studio.note.clear();
                    tx.announce(
                        format!("{} selected", ext.to_uppercase()),
                        rune::LiveRegion::Polite,
                    );
                }),
        );
    }
    menu.build(&kit(p), layer)
}

fn start(s: &State, p: Theme, w: f32, layer: &mut Vec<El>, wide: bool) -> El {
    let c = &s.studio;
    let from = s.studio_from();
    let opts = &c.options;
    let scope = options::Scope::new(s);
    let profile = PROFILES
        .iter()
        .find(|x| Some(x.0) == opts["profile"].as_str())
        .map_or("Keep original styling", |x| x.1);
    let mut modes = row().padding(3.).radius(7.).fill(p.pane).border(1., p.line);
    for (multiple, key, name) in [
        (false, "studio-single", "One book"),
        (true, "studio-batch", "Multiple books"),
    ] {
        let selected = c.multiple == multiple;
        modes = modes.child(
            button(key, name, p, move |s, _| {
                if s.studio.multiple != multiple {
                    s.studio.live = Default::default();
                    s.studio.advanced = false;
                    s.studio.inspector = false;
                }
                s.studio.multiple = multiple;
                s.studio.offset = 0;
                let formats = s.output_formats();
                if !formats.contains(&s.studio.target.as_str())
                    && let Some(first) = formats.first()
                {
                    s.set_output(first);
                }
            })
            .w((w.min(314.) - 8.) / 2.)
            .fill(if selected { p.selected } else { p.pane })
            .description(if selected {
                "Selected"
            } else {
                "Switch conversion mode"
            })
            .child(label(name, 14., if selected { p.accent } else { p.soft })),
        );
    }
    let mut body = col().w(w).gap(20.).child(row().child(modes));
    if !c.multiple
        && let Some(b) = s.current()
    {
        let source = format!(
            "{}  ·  {}",
            from.to_uppercase(),
            if c.source.is_some() {
                "Copy"
            } else {
                "Original"
            }
        );
        let mut info = col()
            .w(w - 80.)
            .gap(5.)
            .child(heading(&b.title, 25., p).wrap_anywhere().w_full());
        if !b.author.is_empty() {
            info = info.child(label(author(b), 15., p.soft));
        }
        info = info.child(
            row().child(
                button("studio-source", "Choose source file", p, |s, tx| {
                    s.studio_page(Page::Formats, tx)
                })
                .px(5.)
                .h(30.)
                .gap(8.)
                .description(source.clone())
                .child(label(source, 14., p.accent))
                .child(label("›", 17., p.accent)),
            ),
        );
        body = body.child(
            row()
                .center_y()
                .gap(17.)
                .child(cover(s, b, 63., p))
                .child(info),
        );
    }
    let side_by_side = w >= 402.;
    let field = if side_by_side { (w - 16.) / 2. } else { w };
    let output = col()
        .w(field)
        .gap(7.)
        .child(label("Output format", 14., p.soft))
        .child(output_picker(s, p, field, layer));
    let device = col()
        .w(field)
        .gap(7.)
        .child(label("Device profile", 14., p.soft))
        .child(
            button("profiles", profile, p, |s, tx| {
                s.studio_page(Page::Profiles, tx)
            })
            .w(field)
            .h(42.)
            .px(13.)
            .border(1., p.line)
            .fill(p.pane)
            .child(label(profile, 15., p.ink).grow(1.).min_w(0.).shrink())
            .child(label("›", 18., p.soft)),
        );
    let fields = if side_by_side { row() } else { col() };
    body = body.child(fields.gap(16.).child(output).child(device));
    if c.target == "epub" && scope.has_pdf() {
        body = body.child(
            action(
                "fixed",
                if opts["fixed"] == true {
                    "PDF: Fixed pages · Switch to reflow"
                } else {
                    "PDF: Reflow text · Keep fixed pages"
                },
                p,
                |s, _| s.studio.options["fixed"] = json!(s.studio.options["fixed"] != true),
            )
            .border(1., p.line),
        );
    }
    if c.multiple && wide {
        body = body.child(
            button("advanced", "Customize conversion", p, |s, tx| {
                s.studio.inspector = !s.studio.inspector;
                if s.studio.inspector {
                    tx.focus("close-inspector", true);
                } else {
                    s.studio.advanced = false;
                }
            })
            .w(w)
            .h(42.)
            .gap(8.)
            .border(1., p.line)
            .fill(if c.inspector { p.selected } else { p.pane })
            .child(label("Customize conversion", 15., p.ink).grow(1.))
            .child(label(
                if c.inspector {
                    "Hide  ‹"
                } else {
                    "Show  ›"
                },
                14.,
                p.accent,
            )),
        );
    } else {
        body = body.child(settings(s, p, w, &scope));
    }
    if c.multiple {
        body = body.child(batch(s, p, w, options::validation(s, p, &scope)));
    }
    body
}

fn settings(s: &State, p: Theme, w: f32, scope: &options::Scope<'_>) -> El {
    let c = &s.studio;
    let mut tools = if w >= 380. { row() } else { col() };
    if !c.multiple {
        tools = tools.child(
            button("studio-rules", "Automatic conversions", p, |s, tx| {
                s.studio.show_rules = !s.studio.show_rules;
                if s.studio.show_rules {
                    tx.scroll_into_view("import-rules");
                }
            })
            .gap(6.)
            .description(if c.show_rules {
                "Expanded"
            } else {
                "Collapsed"
            })
            .child(label(if c.show_rules { "▾" } else { "▸" }, 14., p.soft))
            .child(label("Automatic conversions", 14., p.ink)),
        );
    }
    tools = tools.child(el().grow(1.)).child(action(
        "studio-reset",
        "Reset all settings",
        p,
        |s, tx| {
            s.studio.chapter_input = Default::default();
            s.studio.chapter_name = Default::default();
            s.apply_profile(json!({}), tx)
        },
    ));
    let mut advanced = col()
        .key("advanced-body")
        .w(w)
        .gap(10.)
        .child(options::accordion(s, p, w, scope))
        .child(tools);
    if !c.multiple && c.show_rules {
        advanced = advanced.child(rules(s, p, w).key("import-rules"));
    }
    advanced
}
fn single_actions(c: &crate::studio::Studio, p: Theme, w: f32, wide: bool) -> El {
    let actions = row()
        .gap(10.)
        .child(
            action(
                "studio-preview",
                if wide { "Compare" } else { "Preview" },
                p,
                State::studio_preview,
            )
            .border(1., p.line)
            .h(40.)
            .px(16.),
        )
        .child(
            primary(
                "studio-create",
                &format!("Convert to {}", c.target.to_uppercase()),
                p,
                |s, tx| {
                    if let Some(book) = s.selected.clone() {
                        s.studio.live = Default::default();
                        let req = Request {
                            book,
                            source: s.studio.source.clone(),
                            target: s.studio.target.clone(),
                            options: s.studio_settings(),
                        };
                        s.studio_send(Work::Enqueue(vec![req]));
                        tx.instant();
                    }
                },
            )
            .h(40.)
            .px(16.),
        );
    let footer = if w >= 570. { row().center_y() } else { col() };
    footer
        .w(w)
        .gap(14.)
        .child(
            text("Saves a new copy and keeps the original.")
                .font(TextStyle::new(14., 450.))
                .color(p.soft)
                .w(if w >= 570. { w - 300. } else { w })
                .wrap_anywhere(),
        )
        .child(row().grow(1.).child(el().grow(1.)).child(actions))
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
            let expanded = s.studio.file_details.as_ref() == Some(&id);
            let file = id.clone();
            let warnings = info["report"]["warnings"].as_array().map_or(0, Vec::len);
            let name = if warnings == 0 {
                "Conversion details".into()
            } else {
                format!("Details · {}", count(warnings, "warning"))
            };
            card = card.child(
                button("file-details", &name, p, move |s, _| {
                    s.studio.file_details = (!expanded).then(|| file.clone())
                })
                .key(format!("file-details-{i}"))
                .gap(6.)
                .px(2.)
                .h(28.)
                .child(label(if expanded { "▾" } else { "▸" }, 14., p.soft))
                .child(label(name, 14., if warnings > 0 { p.rust } else { p.soft }).grow(1.)),
            );
        }
        if let Some(info) = &a.info
            && s.studio.file_details.as_ref() == Some(&id)
        {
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
                    s.studio.multiple = false;
                    s.studio.inspector = false;
                    s.studio.source = source.clone();
                    let targets = targets(s.studio_from());
                    if !targets.contains(&s.studio.target.as_str())
                        && let Some(first) = targets.first()
                    {
                        s.set_output(first)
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
                        s.open_reading(req, tx);
                    }
                })
                .key(format!("read-file-{i}")),
            );
        }
        let source_actions = bar;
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
                    s.studio.note.clear();
                    s.studio.confirm = Some(id.clone());
                    s.studio_page(Page::Confirm, tx);
                })
                .key(format!("remove-file-{i}")),
            );
        }
        let actions = if w >= 490. { row().center_y() } else { col() };
        body = body.child(
            card.child(
                actions
                    .gap(4.)
                    .child(source_actions)
                    .child(el().grow(1.))
                    .child(bar),
            ),
        );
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
    let mut body=col().w(w).gap(10.).child(heading("Device profiles",24.,p))
        .child(line("Choose a preset to replace the current settings. The format changes only when supported.",p));
    if !s.studio.profiles.is_empty() {
        body = body.child(label("Saved presets", 15., p.accent));
        for (i, (name, opt)) in s.studio.profiles.iter().enumerate() {
            let o = opt.clone();
            body = body.child(
                button("my-profile", name, p, move |s, tx| {
                    s.apply_profile(o.clone(), tx)
                })
                .key(format!("my-profile-{i}"))
                .fill(p.pane)
                .child(label(name, 15., p.ink).min_w(0.).shrink().grow(1.))
                .child(label(
                    opt["target"].as_str().unwrap_or_default().to_uppercase(),
                    14.,
                    p.soft,
                )),
            );
        }
    }
    let formats = s.output_formats();
    for (title, ids) in [
        ("General", &["original", "custom"][..]),
        (
            "E-readers",
            &[
                "paperwhite",
                "kindle",
                "scribe",
                "clara",
                "libra",
                "pocketbook",
            ],
        ),
        ("Screens & print", &["android", "ios", "desktop", "print"]),
    ] {
        body = body.child(label(title, 15., p.accent));
        let columns = if w >= 610. { 2 } else { 1 };
        for group in ids.chunks(columns) {
            let mut r = row().gap(10.);
            for &entry in group {
                let Some(&(id, name, to, x, y, gray)) = PROFILES.iter().find(|a| a.0 == entry)
                else {
                    continue;
                };
                let target = if formats.contains(&to) {
                    to
                } else {
                    &s.studio.target
                };
                let mut desc = target.to_uppercase();
                if x > 0 {
                    desc += &format!("  ·  {x} × {y}");
                }
                if gray {
                    desc += "  ·  Grayscale";
                }
                let on = s.studio.options["profile"] == id;
                r = r.child(
                    button("profile", name, p, move |s, tx| {
                        s.apply_profile(json!({"profile":id,"target":to}), tx)
                    })
                    .key(format!("profile-{id}"))
                    .description(desc.clone())
                    .w((w + 10.) / columns as f32 - 10.)
                    .h(58.)
                    .px(12.)
                    .fill(if on { p.selected } else { p.pane })
                    .child(
                        col()
                            .grow(1.)
                            .min_w(0.)
                            .shrink()
                            .gap(4.)
                            .child(label(name, 15., p.ink))
                            .child(label(desc, 13., p.soft)),
                    )
                    .child(label(if on { "✓" } else { "›" }, 16., p.accent)),
                );
            }
            body = body.child(r);
        }
    }
    let save = if w >= 460. { row().center_y() } else { col() };
    body.child(el().h(1.).fill(p.line))
        .child(label("Save a preset", 15., p.accent))
        .child(
            save.gap(10.)
                .child(
                    TextInput::new(&s.studio.name)
                        .label("Profile name")
                        .placeholder("Name this preset")
                        .width(Some(if w >= 460. { w - 200. } else { w }))
                        .on_edit(|s: &mut State| &mut s.studio.name)
                        .build(&kit(p))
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
                )),
        )
}
fn count(n: usize, unit: &str) -> String {
    format!("{n} {unit}{}", if n == 1 { "" } else { "s" })
}

fn preview(s: &State, p: Theme, w: f32, height: f32) -> El {
    let c = &s.studio;
    let mut body = col().w(w).gap(16.);
    let Some(v) = &c.preview else { return body };
    let total = if c.visual {
        c.proof.iter().flatten().map(|(_, n)| *n).max().unwrap_or(1)
    } else {
        v.before
            .sample
            .chars()
            .count()
            .max(v.after.sample.chars().count())
            .div_ceil(640)
            .max(1)
    };
    let mut modes = row().gap(4.);
    for (visual, name) in [(false, "Text"), (true, "Rendered pages")] {
        let selected = visual == c.visual;
        modes = modes.child(
            button(
                if selected {
                    "active-comparison"
                } else {
                    "compare"
                },
                name,
                p,
                move |s, tx| {
                    if s.studio.visual == visual {
                        return;
                    }
                    if visual {
                        s.studio_render(0, tx)
                    } else {
                        s.studio.visual = false;
                        s.studio.preview_page = 0;
                        s.studio.note.clear();
                        tx.focus("active-comparison", true);
                    }
                },
            )
            .description(if selected { "Selected" } else { "Compare" })
            .fill(if selected { p.selected } else { p.pane })
            .child(label(name, 14., if selected { p.accent } else { p.ink })),
        );
    }
    let mut controls = if w > 535. {
        row().center_y()
    } else {
        col().gap(8.)
    };
    controls = controls.child(modes);
    if total > 1 {
        let mut bar = row().gap(6.).center_y();
        if c.preview_page > 0 {
            bar = bar.child(action("prev-proof", "Previous", p, |s, tx| {
                if s.studio.visual {
                    s.studio_render(s.studio.preview_page - 1, tx)
                } else {
                    s.studio.preview_page -= 1
                }
            }));
        }
        bar = bar.child(label(
            format!("{} / {total}", c.preview_page + 1),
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
            }));
        }
        controls = controls.child(el().grow(1.)).child(bar);
    }
    body = body.child(controls);
    let wide = w >= 640.;
    let pw = if wide { (w - 14.) / 2. } else { w };
    let mut panes = if wide { row() } else { col() }.gap(14.);
    for (side, (title, format, report, bytes)) in [
        ("Source", &v.source_format, &v.before, v.source_size),
        ("Result", &c.target, &v.after, v.after.size),
    ]
    .into_iter()
    .enumerate()
    {
        let unit = if matches!(format.as_str(), "pdf" | "cbz" | "cbr") {
            "page"
        } else {
            "chapter"
        };
        let stats = format!(
            "{}  ·  {}  ·  {}",
            count(report.words, "word"),
            count(report.chapters, unit),
            count(report.images, "image")
        );
        let mut pane = col()
            .w(pw)
            .padding(14.)
            .gap(10.)
            .radius(6.)
            .fill(p.pane)
            .child(
                row()
                    .w_full()
                    .center_y()
                    .gap(8.)
                    .child(heading(title, 21., p))
                    .child(label(format.to_uppercase(), 14., p.accent))
                    .child(el().grow(1.))
                    .child(label(size(bytes), 13., p.soft)),
            )
            .child(
                text(stats)
                    .font(TextStyle::new(14., 450.))
                    .color(p.soft)
                    .w_full()
                    .wrap_anywhere(),
            )
            .child(el().h(1.).fill(p.line));
        if c.visual {
            if let Some((image, n)) = &c.proof[side] {
                pane = pane
                    .child(label(
                        format!("Page {} of {n}", c.preview_page + 1),
                        13.,
                        p.soft,
                    ))
                    .child(
                        el().size(
                            pw - 28.,
                            ((pw - 28.) * 4. / 3.).min((height - 310.).max(270.)),
                        )
                        .pixels_fit(image, SurfaceFit::Fit),
                    );
            } else {
                pane = pane.child(line("No rendered page available on this side.", p));
            }
        } else {
            let sample = report
                .sample
                .chars()
                .skip(c.preview_page * 640)
                .take(640)
                .collect::<String>();
            pane = pane.child(line(
                if sample.is_empty() {
                    "No sample text on this page.".into()
                } else {
                    sample
                },
                p,
            ));
        }
        panes = panes.child(pane);
    }
    body = body.child(panes);
    if !v.after.warnings.is_empty() {
        body = body.child(label("Review before saving", 15., p.rust));
        let mut notes = col().w_full().gap(6.);
        for warn in &v.after.warnings {
            notes = notes.child(
                row()
                    .gap(8.)
                    .child(label("•", 15., p.rust))
                    .child(line(warn, p).w(w - 20.)),
            );
        }
        body = body.child(notes);
    }
    if v.changes.is_object() {
        let r = &v.changes;
        let mut details = col().w_full().gap(8.).child(
            button("show-changes", "Conversion details", p, |s, _| {
                s.studio.show_changes = !s.studio.show_changes
            })
            .gap(8.)
            .fill(p.pane)
            .description(if c.show_changes {
                "Expanded"
            } else {
                "Collapsed"
            })
            .child(label(if c.show_changes { "▾" } else { "▸" }, 15., p.soft))
            .child(label("Conversion details", 15., p.ink).grow(1.)),
        );
        if c.show_changes {
            for (name, value) in [
                ("Replacements", &r["replaced"]),
                ("Joined words", &r["dehyphenated"]),
                ("Removed headers", &r["removed"]["headers"]),
                ("Removed page numbers", &r["removed"]["numbers"]),
            ] {
                if let Some(n) = value.as_u64() {
                    details = details.child(
                        row()
                            .w_full()
                            .child(label(name, 14., p.soft).grow(1.))
                            .child(label(n.to_string(), 14., p.ink)),
                    );
                }
            }
            if let Some(chapters) = r["chapters"].as_array() {
                let list = chapters
                    .iter()
                    .take(20)
                    .filter_map(|x| x["title"].as_str())
                    .collect::<Vec<_>>()
                    .join("  ·  ");
                if !list.is_empty() {
                    details = details.child(line(list, p));
                }
            }
        }
        body = body.child(details);
    }
    body
}
fn batch(s: &State, p: Theme, w: f32, issue: Option<El>) -> El {
    let c = &s.studio;
    let list = s.compatible_books(&c.target).collect::<Vec<_>>();
    let count = list.iter().filter(|b| c.batch.contains(&b.id)).count();
    let mut body = col().w(w).gap(10.);
    let mut title = if w >= 390. { row().center_y() } else { col() };
    title = title
        .child(heading("Choose books", 22., p))
        .child(el().grow(1.))
        .child(
            row()
                .gap(4.)
                .child(action("select-all", "Select all", p, |s, _| {
                    s.studio.batch = s
                        .compatible_books(&s.studio.target)
                        .map(|b| b.id.clone())
                        .collect();
                }))
                .child(action("clear-all", "Clear", p, |s, _| {
                    s.studio.batch.clear()
                })),
        );
    body = body.child(title);
    if list.is_empty() {
        return body.child(line(
            "None of these books can become this format. Choose another output format.",
            p,
        ));
    }
    let left = s.batch_books().len() - list.len();
    if left > 0 && !c.chosen.is_empty() {
        body = body.child(line(
            format!(
                "{} cannot become {} and will be left out.",
                organize::books_count(left),
                c.target.to_uppercase()
            ),
            p,
        ));
    }
    let skip = c.options["skip_existing"] != false;
    let skip_button = button("skip", "Skip existing formats", p, move |s, _| {
        s.studio.options["skip_existing"] = json!(!skip)
    })
    .description(if skip { "Checked" } else { "Unchecked" })
    .gap(8.)
    .child(
        el().size(17., 17.)
            .radius(4.)
            .border(1., if skip { p.accent } else { p.line })
            .fill(if skip { p.accent } else { p.paper })
            .center()
            .child(label(if skip { "✓" } else { "" }, 13., p.on)),
    )
    .child(label("Skip existing formats", 14., p.ink));
    let enqueue = if count == 0 || issue.is_some() {
        row()
            .h(36.)
            .px(10.)
            .center()
            .radius(5.)
            .fill(p.pane)
            .child(label("Queue books", 15., p.soft))
    } else {
        let name = if count == 1 {
            "Queue 1 book".into()
        } else {
            format!("Queue {count} books")
        };
        primary("enqueue", &name, p, |s, _| {
            let mut opts = s.studio_settings();
            if opts["skip_existing"].is_null() {
                opts["skip_existing"] = json!(true)
            }
            let items = s
                .compatible_books(&s.studio.target)
                .filter(|b| s.studio.batch.contains(&b.id))
                .map(|b| Request {
                    book: b.id.clone(),
                    source: None,
                    target: s.studio.target.clone(),
                    options: options::for_book(&b.format, &s.studio.target, &opts),
                })
                .collect();
            s.studio_send(Work::Enqueue(items))
        })
    };
    let actions = if w >= 410. {
        row().center_y()
    } else {
        col().gap(6.)
    };
    body = body
        .child(
            text("Only compatible books are shown. Each conversion uses the original file.")
                .font(TextStyle::new(14., 450.))
                .color(p.soft)
                .w_full()
                .wrap_anywhere(),
        )
        .child(
            actions
                .child(skip_button)
                .child(el().grow(1.))
                .child(enqueue),
        );
    if let Some(issue) = issue {
        body = body.child(issue);
    }
    if list.len() > 40 {
        body = body.child(pager(c.offset, list.len(), p));
    }
    for b in list.into_iter().skip(c.offset).take(40) {
        let id = b.id.clone();
        let on = c.batch.contains(&id);
        body = body.child(
            button("batch-item", &b.title, p, move |s, _| {
                if !s.studio.batch.remove(&id) {
                    s.studio.batch.insert(id.clone());
                }
            })
            .key(format!("batch-{}", b.id))
            .w_full()
            .gap(10.)
            .h(44.)
            .description(format!(
                "{}, {}",
                b.format.to_uppercase(),
                if on { "Selected" } else { "Not selected" }
            ))
            .fill(if on { p.selected } else { p.pane })
            .child(
                label(
                    if on { "✓" } else { "○" },
                    16.,
                    if on { p.accent } else { p.soft },
                )
                .w(16.),
            )
            .child(label(&b.title, 15., p.ink).grow(1.).min_w(0.).shrink())
            .child(label(b.format.to_uppercase(), 13., p.soft)),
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
    let mut body = col().w(w).gap(11.).child(heading(&title, 23., p));
    if total > 0 {
        body = body.child(line(
            "One conversion runs at a time. Paused items restart from the beginning.",
            p,
        ));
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
    let has = |states: &[&str]| c.jobs.iter().any(|t| states.contains(&t.state.as_str()));
    let mut controls = Vec::new();
    if has(&["pending", "running"]) {
        controls.push(("pause", "Pause all"));
    }
    if has(&["paused"]) {
        controls.push(("resume", "Resume"));
    }
    if total > 0 {
        controls.push(("cancel", "Cancel all"));
    }
    if has(&["failed", "cancelled", "skipped"]) {
        controls.push(("retry", "Retry unfinished"));
    }
    if has(&["done", "skipped", "failed", "cancelled"]) {
        controls.push(("clear", "Clear finished"));
    }
    for group in controls.chunks(if w >= 630. {
        5
    } else if w >= 435. {
        3
    } else {
        2
    }) {
        let mut bar = row().gap(4.);
        for &(cmd, title) in group {
            bar = bar.child(
                action("queue-action", title, p, move |s, _| {
                    s.studio_control(None, cmd)
                })
                .key(format!("queue-{cmd}"))
                .px(7.)
                .border(1., p.line),
            );
        }
        body = body.child(bar);
    }
    if c.jobs.len() > 40 {
        body = body.child(pager(c.offset, c.jobs.len(), p));
    }
    for t in c.jobs.iter().skip(c.offset).take(40) {
        let (state, color) = match t.state.as_str() {
            "running" => ("Converting", p.accent),
            "paused" => ("Paused", p.rust),
            "failed" => ("Failed", p.rust),
            "done" => ("Finished", p.accent),
            "pending" => ("Waiting", p.soft),
            "cancelled" => ("Cancelled", p.soft),
            _ => ("Skipped", p.soft),
        };
        let mut card = col()
            .padding(12.)
            .w_full()
            .fill(p.pane)
            .radius(5.)
            .gap(6.)
            .child(
                row()
                    .w_full()
                    .gap(12.)
                    .center_y()
                    .child(
                        text(t.title.clone())
                            .font(TextStyle::new(16., 500.))
                            .color(p.ink)
                            .grow(1.)
                            .shrink()
                            .min_w(0.)
                            .wrap_anywhere(),
                    )
                    .child(label(t.request.target.to_uppercase(), 14., p.soft)),
            )
            .child(label(state, 14., color));
        if !t.message.is_empty() && t.state != "done" {
            card = card.child(line(&t.message, p));
        }
        let actions: &[(&str, &str)] = match t.state.as_str() {
            "running" | "pending" => &[("pause", "Pause"), ("cancel", "Cancel")],
            "paused" => &[("resume", "Resume"), ("cancel", "Cancel")],
            "failed" | "cancelled" | "skipped" => &[("retry", "Retry")],
            _ => &[],
        };
        if !actions.is_empty() {
            let mut bar = row().gap(8.);
            for &(cmd, title) in actions {
                let id = t.id.clone();
                bar = bar.child(
                    action("task-control", title, p, move |s, _| {
                        s.studio_control(Some(id.clone()), cmd)
                    })
                    .label(format!("{title} {}", t.title))
                    .key(format!("{cmd}-{}", t.id))
                    .border(1., p.line),
                );
            }
            card = card.child(bar);
        }
        body = body.child(card);
    }
    body
}
fn rules(s: &State, p: Theme, w: f32) -> El {
    let mut body = col()
        .w(w)
        .gap(12.)
        .child(line("Use these settings for future imports only.", p));
    let existing = s
        .studio
        .rules
        .iter()
        .find(|(from, _, _)| from == s.studio_from());
    if options::validation(s, p, &options::Scope::new(s)).is_some() {
        body = body.child(line(
            "Correct the highlighted settings before enabling a rule.",
            p,
        ));
    } else if s.studio.source.is_none() && s.studio_from() != s.studio.target {
        if let Some((from, to, _)) = existing {
            body = body.child(line(
                format!(
                    "Updating replaces the current {} → {} rule.",
                    from.to_uppercase(),
                    to.to_uppercase()
                ),
                p,
            ));
        }
        body = body.child(primary(
            "rule-on",
            &format!(
                "{} {} → {}",
                if existing.is_some() {
                    "Update"
                } else {
                    "Enable"
                },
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
    } else {
        body = body.child(line(
            "Choose an original file and a different output format to create a rule.",
            p,
        ));
    }
    body = body.child(el().h(1.).fill(p.line)).child(label(
        if s.studio.rules.is_empty() {
            "No active rules"
        } else {
            "Active rules"
        },
        15.,
        p.soft,
    ));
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
fn confirm_remove(s: &State, p: Theme, w: f32) -> El {
    let Some((index, asset)) = s
        .studio
        .assets
        .iter()
        .enumerate()
        .find(|(_, a)| !a.original && Some(&a.id) == s.studio.confirm.as_ref())
    else {
        return line(
            "This copy is no longer available. Go back to review the remaining files.",
            p,
        );
    };
    let title = s.current().map_or("This edition", |b| b.title.as_str());
    col()
        .gap(14.)
        .w(w)
        .child(heading("Remove this copy?", 24., p))
        .child(line(title, p))
        .child(label(
            format!(
                "{}  ·  Copy {index}  ·  {}",
                asset.format.to_uppercase(),
                size(asset.size)
            ),
            15.,
            p.soft,
        ))
        .child(line(
            "The original and other copies will stay in your library.",
            p,
        ))
        .child(
            row()
                .gap(10.)
                .child(action("cancel-remove", "Cancel", p, State::studio_back).border(1., p.line))
                .child(
                    button("confirm-remove", "Remove copy", p, |s, _| {
                        if let (Some(book), Some(id)) =
                            (s.selected.clone(), s.studio.confirm.clone())
                        {
                            s.studio_send(Work::Remove(book, id));
                        }
                    })
                    .border(1., p.rust)
                    .child(label("Remove copy", 14., p.rust)),
                ),
        )
}
fn inspector(s: &State, p: Theme, w: f32) -> El {
    let inner = w - 40.;
    col()
        .key("inspector")
        .w(w)
        .h_full()
        .px(20.)
        .child(
            row()
                .w(inner)
                .h(68.)
                .center_y()
                .child(heading("Customize conversion", 22., p))
                .child(el().grow(1.))
                .child(
                    action("close-inspector", "×", p, |s, tx| {
                        s.studio.inspector = false;
                        s.studio.advanced = false;
                        tx.focus("advanced", true);
                    })
                    .label("Close settings"),
                ),
        )
        .child(
            col()
                .key("inspector-scroll")
                .w(inner)
                .grow(1.)
                .min_h(0.)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(settings(s, p, inner, &options::Scope::new(s)).pb(20.)),
        )
}

// Only mount a new preview request when the effective settings change. Text
// editing, validation and scrolling never wait for the decoder.
fn live_preview(s: &State, p: Theme, w: f32, valid: bool) -> El {
    use std::hash::{DefaultHasher, Hash, Hasher};
    let c = &s.studio;
    let live = &c.live;
    let mut caption = c.target.to_uppercase();
    if let Some(profile) = PROFILES
        .iter()
        .find(|v| c.options["profile"] == v.0 && v.3 > 0)
    {
        caption += &format!("  ·  {}", profile.1);
    }
    let inner = w - 40.;
    let mut pane = col()
        .key("live-pane")
        .w(w)
        .h_full()
        .px(20.)
        .pb(12.)
        .gap(8.)
        .fill(p.pane)
        .child(
            row()
                .h(56.)
                .w(inner)
                .center_y()
                .child(heading("Preview", 22., p))
                .child(el().grow(1.))
                .child(label(caption, 14., p.soft)),
        );
    let mut area = col().w(inner).grow(1.).min_h(0.).center();
    let Some(req) = s.preview_request().filter(|_| valid) else {
        return pane
            .child(area.child(line("Check your settings to update the preview.", p)))
            .child(
                el().key("invalid-preview")
                    .on_mount(|s: &mut State, _| s.studio.live = Default::default()),
            );
    };
    let mut hash = DefaultHasher::new();
    req.book.hash(&mut hash);
    req.target.hash(&mut hash);
    req.source.hash(&mut hash);
    req.options.hash(&mut hash);
    let key = hash.finish();
    pane = pane.child(
        el().key(format!("live-{key}"))
            .on_mount(move |s: &mut State, _| {
                s.update_live(key, req.clone());
            }),
    );
    if live.key == Some(key)
        && let Some(first) = &live.first
    {
        return pane
            .child(
                area.child(
                    el().w(inner)
                        .grow(1.)
                        .min_h(0.)
                        .pixels_fit(first, SurfaceFit::Fit),
                ),
            )
            .child(row().w(inner).h(38.).center().child(label(
                "Page 1 · Counting pages…",
                14.,
                p.soft,
            )));
    }
    if live.key != Some(key) || live.prepared.is_none() && live.error.is_none() {
        return pane.child(area.child(label("Updating preview…", 15., p.soft)));
    }
    if let Some(err) = &live.error {
        return pane.child(area.gap(12.).child(line(err, p)).child(action(
            "retry-proof",
            "Try again",
            p,
            move |s, _| {
                if let Some(req) = s.preview_request() {
                    s.studio.live = Default::default();
                    s.update_live(key, req);
                }
            },
        )));
    }
    let mut bar = row().w(inner).center_y().justify_center().gap(10.);
    if let Some((pixels, total)) = &live.image {
        area = area.child(
            el().w(inner)
                .grow(1.)
                .min_h(0.)
                .pixels_fit(pixels, SurfaceFit::Fit),
        );
        let index = live.page;
        if index > 0 {
            bar = bar.child(action("live-prev", "‹ Previous", p, move |s, _| {
                s.live_page(index - 1)
            }));
        }
        bar = bar.child(label(format!("Page {} of {total}", index + 1), 14., p.soft));
        if index + 1 < *total {
            bar = bar.child(action("live-next", "Next ›", p, move |s, _| {
                s.live_page(index + 1)
            }));
        }
    } else if let Some(book) = &live.prepared {
        let sample = book.after.sample.trim();
        area = area
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(line(
                if sample.is_empty() {
                    "No page or text sample available."
                } else {
                    sample
                },
                p,
            ));
        bar = bar.child(label("Text sample · page unavailable", 14., p.soft));
    }
    pane.child(area).child(bar.h(38.))
}

pub(super) fn workspace(s: &State, p: Theme, width: f32, height: f32) -> El {
    let c = &s.studio;
    let mut layer = Vec::new();
    let w = (width - 36.).clamp(
        284.,
        match c.page {
            Page::Preview => 1090.,
            Page::Start if c.multiple => 740.,
            Page::Start => 660.,
            Page::Confirm => 520.,
            _ => 740.,
        },
    );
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
        header = header.child(heading(
            if c.page == Page::Preview {
                "Preview"
            } else {
                "Conversion"
            },
            21.,
            p,
        ))
    }
    header = header.child(el().grow(1.));
    if c.busy.is_none() && !c.queue_only && c.page != Page::Confirm {
        if c.page == Page::Preview {
            header = header.child(primary(
                "studio-save",
                &format!("Save {} copy", c.target.to_uppercase()),
                p,
                State::studio_save,
            ));
        } else {
            if c.page != Page::Formats {
                header = header.child(link("studio-formats", "Formats", Page::Formats, p));
            }
            if c.page != Page::Queue {
                header = header.child(link("studio-jobs", "Queue", Page::Queue, p));
            }
        }
    }
    let active = c.page == Page::Start && c.busy.is_none();
    let wide = active && width >= 900.;
    let side = if !wide {
        0.
    } else if !c.multiple {
        (width * 0.48).clamp(370., 650.)
    } else if c.inspector {
        (width * 0.4).clamp(368., 480.)
    } else {
        0.
    };
    let left = width - side - if side > 0. { 1. } else { 0. };
    let w = w.min((left - 36.).max(284.));
    let mut body = col().w(w).gap(14.).py(20.);
    if !c.note.is_empty() {
        body = body.child(line(&c.note, p))
    }
    if c.busy.is_none() {
        body = body.child(match c.page {
            Page::Start => start(s, p, w, &mut layer, wide),
            Page::Formats => formats(s, p, w),
            Page::Profiles => profiles(s, p, w),
            Page::Preview => preview(s, p, w, height),
            Page::Queue => queue(s, p, w),
            Page::Confirm => confirm_remove(s, p, w),
        });
    }
    let mut panes = row().w_full().grow(1.).min_h(0.).child(
        col()
            .w(left)
            .h_full()
            .key("studio-scroll")
            .scroll(ScrollSpec {
                stick_bottom: false,
            })
            .child(row().w_full().justify_center().child(body)),
    );
    let issue = if active && !c.multiple {
        options::validation(s, p, &options::Scope::new(s))
    } else {
        None
    };
    if side > 0. {
        panes = panes
            .child(el().w(1.).h_full().fill(p.line))
            .child(if c.multiple {
                inspector(s, p, side)
            } else {
                live_preview(s, p, side, issue.is_none())
            });
    }
    if active && !wide {
        panes = panes.child(el().key("compact-studio").on_mount(|s: &mut State, _| {
            s.studio.live = Default::default();
            s.studio.inspector = false;
        }));
    }
    let mut root = col()
        .w_full()
        .h_full()
        .fill(p.paper)
        .child(header)
        .child(panes);
    if active && !c.multiple {
        let footer = (width - 36.).clamp(284., 1080.);
        let actions = issue.unwrap_or_else(|| single_actions(c, p, footer, wide));
        root = root.child(el().w_full().h(1.).fill(p.line)).child(
            row()
                .w_full()
                .justify_center()
                .py(12.)
                .child(col().w(footer).child(actions)),
        );
    }
    root.children(layer)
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
pub(super) fn chapters(s: &State, p: Theme, w: f32, paragraph_edits: bool) -> El {
    let c = &s.studio;
    let count = c.options["chapters"].as_array().map_or(0, Vec::len);
    let mut panel = col().w(w).gap(10.).child(
        button("edit-contents", "Edit contents", p, |s, _| {
            s.studio.edit_contents = !s.studio.edit_contents
        })
        .description(if c.edit_contents {
            "Expanded"
        } else {
            "Collapsed"
        })
        .gap(8.)
        .fill(p.pane)
        .child(label(if c.edit_contents { "▾" } else { "▸" }, 15., p.soft))
        .child(label("Edit chapter entries", 15., p.ink).grow(1.))
        .child(label(
            if count > 0 {
                format!("{count} edits")
            } else {
                String::new()
            },
            13.,
            p.accent,
        )),
    );
    if !c.edit_contents {
        return panel;
    }
    panel = panel
        .child(line(
            "Enter the exact heading or paragraph to change in the new copy.",
            p,
        ))
        .child(
            TextInput::new(&c.chapter_input)
                .label("Existing paragraph or title")
                .placeholder("Existing paragraph or title")
                .width(Some(w))
                .on_edit(|s: &mut State| &mut s.studio.chapter_input)
                .build(&kit(p))
                .key("chapter-text"),
        )
        .child(
            TextInput::new(&c.chapter_name)
                .label("New index label")
                .placeholder("New label (for Rename only)")
                .width(Some(w))
                .on_edit(|s: &mut State| &mut s.studio.chapter_name)
                .build(&kit(p))
                .key("chapter-title"),
        );
    let mut ops = vec![
        ("add", "Add"),
        ("rename", "Rename"),
        ("remove", "Remove"),
        ("level", "Nest"),
    ];
    if paragraph_edits {
        ops.extend([("split", "Split before"), ("join", "Join")]);
    }
    for group in ops.chunks(if w >= 490. { 6 } else { 3 }) {
        let mut bar = row().gap(5.);
        for &(op, title) in group {
            bar = bar.child(
                action("edit-chapter", title, p, move |s, tx| {
                    let c = &mut s.studio;
                    let source = c.chapter_input.text.trim();
                    if source.is_empty() || op == "rename" && c.chapter_name.text.trim().is_empty()
                    {
                        let missing = source.is_empty();
                        c.note = if missing {
                            "Enter the heading or paragraph first."
                        } else {
                            "Enter a new label for Rename."
                        }
                        .into();
                        tx.focus(
                            if missing {
                                "chapter-text"
                            } else {
                                "chapter-title"
                            },
                            true,
                        );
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
                .px(6.)
                .grow(1.)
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

#[test]
fn batch_outputs_follow_visible_originals_and_preserve_compatible_selections() {
    use hanni_desktop::catalog::Catalog;
    let dir = tempfile::tempdir().unwrap();
    let mut db = Catalog::open(&dir.path().join("library")).unwrap();
    let path = dir.path().join("book.txt");
    std::fs::write(&path, "An original text edition.").unwrap();
    let plan = db.plan_import(&path).unwrap();
    db.commit_import(plan).unwrap();
    let book = db.library_books().unwrap().remove(0);
    let comic = LibraryBook {
        id: "comic".into(),
        format: "cbz".into(),
        ..book.clone()
    };
    let mut s = State::default();
    s.replace_books(vec![book.clone(), comic.clone()]);
    s.refresh();
    s.selected = Some(book.id.clone());
    assert!(!s.output_formats().contains(&"cbz"));
    s.studio.multiple = true;
    assert!(s.output_formats().contains(&"cbz"));
    s.studio.batch.extend([book.id.clone(), comic.id.clone()]);
    s.set_output("epub");
    assert_eq!(s.studio.batch.len(), 2);
    s.studio.options = json!({"split":true,"encoding":"utf-8","style":"custom","color":"#123","metadata":{"title":"Common","series":"Prose"}});
    let scope = options::Scope::new(&s);
    assert_eq!(scope.count("split"), 1);
    assert_eq!(scope.count("use_library"), 2);
    let opts = s.studio_settings();
    assert_eq!(
        options::for_book("cbz", "epub", &opts),
        json!({"split":true})
    );
    assert_eq!(
        options::for_book("txt", "epub", &opts),
        json!({"encoding":"utf-8","style":"custom","color":"#123"})
    );
    s.studio.batch.remove(&comic.id);
    assert_eq!(options::Scope::new(&s).count("split"), 0);
    s.studio.batch.insert(comic.id.clone());
    s.set_output("cbz");
    assert_eq!(s.studio.batch, [comic.id].into());
    s.visible = vec![0];
    assert!(!s.output_formats().contains(&"cbz"));
}
