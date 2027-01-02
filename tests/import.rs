use anyhow::Result;
use camdump3000::{
    library::{Library, day},
    scan,
};
use serde_json::Value;
use std::fs;
use std::path::PathBuf;
use std::thread;

const NAME: &str = "DJI_20241231235959_0001_D.MP4";
const ABC_SHA256: &str = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";

struct Fixture {
    _root: tempfile::TempDir,
    camera: PathBuf,
    output: PathBuf,
}

impl Fixture {
    fn new() -> Result<Self> {
        let root = tempfile::tempdir()?;
        let camera = root.path().join("Camera");
        let output = root.path().join("Library");
        fs::create_dir(&camera)?;
        fs::create_dir(&output)?;
        Ok(Self {
            _root: root,
            camera,
            output,
        })
    }

    fn clip(&self, name: &str, bytes: &[u8]) -> Result<PathBuf> {
        let path = self.camera.join(name);
        fs::create_dir_all(path.parent().unwrap())?;
        fs::write(&path, bytes)?;
        Ok(path)
    }

    fn catalog(&self) -> Result<Value> {
        let data = fs::read(self.output.join(".camdump3000.json"))?;
        Ok(serde_json::from_slice(&data)?)
    }
}

#[test]
fn discovery_and_recording_days() -> Result<()> {
    let f = Fixture::new()?;
    let dji = f.clip(&format!("DCIM/DJI_001/{NAME}"), b"abc")?;
    let other = f.clip("Second card/clip.Mp4", b"xyz")?;
    for name in [
        "._clip.mp4",
        ".Trashes/hidden.mp4",
        "Viewer.APP/Contents/sample.mp4",
        "Pictures.photoslibrary/originals/video.MP4",
        "notes.mp4.txt",
        "clip.LRF",
    ] {
        f.clip(name, b"ignored")?;
    }
    #[cfg(unix)]
    {
        std::os::unix::fs::symlink(&dji, f.camera.join("link.mp4"))?;
        std::os::unix::fs::symlink(&f.camera, f.camera.join("loop"))?;
    }
    let mut found = scan(&f.camera)?;
    found.sort();
    assert_eq!(found, [dji.clone(), other.clone()]);
    assert_eq!(day(&dji)?, "2024-12-31");
    let modified: chrono::DateTime<chrono::Local> = other.metadata()?.modified()?.into();
    assert_eq!(day(&other)?, modified.format("%Y-%m-%d").to_string());
    Ok(())
}

#[test]
fn copy_then_move_renamed_duplicate_after_restart() -> Result<()> {
    let f = Fixture::new()?;
    let source = f.clip(NAME, b"abc")?;
    let first = Library::open(&f.output)?.ingest(&source, false, || Ok(()))?;
    assert!(!first.duplicate);
    assert_eq!(fs::read(&source)?, b"abc");
    assert_eq!(fs::read(f.output.join("2024-12-31").join(NAME))?, b"abc");
    let catalog = f.catalog()?;
    assert_eq!(catalog[ABC_SHA256]["bytes"], 3);
    assert_eq!(
        catalog[ABC_SHA256]["relativePath"],
        format!("2024-12-31/{NAME}")
    );

    let renamed = f.clip("DJI_20250105100000_0099_D.mp4", b"abc")?;
    let second = Library::open(&f.output)?.ingest(&renamed, true, || Ok(()))?;
    assert!(second.duplicate);
    assert_eq!(first.file, second.file);
    assert!(!renamed.exists());
    assert_eq!(scan(&f.output)?.len(), 1);
    Ok(())
}

#[test]
fn missing_or_corrupt_copy_never_authorizes_removal() -> Result<()> {
    let f = Fixture::new()?;
    let source = f.clip(NAME, b"abc")?;
    let library = Library::open(&f.output)?;
    let first = library.ingest(&source, false, || Ok(()))?;
    fs::remove_file(first.file)?;
    let restored = library.ingest(&source, false, || Ok(()))?;
    assert!(!restored.duplicate);
    assert_eq!(fs::read(&restored.file)?, b"abc");

    fs::write(&restored.file, b"xyz")?;
    let repaired = library.ingest(&source, true, || Ok(()))?;
    assert!(!repaired.duplicate);
    assert_eq!(fs::read(&repaired.file)?, b"abc");
    assert_eq!(fs::read(&restored.file)?, b"xyz");
    assert!(!source.exists());
    Ok(())
}

#[derive(Clone, Copy)]
enum ArchiveCase {
    New,
    Recovered,
    SameBatch,
    Reopened,
}

