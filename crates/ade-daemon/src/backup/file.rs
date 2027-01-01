//! The file: what goes into it, its signature, and sealing it for the 24 words.

use anyhow::{Result, anyhow};
use ed25519_dalek::{Signer, SigningKey};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use zeroize::Zeroizing;

use super::Saved;
use crate::App;
use crate::hex;
use crate::model::Environment;
use crate::shared::change::{Signed, id_of};
use crate::shared::saves::{ForKit, Other, Setting, short_print};
use crate::store::now_ms;
use crate::variables::{Kept, Kind, seal_text};

/// The first line of a file, and what its signature is for.
const BEGINS: &str = "ade-backup-1";
/// How large the part of this computer can be. The settings and the other servers have limits of
/// their own.
const MAX_OWN: usize = 12 * 1024 * 1024;

pub struct Made {
    pub name: String,
    pub bytes: Vec<u8>,
    /// Says whether something changed since another one. No value went into it.
    pub digest: String,
    /// How many variables of other servers it has.
    pub others: usize,
    /// The group that this computer was in.
    pub group: String,
}

/// What the user reads when the words said yes to another key than the one that is here.
pub const OTHER_KEY: &str = "The key for backups of this computer is not the one that your words said yes to. \
                             Choose Change at the recovery kit, and type your words again";

/// Whether the words said yes to this key. Otherwise nobody could open what it signs.
pub fn is_permitted(saved: &Saved, key: &SigningKey) -> bool {
    #[derive(Deserialize)]
    struct Permit {
        computer: String,
    }
    serde_json::from_str(&saved.permit.body)
        .is_ok_and(|permit: Permit| permit.computer == id_of(key))
}

/// The name of the file of this computer in a repository.
fn name_of(computer: &str) -> String {
    format!("ade-backup-{}.age", &computer[..8])
}

/// Whether a file in a repository is called like one of these.
pub fn is_name(name: &str) -> bool {
    let digits = name.strip_prefix("ade-backup-");
    let digits = digits.and_then(|rest| rest.strip_suffix(".age"));
    let is_hex = |byte: u8| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte);
    digits.is_some_and(|digits| digits.len() == 8 && digits.bytes().all(is_hex))
}

#[derive(Serialize)]
struct Backup<'a> {
    computer: &'a str,
    name: &'a str,
    at: i64,
    settings: &'a [Setting],
    servers: &'a [Other],
    variables: Vec<Variable<'a>>,
    boxes: &'a [ForKit],
}

#[derive(Serialize)]
struct Variable<'a> {
    id: &'a str,
    name: &'a str,
    kind: Kind,
    project: Option<&'a str>,
    environment: Option<Environment>,
    value: &'a str,
}

impl<'a> Variable<'a> {
    fn of(kept: &'a Kept) -> Self {
        Self {
            id: &kept.id,
            name: &kept.name,
            kind: kept.kind,
            project: kept.project.as_deref(),
            environment: kept.environment,
            value: kept.value.reveal(),
        }
    }
}

/// The inner error is for the user to read.
pub async fn make(app: &App, saved: &Saved) -> Result<Result<Made, String>> {
    let key = app.backup.key().await?;
    if !is_permitted(saved, &key) {
        return Ok(Err(OTHER_KEY.to_owned()));
    }
    let print = short_print(&saved.recipient);
    let parts = app.shared.backup_parts(&print).await?;
    let (variables, _) = app.agents.variables.for_backup().await?;
    let Saved {
        recipient, permit, ..
    } = saved.clone();
    let work = move || {
        let computer = id_of(&key);
        let mut backup = Backup {
            computer: &computer,
            name: &parts.name,
            at: 0,
            settings: &parts.settings,
            servers: &parts.servers,
            variables: Vec::new(),
            boxes: &parts.boxes,
        };
        let mut digest = Sha256::new();
        digest.update(&recipient);
        digest.update(serde_json::to_vec(&backup)?);
        for one in &variables {
            digest.update(format!("\n{} {} {}", one.id, one.rev, one.updated_at));
        }
        // What this limit is not for.
        let others = serde_json::to_vec(&(&parts.boxes, &parts.settings))?.len();
        backup.at = now_ms();
        backup.variables = variables.iter().map(Variable::of).collect();
        let body = private_json(&backup)?;
        if body.len() - others > MAX_OWN {
            let problem = "The variables of this computer are too large for a backup. It has room \
                           for 12 MB";
            return Ok(Err(problem.to_owned()));
        }
        let signed = SignedPart {
            signature: signature(&key, &body),
            body: &body,
        };
        let text = private_json(&File {
            permit: &permit,
            backup: signed,
        })?;
        let to = recipient.parse().map_err(|_| anyhow!("this is no key"))?;
        let mut bytes = format!("{BEGINS} {print}\n").into_bytes();
        bytes.extend_from_slice(&seal_text(&[to], text.as_bytes())?);
        Ok(Ok(Made {
            name: name_of(&computer),
            bytes,
            digest: hex(&digest.finalize()),
            others: parts.boxes.len(),
            group: parts.group,
        }))
    };
    tokio::task::spawn_blocking(work).await?
}

#[derive(Serialize)]
struct File<'a> {
    permit: &'a Signed,
    backup: SignedPart<'a>,
}

/// Like `Signed`, for a text that is wiped.
#[derive(Serialize)]
struct SignedPart<'a> {
    body: &'a str,
    signature: String,
}

fn signature(key: &SigningKey, body: &str) -> String {
    let mut text = Zeroizing::new(String::with_capacity(BEGINS.len() + 1 + body.len()));
    text.push_str(BEGINS);
    text.push('\n');
    text.push_str(body);
    hex(&key.sign(text.as_bytes()).to_bytes())
}

/// JSON with values in it. It is counted first, because a text that grows leaves copies behind.
fn private_json(of: &impl Serialize) -> Result<Zeroizing<String>> {
    struct Count(usize);
    impl std::io::Write for Count {
        fn write(&mut self, part: &[u8]) -> std::io::Result<usize> {
            self.0 += part.len();
            Ok(part.len())
        }
        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }
    let mut count = Count(0);
    serde_json::to_writer(&mut count, of)?;
    let mut text = Zeroizing::new(Vec::with_capacity(count.0));
    serde_json::to_writer(&mut *text, of)?;
    let text = String::from_utf8(std::mem::take(&mut *text))?;
    Ok(Zeroizing::new(text))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_files_of_backups_should_be_taken_from_a_repository() {
        assert!(is_name("ade-backup-0123abcd.age"));
        for name in [
            "ade-backup-0123abc.age",
            "ade-backup-0123abcD.age",
            "ade-backup-../../ab.age",
            "ade-backup-0123abcd.age.txt",
            "README.md",
        ] {
            assert!(!is_name(name), "{name}");
        }
    }
}
