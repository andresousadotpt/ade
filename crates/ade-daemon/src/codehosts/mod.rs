//! Accounts at GitHub and GitLab, and what ADE reads there. `docs/github-gitlab.md` is the contract.
//!
//! The accounts belong to this computer. The token of one is sealed in the database, and goes only
//! to the address of its account. Nothing that a code host says in an error is passed on, because it
//! could repeat the token.

mod diff;
mod github;
mod gitlab;
mod happened;
mod http;
mod programs;
mod read;
mod send;
mod watch;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use anyhow::{Context, Result};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use tokio::sync::{Notify, watch as channel};
use zeroize::Zeroizing;

use crate::agents::lock;
use crate::secret::Secret;
use crate::store::{Store, now_ms};
use crate::variables::{key_for_sealing, read_key, seal_text, unseal};

pub use happened::{Event, Look, Seen, Wanted, What, look as look_for_news};
pub use http::{ask, routes};
pub use read::{ItemKind, check_project};
use send::{Live, Problem, Sender};
pub use send::{connector, is_small};
pub use watch::{Parts, run as watch};

const MAX_ACCOUNTS: usize = 20;
const MAX_TOKEN: usize = 500;
const MAX_CERTIFICATE: usize = 64 * 1024;
const MAX_ADDRESS: usize = 300;
/// In letters.
const MAX_NAME: usize = 60;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Kind {
    Github,
    Gitlab,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum How {
    Token,
    /// `gh` or `glab`.
    Program,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AccountState {
    Ok,
    /// The code host refused it.
    Ended,
}

/// One sign-in at one code host. Nothing in here is secret.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Account {
    id: String,
    kind: Kind,
    address: String,
    login: String,
    name: String,
    /// What the user calls it, such as Work.
    given_name: Option<String>,
    how: How,
    rights: Option<Vec<String>>,
    ends_at: Option<i64>,
    state: AccountState,
    #[serde(serialize_with = "is_some")]
    certificate: Option<String>,
    added_at: i64,
}

fn is_some<S: serde::Serializer>(value: &Option<String>, to: S) -> Result<S::Ok, S::Error> {
    to.serialize_bool(value.is_some())
}

/// What a code host says about a sign-in.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct About {
    login: String,
    name: String,
    /// None: it does not say.
    rights: Option<Vec<String>>,
    ends_at: Option<i64>,
}

/// What the sealed text says about its token.
#[derive(PartialEq, Serialize, Deserialize)]
struct Label {
    account: String,
    kind: Kind,
    address: String,
    login: String,
    /// Of the certificate that the user gave, its SHA-256.
    certificate: Option<String>,
}

/// Where a sign-in is, and with what.
#[derive(Clone)]
pub struct Target {
    kind: Kind,
    address: String,
    certificate: Option<String>,
    with: With,
    /// Who it was when the user connected it. None while they do.
    login: Option<String>,
}

#[derive(Clone)]
enum With {
    Token(Arc<Secret>),
    Program,
}

/// Why a change was refused. The text is for the user.
pub enum Refusal {
    Bad(String),
    Exists,
    Unknown,
    Problem(Problem),
}

impl From<Problem> for Refusal {
    fn from(problem: Problem) -> Self {
        Self::Problem(problem)
    }
}

pub struct CodeHosts {
    store: Arc<Store>,
    /// The folder of the key.
    keys: PathBuf,
    sender: Sender,
    /// One change at a time.
    changing: tokio::sync::Mutex<()>,
    /// What is known of each account while the server runs, by its id.
    live: Mutex<HashMap<String, Arc<Live>>>,
    changes: channel::Sender<u64>,
    /// There is another request to look at.
    watching: Notify,
}

impl CodeHosts {
    pub fn new(data: &Path, store: Arc<Store>, test: Option<String>) -> Result<Self> {
        Ok(Self {
            store,
            keys: data.join("keys"),
            sender: Sender::new(test)?,
            changing: tokio::sync::Mutex::default(),
            live: Mutex::default(),
            changes: channel::Sender::new(0),
            watching: Notify::new(),
        })
    }

    /// There is another project or request to look at.
    pub fn look_soon(&self) {
        self.watching.notify_one();
    }

    /// Changes after every change of an account.
    pub fn changes(&self) -> channel::Receiver<u64> {
        self.changes.subscribe()
    }

    fn changed(&self) {
        self.changes.send_modify(|count| *count += 1);
    }

