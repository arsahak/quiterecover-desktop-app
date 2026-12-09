//! File formats the deep scan recognizes by content.
//!
//! `detect` looks at the first bytes of a sector. `measure` then walks the
//! format's own structure to find where the file ends, which also checks that
//! the match is real. A file whose end is found intact gets an excellent chance.

use super::window::Window;
use crate::model::Chance;

const MB: u64 = 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Jpeg,
    Png,
    Gif,
    Pdf,
    Zip,
    Bmff,
    Riff,
    Mp3,
    Sqlite,
    SevenZip,
    Tiff,
    Ole,
    Ebml,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hit {
    pub len: u64,
    pub ext: &'static str,
    pub chance: Chance,
}

fn hit(len: u64, ext: &'static str, chance: Chance) -> Option<Hit> {
    (len > 0).then_some(Hit { len, ext, chance })
}

pub fn detect(h: &[u8]) -> Option<Kind> {
    if h.len() < 32 {
        return None;
    }
    Some(match h {
        [
            0xFF,
            0xD8,
            0xFF,
            0xE0..=0xEF | 0xDB | 0xC0 | 0xC4 | 0xFE,
            ..,
        ] => Kind::Jpeg,
        [0x89, b'P', b'N', b'G', 0x0D, 0x0A, 0x1A, 0x0A, ..] => Kind::Png,
        [b'G', b'I', b'F', b'8', b'7' | b'9', b'a', ..] => Kind::Gif,
        [b'%', b'P', b'D', b'F', b'-', b'1' | b'2', b'.', ..] => Kind::Pdf,
        [b'P', b'K', 3, 4, v, _, ..] if *v <= 63 && u16::from_le_bytes([h[26], h[27]]) > 0 => {
            Kind::Zip
        }
        [_, _, _, _, b'f', b't', b'y', b'p', ..] => {
            let size = u32::from_be_bytes([h[0], h[1], h[2], h[3]]);
            if (12..=512).contains(&size) && size.is_multiple_of(4) {
                Kind::Bmff
            } else {
                return None;
            }
        }
        [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'A',
            b'V',
            b'E',
            ..,
        ]
        | [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'A',
            b'V',
            b'I',
            b' ',
            ..,
        ]
        | [
            b'R',
            b'I',
            b'F',
            b'F',
            _,
            _,
            _,
            _,
            b'W',
            b'E',
            b'B',
            b'P',
            ..,
        ] => Kind::Riff,
        [b'I', b'D', b'3', 2..=4, 0, ..] => Kind::Mp3,
        [
            b'S',
            b'Q',
            b'L',
            b'i',
            b't',
            b'e',
            b' ',
            b'f',
            b'o',
            b'r',
            b'm',
            b'a',
            b't',
            b' ',
            b'3',
            0,
            ..,
        ] => Kind::Sqlite,
        [b'7', b'z', 0xBC, 0xAF, 0x27, 0x1C, ..] => Kind::SevenZip,
        [b'I', b'I', 42, 0, ..] | [b'M', b'M', 0, 42, ..] => Kind::Tiff,
        [0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1, ..] => Kind::Ole,
        [0x1A, 0x45, 0xDF, 0xA3, ..] => Kind::Ebml,
        _ => return None,
    })
}

pub fn measure(kind: Kind, w: &mut Window) -> Option<Hit> {
    match kind {
        Kind::Jpeg => jpeg(w),
        Kind::Png => png(w),
        Kind::Gif => gif(w),
        Kind::Pdf => pdf(w),
        Kind::Zip => zip(w),
        Kind::Bmff => bmff(w),
        Kind::Riff => riff(w),
        Kind::Mp3 => mp3(w),
        Kind::Sqlite => sqlite(w),
        Kind::SevenZip => seven_zip(w),
        Kind::Tiff => tiff(w),
        Kind::Ole => ole(w),
        Kind::Ebml => ebml(w),
    }
}

