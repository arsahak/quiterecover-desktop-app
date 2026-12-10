//! Copies found files to the folder the user chose. The scanned drive is only read.

use std::fs::{self, File};
use std::io::{self, Read, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use serde::Serialize;

use crate::device::RawDevice;
use crate::model::{Category, DataSource, Found};
use crate::ranges::Ranges;
use crate::scan::ScanJob;
use crate::util::sanitize_component;

const BUF: usize = 1024 * 1024;

/// Calls `f` with the file's bytes in order, stopping after `limit` bytes.
/// Sectors of the drive that can't be read come as zeros, so a damaged file
/// is still recovered as far as it goes. Returns how many bytes are such zeros.
pub fn read_chunks(
    scan: &ScanJob,
    found: &Found,
    limit: u64,
    mut f: impl FnMut(&[u8]) -> io::Result<()>,
) -> io::Result<u64> {
    let mut zeros = 0u64;
    let mut buf = vec![0u8; BUF];
    let mut left = limit.min(found.file.size);
    match &found.source {
        DataSource::Path(p) => {
            let mut file = File::open(p)?;
            while left > 0 {
                let want = (left as usize).min(BUF);
                let n = file.read(&mut buf[..want])?;
                if n == 0 {
                    break;
                }
                f(&buf[..n])?;
                left -= n as u64;
            }
        }
        DataSource::Device { runs } => {
            let dev = scan
                .device()
                .ok_or_else(|| io::Error::other("the drive is no longer open; scan it again"))?;
            let unreadable = scan.unreadable();
            for &(off, len) in runs {
                let mut pos = 0u64;
                while pos < len && left > 0 {
                    let want = ((len - pos).min(left) as usize).min(BUF);
                    let (n, z) = read_damaged(&dev, &unreadable, off + pos, &mut buf[..want])
                        .map_err(|e| {
                            if crate::device::is_gone(&e) {
                                io::Error::new(e.kind(), "the drive was disconnected")
                            } else {
                                e
                            }
                        })?;
                    if n == 0 {
                        return Err(io::Error::new(io::ErrorKind::UnexpectedEof, "end of drive"));
                    }
                    zeros += z;
                    f(&buf[..n])?;
                    pos += n as u64;
                    left -= n as u64;
                }
            }
        }
    }
    Ok(zeros)
}

/// Reads `buf` at `offset`: sectors the scan found unreadable become zeros
/// without trying them again, and the rest is read leniently. Returns the
/// bytes covered and how many are zeros.
fn read_damaged(
    dev: &RawDevice,
    unreadable: &Ranges,
    offset: u64,
    buf: &mut [u8],
) -> io::Result<(usize, u64)> {
    let want = (buf.len() as u64).min(dev.size().saturating_sub(offset));
    let end = offset + want;
    let holes = unreadable.clip(offset, end);
    if holes.is_empty() {
        return dev.read_lenient(offset, buf);
    }
    let mut zeros = 0u64;
    let mut p = offset;
    for (s, e) in holes.into_iter().chain(std::iter::once((end, end))) {
        if p < s {
            let part = &mut buf[(p - offset) as usize..(s - offset) as usize];
            zeros += dev.read_lenient(p, part)?.1;
        }
        buf[(s - offset) as usize..(e - offset) as usize].fill(0);
        zeros += e - s;
        p = p.max(e);
    }
    Ok((want as usize, zeros))
}

pub fn read_all(scan: &ScanJob, found: &Found, limit: u64) -> io::Result<Vec<u8>> {
    let mut out = Vec::with_capacity(limit.min(found.file.size) as usize);
    read_chunks(scan, found, limit, |b| {
        out.extend_from_slice(b);
        Ok(())
    })?;
    Ok(out)
}

// ---------- Checks before recovering ----------

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Check {
    /// The destination is on a drive the files come from: saving there can overwrite them.
    pub same_drive: bool,
    pub needed_bytes: u64,
    pub free_bytes: Option<u64>,
}

/// The nearest folder of `p` that exists (the destination may not exist yet).
fn existing_ancestor(p: &Path) -> Option<PathBuf> {
    let mut cur = Some(p);
    while let Some(c) = cur {
        if c.exists() {
            return fs::canonicalize(c).ok();
        }
        cur = c.parent();
    }
    None
}

#[cfg(unix)]
fn volume_id(p: &Path) -> Option<u64> {
    use std::os::unix::fs::MetadataExt;
    fs::metadata(existing_ancestor(p)?).ok().map(|m| m.dev())
}

#[cfg(windows)]
fn volume_id(p: &Path) -> Option<u64> {
    let s = existing_ancestor(p)?.to_string_lossy().to_ascii_uppercase();
    // Canonical Windows paths look like \\?\E:\...
    let letter = s.trim_start_matches(r"\\?\").chars().next()?;
    letter.is_ascii_alphabetic().then_some(letter as u64)
}

fn free_space(p: &Path) -> Option<u64> {
    let dir = existing_ancestor(p)?;
    sysinfo::Disks::new_with_refreshed_list()
        .ok()?
        .iter()
        .filter(|d| dir.starts_with(d.mount_point()))
        .max_by_key(|d| d.mount_point().as_os_str().len())
        .map(|d| d.available_space())
}

pub fn check(scan: &ScanJob, files: &[Found], dest: &Path) -> Check {
    let dest_id = volume_id(dest);
    let drive_id = scan.drive.as_ref().and_then(|d| volume_id(&d.mount));
    let same_drive = dest_id.is_some()
        && files.iter().any(|f| match &f.source {
            DataSource::Path(p) => volume_id(p) == dest_id,
            DataSource::Device { .. } => drive_id == dest_id,
        });
    Check {
        same_drive,
        needed_bytes: files.iter().map(|f| f.file.size).sum(),
        free_bytes: free_space(dest),
    }
}

// ---------- Recovery job ----------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum RecoveryState {
    Running,
    Done,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct FailedFile {
    pub file_id: String,
    pub name: String,
    pub error: String,
}

/// A file recovered with parts the drive could not read, left as zeros.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DamagedFile {
    pub file_id: String,
    pub name: String,
    pub missing_bytes: u64,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RecoveryStatus {
    pub id: String,
    pub scan_id: String,
    pub state: RecoveryState,
    pub destination: String,
    pub files_total: usize,
    pub files_done: usize,
    pub bytes_total: u64,
    pub bytes_done: u64,
    pub failed: Vec<FailedFile>,
    pub damaged: Vec<DamagedFile>,
    pub error: Option<String>,
}

pub struct RecoveryJob {
    pub id: String,
    status: Mutex<RecoveryStatus>,
    cancelled: AtomicBool,
}

impl RecoveryJob {
    pub fn start(
        scan: Arc<ScanJob>,
        files: Vec<Found>,
        dest: PathBuf,
        keep_folders: bool,
    ) -> Arc<Self> {
        let id = uuid::Uuid::new_v4().simple().to_string();
        let job = Arc::new(Self {
            status: Mutex::new(RecoveryStatus {
                id: id.clone(),
                scan_id: scan.id.clone(),
                state: RecoveryState::Running,
                destination: dest.display().to_string(),
                files_total: files.len(),
                files_done: 0,
                bytes_total: files.iter().map(|f| f.file.size).sum(),
                bytes_done: 0,
                failed: Vec::new(),
                damaged: Vec::new(),
                error: None,
            }),
            id,
            cancelled: AtomicBool::new(false),
        });
        let worker = job.clone();
        std::thread::spawn(move || {
            let state = match worker.run(&scan, &files, &dest, keep_folders) {
                Ok(()) if worker.cancelled.load(Ordering::Relaxed) => RecoveryState::Cancelled,
                Ok(()) => RecoveryState::Done,
                Err(e) => {
                    worker.status.lock().unwrap().error = Some(e.to_string());
                    RecoveryState::Failed
                }
            };
            worker.status.lock().unwrap().state = state;
        });
        job
    }

    pub fn status(&self) -> RecoveryStatus {
        self.status.lock().unwrap().clone()
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
    }

    fn run(
        &self,
        scan: &ScanJob,
        files: &[Found],
        dest: &Path,
        keep_folders: bool,
    ) -> io::Result<()> {
        fs::create_dir_all(dest).map_err(|e| {
            io::Error::new(e.kind(), format!("Cannot create {}: {e}", dest.display()))
        })?;
        for f in files {
            if self.cancelled.load(Ordering::Relaxed) {
                break;
            }
            let dir = if keep_folders {
                dest.join(folder_for(f))
            } else {
                dest.to_path_buf()
            };
            let result = fs::create_dir_all(&dir).and_then(|_| {
                let target = unique_path(&dir, &sanitize_component(&f.file.name));
                self.copy_one(scan, f, &target)
            });
            let mut s = self.status.lock().unwrap();
            s.files_done += 1;
            match result {
                Ok(0) => {}
                Ok(missing) => s.damaged.push(DamagedFile {
                    file_id: f.file.id.clone(),
                    name: f.file.name.clone(),
                    missing_bytes: missing,
                }),
                Err(e) => s.failed.push(FailedFile {
                    file_id: f.file.id.clone(),
                    name: f.file.name.clone(),
                    error: e.to_string(),
                }),
            }
        }
        Ok(())
    }

    /// Copies one file. Returns how many bytes of it were unreadable (left as zeros).
    fn copy_one(&self, scan: &ScanJob, f: &Found, target: &Path) -> io::Result<u64> {
        // create_new: never replace a file that is already there.
        let mut out = fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(target)?;
        let r = read_chunks(scan, f, u64::MAX, |b| {
            if self.cancelled.load(Ordering::Relaxed) {
                return Err(io::Error::new(io::ErrorKind::Interrupted, "cancelled"));
            }
            out.write_all(b)?;
            self.status.lock().unwrap().bytes_done += b.len() as u64;
            Ok(())
        })
        .and_then(|zeros| out.flush().map(|_| zeros));
        let zeros = match r {
            Ok(z) => z,
            Err(e) => {
                drop(out);
                let _ = fs::remove_file(target);
                return Err(e);
            }
        };
        if let Some(t) = modified_time(f) {
            let _ = out.set_modified(t);
        }
        Ok(zeros)
    }
}

fn modified_time(f: &Found) -> Option<std::time::SystemTime> {
    if let DataSource::Path(p) = &f.source {
        return fs::metadata(p).and_then(|m| m.modified()).ok();
    }
    let s = f.file.modified.as_deref()?;
    let naive = chrono::NaiveDateTime::parse_from_str(s, "%Y-%m-%dT%H:%M:%S").ok()?;
    let local = naive.and_local_timezone(chrono::Local).earliest()?;
    Some(local.into())
}

/// Safe relative folder for a file: its original folders, or "Lost files/<type>".
fn folder_for(f: &Found) -> PathBuf {
    let mut out = PathBuf::new();
    match &f.file.path {
        Some(p) => {
            for part in p.split(['/', '\\']).filter(|s| !s.is_empty()) {
                // Drop a Windows drive letter such as "C:".
                if part.len() == 2 && part.ends_with(':') {
                    continue;
                }
                out.push(sanitize_component(part));
            }
        }
        None => {
            out.push("Lost files");
            out.push(match f.file.category {
                Category::Photo => "Photos",
                Category::Video => "Videos",
                Category::Document => "Documents",
                Category::Audio => "Audio",
                Category::Archive => "Archives",
                Category::Other => "Other",
            });
        }
    }
    out
}

/// `photo.jpg`, then `photo (1).jpg`, `photo (2).jpg`, ...
fn unique_path(dir: &Path, name: &str) -> PathBuf {
    let first = dir.join(name);
    if !first.exists() {
        return first;
    }
    let (base, ext) = match name.rsplit_once('.') {
        Some((b, e)) if !b.is_empty() => (b.to_string(), format!(".{e}")),
        _ => (name.to_string(), String::new()),
    };
    (1..)
        .map(|i| dir.join(format!("{base} ({i}){ext}")))
        .find(|p| !p.exists())
        .unwrap()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Chance, FoundFile, FoundVia};

    fn found(path: Option<&str>) -> Found {
        Found {
            file: FoundFile {
                id: "0".into(),
                name: "a.jpg".into(),
                category: Category::Photo,
                size: 1,
                modified: None,
                path: path.map(String::from),
                chance: Chance::Good,
                found_via: FoundVia::Filesystem,
                previewable: true,
            },
            source: DataSource::Path(PathBuf::from("/nonexistent")),
        }
    }

    #[test]
    fn folders_cannot_escape_destination() {
        let p = folder_for(&found(Some("/../../etc/x")));
        assert!(
            p.components()
                .all(|c| matches!(c, std::path::Component::Normal(_)))
        );
        assert_eq!(
            folder_for(&found(Some(r"C:\Users\me\Desktop"))),
            PathBuf::from("Users/me/Desktop")
        );
        assert_eq!(folder_for(&found(None)), PathBuf::from("Lost files/Photos"));
    }
}
