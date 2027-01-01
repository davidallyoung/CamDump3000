use anyhow::Result;
use std::path::{Path, PathBuf};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Volume {
    pub id: String,
    pub name: String,
    pub root: PathBuf,
}

/// Enumerate candidates only. A DCIM directory or a familiar name is never
/// enough to authorize an automatic import.
pub fn mounted() -> Result<Vec<Volume>> {
    let mut volumes = platform::candidates()?;
    volumes.sort_by(|a, b| a.root.cmp(&b.root));
    Ok(volumes)
}

pub(crate) fn free_bytes(folder: &Path) -> Option<u64> {
    platform::free_bytes(folder)
}

pub fn volume_id(path: &Path) -> Result<String> {
    Ok(platform::identity(path)?.0)
}

#[test]
fn volume_id_is_stable_across_paths_and_rejects_missing_paths() -> Result<()> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR"));
    let id = volume_id(root)?;
    assert!(!id.is_empty());
    assert_eq!(id, volume_id(&root.join("src/volumes.rs"))?);
    assert!(volume_id(&root.join("src/volumes.rs/missing")).is_err());
    Ok(())
}

#[cfg(target_os = "macos")]
mod platform {
    use super::*;
    use anyhow::ensure;
    use std::{ffi::CString, fs, io, os::unix::ffi::OsStrExt, os::unix::fs::MetadataExt};

    pub(super) fn free_bytes(folder: &Path) -> Option<u64> {
        let path = CString::new(folder.as_os_str().as_bytes()).ok()?;
        let mut stats = std::mem::MaybeUninit::uninit();
        // SAFETY: the path is NUL-terminated and statfs initializes stats on success.
        let stats = unsafe {
            if libc::statfs(path.as_ptr(), stats.as_mut_ptr()) != 0 {
                return None;
            }
            stats.assume_init()
        };
        stats.f_bavail.checked_mul(u64::from(stats.f_bsize))
    }

    // getattrlist returns a length followed by requested attributes in bit order.
    #[repr(C)]
    #[derive(Default)]
    struct Attributes {
        length: u32,
        flags: u32,
        uuid: [u8; 16],
    }

    pub(super) fn identity(path: &Path) -> Result<(String, u32)> {
        let path = CString::new(path.as_os_str().as_bytes())?;
        let mut request = libc::attrlist {
            bitmapcount: libc::ATTR_BIT_MAP_COUNT,
            reserved: 0,
            commonattr: 0,
            volattr: libc::ATTR_VOL_INFO | libc::ATTR_VOL_MOUNTFLAGS | libc::ATTR_VOL_UUID,
            dirattr: 0,
            fileattr: 0,
            forkattr: 0,
        };
        let mut reply = Attributes::default();
        // SAFETY: the C string, request and correctly sized reply live through the call.
        let status = unsafe {
            libc::getattrlist(
                path.as_ptr(),
                (&raw mut request).cast(),
                (&raw mut reply).cast(),
                size_of::<Attributes>(),
                0,
            )
        };
        if status != 0 {
            return Err(io::Error::last_os_error().into());
        }
        ensure!(
            reply.length as usize == size_of::<Attributes>() && reply.uuid != [0; 16],
            "Volume has no persistent UUID"
        );
        Ok((
            format!("{:032X}", u128::from_be_bytes(reply.uuid)),
            reply.flags,
        ))
    }

