//! Deep scan: reads the whole drive sector by sector and finds files by their
//! content. Works after formatting or when the file system is damaged, but the
//! file names and folders are gone.

mod formats;
mod window;

use std::collections::BTreeMap;
use std::time::{Duration, Instant};

use crate::device::RawDevice;
use crate::util::align_up;

pub use formats::Hit;

const SECTOR: u64 = 512;
const CHUNK: usize = 8 * 1024 * 1024;

/// Chunks are read in pieces of this size, each one timed.
const PIECE: usize = 1024 * 1024;
/// A healthy drive reads a piece in a few milliseconds, even over USB 2.
/// Slower than this, the drive is failing there (or the area doesn't really
/// exist, as on fake-capacity USB sticks). Also used for the small test read
/// that decides whether the drive works again after a bad area.
const SLOW_PIECE: Duration = Duration::from_secs(2);
/// How far to skip in a bad area: doubles each time, like ddrescue.
const FIRST_SKIP: u64 = 32 * 1024 * 1024;
const MAX_SKIP: u64 = 1024 * 1024 * 1024;

/// Byte ranges already found by the quick scan, so the deep scan doesn't list them twice.
#[derive(Default)]
pub struct Claimed(BTreeMap<u64, u64>);

impl Claimed {
    pub fn add(&mut self, start: u64, len: u64) {
        let end = start + len;
        let e = self.0.entry(start).or_insert(end);
        *e = (*e).max(end);
    }

    /// If `pos` is inside a claimed range, where that range ends.
    fn covering(&self, pos: u64) -> Option<u64> {
        self.0
            .range(..=pos)
            .next_back()
            .and_then(|(_, &end)| (end > pos).then_some(end))
    }

