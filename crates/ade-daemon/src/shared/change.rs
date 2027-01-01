//! One signed change, and the checks that it has to pass by itself.

use std::collections::BTreeMap;

use anyhow::{Context, Result, anyhow, ensure};
use ed25519_dalek::{Signature, Signer, SigningKey, VerifyingKey};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;
use sha2::{Digest, Sha256};

use crate::{hex, unhex};

/// Before the text that is signed, so that a signature is good for one purpose only.
const CHANGE: &str = "ade-change-1\n";
pub const ANSWER: &str = "ade-answer-1\n";

pub const MAX_CONTENT: usize = 64 * 1024;
/// The content and everything around it.
const MAX_BODY: usize = MAX_CONTENT + 16 * 1024;
const MAX_ITEM: usize = 200;
/// What is said about a machine: its name and its addresses.
const MAX_CARD: usize = 4 * 1024;
/// That, and everything around it. Who was added is kept also when nothing else of a machine is.
const MAX_CARD_BODY: usize = 10 * 1024;
/// Of one machine.
pub const MAX_CHANGES: u64 = 20_000;
/// All that a group ever had, with those that were removed.
pub const MAX_MACHINES: usize = 64;

/// A text and its signature, as they travel and as they are kept.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Signed {
    pub body: String,
    pub signature: String,
}

impl Signed {
    /// About how many bytes it has on its way.
    pub fn size(&self) -> usize {
        self.body.len() + self.signature.len() + 50
    }
}

/// A new content for one item. `docs/shared-settings.md` says what each part is for.
#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Change {
    pub group: String,
    pub machine: String,
    pub number: u64,
    pub previous: String,
    pub seen: BTreeMap<String, u64>,
    pub at: i64,
    pub item: String,
    /// As text, because many small parts need far more memory than their text.
    pub content: Box<RawValue>,
}

/// A change whose signature fits.
#[derive(Clone, Debug)]
pub struct Entry {
    pub signed: Signed,
    pub change: Change,
    /// The SHA-256 of the body.
    pub print: String,
}

impl Entry {
    pub fn read(signed: Signed) -> Result<Self> {
        ensure!(signed.body.len() <= MAX_BODY, "the change is too large");
        let change: Change = serde_json::from_str(&signed.body).context("this is no change")?;
        check(&change, &signed.body)?;
        verify(&change.machine, CHANGE, &signed)?;
        Ok(Self {
            print: print_of(&signed.body),
            signed,
            change,
        })
    }

    /// One that was checked before it was saved here.
    pub fn saved(signed: Signed) -> Result<Self> {
        Ok(Self {
            change: serde_json::from_str(&signed.body)?,
            print: print_of(&signed.body),
            signed,
        })
    }

    pub fn sign(key: &SigningKey, change: Change) -> Result<Self> {
        let body = serde_json::to_string(&change)?;
        check(&change, &body)?;
        let signed = sign(key, CHANGE, body);
        Ok(Self {
            print: print_of(&signed.body),
            signed,
            change,
        })
    }

    pub fn size(&self) -> usize {
        self.signed.size()
    }

    /// Whether the machine of this change knew the other one when it made it.
    pub fn knew(&self, other: &Self) -> bool {
        let (mine, other) = (&self.change, &other.change);
        if mine.machine == other.machine {
            return mine.number > other.number;
        }
        mine.seen.get(&other.machine) >= Some(&other.number)
    }
}

/// What is wrong in every group.
fn check(change: &Change, body: &str) -> Result<()> {
    let item = &change.item;
    let fits = |c: u8| c.is_ascii_alphanumeric() || b"._-/".contains(&c);
    ensure!(
        (1..=MAX_ITEM).contains(&item.len()) && item.bytes().all(fits),
        "the name of a setting has characters that it cannot have"
    );
    let is_number = |number: &u64| *number <= MAX_CHANGES;
    ensure!(
        change.number > 0 && is_number(&change.number) && change.seen.values().all(is_number),
        "a computer can make at most 20,000 changes"
    );
    ensure!(change.seen.len() <= MAX_MACHINES, "too many machines");
    ensure!(
        !change.seen.contains_key(&change.machine),
        "a change cannot name itself"
    );
    let size = change.content.get().len();
    ensure!(
        size <= MAX_CONTENT && body.len() <= MAX_BODY,
        "a setting can have at most 64 KB"
    );
    ensure!(
        !item.starts_with("machine/") || (size <= MAX_CARD && body.len() <= MAX_CARD_BODY),
        "a name with its addresses can have at most 4 KB"
    );
    Ok(())
}

pub fn sign(key: &SigningKey, purpose: &str, body: String) -> Signed {
    let signature = key.sign(format!("{purpose}{body}").as_bytes());
    Signed {
        signature: hex(&signature.to_bytes()),
        body,
    }
}

/// An error when this text was not signed by this machine for this purpose.
pub fn verify(machine: &str, purpose: &str, signed: &Signed) -> Result<()> {
    let key = unhex::<32>(machine).context("this is not the id of a machine")?;
    let key = VerifyingKey::from_bytes(&key).map_err(|_| anyhow!("this is not a key"))?;
    let signature = unhex::<64>(&signed.signature).context("this is not a signature")?;
    let text = format!("{purpose}{}", signed.body);
    key.verify_strict(text.as_bytes(), &Signature::from_bytes(&signature))
        .map_err(|_| anyhow!("the signature is wrong"))
}

/// What a request is signed for. Otherwise one could be sent to another path.
pub fn request_to(path: &str) -> String {
    format!("ade-request-1\n{path}\n")
}

pub fn id_of(key: &SigningKey) -> String {
    hex(key.verifying_key().as_bytes())
}

pub fn print_of(body: &str) -> String {
    hex(&Sha256::digest(body.as_bytes()))
}
