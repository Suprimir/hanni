//! Passive Linux discovery. USB events only trigger a rescan; the MTP helper
//! remains responsible for access, identity checks and all document operations.
use super::{Filter, Presence};
use crate::State;
use rune::AppHandle;
use std::{
    fs::{self, File},
    io::{self, Read},
    os::fd::{AsRawFd, FromRawFd},
    path::Path,
    time::Instant,
};

fn scan(root: &Path) -> io::Result<Presence> {
    let mut found = Presence::Absent;
    for entry in fs::read_dir(root)?.flatten() {
        if entry.file_name().as_encoded_bytes().contains(&b':') {
            continue;
        }
        let Ok(info) = fs::read_to_string(entry.path().join("uevent")) else {
            continue;
        };
        // Same family as kindle.c. This ID alone cannot identify a model.
        if !info.lines().any(|l| l == "DEVTYPE=usb_device")
            || !info.lines().any(|l| l.starts_with("PRODUCT=1949/9981/"))
        {
            continue;
        }
        if let Some(address) = info
            .lines()
            .find_map(|l| l.strip_prefix("DEVNAME=bus/usb/"))
        {
            if found.single() {
                return Ok(Presence::Multiple);
            }
            found = Presence::One(address.to_owned());
        }
    }
    Ok(found)
}

pub(crate) fn current() -> Presence {
    scan(Path::new("/sys/bus/usb/devices")).unwrap_or_default()
}

fn subscribe() -> io::Result<File> {
    // SAFETY: socket takes scalar arguments. A successful descriptor is new
    // and is transferred exactly once to File, including on bind failure.
    let fd = unsafe {
        libc::socket(
            libc::AF_NETLINK,
            libc::SOCK_DGRAM | libc::SOCK_CLOEXEC,
            libc::NETLINK_KOBJECT_UEVENT,
        )
    };
    if fd < 0 {
        return Err(io::Error::last_os_error());
    }
    // SAFETY: fd is owned above; zero initializes the reserved padding and
    // asks Linux to assign the port ID.
    let socket = unsafe { File::from_raw_fd(fd) };
    let mut addr: libc::sockaddr_nl = unsafe { std::mem::zeroed() };
    addr.nl_family = libc::AF_NETLINK as _;
    addr.nl_groups = 1 | 2; // kernel and post-processing udev notifications
    // SAFETY: addr is a fully initialized sockaddr_nl for the duration of bind.
    if unsafe {
        libc::bind(
            socket.as_raw_fd(),
            (&raw const addr).cast(),
            size_of_val(&addr) as _,
        )
    } < 0
    {
        return Err(io::Error::last_os_error());
    }
    Ok(socket)
}

fn usb_event(data: &[u8]) -> bool {
    let mut fields = data.split(|&b| b == 0);
    fields.clone().any(|v| v == b"SUBSYSTEM=usb")
        && fields.clone().any(|v| v == b"DEVTYPE=usb_device")
        && fields.any(|v| matches!(v, b"ACTION=add" | b"ACTION=remove" | b"ACTION=change"))
}

fn monitor(root: &Path, mut socket: Option<File>, mut publish: impl FnMut(Presence)) {
    let mut filter = Filter::default();
    let mut buffer = [0; 16384];
    loop {
        let next = scan(root).unwrap_or_default();
        if let Some(change) = filter.observe(next, Instant::now()) {
            publish(change);
        }
        loop {
            // Only arm a timeout while confirming a new address. Duplicate
            // kernel/udev events do not restart the deadline.
            if let Some((_, deadline)) = filter.pending {
                let left = deadline.saturating_duration_since(Instant::now());
                if left.is_zero() {
                    break;
                }
                let Some(ref fd) = socket else {
                    std::thread::sleep(left);
                    break;
                };
                let mut poll = libc::pollfd {
                    fd: fd.as_raw_fd(),
                    events: libc::POLLIN,
                    revents: 0,
                };
                let ms = left.as_nanos().div_ceil(1_000_000) as i32;
                // SAFETY: poll points to one live pollfd; fd stays open during the call.
                let ready = unsafe { libc::poll(&mut poll, 1, ms) };
                if ready == 0 {
                    break;
                }
                if ready < 0 {
                    if io::Error::last_os_error().kind() == io::ErrorKind::Interrupted {
                        continue;
                    }
                    return;
                }
            }
            let Some(socket) = &mut socket else { return };
            match socket.read(&mut buffer) {
                Ok(0) => return,
                Ok(n) if usb_event(&buffer[..n]) => break,
                Ok(_) => (),
                Err(e) if e.kind() == io::ErrorKind::Interrupted => (),
                Err(e) if e.raw_os_error() == Some(libc::ENOBUFS) => break,
                Err(_) => return,
            }
        }
    }
}

pub fn watch(ui: AppHandle<State>) {
    // Subscribe before enumerating so a connection during startup isn't lost.
    monitor(
        Path::new("/sys/bus/usb/devices"),
        subscribe().ok(),
        |next| {
            ui.update(move |s, tx| {
                s.usb_changed(next, tx);
                tx.instant();
            });
        },
    );
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_count_supported_physical_usb_devices() {
        let dir = tempfile::tempdir().unwrap();
        let root = dir.path();
        let add = |name: &str, product: &str, address: &str| {
            let path = root.join(name);
            fs::create_dir_all(&path).unwrap();
            fs::write(
                path.join("uevent"),
                format!("DEVNAME=bus/usb/{address}\nDEVTYPE=usb_device\nPRODUCT={product}/100\n"),
            )
            .unwrap();
        };
        add("1-1", "1949/99810", "001/002");
        add("1-2", "18d1/9981", "001/003");
        add("1-3:1.0", "1949/9981", "001/004");
        assert_eq!(scan(root).unwrap(), Presence::Absent);
        add("1-3", "1949/9981", "001/004");
        assert_eq!(scan(root).unwrap(), Presence::One("001/004".into()));
        add("1-4", "1949/9981", "001/005");
        assert_eq!(scan(root).unwrap(), Presence::Multiple);
        fs::remove_dir_all(root.join("1-3")).unwrap();
        assert_eq!(scan(root).unwrap(), Presence::One("001/005".into()));
        fs::remove_dir_all(root.join("1-4")).unwrap();
        assert_eq!(scan(root).unwrap(), Presence::Absent);
    }

    #[test]
    fn kernel_and_udev_events_only_wake_discovery_for_usb_devices() {
        assert!(usb_event(
            b"add@/devices/a\0ACTION=add\0SUBSYSTEM=usb\0DEVTYPE=usb_device\0"
        ));
        assert!(usb_event(
            b"libudev\0\xff\0ACTION=remove\0DEVTYPE=usb_device\0SUBSYSTEM=usb\0"
        ));
        assert!(!usb_event(
            b"ACTION=add\0SUBSYSTEM=usb\0DEVTYPE=usb_interface\0"
        ));
        assert!(!usb_event(
            b"ACTION=change\0SUBSYSTEM=block\0DEVTYPE=disk\0"
        ));
    }
}