    fn live(&self, id: &str) -> Arc<Live> {
        Arc::clone(lock(&self.live).entry(id.to_owned()).or_default())
    }

    fn forget(&self, id: &str) {
        lock(&self.live).remove(id);
    }

    pub async fn list(&self) -> Result<Vec<Account>> {
        self.store
            .read(|conn| {
                let mut query =
                    conn.prepare_cached("SELECT * FROM code_accounts ORDER BY added_at, id")?;
                let all = query.query_and_then([], read_account)?;
                all.collect()
            })
            .await
    }

    pub async fn has(&self, id: &str) -> Result<bool> {
        Ok(self.account(id).await?.is_some())
    }

    async fn account(&self, id: &str) -> Result<Option<Account>> {
        let id = id.to_owned();
        let find = move |conn: &Connection| {
            conn.prepare_cached("SELECT * FROM code_accounts WHERE id = ?1")?
                .query_row([id], |row| Ok(read_account(row)))
                .optional()?
                .transpose()
        };
        self.store.read(find).await
    }

    /// The account with its token. The second part is none when the token can't be opened.
    async fn target(&self, id: &str) -> Result<Option<(Account, Option<Target>)>> {
        let Some(account) = self.account(id).await? else {
            return Ok(None);
        };
        let with = match account.how {
            How::Program => Some(With::Program),
            How::Token => {
                let (keys, label) = (self.keys.clone(), account.label());
                let open = move |conn: &Connection| {
                    let sealed: Option<Vec<u8>> = conn
                        .prepare_cached("SELECT sealed FROM code_accounts WHERE id = ?1")?
                        .query_row([&label.account], |row| row.get(0))
                        .optional()?
                        .flatten();
                    Ok(sealed.and_then(|sealed| {
                        let text = unseal(&sealed, &read_key(&keys)?)?;
                        open_token(&text, &label)
                    }))
                };
                let token = self.store.read(open).await?;
                token.map(|token| With::Token(Arc::new(token)))
            }
        };
        let target = with.map(|with| Target {
            kind: account.kind,
            address: account.address.clone(),
            certificate: account.certificate.clone(),
            with,
            login: Some(account.login.clone()),
        });
        Ok(Some((account, target)))
    }

    /// Asks the code host who this is. Saves nothing.
    async fn check(&self, target: &Target) -> Result<About, Problem> {
        let live = Arc::default();
        let host = self.sender.to(target, &live);
        let about = match target.kind {
            Kind::Github => github::about(&host).await?,
            Kind::Gitlab => gitlab::about(&host).await?,
        };
        // It could hide the token as a name, and that is saved as it is.
        if let With::Token(token) = &target.with {
            let rights = about.rights.iter().flatten();
            let mut texts = rights.chain([&about.login, &about.name]);
            if texts.any(|text| text.contains(token.reveal())) {
                return Err(Problem::Strange);
            }
        }
        Ok(about)
    }

    async fn add(
        &self,
        target: Target,
        given_name: Option<String>,
    ) -> Result<Result<Account, Refusal>> {
        let about = match self.check(&target).await {
            Ok(about) => about,
            Err(problem) => return Ok(Err(problem.into())),
        };
        let _one = self.changing.lock().await;
        let accounts = self.list().await?;
        if accounts.len() >= MAX_ACCOUNTS {
            let words = format!("There is room for {MAX_ACCOUNTS} accounts");
            return Ok(Err(Refusal::Bad(words)));
        }
        let same = |one: &Account| {
            one.kind == target.kind && one.address == target.address && one.login == about.login
        };
        if accounts.iter().any(same) {
            return Ok(Err(Refusal::Exists));
        }
        let account = Account {
            id: crate::random_id(),
            kind: target.kind,
            address: target.address,
            login: about.login,
            name: about.name,
            given_name,
            how: match target.with {
                With::Token(_) => How::Token,
                With::Program => How::Program,
            },
            rights: about.rights,
            ends_at: about.ends_at,
            state: AccountState::Ok,
            certificate: target.certificate,
            added_at: now_ms(),
        };
        self.save(&account, &target.with).await?;
        Ok(Ok(account))
    }

