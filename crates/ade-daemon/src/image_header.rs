//! Finds the type and the size of an image in the first part of its file. `docs/chat.md` names the
//! four types.
//!
//! The files come from agents and from other places, so nothing in them is trusted: every read has
//! a check, and no pixel is decoded.

use crate::model::ImageKind;

const MAX_PIXELS: u64 = 50_000_000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Header {
    pub kind: ImageKind,
    /// As people see it: a photo that is stored on its side is turned first.
    pub width: u32,
    pub height: u32,
}

/// Nothing if this is not one of the four types, or if it is broken or too large.
pub fn read(file: &[u8]) -> Option<Header> {
    let kind = kind(file)?;
    let (width, height) = match kind {
        ImageKind::Png => png(file)?,
        ImageKind::Jpeg => jpeg(file)?,
        ImageKind::Gif => gif(file)?,
        ImageKind::Webp => webp(file)?,
    };
    let pixels = u64::from(width) * u64::from(height);
    (1..=MAX_PIXELS).contains(&pixels).then_some(Header {
        kind,
        width,
        height,
    })
}

/// The type that the first bytes stand for.
pub fn kind(file: &[u8]) -> Option<ImageKind> {
    if file.starts_with(b"\x89PNG\r\n\x1a\n") {
        Some(ImageKind::Png)
    } else if file.starts_with(b"\xff\xd8\xff") {
        Some(ImageKind::Jpeg)
    } else if file.starts_with(b"GIF87a") || file.starts_with(b"GIF89a") {
        Some(ImageKind::Gif)
    } else if file.starts_with(b"RIFF") && file.get(8..12) == Some(b"WEBP") {
        Some(ImageKind::Webp)
    } else {
        None
    }
}

fn bytes<const N: usize>(file: &[u8], at: usize) -> Option<[u8; N]> {
    file.get(at..at.checked_add(N)?)?.try_into().ok()
}

fn png(file: &[u8]) -> Option<(u32, u32)> {
    if bytes(file, 8)? != *b"\0\0\0\x0dIHDR" {
        return None;
    }
    let size = |at| bytes(file, at).map(u32::from_be_bytes);
    Some((size(16)?, size(20)?))
}

fn gif(file: &[u8]) -> Option<(u32, u32)> {
    let size = |at| bytes(file, at).map(u16::from_le_bytes).map(u32::from);
    Some((size(6)?, size(8)?))
}

fn webp(file: &[u8]) -> Option<(u32, u32)> {
    match &bytes(file, 12)? {
        // Lossy: a key frame, whose sizes have 14 bits.
        b"VP8 " => {
            let size = |at| Some(u32::from(u16::from_le_bytes(bytes(file, at)?) & 0x3fff));
            (bytes(file, 23)? == [0x9d, 0x01, 0x2a]).then_some((size(26)?, size(28)?))
        }
        // Lossless: both sizes less one, 14 bits each.
        b"VP8L" => {
            let bits = u32::from_le_bytes(bytes(file, 21)?);
            (*file.get(20)? == 0x2f).then_some(((bits & 0x3fff) + 1, ((bits >> 14) & 0x3fff) + 1))
        }
        // With extras: both sizes less one, 24 bits each.
        b"VP8X" => {
            let size = |at| {
                let [a, b, c] = bytes(file, at)?;
                Some(u32::from_le_bytes([a, b, c, 0]) + 1)
            };
            Some((size(24)?, size(27)?))
        }
        _ => None,
    }
}

/// Goes from one segment to the next until the one with the size.
fn jpeg(file: &[u8]) -> Option<(u32, u32)> {
    let mut at = 2;
    let mut on_its_side = false;
    loop {
        if *file.get(at)? != 0xff {
            return None;
        }
        // Any number of these can come before a marker.
        while *file.get(at)? == 0xff {
            at += 1;
        }
        let marker = *file.get(at)?;
        at += 1;
        let length = usize::from(u16::from_be_bytes(bytes(file, at)?));
        let segment = file.get(at..at.checked_add(length)?)?.get(2..)?;
        match marker {
            0xc0..=0xcf if ![0xc4, 0xc8, 0xcc].contains(&marker) => {
                let size = |at| bytes(segment, at).map(u16::from_be_bytes).map(u32::from);
                let (height, width) = (size(1)?, size(3)?);
                return Some(if on_its_side {
                    (height, width)
                } else {
                    (width, height)
                });
            }
            0xe1 => {
                if let Some(exif) = segment.strip_prefix(b"Exif\0\0") {
                    on_its_side = matches!(orientation(exif), Some(5..=8));
                }
            }
            // The pixels start, or the file ends, without a size. Markers without a length are
            // only for the pixels.
            0xd0..=0xda | 0x00 | 0x01 => return None,
            _ => {}
        }
        at += length;
    }
}

