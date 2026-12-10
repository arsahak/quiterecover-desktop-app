//! Cached random access to the device, relative to where a carved file starts.
//!
//! Parts of the drive that can't be read (or are left for the deep scan's
//! retry pass) read as zeros, and the window remembers where it put them, so
//! a file that runs into damage is still measured and then marked as damaged.

use crate::device::{RawDevice, is_gone};
use crate::ranges::Ranges;
use crate::util::align_down;

const WINDOW: usize = 1 << 20;

pub struct Window<'a> {
    dev: &'a RawDevice,
    base: u64,
    /// Device offset where reading stops.
    end: u64,
    cache_off: u64,
    cache: Vec<u8>,
    /// Bytes read from the device so far.
    loaded: u64,
    /// Called after each read with the device offset reached and `loaded`, so
    /// the scan shows progress while a large file is being measured.
    on_read: Option<&'a mut dyn FnMut(u64, u64)>,
    /// Areas not to read: known to be unreadable, or not read yet.
    holes: Option<(&'a Ranges, &'a Ranges)>,
    /// Device ranges that read as zeros because they couldn't be read.
    filled: Ranges,
    gone: bool,
}

impl<'a> Window<'a> {
    pub fn new(dev: &'a RawDevice, base: u64) -> Self {
        Self {
            dev,
            base,
            end: dev.size(),
            cache_off: 0,
            cache: Vec::new(),
            loaded: 0,
            on_read: None,
            holes: None,
            filled: Ranges::default(),
            gone: false,
        }
    }

    pub fn on_read(mut self, f: &'a mut dyn FnMut(u64, u64)) -> Self {
        self.on_read = Some(f);
        self
    }

    /// Reads nothing in these areas: they read as zeros.
    pub fn holes(mut self, a: &'a Ranges, b: &'a Ranges) -> Self {
        self.holes = Some((a, b));
        self
    }

    /// Bytes read from the device so far.
    pub fn loaded(&self) -> u64 {
        self.loaded
    }

    /// Bytes from the file start to the end of the device.
    pub fn limit(&self) -> u64 {
        self.end.saturating_sub(self.base)
    }

    /// Whether any bytes were zeros put in for unreadable areas.
    pub fn damaged(&self) -> bool {
        !self.filled.is_empty()
    }

    /// Bytes of `[0, len)` from the file start that are zeros put in for unreadable areas.
    pub fn damaged_in(&self, len: u64) -> u64 {
        self.filled.amount_in(self.base, self.base + len)
    }

    /// The drive was unplugged while reading.
    pub fn gone(&self) -> bool {
        self.gone
    }

    /// Makes sure `[abs, abs + need)` is cached (or as much as exists).
    fn ensure(&mut self, abs: u64, need: usize) -> bool {
        let have =
            abs >= self.cache_off && abs + need as u64 <= self.cache_off + self.cache.len() as u64;
        if have {
            return true;
        }
        if self.gone {
            return false;
        }
        let start = align_down(abs, 4096);
        let stop = (start + WINDOW.max(need + 8192) as u64).min(self.end);
        if start >= stop {
            return false;
        }
        let mut v = vec![0u8; (stop - start) as usize];
        let mut skip = Ranges::default();
        if let Some((a, b)) = self.holes {
            for (s, e) in a.clip(start, stop).into_iter().chain(b.clip(start, stop)) {
                skip.add(s, e);
            }
        }
        for (s, e) in self.filled.clip(start, stop) {
            skip.add(s, e);
        }
        // Read the parts between the holes; holes stay zeros.
        let mut p = start;
        for (s, e) in skip.iter().chain(std::iter::once((stop, stop))) {
            if p < s {
                let part = &mut v[(p - start) as usize..(s - start) as usize];
                match self.dev.read_at(p, part) {
                    Ok(n) => self.loaded += n as u64,
                    Err(e) => {
                        if is_gone(&e) {
                            self.gone = true;
                        }
                        self.filled.add(p, s);
                    }
                }
            }
            if s < e {
                self.filled.add(s, e);
            }
            p = p.max(e);
        }
        self.cache_off = start;
        if let Some(f) = self.on_read.as_mut() {
            f(stop, self.loaded);
        }
        self.cache = v;
        abs < stop
    }

