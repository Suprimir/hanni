use super::*;
use hanni_desktop::addons::{self, Inventory, MODELS, Model};
use rune::{AppHandle, LiveRegion, prefs::Prefs};

#[derive(Default)]
pub(crate) struct Manager {
    pub open: bool,
    busy: bool,
    info: Inventory,
    selected: Vec<String>,
    message: String,
}

pub(crate) enum Work {
    Refresh,
    Install,
    Download(Vec<&'static Model>),
    Remove(&'static Model),
}

impl Work {
    fn run(self, ui: &AppHandle<State>) -> std::io::Result<&'static str> {
        match self {
            Self::Refresh => Ok(""),
            Self::Install => {
                addons::install_engine()?;
                Ok("Installation finished.")
            }
            Self::Download(models) => {
                let count = models.len();
                for (i, m) in models.into_iter().enumerate() {
                    ui.update(move |s, _| {
                        s.addons.message = format!("Downloading {} · {} of {count}…", m.name, i + 1)
                    });
                    m.download()
                        .map_err(|e| std::io::Error::other(format!("{}: {e}", m.name)))?;
                }
                Ok("Download complete. Models verified.")
            }
            Self::Remove(m) => {
                m.remove()?;
                Ok("Local model removed.")
            }
        }
    }

    pub fn execute(self, ui: AppHandle<State>) {
        let installing = matches!(self, Self::Install);
        let result = self.run(&ui);
        let info = Inventory::scan();
        let message = if installing && result.is_ok() && info.version.is_none() {
            "Tesseract not found. Restart Hanni or check your installation.".into()
        } else {
            result.map(String::from).unwrap_or_else(|e| e.to_string())
        };
        ui.update(move |s, tx| {
            s.addons.info = info;
            s.addons.busy = false;
            s.addons.message = message;
            if s.addons.open {
                tx.announce(s.addons.message.clone(), LiveRegion::Polite);
            }
        });
    }
}

pub(crate) fn preferred() -> Option<String> {
    Prefs::open(crate::app_id()).get("ocr-languages")
}

impl State {
    fn manage(&mut self, job: Work) {
        if self.addons.busy {
            return;
        }
        self.addons.message = match job {
            Work::Refresh => "Checking this computer…",
            Work::Install => "Waiting for the system installer…",
            Work::Download(_) => "Starting download…",
            Work::Remove(_) => "Removing model…",
        }
        .into();
        self.addons.busy = self
            .jobs
            .as_ref()
            .is_some_and(|j| j.send(Job::Addons(job)).is_ok());
        if !self.addons.busy {
            self.addons.message = "Worker unavailable.".into();
        }
    }

    pub(crate) fn open_addons(&mut self, tx: &mut Tx) {
        self.show_filters = false;
        self.addons.open = true;
        let current = if self.studio.open {
            self.studio.live = Default::default();
            let settings = options::collect(&self.studio.options, &self.studio.fields);
            Some(
                hanni_desktop::catalog::plates::Options::parse(
                    &serde_json::json!({"ocr_language":settings["ocr_language"]}),
                )
                .unwrap_or_default()
                .ocr_language,
            )
        } else {
            preferred()
        };
        self.addons.selected = current
            .unwrap_or_default()
            .split('+')
            .filter(|c| !c.is_empty())
            .map(String::from)
            .collect();
        self.manage(Work::Refresh);
        tx.focus("addons-back", true);
        tx.instant();
    }

    pub(crate) fn close_addons(&mut self, tx: &mut Tx) {
        self.addons.open = false;
        tx.focus(
            if self.studio.open {
                "ocr-manager"
            } else if let Some(l) = self.layout_mut() {
                l.lettering.setup = false;
                l.lettering.message.clear();
                "book-page"
            } else {
                "conversions"
            },
            true,
        );
        tx.instant();
    }

