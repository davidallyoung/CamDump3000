pub mod library;
pub mod meter;
pub mod usb;
pub mod volumes;

use anyhow::{Context, Result, ensure};
use library::Library;
use meter::Meter;
use serde::{Deserialize, Serialize};
use std::{
    collections::HashSet,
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

pub fn data_size(bytes: u64) -> String {
    match bytes {
        0..=999 => format!("{bytes} B"),
        1_000..=999_999 => format!("{:.1} KB", bytes as f64 / 1e3),
        1_000_000..=999_999_999 => format!("{:.1} MB", bytes as f64 / 1e6),
        _ => format!("{:.2} GB", bytes as f64 / 1e9),
    }
}

const SPACE_RESERVE: u64 = 16_000_000; // Catalog updates and filesystem overhead.
type Job<'a> = (usize, &'a Volume, PathBuf, u64);

fn batch_size(mut sizes: impl Iterator<Item = u64>) -> Result<u64> {
    sizes
        .try_fold(0, u64::checked_add)
        .context("Import stopped. The combined video size is too large to calculate.")
}

fn check_space(total: u64, free: u64) -> Result<()> {
    let required = total
        .checked_add(SPACE_RESERVE)
        .context("Import size overflow")?;
    ensure!(
        free >= required,
        "Not enough space on the destination drive. No files were transferred.\n\
         After excluding duplicates, this batch needs {} including a {} MB buffer. The drive has {} free.\n\
         Free up about {} or choose another drive, then retry.",
        data_size(required),
        SPACE_RESERVE / 1_000_000,
        data_size(free),
        data_size(required - free)
    );
    Ok(())
}

#[derive(Default)]
pub struct Progress {
    pub meter: Option<Meter>,
    pub found: usize,
    pub checking_samples: Option<(usize, usize)>,
    pub skipped: Vec<PathBuf>,
    pub sampled_bytes: u64,
    pub checking_duplicates: Option<(usize, usize)>,
    pub active: Vec<PathBuf>,
    pub imported: usize,
    pub duplicates: usize,
    pub errors: Vec<String>,
    // A new batch gets fresh progress. A later successful scan cannot restore
    // permission to remove files from an interrupted batch.
    pub removal_blocked: bool,
}

#[derive(Clone, Copy)]
pub struct ImportOptions {
    pub moving: bool,
    pub workers: usize,
    pub skip_likely: bool,
}

pub fn import(
    cameras: &[Volume],
    destination: Option<Destination>,
    moving: bool,
    workers: usize,
    progress: &Mutex<Progress>,
) -> Result<()> {
    import_with_options(
        cameras,
        destination,
        ImportOptions {
            moving,
            workers,
            skip_likely: false,
        },
        progress,
    )
}

pub fn import_with_options(
    cameras: &[Volume],
    destination: Option<Destination>,
    options: ImportOptions,
    progress: &Mutex<Progress>,
) -> Result<()> {
    import_with_scan(cameras, destination, options, progress, volumes::discover)
}

fn import_with_scan(
    cameras: &[Volume],
    destination: Option<Destination>,
    options: ImportOptions,
    progress: &Mutex<Progress>,
    discover: impl Fn() -> Result<volumes::Snapshot> + Sync,
) -> Result<()> {
    ensure!(!cameras.is_empty(), "Connect a selected camera first");
    volumes::check_unique(cameras)?;
    // A drive can change while a confirmation dialog is open or a move is queued.
    discover()
        .and_then(|current| {
            cameras
                .iter()
                .try_for_each(|camera| current.require(camera))
        })
        .inspect_err(|_| progress.lock().unwrap().removal_blocked = true)?;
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
    transfer(
        jobs,
        &dest,
        options,
        progress,
        |camera| discover()?.require(camera),
        volumes::free_bytes,
    )
}

fn validate(camera: &Volume, path: &Path, dest: &Destination) -> Result<()> {
    ensure!(
        volume_id(path)? == camera.id,
        "Camera disconnected or replaced"
    );
    dest.check()
}

