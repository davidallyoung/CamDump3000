use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Local, NaiveDateTime};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, Metadata},
    io::{self, ErrorKind, Read, Write},
    path::{Component::Normal, Path, PathBuf},
    sync::{Arc, Mutex},
};
use tempfile::NamedTempFile;

#[derive(Clone, Deserialize, Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct Record {
    relative_path: String,
    pub(crate) bytes: u64,
}

#[derive(Debug)]
pub struct Imported {
    pub file: PathBuf,
    pub duplicate: bool,
}

pub struct Library {
    folder: PathBuf,
    _lock: File,
    records: Mutex<BTreeMap<String, Record>>,
    publishers: Mutex<BTreeMap<String, Arc<Mutex<()>>>>,
}

pub fn day(path: &Path) -> Result<String> {
    // DJI records camera-local start time, even for clips crossing midnight.
    if let Some(stamp) = path
        .file_name()
        .and_then(|s| s.to_str())
        .and_then(|s| s.strip_prefix("DJI_"))
        .and_then(|s| s.get(..14))
        .and_then(|s| NaiveDateTime::parse_from_str(s, "%Y%m%d%H%M%S").ok())
    {
        return Ok(stamp.format("%Y-%m-%d").to_string());
    }
    let modified: DateTime<Local> = path.metadata()?.modified()?.into();
    Ok(modified.format("%Y-%m-%d").to_string())
}

// Bound memory per worker and hash while reading the camera only once.
fn stream(
    path: &Path,
    mut output: impl Write,
    mut copied: impl FnMut(u64),
) -> Result<(String, Metadata)> {
    let mut input = File::open(path)?;
    let original = input.metadata()?;
    ensure!(
        original.is_file() && original.len() > 0,
        "Empty or invalid video"
    );
    let mut sha = Sha256::new();
    let mut buffer = vec![0; 4 * 1024 * 1024];
    let mut bytes = 0;
    loop {
        let n = input.read(&mut buffer)?;
        if n == 0 {
            break;
        }
        sha.update(&buffer[..n]);
        output.write_all(&buffer[..n])?;
        bytes += n as u64;
        copied(n as u64);
    }
    ensure!(
        bytes == original.len(),
        "Incomplete read of {}",
        path.display()
    );
    unchanged(path, &original)?;
    Ok((format!("{:x}", sha.finalize()), original))
}

fn unchanged(path: &Path, original: &Metadata) -> Result<()> {
    let now = path.symlink_metadata()?;
    ensure!(
        now.is_file()
            && now.len() == original.len()
            && now.modified()? == original.modified()?
            && now.created().ok() == original.created().ok(),
        "{} changed during import",
        path.display()
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::MetadataExt;
        ensure!(
            (now.dev(), now.ino(), now.ctime(), now.ctime_nsec())
                == (
                    original.dev(),
                    original.ino(),
                    original.ctime(),
                    original.ctime_nsec()
                ),
            "{} was replaced during import",
            path.display()
        );
    }
    Ok(())
}

// Never delete a source based solely on the catalog. Re-hash the actual archive.
fn matches(path: &Path, size: u64, hash: &str) -> Result<Option<Metadata>> {
    let metadata = match path.symlink_metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    ensure!(
        path.parent().unwrap().symlink_metadata()?.is_dir() && metadata.is_file(),
        "Invalid archive path: {}",
        path.display()
    );
    if metadata.len() != size {
        return Ok(None);
    }
    let (actual, verified) = stream(path, io::sink(), |_| {})?;
    Ok((actual == hash).then_some(verified))
}

const INDEX: &str = ".camdump3000.json";

pub(crate) fn catalog(folder: &Path) -> Result<BTreeMap<String, Record>> {
    match fs::read(folder.join(INDEX)) {
        Ok(json) => serde_json::from_slice(&json).context("Invalid import index"),
        Err(e) if e.kind() == ErrorKind::NotFound => Ok(BTreeMap::new()),
        Err(e) => Err(e.into()),
    }
}

pub(crate) fn source_hash(path: &Path, size: u64) -> Result<String> {
    let (hash, metadata) = stream(path, io::sink(), |_| {})?;
    ensure!(metadata.len() == size, "Video size changed during scan");
    Ok(hash)
}

impl Record {
    pub(crate) fn verified(
        &self,
        folder: &Path,
        bytes: u64,
        hash: &str,
    ) -> Result<Option<(Imported, Metadata)>> {
        // Existing footage may live directly in the library. New imports
        // have one more component for the recording day.
        let relative = Path::new(&self.relative_path);
        let mut parts = relative.components();
        ensure!(
            matches!(
                (parts.next(), parts.next(), parts.next()),
                (Some(Normal(_)), None | Some(Normal(_)), None)
            ) && relative
                .extension()
                .is_some_and(|ext| ext.eq_ignore_ascii_case("mp4")),
            "Invalid catalog path"
        );
        let file = folder.join(&self.relative_path);
        Ok(matches(&file, bytes, hash)?.map(|verified| {
            (
                Imported {
                    file,
                    duplicate: true,
                },
                verified,
            )
        }))
    }
}

impl Library {
    pub fn open(folder: &Path) -> Result<Self> {
        fs::create_dir_all(folder)?;
        let lock = File::options()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(folder.join(".camdump3000.lock"))?;
        lock.try_lock()
            .context("Cannot lock the destination library")?;
        let records = catalog(folder)?;
        Ok(Self {
            folder: folder.to_owned(),
            _lock: lock,
            records: Mutex::new(records),
            publishers: Mutex::default(),
        })
    }

