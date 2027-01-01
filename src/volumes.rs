use anyhow::{Context, Result, ensure};
use std::{
    collections::HashSet,
    path::{Path, PathBuf},
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Volume {
    pub id: String,
    pub name: String,
    pub root: PathBuf,
}

pub(crate) fn check_unique(cameras: &[Volume]) -> Result<()> {
    let mut ids = HashSet::new();
    ensure!(
        cameras.iter().all(|v| ids.insert(&v.id)),
        "Two camera drives share a volume ID. Connect only one at a time."
    );
    Ok(())
}

/// Keep every observed mount point, even when its identity or DCIM folder
/// cannot be read. Recovering access is not evidence of a new connection.
#[derive(Default)]
pub struct Snapshot {
    roots: Vec<PathBuf>,
    cameras: Vec<Volume>,
}

impl Snapshot {
    pub fn new(roots: Vec<PathBuf>, mut cameras: Vec<Volume>) -> Result<Self> {
        check_unique(&cameras)?;
        cameras.sort_by(|a, b| a.root.cmp(&b.root));
        Ok(Self { roots, cameras })
    }

    pub fn cameras(&self) -> &[Volume] {
        &self.cameras
    }

    pub fn saw(&self, camera: &Volume) -> bool {
        self.roots.contains(&camera.root) || self.cameras.iter().any(|v| v.id == camera.id)
    }

    pub(crate) fn require(&self, camera: &Volume) -> Result<()> {
        ensure!(
            self.cameras
                .iter()
                .any(|v| v.id == camera.id && v.root == camera.root),
            "Selected camera is unavailable or changed. Check the drive and retry."
        );
        Ok(())
    }
}

pub fn discover() -> Result<Snapshot> {
    platform::candidates()
}

pub fn mounted() -> Result<Vec<Volume>> {
    Ok(discover()?.cameras)
}

fn has_dcim(root: &Path) -> Result<bool> {
    #[cfg(windows)]
    use windows_sys::Win32::Foundation::{ERROR_NO_MEDIA_IN_DRIVE, ERROR_NOT_READY};

    match root.join("DCIM").metadata() {
        Ok(metadata) => Ok(metadata.is_dir()),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(false),
        #[cfg(windows)]
        Err(e)
            if matches!(
                e.raw_os_error().map(|n| n as u32),
                Some(ERROR_NOT_READY | ERROR_NO_MEDIA_IN_DRIVE)
            ) =>
        {
            Ok(false)
        }
        Err(e) => Err(e).with_context(|| format!("Cannot inspect {}", root.display())),
    }
}

#[test]
fn missing_camera_folder_is_distinct_from_a_failed_probe() -> Result<()> {
    let card = tempfile::tempdir()?;
    assert!(!has_dcim(card.path())?);
    let dcim = card.path().join("DCIM");
    std::fs::create_dir(&dcim)?;
    assert!(has_dcim(card.path())?);
    #[cfg(unix)]
    {
        std::fs::remove_dir(&dcim)?;
        std::os::unix::fs::symlink(&dcim, &dcim)?;
        assert!(has_dcim(card.path()).is_err());
    }
    Ok(())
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

    pub(super) fn candidates() -> Result<Snapshot> {
        let base = Path::new("/Volumes");
        let host = fs::metadata(base)?.dev();
        let mut volumes = Vec::new();
        let mut roots = Vec::new();
        for entry in fs::read_dir(base)? {
            let entry = entry?;
            let root = entry.path();
            roots.push(root.clone());
            // Skip the startup volume symlink and stale, unmounted folders.
            let metadata = entry.metadata()?;
            if !metadata.is_dir() || metadata.dev() == host {
                continue;
            }
            let info = identity(&root);
            if matches!(info, Ok((_, flags)) if flags & libc::MNT_LOCAL as u32 == 0)
                || !has_dcim(&root)?
            {
                continue;
            }
            let (id, _) = info.with_context(|| format!("Cannot identify {}", root.display()))?;
            volumes.push(Volume {
                id,
                name: entry.file_name().to_string_lossy().into_owned(),
                root,
            });
        }
        Snapshot::new(roots, volumes)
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

    pub(super) fn candidates() -> Result<Snapshot> {
        let system = env::var("SystemDrive")?;
        // SAFETY: GetLogicalDrives takes no arguments.
        let drives = unsafe { GetLogicalDrives() };
        if drives == 0 {
            return Err(io::Error::last_os_error().into());
        }
        let mut volumes = Vec::new();
        let mut roots = Vec::new();
        for i in 0..26 {
            if drives & (1 << i) == 0 {
                continue;
            }
            let drive = format!("{}:", char::from(b'A' + i));
            if drive.eq_ignore_ascii_case(&system) {
                continue;
            }
            let root = PathBuf::from(format!("{drive}\\"));
            roots.push(root.clone());
            // SAFETY: the drive root ends with a backslash and NUL.
            let kind = unsafe { GetDriveTypeW(wide(&root).as_ptr()) };
            if !matches!(kind, DRIVE_FIXED | DRIVE_REMOVABLE) || !has_dcim(&root)? {
                continue;
            }
            let (id, label) =
                identity(&root).with_context(|| format!("Cannot identify {drive}"))?;
            let name = if label.is_empty() {
                drive
            } else {
                format!("{label} ({drive})")
            };
            volumes.push(Volume { id, name, root });
        }
        Snapshot::new(roots, volumes)
    }
}