// Only equal sizes can match. The first occurrence of each hash needs space
// unless a full read of the indexed video confirms it is already archived.
fn split_duplicates<'a>(
    jobs: Vec<Job<'a>>,
    dest: &Destination,
    progress: &Mutex<Progress>,
) -> Result<(Vec<Job<'a>>, Vec<Job<'a>>)> {
    let catalog = library::catalog(&dest.path)?;
    let mut sizes: HashSet<_> = catalog.values().map(|record| record.bytes).collect();
    let mut candidates = HashSet::new();
    for &(_, _, _, size) in &jobs {
        if size > 0 && !sizes.insert(size) {
            candidates.insert(size);
        }
    }
    let count = jobs
        .iter()
        .filter(|job| candidates.contains(&job.3))
        .count();
    let mut checked = 0;
    let mut hashes = HashSet::new();
    let mut copies = Vec::new();
    let mut duplicates = Vec::new();
    for job in jobs {
        let (_, camera, ref path, size) = job;
        if candidates.contains(&size) {
            checked += 1;
            progress.lock().unwrap().checking_duplicates = Some((checked, count));
            validate(camera, path, dest)?;
            let hash = library::source_hash(path, size)
                .with_context(|| format!("Could not check {}", path.display()))?;
            let archived = match catalog.get(&hash) {
                Some(record) if !hashes.contains(&hash) => {
                    record.verified(&dest.path, size, &hash, false)?.is_some()
                }
                _ => false,
            };
            if !hashes.insert(hash) || archived {
                duplicates.push(job);
                continue;
            }
        }
        copies.push(job);
    }
    Ok((copies, duplicates))
}