    fn use_languages(&mut self, tx: &mut Tx) {
        let codes = self.addons.selected.join("+");
        if self.studio.open {
            self.studio.options["ocr"] = true.into();
            self.studio.options["ocr_language"] = codes.clone().into();
            self.studio
                .fields
                .insert("ocr_language".into(), TextEdit::new(codes));
        } else {
            let mut prefs = Prefs::open(crate::app_id());
            if !prefs.is_persistent() || prefs.set("ocr-languages", &codes).is_err() {
                self.addons.message = "Could not save default languages.".into();
                return;
            }
            self.status = format!("OCR languages: {codes}");
        }
        self.close_addons(tx);
    }
}

impl Manager {
    fn toggle(&mut self, code: &str) {
        self.message.clear();
        if let Some(index) = self.selected.iter().position(|c| c == code) {
            self.selected.remove(index);
        } else if self.selected.len() < 4 {
            self.selected.push(code.into());
        } else {
            self.message = "Select up to four languages at once.".into();
        }
    }
}

fn note(value: impl Into<String>, p: Theme) -> El {
    text(value.into())
        .w_full()
        .font(TextStyle::new(14., 400.).lh(20.))
        .color(p.soft)
        .wrap_anywhere()
}

pub(super) fn page(s: &State, p: Theme, width: f32) -> El {
    let a = &s.addons;
    let w = (width - 32.).clamp(284., 640.);
    let mut header = row()
        .w_full()
        .h(54.)
        .px(10.)
        .center_y()
        .fill(p.pane)
        .child(action(
            "addons-back",
            if s.studio.open {
                "‹ Conversion"
            } else if s.reader.is_some() {
                "‹ Book"
            } else {
                "‹ Library"
            },
            p,
            State::close_addons,
        ))
        .child(el().grow(1.));
    if !a.busy {
        header = header.child(action("addons-refresh", "Refresh", p, |s, _| {
            s.manage(Work::Refresh)
        }));
    }
    let mut engine = row().w_full().center_y().gap(8.).child(
        label(
            a.info
                .version
                .as_deref()
                .unwrap_or(if a.busy { "Tesseract" } else { "Not installed" }),
            16.,
            p.ink,
        )
        .grow(1.)
        .min_w(0.)
        .shrink(),
    );
    if a.info.version.is_none() && !a.busy {
        engine = engine.child(primary("install-ocr", "Install Tesseract", p, |s, _| {
            s.manage(Work::Install)
        }));
    }
    let explanation = if a.info.version.is_some() {
        "Managed by your system."
    } else if cfg!(windows) {
        "Installs through WinGet. Windows may ask for permission."
    } else {
        "Uses your system package manager. Administrator approval may be required."
    };
    let card = col()
        .w_full()
        .padding(12.)
        .radius(6.)
        .fill(p.pane)
        .gap(6.)
        .child(engine)
        .child(note(explanation, p));
    let mut body = col().w(w).py(20.).gap(10.)
        .child(label("Add-ons",14.,p.accent))
        .child(heading("Text recognition (OCR)",24.,p))
        .child(note("Read text in scanned PDFs and comics. Recognition runs offline on this computer.",p))
        .child(card)
        .child(heading("Language models",20.,p))
        .child(note("Select up to four languages, primary language first. Download missing models from GitHub (tessdata_fast).",p));
    let mut rows: Vec<_> = MODELS.iter().map(|m| (m.code, m.name, Some(m))).collect();
    for code in a.info.system.iter().chain(&a.selected) {
        if !rows.iter().any(|r| r.0 == code)
            && !matches!(code.as_str(), "osd" | "equ")
            && (2..=16).contains(&code.len())
            && code.bytes().all(|b| b.is_ascii_alphabetic() || b == b'_')
        {
            rows.push((code, code, None));
        }
    }
    let mut missing = Vec::new();
    for (code, name, model) in rows {
        let on = a.selected.iter().any(|c| c == code);
        let local = a.info.installed.contains(&code);
        let status = if local && let Some(m) = model {
            format!("Downloaded · {}", studio::size(m.bytes))
        } else if a.info.available(code) {
            "System".into()
        } else if let Some(m) = model {
            if on {
                missing.push(m);
            }
            studio::size(m.bytes)
        } else {
            "Unavailable".into()
        };
        let id = code.to_owned();
        let mut item =
            row()
                .w_full()
                .center_y()
                .radius(6.)
                .fill(if on { p.selected } else { p.pane });
        let caption = format!("{name} · {status}");
        let mut toggle = row()
            .grow(1.)
            .min_w(0.)
            .shrink()
            .center_y()
            .gap(10.)
            .padding(10.)
            .child(label(if on { "✓" } else { "○" }, 17., p.accent).w(20.))
            .child(
                col()
                    .grow(1.)
                    .min_w(0.)
                    .shrink()
                    .child(label(name, 15., p.ink))
                    .child(label(format!("{code} · {status}"), 13., p.soft)),
            );
        if !a.busy {
            toggle = toggle
                .key(format!("model-{code}"))
                .role("button")
                .label(caption)
                .description(if on { "Selected" } else { "Select" })
                .focusable(true)
                .press_on_return()
                .focus_ring(2., -2., p.focus)
                .hover(p.selected)
                .on_press(move |s: &mut State| s.addons.toggle(&id));
        }
        item = item.child(toggle);
        if local
            && !a.busy
            && let Some(m) = model
        {
            item = item.child(
                action("remove-model", "Remove", p, move |s, _| {
                    s.manage(Work::Remove(m))
                })
                .key(format!("remove-{code}"))
                .label(format!("Remove {name}")),
            );
        }
        body = body.child(item);
    }
    let mut footer = col().w(w).gap(6.).py(10.);
    if !a.message.is_empty() {
        footer = footer.child(note(a.message.clone(), p).live_region(rune::LiveRegion::Polite));
    }
    let mut actions = row().w_full().center_y().gap(6.).child(
        label(
            if a.selected.is_empty() {
                "No selection".into()
            } else {
                a.selected.join("+")
            },
            14.,
            p.accent,
        )
        .grow(1.)
        .min_w(0.)
        .shrink(),
    );
    if !a.busy && !missing.is_empty() {
        let bytes = missing.iter().map(|m| m.bytes).sum();
        actions = actions.child(primary(
            "download-models",
            &format!("Download · {}", studio::size(bytes)),
            p,
            move |s, _| s.manage(Work::Download(missing.clone())),
        ));
    } else if !a.busy
        && !a.selected.is_empty()
        && a.info.version.is_some()
        && a.selected.iter().all(|c| a.info.available(c))
    {
        actions = actions.child(primary(
            "apply-models",
            if s.studio.open {
                "Use for OCR"
            } else {
                "Set as default"
            },
            p,
            State::use_languages,
        ));
    }
    col()
        .w_full()
        .h_full()
        .fill(p.paper)
        .child(header)
        .child(
            col()
                .key("addon-scroll")
                .w_full()
                .grow(1.)
                .min_h(0.)
                .scroll(ScrollSpec {
                    stick_bottom: false,
                })
                .child(row().w_full().justify_center().child(body)),
        )
        .child(el().w_full().h(1.).fill(p.line))
        .child(row().w_full().justify_center().child(footer.child(actions)))
}

#[test]
fn select_ocr_languages_and_return_to_conversion() {
    use rune::{Env, Runtime};
    for width in [320., 960.] {
        let mut state = State::default();
        state.studio.open = true;
        state.studio.options = serde_json::json!({"ocr_confidence":65});
        state.addons.open = true;
        state.addons.info.version = Some("tesseract 5".into());
        state.addons.info.system.push("eng".into());
        state.addons.info.installed.push("spa");
        let mut rt = Runtime::new(state, library, (width, 740.), Env::new(false, 1.));
        rt.frame(0.);
        for key in ["model-eng", "model-spa", "apply-models"] {
            let [x, y, w, h] = rt
                .elements()
                .into_iter()
                .find(|e| e.key.as_deref() == Some(key))
                .unwrap_or_else(|| panic!("missing {key}"))
                .target;
            assert!(
                x >= 0. && x + w <= width + 1. && y + h <= 741.,
                "{key} {x} {y} {w} {h}"
            );
            rt.pointer_move(x + w / 2., y + h / 2.);
            rt.pointer_down(x + w / 2., y + h / 2.);
            rt.pointer_up(x + w / 2., y + h / 2.);
            for _ in 0..4 {
                rt.frame(0.1);
            }
        }
        assert!(!rt.state.addons.open);
        assert_eq!(rt.state.studio.options["ocr"], true);
        assert_eq!(rt.state.studio.fields["ocr_language"].text, "eng+spa");
        assert_eq!(rt.state.studio.options["ocr_confidence"], 65);
    }
}

#[test]
fn download_only_missing_selected_languages() {
    use rune::{Env, Runtime};
    let (jobs, receive) = std::sync::mpsc::channel();
    let mut state = State {
        jobs: Some(jobs),
        ..Default::default()
    };
    state.addons.open = true;
    state.addons.info.system.push("eng".into());
    state.addons.selected = vec!["spa".into(), "eng".into()];
    let mut rt = Runtime::new(state, library, (320., 640.), Env::new(false, 1.));
    rt.frame(0.);
    let [x, y, w, h] = rt
        .elements()
        .into_iter()
        .find(|e| e.key.as_deref() == Some("download-models"))
        .unwrap()
        .target;
    rt.pointer_move(x + w / 2., y + h / 2.);
    rt.pointer_down(x + w / 2., y + h / 2.);
    rt.pointer_up(x + w / 2., y + h / 2.);
    rt.frame(0.1);
    let Job::Addons(Work::Download(models)) = receive.try_recv().unwrap() else {
        panic!("expected a download")
    };
    assert_eq!(models.len(), 1);
    assert_eq!(models[0].code, "spa");
}
