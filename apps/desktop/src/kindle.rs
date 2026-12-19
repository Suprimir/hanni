//! USB transfer to the tested Kindle MTP family. The worker owns
//! one MTP connection from destination review through readback.
pub mod device;
use crate::usb;
use crate::{Job, LibraryBook, State};
use hanni_desktop::catalog::{Catalog, export::suggested_name};
use rune::{TextEdit, Tx};
use std::{
    io::{BufRead, BufReader, Write},
    path::PathBuf,
    process::{Child, Command, Stdio},
};

pub const MOUNTED: &str = "Your file manager is using this Kindle. Finish any file transfers first. Connecting will unmount the Kindle from the file manager without ejecting it.";

/// Only offer the handoff for one exact, still-connected reader. If the
/// optional desktop service isn't present, keep using direct MTP.
fn mounted(usb: &usb::Presence, release: bool) -> Result<bool, String> {
    #[cfg(target_os = "linux")]
    if let usb::Presence::One(address) = usb {
        let check = || {
            if &usb::current() != usb {
                return Err(message(Some(6), false).to_owned());
            }
            Ok(())
        };
        check()?;
        let status = Command::new(helper()?.with_file_name("hanni-gvfs"))
            .arg(if release { "release" } else { "check" })
            .arg(address)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
        check()?;
        if !release {
            return Ok(status.is_ok_and(|s| s.success()));
        }
        if !status.is_ok_and(|s| s.success() || s.code() == Some(1)) {
            return Err("Could not unmount the Kindle. Finish any file transfers, close the file manager and try again.".into());
        }
        return Ok(false);
    }
    #[cfg(not(target_os = "linux"))]
    let _ = usb;
    if release {
        return Err(message(Some(6), false).into());
    }
    Ok(false)
}

pub struct Transfer {
    pub book: LibraryBook,
    pub name: TextEdit,
    pub phase: Phase,
}

pub enum Phase {
    Mounted(usb::Presence),
    Checking,
    Ready {
        token: String,
        free: u64,
    },
    Sending,
    Failed(String),
    Verified {
        hash: String,
        existing: bool,
        cover: Option<bool>,
    },
}

pub enum Request {
    Check {
        usb: usb::Presence,
        release: bool,
    },
    Probe,
    Close,
    Send {
        id: String,
        token: String,
        stem: String,
        asset: Option<String>,
    },
}

impl State {
    pub fn usb_changed(&mut self, next: usb::Presence, tx: &mut Tx) {
        self.device.usb_changed(next);
        // A pending filename review belongs to the old MTP session. Never
        // close a transfer in progress: the worker must finish verification.
        if let Some(k) = &mut self.kindle
            && matches!(k.phase, Phase::Ready { .. } | Phase::Mounted(_))
        {
            k.phase = Phase::Failed(message(Some(6), false).into());
            self.send(Job::Kindle(Request::Close));
            tx.focus("kindle-retry", true);
        }
    }

    pub fn start_kindle(&mut self, tx: &mut Tx) {
        let Some(book) = self.current().cloned() else {
            return;
        };
        let name = TextEdit::new(suggested_name(&book.title));
        let compatible = book.kindle_format().is_some();
        self.kindle = Some(Transfer {
            book,
            name,
            phase: Phase::Checking,
        });
        if compatible {
            self.check_kindle(tx)
        } else {
            tx.focus("kindle-close", true);
            tx.instant()
        }
    }
    /// Review and send one specific AZW3 of the current book (from the formats page).
    pub fn send_selected_azw(&mut self, asset: String, size: u64, tx: &mut Tx) {
        let Some(mut book) = self.current().cloned() else {
            return;
        };
        book.azw3 = Some(asset);
        book.azw3_size = Some(size);
        self.kindle = Some(Transfer {
            name: TextEdit::new(suggested_name(&book.title)),
            book,
            phase: Phase::Checking,
        });
        self.check_kindle(tx)
    }
    pub fn check_kindle(&mut self, tx: &mut Tx) {
        if let Some(k) = self.kindle.as_mut() {
            let release = matches!(&k.phase, Phase::Mounted(reader) if reader == &self.device.usb);
            k.phase = Phase::Checking;
            self.send(Job::Kindle(Request::Check {
                usb: self.device.usb.clone(),
                release,
            }));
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
            asset: if k.book.kindle_format() == Some("azw3") {
                k.book.azw3.clone()
            } else {
                None
            },
        };
        k.phase = Phase::Sending;
        self.send(Job::Kindle(task));
        tx.announce(
            "Sending and verifying the Kindle copy. Keep USB connected.",
            rune::LiveRegion::Polite,
        );
        tx.instant();
    }
    pub fn close_kindle(&mut self, tx: &mut Tx) {
        if self.kindle.as_ref().is_some_and(|k| {
            k.book.kindle_format().is_some() && matches!(k.phase, Phase::Checking | Phase::Sending)
        }) {
            return;
        }
        self.send(Job::Kindle(Request::Close));
        self.kindle = None;
        self.status.clear();
        tx.focus(
            if self.device.usb.single() {
                "kindle"
            } else {
                "read"
            },
            true,
        );
        tx.instant();
    }
}

#[cfg(windows)]
const MISSING: &str = "Keep hanni-mtp.exe beside Hanni to use Windows Portable Devices.";
#[cfg(not(windows))]
const MISSING: &str =
    "Kindle support is unavailable. Install libmtp and GLib, and keep hanni-mtp beside Hanni.";
