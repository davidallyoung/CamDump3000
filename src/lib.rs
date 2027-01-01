pub mod library;
pub mod meter;
pub mod usb;
pub mod volumes;

use anyhow::{Context, Result, ensure};
use library::Library;
use meter::Meter;
use serde::{Deserialize, Serialize};
use std::{
    fs,
    path::{Path, PathBuf},
    sync::Mutex,
    thread,
    time::Instant,
};
use volumes::{Volume, volume_id};

/// Scan the whole camera, excluding links, system files and macOS packages.
pub fn scan(root: &Path) -> Result<Vec<PathBuf>> {
    let mut folders = vec![root.to_owned()];
    let mut files = Vec::new();
    while let Some(folder) = folders.pop() {
        for entry in
            fs::read_dir(&folder).with_context(|| format!("Cannot scan {}", folder.display()))?
        {
            let entry = entry?;
            let name = entry.file_name().to_string_lossy().to_ascii_lowercase();
            if name.starts_with('.') {
                continue;
            }
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                use windows_sys::Win32::Storage::FileSystem::{
                    FILE_ATTRIBUTE_HIDDEN, FILE_ATTRIBUTE_REPARSE_POINT, FILE_ATTRIBUTE_SYSTEM,
                };
                let skip =
                    FILE_ATTRIBUTE_HIDDEN | FILE_ATTRIBUTE_REPARSE_POINT | FILE_ATTRIBUTE_SYSTEM;
                if entry.metadata()?.file_attributes() & skip != 0 {
                    continue;
                }
            }
            let kind = entry.file_type()?;
            if kind.is_dir() && !name.ends_with(".app") && !name.ends_with(".photoslibrary") {
                folders.push(entry.path());
            } else if kind.is_file() && name.ends_with(".mp4") {
                files.push(entry.path());
            }
        }
    }
    files.sort();
    Ok(files)
}

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Destination {
    pub path: PathBuf,
    pub id: String,
}

impl Destination {
    pub fn new(path: PathBuf) -> Result<Self> {
        ensure!(path.is_dir(), "Destination folder is unavailable");
        Ok(Self {
            id: volume_id(&path)?,
            path,
        })
    }

    fn check(&self) -> Result<()> {
        ensure!(
            self.path.is_dir() && volume_id(&self.path)? == self.id,
            "Destination was disconnected or replaced"
        );
        Ok(())
    }
}

pub fn default_folder() -> PathBuf {
    dirs::video_dir()
        .or_else(|| dirs::home_dir().map(|h| h.join("Movies")))
        .expect("No home directory")
        .join("CamDump3000")
}

/// Query only the selected drive. A missing custom mount must never fall back
/// to the startup disk. The default folder may not exist until the first import.
pub fn available_space(destination: Option<&Destination>) -> Option<u64> {
    if let Some(folder) = destination {
        folder.check().ok()?;
        return volumes::free_bytes(&folder.path);
    }
    let default = default_folder();
    for path in default.ancestors() {
        if path.try_exists().ok()? {
            return volumes::free_bytes(path);
        }
    }
    None
}

#[derive(Default)]
pub struct Progress {
    pub meter: Option<Meter>,
    pub found: usize,
    pub active: Vec<PathBuf>,
    pub imported: usize,
    pub duplicates: usize,
    pub errors: Vec<String>,
}

pub fn import(
    cameras: &[Volume],
    destination: Option<Destination>,
    moving: bool,
    workers: usize,
    progress: &Mutex<Progress>,
) -> Result<()> {
    ensure!(!cameras.is_empty(), "Connect a selected camera first");
    let mut jobs = Vec::new();
    for camera in cameras {
        let discovery = volume_id(&camera.root).and_then(|id| {
            ensure!(id == camera.id, "Camera changed during scan");
            scan(&camera.root)
        });
        let files = match discovery {
            Ok(files) => files,
            Err(e) => {
                progress
                    .lock()
                    .unwrap()
                    .errors
                    .push(format!("{} — {e:#}", camera.name));
                continue;
            }
        };
        progress.lock().unwrap().found += files.len();
        for (index, file) in files.into_iter().enumerate() {
            match file.symlink_metadata() {
                Ok(meta) => jobs.push((index, camera, file, meta.len())),
                Err(e) => progress
                    .lock()
                    .unwrap()
                    .errors
                    .push(format!("{} — {e}", file.display())),
            }
        }
    }
    if jobs.is_empty() {
        return Ok(());
    }
    // Interleave internal storage and SD card jobs instead of exhausting one first.
    jobs.sort_by_key(|job| job.0);
    let dest = match destination {
        Some(folder) => folder,
        None => {
            let path = default_folder();
            fs::create_dir_all(&path)?;
            Destination::new(path)?
        }
    };
    dest.check()?;
    ensure!(
        cameras.iter().all(|c| c.id != dest.id),
        "Choose a destination outside the camera"
    );
    transfer(jobs, &dest, moving, workers, progress)
}