    /// Another token for the same login.
    async fn renew(&self, id: &str, token: Secret) -> Result<Result<Account, Refusal>> {
        let Some(mut account) = self.account(id).await? else {
            return Ok(Err(Refusal::Unknown));
        };
        if account.how == How::Program {
            let words = "This account has no token of its own. Sign in again with its program";
            return Ok(Err(Refusal::Bad(words.to_owned())));
        }
        let target = Target {
            kind: account.kind,
            address: account.address.clone(),
            certificate: account.certificate.clone(),
            with: With::Token(Arc::new(token)),
            login: None,
        };
        let about = match self.check(&target).await {
            Ok(about) => about,
            Err(problem) => return Ok(Err(problem.into())),
        };
        if about.login != account.login {
            let words = "This token is of another account. Add it as an account of its own";
            return Ok(Err(Refusal::Bad(words.to_owned())));
        }
        let _one = self.changing.lock().await;
        // It can be gone by now, or have another name.
        let Some(now) = self.account(id).await? else {
            return Ok(Err(Refusal::Unknown));
        };
        account.given_name = now.given_name;
        account.name = about.name;
        account.rights = about.rights;
        account.ends_at = about.ends_at;
        account.state = AccountState::Ok;
        self.save(&account, &target.with).await?;
        // Nothing of the old token counts any more.
        lock(&self.live).remove(id);
        Ok(Ok(account))
    }

    async fn remove(&self, id: &str) -> Result<bool> {
        let _one = self.changing.lock().await;
        let name = id.to_owned();
        let remove = move |conn: &Connection| {
            Ok(conn.execute("DELETE FROM code_accounts WHERE id = ?1", [name])? > 0)
        };
        let removed = self.store.write(remove)?.await.context("not saved")??;
        lock(&self.live).remove(id);
        self.changed();
        Ok(removed)
    }

    /// What the user calls it. Nothing: its login again.
    async fn call(&self, id: &str, name: Option<String>) -> Result<bool> {
        let _one = self.changing.lock().await;
        let id = id.to_owned();
        let write = move |conn: &Connection| {
            let sql = "UPDATE code_accounts SET given_name = ?2 WHERE id = ?1";
            Ok(conn.execute(sql, params![id, name])? > 0)
        };
        let found = self.store.write(write)?.await.context("not saved")??;
        self.changed();
        Ok(found)
    }

    async fn save(&self, account: &Account, with: &With) -> Result<()> {
        let sealed = match with {
            With::Program => None,
            With::Token(token) => {
                let (keys, label, token) = (self.keys.clone(), account.label(), Arc::clone(token));
                let seal = move || seal_token(&keys, &label, &token);
                Some(tokio::task::spawn_blocking(seal).await??)
            }
        };
        let account = account.clone();
        let write = move |conn: &Connection| {
            conn.execute(
                "INSERT OR REPLACE INTO code_accounts
                     (id, kind, address, login, name, how, rights, ends_at, state, certificate,
                      added_at, sealed, given_name)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13)",
                params![
                    account.id,
                    word(&account.kind)?,
                    account.address,
                    account.login,
                    account.name,
                    word(&account.how)?,
                    account
                        .rights
                        .as_ref()
                        .map(serde_json::to_string)
                        .transpose()?,
                    account.ends_at,
                    word(&account.state)?,
                    account.certificate,
                    account.added_at,
                    sealed,
                    account.given_name
                ],
            )?;
            Ok(())
        };
        self.store.write(write)?.await.context("not saved")??;
        self.changed();
        Ok(())
    }

    /// Notes that the code host refused the sign-in, or takes it again, and what it may do now. `live`
    /// is from before the question: when the account was renewed meanwhile, the answer is about an old
    /// token.
    async fn note(&self, account: &Account, live: &Arc<Live>, state: AccountState) -> Result<()> {
        let rights = live.new_rights().or_else(|| account.rights.clone());
        if account.state == state && account.rights == rights {
            return Ok(());
        }
        let _one = self.changing.lock().await;
        let is_same = lock(&self.live)
            .get(&account.id)
            .is_some_and(|now| Arc::ptr_eq(now, live));
        if !is_same {
            return Ok(());
        }
        let (id, state) = (account.id.clone(), word(&state)?);
        let rights = rights.as_ref().map(serde_json::to_string).transpose()?;
        let write = move |conn: &Connection| {
            let sql = "UPDATE code_accounts SET state = ?2, rights = ?3 WHERE id = ?1";
            conn.execute(sql, params![id, state, rights])?;
            Ok(())
        };
        self.store.write(write)?.await.context("not saved")??;
        self.changed();
        Ok(())
    }
}

