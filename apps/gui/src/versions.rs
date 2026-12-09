//! Autosaved versions of the open documents: snapshots under the config folder
//! (`versions/<document-key>/<timestamp>-<slug>.<ext>`), with retention and restore.
//!
//! A snapshot is the same text the document's own Save writes, so a restored file opens like any
//! other. Autosave never replaces the live file and never clears its unsaved-changes marker.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

/// Snapshots kept per document; older ones are removed after a new one is written.
pub const RETENTION: usize = 20;

/// Folder name of a document's snapshots: a readable stem plus a hash of the canonical path, so
/// two files with the same name in different folders never share a history.
pub fn document_key(document: &Path) -> Result<String, String> {
    let canonical =
        std::fs::canonicalize(document).map_err(|e| format!("{}: {e}", document.display()))?;
    let stem = document
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("document");
    Ok(format!(
        "{}-{:016x}",
        slug(stem),
        fnv1a(canonical.to_string_lossy().as_bytes())
    ))
}

/// One autosaved version on disk.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Snapshot {
    pub path: PathBuf,
    /// File name, for example `20261207-183012-kitchen.cabprt`.
    pub name: String,
    pub size: u64,
}

impl Snapshot {
    /// `YYYYMMDD-HHMMSS` of the file name (UTC, as written by [`Store::save`]).
    pub fn stamp(&self) -> String {
        self.name.split('-').take(2).collect::<Vec<_>>().join("-")
    }

    /// Readable time of the snapshot, or `None` for a file the program did not name.
    pub fn when(&self) -> Option<String> {
        let mut parts = self.name.split('-');
        let (date, clock) = (parts.next()?, parts.next()?);
        if date.len() != 8
            || clock.len() != 6
            || !date
                .chars()
                .chain(clock.chars())
                .all(|c| c.is_ascii_digit())
        {
            return None;
        }
        Some(format!(
            "{}-{}-{} {}:{}:{} UTC",
            &date[..4],
            &date[4..6],
            &date[6..8],
            &clock[..2],
            &clock[2..4],
            &clock[4..6]
        ))
    }
}

/// Snapshots of `document`, newest first. A document with no history gives an empty list.
pub fn list(root: &Path, document: &Path) -> Result<Vec<Snapshot>, String> {
    let dir = root.join(document_key(document)?);
    let entries = match std::fs::read_dir(&dir) {
        Ok(entries) => entries,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => return Err(format!("{}: {e}", dir.display())),
    };
    let mut snapshots = Vec::new();
    for entry in entries {
        let entry = entry.map_err(|e| format!("{}: {e}", dir.display()))?;
        let path = entry.path();
        if !path.is_file() {
            continue;
        }
        let name = entry.file_name().to_string_lossy().into_owned();
        // Temporary files of a write in progress are never listed.
        if name.starts_with('.') {
            continue;
        }
        let size = entry.metadata().map(|m| m.len()).unwrap_or(0);
        snapshots.push(Snapshot { path, name, size });
    }
    snapshots.sort_by(|a, b| b.name.cmp(&a.name));
    Ok(snapshots)
}

/// Copies a snapshot to a new file. An existing destination is refused, so restoring never
/// replaces a live document or another restored copy.
pub fn restore(snapshot: &Path, destination: &Path) -> Result<(), String> {
    if destination.exists() {
        return Err(format!(
            "{}: the file already exists",
            destination.display()
        ));
    }
    let bytes = std::fs::read(snapshot).map_err(|e| format!("{}: {e}", snapshot.display()))?;
    cabinetcraft_core::write(destination, bytes)
        .map_err(|e| format!("{}: {e}", destination.display()))
}

/// A free name next to the live document, for example `Kitchen (version 20261207-183012).cabprt`.
pub fn free_restore_path(document: &Path, stamp: &str) -> PathBuf {
    let stem = document
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("document");
    let ext = document
        .extension()
        .and_then(|s| s.to_str())
        .map(|e| format!(".{e}"))
        .unwrap_or_default();
    let mut path = document.with_file_name(format!("{stem} (version {stamp}){ext}"));
    for n in 2.. {
        if !path.exists() {
            break;
        }
        path = document.with_file_name(format!("{stem} (version {stamp} {n}){ext}"));
    }
    path
}

/// Autosave state of the window: where snapshots live and when each document had its last one.
pub struct Store {
    root: Option<PathBuf>,
    /// Last snapshot per open document: when, and the hash of its text.
    last: HashMap<PathBuf, (Instant, u64)>,
}

impl Default for Store {
    fn default() -> Self {
        Store::new()
    }
}

impl Store {
    /// The store of this machine; without a config folder (or in tests) it keeps nothing.
    pub fn new() -> Self {
        Store::with_root(crate::settings::config_dir().map(|d| d.join("versions")))
    }

    /// A store in a given folder, for tests and portable setups.
    pub fn with_root(root: Option<PathBuf>) -> Self {
        Store {
            root,
            last: HashMap::new(),
        }
    }

    pub fn root(&self) -> Option<&Path> {
        self.root.as_deref()
    }

