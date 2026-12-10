//! Deep scan: reads the whole drive and finds files by their content. Works
//! after formatting or when the file system is damaged, but the file names and
//! folders are gone.
//!
//! Reading works like ddrescue, so a weak or failing drive is read as fully as
//! it allows and no area is given up early:
//!
//! 1. The first pass reads everything the drive gives readily. Where it fails
//!    or stalls, a stretch is left for later, so the healthy rest is read
//!    quickly while the drive still works well.
//! 2. The retry pass goes back to every stretch left behind and reads it in
//!    smaller pieces with no time limit, sector by sector next to damage.
//!    Inside a dead area it tests the drive at growing distances to find
//!    where it reads again.
//! 3. Files whose measuring ran into an area not read yet are measured again.
//!
//! In the end only sectors that truly can't be read are missing. Files that
//! contain some of them are kept, with a lower chance.

mod capacity;
mod formats;
mod window;

use std::time::Instant;

use crate::device::{RawDevice, is_gone};
use crate::model::Chance;
use crate::ranges::Ranges;
use crate::util::{align_down, align_up};

pub use capacity::wraps_at;
pub use formats::Hit;

const SECTOR: u64 = 512;
/// First pass: read size.
const CHUNK: usize = 8 * 1024 * 1024;
/// Reads are timed in pieces of this size. Also the retry pass's read size.
const PIECE: usize = 1024 * 1024;
/// Retry pass: read size next to damage.
const BLOCK: u64 = 64 * 1024;
/// A piece is a stall when it takes this many times longer than usual...
const STALL_FACTOR: f64 = 8.0;
/// ...and at least this many seconds.
const MIN_STALL_SECS: f64 = 2.0;
/// First pass: how much to leave for later after trouble. Doubles while the trouble goes on.
const FIRST_SKIP: u64 = 4 * 1024 * 1024;
const MAX_SKIP: u64 = 256 * 1024 * 1024;
/// Retry pass: in a dead area, the drive is tested at growing distances, at most this far apart.
const MAX_PROBE_GAP: u64 = 256 * 1024 * 1024;
/// Sector by sector next to damage: stop after this many unreadable sectors in
/// a row (16 KiB: more than one bad 4 KiB physical sector).
const SCRAPE_GIVE_UP: u32 = 32;
/// Retry pass: back to full-size reads after this many good blocks.
const BLOCKS_BEFORE_PIECES: u32 = 16;

/// Byte ranges already found by the quick scan, so the deep scan doesn't list them twice.
#[derive(Default)]
pub struct Claimed(Ranges);

impl Claimed {
    pub fn add(&mut self, start: u64, len: u64) {
        self.0.add(start, start + len);
    }

    /// If `pos` is inside a claimed range, where that range ends.
    fn covering(&self, pos: u64) -> Option<u64> {
        self.0.covering(pos)
    }

    fn next_start(&self, pos: u64) -> Option<u64> {
        self.0.next_start(pos)
    }

    /// The claimed ranges inside `[0, size)`, with how many claimed bytes come
    /// after each range's start.
    fn merged(&self, size: u64) -> Skips {
        let ranges = self.0.clip(0, size);
        let mut after = vec![0u64; ranges.len() + 1];
        for i in (0..ranges.len()).rev() {
            after[i] = after[i + 1] + (ranges[i].1 - ranges[i].0);
        }
        Skips { ranges, after }
    }
}

/// Claimed bytes the deep scan will skip, to know how much is left to read.
struct Skips {
    ranges: Vec<(u64, u64)>,
    after: Vec<u64>,
}

impl Skips {
    /// Claimed bytes at or after `pos`.
    fn after(&self, pos: u64) -> u64 {
        let i = self.ranges.partition_point(|&(_, end)| end <= pos);
        match self.ranges.get(i) {
            Some(&(start, end)) if start < pos => (end - pos) + self.after[i + 1],
            Some(_) => self.after[i],
            None => 0,
        }
    }
}

/// Bytes from `pos` to the end that the first pass still has to read.
fn unreached(size: u64, skips: &Skips, pos: u64) -> u64 {
    size.saturating_sub(pos).saturating_sub(skips.after(pos))
}

