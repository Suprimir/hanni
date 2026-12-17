//! Listen for Windows Portable Devices interfaces, not generic storage volumes.
//! No MTP session is opened. Only a transient devnode reaches the UI.
use super::{Filter, Presence};
use crate::State;
use rune::AppHandle;
use std::{
    ffi::c_void,
    ptr::{null, null_mut},
    sync::OnceLock,
    thread::{self, Thread},
    time::{Duration, Instant},
};
use windows_sys::Win32::Devices::{
    DeviceAndDriverInstallation::*,
    PortableDevices::GUID_DEVINTERFACE_WPD,
    Properties::{DEVPKEY_Device_InstanceId, DEVPROP_TYPE_STRING},
};

// The app owns one monitor for its lifetime. A notification only wakes it;
// unpark also retains a wakeup that arrives between enumeration and park.
static MONITOR: OnceLock<Thread> = OnceLock::new();

unsafe extern "system" fn changed(
    _: HCMNOTIFICATION,
    _: *const c_void,
    _: CM_NOTIFY_ACTION,
    _: *const CM_NOTIFY_EVENT_DATA,
    _: u32,
) -> u32 {
    if let Some(monitor) = MONITOR.get() {
        monitor.unpark();
    }
    0
}

fn subscribe() -> Option<HCMNOTIFICATION> {
    let mut filter = CM_NOTIFY_FILTER {
        cbSize: size_of::<CM_NOTIFY_FILTER>() as u32,
        FilterType: CM_NOTIFY_FILTER_TYPE_DEVICEINTERFACE,
        ..Default::default()
    };
    filter.u.DeviceInterface.ClassGuid = GUID_DEVINTERFACE_WPD;
    let mut handle = null_mut();
    // SAFETY: the filter and output are valid for this call. The callback
    // uses static storage only; it never dereferences user data.
    let rc = unsafe { CM_Register_Notification(&filter, null(), Some(changed), &mut handle) };
    (rc == CR_SUCCESS).then_some(handle)
}

fn kindle_node(path: &[u16]) -> Option<u32> {
    let mut id = [0u16; MAX_DEVICE_ID_LEN as usize];
    let mut bytes = size_of_val(&id) as u32;
    let mut kind = 0;
    let mut node = 0;
    // SAFETY: path includes its terminating NUL from the interface list.
    // Property sizes are bytes, CM_Get_Device_IDW lengths are UTF-16 units.
    unsafe {
        if CM_Get_Device_Interface_PropertyW(
            path.as_ptr(),
            &DEVPKEY_Device_InstanceId,
            &mut kind,
            id.as_mut_ptr().cast(),
            &mut bytes,
            0,
        ) != CR_SUCCESS
            || kind != DEVPROP_TYPE_STRING
            || CM_Locate_DevNodeW(&mut node, id.as_ptr(), CM_LOCATE_DEVNODE_NORMAL) != CR_SUCCESS
        {
            return None;
        }
        // WPD can be exposed by a child of the actual USB device.
        loop {
            if CM_Get_Device_IDW(node, id.as_mut_ptr(), id.len() as u32, 0) != CR_SUCCESS {
                return None;
            }
            let len = id.iter().position(|&c| c == 0)?;
            if super::is_kindle_usb_id(&String::from_utf16_lossy(&id[..len])) {
                return Some(node);
            }
            let mut parent = 0;
            if CM_Get_Parent(&mut parent, node, 0) != CR_SUCCESS {
                return None;
            }
            node = parent;
        }
    }
}

fn scan() -> Option<Presence> {
    let flags = CM_GET_DEVICE_INTERFACE_LIST_PRESENT;
    // Another interface may arrive between the size and list calls.
    for _ in 0..3 {
        let mut len = 0;
        // SAFETY: len is writable; null requests interfaces from all devices.
        if unsafe {
            CM_Get_Device_Interface_List_SizeW(&mut len, &GUID_DEVINTERFACE_WPD, null(), flags)
        } != CR_SUCCESS
        {
            return None;
        }
        let mut list = vec![0u16; len as usize];
        // SAFETY: list has exactly len UTF-16 elements and lives through the call.
        match unsafe {
            CM_Get_Device_Interface_ListW(
                &GUID_DEVINTERFACE_WPD,
                null(),
                list.as_mut_ptr(),
                len,
                flags,
            )
        } {
            CR_BUFFER_SMALL => continue,
            CR_SUCCESS => (),
            _ => return None,
        }
        let mut found = None;
        for path in list
            .split_inclusive(|&c| c == 0)
            .take_while(|p| p.len() > 1)
        {
            if path.last() == Some(&0)
                && let Some(node) = kindle_node(path)
            {
                if found.is_some_and(|old| old != node) {
                    return Some(Presence::Multiple);
                }
                found = Some(node);
            }
        }
        return Some(found.map_or(Presence::Absent, |node| Presence::One(node.to_string())));
    }
    None
}

pub fn watch(ui: AppHandle<State>) {
    if MONITOR.set(thread::current()).is_err() {
        return;
    }
    let mut subscription = subscribe();
    let mut filter = Filter::default();
    loop {
        let current = scan();
        let retry = current.is_none() || subscription.is_none();
        if let Some(next) = filter.observe(current.unwrap_or_default(), Instant::now()) {
            ui.update(move |s, tx| {
                s.windows_reader = next;
                tx.instant();
            });
        }
        if let Some((_, deadline)) = filter.pending {
            thread::park_timeout(deadline.saturating_duration_since(Instant::now()));
        } else if retry {
            thread::park_timeout(Duration::from_secs(2));
            if subscription.is_none() {
                subscription = subscribe();
            }
        } else {
            thread::park();
        }
    }
}
