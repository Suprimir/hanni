//! Linux USB transfer to the tested Kindle MTP family. The worker owns
//! blocking calls; no USB session stays open while the user reviews a name.
use crate::{Job, LibraryBook, State};
use hanni_desktop::catalog::{Catalog, export::suggested_name};
use rune::{TextEdit, Tx};
use std::{
    io::{Seek, Write},
    path::PathBuf,
    process::{Command, Stdio},
};

pub struct Transfer {
    pub book: LibraryBook,
    pub name: TextEdit,
    pub phase: Phase,
}

pub enum Phase {
    Checking,
    Ready { token: String, free: u64 },
    Sending,
    Failed(String),
    Verified { hash: String, existing: bool },
}

pub enum Request {
    Probe,
    Send {
        id: String,
        token: String,
        stem: String,
    },
}

impl State {
    pub fn start_kindle(&mut self, tx: &mut Tx) {
        let Some(book) = self.current().cloned() else {
            return;
        };
        let name = TextEdit::new(suggested_name(&book.title));
        let text = book.format == "txt";
        self.kindle = Some(Transfer {
            book,
            name,
            phase: Phase::Checking,
        });
        if text {
            self.check_kindle(tx)
        } else {
            tx.focus("kindle-close", true);
            tx.instant()
        }
    }
    pub fn check_kindle(&mut self, tx: &mut Tx) {
        if let Some(k) = self.kindle.as_mut() {
            k.phase = Phase::Checking;
            self.send(Job::Kindle(Request::Probe));
            tx.announce("Checking Kindle over USB", rune::LiveRegion::Polite);
            tx.instant();
        }
    }
    pub fn send_kindle(&mut self, tx: &mut Tx) {
        let Some(k) = self.kindle.as_mut() else {
            return;
        };
        let Phase::Ready { token, .. } = &k.phase else {
            return;
        };
        let task = Request::Send {
            id: k.book.id.clone(),
            token: token.clone(),
            stem: k.name.text.clone(),
        };
        k.phase = Phase::Sending;
        self.send(Job::Kindle(task));
        tx.announce(
            "Sending TXT and verifying the Kindle copy. Keep USB connected.",
            rune::LiveRegion::Polite,
        );
        tx.instant();
    }
    pub fn close_kindle(&mut self, tx: &mut Tx) {
        if self.kindle.as_ref().is_some_and(|k| {
            k.book.format == "txt" && matches!(k.phase, Phase::Checking | Phase::Sending)
        }) {
            return;
        }
        self.kindle = None;
        self.status.clear();
        tx.focus("kindle", true);
        tx.instant();
    }
}

const MISSING: &str =
    "Kindle support is unavailable. Install libmtp and GLib, and keep hanni-mtp beside Hanni.";
const INTERRUPTED: &str = "Could not verify the transfer. Reconnect and retry the same name to check for a completed copy. If a partial file remains, use another name.";

fn helper() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|_| MISSING)?;
    let installed = exe.with_file_name("hanni-mtp");
    if installed.is_file() {
        return Ok(installed);
    }
    // Cargo builds keep the helper in this profile's private build tree.
    if let Some(path) = option_env!("HANNI_MTP_BUILD").map(PathBuf::from)
        && path.starts_with(exe.with_file_name("build"))
        && path.is_file()
    {
        return Ok(path);
    }
    Err(MISSING.into())
}

fn message(code: Option<i32>, sending: bool) -> &'static str {
    match code {
        Some(1) => {
            "No supported Kindle found. Connect the Paperwhite with a USB data cable, unlock it and enable file transfer."
        }
        Some(2) => "More than one Kindle is connected. Leave only the intended reader connected.",
        Some(3) => {
            "Cannot access the Kindle. Close other USB file managers and check USB permissions."
        }
        Some(4) => {
            "The Kindle storage is unavailable or read-only. Unlock the reader and try again."
        }
        Some(5) => {
            "Cannot read the Kindle documents folder. Enable USB file transfer and try again."
        }
        Some(6) => "The USB connection changed. Check the connected Kindle again before sending.",
        Some(7) => {
            "A different file already has that name. Choose a new filename. Nothing was replaced."
        }
        Some(8) => "Not enough free space on the Kindle. Free space and retry.",
        Some(10) => "Could not prepare the TXT. Check the filename and local free space.",
        Some(126 | 127) => MISSING,
        _ if sending => INTERRUPTED,
        _ => "The Kindle did not respond. Reconnect and try again.",
    }
}

pub fn run(db: &Catalog, request: Request) -> Result<Phase, String> {
    let mut command = Command::new(helper()?);
    command.stderr(Stdio::null());
    let hash = match request {
        Request::Probe => {
            command.arg("probe").stdin(Stdio::null());
            None
        }
        Request::Send { id, token, stem } => {
            if stem.is_empty()
                || suggested_name(&stem) != stem
                || stem.starts_with('.')
                || stem.chars().any(char::is_control)
            {
                return Err(
                    "Enter a short filename without the extension or reserved characters.".into(),
                );
            }
            let (text, hash) = db.verified_text(&id).map_err(|e| e.to_string())?;
            // Keep book text and names out of process arguments and diagnostics.
            let prepare = || -> std::io::Result<std::fs::File> {
                let mut file = tempfile::tempfile()?;
                writeln!(file, "{token}\n{stem}.txt\n{hash}")?;
                file.write_all(text.as_bytes())?;
                file.rewind()?;
                Ok(file)
            };
            command
                .arg("send")
                .stdin(prepare().map_err(|_| message(Some(10), true))?);
            Some(hash)
        }
    };
    let result = command.output().map_err(|_| MISSING)?;
    let code = result.status.code();
    if let Some(hash) = hash {
        return match code {
            Some(0 | 11) if result.stdout == format!("{hash}\n").as_bytes() => {
                Ok(Phase::Verified {
                    hash,
                    existing: code == Some(11),
                })
            }
            _ => Err(message(code, true).into()),
        };
    }
    if !result.status.success() {
        return Err(message(code, false).into());
    }
    let data = std::str::from_utf8(&result.stdout).map_err(|_| MISSING)?;
    let (token, free) = data.trim().split_once(' ').ok_or(MISSING)?;
    if token.split(':').count() != 4 || token.split(':').any(|v| v.parse::<u64>().is_err()) {
        return Err(MISSING.into());
    }
    Ok(Phase::Ready {
        token: token.into(),
        free: free.parse().map_err(|_| MISSING)?,
    })
}