fn check_archive_during_move(case: ArchiveCase) -> Result<()> {
    let f = Fixture::new()?;
    let source = f.clip(NAME, b"abc")?;
    let output = &f.output;
    let archived = output.join("2024-12-31").join(NAME);

    let mut library = Library::open(output)?;
    match case {
        ArchiveCase::New => {}
        ArchiveCase::Recovered => {
            fs::create_dir_all(archived.parent().unwrap())?;
            fs::write(&archived, b"abc")?;
        }
        ArchiveCase::SameBatch | ArchiveCase::Reopened => {
            library.ingest(&source, false, || Ok(()))?;
            if matches!(case, ArchiveCase::Reopened) {
                drop(library);
                library = Library::open(output)?;
            }
        }
    }

    let mut reached_check = false;
    let moved = library.ingest(&source, true, || {
        assert_eq!(fs::read(&archived)?, b"abc");
        let time = archived.metadata()?.modified()?;
        reached_check = true;
        // A Windows sharing violation here is a valid way to stop the edit.
        fs::write(&archived, b"xyz")?;
        fs::File::options()
            .write(true)
            .open(&archived)?
            .set_modified(time)?;
        assert_eq!(archived.metadata()?.modified()?, time);
        Ok(())
    });

    assert!(reached_check, "the fixture must reach the removal check");
    assert!(moved.is_err(), "Move accepted a changed archive");
    assert_eq!(fs::read(&source)?, b"abc");
    #[cfg(windows)]
    let expected = b"abc"; // Windows denies the write.
    #[cfg(unix)]
    let expected = b"xyz"; // The final metadata check detects the write.
    assert_eq!(fs::read(&archived)?, expected);

    drop(library);
    let retried = Library::open(output)?.ingest(&source, true, || Ok(()))?;
    assert!(!source.exists());
    assert_eq!(fs::read(&archived)?, expected);
    assert_eq!(fs::read(&retried.file)?, b"abc");
    let catalog = f.catalog()?;
    assert_eq!(catalog[ABC_SHA256]["bytes"], 3);
    let relative = catalog[ABC_SHA256]["relativePath"].as_str().unwrap();
    assert_eq!(output.join(relative), retried.file);
    Ok(())
}

#[test]
fn move_guards_new_archive() -> Result<()> {
    check_archive_during_move(ArchiveCase::New)
}

#[test]
fn move_guards_recovered_unindexed_archive() -> Result<()> {
    check_archive_during_move(ArchiveCase::Recovered)
}

#[test]
fn move_guards_same_batch_duplicate() -> Result<()> {
    check_archive_during_move(ArchiveCase::SameBatch)
}

#[test]
fn move_guards_reopened_duplicate() -> Result<()> {
    check_archive_during_move(ArchiveCase::Reopened)
}

#[cfg(windows)]
#[test]
fn writable_archive_allows_copy_but_blocks_move_until_retry() -> Result<()> {
    let f = Fixture::new()?;
    let source = f.clip(NAME, b"abc")?;
    let saved = Library::open(&f.output)?.ingest(&source, false, || Ok(()))?;
    let writer = fs::File::options().write(true).open(&saved.file)?;
    let library = Library::open(&f.output)?;
    assert!(library.ingest(&source, false, || Ok(()))?.duplicate);
    let moved = library.ingest(&source, true, || panic!("archive still open for writing"));
    assert!(moved.is_err());
    assert_eq!(fs::read(&source)?, b"abc");
    drop(writer);
    assert!(library.ingest(&source, true, || Ok(()))?.duplicate);
    assert!(!source.exists());
    assert_eq!(fs::read(saved.file)?, b"abc");
    Ok(())
}

#[test]
fn matching_timestamp_and_opening_bytes_cannot_hide_archive_damage() -> Result<()> {
    let f = Fixture::new()?;
    let mut clip = vec![42; 5 * 1024 * 1024];
    let source = f.clip(NAME, &clip)?;
    let saved = Library::open(&f.output)?.ingest(&source, false, || Ok(()))?;
    let timestamp = source.metadata()?.modified()?;
    *clip.last_mut().unwrap() ^= 1;
    fs::write(&saved.file, &clip)?;
    fs::File::options()
        .write(true)
        .open(&saved.file)?
        .set_modified(timestamp)?;
    assert_eq!(saved.file.metadata()?.modified()?, timestamp);

    // The move must recover the intact bytes before removing the original.
    let repaired = Library::open(&f.output)?.ingest(&source, true, || Ok(()))?;
    assert!(!repaired.duplicate);
    assert_eq!(fs::read(saved.file)?, clip);
    *clip.last_mut().unwrap() ^= 1;
    assert_eq!(fs::read(repaired.file)?, clip);
    assert!(!source.exists());
    Ok(())
}

