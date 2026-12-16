//! A reviewed destination is more than its path: an unmounted USB volume
//! can leave an ordinary, writable directory behind at the same location.
use super::{Error, Result};
use std::{
    fs::File,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
struct Identity {
    #[cfg(target_os = "linux")]
    mount: u64,
    #[cfg(unix)]
    node: (u64, u64),
    #[cfg(windows)]
    node: (u32, u64),
    created: Option<std::time::SystemTime>,
}

/// NTFS can reuse a creation timestamp when a name is quickly replaced.
/// Compare the volume and file index from the actual opened handle instead.
#[cfg(windows)]
pub(super) fn windows_id(file: &File) -> std::io::Result<(u32, u64)> {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Storage::FileSystem::{
        BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle,
    };
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SAFETY: the borrowed file owns a live handle and info is writable for this call.
    if unsafe { GetFileInformationByHandle(file.as_raw_handle(), &mut info) } == 0 {
        return Err(std::io::Error::last_os_error());
    }
    Ok((
        info.dwVolumeSerialNumber,
        (u64::from(info.nFileIndexHigh) << 32) | u64::from(info.nFileIndexLow),
    ))
}

fn identify(file: &File) -> std::io::Result<Identity> {
    let meta = file.metadata()?;
    if !meta.is_dir() {
        return Err(std::io::ErrorKind::NotADirectory.into());
    }
    #[cfg(unix)]
    use std::os::unix::fs::MetadataExt;
    Ok(Identity {
        #[cfg(target_os = "linux")]
        mount: {
            use std::os::fd::AsRawFd;
            std::fs::read_to_string(format!("/proc/self/fdinfo/{}", file.as_raw_fd()))?
                .lines()
                .find_map(|l| l.strip_prefix("mnt_id:")?.trim().parse().ok())
                .ok_or(std::io::ErrorKind::InvalidData)?
        },
        #[cfg(unix)]
        node: (meta.dev(), meta.ino()),
        #[cfg(windows)]
        node: windows_id(file)?,
        created: meta.created().ok(),
    })
}

fn open_dir(path: &Path) -> std::io::Result<File> {
    if !path.is_dir() {
        return Err(std::io::ErrorKind::NotADirectory.into());
    }
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.custom_flags(0x02000000); // FILE_FLAG_BACKUP_SEMANTICS
    }
    options.open(path)
}

#[derive(Clone, Debug)]
pub struct Destination {
    path: PathBuf,
    identity: Identity,
    pub available: u64,
    pub read_only: bool,
    pub removable: bool,
    pub kobo: bool,
    pub mount_root: bool,
}

