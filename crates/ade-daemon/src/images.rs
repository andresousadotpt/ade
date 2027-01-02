//! The image files that the server keeps in `images` in its data folder. The name of each file is
//! the SHA-256 of its content, so the same image is there only once.

use std::collections::HashSet;
use std::io::{ErrorKind, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use anyhow::{Context, Result};
use base64::Engine;
use base64::prelude::{BASE64_STANDARD, BASE64_STANDARD_NO_PAD};
use rusqlite::params;
use sha2::{Digest, Sha256};

use crate::acp::Picture;
use crate::describe::{shorten, visible_line};
use crate::model::{Image, ImageKind};
use crate::store::{self, Store, now_ms};
use crate::{files, log};

pub const MAX_BYTES: usize = 10 * 1024 * 1024;
/// How many images one message can have.
pub const MAX_IN_MESSAGE: usize = 10;
/// How long a file stays that no message uses.
const UNUSED_TIME: Duration = Duration::from_secs(24 * 60 * 60);
const MAX_NAME: usize = 200;

pub struct Images {
    folder: PathBuf,
    store: Arc<Store>,
}

impl Images {
    /// Also deletes the files that nothing has used for a day. Call this before anything can add
    /// new ones.
    pub async fn open(data: &Path, store: Arc<Store>) -> Result<Self> {
        let folder = data.join("images");
        std::fs::create_dir_all(&folder).context("cannot make the folder for images")?;
        let folder = folder.canonicalize()?;
        let images = Self { folder, store };
        images.clean().await?;
        Ok(images)
    }

    /// Deletes the files that no session shows any more, a day after they came.
    pub async fn clean(&self) -> Result<()> {
        let waiting: HashSet<String> = {
            let sessions = self.store.sessions();
            let sessions = sessions.borrow();
            let messages = sessions.values().flat_map(|entry| &entry.queue.messages);
            let images = messages.flat_map(|message| &message.images);
            images.map(|image| image.id.clone()).collect()
        };
        let before = now_ms() - UNUSED_TIME.as_millis() as i64;
        let known = self.store.write(move |conn| {
            let unused: Vec<String> = conn
                .prepare(
                    "SELECT id FROM images WHERE added_at < ?1
                        AND id NOT IN (SELECT image FROM image_uses)",
                )?
                .query_map([before], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            for id in unused.iter().filter(|id| !waiting.contains(*id)) {
                conn.execute("DELETE FROM images WHERE id = ?1", params![id])?;
            }
            let known: HashSet<String> = conn
                .prepare("SELECT id FROM images")?
                .query_map([], |row| row.get(0))?
                .collect::<rusqlite::Result<_>>()?;
            Ok(known)
        })?;
        let known = known.await??;
        for entry in std::fs::read_dir(&self.folder)? {
            let entry = entry?;
            let name = entry.file_name();
            let id = name.to_str().and_then(|name| name.split('.').next());
            if id.is_some_and(|id| known.contains(id)) {
                continue;
            }
            // A new file without a note can be from a server that was just killed.
            let age = entry.metadata()?.modified()?.elapsed().unwrap_or_default();
            if age > UNUSED_TIME
                && let Err(error) = std::fs::remove_file(entry.path())
            {
                log(format_args!("cannot delete an old image: {error}"));
            }
        }
        Ok(())
    }

    /// Where the file of an image is.
    pub fn path(&self, image: &Image) -> PathBuf {
        let ending = match image.kind {
            ImageKind::Png => "png",
            ImageKind::Jpeg => "jpg",
            ImageKind::Gif => "gif",
            ImageKind::Webp => "webp",
        };
        self.folder.join(format!("{}.{ending}", image.id))
    }

    pub async fn content(&self, image: &Image) -> std::io::Result<Vec<u8>> {
        let path = self.path(image);
        tokio::task::spawn_blocking(move || std::fs::read(path)).await?
    }

    /// Keeps a file and notes that it is there. Nothing if it is not an image that ADE can show.
    pub async fn add(&self, content: Vec<u8>, name: &str) -> Result<Option<Image>> {
        let Some(image) = self.keep(content, name).await? else {
            return Ok(None);
        };
        let added = image.clone();
        let noted = self
            .store
            .write(move |conn| store::save_image(conn, &added))?;
        noted.await??;
        Ok(Some(image))
    }

    /// Like `add`, but the caller has to save the note.
    async fn keep(&self, content: Vec<u8>, name: &str) -> Result<Option<Image>> {
        if content.len() > MAX_BYTES {
            return Ok(None);
        }
        let Some(header) = crate::image_header::read(&content) else {
            return Ok(None);
        };
        let image = Image {
            id: Sha256::digest(&content)
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
            kind: header.kind,
            width: header.width,
            height: header.height,
            bytes: content.len() as u64,
            name: clean_name(name),
        };
        let path = self.path(&image);
        tokio::task::spawn_blocking(move || write_once(&path, &content)).await??;
        Ok(Some(image))
    }

    /// Finds the images of a message. An error is for the user to read.
    pub async fn find(&self, ids: Vec<String>) -> Result<Vec<Image>, String> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        if ids.len() > MAX_IN_MESSAGE {
            return Err(format!(
                "a message can have at most {MAX_IN_MESSAGE} images"
            ));
        }
        let found = self.store.read(move |conn| {
            ids.iter()
                .map(|id| store::read_image(conn, id))
                .collect::<Result<Option<Vec<_>>>>()
        });
        let found = found.await.map_err(|error| {
            log(format_args!("cannot read images: {error:#}"));
            "ADE cannot read the images of this message"
        })?;
        found.ok_or_else(|| "ADE does not have one of these images any more. Add it again".into())
    }

    /// Takes over an image that an agent sent. An error is the name to show in its place.
    pub async fn take(&self, picture: Picture, folder: &str) -> Result<Image, String> {
        let name = picture.name();
        let label = || clean_name(&name);
        let encoded = match picture.data {
            Some(data) => Some(data),
            None => picture.uri.as_deref().and_then(data_in_address),
        };
        let content = if let Some(data) = encoded {
            tokio::task::spawn_blocking(move || decode(&data))
                .await
                .ok()
                .flatten()
        } else {
            let path = picture
                .uri
                .as_deref()
                .and_then(|uri| files::inside(folder, uri))
                .ok_or_else(label)?;
            let folder = PathBuf::from(folder);
            let read = move || files::read_whole(&folder, &path, MAX_BYTES as u64);
            tokio::task::spawn_blocking(read).await.ok().flatten()
        };
        let kept = self.keep(content.ok_or_else(label)?, &name).await;
        kept.map_err(|error| {
            log(format_args!("cannot keep an image: {error:#}"));
            label()
        })?
        .ok_or_else(label)
    }

    /// The image as a part of a message to an agent that can see it.
    pub async fn for_agent(&self, image: &Image) -> std::io::Result<serde_json::Value> {
        let content = self.content(image).await?;
        let encode = move || BASE64_STANDARD.encode(content);
        let data = tokio::task::spawn_blocking(encode).await?;
        Ok(serde_json::json!({ "type": "image", "mimeType": image.kind, "data": data }))
    }
}

/// Writes a file that is complete as soon as it has its name.
fn write_once(path: &Path, content: &[u8]) -> std::io::Result<()> {
    if path
        .symlink_metadata()
        .is_ok_and(|about| about.is_file() && about.len() == content.len() as u64)
    {
        return Ok(());
    }
    let new = path.with_extension(format!("{}.new", crate::random_id()));
    let mut file = std::fs::File::options()
        .write(true)
        .create_new(true)
        .open(&new)?;
    let written = file
        .write_all(content)
        .and_then(|()| file.sync_all())
        .and_then(|()| std::fs::rename(&new, path));
    if written.is_err()
        && let Err(error) = std::fs::remove_file(&new)
        && error.kind() != ErrorKind::NotFound
    {
        log(format_args!("cannot delete half an image: {error}"));
    }
    written
}

/// The data of a `data:` address of an image.
fn data_in_address(uri: &str) -> Option<String> {
    let (about, data) = uri.strip_prefix("data:image/")?.split_once(',')?;
    about.ends_with(";base64").then(|| data.to_owned())
}

/// Nothing if it is not Base64, or too large.
fn decode(data: &str) -> Option<Vec<u8>> {
    if data.len() > MAX_BYTES.div_ceil(3) * 4 {
        return None;
    }
    BASE64_STANDARD
        .decode(data)
        .or_else(|_| BASE64_STANDARD_NO_PAD.decode(data))
        .ok()
        .filter(|content| !content.is_empty())
}

/// The last part of a name that can be a path, for people.
fn clean_name(name: &str) -> String {
    let last = name.trim_end_matches('/').rsplit('/').next();
    let name = visible_line(last.unwrap_or_default().trim());
    match name.as_ref() {
        "" => "image".to_owned(),
        name => shorten(name.to_owned(), MAX_NAME),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_should_be_short_and_plain() {
        assert_eq!(clean_name("/a/b/shot 1.png"), "shot 1.png");
        assert_eq!(clean_name("  "), "image");
        assert_eq!(clean_name("a\u{202e}\n.png"), "a<U+202E><U+000A>.png");
        assert_eq!(clean_name(&"x".repeat(500)).chars().count(), MAX_NAME + 1);
    }

    #[test]
    fn data_should_be_read_with_and_without_padding() {
        assert_eq!(decode("aGk=").as_deref(), Some(&b"hi"[..]));
        assert_eq!(decode("aGk").as_deref(), Some(&b"hi"[..]));
        assert_eq!(decode("not base64!"), None);
        assert_eq!(decode(""), None);
        let address = data_in_address("data:image/png;base64,aGk=");
        assert_eq!(address.as_deref(), Some("aGk="));
        assert_eq!(data_in_address("data:text/html;base64,aGk="), None);
        assert_eq!(data_in_address("https://example.com/a.png"), None);
    }
}