fn transfer(
    jobs: Vec<(usize, &Volume, PathBuf, u64)>,
    dest: &Destination,
    moving: bool,
    workers: usize,
    progress: &Mutex<Progress>,
) -> Result<()> {
    let library = Library::open(&dest.path)?;
    let validate = |camera: &Volume, path: &Path| -> Result<()> {
        ensure!(
            volume_id(path)? == camera.id,
            "Camera disconnected or replaced"
        );
        dest.check()
    };
    let limit = workers.clamp(1, 8).min(jobs.len());
    let total = jobs.iter().map(|job| job.3).sum();
    progress.lock().unwrap().meter = Some(Meter::new(total, Instant::now()));
    let queue = Mutex::new(jobs.into_iter());
    thread::scope(|scope| {
        for _ in 0..limit {
            scope.spawn(|| {
                loop {
                    let job = queue.lock().unwrap().next();
                    let Some((_, camera, path, size)) = job else {
                        break;
                    };
                    progress.lock().unwrap().active.push(path.clone());
                    let check = || validate(camera, &path);
                    let mut read = 0;
                    let result = check().and_then(|()| {
                        library.ingest_with_progress(&path, moving, check, |bytes| {
                            read += bytes;
                            let mut state = progress.lock().unwrap();
                            state.meter.as_mut().unwrap().record(bytes, Instant::now());
                        })
                    });
                    let mut state = progress.lock().unwrap();
                    state.active.retain(|p| p != &path);
                    match result {
                        Ok(saved) if saved.duplicate => state.duplicates += 1,
                        Ok(_) => state.imported += 1,
                        Err(error) => {
                            state
                                .meter
                                .as_mut()
                                .unwrap()
                                .skip_unread(size.saturating_sub(read));
                            state.errors.push(format!("{} — {error:#}", path.display()));
                        }
                    }
                }
            });
        }
    });
    progress
        .lock()
        .unwrap()
        .meter
        .as_mut()
        .unwrap()
        .finish(Instant::now());
    Ok(())
}

#[test]
fn parallel_progress_and_volume_guards() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let folder = temp.path().join("Library");
    fs::create_dir(&folder)?;
    let dest = Destination::new(folder.clone())?;
    let camera = Volume {
        id: dest.id.clone(),
        root: temp.path().join("Camera"),
        name: "Card".into(),
    };
    fs::create_dir(&camera.root)?;
    for i in 0..8 {
        let data = if i == 7 { vec![] } else { vec![i % 6] };
        fs::write(camera.root.join(format!("{i}.mp4")), data)?;
    }
    // A camera cannot also be its own destination.
    let status = Mutex::new(Progress::default());
    assert!(
        import(
            std::slice::from_ref(&camera),
            Some(dest.clone()),
            true,
            3,
            &status
        )
        .is_err()
    );
    assert_eq!(status.lock().unwrap().found, 8);
    let jobs = scan(&camera.root)?
        .into_iter()
        .enumerate()
        .map(|(i, p)| (i, &camera, p.clone(), p.metadata().unwrap().len()))
        .collect();
    transfer(jobs, &dest, true, 3, &status)?;
    let end = status.into_inner()?;
    assert!(end.active.is_empty());
    let stats = end.meter.unwrap().stats();
    // All seven non-empty files crossed the camera connection, including the
    // duplicate. The destination verification pass must not count a second time.
    assert_eq!(stats.transferred, 7);
    assert_eq!(stats.remaining, 0);
    assert_eq!(stats.fraction, 1.0);
    assert_eq!((end.imported, end.duplicates, end.errors.len()), (6, 1, 1));
    assert_eq!(scan(&camera.root)?, [camera.root.join("7.mp4")]);
    let missing = Destination {
        id: dest.id,
        path: temp.path().join("offline"),
    };
    assert!(missing.check().is_err());
    assert!(!missing.path.exists());
    Ok(())
}

#[test]
fn free_space_requires_the_selected_volume_and_folder() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let mut destination = Destination::new(dir.path().to_owned())?;
    assert!(available_space(Some(&destination)).is_some());
    destination.id.push_str("-replaced");
    assert_eq!(available_space(Some(&destination)), None);
    destination.id = volume_id(dir.path())?;
    destination.path.push("missing");
    assert_eq!(available_space(Some(&destination)), None);
    assert!(!destination.path.exists());
    Ok(())
}