/// How far the deep scan has got.
#[derive(Debug, Clone, Copy)]
pub struct Progress {
    /// Device offset the first pass has reached.
    pub pos: u64,
    /// Bytes actually read from the device (skipped ranges don't count).
    pub read: u64,
    /// Bytes still to read: not reached yet, or left for the retry pass.
    pub left: u64,
    /// Bytes to read in all, so `1 - left / work` is the share done.
    pub work: u64,
    /// Bytes left for the retry pass.
    pub retry_left: u64,
    /// Going back over areas the drive was slow or failed to read.
    pub retrying: bool,
}

pub struct CarveCtx<'a> {
    pub dev: &'a RawDevice,
    pub claimed: &'a Claimed,
    pub cancelled: &'a dyn Fn() -> bool,
    pub wait_if_paused: &'a dyn Fn(),
    pub progress: &'a mut dyn FnMut(Progress),
    /// Called with the start offset and what was found.
    pub out: &'a mut dyn FnMut(u64, Hit),
}

/// What the deep scan saw.
#[derive(Debug, Default)]
pub struct Stats {
    /// Bytes read and checked sector by sector.
    pub checked: u64,
    /// Of those, sectors that were blank (all 0x00 or all 0xFF): erased, or never used.
    pub blank: u64,
    /// Bytes that could not be read even after retrying.
    pub unreadable: u64,
    /// Where those are, so recovering a file doesn't try them again.
    pub bad: Ranges,
    /// The drive was unplugged or switched off during the scan.
    pub disconnected: bool,
}

const ZEROS: [u8; SECTOR as usize] = [0; SECTOR as usize];
const ONES: [u8; SECTOR as usize] = [0xFF; SECTOR as usize];

pub fn run(ctx: &mut CarveCtx) -> Stats {
    let mut c = Carver::new(ctx);
    c.first_pass();
    if !c.stopped() {
        c.retry_pass();
    }
    if !c.stopped() {
        c.remeasure();
    }
    c.finish()
}

/// Names carved files like `FILE00042.jpg`.
pub fn carved_name(index: usize, ext: &str) -> String {
    format!("FILE{:05}.{ext}", index + 1)
}

/// The drive's usual speed, to tell a stall from a drive that is slow everywhere.
#[derive(Default)]
struct Pace {
    /// Seconds a piece usually takes.
    typical: Option<f64>,
}

impl Pace {
    /// Whether a piece that took `secs` is a stall.
    fn stalled(&mut self, secs: f64) -> bool {
        let Some(t) = self.typical else {
            self.typical = Some(secs);
            return false;
        };
        let limit = (t * STALL_FACTOR).max(MIN_STALL_SECS);
        // Slow pieces count too, a little: a drive slow everywhere is slow, not failing.
        self.typical = Some(t * 0.9 + secs.min(limit) * 0.1);
        secs > limit
    }
}

enum Trouble {
    Stalled,
    Failed,
    Gone,
}

/// Reads the chunk at `pos` piece by piece. Stops early, returning what was
/// read, when a piece fails or stalls.
fn read_chunk(
    dev: &RawDevice,
    pos: u64,
    buf: &mut [u8],
    pace: &mut Pace,
) -> (usize, Option<Trouble>) {
    let mut n = 0;
    while n < buf.len() {
        let want = (buf.len() - n).min(PIECE);
        let started = Instant::now();
        match dev.read_at(pos + n as u64, &mut buf[n..n + want]) {
            Ok(0) => break,
            Ok(k) => {
                n += k;
                let secs = started.elapsed().as_secs_f64();
                if pace.stalled(secs) {
                    tracing::warn!(
                        offset = pos + n as u64,
                        secs,
                        "very slow read, retrying later"
                    );
                    return (n, Some(Trouble::Stalled));
                }
                if k < want {
                    break; // End of the device.
                }
            }
            Err(e) if is_gone(&e) => {
                tracing::warn!(offset = pos + n as u64, error = %e, "drive disconnected");
                return (n, Some(Trouble::Gone));
            }
            Err(e) => {
                tracing::warn!(offset = pos + n as u64, error = %e, "read failed, retrying later");
                return (n, Some(Trouble::Failed));
            }
        }
    }
    (n, None)
}

fn lower(c: Chance) -> Chance {
    match c {
        Chance::Excellent => Chance::Good,
        Chance::Good | Chance::Poor => Chance::Poor,
    }
}