    /// Time left before this document may be snapshotted again; zero means it is due.
    pub fn wait(&self, document: &Path, now: Instant, interval: Duration) -> Duration {
        self.last.get(document).map_or(Duration::ZERO, |(at, _)| {
            interval.saturating_sub(now.saturating_duration_since(*at))
        })
    }

    /// Writes a snapshot of `document` holding `contents` and trims the history.
    ///
    /// Returns `None` when the store has no folder or the last snapshot already holds the same
    /// text (so an idle document does not push older versions out). The live file is only read
    /// by the caller; this never writes it.
    pub fn save(
        &mut self,
        document: &Path,
        contents: &str,
        now: Instant,
        wall: SystemTime,
    ) -> Result<Option<PathBuf>, String> {
        let Some(root) = &self.root else {
            return Ok(None);
        };
        let dir = root.join(document_key(document)?);
        std::fs::create_dir_all(&dir).map_err(|e| format!("{}: {e}", dir.display()))?;
        let hash = fnv1a(contents.as_bytes());
        if self
            .last
            .get(document)
            .is_some_and(|(_, last)| *last == hash)
        {
            self.last.insert(document.to_path_buf(), (now, hash));
            return Ok(None);
        }
        let stamp = stamp(wall);
        let ext = document
            .extension()
            .and_then(|e| e.to_str())
            .filter(|e| !e.is_empty())
            .unwrap_or("snapshot");
        let stem = slug(
            document
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("document"),
        );
        let mut file = dir.join(format!("{stamp}-{stem}.{ext}"));
        for n in 2.. {
            if !file.exists() {
                break;
            }
            file = dir.join(format!("{stamp}-{stem} ({n}).{ext}"));
        }
        cabinetcraft_core::write(&file, contents)
            .map_err(|e| format!("{}: {e}", file.display()))?;
        self.last.insert(document.to_path_buf(), (now, hash));
        if let Err(e) = prune(&dir, RETENTION) {
            eprintln!("[versions] {}: {e}", dir.display());
        }
        Ok(Some(file))
    }
}

/// Keeps the newest `keep` files of a document folder.
fn prune(dir: &Path, keep: usize) -> std::io::Result<()> {
    let mut files: Vec<(String, PathBuf)> = std::fs::read_dir(dir)?
        .flatten()
        .filter(|e| e.file_type().is_ok_and(|t| t.is_file()))
        .map(|e| (e.file_name().to_string_lossy().into_owned(), e.path()))
        .filter(|(name, _)| !name.starts_with('.'))
        .collect();
    files.sort_by(|a, b| b.0.cmp(&a.0));
    for (_, path) in files.into_iter().skip(keep) {
        std::fs::remove_file(path)?;
    }
    Ok(())
}

/// `YYYYMMDD-HHMMSS` in UTC, which sorts chronologically as text.
fn stamp(wall: SystemTime) -> String {
    let secs = wall
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0);
    let days = (secs / 86_400) as i64;
    let rem = secs % 86_400;
    let (year, month, day) = civil_from_days(days);
    format!(
        "{year:04}{month:02}{day:02}-{:02}{:02}{:02}",
        rem / 3600,
        rem % 3600 / 60,
        rem % 60
    )
}

/// Days since 1970-01-01 to a calendar date (Howard Hinnant's civil-from-days algorithm).
fn civil_from_days(days: i64) -> (i64, u32, u32) {
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let year = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = (doy - (153 * mp + 2) / 5 + 1) as u32;
    let month = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if month <= 2 { year + 1 } else { year }, month, day)
}

/// A file name piece: lower-case ASCII letters and digits, single dashes between words.
fn slug(text: &str) -> String {
    let mut out = String::new();
    for c in text.chars() {
        if c.is_ascii_alphanumeric() {
            out.push(c.to_ascii_lowercase());
        } else if !out.is_empty() && !out.ends_with('-') {
            out.push('-');
        }
        if out.len() >= 40 {
            break;
        }
    }
    let out = out.trim_end_matches('-');
    if out.is_empty() {
        "document".into()
    } else {
        out.into()
    }
}

