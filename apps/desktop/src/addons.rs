//! Optional OCR resources. Network access is limited to explicit install requests.
mod models;
use crate::helper_command;
pub use models::MODELS;
use sha2::{Digest, Sha256};
use std::{
    env, fs, io,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use tempfile::{NamedTempFile, TempDir};

/// Whether Hanni can install the add-ons, which are Tesseract and its languages.
pub const SUPPORTED: bool = !cfg!(target_os = "macos");

pub struct Model {
    pub code: &'static str,
    pub name: &'static str,
    pub bytes: u64,
    sha256: &'static str,
}

fn directory() -> io::Result<PathBuf> {
    let base = if cfg!(windows) {
        env::var_os("LOCALAPPDATA").map(PathBuf::from)
    } else {
        env::var_os("XDG_DATA_HOME")
            .map(PathBuf::from)
            .filter(|p| p.is_absolute())
            .or_else(|| env::home_dir().map(|p| p.join(".local/share")))
    };
    Ok(base
        .filter(|p| p.is_absolute())
        .ok_or_else(|| io::Error::other("User data directory unavailable"))?
        .join("hanni/ocr/tessdata"))
}

impl Model {
    const fn new(code: &'static str, name: &'static str, bytes: u64, sha256: &'static str) -> Self {
        Self {
            code,
            name,
            bytes,
            sha256,
        }
    }

    fn path(&self, dir: &Path) -> PathBuf {
        dir.join(format!("{}.traineddata", self.code))
    }

    fn verified(&self, path: &Path) -> bool {
        fs::symlink_metadata(path).is_ok_and(|m| m.is_file() && m.len() == self.bytes)
            && fs::read(path).is_ok_and(|data| {
                Sha256::digest(data)
                    .iter()
                    .map(|b| format!("{b:02x}"))
                    .collect::<String>()
                    == self.sha256
            })
    }

    fn download_to(&self, dir: &Path) -> io::Result<()> {
        fs::create_dir_all(dir)?;
        let file = NamedTempFile::new_in(dir)?;
        let url = format!(
            "https://raw.githubusercontent.com/tesseract-ocr/tessdata_fast/{}/{}.traineddata",
            models::REVISION,
            self.code
        );
        let status = helper_command(if cfg!(windows) { "curl.exe" } else { "curl" })
            .args([
                "-q",
                "--fail",
                "--silent",
                "--proto",
                "=https",
                "--connect-timeout",
                "15",
                "--max-time",
                "120",
                "--max-filesize",
                &self.bytes.to_string(),
                &url,
            ])
            .stdin(Stdio::null())
            .stdout(file.reopen()?)
            .status()
            .map_err(|e| io::Error::other(format!("Cannot start curl: {e}")))?;
        if !status.success() {
            return Err(io::Error::other(
                "Download failed. Check your connection and retry.",
            ));
        }
        if !self.verified(file.path()) {
            return Err(io::Error::other(
                "Model verification failed. Retry the download.",
            ));
        }
        file.persist(self.path(dir))?;
        Ok(())
    }

    pub fn download(&self) -> io::Result<()> {
        self.download_to(&directory()?)
    }

    pub fn remove(&self) -> io::Result<()> {
        fs::remove_file(self.path(&directory()?))
    }
}

fn engine() -> Command {
    #[cfg(windows)]
    for key in ["ProgramFiles", "ProgramFiles(x86)", "LOCALAPPDATA"] {
        if let Some(root) = env::var_os(key) {
            let exe = PathBuf::from(root).join("Tesseract-OCR/tesseract.exe");
            if exe.is_file() {
                return helper_command(exe);
            }
        }
    }
    helper_command("tesseract")
}

fn system_engine() -> Command {
    let mut cmd = engine();
    if env::var_os("TESSDATA_PREFIX").is_none()
        && let Ok(exe) = env::current_exe()
    {
        let data = exe.with_file_name("tessdata");
        if data.is_dir() {
            cmd.env("TESSDATA_PREFIX", data);
        }
    }
    cmd
}

#[derive(Default)]
pub struct Inventory {
    pub version: Option<String>,
    pub system: Vec<String>,
    pub installed: Vec<&'static str>,
    system_path: Option<PathBuf>,
}

impl Inventory {
    pub fn scan() -> Self {
        let mut info = Self::default();
        if let Ok(dir) = directory() {
            info.installed = MODELS
                .iter()
                .filter(|m| m.verified(&m.path(&dir)))
                .map(|m| m.code)
                .collect();
        }
        if let Ok(out) = engine().arg("--version").output()
            && out.status.success()
        {
            info.version = String::from_utf8_lossy(&out.stdout)
                .lines()
                .next()
                .map(str::to_owned);
        }
        if let Ok(out) = system_engine().arg("--list-langs").output()
            && out.status.success()
        {
            let listing = String::from_utf8_lossy(&out.stdout);
            let mut lines = listing.lines();
            info.system_path = lines
                .next()
                .and_then(|l| l.split('"').nth(1))
                .map(PathBuf::from);
            info.system = lines.map(|l| l.trim().to_owned()).collect();
        }
        info
    }

    pub fn available(&self, code: &str) -> bool {
        self.installed.contains(&code) || self.system.iter().any(|l| l == code)
    }
}

/// Tesseract accepts one data directory. Combine only requested files when
/// a conversion mixes system and user models, once for the entire book.
pub(crate) struct Engine {
    data: Option<PathBuf>,
    _mixed: Option<TempDir>,
}

impl Engine {
    pub fn prepare(languages: &str) -> Result<Self, String> {
        let info = Inventory::scan();
        if info.version.is_none() {
            return Err("tesseract is not installed. Open Add-ons to install it.".into());
        }
        let mut local = 0;
        let mut system = 0;
        for code in languages.split('+') {
            if !info.available(code) {
                return Err(format!(
                    "language data {code} is not installed. Open Add-ons to download it."
                ));
            }
            if info.installed.contains(&code) {
                local += 1;
            } else {
                system += 1;
            }
        }
        if local == 0 {
            return Ok(Self {
                data: None,
                _mixed: None,
            });
        }
        let dir = directory().map_err(|e| e.to_string())?;
        if system == 0 {
            return Ok(Self {
                data: Some(dir),
                _mixed: None,
            });
        }
        let root = info
            .system_path
            .ok_or("Cannot locate system language files")?;
        let mixed = tempfile::tempdir().map_err(|e| e.to_string())?;
        for code in languages.split('+') {
            let src = if info.installed.contains(&code) {
                &dir
            } else {
                &root
            };
            let file = format!("{code}.traineddata");
            fs::copy(src.join(&file), mixed.path().join(&file))
                .map_err(|e| format!("{code}: {e}"))?;
        }
        Ok(Self {
            data: Some(mixed.path().to_owned()),
            _mixed: Some(mixed),
        })
    }

    pub fn command(&self) -> Command {
        let mut cmd = system_engine();
        if let Some(dir) = &self.data {
            cmd.env("TESSDATA_PREFIX", dir);
        }
        cmd
    }
}

#[cfg(target_os = "linux")]
fn installer() -> Option<Command> {
    let packages: &[(&str, &[&str])] = &[
        // A new system has no package lists yet, and automatic updates often hold the
        // lock. A broken third-party source must not stop the installation either.
        (
            "/usr/bin/apt-get",
            &[
                "/bin/sh",
                "-c",
                "export DEBIAN_FRONTEND=noninteractive; \
                 /usr/bin/apt-get -qq update; \
                 exec /usr/bin/apt-get -qq -o DPkg::Lock::Timeout=600 \
                 install -y --no-remove tesseract-ocr",
            ],
        ),
        (
            "/usr/bin/dnf",
            &["/usr/bin/dnf", "install", "-y", "tesseract"],
        ),
        (
            "/usr/bin/pacman",
            &[
                "/usr/bin/pacman",
                "-S",
                "--needed",
                "--noconfirm",
                "tesseract",
                "tesseract-data-eng",
            ],
        ),
        (
            "/usr/bin/zypper",
            &[
                "/usr/bin/zypper",
                "--non-interactive",
                "install",
                "tesseract-ocr",
            ],
        ),
    ];
    let (_, args) = packages.iter().find(|(p, _)| Path::new(p).is_file())?;
    let mut cmd = helper_command("/usr/bin/pkexec");
    cmd.args(*args);
    Some(cmd)
}

#[cfg(windows)]
fn installer() -> Option<Command> {
    let mut cmd = helper_command("winget.exe");
    cmd.args([
        "install",
        "--exact",
        "--id",
        "tesseract-ocr.tesseract",
        "--source",
        "winget",
        "--disable-interactivity",
    ]);
    Some(cmd)
}

#[cfg(not(any(target_os = "linux", windows)))]
fn installer() -> Option<Command> {
    None
}

const MANUAL: &str = if cfg!(windows) {
    "Try again, or install Tesseract from github.com/tesseract-ocr/tesseract, then refresh."
} else {
    "Install Tesseract with your system package manager, then refresh."
};

/// Say why an installation stopped. pkexec returns 126 when its dialog is dismissed.
fn failure(code: Option<i32>, stderr: &str) -> String {
    if cfg!(target_os = "linux") && code == Some(126) {
        return "Installation cancelled.".into();
    }
    if stderr.contains("dpkg frontend lock") {
        return "Your system is still installing other updates. Try again when they finish.".into();
    }
    // Arch mirrors drop old versions, and refreshing only the lists would leave a
    // partially upgraded system. That decision belongs to the user.
    if stderr.contains("failed to retrieve some files") {
        return "Could not download Tesseract. Check your connection. If your package lists are old, update your system with pacman -Syu, then try again.".into();
    }
    let lines = || stderr.lines().map(str::trim).filter(|l| !l.is_empty());
    let reason = lines()
        .rfind(|l| l.starts_with("E: "))
        .or(lines().next_back());
    let reason: String = match reason {
        Some(line) => format!(
            ": {}",
            line.trim_start_matches("E: ")
                .trim_start_matches("error: ")
                .trim_end_matches('.')
        )
        .chars()
        .take(240)
        .collect(),
        None => String::new(),
    };
    format!("Installation failed{reason}. {MANUAL}")
}

pub fn install_engine() -> io::Result<()> {
    let mut cmd = installer().ok_or_else(|| {
        io::Error::other("Install Tesseract with your system package manager, then refresh.")
    })?;
    let output = cmd
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::piped())
        .output()
        .map_err(|e| {
            if cfg!(windows) && e.kind() == io::ErrorKind::NotFound {
                return io::Error::other(format!(
                    "WinGet is not available. Get App Installer from the Microsoft Store. {MANUAL}"
                ));
            }
            io::Error::other(format!(
                "Cannot start {}: {e}",
                cmd.get_program().to_string_lossy()
            ))
        })?;
    if !output.status.success() {
        return Err(io::Error::other(failure(
            output.status.code(),
            &String::from_utf8_lossy(&output.stderr),
        )));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn installation_errors_name_the_cause() {
        let apt = failure(
            Some(100),
            "W: Some source failed\nE: Unable to locate package tesseract-ocr\n\n",
        );
        assert!(apt.starts_with("Installation failed: Unable to locate package tesseract-ocr"));
        let busy = "E: Unable to acquire the dpkg frontend lock (/var/lib/dpkg/lock-frontend)";
        assert!(failure(Some(100), busy).contains("other updates"));
        let old = "error: failed retrieving file 'tesseract-5.5.5-1-x86_64.pkg.tar.zst'\nerror: failed to commit transaction (failed to retrieve some files)";
        assert!(failure(Some(1), old).contains("pacman -Syu"));
        assert!(
            failure(Some(1), "error: target not found: tesseract\n")
                .starts_with("Installation failed: target not found: tesseract. ")
        );
        assert!(failure(Some(1), "").starts_with("Installation failed. Install"));
        #[cfg(target_os = "linux")]
        assert_eq!(
            failure(Some(126), "Request dismissed"),
            "Installation cancelled."
        );
    }
}
