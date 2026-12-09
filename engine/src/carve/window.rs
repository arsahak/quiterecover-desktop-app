//! Cached random access to the device, relative to where a carved file starts.

use crate::device::RawDevice;
use crate::util::align_down;

const WINDOW: usize = 1 << 20;

pub struct Window<'a> {
    dev: &'a RawDevice,
    base: u64,
    cache_off: u64,
    cache: Vec<u8>,
    /// Bytes read from the device so far.
    loaded: u64,
    /// Called after each read with the device offset reached and `loaded`, so
    /// the scan shows progress while a large file is being measured.
    on_read: Option<&'a mut dyn FnMut(u64, u64)>,
}

impl<'a> Window<'a> {
    pub fn new(dev: &'a RawDevice, base: u64) -> Self {
        Self {
            dev,
            base,
            cache_off: 0,
            cache: Vec::new(),
            loaded: 0,
            on_read: None,
        }
    }

    pub fn on_read(mut self, f: &'a mut dyn FnMut(u64, u64)) -> Self {
        self.on_read = Some(f);
        self
    }

    /// Bytes read from the device so far.
    pub fn loaded(&self) -> u64 {
        self.loaded
    }

    /// Bytes from the file start to the end of the device.
    pub fn limit(&self) -> u64 {
        self.dev.size().saturating_sub(self.base)
    }

    /// Makes sure `[abs, abs + need)` is cached (or as much as exists).
    fn ensure(&mut self, abs: u64, need: usize) -> bool {
        let have =
            abs >= self.cache_off && abs + need as u64 <= self.cache_off + self.cache.len() as u64;
        if have {
            return true;
        }
        let start = align_down(abs, 4096);
        let len = WINDOW.max(need + 8192);
        match self.dev.read_vec(start, len) {
            Ok(v) => {
                self.cache_off = start;
                self.loaded += v.len() as u64;
                if let Some(f) = self.on_read.as_mut() {
                    f(start + v.len() as u64, self.loaded);
                }
                self.cache = v;
                abs < self.cache_off + self.cache.len() as u64
            }
            Err(_) => false,
        }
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