    /// The claimed ranges inside `[0, size)`, merged and sorted, with how many
    /// claimed bytes come after each range's start.
    fn merged(&self, size: u64) -> Skips {
        let mut ranges: Vec<(u64, u64)> = Vec::new();
        for (&start, &end) in &self.0 {
            let end = end.min(size);
            if start >= end {
                continue;
            }
            match ranges.last_mut() {
                Some((_, e)) if start <= *e => *e = (*e).max(end),
                _ => ranges.push((start, end)),
            }
        }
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

/// How far the deep scan has got.
#[derive(Debug, Clone, Copy)]
pub struct Progress {
    /// Device offset reached.
    pub pos: u64,
    /// Bytes actually read from the device (skipped ranges don't count).
    pub read: u64,
    /// Bytes still to read.
    pub left: u64,
    /// Bytes to read in all, so `1 - left / work` is the share done.
    pub work: u64,
    /// Skipping an area the drive can't read (or reads extremely slowly).
    pub skipping: bool,
}

/// Reads the chunk at `pos` piece by piece. Stops early, returning what was
/// read and `true`, when a piece fails or is very slow.
fn read_chunk(dev: &RawDevice, pos: u64, buf: &mut [u8]) -> (std::io::Result<usize>, bool) {
    let mut n = 0;
    while n < buf.len() {
        let want = (buf.len() - n).min(PIECE);
        let started = Instant::now();
        match dev.read_at(pos + n as u64, &mut buf[n..n + want]) {
            Ok(0) => break,
            Ok(k) => {
                n += k;
                if started.elapsed() > SLOW_PIECE {
                    let secs = started.elapsed().as_secs_f32();
                    tracing::warn!(offset = pos + n as u64, secs, "very slow read");
                    return (Ok(n), true);
                }
                if k < want {
                    break; // End of the device.
                }
            }
            Err(e) if n > 0 => {
                tracing::warn!(offset = pos + n as u64, error = %e, "read failed");
                return (Ok(n), true);
            }
            Err(e) => return (Err(e), true),
        }
    }
    (Ok(n), false)
}

pub struct CarveCtx<'a> {
    pub dev: &'a RawDevice,
    pub claimed: &'a Claimed,
    pub cancelled: &'a dyn Fn() -> bool,
    pub wait_if_paused: &'a dyn Fn(),
    pub progress: &'a mut dyn FnMut(Progress),
    /// Called with the start offset and what was found.
    pub out: &'a mut dyn FnMut(u64, Hit),
    /// Called when a part of the drive could not be read.
    pub read_error: &'a mut dyn FnMut(u64),
}

/// What the deep scan saw.
#[derive(Debug, Default, Clone, Copy)]
pub struct Stats {
    /// Bytes read and checked sector by sector.
    pub checked: u64,
    /// Of those, sectors that were blank (all 0x00 or all 0xFF): erased, or never used.
    pub blank: u64,
    /// Bytes skipped because the drive failed or was extremely slow there.
    pub unreadable: u64,
}

const ZEROS: [u8; SECTOR as usize] = [0; SECTOR as usize];
const ONES: [u8; SECTOR as usize] = [0xFF; SECTOR as usize];

pub fn run(ctx: &mut CarveCtx) -> Stats {
    let mut stats = Stats::default();
    let dev = ctx.dev;
    let size = dev.size();
    let skips = ctx.claimed.merged(size);
    let work = size - skips.after(0);
    let left = |pos: u64| size.saturating_sub(pos).saturating_sub(skips.after(pos));
    let mut buf = vec![0u8; CHUNK];
    let mut pos = 0u64;
    let mut read = 0u64;
    // Set while in a bad area: how far the next skip goes.
    let mut skip: Option<u64> = None;

    while pos < size {
        (ctx.wait_if_paused)();
        if (ctx.cancelled)() {
            return stats;
        }
        if let Some(end) = ctx.claimed.covering(pos) {
            pos = align_up(end, SECTOR);
            continue;
        }
        if let Some(jump) = skip {
            let started = Instant::now();
            let probe = dev.read_at(pos, &mut buf[..PIECE]);
            if let Ok(n) = probe {
                read += n as u64;
            }
            if matches!(probe, Ok(n) if n > 0) && started.elapsed() < SLOW_PIECE {
                skip = None; // Reads well again: back to normal.
            } else {
                let end = (pos + jump).min(size);
                stats.unreadable += end - pos;
                (ctx.read_error)(pos);
                pos = end;
                skip = Some((jump * 2).min(MAX_SKIP));
                (ctx.progress)(Progress {
                    pos,
                    read,
                    left: left(pos),
                    work,
                    skipping: true,
                });
                continue;
            }
        }
        let (result, trouble) = read_chunk(dev, pos, &mut buf);
        let n = match result {
            Ok(0) => break,
            Ok(n) => n,
            Err(e) => {
                // Bad sectors: skip this chunk, then check the drive before reading on.
                tracing::warn!(offset = pos, error = %e, "read failed");
                let end = (pos + CHUNK as u64).min(size);
                stats.unreadable += end - pos;
                (ctx.read_error)(pos);
                pos = end;
                skip = Some(FIRST_SKIP);
                (ctx.progress)(Progress {
                    pos,
                    read,
                    left: left(pos),
                    work,
                    skipping: true,
                });
                continue;
            }
        };
        if trouble {
            // What was read is fine and gets searched; then check the drive
            // before reading on.
            skip = Some(FIRST_SKIP);
        }
        read += n as u64;
        let chunk_end = pos + n as u64;
        let mut next = chunk_end;
        let mut at = pos;
        while at + 32 <= chunk_end {
            if let Some(end) = ctx.claimed.covering(at) {
                at = align_up(end, SECTOR);
                continue;
            }
            let i = (at - pos) as usize;
            if let Some(sector) = buf.get(i..i + SECTOR as usize) {
                stats.checked += SECTOR;
                if sector == ZEROS || sector == ONES {
                    stats.blank += SECTOR;
                    at += SECTOR;
                    continue;
                }
            }
            if let Some(kind) = formats::detect(&buf[i..i + 32]) {
                let measured = {
                    let progress = &mut *ctx.progress;
                    let before = read;
                    let mut report = |reached: u64, loaded: u64| {
                        let p = reached.clamp(at, size);
                        progress(Progress {
                            pos: p,
                            read: before + loaded,
                            left: left(p),
                            work,
                            skipping: false,
                        });
                    };
                    let mut w = window::Window::new(dev, at).on_read(&mut report);
                    let hit = formats::measure(kind, &mut w);
                    read += w.loaded();
                    hit
                };
                if let Some(hit) = measured {
                    let after = align_up(at + hit.len, SECTOR);
                    (ctx.out)(at, hit);
                    if after >= chunk_end {
                        next = after;
                        break;
                    }
                    at = after;
                    continue;
                }
            }
            at += SECTOR;
        }
        // A claimed range may reach past this chunk: continue after it.
        pos = next.max(at);
        let p = pos.min(size);
        (ctx.progress)(Progress {
            pos: p,
            read,
            left: left(p),
            work,
            skipping: skip.is_some(),
        });
    }
    stats
}

/// Names carved files like `FILE00042.jpg`.
pub fn carved_name(index: usize, ext: &str) -> String {
    format!("FILE{:05}.{ext}", index + 1)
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
}
