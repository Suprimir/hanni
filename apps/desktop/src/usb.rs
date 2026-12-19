//! Passive Kindle discovery shared by the platform monitors.
use std::time::{Duration, Instant};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub(crate) use linux::current;
#[cfg(target_os = "linux")]
pub use linux::watch;
#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::watch;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub enum Presence {
    #[default]
    Absent,
    // Ephemeral OS address (USB bus/address or Windows device node).
    One(String),
    Multiple,
}

impl Presence {
    pub fn single(&self) -> bool {
        matches!(self, Self::One(_))
    }
}

// A Paperwhite can enumerate briefly (60–80 ms) before returning in MTP mode.
const SETTLE: Duration = Duration::from_millis(300);

#[derive(Default)]
struct Filter {
    visible: Presence,
    pending: Option<(String, Instant)>,
}

impl Filter {
    fn observe(&mut self, next: Presence, now: Instant) -> Option<Presence> {
        if next == self.visible {
            self.pending = None;
            return None;
        }
        if let Presence::One(address) = &next {
            match &self.pending {
                Some((id, deadline)) if id == address => {
                    if now < *deadline {
                        return None;
                    }
                }
                _ => {
                    self.pending = Some((address.clone(), now + SETTLE));
                    // Retire a previous reader immediately, even if its removal
                    // and a new connection arrived in the same scan.
                    if self.visible != Presence::Absent {
                        self.visible = Presence::Absent;
                        return Some(Presence::Absent);
                    }
                    return None;
                }
            }
        }
        self.pending = None;
        self.visible = next.clone();
        Some(next)
    }
}

#[cfg(any(windows, test))]
fn is_kindle_usb_id(id: &str) -> bool {
    let mut parts = id.split('\\');
    parts.next().is_some_and(|s| s.eq_ignore_ascii_case("USB"))
        && parts
            .next()
            .is_some_and(|s| s.eq_ignore_ascii_case("VID_1949&PID_9981"))
        && parts.next().is_some_and(|s| !s.is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_matches_only_the_supported_usb_node() {
        assert!(is_kindle_usb_id(r"USB\VID_1949&PID_9981\ABC"));
        assert!(is_kindle_usb_id(r"usb\vid_1949&pid_9981\123"));
        for id in [
            r"USB\VID_1949&PID_99810\ABC",
            r"USB\VID_18D1&PID_9981\ABC",
            r"SWD\WPDBUSENUM\USB\VID_1949&PID_9981\ABC",
            r"USB\VID_1949&PID_9981&MI_00\ABC",
        ] {
            assert!(!is_kindle_usb_id(id));
        }
    }

    #[test]
    fn paperwhite_reenumeration_only_publishes_the_stable_address() {
        let start = Instant::now();
        for (pulse, gap) in [
            (60, 1509),
            (66, 1562),
            (79, 1479),
            (74, 1435),
            (72, 1440),
            (66, 1477),
        ] {
            let mut filter = Filter::default();
            let at = |ms| start + Duration::from_millis(ms);
            let first = Presence::One("005/033".into());
            let stable = Presence::One("005/034".into());
            assert_eq!(filter.observe(first.clone(), start), None);
            assert_eq!(filter.observe(first, at(16)), None);
            assert_eq!(filter.observe(Presence::Absent, at(pulse)), None);
            assert!(filter.pending.is_none());
            let connected = pulse + gap;
            for offset in [0, 11, 299] {
                assert_eq!(filter.observe(stable.clone(), at(connected + offset)), None);
            }
            assert_eq!(
                filter.observe(stable.clone(), at(connected + 300)),
                Some(stable)
            );
            assert_eq!(
                filter.observe(Presence::Absent, at(connected + 301)),
                Some(Presence::Absent)
            );
        }
    }

    #[test]
    fn replacement_must_wait_for_its_own_deadline() {
        let mut filter = Filter::default();
        let start = Instant::now();
        let a = Presence::One("005/031".into());
        let b = Presence::One("005/032".into());
        assert_eq!(filter.observe(a.clone(), start), None);
        assert_eq!(
            filter.observe(b.clone(), start + Duration::from_millis(250)),
            None
        );
        assert_eq!(filter.observe(b.clone(), start + SETTLE), None);
        assert_eq!(filter.observe(b.clone(), start + SETTLE * 2), Some(b));
        assert_eq!(
            filter.observe(a, start + SETTLE * 3),
            Some(Presence::Absent)
        );
        assert_eq!(
            filter.observe(Presence::Multiple, start + SETTLE * 3),
            Some(Presence::Multiple)
        );
    }
}
