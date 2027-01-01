//! The files of the phone app. They are read once at the start, so a request can only give a name
//! that was in the folder then.

use std::collections::HashMap;
use std::path::Path;

use anyhow::{Context, Result, bail};
use axum::body::Bytes;

/// Far more than the app needs. Stops a wrong folder from filling the memory.
const MAX_BYTES: u64 = 32 * 1024 * 1024;
const MAX_FILES: usize = 1_000;
const MAX_DEPTH: usize = 8;

pub struct AppFile {
    pub content: Bytes,
    pub content_type: &'static str,
    /// Whether the name changes with the content, so that a browser may keep it.
    pub keep: bool,
}

/// Files by path, as `/assets/name.js`. The start page is also there as `/`.
pub struct AppFiles(HashMap<String, AppFile>);

impl AppFiles {
    pub fn read(folder: &Path) -> Result<Self> {
        let mut files = HashMap::new();
        let mut left = MAX_BYTES;
        read_folder(folder, "", MAX_DEPTH, &mut files, &mut left)
            .context("cannot read the folder of --phone-files")?;
        let Some(start) = files.get("/index.html") else {
            bail!("the folder of --phone-files has no index.html");
        };
        let start = AppFile {
            content: start.content.clone(),
            ..*start
        };
        files.insert("/".to_owned(), start);
        Ok(Self(files))
    }

    pub fn get(&self, path: &str) -> Option<&AppFile> {
        self.0.get(path)
    }
}

fn read_folder(
    folder: &Path,
    prefix: &str,
    depth: usize,
    files: &mut HashMap<String, AppFile>,
    left: &mut u64,
) -> Result<()> {
    for entry in std::fs::read_dir(folder)? {
        let entry = entry?;
        let name = entry.file_name();
        // Hidden files are never part of the app.
        let Some(name) = name.to_str().filter(|name| !name.starts_with('.')) else {
            continue;
        };
        let path = format!("{prefix}/{name}");
        // The type of a link is "link", so this never follows one.
        let kind = entry.file_type()?;
        if kind.is_dir() {
            if depth == 0 {
                bail!("it has too many folders inside each other");
            }
            read_folder(&entry.path(), &path, depth - 1, files, left)?;
        } else if kind.is_file() {
            let size = entry.metadata()?.len();
            if size > *left || files.len() >= MAX_FILES {
                bail!("it is too large for an app");
            }
            *left -= size;
            let file = AppFile {
                content: std::fs::read(entry.path())?.into(),
                content_type: content_type(name),
                keep: has_content_hash(name),
            };
            files.insert(path, file);
        }
    }
    Ok(())
}

fn content_type(name: &str) -> &'static str {
    match name.rsplit_once('.').map_or("", |(_, ending)| ending) {
        "html" => "text/html; charset=utf-8",
        "js" | "mjs" => "text/javascript; charset=utf-8",
        "css" => "text/css; charset=utf-8",
        "json" | "map" => "application/json",
        "webmanifest" => "application/manifest+json",
        "txt" => "text/plain; charset=utf-8",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        "webp" => "image/webp",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "wasm" => "application/wasm",
        _ => "application/octet-stream",
    }
}

/// Whether the name looks like `index-Bq3_x9Zk.js`, as Vite makes them. A hash without a capital
/// or a digit is rare. It then only costs one more download, while a wrong yes would keep an old
/// file, such as `icon-maskable.png`.
fn has_content_hash(name: &str) -> bool {
    let Some((stem, ending)) = name.rsplit_once('.') else {
        return false;
    };
    let Some((rest, hash)) = stem
        .len()
        .checked_sub(8)
        .and_then(|at| stem.split_at_checked(at))
    else {
        return false;
    };
    ending != "html"
        && rest.len() > 1
        && rest.ends_with('-')
        && hash
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
        && hash
            .bytes()
            .any(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

#[cfg(test)]
mod tests {
    use super::has_content_hash;

    #[test]
    fn only_names_with_a_content_hash_should_be_kept() {
        for name in ["index-Bq3_x9Zk.js", "a-b-D-s7f_Q2.css"] {
            assert!(has_content_hash(name), "{name}");
        }
        for name in [
            "index.html",
            "index-Bq3_x9Zk.html",
            "icon-maskable.png",
            "apple-touch-icon.png",
            "-Bq3_x9Zk.js",
            "manifest.webmanifest",
            "icon-512.png",
            "é-é3.js",
            "js",
        ] {
            assert!(!has_content_hash(name), "{name}");
        }
    }
}