    pub(super) fn candidates() -> Result<Vec<Volume>> {
        let base = Path::new("/Volumes");
        let host = fs::metadata(base)?.dev();
        let mut volumes = Vec::new();
        for entry in fs::read_dir(base)?.flatten() {
            let root = entry.path();
            // Skip the startup volume symlink and stale, unmounted folders.
            if !entry
                .metadata()
                .is_ok_and(|m| m.is_dir() && m.dev() != host)
            {
                continue;
            }
            let Ok((id, flags)) = identity(&root) else {
                continue;
            };
            if flags & libc::MNT_LOCAL as u32 == 0 || !root.join("DCIM").is_dir() {
                continue;
            }
            volumes.push(Volume {
                id,
                name: entry.file_name().to_string_lossy().into_owned(),
                root,
            });
        }
        Ok(volumes)
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{env, io, os::windows::ffi::OsStrExt, ptr::null_mut};
    use windows_sys::Win32::{
        Storage::FileSystem::{
            GetDiskFreeSpaceExW, GetDriveTypeW, GetLogicalDrives, GetVolumeInformationW,
            GetVolumeNameForVolumeMountPointW, GetVolumePathNameW,
        },
        System::WindowsProgramming::{DRIVE_FIXED, DRIVE_REMOVABLE},
    };

    fn wide(path: &Path) -> Vec<u16> {
        path.as_os_str().encode_wide().chain([0]).collect()
    }

    pub(super) fn free_bytes(folder: &Path) -> Option<u64> {
        let path = wide(folder);
        let mut available = 0;
        // SAFETY: the path and caller-available output are valid for this call.
        // The other two outputs are optional.
        let ok =
            unsafe { GetDiskFreeSpaceExW(path.as_ptr(), &mut available, null_mut(), null_mut()) };
        (ok != 0).then_some(available)
    }

    fn text(buffer: &[u16]) -> String {
        let end = buffer.iter().position(|&c| c == 0).unwrap_or(buffer.len());
        String::from_utf16_lossy(&buffer[..end])
    }

    pub(super) fn identity(path: &Path) -> Result<(String, String)> {
        let path = wide(&path.canonicalize()?);
        let mut mount = vec![0; path.len() + 2];
        let mut guid = [0; 64];
        let mut label = [0; 261];
        let mut serial = 0;
        // SAFETY: inputs are NUL terminated and every writable buffer has the
        // declared capacity in UTF-16 code units. Unused outputs are optional.
        let ok = unsafe {
            GetVolumePathNameW(path.as_ptr(), mount.as_mut_ptr(), mount.len() as u32) != 0
                && GetVolumeNameForVolumeMountPointW(
                    mount.as_ptr(),
                    guid.as_mut_ptr(),
                    guid.len() as u32,
                ) != 0
                && GetVolumeInformationW(
                    mount.as_ptr(),
                    label.as_mut_ptr(),
                    label.len() as u32,
                    &mut serial,
                    null_mut(),
                    null_mut(),
                    null_mut(),
                    0,
                ) != 0
        };
        if !ok {
            return Err(io::Error::last_os_error().into());
        }
        // Include the filesystem serial so a format or card swap invalidates enrollment.
        Ok((format!("{}-{serial:08X}", text(&guid)), text(&label)))
    }

    pub(super) fn candidates() -> Result<Vec<Volume>> {
        let system = env::var("SystemDrive")?;
        // SAFETY: GetLogicalDrives takes no arguments.
        let drives = unsafe { GetLogicalDrives() };
        if drives == 0 {
            return Err(io::Error::last_os_error().into());
        }
        let mut volumes = Vec::new();
        for i in 0..26 {
            if drives & (1 << i) == 0 {
                continue;
            }
            let drive = format!("{}:", char::from(b'A' + i));
            if drive.eq_ignore_ascii_case(&system) {
                continue;
            }
            let root = PathBuf::from(format!("{drive}\\"));
            // SAFETY: the drive root ends with a backslash and NUL.
            let kind = unsafe { GetDriveTypeW(wide(&root).as_ptr()) };
            if !matches!(kind, DRIVE_FIXED | DRIVE_REMOVABLE) || !root.join("DCIM").is_dir() {
                continue;
            }
            let Ok((id, label)) = identity(&root) else {
                continue;
            };
            let name = if label.is_empty() {
                drive
            } else {
                format!("{label} ({drive})")
            };
            volumes.push(Volume { id, name, root });
        }
        Ok(volumes)
    }
}