#[test]
fn concurrent_moves_handle_duplicate_hashes_and_filename_collisions() -> Result<()> {
    let f = Fixture::new()?;
    let library = Library::open(&f.output)?;
    // Three copies of four different recordings with the same filename and length.
    let mut jobs = Vec::new();
    for n in 0..12 {
        let data = vec![n % 4; 65_537];
        let path = f.clip(&format!("card-{n}/{NAME}"), &data)?;
        jobs.push((path, data));
    }
    let mut duplicates = 0;
    let start = std::sync::Barrier::new(jobs.len());
    thread::scope(|scope| -> Result<()> {
        let library = &library;
        let start = &start;
        let mut workers = Vec::new();
        for (source, data) in &jobs {
            workers.push(scope.spawn(move || {
                start.wait();
                let result = library.ingest(source, true, || Ok(()))?;
                assert_eq!(&fs::read(&result.file)?, data);
                Ok::<_, anyhow::Error>(result.duplicate)
            }));
        }
        for worker in workers {
            if worker.join().unwrap()? {
                duplicates += 1;
            }
        }
        Ok(())
    })?;
    assert_eq!(duplicates, 8);
    assert_eq!(scan(&f.output)?.len(), 4);
    assert_eq!(f.catalog()?.as_object().unwrap().len(), 4);
    assert!(scan(&f.camera)?.is_empty());
    Ok(())
}

#[test]
fn failed_checks_preserve_camera_files() -> Result<()> {
    let f = Fixture::new()?;
    let library = Library::open(&f.output)?;
    let empty = f.clip("empty.mp4", b"")?;
    assert!(library.ingest(&empty, true, || Ok(())).is_err());
    assert!(empty.exists());

    let source = f.clip(NAME, b"abc")?;
    let changed = library.ingest(&source, true, || {
        fs::write(&source, b"new recording")?;
        Ok(())
    });
    assert!(changed.is_err());
    #[cfg(unix)]
    assert_eq!(fs::read(&source)?, b"new recording");
    #[cfg(windows)]
    assert_eq!(fs::read(&source)?, b"abc"); // Windows denies the write during verification.

    // Windows blocked the earlier write, while Unix let it reach the file.
    let before = fs::read(&source)?;
    let copy = library.ingest(&source, false, || Ok(()))?;
    let disappeared = library.ingest(&source, true, || {
        fs::remove_file(&copy.file)?;
        Ok(())
    });
    assert!(disappeared.is_err());
    #[cfg(unix)]
    assert!(!copy.file.exists());
    #[cfg(windows)]
    assert_eq!(fs::read(&copy.file)?, before);
    assert_eq!(fs::read(&source)?, before);
    Ok(())
}

#[test]
fn catalog_write_failure_preserves_source() -> Result<()> {
    let f = Fixture::new()?;
    let library = Library::open(&f.output)?;
    let source = f.clip(NAME, b"abc")?;
    fs::create_dir(f.output.join(".camdump3000.json"))?;
    assert!(library.ingest(&source, true, || Ok(())).is_err());
    assert_eq!(fs::read(&source)?, b"abc");
    Ok(())
}

#[test]
fn preexisting_loose_videos_are_verified_and_paths_stay_inside_library() -> Result<()> {
    let f = Fixture::new()?;
    let source = f.clip(NAME, b"abc")?;
    let archive = f.output.join("old name.MP4");
    fs::write(&archive, b"abc")?;
    let seed = |relative: &str| {
        let data = serde_json::json!({(ABC_SHA256): {"relativePath": relative, "bytes": 3}});
        fs::write(f.output.join(".camdump3000.json"), data.to_string())
    };
    seed("../Camera/clip.mp4")?;
    assert!(
        Library::open(&f.output)?
            .ingest(&source, true, || Ok(()))
            .is_err()
    );
    assert!(source.exists());

    seed("old name.MP4")?;
    let result = Library::open(&f.output)?.ingest(&source, false, || Ok(()))?;
    assert!(result.duplicate);
    assert_eq!(result.file, archive);
    assert_eq!(scan(&f.output)?.len(), 1);

    fs::write(&archive, b"xyz")?;
    let repaired = Library::open(&f.output)?.ingest(&source, false, || Ok(()))?;
    assert!(!repaired.duplicate);
    assert_eq!(fs::read(&archive)?, b"xyz");
    assert_eq!(fs::read(repaired.file)?, b"abc");
    Ok(())
}