fn jpeg(w: &mut Window) -> Option<Hit> {
    const MAX: u64 = 80 * MB;
    let mut pos = 2u64;
    let mut seen_scan = false;
    loop {
        if pos > MAX || w.u8(pos)? != 0xFF {
            return None;
        }
        let mut m = w.u8(pos + 1)?;
        while m == 0xFF {
            pos += 1;
            m = w.u8(pos + 1)?;
        }
        match m {
            0xD9 => return hit(pos + 2, "jpg", Chance::Excellent).filter(|_| seen_scan),
            0xD8 | 0x00 => return None,
            0x01 | 0xD0..=0xD7 => pos += 2,
            _ => {
                let len = w.u16be(pos + 2)? as u64;
                if len < 2 {
                    return None;
                }
                pos += 2 + len;
                if m != 0xDA {
                    continue;
                }
                seen_scan = true;
                // Entropy-coded data: ends at the next marker that isn't a stuffed byte or restart.
                loop {
                    let p = w.find_byte(pos, 0xFF, MAX)?;
                    let next = w.u8(p + 1)?;
                    match next {
                        0x00 | 0xD0..=0xD7 | 0xFF => pos = p + 1,
                        0xD9 => return hit(p + 2, "jpg", Chance::Excellent),
                        // A new image starts here: this one was cut off.
                        0xD8 => return hit(p, "jpg", Chance::Poor),
                        _ => {
                            pos = p;
                            break;
                        }
                    }
                }
            }
        }
    }
}

fn png(w: &mut Window) -> Option<Hit> {
    let mut pos = 8u64;
    let mut first = true;
    while pos < 200 * MB {
        let len = w.u32be(pos)? as u64;
        let ty = w.bytes::<4>(pos + 4)?;
        if !ty.iter().all(u8::is_ascii_alphabetic) || len > 100 * MB {
            return None;
        }
        if first && &ty != b"IHDR" {
            return None;
        }
        first = false;
        pos += 12 + len;
        if &ty == b"IEND" {
            return hit(pos, "png", Chance::Excellent);
        }
    }
    None
}

fn gif(w: &mut Window) -> Option<Hit> {
    let flags = w.u8(10)?;
    let mut pos = 13u64;
    if flags & 0x80 != 0 {
        pos += 3 * (1u64 << ((flags & 7) + 1));
    }
    let skip_blocks = |w: &mut Window, mut p: u64| -> Option<u64> {
        loop {
            let n = w.u8(p)? as u64;
            p += 1 + n;
            if n == 0 {
                return Some(p);
            }
        }
    };
    while pos < 100 * MB {
        match w.u8(pos)? {
            0x3B => return hit(pos + 1, "gif", Chance::Excellent),
            0x21 => pos = skip_blocks(w, pos + 2)?,
            0x2C => {
                let f = w.u8(pos + 9)?;
                pos += 10;
                if f & 0x80 != 0 {
                    pos += 3 * (1u64 << ((f & 7) + 1));
                }
                pos = skip_blocks(w, pos + 1)?;
            }
            _ => return None,
        }
    }
    None
}

fn pdf(w: &mut Window) -> Option<Hit> {
    const MAX: u64 = 300 * MB;
    let mut end = w.find(5, b"%%EOF", MAX)? + 5;
    // Edited PDFs have several %%EOF markers: keep the last one close behind.
    while let Some(p) = w.find(end, b"%%EOF", (end + 256 * 1024).min(MAX)) {
        end = p + 5;
    }
    for _ in 0..2 {
        if matches!(w.u8(end), Some(b'\r' | b'\n')) {
            end += 1;
        }
    }
    hit(end, "pdf", Chance::Excellent)
}

