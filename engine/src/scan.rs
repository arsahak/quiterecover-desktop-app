//! A scan runs on its own thread. The app polls its status and reads the
//! files found so far while it keeps going.
//!
//! Phases: Trash / Recycle Bin → file system (quick scan) → whole drive (deep scan).

use std::collections::HashSet;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::{Duration, Instant, SystemTime};

use serde::Serialize;

use crate::carve::{self, Claimed};
use crate::device::{OpenError, RawDevice};
use crate::drives::{self, DriveInfo, DriveKind, FsKind};
use crate::fsx;
use crate::model::{Category, DataSource, Found, FoundFile, FoundVia, ScanMode, Warning};
use crate::ranges::Ranges;
use crate::trash;
use crate::util::{ext_of, human_bytes, is_previewable, iso_from_system};

#[derive(Debug, Clone)]
pub enum Target {
    Drive(DriveInfo),
    /// Trash, Desktop, Downloads or a chosen folder. `folder: None` means the whole Trash.
    Location {
        label: String,
        folder: Option<PathBuf>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ScanState {
    Running,
    Paused,
    Done,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub enum Phase {
    Starting,
    /// Waiting for the user to allow access to the drive (macOS password prompt).
    Permission,
    Trash,
    FileSystem,
    DeepScan,
    Finished,
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct Counts {
    pub photo: u64,
    pub video: u64,
    pub document: u64,
    pub audio: u64,
    pub archive: u64,
    pub other: u64,
}

impl Counts {
    fn add(&mut self, c: Category) {
        let slot = match c {
            Category::Photo => &mut self.photo,
            Category::Video => &mut self.video,
            Category::Document => &mut self.document,
            Category::Audio => &mut self.audio,
            Category::Archive => &mut self.archive,
            Category::Other => &mut self.other,
        };
        *slot += 1;
    }
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanStatus {
    pub id: String,
    /// What was scanned, e.g. "SanDisk Ultra" or "Desktop".
    pub label: String,
    pub drive_id: Option<String>,
    pub mode: ScanMode,
    pub state: ScanState,
    pub phase: Phase,
    /// 0.0 – 1.0
    pub progress: f64,
    pub bytes_scanned: u64,
    pub bytes_total: u64,
    pub files_found: usize,
    pub counts: Counts,
    pub elapsed_secs: f64,
    pub eta_secs: Option<f64>,
    /// Read speed during the deep scan.
    pub bytes_per_sec: Option<f64>,
    /// The deep scan is going back over areas the drive was slow or failed to read.
    pub retrying: bool,
    /// Bytes the deep scan has left to read again.
    pub retry_bytes: u64,
    pub started_at: String,
    pub warnings: Vec<Warning>,
    pub error: Option<String>,
}

struct Inner {
    state: ScanState,
    phase: Phase,
    progress: f64,
    bytes_scanned: u64,
    bytes_total: u64,
    counts: Counts,
    warnings: Vec<Warning>,
    error: Option<String>,
    finished: Option<Instant>,
    paused_total: Duration,
    paused_since: Option<Instant>,
    /// When the deep scan phase began, and `paused_total` at that moment.
    deep_since: Option<(Instant, Duration)>,
    /// Deep scan: bytes read from the drive, bytes still to read, and in all.
    deep_read: u64,
    deep_left: u64,
    deep_work: u64,
    deep_retrying: bool,
    deep_retry_left: u64,
}

pub struct ScanJob {
    pub id: String,
    pub mode: ScanMode,
    pub label: String,
    /// The scanned drive, when the target is a drive or a folder on one.
    pub drive: Option<DriveInfo>,
    started: Instant,
    started_wall: SystemTime,
    inner: Mutex<Inner>,
    files: RwLock<Vec<Found>>,
    device: Mutex<Option<Arc<RawDevice>>>,
    /// Sectors the deep scan could not read, so recovery doesn't try them again.
    unreadable: Mutex<Arc<Ranges>>,
    paused: AtomicBool,
    cancelled: AtomicBool,
}

impl ScanJob {
    pub fn start(target: Target, mode: ScanMode) -> Arc<ScanJob> {
        let (label, drive) = match &target {
            Target::Drive(d) => (d.drive.name.clone(), Some(d.clone())),
            Target::Location { label, folder } => (
                label.clone(),
                folder.as_deref().and_then(drives::containing),
            ),
        };
        let job = Arc::new(ScanJob {
            id: uuid::Uuid::new_v4().simple().to_string(),
            mode,
            label,
            drive,
            started: Instant::now(),
            started_wall: SystemTime::now(),
            inner: Mutex::new(Inner {
                state: ScanState::Running,
                phase: Phase::Starting,
                progress: 0.0,
                bytes_scanned: 0,
                bytes_total: 0,
                counts: Counts::default(),
                warnings: Vec::new(),
                error: None,
                finished: None,
                paused_total: Duration::ZERO,
                paused_since: None,
                deep_since: None,
                deep_read: 0,
                deep_left: 0,
                deep_work: 0,
                deep_retrying: false,
                deep_retry_left: 0,
            }),
            files: RwLock::new(Vec::new()),
            device: Mutex::new(None),
            unreadable: Mutex::new(Arc::default()),
            paused: AtomicBool::new(false),
            cancelled: AtomicBool::new(false),
        });
        let worker = job.clone();
        std::thread::Builder::new()
            .name(format!("scan-{}", &job.id[..8]))
            .spawn(move || {
                let r =
                    std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| worker.run(target)));
                let mut i = worker.inner.lock().unwrap();
                if r.is_err() {
                    i.state = ScanState::Failed;
                    i.error = Some("The scan stopped because of an internal error.".into());
                } else if worker.cancelled.load(Ordering::Relaxed) {
                    i.state = ScanState::Cancelled;
                } else {
                    i.state = ScanState::Done;
                    i.progress = 1.0;
                }
                i.phase = Phase::Finished;
                i.finished = Some(Instant::now());
                if let Some(since) = i.paused_since.take() {
                    i.paused_total += since.elapsed();
                }
            })
            .expect("failed to start scan thread");
        job
    }

    pub fn pause(&self) {
        let mut i = self.inner.lock().unwrap();
        if i.state == ScanState::Running {
            self.paused.store(true, Ordering::Relaxed);
            i.state = ScanState::Paused;
            i.paused_since = Some(Instant::now());
        }
    }

    pub fn resume(&self) {
        let mut i = self.inner.lock().unwrap();
        if i.state == ScanState::Paused {
            self.paused.store(false, Ordering::Relaxed);
            i.state = ScanState::Running;
            if let Some(since) = i.paused_since.take() {
                i.paused_total += since.elapsed();
            }
        }
    }

    pub fn cancel(&self) {
        self.cancelled.store(true, Ordering::Relaxed);
        self.paused.store(false, Ordering::Relaxed);
    }

    pub fn is_finished(&self) -> bool {
        self.inner.lock().unwrap().finished.is_some()
    }

    pub fn status(&self) -> ScanStatus {
        let i = self.inner.lock().unwrap();
        let end = i.finished.unwrap_or_else(Instant::now);
        let paused = i.paused_total + i.paused_since.map_or(Duration::ZERO, |s| s.elapsed());
        let elapsed = end
            .duration_since(self.started)
            .saturating_sub(paused)
            .as_secs_f64();
        let running = i.state == ScanState::Running;
        let (eta, bytes_per_sec) = match i.deep_since {
            // Deep scan: the drive's read speed decides. The Trash and file system
            // passes before it are quick and would make the estimate far too short.
            Some((since, paused_before)) => {
                let active = end
                    .duration_since(since)
                    .saturating_sub(paused.saturating_sub(paused_before))
                    .as_secs_f64();
                // Speed: only bytes actually read (ranges the quick scan found are
                // skipped and take no time). Time left: from the share of the work
                // done, which also counts areas skipped because the drive failed there.
                let rate = (active > 3.0 && i.deep_read > 0).then(|| i.deep_read as f64 / active);
                let done = i.deep_work.saturating_sub(i.deep_left) as f64;
                // Not in the first seconds (too little to go on), nor while
                // retrying damaged areas (their speed can't be foreseen).
                let eta = (running && active > 10.0 && done > 0.0 && !i.deep_retrying)
                    .then(|| i.deep_left as f64 * active / done);
                (eta, rate)
            }
            None => (
                (running && i.progress > 0.02 && elapsed > 2.0)
                    .then(|| elapsed * (1.0 - i.progress) / i.progress),
                None,
            ),
        };
        ScanStatus {
            id: self.id.clone(),
            label: self.label.clone(),
            drive_id: self.drive.as_ref().map(|d| d.drive.id.clone()),
            mode: self.mode,
            state: i.state,
            phase: i.phase,
            progress: i.progress,
            bytes_scanned: i.bytes_scanned,
            bytes_total: i.bytes_total,
            files_found: self.files.read().unwrap().len(),
            counts: i.counts.clone(),
            elapsed_secs: elapsed,
            eta_secs: eta,
            bytes_per_sec,
            retrying: running && i.deep_retrying,
            retry_bytes: i.deep_retry_left,
            started_at: iso_from_system(self.started_wall),
            warnings: i.warnings.clone(),
            error: i.error.clone(),
        }
    }

    pub fn files(&self, offset: usize, limit: usize) -> (Vec<FoundFile>, usize) {
        let f = self.files.read().unwrap();
        let page = f
            .iter()
            .skip(offset)
            .take(limit)
            .map(|x| x.file.clone())
            .collect();
        (page, f.len())
    }

    pub fn get(&self, id: &str) -> Option<Found> {
        let idx: usize = id.parse().ok()?;
        self.files.read().unwrap().get(idx).cloned()
    }

    pub fn device(&self) -> Option<Arc<RawDevice>> {
        self.device.lock().unwrap().clone()
    }

    /// Sectors the deep scan could not read.
    pub fn unreadable(&self) -> Arc<Ranges> {
        self.unreadable.lock().unwrap().clone()
    }

    fn push(&self, mut f: Found) {
        // Never hold both locks at once: `status` takes `inner` and then `files`.
        self.inner.lock().unwrap().counts.add(f.file.category);
        let mut files = self.files.write().unwrap();
        f.file.id = files.len().to_string();
        files.push(f);
    }

    fn warn(&self, w: Warning) {
        let mut i = self.inner.lock().unwrap();
        if !i.warnings.iter().any(|x| x.code == w.code) {
            i.warnings.push(w);
        }
    }

    /// Like `warn`, but replaces an earlier warning with the same code.
    fn replace_warning(&self, w: Warning) {
        let mut i = self.inner.lock().unwrap();
        match i.warnings.iter_mut().find(|x| x.code == w.code) {
            Some(x) => *x = w,
            None => i.warnings.push(w),
        }
    }

    fn set_phase(&self, p: Phase) {
        self.inner.lock().unwrap().phase = p;
    }

    /// Progress only moves forward.
    fn set_progress(&self, p: f64) {
        let mut i = self.inner.lock().unwrap();
        i.progress = i.progress.max(p.clamp(0.0, 0.999));
    }

    fn is_cancelled(&self) -> bool {
        self.cancelled.load(Ordering::Relaxed)
    }

    fn wait_if_paused(&self) {
        while self.paused.load(Ordering::Relaxed) && !self.is_cancelled() {
            std::thread::sleep(Duration::from_millis(150));
        }
    }

    fn open_device(&self, d: &DriveInfo) -> Option<Arc<RawDevice>> {
        if let Some(dev) = self.device() {
            return Some(dev);
        }
        let path = d.device.as_ref()?;
        self.set_phase(Phase::Permission);
        match RawDevice::open(path, Some(d.drive.total_bytes)) {
            Ok(dev) => {
                let dev = Arc::new(dev);
                *self.device.lock().unwrap() = Some(dev.clone());
                Some(dev)
            }
            Err(OpenError::PermissionDenied) => {
                self.warn(if cfg!(windows) {
                    Warning::new(
                        "needs_admin",
                        "Windows only lets administrators read a whole drive. Restart QuiteRecover with “Run as administrator” to scan it fully.",
                    )
                } else {
                    Warning::new(
                        "permission_denied",
                        format!("Access to {} was not allowed, so only the Trash was checked. Scan again and enter your Mac password when asked.", d.drive.name),
                    )
                });
                None
            }
            Err(OpenError::Io(e)) => {
                tracing::warn!(error = %e, device = %path.display(), "cannot open device");
                self.warn(Warning::new(
                    "read_errors",
                    format!(
                        "{} could not be read. Check that it is still connected.",
                        d.drive.name
                    ),
                ));
                None
            }
        }
    }

    fn run(&self, target: Target) {
        let deep = self.mode == ScanMode::Deep;
        let (w_trash, w_fs) = if deep { (0.02, 0.08) } else { (0.1, 0.9) };
        let cancelled = || self.is_cancelled();

        // 1. Trash / Recycle Bin
        self.set_phase(Phase::Trash);
        let (roots, filter_folder) = match &target {
            Target::Drive(d) => (trash::roots_for(d), None),
            Target::Location { folder, .. } => (
                drives::list().iter().flat_map(trash::roots_for).collect(),
                folder.clone(),
            ),
        };
        let filter = trash::Filter {
            folder: filter_folder.as_deref(),
        };
        // Remembered so the file-system pass below doesn't list them a second time.
        let mut from_trash: HashSet<(String, u64)> = HashSet::new();
        // Held back: when the drive itself can be read, its Trash is read from there.
        let mut trash_warnings: Vec<(PathBuf, Warning)> = Vec::new();
        for root in &roots {
            let mut push = |f: Found| {
                from_trash.insert((f.file.name.clone(), f.file.size));
                self.push(f);
            };
            if let Err(w) = trash::scan(root, &filter, &cancelled, &mut push) {
                trash_warnings.push((root.dir.clone(), w));
            }
        }
        self.set_progress(w_trash);
        if self.is_cancelled() {
            return;
        }

        // 2. File system: deleted entries with their names (FAT / exFAT)
        let drive = self.drive.clone();
        let is_drive_target = matches!(target, Target::Drive(_));
        let prefix = match (&target, &drive) {
            (
                Target::Location {
                    folder: Some(f), ..
                },
                Some(d),
            ) => Some(volume_relative(f, &d.mount)),
            _ => None,
        };
        // Shared by two callbacks below, hence the RefCell.
        let claimed = std::cell::RefCell::new(Claimed::default());

        if let Some(d) = drive
            .as_ref()
            .filter(|d| d.fs.quick_scan_supported() && d.deep_scan_possible())
        {
            if let Some(dev) = self.open_device(d) {
                self.set_phase(Phase::FileSystem);
                let mut progress = |p: f64| self.set_progress(w_trash + p * w_fs);
                let mut in_use = |runs: &[(u64, u64)]| {
                    let mut c = claimed.borrow_mut();
                    for &(o, l) in runs {
                        c.add(o, l);
                    }
                };
                let mut out = |h: fsx::FsHit| {
                    {
                        let mut c = claimed.borrow_mut();
                        for &(o, l) in &h.runs {
                            c.add(o, l);
                        }
                    }
                    if h.in_trash && from_trash.contains(&(h.name.clone(), h.size)) {
                        return;
                    }
                    let previewable = is_previewable(&h.name, h.size);
                    self.push(Found {
                        file: FoundFile {
                            id: String::new(),
                            category: Category::from_ext(&ext_of(&h.name)),
                            name: h.name,
                            size: h.size,
                            modified: h.modified,
                            path: Some(h.dir),
                            chance: h.chance,
                            found_via: if h.in_trash {
                                FoundVia::Trash
                            } else {
                                FoundVia::Filesystem
                            },
                            previewable,
                        },
                        source: DataSource::Device { runs: h.runs },
                    });
                };
                let mut ctx = fsx::WalkCtx {
                    dev: &dev,
                    prefix: prefix.as_deref(),
                    cancelled: &cancelled,
                    wait_if_paused: &|| self.wait_if_paused(),
                    progress: &mut progress,
                    out: &mut out,
                    in_use: &mut in_use,
                };
                if fsx::walk(&mut ctx).is_some() {
                    trash_warnings.retain(|(dir, _)| !dir.starts_with(&d.mount));
                } else {
                    tracing::info!("file system not recognized on {}", d.drive.name);
                }
            }
        } else if let (true, Some(d)) = (is_drive_target, drive.as_ref()) {
            if d.drive.kind == DriveKind::Internal && d.fs == FsKind::Apfs {
                self.warn(Warning::new(
                    "encrypted_drive",
                    "Your Mac's internal drive is encrypted and erases deleted files right away, so only files in the Trash can be recovered from it.",
                ));
            } else if !deep {
                self.warn(Warning::new(
                    "quick_limited",
                    format!("A quick scan only checks the Trash on {} drives. Run a deep scan to search the whole drive.", d.drive.file_system),
                ));
            }
        }
        for (_, w) in trash_warnings {
            self.warn(w);
        }
        self.set_progress(w_trash + w_fs);
        if self.is_cancelled() || !deep || !is_drive_target {
            return;
        }

        // 3. Deep scan: the whole drive, sector by sector
        let Some(d) = drive.as_ref().filter(|d| d.deep_scan_possible()) else {
            return;
        };
        let Some(dev) = self.open_device(d) else {
            return;
        };
        self.set_phase(Phase::DeepScan);
        let reported = dev.size();
        if let Some(real) = carve::wraps_at(&dev) {
            tracing::warn!(reported, real, "fake-capacity drive");
            dev.limit_size(real);
            self.warn(Warning::new(
                "fake_capacity",
                format!(
                    "{} is a fake-capacity drive: it reports {}, but its memory really holds {}. Past that it only repeats its start, so the real {} was scanned. Files copied to it beyond that space were never really stored, and no software can bring them back.",
                    d.drive.name,
                    human_bytes(reported),
                    human_bytes(real),
                    human_bytes(real),
                ),
            ));
        }
        let size = dev.size().max(1);
        {
            let mut i = self.inner.lock().unwrap();
            i.bytes_total = dev.size();
            i.deep_since = Some((Instant::now(), i.paused_total));
        }
        let base = w_trash + w_fs;
        let mut carved = 0usize;
        let mut progress = |p: carve::Progress| {
            {
                let mut i = self.inner.lock().unwrap();
                i.bytes_scanned = i.bytes_scanned.max(p.pos);
                i.deep_read = p.read;
                i.deep_left = p.left;
                i.deep_work = p.work;
                i.deep_retrying = p.retrying;
                i.deep_retry_left = p.retry_left;
            }
            let done = if p.work > 0 {
                1.0 - p.left as f64 / p.work as f64
            } else {
                p.pos as f64 / size as f64
            };
            self.set_progress(base + (1.0 - base) * done);
        };
        let mut out = |offset: u64, hit: carve::Hit| {
            let name = carve::carved_name(carved, hit.ext);
            carved += 1;
            self.push(Found {
                file: FoundFile {
                    id: String::new(),
                    category: Category::from_ext(hit.ext),
                    previewable: is_previewable(&name, hit.len),
                    name,
                    size: hit.len,
                    modified: None,
                    path: None,
                    chance: hit.chance,
                    found_via: FoundVia::Carved,
                },
                source: DataSource::Device {
                    runs: vec![(offset, hit.len)],
                },
            });
        };
        let mut stats = carve::run(&mut carve::CarveCtx {
            dev: &dev,
            claimed: &claimed.borrow(),
            cancelled: &cancelled,
            wait_if_paused: &|| self.wait_if_paused(),
            progress: &mut progress,
            out: &mut out,
        });
        {
            let mut i = self.inner.lock().unwrap();
            i.deep_retrying = false;
            i.deep_retry_left = 0;
        }
        *self.unreadable.lock().unwrap() = Arc::new(std::mem::take(&mut stats.bad));
        if stats.disconnected {
            self.replace_warning(Warning::new(
                "disconnected",
                format!(
                    "{} was disconnected during the scan. The files found so far are listed. Connect it again and start a new scan to search the rest.",
                    d.drive.name
                ),
            ));
        } else if stats.unreadable > 0 {
            self.replace_warning(Warning::new(
                "read_errors",
                format!(
                    "{} of {} could not be read even after several tries: those sectors are damaged. Everything else was read. Files that include damaged sectors have a lower chance, and their damaged parts are left empty when recovered.",
                    human_bytes(stats.unreadable),
                    d.drive.name
                ),
            ));
        }
        // Mostly blank: the drive was wiped (full format, TRIM) or never filled.
        // Say so, so an empty result isn't a mystery. Not when most of it
        // couldn't be read: then the blank part says little.
        if !self.is_cancelled()
            && stats.checked > 0
            && stats.unreadable < stats.checked
            && stats.blank * 10 >= stats.checked * 8
        {
            let gb = stats.blank as f64 / 1e9;
            self.warn(Warning::new(
                "blank_space",
                format!(
                    "{:.0}% of the free space on {} ({gb:.1} GB) is blank: it was erased (for example by a full format) or never used. Files that were stored there can't be recovered.",
                    stats.blank as f64 * 100.0 / stats.checked as f64,
                    d.drive.name
                ),
            ));
        }
    }
}

/// `/Volumes/CARD/DCIM` on the volume mounted at `/Volumes/CARD` → `/DCIM`.
fn volume_relative(folder: &std::path::Path, mount: &std::path::Path) -> String {
    let folder = std::fs::canonicalize(folder).unwrap_or_else(|_| folder.to_path_buf());
    let rel = folder.strip_prefix(mount).unwrap_or(&folder);
    let parts: Vec<String> = rel
        .components()
        .filter_map(|c| match c {
            std::path::Component::Normal(s) => Some(s.to_string_lossy().into_owned()),
            _ => None,
        })
        .collect();
    format!("/{}", parts.join("/"))
}
