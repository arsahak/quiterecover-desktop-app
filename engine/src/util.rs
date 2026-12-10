//! Small helpers used across the engine.

use std::time::SystemTime;

use chrono::{DateTime, NaiveDate, SecondsFormat, Utc};

/// Largest file the preview panel will load into memory.
pub const PREVIEW_MAX_BYTES: u64 = 64 * 1024 * 1024;

pub fn align_down(v: u64, a: u64) -> u64 {
    v / a * a
}

pub fn align_up(v: u64, a: u64) -> u64 {
    v.div_ceil(a) * a
}

/// `1.2 GB`, `340 MB`, `12 KB`: sizes for messages, in decimal units like Finder and Explorer.
pub fn human_bytes(n: u64) -> String {
    let n = n as f64;
    if n >= 1e9 {
        format!("{:.1} GB", n / 1e9)
    } else if n >= 1e6 {
        format!("{:.0} MB", n / 1e6)
    } else if n >= 1e3 {
        format!("{:.0} KB", n / 1e3)
    } else {
        format!("{n} bytes")
    }
}

pub fn ext_of(name: &str) -> String {
    match name.rsplit_once('.') {
        Some((base, ext)) if !base.is_empty() && ext.len() <= 8 => ext.to_ascii_lowercase(),
        _ => String::new(),
    }
}

/// Content type for files the desktop app (Chromium) can show directly.
pub fn preview_mime(ext: &str) -> Option<&'static str> {
    Some(match ext {
        "jpg" | "jpeg" => "image/jpeg",
        "png" => "image/png",
        "gif" => "image/gif",
        "webp" => "image/webp",
        "bmp" => "image/bmp",
        "avif" => "image/avif",
        "mp4" | "m4v" => "video/mp4",
        "mov" => "video/quicktime",
        "webm" => "video/webm",
        "mp3" => "audio/mpeg",
        "wav" => "audio/wav",
        "m4a" => "audio/mp4",
        "ogg" => "audio/ogg",
        "flac" => "audio/flac",
        "txt" | "csv" | "md" => "text/plain; charset=utf-8",
        "pdf" => "application/pdf",
        _ => return None,
    })
}

pub fn is_previewable(name: &str, size: u64) -> bool {
    size > 0 && size <= PREVIEW_MAX_BYTES && preview_mime(&ext_of(name)).is_some()
}

pub fn iso_from_system(t: SystemTime) -> String {
    DateTime::<Utc>::from(t).to_rfc3339_opts(SecondsFormat::Secs, true)
}

/// Local date and time without a zone (FAT/exFAT store local time).
pub fn iso_local(y: i32, mo: u32, d: u32, h: u32, mi: u32, s: u32) -> Option<String> {
    let dt = NaiveDate::from_ymd_opt(y, mo, d)?.and_hms_opt(h, mi, s)?;
    Some(dt.format("%Y-%m-%dT%H:%M:%S").to_string())
}

/// Makes one path component safe to create on macOS and Windows.
pub fn sanitize_component(s: &str) -> String {
    let mut out: String = s
        .chars()
        .map(|c| match c {
            '/' | '\\' | ':' | '*' | '?' | '"' | '<' | '>' | '|' => '_',
            c if c.is_control() => '_',
            c => c,
        })
        .collect();
    // Windows does not allow names ending in a dot or a space.
    while out.ends_with('.') || out.ends_with(' ') {
        out.pop();
    }
    if out.is_empty() || out == "." || out == ".." {
        out = "_".into();
    }
    if out.len() > 200 {
        let mut cut = 200;
        while !out.is_char_boundary(cut) {
            cut -= 1;
        }
        out.truncate(cut);
    }
    out
}

/// Does the start of the content match what the file extension promises?
/// `None` when we don't know the format.
pub fn signature_matches(ext: &str, head: &[u8]) -> Option<bool> {
    let starts = |p: &[u8]| head.starts_with(p);
    Some(match ext {
        "jpg" | "jpeg" => starts(&[0xFF, 0xD8, 0xFF]),
        "png" => starts(b"\x89PNG\r\n\x1a\n"),
        "gif" => starts(b"GIF8"),
        "pdf" => starts(b"%PDF-"),
        "zip" | "docx" | "xlsx" | "pptx" | "odt" | "ods" | "odp" | "epub" | "pages" | "numbers"
        | "key" => starts(b"PK\x03\x04"),
        "mp4" | "m4v" | "mov" | "m4a" | "heic" | "heif" | "3gp" | "cr3" | "avif" => {
            head.len() >= 8
                && matches!(&head[4..8], b"ftyp" | b"moov" | b"mdat" | b"wide" | b"free")
        }
        "wav" | "avi" | "webp" => starts(b"RIFF"),
        "7z" => starts(b"7z\xBC\xAF\x27\x1C"),
        "rar" => starts(b"Rar!\x1a\x07"),
        "doc" | "xls" | "ppt" => starts(&[0xD0, 0xCF, 0x11, 0xE0, 0xA1, 0xB1, 0x1A, 0xE1]),
        "tif" | "tiff" | "cr2" | "nef" | "arw" | "dng" => starts(b"II*\0") || starts(b"MM\0*"),
        "mkv" | "webm" => starts(&[0x1A, 0x45, 0xDF, 0xA3]),
        "sqlite" | "db" => starts(b"SQLite format 3\0"),
        "bmp" => starts(b"BM"),
        _ => return None,
    })
}

pub fn le16(b: &[u8], o: usize) -> u16 {
    u16::from_le_bytes([b[o], b[o + 1]])
}
pub fn le32(b: &[u8], o: usize) -> u32 {
    u32::from_le_bytes(b[o..o + 4].try_into().unwrap())
}
pub fn le64(b: &[u8], o: usize) -> u64 {
    u64::from_le_bytes(b[o..o + 8].try_into().unwrap())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sanitizes_dangerous_names() {
        assert_eq!(sanitize_component(".."), "_");
        assert_eq!(sanitize_component("a/b\\c:d"), "a_b_c_d");
        assert_eq!(sanitize_component("name. "), "name");
        assert_eq!(sanitize_component(""), "_");
    }

    #[test]
    fn ext_rules() {
        assert_eq!(ext_of("IMG_1.JPG"), "jpg");
        assert_eq!(ext_of(".bashrc"), "");
        assert_eq!(ext_of("noext"), "");
    }
}