impl Account {
    fn label(&self) -> Label {
        Label {
            account: self.id.clone(),
            kind: self.kind,
            address: self.address.clone(),
            login: self.login.clone(),
            certificate: self.certificate.as_ref().map(|text| {
                let hash = Sha256::digest(text.as_bytes());
                hash.iter().map(|byte| format!("{byte:02x}")).collect()
            }),
        }
    }
}

fn read_account(row: &Row<'_>) -> Result<Account> {
    let word = |name: &str| -> Result<serde_json::Value> { Ok(row.get::<_, String>(name)?.into()) };
    let rights: Option<String> = row.get("rights")?;
    Ok(Account {
        id: row.get("id")?,
        kind: serde_json::from_value(word("kind")?)?,
        address: row.get("address")?,
        login: row.get("login")?,
        name: row.get("name")?,
        given_name: row.get("given_name")?,
        how: serde_json::from_value(word("how")?)?,
        rights: rights.map(|text| serde_json::from_str(&text)).transpose()?,
        ends_at: row.get("ends_at")?,
        state: serde_json::from_value(word("state")?)?,
        certificate: row.get("certificate")?,
        added_at: row.get("added_at")?,
    })
}

fn word(value: &impl Serialize) -> Result<String> {
    let value = serde_json::to_value(value)?;
    Ok(value.as_str().context("not a word")?.to_owned())
}

/// The label on one line, and then the token.
fn seal_token(keys: &Path, label: &Label, token: &Secret) -> Result<Vec<u8>> {
    let label = serde_json::to_vec(label)?;
    let room = label.len() + 1 + token.reveal().len();
    let mut text = Zeroizing::new(Vec::with_capacity(room));
    text.extend_from_slice(&label);
    text.push(b'\n');
    text.extend_from_slice(token.reveal().as_bytes());
    seal_text(&[key_for_sealing(keys)?.to_public()], &text)
}

/// Nothing when the token belongs to something else.
fn open_token(text: &[u8], label: &Label) -> Option<Secret> {
    let end = text.iter().position(|&byte| byte == b'\n')?;
    let found: Label = serde_json::from_slice(&text[..end]).ok()?;
    let token = std::str::from_utf8(&text[end + 1..]).ok()?;
    (found == *label).then(|| Secret::new(token.to_owned()))
}

// ---- What a user gives ----

/// The address of a code host: `https`, a host, and maybe a port and a path. With `test`, it can be
/// one on this computer without encryption.
fn clean_address(kind: Kind, text: &str, test: bool) -> Result<String, String> {
    if kind == Kind::Github {
        return match text.trim_end_matches('/') {
            "https://github.com" => Ok("https://github.com".to_owned()),
            _ => Err("ADE knows only github.com for GitHub".to_owned()),
        };
    }
    let wrong = || "An address looks like https://gitlab.com".to_owned();
    let text = text.trim().trim_end_matches('/');
    let (scheme, rest) = text.split_once("://").ok_or_else(wrong)?;
    let (place, path) = match rest.split_once('/') {
        Some((place, path)) => (place, Some(path)),
        None => (rest, None),
    };
    let (host, port) = match place.split_once(':') {
        Some((host, port)) => (host, Some(port)),
        None => (place, None),
    };
    let host = host.to_ascii_lowercase();
    let is_secure = scheme.eq_ignore_ascii_case("https");
    if !is_secure {
        let here = host == "127.0.0.1" || host == "localhost";
        if !(test && here && scheme == "http") {
            return Err("The address must begin with https://".to_owned());
        }
    }
    let letters = |text: &str, more: &str| {
        let fits = |c: char| c.is_ascii_alphanumeric() || more.contains(c);
        !text.is_empty() && text.chars().all(fits)
    };
    let port_fits = port.is_none_or(|port| {
        port.bytes().all(|byte| byte.is_ascii_digit())
            && port.parse::<u16>().is_ok_and(|port| port > 0)
    });
    let mut parts = path.iter().flat_map(|path| path.split('/'));
    let path_fits = parts.all(|part| letters(part, "-_.~") && part != "." && part != "..");
    let host_fits = letters(&host, "-.") && host.split('.').all(|part| !part.is_empty());
    if text.len() > MAX_ADDRESS || !host_fits || !port_fits || !path_fits {
        return Err(wrong());
    }
    let mut clean = format!("{}://{host}", if is_secure { "https" } else { "http" });
    if let Some(port) = port.filter(|port| *port != "443" || !is_secure) {
        clean.push(':');
        clean.push_str(port);
    }
    if let Some(path) = path {
        clean.push('/');
        clean.push_str(path);
    }
    Ok(clean)
}

