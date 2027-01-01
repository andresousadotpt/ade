//! Looks at data of Git before Git itself unpacks it. A few bytes can describe a file of many
//! gigabytes, and Git keeps each one in memory.

use flate2::{Decompress, FlushDecompress, Status};

/// Of one object, when it is unpacked. GitHub has the same limit for a file.
const MAX_OBJECT: u64 = 100 * 1024 * 1024;
/// Of all objects together.
const MAX_ALL: u64 = 4 * 1024 * 1024 * 1024;

const WRONG: &str = "The code that came is not complete";
const TOO_LARGE: &str = "The code that came has a file of more than 100 MB, or more than 4 GB in \
                         all, so ADE does not unpack it";

/// Reads the sizes of everything in a pack. `id` is how long the id of an object is.
pub fn check(data: &[u8], id: usize) -> Result<(), &'static str> {
    let count = match data.get(..12) {
        Some([b'P', b'A', b'C', b'K', 0, 0, 0, 2, count @ ..]) => {
            u32::from_be_bytes(count.try_into().map_err(|_| WRONG)?)
        }
        _ => return Err(WRONG),
    };
    let (mut rest, mut all) = (&data[12..], 0_u64);
    for _ in 0..count {
        let first = take(&mut rest)?;
        let size = number(&mut rest, first, 4)?;
        match (first >> 4) & 7 {
            1..=4 => {}
            // The place of another object in this pack.
            6 => while take(&mut rest)? & 0x80 != 0 {},
            7 => rest = rest.get(id..).ok_or(WRONG)?,
            _ => return Err(WRONG),
        }
        let is_change = (first >> 4) & 7 >= 6;
        let start = unpack(&mut rest, size)?;
        let mut largest = size;
        if is_change {
            // The size of the object before, and the one after.
            let mut start = &start[..];
            for _ in 0..2 {
                let first = take(&mut start)?;
                largest = largest.max(number(&mut start, first, 7)?);
            }
        }
        all = all.saturating_add(largest);
        if largest > MAX_OBJECT || all > MAX_ALL {
            return Err(TOO_LARGE);
        }
    }
    Ok(())
}

fn take(rest: &mut &[u8]) -> Result<u8, &'static str> {
    let (first, after) = rest.split_first().ok_or(WRONG)?;
    *rest = after;
    Ok(*first)
}

/// A number whose lowest `bits` are in the first byte, and the others in those that follow.
fn number(rest: &mut &[u8], first: u8, bits: u32) -> Result<u64, &'static str> {
    let mut number = u64::from(first) & ((1 << bits) - 1);
    let (mut byte, mut shift) = (first, bits);
    while byte & 0x80 != 0 {
        byte = take(rest)?;
        let part = u64::from(byte & 0x7f);
        if shift >= 57 {
            return Err(WRONG);
        }
        number |= part << shift;
        shift += 7;
    }
    Ok(number)
}

/// Goes past one object, and gives its first bytes.
fn unpack(rest: &mut &[u8], size: u64) -> Result<Vec<u8>, &'static str> {
    if size > MAX_OBJECT {
        return Err(TOO_LARGE);
    }
    let mut stream = Decompress::new(true);
    let mut start = Vec::new();
    let mut out = [0; 16 * 1024];
    loop {
        let (read, made) = (stream.total_in(), stream.total_out());
        let status = stream.decompress(rest, &mut out, FlushDecompress::None);
        let status = status.map_err(|_| WRONG)?;
        let read = usize::try_from(stream.total_in() - read).map_err(|_| WRONG)?;
        let made = usize::try_from(stream.total_out() - made).map_err(|_| WRONG)?;
        *rest = &rest[read..];
        let room = 32_usize.saturating_sub(start.len());
        start.extend_from_slice(&out[..made.min(room)]);
        if stream.total_out() > size {
            return Err(WRONG);
        }
        match status {
            Status::StreamEnd if stream.total_out() == size => return Ok(start),
            Status::StreamEnd => return Err(WRONG),
            _ if read == 0 && made == 0 => return Err(WRONG),
            _ => {}
        }
    }
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::process::{Command, Stdio};

    use super::*;

    fn packed(data: &[u8]) -> Vec<u8> {
        let mut out = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
        out.write_all(data).unwrap();
        out.finish().unwrap()
    }

    fn head(kind: u8, mut size: usize) -> Vec<u8> {
        let mut out = vec![kind << 4 | (size & 15) as u8];
        size >>= 4;
        while size > 0 {
            *out.last_mut().unwrap() |= 0x80;
            out.push((size & 127) as u8);
            size >>= 7;
        }
        out
    }

    fn var(mut size: usize) -> Vec<u8> {
        let mut out = vec![(size & 127) as u8];
        size >>= 7;
        while size > 0 {
            *out.last_mut().unwrap() |= 0x80;
            out.push((size & 127) as u8);
            size >>= 7;
        }
        out
    }

    fn pack(objects: &[Vec<u8>]) -> Vec<u8> {
        let mut out = b"PACK\0\0\0\x02".to_vec();
        out.extend((objects.len() as u32).to_be_bytes());
        out.extend(objects.concat());
        out.extend([0; 20]);
        out
    }

    #[test]
    fn a_small_change_that_makes_a_large_file_should_be_found() {
        let file = [head(3, 3), packed(b"abc")].concat();
        let change = |size: usize| {
            let words = [var(3), var(size), b"\x90\x03".to_vec()].concat();
            [head(7, words.len()), vec![1; 20], packed(&words)].concat()
        };
        assert_eq!(check(&pack(&[file.clone(), change(3)]), 20), Ok(()));
        let large = check(&pack(&[file.clone(), change(1 << 30)]), 20);
        assert_eq!(large, Err(TOO_LARGE));
        // A file that says that it is smaller than it is.
        let wrong = [head(3, 2), packed(b"abc")].concat();
        assert_eq!(check(&pack(&[wrong]), 20), Err(WRONG));
        for bad in [&b"PACK"[..], b"", b"PACK\0\0\0\x02\xff\xff\xff\xff"] {
            assert_eq!(check(bad, 20), Err(WRONG));
        }
    }

    #[test]
    fn what_git_packs_should_be_read_to_its_end() {
        let place = tempfile::tempdir().unwrap();
        let git = |args: &[&str], input: &str| {
            let mut child = Command::new("git")
                .args(["-c", "user.name=A", "-c", "user.email=a@example.com"])
                .args(args)
                .current_dir(place.path())
                .env("GIT_CONFIG_GLOBAL", "/dev/null")
                .stdin(Stdio::piped())
                .stdout(Stdio::piped())
                .spawn()
                .unwrap();
            let mut stdin = child.stdin.take().unwrap();
            stdin.write_all(input.as_bytes()).unwrap();
            drop(stdin);
            let done = child.wait_with_output().unwrap();
            assert!(done.status.success());
            done.stdout
        };
        git(&["init", "-q"], "");
        for count in [3_000, 3_001, 3_002] {
            let text: String = (0..count).map(|n| format!("line {n}\n")).collect();
            std::fs::write(place.path().join("a.txt"), text).unwrap();
            git(&["add", "."], "");
            git(&["commit", "-qm", "x"], "");
        }
        for offsets in ["--delta-base-offset", "--no-reuse-delta"] {
            let args = ["pack-objects", "--revs", "--stdout", "-q", offsets];
            let data = git(&args, "HEAD\n");
            assert_eq!(check(&data, 20), Ok(()));
            let cut = &data[..data.len() - 60];
            assert!(check(cut, 20).is_err());
        }
    }
}