/// Walks the ZIP from one entry header to the next, using the sizes they carry,
/// then checks the central directory and its end record. This reads only the
/// headers, so ZIPs of any size are measured quickly, and a broken one is
/// rejected at the first bad header instead of after reading far ahead.
fn zip(w: &mut Window) -> Option<Hit> {
    const MAX: u64 = 64 * 1024 * MB;
    const LOCAL: u32 = 0x0403_4b50;
    const CENTRAL: u32 = 0x0201_4b50;
    let mut pos = 0u64;
    loop {
        if pos > MAX {
            return None;
        }
        match w.u32le(pos)? {
            LOCAL => pos = zip_entry_end(w, pos)?,
            CENTRAL if pos > 0 => break,
            _ => return None,
        }
    }
    // The central directory is followed by the end record (ZIP64 adds two
    // records before it). Allow a large directory, but not a long search.
    let cd = pos;
    let eocd = w.find(cd, b"PK\x05\x06", cd + 64 * MB)?;
    let cd_off = w.u32le(eocd + 16)?;
    if cd_off != cd as u32 && cd_off != u32::MAX {
        return None;
    }
    let comment = w.u16le(eocd + 20)? as u64;
    let ext = zip_kind(w, cd, eocd - cd);
    hit(eocd + 22 + comment, ext, Chance::Excellent)
}

/// Where the entry whose local header is at `at` ends (header, data and data
/// descriptor), which is where the next header starts.
fn zip_entry_end(w: &mut Window, at: u64) -> Option<u64> {
    let flags = w.u16le(at + 6)?;
    let mut size = w.u32le(at + 18)? as u64;
    let name = w.u16le(at + 26)? as u64;
    let extra = w.u16le(at + 28)? as u64;
    let data = at + 30 + name + extra;
    if size == u32::MAX as u64 {
        size = zip64_compressed(w, at + 30 + name, extra)?;
    }
    if flags & 0x08 == 0 {
        return Some(data + size);
    }
    // Sizes follow the data, in a "data descriptor": find it.
    let limit = data + 64 * 1024 * MB;
    let mut from = data;
    loop {
        let p = w.find(from, b"PK", limit)?;
        let len = p - data;
        match w.bytes::<2>(p + 2)? {
            // Descriptor with its signature: crc, then 4- or 8-byte sizes.
            [7, 8] if w.u32le(p + 8)? as u64 == len => return Some(p + 16),
            [7, 8] if w.u64le(p + 8)? == len => return Some(p + 24),
            // Descriptor without signature, right before the next header.
            [3, 4] | [1, 2] if len >= 12 && w.u32le(p - 8)? as u64 == len - 12 => {
                return Some(p);
            }
            _ => from = p + 1,
        }
    }
}

/// The compressed size from a local header's ZIP64 extra field.
fn zip64_compressed(w: &mut Window, extra_at: u64, extra_len: u64) -> Option<u64> {
    let mut i = 0;
    while i + 4 <= extra_len {
        let id = w.u16le(extra_at + i)?;
        let len = w.u16le(extra_at + i + 2)? as u64;
        if id == 0x0001 {
            // Local headers must carry both sizes: uncompressed, then compressed.
            return if len >= 16 {
                w.u64le(extra_at + i + 12)
            } else {
                w.u64le(extra_at + i + 4)
            };
        }
        i += 4 + len;
    }
    None
}