#[cfg(windows)]
const INTERRUPTED: &str = "Could not verify the transfer. Reconnect and verify the device library before retrying. A partial copy will not be overwritten.";
#[cfg(not(windows))]
const INTERRUPTED: &str = "Could not verify the transfer. Reconnect and verify the device library. For direct USB transfers, retry the same book and filename within 24 hours. KDE keeps incomplete copies as conflicts.";

fn command() -> Result<Command, String> {
    let command = Command::new(helper()?);
    #[cfg(windows)]
    let command = {
        use std::os::windows::process::CommandExt;
        let mut hidden = command;
        hidden.creation_flags(0x08000000); // CREATE_NO_WINDOW
        hidden
    };
    Ok(command)
}

fn helper() -> Result<PathBuf, String> {
    let exe = std::env::current_exe().map_err(|_| MISSING)?;
    let installed = exe
        .with_file_name("hanni-mtp")
        .with_extension(std::env::consts::EXE_EXTENSION);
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
        Some(10) => "Could not prepare the book. Check the filename and local free space.",
        Some(126 | 127) => MISSING,
        _ if sending => INTERRUPTED,
        _ => "The Kindle did not respond. Reconnect and try again.",
    }
}

fn cover_jpeg(data: &[u8]) -> Option<(&str, Vec<u8>)> {
    let (key, source) = hanni_desktop::catalog::kindle_cover(data)?;
    let image = image::DynamicImage::ImageRgba8(crate::thumbnail::thumbnail(source)?);
    let rgb = image.thumbnail(500, 500).into_rgb8();
    let mut jpeg = Vec::new();
    image::codecs::jpeg::JpegEncoder::new_with_quality(&mut jpeg, 90)
        .encode_image(&rgb)
        .ok()?;
    Some((key, jpeg))
}
pub fn run(db: &Catalog, request: Request, session: &mut Option<Child>) -> Result<Phase, String> {
    if let Request::Check { usb, release } = &request
        && mounted(usb, *release)?
    {
        return Ok(Phase::Mounted(usb.clone()));
    }
    let Request::Send {
        id,
        token,
        stem,
        asset,
    } = request
    else {
        let mut child = command()?
            .arg("session")
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|_| MISSING)?;
        let mut line = String::new();
        let ready = BufReader::new(child.stdout.as_mut().unwrap()).read_line(&mut line);
        if !matches!(ready,Ok(n) if n>0) {
            return Err(message(child.wait().ok().and_then(|s| s.code()), false).into());
        }
        *session = Some(child);
        let (token, free) = line.trim().split_once(' ').ok_or(MISSING)?;
        if token.split(':').count() != 4 || token.split(':').any(|v| v.parse::<u64>().is_err()) {
            return Err(MISSING.into());
        }
        return Ok(Phase::Ready {
            token: token.into(),
            free: free.parse().map_err(|_| MISSING)?,
        });
    };
    if stem.is_empty()
        || suggested_name(&stem) != stem
        || stem.starts_with('.')
        || stem.chars().any(char::is_control)
    {
        return Err("Enter a short filename without the extension or reserved characters.".into());
    }
    // Any non-text source uses its AZW3: the original itself, else the newest derivative.
    let asset = match asset {
        Some(asset) => Some(asset),
        None => {
            let formats = db.formats(&id).map_err(|e| e.to_string())?;
            if formats.iter().any(|a| a.original && a.format == "txt") {
                None
            } else {
                let found = db.kindle_asset(&id).map_err(|e| e.to_string())?;
                Some(
                    found
                        .ok_or("This book has no Kindle-compatible AZW3. Convert it first.")?
                        .id,
                )
            }
        }
    };
    let (data, hash, ext) = if let Some(asset) = &asset {
        let (bytes, hash) = db.verified_azw3(&id, asset).map_err(|e| e.to_string())?;
        (bytes, hash, "azw3")
    } else {
        let (text, hash) = db.verified_text(&id).map_err(|e| e.to_string())?;
        (text.into_bytes(), hash, "txt")
    };
    let mut child = session.take().ok_or_else(|| message(Some(6), true))?;
    let mut input = child.stdin.take().unwrap();
    let thumbnail = if asset.is_some() {
        cover_jpeg(&data)
    } else {
        None
    };
    let sent = (|| -> std::io::Result<()> {
        writeln!(input, "{token}\n{stem}.{ext}")?;
        if let Some((key, jpeg)) = &thumbnail {
            writeln!(input, "cover {key} {}", jpeg.len())?;
        }
        writeln!(input, "{hash}")?;
        if let Some((_, jpeg)) = &thumbnail {
            input.write_all(jpeg)?;
        }
        input.write_all(&data)
    })();
    drop(input);
    let result = child.wait_with_output().map_err(|_| INTERRUPTED)?;
    if sent.is_err() {
        return Err(message(Some(6), true).into());
    }
    let code = result.status.code();
    let receipt = String::from_utf8_lossy(&result.stdout);
    let mut lines = receipt.lines();
    match code {
        Some(0 | 11) if lines.next() == Some(hash.as_str()) => Ok(Phase::Verified {
            cover: thumbnail.map(|(_, bytes)| {
                use sha2::{Digest, Sha256};
                let expected = Sha256::digest(bytes)
                    .iter()
                    .map(|v| format!("{v:02x}"))
                    .collect::<String>();
                lines.next() == Some(expected.as_str())
            }),
            hash,
            existing: code == Some(11),
        }),
        _ => Err(message(code, true).into()),
    }
}