fn transfer(
    jobs: Vec<Job<'_>>,
    dest: &Destination,
    options: ImportOptions,
    progress: &Mutex<Progress>,
    check_camera: impl Fn(&Volume) -> Result<()> + Sync,
    free_bytes: impl Fn(&Path) -> Option<u64>,
) -> Result<()> {
    let ImportOptions {
        moving,
        workers,
        skip_likely,
    } = options;
    // Drop likely matches from the job list entirely, before even a low-space
    // preflight can read them in full. They can never reach a removal worker.
    let mut opened = None;
    let jobs = if skip_likely {
        let library = Library::open(&dest.path)?;
        let count = jobs.len();
        let mut remaining = Vec::new();
        for (index, job) in jobs.into_iter().enumerate() {
            progress.lock().unwrap().checking_samples = Some((index + 1, count));
            let (_, camera, ref path, size) = job;
            let mut sampled = 0;
            let result = validate(camera, path, dest)
                .and_then(|()| library.likely_match(path, size, &mut sampled));
            let mut state = progress.lock().unwrap();
            state.sampled_bytes += sampled;
            match result {
                Ok(true) => state.skipped.push(job.2),
                Ok(false) => remaining.push(job),
                Err(error) => state.errors.push(format!("{} — {error:#}", path.display())),
            }
        }
        progress.lock().unwrap().checking_samples = None;
        dest.check()?;
        if remaining.is_empty() {
            return Ok(());
        }
        opened = Some(library);
        remaining
    } else {
        jobs
    };
    let free = || {
        free_bytes(&dest.path)
            .context("Cannot check free space. Check the destination drive and retry.")
    };
    let total = batch_size(jobs.iter().map(|job| job.3))?;
    // Keep the one-pass import when every clip fits. A low-space scan can
    // take minutes, so recheck the selected drive immediately afterwards.
    let (copies, duplicates) = if check_space(total, free()?).is_ok() {
        (jobs, Vec::new())
    } else {
        let (copies, duplicates) = split_duplicates(jobs, dest, progress)?;
        dest.check()?;
        let needed = batch_size(copies.iter().map(|job| job.3))?;
        if let Err(error) = check_space(needed, free()?) {
            progress.lock().unwrap().duplicates = duplicates.len();
            return Err(error);
        }
        (copies, duplicates)
    };
    let library = match opened {
        Some(lib) => lib,
        None => Library::open(&dest.path)?,
    };
    {
        let mut state = progress.lock().unwrap();
        state.checking_duplicates = None;
        state.meter = Some(Meter::new(total, Instant::now()));
    }
    let process = |(_, camera, path, size): Job<'_>, duplicate_only| {
        progress.lock().unwrap().active.push(path.clone());
        // Recheck uniqueness and the selected root after publication, even
        // for duplicate-only moves. A changed selection must keep the original.
        let before_removal = || {
            check_camera(camera)
                .and_then(|()| validate(camera, &path, dest))
                .inspect_err(|_| progress.lock().unwrap().removal_blocked = true)?;
            ensure!(
                !progress.lock().unwrap().removal_blocked,
                "Camera selection became uncertain. Original retained. Check drives and retry."
            );
            Ok(())
        };
        let mut read = 0;
        let result = validate(camera, &path, dest).and_then(|()| {
            library.ingest_with_progress(&path, moving, duplicate_only, before_removal, |bytes| {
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
    };
    // A duplicate from this batch must wait for its first copy to be verified
    // and indexed. Preflight matches never use temporary video files.
    for (jobs, duplicate_only) in [(copies, false), (duplicates, true)] {
        let limit = workers.clamp(1, 8).min(jobs.len());
        let queue = Mutex::new(jobs.into_iter());
        thread::scope(|scope| {
            for _ in 0..limit {
                scope.spawn(|| {
                    loop {
                        let job = queue.lock().unwrap().next();
                        let Some(job) = job else { break };
                        process(job, duplicate_only);
                    }
                });
            }
        });
    }
    progress
        .lock()
        .unwrap()
        .meter
        .as_mut()
        .unwrap()
        .finish(Instant::now());
    Ok(())
}

#[cfg(test)]
fn verified(moving: bool, workers: usize) -> ImportOptions {
    ImportOptions {
        moving,
        workers,
        skip_likely: false,
    }
}

#[test]
fn duplicate_or_replaced_camera_is_rejected_before_scanning() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let first = Volume {
        root: temp.path().join("first"),
        id: "shared".into(),
        name: "Card".into(),
    };
    let other = Volume {
        root: temp.path().join("second"),
        ..first.clone()
    };
    let state = Mutex::new(Progress::default());
    for moving in [false, true] {
        let inputs = [first.clone(), other.clone()];
        let error = import_with_scan(&inputs, None, verified(moving, 1), &state, || {
            panic!("reject duplicate inputs before probing drives")
        })
        .unwrap_err();
        assert!(error.to_string().contains("share a volume ID"));
        // A different root with the same ID appeared during confirmation.
        let error = import_with_scan(&inputs[..1], None, verified(moving, 1), &state, || {
            volumes::Snapshot::new(vec![other.root.clone()], vec![other.clone()])
        })
        .unwrap_err();
        assert!(error.to_string().contains("unavailable or changed"));
    }
    let end = state.into_inner()?;
    assert!(end.removal_blocked && end.errors.is_empty());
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
        import_with_scan(
            std::slice::from_ref(&camera),
            Some(dest.clone()),
            verified(true, 3),
            &status,
            || volumes::Snapshot::new(vec![camera.root.clone()], vec![camera.clone()]),
        )
        .is_err()
    );
    assert_eq!(status.lock().unwrap().found, 8);
    let jobs = scan(&camera.root)?
        .into_iter()
        .enumerate()
        .map(|(i, p)| (i, &camera, p.clone(), p.metadata().unwrap().len()))
        .collect();
    transfer(
        jobs,
        &dest,
        verified(true, 3),
        &status,
        |_| Ok(()),
        volumes::free_bytes,
    )?;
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

#[test]
fn preflight_counts_the_whole_batch_but_excludes_the_reserve_from_progress() -> Result<()> {
    let sizes = [1_200_000_000, 800_000_000];
    let required = 2_000_000_000 + SPACE_RESERVE;
    let total = batch_size(sizes.into_iter())?;
    assert_eq!(total, 2_000_000_000);
    check_space(total, required)?;
    let warning = check_space(total, required - 250_000_000)
        .unwrap_err()
        .to_string();
    assert!(warning.contains("2.02 GB"));
    assert!(warning.contains("1.77 GB"));
    assert!(warning.contains("250.0 MB"));
    assert!(check_space(total, required - 1).is_err());
    assert!(check_space(u64::MAX, u64::MAX).is_err());
    assert!(batch_size([u64::MAX, 1].into_iter()).is_err());
    Ok(())
}

#[test]
fn insufficient_space_leaves_sources_and_library_untouched() -> Result<()> {
    let card = tempfile::tempdir()?;
    let folder = tempfile::tempdir()?;
    let dest = Destination::new(folder.path().to_owned())?;
    let camera = Volume {
        id: volume_id(card.path())?,
        root: card.path().to_owned(),
        name: "Card".into(),
    };
    let clip = camera.root.join("test.mp4");
    fs::write(&clip, b"original")?;
    for moving in [false, true] {
        // Simulate a large scan result without allocating any disk space.
        let jobs = vec![(0, &camera, clip.clone(), u64::MAX - SPACE_RESERVE)];
        let status = Mutex::new(Progress::default());
        let error = transfer(
            jobs,
            &dest,
            verified(moving, 3),
            &status,
            |_| Ok(()),
            volumes::free_bytes,
        )
        .unwrap_err();
        assert!(format!("{error:#}").contains("Not enough space"));
        assert!(status.into_inner()?.meter.is_none());
        assert_eq!(fs::read(&clip)?, b"original");
        assert!(fs::read_dir(folder.path())?.next().is_none());
    }
    Ok(())
}

#[cfg(test)]
mod low_space {
    use super::*;
    use std::cell::Cell;

    fn card(root: &Path) -> Result<Volume> {
        fs::create_dir(root)?;
        Ok(Volume {
            id: volume_id(root)?,
            root: root.to_owned(),
            name: "Camera".into(),
        })
    }

    fn job<'a>(camera: &'a Volume, name: &str, data: &[u8]) -> Result<Job<'a>> {
        let path = camera.root.join(name);
        fs::write(&path, data)?;
        Ok((0, camera, path, data.len() as u64))
    }

    #[test]
    fn sampling_a_changed_source_does_not_block_healthy_clips() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let camera = card(&temp.path().join("Camera"))?;
        let folder = tempfile::tempdir()?;
        let dest = Destination::new(folder.path().to_owned())?;
        let stale = job(&camera, "changed.mp4", b"before")?;
        Library::open(&dest.path)?.ingest(&stale.2, false, || Ok(()))?;
        fs::write(&stale.2, b"after")?;
        let healthy = job(&camera, "healthy.mp4", b"intact clip")?;
        let state = Mutex::new(Progress::default());
        transfer(
            vec![stale.clone(), healthy.clone()],
            &dest,
            ImportOptions {
                moving: true,
                workers: 1,
                skip_likely: true,
            },
            &state,
            |_| Ok(()),
            |_| Some(SPACE_RESERVE + 100),
        )?;
        let end = state.into_inner()?;
        assert_eq!((end.errors.len(), end.imported), (1, 1));
        assert!(end.skipped.is_empty());
        assert_eq!(fs::read(stale.2)?, b"after");
        assert!(!healthy.2.exists());
        assert!(
            scan(&dest.path)?
                .iter()
                .any(|p| fs::read(p).unwrap() == b"intact clip")
        );
        Ok(())
    }

    #[test]
    fn sampled_skips_never_reach_preflight_or_removal_even_on_a_false_match() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let camera = card(&temp.path().join("Camera"))?;
        let folder = tempfile::tempdir()?;
        let dest = Destination::new(folder.path().to_owned())?;
        let mut bytes = vec![42; 4 * 1024 * 1024];
        let clip = job(&camera, "clip.mp4", &bytes)?;
        let saved = Library::open(&dest.path)?.ingest(&clip.2, false, || Ok(()))?;
        let timestamp = saved.file.metadata()?.modified()?;
        let catalog = fs::read(dest.path.join(".camdump3000.json"))?;
        for moving in [false, true] {
            if moving {
                // A change between the first two windows is deliberately missed.
                bytes[100_000] ^= 1;
                fs::write(&clip.2, &bytes)?;
                fs::File::options()
                    .write(true)
                    .open(&clip.2)?
                    .set_modified(timestamp)?;
            }
            let state = Mutex::new(Progress::default());
            transfer(
                vec![clip.clone()],
                &dest,
                ImportOptions {
                    moving,
                    workers: 2,
                    skip_likely: true,
                },
                &state,
                |_| panic!("skips cannot authorize removal"),
                |_| panic!("no space needed"),
            )?;
            let end = state.into_inner()?;
            assert_eq!(end.skipped, std::slice::from_ref(&clip.2));
            assert_eq!(end.sampled_bytes, 9 * 32 * 1024);
            assert_eq!((end.imported, end.duplicates), (0, 0));
            assert!(end.errors.is_empty() && end.meter.is_none());
            assert_eq!(fs::read(&clip.2)?, bytes);
            assert_eq!(fs::read(dest.path.join(".camdump3000.json"))?, catalog);
        }
        let retry = Library::open(&dest.path)?.ingest(&clip.2, true, || Ok(()))?;
        assert!(!retry.duplicate);
        assert_eq!(fs::read(retry.file)?, bytes);
        assert!(!clip.2.exists());
        assert_eq!(fs::read(saved.file)?[100_000], 42);
        Ok(())
    }

    #[test]
    fn sampled_move_keeps_renamed_matches_and_verifies_changed_endings() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let camera = card(&temp.path().join("Camera"))?;
        let folder = tempfile::tempdir()?;
        let dest = Destination::new(folder.path().to_owned())?;
        let mut bytes = vec![1; 1024 * 1024];
        let mut clip = job(&camera, "old.mp4", &bytes)?;
        let saved = Library::open(&dest.path)?.ingest(&clip.2, false, || Ok(()))?;
        let renamed = camera.root.join("renamed.mp4");
        fs::rename(&clip.2, &renamed)?;
        clip.2 = renamed;
        *bytes.last_mut().unwrap() = 2;
        let new = job(&camera, "changed.mp4", &bytes)?;
        fs::File::options()
            .write(true)
            .open(&new.2)?
            .set_modified(saved.file.metadata()?.modified()?)?;
        let state = Mutex::new(Progress::default());
        transfer(
            vec![clip.clone(), new.clone()],
            &dest,
            ImportOptions {
                moving: true,
                workers: 2,
                skip_likely: true,
            },
            &state,
            |_| Ok(()),
            |_| Some(SPACE_RESERVE + new.3),
        )?;
        let end = state.into_inner()?;
        assert!(end.errors.is_empty());
        assert_eq!((end.imported, end.duplicates), (1, 0));
        assert_eq!(end.sampled_bytes, 2 * 9 * 32 * 1024);
        assert_eq!(end.meter.unwrap().stats().transferred, new.3);
        assert!(clip.2.exists() && !new.2.exists());
        assert_eq!(end.skipped, [clip.2]);
        assert_eq!(fs::read(saved.file.with_file_name("changed.mp4"))?, bytes);
        Ok(())
    }

    #[test]
    fn collision_before_removal_preserves_new_and_duplicate_sources() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let camera = card(&temp.path().join("Camera"))?;
        let clone = card(&temp.path().join("Clone"))?;
        let folder = tempfile::tempdir()?;
        let dest = Destination::new(folder.path().to_owned())?;
        let jobs = vec![
            job(&camera, "original.mp4", b"abc")?,
            job(&camera, "duplicate.mp4", b"abc")?,
        ];
        let state = Mutex::new(Progress::default());
        let first = std::sync::atomic::AtomicBool::new(true);
        transfer(
            jobs,
            &dest,
            verified(true, 1),
            &state,
            |selected| {
                // The clone appears only during the first removal check.
                let mut live = vec![camera.clone()];
                if first.swap(false, std::sync::atomic::Ordering::Relaxed) {
                    live.push(clone.clone());
                }
                volumes::Snapshot::new(live.iter().map(|v| v.root.clone()).collect(), live)?
                    .require(selected)
            },
            |_| Some(SPACE_RESERVE + 3),
        )?;
        let end = state.into_inner()?;
        assert!(end.removal_blocked);
        assert_eq!(end.errors.len(), 2);
        assert_eq!((end.imported, end.duplicates), (0, 0));
        for name in ["original.mp4", "duplicate.mp4"] {
            assert_eq!(fs::read(camera.root.join(name))?, b"abc");
        }
        let archived = scan(&dest.path)?;
        assert_eq!(archived.len(), 1);
        assert_eq!(fs::read(&archived[0])?, b"abc");
        Ok(())
    }

    #[test]
    fn exact_fit_after_excluding_archive_and_cross_card_duplicates() -> Result<()> {
        for moving in [false, true] {
            let temp = tempfile::tempdir()?;
            let a = card(&temp.path().join("Camera"))?;
            let b = card(&temp.path().join("SD"))?;
            let folder = tempfile::tempdir()?;
            let dest = Destination::new(folder.path().to_owned())?;
            let prior = job(&a, "old.mp4", b"existing")?;
            Library::open(&dest.path)?.ingest(&prior.2, false, || Ok(()))?;
            let jobs = vec![
                prior,
                job(&a, "a.mp4", b"abc")?,
                job(&b, "renamed.mp4", b"abc")?,
                job(&b, "same-size.mp4", b"xyz")?,
            ];
            let state = Mutex::new(Progress::default());
            let queries = Cell::new(0);
            transfer(
                jobs,
                &dest,
                verified(moving, 4),
                &state,
                |_| Ok(()),
                |_| {
                    queries.set(queries.get() + 1);
                    Some(SPACE_RESERVE + 6)
                },
            )?;
            assert_eq!(queries.get(), 2);
            let end = state.into_inner()?;
            assert!(end.errors.is_empty());
            assert_eq!((end.imported, end.duplicates), (2, 2));
            assert_eq!(end.meter.unwrap().stats().transferred, 17);
            assert_eq!(scan(&dest.path)?.len(), 3);
            for camera in [a, b] {
                assert_eq!(scan(&camera.root)?.len(), if moving { 0 } else { 2 });
            }
        }
        Ok(())
    }

    #[test]
    fn stale_catalog_entries_do_not_reduce_required_space() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let camera = card(&temp.path().join("Card"))?;
        let folder = tempfile::tempdir()?;
        let dest = Destination::new(folder.path().to_owned())?;
        let clip = job(&camera, "clip.mp4", b"abc")?;
        let saved = Library::open(&dest.path)?.ingest(&clip.2, false, || Ok(()))?;
        for missing in [false, true] {
            if missing {
                fs::remove_file(&saved.file)?;
            } else {
                fs::write(&saved.file, b"xyz")?;
            }
            let state = Mutex::new(Progress::default());
            let err = transfer(
                vec![clip.clone()],
                &dest,
                verified(true, 3),
                &state,
                |_| Ok(()),
                |_| Some(SPACE_RESERVE),
            )
            .unwrap_err();
            assert!(err.to_string().contains("3 B or choose"));
            assert_eq!(state.into_inner()?.duplicates, 0);
            assert_eq!(fs::read(&clip.2)?, b"abc");
        }
        Ok(())
    }

    #[test]
    fn recheck_blocks_entire_batch_if_space_drops_or_becomes_unknown() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let camera = card(&temp.path().join("Card"))?;
        let folder = tempfile::tempdir()?;
        let dest = Destination::new(folder.path().to_owned())?;
        let jobs = vec![
            job(&camera, "a.mp4", b"dup")?,
            job(&camera, "b.mp4", b"dup")?,
        ];
        for remaining in [Some(SPACE_RESERVE + 2), None] {
            let state = Mutex::new(Progress::default());
            let first = Cell::new(true);
            let error = transfer(
                jobs.clone(),
                &dest,
                verified(true, 3),
                &state,
                |_| Ok(()),
                |_| {
                    if first.replace(false) {
                        Some(SPACE_RESERVE + 3)
                    } else {
                        remaining
                    }
                },
            )
            .unwrap_err();
            let end = state.into_inner()?;
            if remaining.is_some() {
                assert!(error.to_string().contains("1 B or choose"));
                assert_eq!(end.duplicates, 1);
            } else {
                assert!(error.to_string().contains("Cannot check free space"));
            }
            assert!(end.meter.is_none());
            assert_eq!(scan(&camera.root)?.len(), 2);
            assert!(fs::read_dir(&dest.path)?.next().is_none());
        }
        Ok(())
    }

    #[test]
    fn lost_duplicate_after_preflight_never_falls_back_to_writing_or_deleting() -> Result<()> {
        let temp = tempfile::tempdir()?;
        let camera = card(&temp.path().join("Card"))?;
        let folder = tempfile::tempdir()?;
        let dest = Destination::new(folder.path().to_owned())?;
        let clip = job(&camera, "clip.mp4", b"abc")?;
        let saved = Library::open(&dest.path)?.ingest(&clip.2, false, || Ok(()))?;
        let state = Mutex::new(Progress::default());
        let first = Cell::new(true);
        transfer(
            vec![clip.clone()],
            &dest,
            verified(true, 3),
            &state,
            |_| Ok(()),
            |_| {
                if !first.replace(false) {
                    fs::remove_file(&saved.file).unwrap();
                }
                Some(SPACE_RESERVE)
            },
        )?;
        assert_eq!(state.into_inner()?.errors.len(), 1);
        assert_eq!(fs::read(&clip.2)?, b"abc");
        assert!(scan(&dest.path)?.is_empty());
        Ok(())
    }
}