/// Tells Office files and other ZIP-based formats apart by their file names.
fn zip_kind(w: &mut Window, cd_off: u64, cd_size: u64) -> &'static str {
    let Some(cd) = w.vec(cd_off, cd_size.min(2 * MB) as usize) else {
        return "zip";
    };
    let mut names: Vec<&[u8]> = Vec::new();
    let mut i = 0usize;
    while i + 46 <= cd.len() && &cd[i..i + 4] == b"PK\x01\x02" && names.len() < 5000 {
        let n = u16::from_le_bytes([cd[i + 28], cd[i + 29]]) as usize;
        let x = u16::from_le_bytes([cd[i + 30], cd[i + 31]]) as usize;
        let c = u16::from_le_bytes([cd[i + 32], cd[i + 33]]) as usize;
        if let Some(name) = cd.get(i + 46..i + 46 + n) {
            names.push(name);
        }
        i += 46 + n + x + c;
    }
    let has = |p: &[u8]| names.iter().any(|n| n.starts_with(p));
    if has(b"word/") {
        "docx"
    } else if has(b"xl/") {
        "xlsx"
    } else if has(b"ppt/") {
        "pptx"
    } else if has(b"mimetype") {
        // OpenDocument / EPUB keep their type, uncompressed, in the first entry.
        let head = w.vec(30, 120).unwrap_or_default();
        let s = String::from_utf8_lossy(&head);
        if s.contains("epub") {
            "epub"
        } else if s.contains("opendocument.text") {
            "odt"
        } else if s.contains("opendocument.spreadsheet") {
            "ods"
        } else if s.contains("opendocument.presentation") {
            "odp"
        } else {
            "zip"
        }
    } else if has(b"AndroidManifest.xml") {
        "apk"
    } else if has(b"Index/Document.iwa") {
        "pages"
    } else {
        "zip"
    }
}

fn bmff(w: &mut Window) -> Option<Hit> {
    const MAX: u64 = 64 * 1024 * MB;
    let brand = w.bytes::<4>(8)?;
    let mut pos = 0u64;
    let (mut moov, mut mdat, mut meta) = (false, false, false);
    while pos < w.limit() {
        let Some(size) = w.u32be(pos) else { break };
        let Some(ty) = w.bytes::<4>(pos + 4) else {
            break;
        };
        if !is_box(&ty) {
            break;
        }
        let len = match size {
            1 => w.u64be(pos + 8)?,
            0 => break,
            n => n as u64,
        };
        if len < 8 {
            break;
        }
        match &ty {
            b"moov" => moov = true,
            b"mdat" => mdat = true,
            b"meta" => meta = true,
            _ => {}
        }
        pos += len;
        if pos > MAX {
            return None;
        }
    }
    if pos <= 8 {
        return None;
    }
    let ext = match &brand {
        b"qt  " => "mov",
        b"heic" | b"heix" | b"heim" | b"heis" | b"mif1" | b"msf1" => "heic",
        b"avif" => "avif",
        b"M4A " | b"M4B " => "m4a",
        b"M4V " => "m4v",
        b"crx " => "cr3",
        b"3gp4" | b"3gp5" | b"3gp6" | b"3g2a" => "3gp",
        _ => "mp4",
    };
    let complete = mdat && (moov || meta);
    hit(
        pos.min(w.limit()),
        ext,
        if complete {
            Chance::Excellent
        } else {
            Chance::Poor
        },
    )
}

fn is_box(t: &[u8; 4]) -> bool {
    matches!(
        t,
        b"ftyp"
            | b"moov"
            | b"mdat"
            | b"free"
            | b"skip"
            | b"wide"
            | b"uuid"
            | b"meta"
            | b"pnot"
            | b"PICT"
            | b"moof"
            | b"mfra"
            | b"sidx"
            | b"styp"
            | b"pdin"
            | b"prft"
            | b"emsg"
            | b"junk"
            | b"udta"
            | b"iinf"
            | b"iloc"
    )
}

fn riff(w: &mut Window) -> Option<Hit> {
    let size = w.u32le(4)? as u64 + 8;
    if size <= 12 {
        return None;
    }
    let ext = match &w.bytes::<4>(8)? {
        b"WAVE" => "wav",
        b"AVI " => "avi",
        b"WEBP" => "webp",
        _ => return None,
    };
    // The next chunk header must look like one.
    let id = w.bytes::<4>(12)?;
    if !id.iter().all(|b| b.is_ascii_graphic() || *b == b' ') {
        return None;
    }
    hit(
        size.min(w.limit()),
        ext,
        if size <= w.limit() {
            Chance::Excellent
        } else {
            Chance::Poor
        },
    )
}

