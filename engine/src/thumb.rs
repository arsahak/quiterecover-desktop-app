//! Small images for the file list.
//!
//! Cameras and phones store a small JPEG (about 160 × 120) inside a photo's
//! Exif data. Reading it needs only the start of the file, so the list can show
//! hundreds of thumbnails without reading whole photos.

/// The Exif thumbnail inside the JPEG that `head` starts, if it is all there.
pub fn exif_thumbnail(head: &[u8]) -> Option<&[u8]> {
    if !head.starts_with(&[0xFF, 0xD8]) {
        return None;
    }
    let mut i = 2;
    while i + 4 <= head.len() {
        if head[i] != 0xFF {
            return None;
        }
        let marker = head[i + 1];
        // Start of the image data: no Exif before it.
        if marker == 0xDA {
            return None;
        }
        let len = u16::from_be_bytes([head[i + 2], head[i + 3]]) as usize;
        let data = head.get(i + 4..i + 2 + len)?;
        if marker == 0xE1 && data.starts_with(b"Exif\0\0") {
            return from_tiff(&data[6..]);
        }
        i += 2 + len;
    }
    None
}

/// Exif data is a small TIFF file: the thumbnail is described in its second
/// directory (IFD1) by its offset and length.
fn from_tiff(t: &[u8]) -> Option<&[u8]> {
    let le = match t.get(0..2)? {
        b"II" => true,
        b"MM" => false,
        _ => return None,
    };
    let u16_at = |o: usize| -> Option<u32> {
        let b = t.get(o..o + 2)?;
        Some(if le {
            u16::from_le_bytes([b[0], b[1]])
        } else {
            u16::from_be_bytes([b[0], b[1]])
        } as u32)
    };
    let u32_at = |o: usize| -> Option<u32> {
        let b: [u8; 4] = t.get(o..o + 4)?.try_into().ok()?;
        Some(if le {
            u32::from_le_bytes(b)
        } else {
            u32::from_be_bytes(b)
        })
    };
    if u16_at(2)? != 42 {
        return None;
    }
    let ifd0 = u32_at(4)? as usize;
    let ifd1 = u32_at(ifd0 + 2 + 12 * u16_at(ifd0)? as usize)? as usize;
    if ifd1 == 0 {
        return None;
    }
    let (mut offset, mut length) = (None, None);
    for e in 0..u16_at(ifd1)? as usize {
        let at = ifd1 + 2 + 12 * e;
        let value = match u16_at(at + 2)? {
            3 => u16_at(at + 8)?, // SHORT
            4 => u32_at(at + 8)?, // LONG
            _ => continue,
        } as usize;
        match u16_at(at)? {
            0x0201 => offset = Some(value),
            0x0202 => length = Some(value),
            _ => {}
        }
    }
    let (offset, length) = (offset?, length?);
    let jpeg = t.get(offset..offset.checked_add(length)?)?;
    jpeg.starts_with(&[0xFF, 0xD8]).then_some(jpeg)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A JPEG start with an Exif block holding `thumb` (little- or big-endian TIFF).
    fn jpeg_with_thumb(thumb: &[u8], le: bool) -> Vec<u8> {
        let w16 = |v: u16| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let w32 = |v: u32| if le { v.to_le_bytes() } else { v.to_be_bytes() };
        let mut tiff = Vec::new();
        tiff.extend(if le { b"II" } else { b"MM" });
        tiff.extend(w16(42));
        tiff.extend(w32(8)); // IFD0 at 8
        tiff.extend(w16(0)); // IFD0: no entries
        tiff.extend(w32(14)); // next IFD (IFD1) at 14
        tiff.extend(w16(2)); // IFD1: two entries
        let data_at = 14 + 2 + 2 * 12 + 4;
        tiff.extend(w16(0x0201));
        tiff.extend(w16(4));
        tiff.extend(w32(1));
        tiff.extend(w32(data_at as u32));
        tiff.extend(w16(0x0202));
        tiff.extend(w16(3)); // SHORT this time
        tiff.extend(w32(1));
        tiff.extend(w16(thumb.len() as u16));
        tiff.extend([0, 0]);
        tiff.extend(w32(0)); // no IFD2
        tiff.extend(thumb);
        let mut app1 = b"Exif\0\0".to_vec();
        app1.extend(tiff);
        let mut j = vec![0xFF, 0xD8, 0xFF, 0xE1];
        j.extend(((app1.len() + 2) as u16).to_be_bytes());
        j.extend(app1);
        j.extend([0xFF, 0xDA, 0, 2]);
        j
    }

    #[test]
    fn finds_exif_thumbnail() {
        let thumb = [0xFF, 0xD8, 1, 2, 3, 0xFF, 0xD9];
        for le in [true, false] {
            let j = jpeg_with_thumb(&thumb, le);
            assert_eq!(exif_thumbnail(&j), Some(&thumb[..]));
            // Cut short: the thumbnail isn't all there.
            assert_eq!(exif_thumbnail(&j[..j.len() - 8]), None);
        }
        assert_eq!(exif_thumbnail(b"not a jpeg"), None);
        assert_eq!(exif_thumbnail(&[0xFF, 0xD8, 0xFF, 0xDA, 0, 2]), None);
    }
}
