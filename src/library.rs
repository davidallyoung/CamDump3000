use anyhow::{Context, Result, ensure};
use chrono::{DateTime, Local, NaiveDateTime};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap,
    fs::{self, File, Metadata},
    io::{self, ErrorKind, Read, Seek, SeekFrom, Write},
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
    // Hints from before this batch. Concurrent imports still meet in publish().
    by_size: BTreeMap<u64, Vec<String>>,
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
    mut input: &File,
    mut consume: impl FnMut(&[u8]) -> Result<()>,
    mut copied: impl FnMut(u64),
) -> Result<(String, Metadata)> {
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
        consume(&buffer[..n])?;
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

fn check_archive_parent(path: &Path) -> Result<()> {
    // Redirecting the day folder can leave the file's own identity unchanged.
    ensure!(
        path.parent().unwrap().symlink_metadata()?.is_dir(),
        "Invalid archive path: {}",
        path.display()
    );
    Ok(())
}

fn unchanged_archive(path: &Path, original: &Metadata) -> Result<()> {
    check_archive_parent(path)?;
    unchanged(path, original)
}

fn archive_metadata(path: &Path, size: u64) -> Result<Option<Metadata>> {
    let metadata = match path.symlink_metadata() {
        Ok(m) => m,
        Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
        Err(e) => return Err(e.into()),
    };
    check_archive_parent(path)?;
    ensure!(
        metadata.is_file(),
        "Invalid archive path: {}",
        path.display()
    );
    Ok((metadata.len() == size).then_some(metadata))
}

pub(crate) struct VerifiedArchive {
    metadata: Metadata,
    // Keep the same reader that verified the bytes alive through removal.
    // On Windows it denies writes and replacement, even with unchanged timestamps.
    guard: Option<File>,
}

// Never delete a source based solely on the catalog. Re-hash the actual archive.
fn matches(
    path: &Path,
    size: u64,
    hash: &str,
    for_removal: bool,
) -> Result<Option<VerifiedArchive>> {
    if archive_metadata(path, size)?.is_none() {
        return Ok(None);
    }
    let file = if for_removal {
        open_for_comparison(path)
            .with_context(|| format!("Cannot protect {} during Move", path.display()))?
    } else {
        File::open(path)?
    };
    let (actual, metadata) = stream(path, &file, |_| Ok(()), |_| {})?;
    Ok((actual == hash).then_some(VerifiedArchive {
        metadata,
        guard: for_removal.then_some(file),
    }))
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
    let (hash, metadata) = stream(path, &File::open(path)?, |_| Ok(()), |_| {})?;
    ensure!(metadata.len() == size, "Video size changed during scan");
    Ok(hash)
}

impl Record {
    fn path(&self, folder: &Path) -> Result<PathBuf> {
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
        Ok(folder.join(relative))
    }

    pub(crate) fn verified(
        &self,
        folder: &Path,
        bytes: u64,
        hash: &str,
        for_removal: bool,
    ) -> Result<Option<(Imported, VerifiedArchive)>> {
        let file = self.path(folder)?;
        Ok(matches(&file, bytes, hash, for_removal)?.map(|verified| {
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

// A Windows rename exposes the final name before the staging writer closes.
// Publishers run concurrently. Only a denied reader waits for that handoff.
#[cfg(windows)]
static PUBLISHING: std::sync::RwLock<()> = std::sync::RwLock::new(());

fn open_for_comparison(path: &Path) -> io::Result<File> {
    let mut options = File::options();
    options.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        use windows_sys::Win32::{
            Foundation::ERROR_SHARING_VIOLATION, Storage::FileSystem::FILE_SHARE_READ,
        };
        options.share_mode(FILE_SHARE_READ);
        match options.open(path) {
            Err(e) if e.raw_os_error() == Some(ERROR_SHARING_VIOLATION as i32) => {
                // Retry once with identical protection. An external writer still blocks Move.
                let _exclusive = PUBLISHING.write().unwrap();
                options.open(path)
            }
            result => result,
        }
    }
    #[cfg(not(windows))]
    options.open(path)
}

const SAMPLE_WIDTH: u64 = 32 * 1024;
const SAMPLE_COUNT: u64 = 9;

fn read_samples(path: &Path, bytes: u64, sampled: &mut u64) -> Result<Vec<(u64, Vec<u8>)>> {
    let mut file = File::open(path)?;
    let mut samples = Vec::new();
    // Anchor the first and last windows at the edges. Read small clips once.
    let count = if bytes <= SAMPLE_WIDTH * SAMPLE_COUNT {
        1
    } else {
        SAMPLE_COUNT
    };
    let width = if count == 1 { bytes } else { SAMPLE_WIDTH };
    for i in 0..count {
        let offset = ((bytes - width) as u128 * i as u128 / (SAMPLE_COUNT - 1) as u128) as u64;
        file.seek(SeekFrom::Start(offset))?;
        let mut buf = vec![0; width as usize];
        file.read_exact(&mut buf)?;
        *sampled += width;
        samples.push((offset, buf));
    }
    Ok(samples)
}

fn samples_match(path: &Path, samples: &[(u64, Vec<u8>)]) -> io::Result<bool> {
    let mut file = File::open(path)?;
    let mut buf = vec![0; samples[0].1.len()];
    for (offset, sample) in samples {
        file.seek(SeekFrom::Start(*offset))?;
        file.read_exact(&mut buf)?;
        if &buf != sample {
            return Ok(false);
        }
    }
    Ok(true)
}

struct Candidate {
    path: PathBuf,
    file: File,
    original: Metadata,
    hash: String,
    matched: u64,
    buffer: Vec<u8>,
}

impl Candidate {
    fn compare(&mut self, bytes: &[u8]) -> bool {
        for chunk in bytes.chunks(self.buffer.len()) {
            let buf = &mut self.buffer[..chunk.len()];
            if self.file.read_exact(buf).is_err() || buf != chunk {
                return false;
            }
        }
        self.matched += bytes.len() as u64;
        true
    }

    // Only earlier, fully matched chunks were skipped. Rebuild them locally
    // and let publish() verify the entire staged file against the camera hash.
    fn stage_prefix(mut self, folder: &Path) -> Result<NamedTempFile> {
        let mut temp = NamedTempFile::new_in(folder)?;
        if self.matched > 0 {
            self.file.rewind()?;
            let n = io::copy(&mut self.file.take(self.matched), &mut temp)?;
            ensure!(n == self.matched, "Incomplete archive prefix");
        }
        Ok(temp)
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
        let mut by_size = BTreeMap::<_, Vec<_>>::new();
        for (hash, record) in &records {
            by_size.entry(record.bytes).or_default().push(hash.clone());
        }
        Ok(Self {
            folder: folder.to_owned(),
            _lock: lock,
            records: Mutex::new(records),
            by_size,
            publishers: Mutex::default(),
        })
    }

    // Prefer the original name. A stale hint can only cost a missed shortcut.
    // Snapshot the paths before doing any I/O outside the catalog mutex.
    fn candidates(&self, source: &Path, bytes: u64) -> Vec<(String, PathBuf)> {
        let Some(hashes) = self.by_size.get(&bytes) else {
            return Vec::new();
        };
        let records = self.records.lock().unwrap();
        let mut paths: Vec<_> = hashes
            .iter()
            .filter_map(|hash| Some((hash.clone(), records[hash].path(&self.folder).ok()?)))
            .collect();
        if let Some(index) = paths
            .iter()
            .position(|(_, path)| path.file_name() == source.file_name())
        {
            paths.swap(0, index);
        }
        paths
    }

    fn candidate(&self, source: &Path, bytes: u64) -> Option<Candidate> {
        self.candidates(source, bytes)
            .into_iter()
            .find_map(|(hash, path)| {
                archive_metadata(&path, bytes).ok()??;
                let file = open_for_comparison(&path).ok()?;
                let original = file.metadata().ok()?;
                if !original.is_file() || original.len() != bytes {
                    return None;
                }
                Some(Candidate {
                    path,
                    file,
                    original,
                    hash,
                    matched: 0,
                    buffer: vec![0; 1024 * 1024],
                })
            })
    }

    // Samples may only opt a clip out of this batch. Never feed a partial
    // comparison into publication, the duplicate count or removal decisions.
    pub(crate) fn likely_match(
        &self,
        source: &Path,
        bytes: u64,
        sampled: &mut u64,
    ) -> Result<bool> {
        if bytes == 0 || !self.by_size.contains_key(&bytes) {
            return Ok(false);
        }
        let metadata = source.symlink_metadata()?;
        ensure!(
            metadata.is_file() && metadata.len() == bytes,
            "Video changed during scan"
        );
        let mut samples = Vec::new();
        for (_, path) in self.candidates(source, bytes) {
            let Ok(Some(archive)) = archive_metadata(&path, bytes) else {
                continue;
            };
            if archive.modified().ok() != Some(metadata.modified()?) {
                continue;
            }
            // Reuse the same camera reads across renamed and same-size candidates.
            if samples.is_empty() {
                samples = read_samples(source, bytes, sampled)?;
            }
            if samples_match(&path, &samples).unwrap_or(false)
                && unchanged_archive(&path, &archive).is_ok()
            {
                unchanged(source, &metadata)?;
                return Ok(true);
            }
        }
        Ok(false)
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
        move_file: bool,
    ) -> Result<(Imported, VerifiedArchive)> {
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
            && let Some(saved) = record.verified(&self.folder, bytes, hash, move_file)?
        {
            return Ok(saved);
        }

        let mut staged =
            staged.context("Duplicate could no longer be verified. Retry the import.")?;
        staged.as_file().set_modified(original.modified()?)?;
        staged.as_file().sync_all()?;
        let (actual, staged_metadata) = stream(
            staged.path(),
            &File::open(staged.path())?,
            |_| Ok(()),
            |_| {},
        )?;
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
            let published = {
                #[cfg(windows)]
                let _publishing = PUBLISHING.read().unwrap();
                // Close the writable handle before releasing the publication guard.
                match staged.persist_noclobber(&file) {
                    Ok(saved) => Ok(saved.metadata()?),
                    Err(e) => Err(e),
                }
            };
            let (duplicate, verified) = match published {
                Ok(_) if cfg!(windows) && move_file => {
                    // Verify again under the final guard to cover the gap on reopen.
                    let verified = matches(&file, bytes, hash, true)?
                        .context("Published video changed before removal")?;
                    (false, verified)
                }
                Ok(metadata) => (
                    false,
                    VerifiedArchive {
                        metadata,
                        guard: None,
                    },
                ),
                Err(e) if e.error.kind() == ErrorKind::AlreadyExists => {
                    // Also recovers a completed file after an interrupted catalog write.
                    staged = e.file;
                    if let Some(verified) = matches(&file, bytes, hash, move_file)? {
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
        let metadata = source.symlink_metadata()?;
        ensure!(
            metadata.is_file()
                && !source
                    .canonicalize()?
                    .starts_with(self.folder.canonicalize()?),
            "Expected a regular video outside the library"
        );
        // Prevent Windows writers from replacing an open source during verification.
        let read_guard = open_for_comparison(source)?;
        let mut candidate = self.candidate(source, metadata.len());
        // A preflight match has no space budget for staging, even if the
        // comparison fails. In that case publish() must find a verified match.
        let mut temp = if duplicate_only || candidate.is_some() {
            None
        } else {
            Some(NamedTempFile::new_in(&self.folder)?)
        };
        let (hash, original) = stream(
            source,
            &read_guard,
            |bytes| {
                if let Some(mut prior) = candidate.take() {
                    if prior.compare(bytes) {
                        candidate = Some(prior);
                        return Ok(());
                    }
                    if !duplicate_only {
                        temp = Some(prior.stage_prefix(&self.folder)?);
                    }
                }
                if let Some(file) = &mut temp {
                    file.write_all(bytes)?;
                }
                Ok(())
            },
            copied,
        )?;
        let (result, verified) = match candidate {
            // Equality over every byte proves the source SHA-256 also covers
            // the archive. A prefix or a catalog entry alone cannot do that.
            Some(prior) if prior.hash == hash && prior.matched == prior.original.len() => {
                unchanged_archive(&prior.path, &prior.original)?;
                (
                    Imported {
                        file: prior.path,
                        duplicate: true,
                    },
                    VerifiedArchive {
                        metadata: prior.original,
                        guard: Some(prior.file),
                    },
                )
            }
            other => {
                if !duplicate_only && let Some(prior) = other {
                    temp = Some(prior.stage_prefix(&self.folder)?);
                }
                self.publish(temp, source, &hash, &original, move_file)?
            }
        };
        if move_file {
            ensure!(
                !cfg!(windows) || verified.guard.is_some(),
                "Cannot remove the original without a protected archive"
            );
            before_removal()?;
            unchanged_archive(&result.file, &verified.metadata)?;
            unchanged(source, &original)?;
            drop(read_guard);
            fs::remove_file(source)?;
        }
        Ok(result)
    }
}

#[test]
#[cfg(unix)]
fn redirected_day_folder_during_comparison_or_removal_preserves_source() -> Result<()> {
    for redirect_during_read in [true, false] {
        let temp = tempfile::tempdir()?;
        let folder = temp.path().join("out");
        let source = temp.path().join("a.mp4");
        fs::write(&source, b"intact")?;
        let saved = Library::open(&folder)?.ingest(&source, false, || Ok(()))?;
        let day = saved.file.parent().unwrap();
        let outside = temp.path().join("outside");
        let redirect = || -> io::Result<()> {
            fs::rename(day, &outside)?;
            std::os::unix::fs::symlink(&outside, day)
        };
        let result = Library::open(&folder)?.ingest_with_progress(
            &source,
            true,
            false,
            || {
                if !redirect_during_read {
                    redirect()?;
                }
                Ok(())
            },
            |_| {
                if redirect_during_read {
                    redirect().unwrap();
                }
            },
        );
        assert!(result.is_err());
        assert_eq!(fs::read(source)?, b"intact");
    }
    Ok(())
}

#[test]
fn sampling_reuses_camera_reads_and_requires_matching_timestamps() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let folder = temp.path().join("out");
    let first = temp.path().join("first.mp4");
    let second = temp.path().join("second.mp4");
    let size = 1024 * 1024;
    fs::write(&first, vec![1; size])?;
    fs::write(&second, vec![2; size])?;
    let stamp = first.metadata()?.modified()?;
    let set_time = |file: &Path, time| File::options().write(true).open(file)?.set_modified(time);
    set_time(&second, stamp)?;
    let library = Library::open(&folder)?;
    library.ingest(&first, false, || Ok(()))?;
    library.ingest(&second, false, || Ok(()))?;
    drop(library);
    // The same-name candidate has the wrong content. The other one matches.
    fs::copy(&second, &first)?;
    set_time(&first, stamp)?;
    let library = Library::open(&folder)?;
    let mut sampled = 0;
    assert!(library.likely_match(&first, size as u64, &mut sampled)?);
    assert_eq!(sampled, 288 * 1024);
    set_time(&first, stamp + std::time::Duration::from_secs(10))?;
    sampled = 0;
    assert!(!library.likely_match(&first, size as u64, &mut sampled)?);
    assert_eq!(sampled, 0);
    Ok(())
}

#[test]
fn reimport_compares_the_whole_archive_without_staging_a_duplicate() -> Result<()> {
    let temp = tempfile::tempdir()?;
    let folder = temp.path().join("out");
    let source = temp.path().join("clip.mp4");
    let mut data = vec![7; 5 * 1024 * 1024];
    fs::write(&source, &data)?;
    let first = Library::open(&folder)?.ingest(&source, false, || Ok(()))?;
    let renamed = temp.path().join("renamed.mp4");
    fs::rename(&source, &renamed)?;
    let library = Library::open(&folder)?;
    let entries = fs::read_dir(&folder)?.count();
    let mut read = 0;
    let saved = library.ingest_with_progress(
        &renamed,
        false,
        false,
        || Ok(()),
        |n| {
            read += n;
            assert_eq!(
                fs::read_dir(&folder).unwrap().count(),
                entries,
                "unexpected staging file"
            );
        },
    )?;
    assert!(saved.duplicate);
    assert_eq!(saved.file, first.file);
    assert_eq!(read, data.len() as u64);

    // A matching opening and length must never hide a different ending.
    *data.last_mut().unwrap() = 8;
    fs::write(&renamed, &data)?;
    let distinct = library.ingest(&renamed, true, || Ok(()))?;
    assert!(!distinct.duplicate);
    assert!(!renamed.exists());
    assert_eq!(fs::read(&distinct.file)?, data);
    *data.last_mut().unwrap() = 7;
    assert_eq!(fs::read(&first.file)?, data);
    assert_eq!(catalog(&folder)?.len(), 2);
    Ok(())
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