fn mp3(w: &mut Window) -> Option<Hit> {
    let s = w.bytes::<4>(6)?;
    if s.iter().any(|b| b & 0x80 != 0) {
        return None;
    }
    let tag = ((s[0] as u64) << 21) | ((s[1] as u64) << 14) | ((s[2] as u64) << 7) | s[3] as u64;
    let footer = if w.u8(5)? & 0x10 != 0 { 10 } else { 0 };
    let mut pos = 10 + tag + footer;
    // Some encoders pad after the tag.
    let mut pad = 0;
    while w.u8(pos)? == 0 && pad < 64 * 1024 {
        pos += 1;
        pad += 1;
    }
    let mut frames = 0u32;
    while pos < 500 * MB {
        let Some(h) = w.u32be(pos) else { break };
        let Some(len) = mp3_frame_len(h) else { break };
        pos += len;
        frames += 1;
    }
    if frames < 8 {
        return None;
    }
    if w.bytes::<3>(pos) == Some(*b"TAG") {
        pos += 128;
    }
    hit(pos, "mp3", Chance::Excellent)
}

fn mp3_frame_len(h: u32) -> Option<u64> {
    if h >> 21 != 0x7FF {
        return None;
    }
    let version = (h >> 19) & 3; // 3 = MPEG-1, 2 = MPEG-2, 0 = MPEG-2.5
    let layer = (h >> 17) & 3; // 1 = Layer III
    let br = ((h >> 12) & 0xF) as usize;
    let sr = ((h >> 10) & 3) as usize;
    let pad = ((h >> 9) & 1) as u64;
    if version == 1 || layer != 1 || br == 0 || br == 15 || sr == 3 {
        return None;
    }
    const BR1: [u64; 15] = [
        0, 32, 40, 48, 56, 64, 80, 96, 112, 128, 160, 192, 224, 256, 320,
    ];
    const BR2: [u64; 15] = [0, 8, 16, 24, 32, 40, 48, 56, 64, 80, 96, 112, 128, 144, 160];
    const SR: [u64; 3] = [44100, 48000, 32000];
    let (bitrate, rate, factor) = match version {
        3 => (BR1[br], SR[sr], 144),
        2 => (BR2[br], SR[sr] / 2, 72),
        _ => (BR2[br], SR[sr] / 4, 72),
    };
    Some(factor * bitrate * 1000 / rate + pad)
}

fn sqlite(w: &mut Window) -> Option<Hit> {
    let ps = match w.u16be(16)? {
        1 => 65536u64,
        n if (n as u64).is_power_of_two() && n >= 512 => n as u64,
        _ => return None,
    };
    if w.bytes::<3>(21)? != [64, 32, 32] {
        return None;
    }
    let pages = w.u32be(28)? as u64;
    if pages == 0 {
        return None;
    }
    hit(ps * pages, "sqlite", Chance::Excellent)
}

fn seven_zip(w: &mut Window) -> Option<Hit> {
    let off = w.u64le(12)?;
    let size = w.u64le(20)?;
    if size == 0 || size > 1024 * MB || off > 64 * 1024 * MB {
        return None;
    }
    if !matches!(w.u8(32 + off)?, 0x01 | 0x17) {
        return None;
    }
    hit(32 + off + size, "7z", Chance::Excellent)
}