/// What a user calls an account. Nothing when it is empty.
fn clean_name(text: &str) -> Result<Option<String>, String> {
    let text = text.trim();
    if text.chars().count() > MAX_NAME || text.chars().any(char::is_control) {
        return Err(format!(
            "A name has at most {MAX_NAME} letters, on one line"
        ));
    }
    Ok((!text.is_empty()).then(|| text.to_owned()))
}

/// A token goes into a header, so it has no spaces and nothing that is hidden.
fn check_token(token: &Secret) -> Result<(), String> {
    let text = token.reveal();
    if text.is_empty() {
        return Err("The token is empty".to_owned());
    }
    if text.len() > MAX_TOKEN || !text.bytes().all(|byte| byte.is_ascii_graphic()) {
        return Err("This is not a token. One has no spaces".to_owned());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn an_address_should_be_safe_and_always_look_the_same() {
        let gitlab = |text| clean_address(Kind::Gitlab, text, false);
        for (text, clean) in [
            ("https://gitlab.com", "https://gitlab.com"),
            (" https://GitLab.com/ ", "https://gitlab.com"),
            ("https://git.acme.dev:443", "https://git.acme.dev"),
            ("https://git.acme.dev:8443/", "https://git.acme.dev:8443"),
            ("https://acme.dev/gitlab/", "https://acme.dev/gitlab"),
        ] {
            assert_eq!(gitlab(text).unwrap(), clean);
        }
        for text in [
            "",
            "gitlab.com",
            "http://gitlab.com",
            "http://localhost:80",
            "ftp://gitlab.com",
            "https://",
            "https://a@gitlab.com",
            "https://gitlab.com:0",
            "https://gitlab.com:99999",
            "https://gitlab.com:+80",
            "https://gitlab.com/a/../b",
            "https://gitlab.com/a//b",
            "https://gitlab.com/?a",
            "https://gitlab.com/#a",
            "https://git lab.com",
            "https://gitlab.com\r\nX: y",
            "https://.gitlab.com",
            "https://gitläb.com",
        ] {
            assert!(gitlab(text).is_err(), "{text}");
        }
        assert!(clean_address(Kind::Gitlab, "http://127.0.0.1:80", true).is_ok());
        assert!(clean_address(Kind::Gitlab, "http://gitlab.com", true).is_err());
        assert!(clean_address(Kind::Github, "https://github.com/", false).is_ok());
        assert!(clean_address(Kind::Github, "https://github.acme.dev", false).is_err());
    }

    #[test]
    fn a_token_should_open_only_for_its_own_account() {
        let folder = tempfile::tempdir().unwrap();
        let keys = folder.path().join("keys");
        let label = |address: &str| Label {
            account: "a".to_owned(),
            kind: Kind::Gitlab,
            address: address.to_owned(),
            login: "octo-dev".to_owned(),
            certificate: None,
        };
        let token = Secret::new("made-up".to_owned());
        let sealed = seal_token(&keys, &label("https://gitlab.com"), &token).unwrap();
        let key = read_key(&keys).unwrap();
        let text = unseal(&sealed, &key).unwrap();
        let opened = open_token(&text, &label("https://gitlab.com"));
        assert!(opened.is_some_and(|opened| opened.is_same(&token)));
        assert!(open_token(&text, &label("https://evil.example")).is_none());
    }

    #[test]
    fn a_name_should_be_short_and_on_one_line() {
        assert_eq!(clean_name(" Work ").unwrap().as_deref(), Some("Work"));
        assert_eq!(clean_name("  ").unwrap(), None);
        assert!(clean_name(&"ä".repeat(MAX_NAME)).is_ok());
        for text in ["a\nb", &"x".repeat(MAX_NAME + 1)] {
            assert!(clean_name(text).is_err());
        }
    }

    #[test]
    fn a_token_should_fit_in_a_header() {
        let check = |text: &str| check_token(&Secret::new(text.to_owned()));
        assert!(check("abc_DEF-123.x").is_ok());
        for text in ["", "a b", "a\nb", "ä", &"x".repeat(MAX_TOKEN + 1)] {
            assert!(check(text).is_err());
        }
    }
}
