//! One synthetic 64 MiB copy, verified repeats, and a 10,000-record catalog.
//! Compare multiple trials with the same toolchain and an idle machine.
//! cargo run --release --locked --example import_perf
use anyhow::Result;
use camdump3000::library::Library;
use serde_json::json;
use sha2::{Digest, Sha256};
use std::{fs, path::Path, time::Instant};

fn catalog_trial(folder: &Path) -> Result<f64> {
    fs::create_dir(folder)?;
    let mut records = json!({});
    for i in 0..10_000u32 {
        let key = format!("{:x}", Sha256::digest(i.to_le_bytes()));
        records[key] = json!({
            "relativePath": format!("2024-12-31/DJI_20241231235959_{i:04}_D.MP4"),
            "bytes": 100_000_000 + i,
        });
    }
    fs::write(
        folder.join(".camdump3000.json"),
        serde_json::to_vec(&records)?,
    )?;
    drop(records);

    let start = Instant::now();
    const OPENS: u32 = 10;
    for _ in 0..OPENS {
        drop(Library::open(folder)?);
    }
    Ok(start.elapsed().as_secs_f64() * 1000.0 / f64::from(OPENS))
}

fn main() -> Result<()> {
    let root = tempfile::tempdir()?;
    let video = root.path().join("DJI_20241231235959_0001_D.MP4");
    let folder = root.path().join("library");
    let pattern: Vec<u8> = (0..=255).collect();
    let bytes = pattern.repeat(64 * 1024 * 1024 / pattern.len());
    fs::write(&video, &bytes)?;
    let library = Library::open(&folder)?;
    let start = Instant::now();
    let saved = library.ingest(&video, false, || unreachable!())?;
    let copy = start.elapsed().as_secs_f64() * 1000.0;
    assert!(!saved.duplicate);
    drop(library);

    // Reopen so the duplicate comparison uses the persisted catalog.
    let library = Library::open(&folder)?;
    let start = Instant::now();
    const REPEATS: u32 = 3;
    for _ in 0..REPEATS {
        let repeat = library.ingest(&video, false, || unreachable!())?;
        assert!(repeat.duplicate);
        assert_eq!(repeat.file, saved.file);
    }
    let repeat = start.elapsed().as_secs_f64() * 1000.0 / f64::from(REPEATS);
    assert!(fs::read(&saved.file)? == bytes);
    assert!(fs::read(&video)? == bytes);
    let catalog = catalog_trial(&root.path().join("large"))?;
    println!("copy_ms={copy:.3} repeat_ms={repeat:.3} catalog_ms={catalog:.3}");
    Ok(())
}