    fn save(&self, hash: &str, relative_path: String, bytes: u64) -> Result<()> {
        let mut records = self.records.lock().unwrap();
        let mut next = records.clone();
        next.insert(
            hash.to_owned(),
            Record {
                relative_path,
                bytes,
            },
        );
        let mut temp = NamedTempFile::new_in(&self.folder)?;
        temp.write_all(&serde_json::to_vec(&next)?)?;
        temp.as_file().sync_all()?;
        temp.persist(self.folder.join(INDEX))?;
        *records = next;
        Ok(())
    }

    fn publish(
        &self,
        staged: Option<NamedTempFile>,
        source: &Path,
        hash: &str,
        original: &Metadata,
    ) -> Result<(Imported, Metadata)> {
        // Only identical clips wait on each other. The catalog mutex is released
        // before any large read, including verification of a prior import.
        let gate = self
            .publishers
            .lock()
            .unwrap()
            .entry(hash.to_owned())
            .or_default()
            .clone();
        let _guard = gate.lock().unwrap();
        let prior = self.records.lock().unwrap().get(hash).cloned();
        let bytes = original.len();
        if let Some(record) = prior
            && let Some(saved) = record.verified(&self.folder, bytes, hash)?
        {
            return Ok(saved);
        }

        let mut staged =
            staged.context("Duplicate could no longer be verified. Retry the import.")?;
        staged.as_file().set_modified(original.modified()?)?;
        staged.as_file().sync_all()?;
        let (actual, staged_metadata) = stream(staged.path(), io::sink(), |_| {})?;
        ensure!(actual == hash, "Destination hash mismatch");
        let date = day(source)?;
        let dest = self.folder.join(&date);
        fs::create_dir_all(&dest)?;
        ensure!(dest.symlink_metadata()?.is_dir(), "Invalid day folder");
        let name = source
            .file_name()
            .context("Missing filename")?
            .to_str()
            .context("Invalid filename")?;
        let (stem, ext) = name.rsplit_once('.').context("Missing extension")?;
        let mut candidate = name.to_owned();
        let mut number = 1;
        loop {
            let file = dest.join(&candidate);
            unchanged(staged.path(), &staged_metadata)?;
            let (duplicate, verified) = match staged.persist_noclobber(&file) {
                Ok(saved) => (false, saved.metadata()?),
                Err(e) if e.error.kind() == ErrorKind::AlreadyExists => {
                    // Also recovers a completed file after an interrupted catalog write.
                    staged = e.file;
                    if let Some(verified) = matches(&file, bytes, hash)? {
                        (true, verified)
                    } else {
                        number += 1;
                        candidate = format!("{stem} ({number}).{ext}");
                        continue;
                    }
                }
                Err(e) => return Err(e.into()),
            };
            self.save(hash, format!("{date}/{candidate}"), bytes)?;
            return Ok((Imported { file, duplicate }, verified));
        }
    }

    pub fn ingest(
        &self,
        source: &Path,
        move_file: bool,
        before_removal: impl FnOnce() -> Result<()>,
    ) -> Result<Imported> {
        self.ingest_with_progress(source, move_file, false, before_removal, |_| {})
    }

    pub(crate) fn ingest_with_progress(
        &self,
        source: &Path,
        move_file: bool,
        duplicate_only: bool,
        before_removal: impl FnOnce() -> Result<()>,
        copied: impl FnMut(u64),
    ) -> Result<Imported> {
        ensure!(
            source.symlink_metadata()?.is_file()
                && !source
                    .canonicalize()?
                    .starts_with(self.folder.canonicalize()?),
            "Expected a regular video outside the library"
        );
        // Prevent Windows writers from replacing an open source during verification.
        #[cfg(windows)]
        let read_guard = {
            use std::os::windows::fs::OpenOptionsExt;
            use windows_sys::Win32::Storage::FileSystem::FILE_SHARE_READ;
            File::options()
                .read(true)
                .share_mode(FILE_SHARE_READ)
                .open(source)?
        };
        // A preflight match has no space budget for staging. Revalidate both
        // files before removal and fail closed if the match has disappeared.
        let mut temp = if duplicate_only {
            None
        } else {
            Some(NamedTempFile::new_in(&self.folder)?)
        };
        let (hash, original) = match &mut temp {
            Some(file) => stream(source, file, copied)?,
            None => stream(source, io::sink(), copied)?,
        };
        let (result, verified) = self.publish(temp, source, &hash, &original)?;
        if move_file {
            before_removal()?;
            unchanged(&result.file, &verified)?;
            unchanged(source, &original)?;
            #[cfg(windows)]
            drop(read_guard);
            fs::remove_file(source)?;
        }
        Ok(result)
    }
}

#[test]
fn reports_partial_transfers_without_counting_verification_again() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let source = temp.path().join("clip.mp4");
    let size = 5 * 1024 * 1024;
    File::create(&source)?.set_len(size)?;
    let library = Library::open(&temp.path().join("out"))?;
    for duplicate in [false, true] {
        let mut chunks = Vec::new();
        let result =
            library.ingest_with_progress(&source, false, false, || Ok(()), |n| chunks.push(n))?;
        assert_eq!(result.duplicate, duplicate);
        assert!(chunks.len() > 1);
        assert_eq!(chunks.iter().sum::<u64>(), size);
    }
    Ok(())
}