impl Destination {
    pub fn inspect(path: &Path) -> Result<Self> {
        let path = path.canonicalize().map_err(|_| Error::ExportFolder)?;
        let file = open_dir(&path).map_err(|_| Error::ExportFolder)?;
        let identity = identify(&file).map_err(|_| Error::ExportFolder)?;
        let available = fs2::available_space(&path)?;
        let dest = Self {
            path,
            identity,
            available,
            read_only: false,
            removable: false,
            kobo: false,
            mount_root: false,
        };
        #[cfg(target_os = "linux")]
        let mut dest = dest;
        #[cfg(target_os = "linux")]
        if let Ok(mounts) = linux::mounts()
            && let Some(mount) = mounts.iter().find(|m| m.id == dest.identity.mount)
        {
            dest.mount_root = dest.path == mount.root;
            dest.read_only = mount.read_only;
            dest.removable = mount.removable();
            dest.kobo = dest.removable
                && mount
                    .root
                    .join(".kobo")
                    .symlink_metadata()
                    .is_ok_and(|v| v.is_dir());
        }
        Ok(dest)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub(super) fn pin(&self) -> Result<File> {
        let file = open_dir(&self.path).map_err(|_| Error::DestinationChanged)?;
        if identify(&file).ok().as_ref() != Some(&self.identity) {
            return Err(Error::DestinationChanged);
        }
        if self.read_only {
            return Err(Error::ReadOnly);
        }
        Ok(file)
    }

    /// Only allow a fresh match for the exact reviewed removable mount root.
    #[cfg(target_os = "linux")]
    pub fn unmount(&self) -> bool {
        if !self.removable
            || self.pin().is_err()
            || !Self::drives().is_ok_and(|list| {
                list.iter()
                    .any(|d| d.identity == self.identity && d.path == self.path)
            })
        {
            return false;
        }
        use std::process::{Command, Stdio};
        let success = Command::new("gio")
            .args(["mount", "--unmount"])
            .arg(&self.path)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .is_ok_and(|status| status.success());
        success
            && linux::mounts().is_ok_and(|mounts| {
                !mounts
                    .iter()
                    .any(|m| m.id == self.identity.mount || m.root == self.path)
            })
    }
    /// Discovery is explicit. Never mount a device or read its book database.
    #[cfg(target_os = "linux")]
    pub fn drives() -> Result<Vec<Self>> {
        let mut found = Vec::new();
        for mount in linux::mounts()? {
            if mount.removable()
                && let Ok(dest) = Self::inspect(&mount.root)
                && dest.identity.mount == mount.id
                && dest.removable
            {
                found.push(dest)
            }
        }
        found.sort_by(|a, b| a.path.cmp(&b.path));
        Ok(found)
    }
}

#[cfg(target_os = "linux")]
mod linux {
    use std::{
        fs,
        os::unix::ffi::OsStringExt,
        path::{Path, PathBuf},
    };

    pub(super) struct Mount {
        pub id: u64,
        pub root: PathBuf,
        pub read_only: bool,
        device: String,
    }
    impl Mount {
        pub fn removable(&self) -> bool {
            if !["/run/media", "/media", "/mnt"]
                .iter()
                .any(|base| self.root.starts_with(base))
            {
                return false;
            }
            let Ok(sys) = Path::new("/sys/dev/block")
                .join(&self.device)
                .canonicalize()
            else {
                return false;
            };
            sys.ancestors().any(|dir| {
                dir.file_name()
                    .is_some_and(|name| name.as_encoded_bytes().starts_with(b"usb"))
                    || fs::read_to_string(dir.join("removable")).is_ok_and(|v| v.trim() == "1")
            })
        }
    }

    fn parse(line: &[u8]) -> Option<Mount> {
        let mut fields = line.split(|&b| b == b' ');
        let id = std::str::from_utf8(fields.next()?).ok()?.parse().ok()?;
        fields.next()?;
        let device = std::str::from_utf8(fields.next()?).ok()?.to_owned();
        if fields.next()? != b"/" {
            return None;
        }
        let mut bytes = fields.next()?.iter().copied();
        let mut path = Vec::new();
        while let Some(ch) = bytes.next() {
            path.push(if ch == b'\\' {
                let digits = [bytes.next()?, bytes.next()?, bytes.next()?];
                u8::from_str_radix(std::str::from_utf8(&digits).ok()?, 8).ok()?
            } else {
                ch
            });
        }
        let root = PathBuf::from(std::ffi::OsString::from_vec(path));
        let read_only = fields.next()?.split(|&b| b == b',').any(|v| v == b"ro");
        Some(Mount {
            id,
            root,
            read_only,
            device,
        })
    }

    pub(super) fn mounts() -> std::io::Result<Vec<Mount>> {
        Ok(fs::read("/proc/self/mountinfo")?
            .split(|&b| b == b'\n')
            .filter_map(parse)
            .collect())
    }

    #[test]
    fn parses_escaped_mount_names_and_excludes_subtree_binds() {
        let m =
            parse(br"72 31 8:2 / /run/media/a/My\040Reader ro,nosuid - vfat /dev/sda2 rw").unwrap();
        assert_eq!(m.root, Path::new("/run/media/a/My Reader"));
        assert!(m.read_only);
        assert!(parse(b"72 31 8:2 /subdir /mnt/test rw - vfat /dev/sda2 rw").is_none());
    }
}