    pub fn read(&mut self, rel: u64, buf: &mut [u8]) -> bool {
        let mut abs = self.base + rel;
        let mut done = 0;
        while done < buf.len() {
            let want = (buf.len() - done).min(WINDOW / 2);
            if !self.ensure(abs, want) {
                return false;
            }
            let i = (abs - self.cache_off) as usize;
            let n = want.min(self.cache.len() - i);
            if n == 0 {
                return false;
            }
            buf[done..done + n].copy_from_slice(&self.cache[i..i + n]);
            done += n;
            abs += n as u64;
        }
        true
    }

    pub fn bytes<const N: usize>(&mut self, rel: u64) -> Option<[u8; N]> {
        let mut b = [0u8; N];
        self.read(rel, &mut b).then_some(b)
    }

    pub fn u8(&mut self, rel: u64) -> Option<u8> {
        self.bytes::<1>(rel).map(|b| b[0])
    }
    pub fn u16be(&mut self, rel: u64) -> Option<u16> {
        self.bytes(rel).map(u16::from_be_bytes)
    }
    pub fn u16le(&mut self, rel: u64) -> Option<u16> {
        self.bytes(rel).map(u16::from_le_bytes)
    }
    pub fn u32be(&mut self, rel: u64) -> Option<u32> {
        self.bytes(rel).map(u32::from_be_bytes)
    }
    pub fn u32le(&mut self, rel: u64) -> Option<u32> {
        self.bytes(rel).map(u32::from_le_bytes)
    }
    pub fn u64be(&mut self, rel: u64) -> Option<u64> {
        self.bytes(rel).map(u64::from_be_bytes)
    }
    pub fn u64le(&mut self, rel: u64) -> Option<u64> {
        self.bytes(rel).map(u64::from_le_bytes)
    }

    pub fn vec(&mut self, rel: u64, len: usize) -> Option<Vec<u8>> {
        let mut v = vec![0u8; len];
        self.read(rel, &mut v).then_some(v)
    }

    /// First position `>= rel` and `< max_rel` where `needle` starts.
    pub fn find(&mut self, rel: u64, needle: &[u8], max_rel: u64) -> Option<u64> {
        let finder = memchr::memmem::Finder::new(needle);
        let end = self.base + max_rel.min(self.limit());
        let mut abs = self.base + rel;
        while abs + needle.len() as u64 <= end {
            if !self.ensure(abs, needle.len()) {
                return None;
            }
            let i = (abs - self.cache_off) as usize;
            let stop = ((end - self.cache_off) as usize).min(self.cache.len());
            if stop <= i {
                return None;
            }
            let hay = &self.cache[i..stop];
            if let Some(p) = finder.find(hay) {
                return Some(abs + p as u64 - self.base);
            }
            if hay.len() < needle.len() {
                return None;
            }
            abs += (hay.len() - needle.len() + 1) as u64;
        }
        None
    }

    /// Like `find` for a single byte, used in hot loops.
    pub fn find_byte(&mut self, rel: u64, byte: u8, max_rel: u64) -> Option<u64> {
        let end = self.base + max_rel.min(self.limit());
        let mut abs = self.base + rel;
        while abs < end {
            if !self.ensure(abs, 1) {
                return None;
            }
            let i = (abs - self.cache_off) as usize;
            let stop = ((end - self.cache_off) as usize).min(self.cache.len());
            if stop <= i {
                return None;
            }
            if let Some(p) = memchr::memchr(byte, &self.cache[i..stop]) {
                return Some(abs + p as u64 - self.base);
            }
            abs += (stop - i) as u64;
        }
        None
    }
}