fn tiff(w: &mut Window) -> Option<Hit> {
    const MAX: u64 = 300 * MB;
    let le = w.u8(0)? == b'I';
    let r16 = |w: &mut Window, p: u64| if le { w.u16le(p) } else { w.u16be(p) };
    let r32 = |w: &mut Window, p: u64| if le { w.u32le(p) } else { w.u32be(p) };

    let mut queue = vec![r32(w, 4)? as u64];
    let mut seen = std::collections::HashSet::new();
    let mut end = 8u64;
    let (mut offsets, mut counts) = (Vec::<u64>::new(), Vec::<u64>::new());
    let (mut make, mut dng) = (String::new(), false);

    while let Some(ifd) = queue.pop() {
        if !(8..=MAX).contains(&ifd) || !seen.insert(ifd) || seen.len() > 64 {
            continue;
        }
        let n = r16(w, ifd)? as u64;
        if n == 0 || n > 1000 {
            return None;
        }
        end = end.max(ifd + 2 + n * 12 + 4);
        for i in 0..n {
            let e = ifd + 2 + i * 12;
            let tag = r16(w, e)?;
            let ty = r16(w, e + 2)?;
            let count = r32(w, e + 4)? as u64;
            let unit: u64 = match ty {
                1 | 2 | 6 | 7 => 1,
                3 | 8 => 2,
                4 | 9 | 11 | 13 => 4,
                5 | 10 | 12 => 8,
                _ => continue,
            };
            let bytes = unit * count;
            let at = if bytes > 4 {
                r32(w, e + 8)? as u64
            } else {
                e + 8
            };
            if bytes > 4 {
                if at + bytes > MAX {
                    continue;
                }
                end = end.max(at + bytes);
            }
            let read_vals = |w: &mut Window| -> Vec<u64> {
                (0..count.min(100_000))
                    .filter_map(|k| match unit {
                        2 => r16(w, at + k * 2).map(u64::from),
                        4 => r32(w, at + k * 4).map(u64::from),
                        _ => None,
                    })
                    .collect()
            };
            match tag {
                273 | 324 | 513 => offsets.extend(read_vals(w)),
                279 | 325 | 514 => counts.extend(read_vals(w)),
                330 | 34665 => queue.extend(read_vals(w)),
                271 => {
                    make = String::from_utf8_lossy(&w.vec(at, count.min(64) as usize)?).to_string()
                }
                50706 => dng = true,
                _ => {}
            }
        }
        let next = r32(w, ifd + 2 + n * 12)? as u64;
        if next != 0 {
            queue.push(next);
        }
    }
    if offsets.is_empty() {
        return None;
    }
    for (o, c) in offsets.iter().zip(counts.iter()) {
        if o + c <= MAX {
            end = end.max(o + c);
        }
    }
    let ext = if w.bytes::<2>(8) == Some(*b"CR") {
        "cr2"
    } else if dng {
        "dng"
    } else if make.starts_with("NIKON") {
        "nef"
    } else if make.starts_with("SONY") {
        "arw"
    } else if make.starts_with("Canon") {
        "cr2"
    } else {
        "tif"
    };
    hit(end, ext, Chance::Good)
}

fn ole(w: &mut Window) -> Option<Hit> {
    let shift = w.u16le(30)?;
    if shift != 9 && shift != 12 {
        return None;
    }
    let ss = 1u64 << shift;
    let fat_sectors = w.u32le(44)? as u64;
    let dir_start = w.u32le(48)? as u64;
    if fat_sectors == 0 || fat_sectors > 100_000 {
        return None;
    }
    let mut fat_ids: Vec<u64> = (0..109u64.min(fat_sectors))
        .filter_map(|i| w.u32le(76 + i * 4).map(u64::from))
        .collect();
    // More FAT sector ids live in the DIFAT chain.
    let mut difat = w.u32le(68)? as u64;
    let mut guard = 0;
    while (fat_ids.len() as u64) < fat_sectors && difat < 0xFFFF_FFFA && guard < 1000 {
        let base = (difat + 1) * ss;
        let per = ss / 4 - 1;
        for i in 0..per {
            fat_ids.push(w.u32le(base + i * 4)? as u64);
        }
        difat = w.u32le(base + per * 4)? as u64;
        guard += 1;
    }
    let per_fat = ss / 4;
    let mut last = 0u64;
    for (k, &fs) in fat_ids.iter().take(fat_sectors as usize).enumerate() {
        if fs >= 0xFFFF_FFFA {
            continue;
        }
        last = last.max(fs);
        let base = (fs + 1) * ss;
        let sector = w.vec(base, ss as usize)?;
        for (i, e) in sector.chunks_exact(4).enumerate() {
            if u32::from_le_bytes(e.try_into().ok()?) != 0xFFFF_FFFF {
                last = last.max(k as u64 * per_fat + i as u64);
            }
        }
    }
    let len = (last + 2) * ss;
    if len > 2048 * MB {
        return None;
    }
    // The folder of streams says what kind of document this is.
    let dir = w.vec((dir_start + 1) * ss, ss as usize).unwrap_or_default();
    let mut ext = "ole";
    for entry in dir.chunks_exact(128) {
        let n = (u16::from_le_bytes([entry[64], entry[65]]) as usize).min(64);
        let units: Vec<u16> = entry[..n]
            .chunks_exact(2)
            .map(|c| u16::from_le_bytes([c[0], c[1]]))
            .take_while(|u| *u != 0)
            .collect();
        match String::from_utf16_lossy(&units).as_str() {
            "WordDocument" => ext = "doc",
            "Workbook" | "Book" => ext = "xls",
            "PowerPoint Document" => ext = "ppt",
            _ => continue,
        }
        break;
    }
    hit(len, ext, Chance::Excellent)
}

