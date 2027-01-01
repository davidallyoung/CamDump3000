use anyhow::{Result, bail};
use camdump3000::{library::Library, scan};
use serde_json::json;
use sha2::{Digest, Sha256};
use std::fs;

const NAME: &str = "DJI_20250102030405_0010_D.MP4";
const CLIP: &[u8] = b"\x00\xff\x80synthetic\x00clip";
const INDEX: &str = ".camdump3000.json";

#[test]
fn interrupted_move_recovers_the_published_clip_across_restarts() -> Result<()> {
    let camera = tempfile::tempdir()?;
    let folder = tempfile::tempdir()?;
    let source = camera.path().join(NAME);
    let archive = folder.path().join("2025-01-02").join(NAME);
    let index = folder.path().join(INDEX);
    fs::write(&source, CLIP)?;

    // The video lands, but the catalog cannot be committed.
    let library = Library::open(folder.path())?;
    fs::create_dir(&index)?;
    let failed = library.ingest(&source, true, || panic!("catalog was not saved"));
    assert!(failed.is_err());
    assert_eq!(fs::read(&source)?, CLIP);
    assert_eq!(fs::read(&archive)?, CLIP);
    drop(library);
    fs::remove_dir(&index)?;

    // A retry must recover the unindexed file before checking the volume again.
    let hash = format!("{:x}", Sha256::digest(CLIP));
    let expected = json!({
        (hash): { "relativePath": format!("2025-01-02/{NAME}"), "bytes": CLIP.len() }
    });
    let interrupted = Library::open(folder.path())?.ingest(&source, true, || {
        let catalog: serde_json::Value = serde_json::from_slice(&fs::read(&index)?)?;
        assert_eq!(catalog, expected);
        assert_eq!(fs::read(&source)?, CLIP);
        bail!("simulated disconnect")
    });
    assert_eq!(interrupted.unwrap_err().to_string(), "simulated disconnect");
    assert_eq!(fs::read(&source)?, CLIP);

    let saved = Library::open(folder.path())?.ingest(&source, true, || Ok(()))?;
    assert!(saved.duplicate);
    assert_eq!(saved.file, archive);
    assert_eq!(fs::read(&archive)?, CLIP);
    assert_eq!(scan(folder.path())?, [archive]);
    assert!(!source.try_exists()?);
    Ok(())
}

#[test]
fn locked_or_unreadable_catalog_blocks_import_until_repaired() -> Result<()> {
    let camera = tempfile::tempdir()?;
    let folder = tempfile::tempdir()?;
    let source = camera.path().join(NAME);
    let index = folder.path().join(INDEX);
    fs::write(&source, CLIP)?;
    let library = Library::open(folder.path())?;
    let saved = library.ingest(&source, false, || Ok(()))?;
    assert!(Library::open(folder.path()).is_err());
    drop(library);

    let valid = fs::read(&index)?;
    let truncated = &valid[..valid.len() / 2];
    fs::write(&index, truncated)?;
    assert!(Library::open(folder.path()).is_err());
    assert_eq!(fs::read(&index)?, truncated);
    assert_eq!(fs::read(&source)?, CLIP);
    assert_eq!(fs::read(&saved.file)?, CLIP);

    fs::write(&index, valid)?;
    let retry = Library::open(folder.path())?.ingest(&source, false, || Ok(()))?;
    assert!(retry.duplicate);
    assert_eq!(retry.file, saved.file);
    assert_eq!(fs::read(&source)?, CLIP);
    Ok(())
}

#[cfg(unix)]
#[test]
fn linked_day_folder_cannot_redirect_a_move_or_verify_a_duplicate() -> Result<()> {
    let camera = tempfile::tempdir()?;
    let folder = tempfile::tempdir()?;
    let outside = tempfile::tempdir()?;
    let source = camera.path().join(NAME);
    fs::write(&source, CLIP)?;
    let day = folder.path().join("2025-01-02");
    std::os::unix::fs::symlink(outside.path(), &day)?;
    let attempt = || Library::open(folder.path())?.ingest(&source, true, || Ok(()));
    assert!(attempt().is_err());
    assert_eq!(fs::read(&source)?, CLIP);
    assert!(fs::read_dir(outside.path())?.next().is_none());

    fs::remove_file(&day)?;
    let saved = Library::open(folder.path())?.ingest(&source, false, || Ok(()))?;
    fs::rename(&day, outside.path().join("moved"))?;
    std::os::unix::fs::symlink(outside.path().join("moved"), &day)?;
    assert_eq!(fs::read(&saved.file)?, CLIP);
    assert!(attempt().is_err());
    assert_eq!(fs::read(&source)?, CLIP);
    Ok(())
}
