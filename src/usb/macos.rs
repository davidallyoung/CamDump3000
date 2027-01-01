use super::Speed;
use core_foundation::{
    base::{CFAllocatorRef, CFType, CFTypeRef, TCFType},
    dictionary::CFDictionaryRef,
    number::CFNumber,
    string::{CFString, CFStringRef},
};
use std::{
    ffi::{CStr, CString, c_char},
    mem::{MaybeUninit, size_of_val},
    os::unix::ffi::OsStrExt,
    path::Path,
    ptr,
};

#[link(name = "IOKit", kind = "framework")]
unsafe extern "C" {
    fn IOBSDNameMatching(port: u32, flags: u32, name: *const c_char) -> CFDictionaryRef;
    fn IOServiceGetMatchingService(port: u32, matching: CFDictionaryRef) -> u32;
    fn IOObjectRelease(entry: u32) -> i32;
    fn IOObjectConformsTo(entry: u32, class: *const c_char) -> u32;
    fn IORegistryEntryGetParentEntry(entry: u32, plane: *const c_char, parent: *mut u32) -> i32;
    fn IORegistryEntryCreateCFProperty(
        entry: u32,
        key: CFStringRef,
        allocator: CFAllocatorRef,
        options: u32,
    ) -> CFTypeRef;
}

struct Entry(u32);

impl Drop for Entry {
    fn drop(&mut self) {
        // SAFETY: the matching and parent calls each return one owned reference.
        unsafe {
            IOObjectRelease(self.0);
        }
    }
}

impl Entry {
    fn number(&self, key: &str) -> Option<i64> {
        let key = CFString::new(key);
        // SAFETY: both handles are live. Wrap the retained result exactly once.
        unsafe {
            let raw =
                IORegistryEntryCreateCFProperty(self.0, key.as_concrete_TypeRef(), ptr::null(), 0);
            if raw.is_null() {
                return None;
            }
            CFType::wrap_under_create_rule(raw)
                .downcast_into::<CFNumber>()?
                .to_i64()
        }
    }
}

pub(super) fn detect(root: &Path) -> Option<Speed> {
    // Use cached mount metadata. A synchronous statfs on a busy camera may
    // wait behind a long queue of video reads.
    let count = unsafe { libc::getfsstat(ptr::null_mut(), 0, libc::MNT_NOWAIT) };
    if count <= 0 {
        return None;
    }
    let mut mounts = vec![MaybeUninit::<libc::statfs>::uninit(); count as usize];
    // SAFETY: getfsstat receives the allocated capacity in bytes. Only inspect
    // initialized rows and the terminated mount and device names inside them.
    let count = unsafe {
        libc::getfsstat(
            mounts.as_mut_ptr().cast(),
            size_of_val(&mounts[..]).try_into().ok()?,
            libc::MNT_NOWAIT,
        )
    };
    let rows = mounts.get(..usize::try_from(count).ok()?)?;
    let device = rows.iter().find_map(|row| unsafe {
        let mount = row.assume_init_ref();
        let name = CStr::from_ptr(mount.f_mntonname.as_ptr());
        (name.to_bytes() == root.as_os_str().as_bytes())
            .then(|| CStr::from_ptr(mount.f_mntfromname.as_ptr()))
    })?;
    let disk = CString::new(device.to_bytes().strip_prefix(b"/dev/")?).ok()?;
    // Stop at the disk's first USB device so we never display an upstream hub's rate.
    // SAFETY: matching consumes the dictionary. Entry releases each returned handle.
    unsafe {
        let matching = IOBSDNameMatching(0, 0, disk.as_ptr());
        if matching.is_null() {
            return None;
        }
        let service = IOServiceGetMatchingService(0, matching);
        if service == 0 {
            return None;
        }
        let mut entry = Entry(service);
        while IOObjectConformsTo(entry.0, c"IOUSBHostDevice".as_ptr()) == 0 {
            let mut parent = 0;
            if IORegistryEntryGetParentEntry(entry.0, c"IOService".as_ptr(), &mut parent) != 0 {
                return None;
            }
            entry = Entry(parent);
        }
        speed(entry.number("UsbLinkSpeed"), entry.number("Device Speed"))
    }
}

fn speed(bps: Option<i64>, device_speed: Option<i64>) -> Option<Speed> {
    match (bps, device_speed) {
        (Some(12_000_000), _) | (None, Some(1)) => Some(Speed::Full),
        (Some(480_000_000), _) | (None, Some(2)) => Some(Speed::High),
        (Some(5_000_000_000), _) | (None, Some(3)) => Some(Speed::Super),
        (Some(10_000_000_000), _) | (None, Some(4)) => Some(Speed::SuperPlus),
        (Some(20_000_000_000), _) | (None, Some(5)) => Some(Speed::SuperPlusDual),
        _ => None,
    }
}

#[test]
fn actual_link_rate_takes_priority() {
    assert_eq!(speed(Some(480_000_000), Some(3)), Some(Speed::High));
    assert_eq!(speed(Some(5_000_000_000), None), Some(Speed::Super));
    assert_eq!(speed(None, Some(3)), Some(Speed::Super));
    assert_eq!(speed(None, None), None);
    assert_eq!(speed(Some(0), Some(3)), None);
}