/// How a camera held the picture, from the first list of its notes.
fn orientation(exif: &[u8]) -> Option<u16> {
    let big = match &bytes(exif, 0)? {
        b"MM\0*" => true,
        b"II*\0" => false,
        _ => return None,
    };
    let short = |at| {
        let number = bytes(exif, at)?;
        Some(if big {
            u16::from_be_bytes(number)
        } else {
            u16::from_le_bytes(number)
        })
    };
    let start = bytes(exif, 4)?;
    let start = if big {
        u32::from_be_bytes(start)
    } else {
        u32::from_le_bytes(start)
    };
    let start = usize::try_from(start).ok()?;
    let count = usize::from(short(start)?);
    let notes = start.checked_add(2)?;
    (0..count).find_map(|index| {
        let note = notes.checked_add(index * 12)?;
        (short(note)? == 0x0112).then(|| short(note.checked_add(8)?))?
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(width: u32, height: u32) -> Vec<u8> {
        let mut file = b"\x89PNG\r\n\x1a\n\0\0\0\x0dIHDR".to_vec();
        file.extend(width.to_be_bytes());
        file.extend(height.to_be_bytes());
        file
    }

    fn webp(chunk: &[u8]) -> Vec<u8> {
        [b"RIFF\0\0\0\0WEBP", chunk].concat()
    }

    /// 300 times 200 pixels, held like this.
    fn jpeg(orientation: u8) -> Vec<u8> {
        let exif = [
            b"\xff\xe1\0\x22Exif\0\0MM\0*\0\0\0\x08\0\x01\x01\x12\0\x03\0\0\0\x01\0".as_slice(),
            &[orientation, 0, 0, 0, 0, 0, 0],
        ]
        .concat();
        let size = b"\xff\xff\xc2\0\x0b\x08\0\xc8\x01\x2c\x01\x01\x11\0";
        [b"\xff\xd8\xff\xe0\0\x04ab".as_slice(), &exif, size].concat()
    }

    fn all() -> Vec<(Vec<u8>, ImageKind, (u32, u32))> {
        vec![
            (png(300, 200), ImageKind::Png, (300, 200)),
            (jpeg(1), ImageKind::Jpeg, (300, 200)),
            (jpeg(6), ImageKind::Jpeg, (200, 300)),
            (b"GIF89a\x2c\x01\xc8\0".to_vec(), ImageKind::Gif, (300, 200)),
            (
                webp(b"VP8 \0\0\0\0\0\0\0\x9d\x01\x2a\x2c\x41\xc8\x40"),
                ImageKind::Webp,
                (300, 200),
            ),
            (
                webp(
                    &[
                        b"VP8L\0\0\0\0\x2f".as_slice(),
                        &(299_u32 | 199 << 14).to_le_bytes(),
                    ]
                    .concat(),
                ),
                ImageKind::Webp,
                (300, 200),
            ),
            (
                webp(b"VP8X\0\0\0\0\0\0\0\0\x2b\x01\0\xc7\0\0"),
                ImageKind::Webp,
                (300, 200),
            ),
        ]
    }

    #[test]
    fn every_type_should_give_its_size() {
        for (file, kind, (width, height)) in all() {
            let expected = Header {
                kind,
                width,
                height,
            };
            assert_eq!(read(&file), Some(expected));
        }
    }

    #[test]
    fn broken_files_should_give_nothing_or_a_size_but_never_a_panic() {
        for (file, ..) in all() {
            for end in 0..file.len() {
                let _ = read(&file[..end]);
            }
            for at in 0..file.len() {
                for byte in [0, 1, 0x7f, 0xff] {
                    let mut broken = file.clone();
                    broken[at] = byte;
                    let _ = read(&broken);
                }
            }
        }
        for bad in [
            b"".as_slice(),
            b"<svg xmlns='http://www.w3.org/2000/svg'/>",
            b"\xff\xd8\xff\xda\0\x02",
            b"\xff\xd8\xff\xff\xff\xff",
            b"\xff\xd8\xff\xe0\0\0",
        ] {
            assert_eq!(read(bad), None);
        }
    }

    #[test]
    fn a_size_without_pixels_or_with_too_many_should_be_refused() {
        assert_eq!(read(&png(0, 10)), None);
        assert_eq!(read(&png(u32::MAX, u32::MAX)), None);
        assert!(read(&png(10_000, 5_000)).is_some());
        assert_eq!(read(&png(10_001, 5_000)), None);
    }
}