fn fnv1a(bytes: &[u8]) -> u64 {
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    for byte in bytes {
        hash ^= u64::from(*byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    }
    hash
}

#[cfg(test)]
mod tests {
    use super::*;

    const START: u64 = 1_796_601_600;

    fn scratch(name: &str) -> PathBuf {
        let dir = std::env::temp_dir().join(format!(
            "cabinetcraft-versions-{name}-{}",
            std::process::id()
        ));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        dir
    }

    fn live(dir: &Path, name: &str) -> PathBuf {
        let path = dir.join(name);
        std::fs::write(&path, "{}").unwrap();
        path
    }

    #[test]
    fn timestamps_are_utc_and_sortable() {
        assert_eq!(stamp(UNIX_EPOCH), "19700101-000000");
        assert_eq!(
            stamp(UNIX_EPOCH + Duration::from_secs(START)),
            "20261207-000000"
        );
        assert_eq!(
            stamp(UNIX_EPOCH + Duration::from_secs(START + 18 * 3600 + 30 * 60 + 12)),
            "20261207-183012"
        );
        let s = Snapshot {
            path: PathBuf::new(),
            name: "20261207-183012-kitchen.cabprt".into(),
            size: 0,
        };
        assert_eq!(s.stamp(), "20261207-183012");
        assert_eq!(s.when().as_deref(), Some("2026-12-07 18:30:12 UTC"));
        assert_eq!(
            Snapshot {
                path: PathBuf::new(),
                name: "restored.cabprt".into(),
                size: 0
            }
            .when(),
            None
        );
    }

    #[test]
    fn document_keys_are_stable_and_separate_same_names() {
        let dir = scratch("keys");
        let a = live(&dir, "kitchen.cabprt");
        let nested = dir.join("other");
        std::fs::create_dir_all(&nested).unwrap();
        let b = live(&nested, "kitchen.cabprt");
        let key = document_key(&a).unwrap();
        assert!(key.starts_with("kitchen-"), "{key}");
        assert_eq!(
            document_key(&a).unwrap(),
            key,
            "the same path keeps its key"
        );
        assert_ne!(
            document_key(&b).unwrap(),
            key,
            "same name, different folder"
        );
        assert!(document_key(&dir.join("missing.cabprt")).is_err());
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn retention_keeps_the_newest_snapshots() {
        let dir = scratch("retention");
        let doc = live(&dir, "kitchen.cabprt");
        let root = dir.join("versions");
        let mut store = Store::with_root(Some(root.clone()));
        for i in 0..(RETENTION as u64 + 5) {
            let wall = UNIX_EPOCH + Duration::from_secs(START + i);
            let written = store
                .save(&doc, &format!("version {i}"), Instant::now(), wall)
                .unwrap();
            assert!(written.is_some(), "new text is always written");
        }
        let snapshots = list(&root, &doc).unwrap();
        assert_eq!(snapshots.len(), RETENTION);
        assert_eq!(
            std::fs::read_to_string(&snapshots[0].path).unwrap(),
            format!("version {}", RETENTION + 4)
        );
        assert_eq!(
            std::fs::read_to_string(&snapshots[RETENTION - 1].path).unwrap(),
            "version 5"
        );
        // The folder holds nothing but snapshots: no temporary or partial files.
        for entry in std::fs::read_dir(root.join(document_key(&doc).unwrap())).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().into_owned();
            assert!(!name.starts_with('.'), "{name}");
            assert!(!name.ends_with(".tmp"), "{name}");
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// Snapshots go through the atomic writer: the file is complete, no temporary file is left,
    /// and a failed write leaves no partial destination.
    #[test]
    fn snapshots_are_written_atomically() {
        let dir = scratch("atomic");
        let doc = live(&dir, "kitchen.cabprt");
        let root = dir.join("versions");
        let mut store = Store::with_root(Some(root));
        let text = "x".repeat(100_000);
        let file = store
            .save(&doc, &text, Instant::now(), UNIX_EPOCH)
            .unwrap()
            .unwrap();
        assert_eq!(std::fs::read_to_string(&file).unwrap(), text);
        let names: Vec<String> = std::fs::read_dir(file.parent().unwrap())
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        assert_eq!(names.len(), 1, "no temporary file remains: {names:?}");
        let dest = dir.join("missing").join("copy.cabprt");
        assert!(restore(&file, &dest).is_err());
        assert!(!dest.exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
    #[test]
    fn unchanged_text_is_not_snapshotted_twice() {
        let dir = scratch("dedupe");
        let doc = live(&dir, "chair.cabprt");
        let mut store = Store::with_root(Some(dir.join("versions")));
        let wall = UNIX_EPOCH + Duration::from_secs(START);
        assert!(
            store
                .save(&doc, "same", Instant::now(), wall)
                .unwrap()
                .is_some()
        );
        assert!(
            store
                .save(&doc, "same", Instant::now(), wall)
                .unwrap()
                .is_none()
        );
        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn restore_never_replaces_an_existing_file() {
        let dir = scratch("restore");
        let doc = live(&dir, "kitchen.cabprt");
        let root = dir.join("versions");
        let mut store = Store::with_root(Some(root.clone()));
        let snapshot = store
            .save(
                &doc,
                "older text",
                Instant::now(),
                UNIX_EPOCH + Duration::from_secs(START),
            )
            .unwrap()
            .unwrap();
        let dest = free_restore_path(&doc, "20261207-000000");
        assert!(!dest.exists());
        restore(&snapshot, &dest).unwrap();
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), "older text");
        assert_eq!(
            std::fs::read_to_string(&doc).unwrap(),
            "{}",
            "the live file is untouched"
        );
        assert!(
            restore(&snapshot, &dest).is_err(),
            "an existing file is refused"
        );
        assert_eq!(std::fs::read_to_string(&dest).unwrap(), "older text");
        // A second restore picks the next free name.
        assert!(!free_restore_path(&doc, "20261207-000000").exists());
        let missing = dir.join("missing");
        assert!(restore(&snapshot, &missing.join("new.cabprt")).is_err());
        assert!(!missing.join("new.cabprt").exists());
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