/// Reads an EBML variable-length number: (value, length in bytes, all-ones "unknown").
fn vint(w: &mut Window, p: u64) -> Option<(u64, u64, bool)> {
    let first = w.u8(p)?;
    if first == 0 {
        return None;
    }
    let len = first.leading_zeros() as u64 + 1;
    let mut v = (first as u64) & ((1u64 << (8 - len)) - 1);
    for i in 1..len {
        v = (v << 8) | w.u8(p + i)? as u64;
    }
    let unknown = v == (1u64 << (7 * len)) - 1;
    Some((v, len, unknown))
}

fn ebml(w: &mut Window) -> Option<Hit> {
    let (hsize, hlen, _) = vint(w, 4)?;
    if hsize > 4096 {
        return None;
    }
    let header = w.vec(4 + hlen, hsize as usize)?;
    let ext = if memchr::memmem::find(&header, b"webm").is_some() {
        "webm"
    } else {
        "mkv"
    };
    let seg = 4 + hlen + hsize;
    if w.bytes::<4>(seg)? != [0x18, 0x53, 0x80, 0x67] {
        return None;
    }
    let (size, slen, unknown) = vint(w, seg + 4)?;
    if unknown {
        return None;
    }
    let end = seg + 4 + slen + size;
    hit(
        end.min(w.limit()),
        ext,
        if end <= w.limit() {
            Chance::Excellent
        } else {
            Chance::Poor
        },
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mp3_frame_lengths() {
        // MPEG-1 Layer III, 128 kbps, 44.1 kHz, no padding -> 417 bytes.
        assert_eq!(mp3_frame_len(0xFFFB_9000), Some(417));
        assert_eq!(mp3_frame_len(0x1234_5678), None);
    }

    /// One ZIP entry: local header, data, optional data descriptor.
    fn entry(name: &str, data: &[u8], descriptor: Option<bool>, zip64: bool) -> Vec<u8> {
        let mut v = b"PK\x03\x04".to_vec();
        v.extend(20u16.to_le_bytes());
        v.extend(if descriptor.is_some() { 8u16 } else { 0 }.to_le_bytes());
        v.extend([0u8; 10]); // method, time, date, crc
        let size = if descriptor.is_some() {
            0
        } else if zip64 {
            u32::MAX
        } else {
            data.len() as u32
        };
        v.extend(size.to_le_bytes());
        v.extend(size.to_le_bytes());
        v.extend((name.len() as u16).to_le_bytes());
        v.extend(if zip64 { 20u16 } else { 0 }.to_le_bytes());
        v.extend(name.as_bytes());
        if zip64 {
            v.extend(1u16.to_le_bytes());
            v.extend(16u16.to_le_bytes());
            v.extend((data.len() as u64).to_le_bytes());
            v.extend((data.len() as u64).to_le_bytes());
        }
        v.extend(data);
        match descriptor {
            Some(true) => {
                v.extend(b"PK\x07\x08");
                v.extend([0u8; 4]);
                v.extend((data.len() as u32).to_le_bytes());
                v.extend((data.len() as u32).to_le_bytes());
            }
            Some(false) => {
                v.extend([0u8; 4]);
                v.extend((data.len() as u32).to_le_bytes());
                v.extend((data.len() as u32).to_le_bytes());
            }
            None => {}
        }
        v
    }

    /// Entries, then a central directory with one record per name and the end record.
    fn zip_file(entries: &[Vec<u8>], names: &[&str]) -> Vec<u8> {
        let mut v: Vec<u8> = entries.concat();
        let cd = v.len() as u32;
        for n in names {
            let mut r = b"PK\x01\x02".to_vec();
            r.extend([0u8; 24]);
            r.extend((n.len() as u16).to_le_bytes());
            r.extend([0u8; 16]);
            r.extend(n.as_bytes());
            v.extend(r);
        }
        let cd_size = v.len() as u32 - cd;
        v.extend(b"PK\x05\x06");
        v.extend([0u8; 8]);
        v.extend(cd_size.to_le_bytes());
        v.extend(cd.to_le_bytes());
        v.extend(0u16.to_le_bytes());
        v
    }

    /// Measures `bytes` followed by junk, as if found on a drive.
    fn measure_zip(test: &str, bytes: &[u8]) -> Option<Hit> {
        let path = std::env::temp_dir().join(format!("qr-zip-{test}-{}", std::process::id()));
        let mut all = bytes.to_vec();
        all.extend(vec![0xABu8; 300_000]);
        std::fs::write(&path, &all).unwrap();
        let dev = crate::device::RawDevice::open(&path, None).unwrap();
        let mut w = Window::new(&dev, 0);
        let hit = measure(Kind::Zip, &mut w);
        std::fs::remove_file(&path).ok();
        hit
    }

    #[test]
    fn zip_sizes_from_headers() {
        // Data containing "PK" and a fake end record must not cut the file short.
        let tricky = b"..PK\x05\x06 not the end PK\x03\x04..".repeat(50);
        let z = zip_file(
            &[
                entry("word/document.xml", &tricky, None, false),
                entry("b.txt", b"hello", None, false),
            ],
            &["word/document.xml", "b.txt"],
        );
        let hit = measure_zip("plain", &z).unwrap();
        assert_eq!((hit.len, hit.ext), (z.len() as u64, "docx"));
    }

    #[test]
    fn zip_with_data_descriptors() {
        let data = b"PK some data PK\x07\x08 with signatures inside".repeat(40);
        let z = zip_file(
            &[
                entry("a.bin", &data, Some(true), false),
                entry("b.bin", &data, Some(false), false),
            ],
            &["a.bin", "b.bin"],
        );
        assert_eq!(
            measure_zip("descriptor", &z).map(|h| h.len),
            Some(z.len() as u64)
        );
    }

    #[test]
    fn zip64_entry() {
        let z = zip_file(&[entry("big.bin", &[7u8; 5000], None, true)], &["big.bin"]);
        assert_eq!(
            measure_zip("zip64", &z).map(|h| h.len),
            Some(z.len() as u64)
        );
    }

    #[test]
    fn broken_zip_is_rejected() {
        // The end was overwritten: entries but no central directory.
        let mut z = entry("a.bin", &[1u8; 4000], None, false);
        z.extend(entry("b.bin", &[2u8; 4000], None, false));
        assert_eq!(measure_zip("broken", &z), None);
    }

    #[test]
    fn detects_common_headers() {
        let mut h = [0u8; 32];
        h[..4].copy_from_slice(&[0xFF, 0xD8, 0xFF, 0xE1]);
        assert_eq!(detect(&h), Some(Kind::Jpeg));
        let mut m = [0u8; 32];
        m[..12].copy_from_slice(b"\0\0\0\x18ftypisom");
        assert_eq!(detect(&m), Some(Kind::Bmff));
        assert_eq!(detect(&[0u8; 32]), None);
    }
}