struct Carver<'r, 'a> {
    ctx: &'r mut CarveCtx<'a>,
    size: u64,
    skips: Skips,
    work: u64,
    /// Left for the retry pass.
    pending: Ranges,
    /// Could not be read even after retrying.
    bad: Ranges,
    /// Files found by this scan, so a retry doesn't list what is inside them.
    found: Ranges,
    /// Files whose measuring ran into an area not read yet: measured again at the end.
    deferred: Vec<(u64, formats::Kind)>,
    checked: u64,
    blank: u64,
    read: u64,
    /// How far the first pass has got.
    reached: u64,
    retrying: bool,
    gone: bool,
}

impl<'r, 'a> Carver<'r, 'a> {
    fn new(ctx: &'r mut CarveCtx<'a>) -> Self {
        let size = ctx.dev.size();
        let skips = ctx.claimed.merged(size);
        let work = size - skips.after(0);
        Self {
            ctx,
            size,
            skips,
            work,
            pending: Ranges::default(),
            bad: Ranges::default(),
            found: Ranges::default(),
            deferred: Vec::new(),
            checked: 0,
            blank: 0,
            read: 0,
            reached: 0,
            retrying: false,
            gone: false,
        }
    }

    fn stopped(&self) -> bool {
        self.gone || (self.ctx.cancelled)()
    }

    /// Waits while the scan is paused. True when the scan must end.
    fn pause_point(&self) -> bool {
        (self.ctx.wait_if_paused)();
        self.stopped()
    }

    fn report(&mut self) {
        let retry_left = self.pending.total();
        let p = Progress {
            pos: self.reached,
            read: self.read,
            left: unreached(self.size, &self.skips, self.reached) + retry_left,
            work: self.work,
            retry_left,
            retrying: self.retrying,
        };
        (self.ctx.progress)(p);
    }

    /// If `pos` holds a file already known (from the quick scan or found
    /// here), where that file ends.
    fn taken(&self, pos: u64) -> Option<u64> {
        self.ctx.claimed.covering(pos).max(self.found.covering(pos))
    }

    fn next_taken(&self, pos: u64) -> Option<u64> {
        match (self.ctx.claimed.next_start(pos), self.found.next_start(pos)) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        }
    }

    fn leave_for_later(&mut self, from: u64, to: u64) {
        let mut p = from;
        while p < to {
            if let Some(e) = self.taken(p) {
                p = align_up(e, SECTOR);
                continue;
            }
            let next = self.next_taken(p).map_or(to, |s| s.min(to));
            self.pending.add(p, next);
            p = next;
        }
    }

    fn settled(&mut self, from: u64, to: u64) {
        self.pending.remove(from, to);
    }

    fn unreadable(&mut self, from: u64, to: u64) {
        self.pending.remove(from, to);
        self.bad.add(from, to);
    }

    // ---------- Finding files ----------

    /// Searches `buf`, read from `start`, for files. Returns where to go on
    /// from: the end of `buf`, or further when a file found reaches past it.
    fn carve(&mut self, start: u64, buf: &[u8]) -> u64 {
        let end = start + buf.len() as u64;
        let mut at = start;
        while at + 32 <= end {
            if let Some(e) = self.taken(at) {
                at = align_up(e, SECTOR);
                continue;
            }
            let i = (at - start) as usize;
            if let Some(sector) = buf.get(i..i + SECTOR as usize) {
                self.checked += SECTOR;
                if sector == ZEROS || sector == ONES {
                    self.blank += SECTOR;
                    at += SECTOR;
                    continue;
                }
            }
            if let Some(kind) = formats::detect(&buf[i..i + 32])
                && let Some(len) = self.measure(at, kind, false)
            {
                at = align_up(at + len, SECTOR);
                continue;
            }
            at += SECTOR;
        }
        at.max(end)
    }

    /// Measures the file of `kind` that starts at `at` and reports it. Returns
    /// its length when it is one. A file that runs into an area not read yet
    /// is measured again at the end (`last`), when all that can be read has been.
    fn measure(&mut self, at: u64, kind: formats::Kind, last: bool) -> Option<u64> {
        let dev = self.ctx.dev;
        let retry_left = self.pending.total();
        let (size, reached, work, before, retrying) =
            (self.size, self.reached, self.work, self.read, self.retrying);
        let skips = &self.skips;
        let progress = &mut *self.ctx.progress;
        let mut report = |pos: u64, loaded: u64| {
            let pos = pos.clamp(reached, size);
            progress(Progress {
                pos,
                read: before + loaded,
                left: unreached(size, skips, pos) + retry_left,
                work,
                retry_left,
                retrying,
            });
        };
        let mut w = window::Window::new(dev, at)
            .holes(&self.pending, &self.bad)
            .on_read(&mut report);
        let hit = formats::measure(kind, &mut w);
        let damaged = match &hit {
            Some(h) => w.damaged_in(h.len),
            None => w.damaged() as u64,
        };
        let (loaded, gone) = (w.loaded(), w.gone());
        drop(w);
        self.read += loaded;
        self.gone |= gone;

        if damaged > 0 && !last && !gone {
            self.deferred.push((at, kind));
            if let Some(h) = &hit {
                self.found.add(at, at + h.len);
            }
            return hit.map(|h| h.len);
        }
        let mut hit = hit?;
        if damaged > 0 {
            hit.chance = lower(hit.chance);
        }
        let len = hit.len;
        self.found.add(at, at + len);
        (self.ctx.out)(at, hit);
        Some(len)
    }

    // ---------- Pass 1: read what reads readily ----------

    fn first_pass(&mut self) {
        let dev = self.ctx.dev;
        let mut buf = vec![0u8; CHUNK];
        let mut pace = Pace::default();
        // While in trouble: how much was left for later last time.
        let mut skip = 0u64;
        let mut pos = 0u64;
        while pos < self.size {
            if self.pause_point() {
                return;
            }
            if let Some(end) = self.ctx.claimed.covering(pos) {
                pos = align_up(end, SECTOR);
                continue;
            }
            let len = (CHUNK as u64).min(self.size - pos) as usize;
            let (n, trouble) = read_chunk(dev, pos, &mut buf[..len], &mut pace);
            self.read += n as u64;
            let stopped_at = pos + n as u64;
            if n > 0 {
                pos = self.carve(pos, &buf[..n]);
            }
            match trouble {
                None if n == 0 => break,
                None => skip = 0,
                Some(Trouble::Gone) => {
                    self.gone = true;
                    return;
                }
                Some(Trouble::Stalled | Trouble::Failed) => {
                    // Leave the area for the retry pass and read on further
                    // away, where the drive may work well.
                    skip = if skip == 0 {
                        FIRST_SKIP
                    } else {
                        (skip * 2).min(MAX_SKIP)
                    };
                    let from = pos.max(stopped_at);
                    let to = (from + skip).min(self.size);
                    self.leave_for_later(from, to);
                    pos = to;
                }
            }
            self.reached = pos.min(self.size);
            self.report();
        }
        self.reached = self.size;
    }

    // ---------- Pass 2: go back for everything left behind ----------

    fn retry_pass(&mut self) {
        if self.pending.is_empty() {
            return;
        }
        tracing::info!(
            bytes = self.pending.total(),
            "retrying areas left for later"
        );
        self.retrying = true;
        self.report();
        while let Some((a, b)) = self.pending.first() {
            if self.pause_point() {
                return;
            }
            self.settle(a, b);
            if self.stopped() {
                return;
            }
            self.pending.remove(a, b);
            self.report();
        }
        tracing::info!(unreadable = self.bad.total(), "retry pass done");
    }

    /// Reads `[a, b)` as fully as the drive allows.
    fn settle(&mut self, a: u64, b: u64) {
        let mut pos = a;
        while pos < b && !self.stopped() {
            let Some(dead_from) = self.sweep(pos, b) else {
                return;
            };
            pos = self.find_readable(dead_from, b);
        }
    }

    /// Reads forward from `pos` to `b`, in smaller pieces after a failure and
    /// sector by sector in a block that fails. Returns `Some(offset)` when the
    /// drive stopped reading: everything just before `offset` is unreadable.
    fn sweep(&mut self, mut pos: u64, b: u64) -> Option<u64> {
        let dev = self.ctx.dev;
        let mut buf = vec![0u8; PIECE];
        // Above zero: reading in blocks, this many more before full pieces again.
        let mut blocks = 0u32;
        while pos < b {
            if self.pause_point() {
                return None;
            }
            if let Some(e) = self.taken(pos) {
                let e = align_up(e, SECTOR).min(b);
                self.settled(pos, e);
                pos = e;
                continue;
            }
            let step = if blocks > 0 { BLOCK } else { PIECE as u64 };
            let len = step.min(b - pos) as usize;
            match dev.read_at(pos, &mut buf[..len]) {
                Ok(0) => {
                    self.settled(pos, b);
                    return None;
                }
                Ok(n) => {
                    self.read += n as u64;
                    blocks = blocks.saturating_sub(1);
                    let next = self.carve(pos, &buf[..n]);
                    self.settled(pos, next);
                    pos = next;
                }
                Err(e) if is_gone(&e) => {
                    self.gone = true;
                    return None;
                }
                Err(_) if blocks == 0 && len as u64 > BLOCK => blocks = BLOCKS_BEFORE_PIECES,
                Err(_) => {
                    let block = &mut buf[..len];
                    let dead = self.scrape(pos, block);
                    if self.gone {
                        return None;
                    }
                    let end = pos + len as u64;
                    let next = self.carve(pos, block);
                    self.settled(pos, end);
                    if dead {
                        return Some(end);
                    }
                    pos = next;
                    blocks = BLOCKS_BEFORE_PIECES;
                }
            }
            self.reached = self.size;
            self.report();
        }
        None
    }

    /// Reads `buf` at `pos` sector by sector. Sectors that fail stay zeros and
    /// are marked unreadable. True when the block ends in unreadable sectors.
    fn scrape(&mut self, pos: u64, buf: &mut [u8]) -> bool {
        let dev = self.ctx.dev;
        let sector = dev.sector() as usize;
        let mut fails = 0u32;
        let mut i = 0;
        while i < buf.len() {
            let len = sector.min(buf.len() - i);
            let at = pos + i as u64;
            match dev.read_at(at, &mut buf[i..i + len]) {
                Ok(n) => {
                    self.read += n as u64;
                    buf[i + n..i + len].fill(0);
                    fails = 0;
                }
                Err(e) if is_gone(&e) => {
                    self.gone = true;
                    return true;
                }
                Err(_) => {
                    buf[i..i + len].fill(0);
                    self.bad.add(at, at + len as u64);
                    fails += 1;
                    if fails >= SCRAPE_GIVE_UP {
                        // The rest of the block is dead too.
                        buf[i + len..].fill(0);
                        self.bad.add(at + len as u64, pos + buf.len() as u64);
                        return true;
                    }
                }
            }
            i += len;
        }
        fails > 0
    }

    /// Whether the sector at `pos` reads. `None`: the drive is gone.
    fn readable(&mut self, pos: u64) -> Option<bool> {
        let dev = self.ctx.dev;
        let mut s = vec![0u8; dev.sector() as usize];
        match dev.read_at(pos, &mut s) {
            Ok(n) => {
                self.read += n as u64;
                Some(n > 0)
            }
            Err(e) if is_gone(&e) => {
                self.gone = true;
                None
            }
            Err(_) => Some(false),
        }
    }

    /// `from` follows unreadable sectors. Finds where in `[from, b)` the drive
    /// reads again, marks what lies before as unreadable and returns that
    /// place, or `b` if the drive doesn't read again before it.
    fn find_readable(&mut self, from: u64, b: u64) -> u64 {
        // Everything before `lo` is unreadable.
        let mut lo = from;
        let mut gap = 0u64;
        // Test at growing distances until a sector reads.
        let mut hi = b;
        while lo < b {
            if self.pause_point() {
                return b;
            }
            let probe = (lo + gap).min(align_down(b - 1, SECTOR)).max(lo);
            match self.readable(probe) {
                Some(true) => {
                    hi = probe;
                    break;
                }
                Some(false) => {
                    lo = probe + SECTOR;
                    gap = if gap == 0 {
                        BLOCK
                    } else {
                        (gap * 2).min(MAX_PROBE_GAP)
                    };
                }
                None => return b,
            }
            self.reached = self.size;
            self.report();
        }
        if hi >= b {
            self.unreadable(from, b);
            return b;
        }
        // Then narrow down where reading starts again.
        while hi - lo > BLOCK {
            if self.pause_point() {
                return b;
            }
            let mid = lo + align_down((hi - lo) / 2, SECTOR);
            match self.readable(mid) {
                Some(true) => hi = mid,
                Some(false) => lo = mid + SECTOR,
                None => return b,
            }
        }
        self.unreadable(from, lo);
        self.scrape_back(lo, hi);
        hi
    }

    /// Reads `[lo, hi)`, which ends where the drive reads again, sector by
    /// sector from the end back to where the damage begins.
    fn scrape_back(&mut self, lo: u64, hi: u64) {
        if lo >= hi {
            return;
        }
        let dev = self.ctx.dev;
        let sector = dev.sector();
        let mut data = vec![0u8; (hi - lo) as usize];
        let mut p = hi;
        let mut fails = 0u32;
        // The lowest sector that read.
        let mut first = hi;
        while p > lo {
            let s = p.saturating_sub(sector).max(lo);
            let part = &mut data[(s - lo) as usize..(p - lo) as usize];
            match dev.read_at(s, part) {
                Ok(n) if n > 0 => {
                    self.read += n as u64;
                    fails = 0;
                    first = s;
                }
                Err(e) if is_gone(&e) => {
                    self.gone = true;
                    return;
                }
                _ => {
                    part.fill(0);
                    self.bad.add(s, p);
                    fails += 1;
                    if fails >= SCRAPE_GIVE_UP {
                        break;
                    }
                }
            }
            p = s;
        }
        self.unreadable(lo, first);
        self.settled(lo, hi);
        if first < hi {
            self.carve(first, &data[(first - lo) as usize..]);
        }
    }

    // ---------- Pass 3: measure again what ran into unread areas ----------

    fn remeasure(&mut self) {
        for (at, kind) in std::mem::take(&mut self.deferred) {
            if self.pause_point() {
                return;
            }
            self.measure(at, kind, true);
        }
    }

    fn finish(self) -> Stats {
        Stats {
            checked: self.checked,
            blank: self.blank,
            unreadable: self.bad.amount_in(0, self.size),
            bad: self.bad,
            disconnected: self.gone,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn claimed_bytes_after_a_position() {
        let mut c = Claimed::default();
        c.add(100, 50); // 100..150
        c.add(120, 50); // overlaps: 100..170
        c.add(1000, 10); // 1000..1010
        c.add(5000, 100); // past the end: ignored
        let s = c.merged(2000);
        assert_eq!(s.after(0), 80);
        assert_eq!(s.after(100), 80);
        assert_eq!(s.after(160), 20);
        assert_eq!(s.after(170), 10);
        assert_eq!(s.after(1005), 5);
        assert_eq!(s.after(1010), 0);
    }

    const MB: u64 = 1024 * 1024;

    /// A JPEG of `len` bytes that the deep scan measures by its markers.
    fn jpeg(len: usize, seed: u8) -> Vec<u8> {
        let mut v = vec![0xFF, 0xD8, 0xFF, 0xE0, 0, 16];
        v.extend(b"JFIF\0\x01\x01\0\0\x01\0\x01\0\0");
        v.extend([0xFF, 0xDA, 0, 8, 1, 1, 0, 0, 0x3F, 0]);
        let mut x = seed as u32;
        while v.len() < len - 2 {
            x = x.wrapping_mul(1_103_515_245).wrapping_add(12_345);
            v.push(1 + ((x >> 16) % 0xFE) as u8); // never 0x00 or 0xFF
        }
        v.extend([0xFF, 0xD9]);
        v
    }

    fn place(image: &mut [u8], at: u64, data: &[u8]) {
        image[at as usize..at as usize + data.len()].copy_from_slice(data);
    }

    /// Deep-scans `image` on a drive with `faults`.
    fn scan(test: &str, image: &[u8], faults: crate::device::Faults) -> (Vec<(u64, Hit)>, Stats) {
        let path = std::env::temp_dir().join(format!("qr-carve-{test}-{}", std::process::id()));
        std::fs::write(&path, image).unwrap();
        let dev = RawDevice::open(&path, None).unwrap();
        dev.inject(faults);
        let claimed = Claimed::default();
        let mut hits = Vec::new();
        let mut last = None;
        let stats = run(&mut CarveCtx {
            dev: &dev,
            claimed: &claimed,
            cancelled: &|| false,
            wait_if_paused: &|| {},
            progress: &mut |p| last = Some(p),
            out: &mut |at, h| hits.push((at, h)),
        });
        std::fs::remove_file(path).ok();
        if !stats.disconnected {
            // Nothing is left to read at the end.
            assert_eq!(last.map(|p| p.retry_left), Some(0));
        }
        hits.sort_by_key(|h| h.0);
        (hits, stats)
    }

    fn found(hits: &[(u64, Hit)]) -> Vec<(u64, u64, Chance)> {
        hits.iter().map(|(at, h)| (*at, h.len, h.chance)).collect()
    }

    #[test]
    fn reads_everything_around_a_bad_area() {
        let mut img = vec![0u8; 64 * MB as usize];
        let a = jpeg(100_000, 1);
        // Runs right through the bad area.
        let b = jpeg((MB + 200 * 1024) as usize, 2);
        // Lies where the first pass leaves the area after the damage for later.
        let c = jpeg(150_000, 3);
        let d = jpeg(120_000, 4);
        place(&mut img, 5 * MB, &a);
        place(&mut img, 20 * MB - 64 * 1024, &b);
        place(&mut img, 22 * MB, &c);
        place(&mut img, 40 * MB, &d);
        let faults = crate::device::Faults {
            bad: vec![(20 * MB, 21 * MB)],
            gone_at: None,
        };
        let (hits, stats) = scan("bad-area", &img, faults);
        assert_eq!(
            found(&hits),
            vec![
                (5 * MB, a.len() as u64, Chance::Excellent),
                (20 * MB - 64 * 1024, b.len() as u64, Chance::Good),
                (22 * MB, c.len() as u64, Chance::Excellent),
                (40 * MB, d.len() as u64, Chance::Excellent),
            ]
        );
        // Only the sectors that really fail are lost.
        assert_eq!(stats.unreadable, MB);
        assert_eq!(
            stats.bad.iter().collect::<Vec<_>>(),
            vec![(20 * MB, 21 * MB)]
        );
    }

    #[test]
    fn finds_small_bad_spots_exactly() {
        let mut img = vec![0u8; 32 * MB as usize];
        let a = jpeg(3 * MB as usize, 5);
        place(&mut img, 8 * MB, &a);
        // Two bad 4 KiB sectors inside the file.
        let faults = crate::device::Faults {
            bad: vec![(9 * MB, 9 * MB + 4096), (10 * MB + 8192, 10 * MB + 12288)],
            gone_at: None,
        };
        let (hits, stats) = scan("bad-spots", &img, faults);
        assert_eq!(found(&hits), vec![(8 * MB, a.len() as u64, Chance::Good)]);
        assert_eq!(stats.unreadable, 8192);
    }

    #[test]
    fn a_dead_end_of_the_drive_is_unreadable() {
        let mut img = vec![0u8; 64 * MB as usize];
        let a = jpeg(100_000, 6);
        place(&mut img, 10 * MB, &a);
        let faults = crate::device::Faults {
            bad: vec![(48 * MB, 64 * MB)],
            gone_at: None,
        };
        let (hits, stats) = scan("dead-end", &img, faults);
        assert_eq!(
            found(&hits),
            vec![(10 * MB, a.len() as u64, Chance::Excellent)]
        );
        assert_eq!(stats.unreadable, 16 * MB);
    }

    #[test]
    fn readable_data_after_a_long_dead_area_is_found() {
        let mut img = vec![0u8; 96 * MB as usize];
        let a = jpeg(200_000, 7);
        place(&mut img, 80 * MB, &a);
        let faults = crate::device::Faults {
            bad: vec![(16 * MB, 70 * MB)],
            gone_at: None,
        };
        let (hits, stats) = scan("dead-middle", &img, faults);
        assert_eq!(
            found(&hits),
            vec![(80 * MB, a.len() as u64, Chance::Excellent)]
        );
        assert_eq!(stats.unreadable, 54 * MB);
    }

    #[test]
    fn stops_when_the_drive_is_unplugged() {
        let mut img = vec![0u8; 64 * MB as usize];
        let a = jpeg(100_000, 8);
        place(&mut img, 10 * MB, &a);
        let faults = crate::device::Faults {
            bad: vec![],
            gone_at: Some(30 * MB),
        };
        let (hits, stats) = scan("unplugged", &img, faults);
        assert!(stats.disconnected);
        assert_eq!(
            found(&hits),
            vec![(10 * MB, a.len() as u64, Chance::Excellent)]
        );
    }

    #[test]
    fn a_slow_drive_is_not_a_stalled_one() {
        let mut p = Pace::default();
        // Every piece takes 3 s: slow, but that's this drive's pace.
        assert!((0..20).all(|_| !p.stalled(3.0)));
        let mut p = Pace::default();
        // A fast drive that suddenly takes 5 s: a stall.
        assert!((0..20).all(|_| !p.stalled(0.01)));
        assert!(p.stalled(5.0));
    }
}
