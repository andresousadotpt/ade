//! The marketplace: what the registries have, and the agents that ADE installs from there.
//! `docs/marketplace.md` is the contract.

mod http;
mod install;
mod logos;
mod names;
mod read;
mod unpack;

use std::collections::hash_map::Entry;
use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, LazyLock, Mutex, Weak};
use std::time::{Duration, Instant};

use anyhow::{Context, Result};
use futures_util::future::join_all;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use tokio::sync::{OnceCell, Semaphore, watch};

use crate::agents::{Agents, MAX_ICON, icon_address, lock};
use crate::connected::{Address, Head, Out, PATIENCE, Problem, Reach, send, within};
use crate::process::Files;
use crate::store::{Store, now_ms};
use install::{Installed, Job};
use names::bones;
use read::{AgentEntry, AppEntry, Way};

pub use http::routes;

const AGENTS: &str = "https://cdn.agentclientprotocol.com/registry/v1/latest/registry.json";
const APPS: &str = "https://registry.modelcontextprotocol.io";
/// A list that is older is read again when somebody looks at it.
const OLD_AGENTS: i64 = 60 * 60 * 1000;
const OLD_APPS: i64 = 24 * 60 * 60 * 1000;
/// After a failure, for looks that nobody asked for.
const REST: Duration = Duration::from_secs(60);
/// How many requests at once.
const AT_ONCE: usize = 4;
const MAX_FOUND: usize = 1_000;
/// Installations at the same time.
const MAX_INSTALLS: usize = 2;
const MAX_SEARCH: usize = 100;
/// Of all pictures of a list, as addresses.
const MAX_ICONS: usize = 4 * 1024 * 1024;
const ICONS_TIME: Duration = Duration::from_secs(120);

/// An app that ADE puts first, with its own words.
#[derive(Deserialize)]
struct Pick {
    id: String,
    name: String,
    about: String,
    #[serde(flatten)]
    page: Page,
}

/// What ADE says on the page of a chosen app. The app knows the categories and has the logos.
#[derive(Serialize, Deserialize)]
struct Page {
    category: String,
    developer: String,
    website: String,
    #[serde(default)]
    privacy: Option<String>,
    #[serde(default)]
    terms: Option<String>,
    logo: String,
    examples: Vec<String>,
}

fn shipped<T: for<'de> Deserialize<'de>>(json: &str) -> T {
    // A test reads each of them.
    serde_json::from_str(json).expect("a file that comes with ADE")
}

fn picks() -> &'static [Pick] {
    static PICKS: LazyLock<Vec<Pick>> = LazyLock::new(|| shipped(include_str!("picks.json")));
    &PICKS
}

/// The lists as they were when this version was made.
fn own_agents() -> Value {
    shipped(include_str!("agents.json"))
}

/// The pictures of these agents, by their addresses.
fn own_icons() -> HashMap<String, String> {
    shipped(include_str!("agent-icons.json"))
}

fn own_icon(url: &str) -> Option<String> {
    icon_address(own_icons().get(url)?.as_bytes()).ok()
}

fn own_apps() -> Vec<Value> {
    shipped(include_str!("apps.json"))
}

#[derive(Deserialize)]
struct KnownAgent {
    mode: String,
    /// The package of npm, or how the address of the download begins.
    from: Vec<String>,
    /// What it needs to say what it thinks.
    #[serde(default)]
    env: BTreeMap<String, String>,
}

/// Only for the program that ADE knows, and not for another one with its id.
fn known_agent(id: &str, way: &read::Way) -> Option<&'static KnownAgent> {
    static KNOWN: LazyLock<BTreeMap<String, KnownAgent>> =
        LazyLock::new(|| shipped(include_str!("known-agents.json")));
    let known = KNOWN.get(id)?;
    let is_it = known.from.iter().any(|from| match way {
        read::Way::Program { url, .. } => from.starts_with("https://") && url.starts_with(from),
        read::Way::Npm { package, .. } => package == from,
        read::Way::Uv { .. } => false,
    });
    is_it.then_some(known)
}

/// The mode that asks before it changes something.
fn ask_mode(id: &str, way: &read::Way) -> Option<String> {
    known_agent(id, way).map(|known| known.mode.clone())
}

/// The variables of its process. What the registry says counts more.
fn env_of(id: &str, way: &read::Way) -> BTreeMap<String, String> {
    let mut env = known_agent(id, way).map_or(BTreeMap::new(), |known| known.env.clone());
    env.extend(way.env().clone());
    env
}

/// Why a list is not new.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
enum Trouble {
    Unreachable,
    Busy,
    Strange,
    /// It has far less than before.
    Fewer,
}

impl From<Problem> for Trouble {
    fn from(problem: Problem) -> Self {
        match problem {
            Problem::Strange => Self::Strange,
            Problem::Busy | Problem::Broken => Self::Busy,
            _ => Self::Unreachable,
        }
    }
}

/// Where the lists are.
struct Sites {
    agents: Address,
    apps: Address,
    /// Only in a test. It can then also be the place of a download.
    test: Option<String>,
}

impl Sites {
    fn new(test: Option<String>) -> Result<Self> {
        let read = |text: &str| Address::read(text).map_err(anyhow::Error::msg);
        Ok(match test {
            None => Self {
                agents: read(AGENTS)?,
                apps: read(APPS)?,
                test: None,
            },
            Some(test) => {
                let apps = read(&test).context("--market-test")?;
                anyhow::ensure!(apps.is_here(), "--market-test is only for this computer");
                Self {
                    agents: read(&format!("{}/registry.json", apps.origin()))?,
                    test: Some(apps.origin()),
                    apps,
                }
            }
        })
    }

    /// How a request may go there. Nothing when it may not.
    fn reach(&self, to: &Address) -> Option<Reach> {
        if self.test.as_ref() == Some(&to.origin()) {
            return Some(Reach::Any);
        }
        to.to_string()
            .starts_with("https://")
            .then_some(Reach::Public)
    }

    async fn ask(&self, to: &Address) -> Result<Head, Problem> {
        let reach = self.reach(to).ok_or(Problem::Strange)?;
        let head = send(Out::get(to, reach)).await?;
        match head.status.as_u16() {
            200 => Ok(head),
            429 | 500..=599 => Err(Problem::Busy),
            404 | 410 => Err(Problem::Forgotten),
            _ => Err(Problem::Strange),
        }
    }

    async fn json(&self, to: &Address) -> Result<Value, Problem> {
        within(PATIENCE, async { self.ask(to).await?.json().await }).await
    }

    async fn icon(&self, url: &Address) -> Option<String> {
        let most = MAX_ICON as usize;
        let svg = async { self.ask(url).await?.bytes(most).await };
        let svg = within(PATIENCE, svg).await.ok()?;
        { logos::is_plain_drawing(&svg) }
            .then(|| icon_address(&svg).ok())
            .flatten()
    }

    /// One app by its name. Nothing when the registry has it no more.
    async fn app(&self, name: &str) -> Result<Option<Value>, Problem> {
        let path = format!("/v0.1/servers/{}/versions/latest", encoded(name));
        match self.json(&self.apps.at(&path)?).await {
            // Another one than the one that ADE asked for is of no use.
            Ok(answer) if answer["server"]["name"] == name => Ok(Some(answer)),
            Ok(_) => Err(Problem::Strange),
            Err(Problem::Forgotten) => Ok(None),
            Err(problem) => Err(problem),
        }
    }
}

fn encoded(text: &str) -> String {
    let mut out = String::new();
    for byte in text.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            out.push(char::from(byte));
        } else {
            out.push_str(&format!("%{byte:02X}"));
        }
    }
    out
}

/// One of the two lists.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "snake_case")]
enum What {
    Agents,
    Apps,
}

impl What {
    fn kind(self) -> &'static str {
        match self {
            Self::Agents => "agents",
            Self::Apps => "apps",
        }
    }

    fn is_old(self, read_at: Option<i64>) -> bool {
        let most = match self {
            Self::Agents => OLD_AGENTS,
            Self::Apps => OLD_APPS,
        };
        // A clock that was wrong before must not keep a list forever.
        !read_at.is_some_and(|at| (0..most).contains(&(now_ms() - at)))
    }
}

/// What is known about the last look at a list.
#[derive(Default)]
struct Age {
    /// Nothing for the copy that comes with ADE.
    read_at: Option<i64>,
    problem: Option<Trouble>,
    left_out: usize,
    looked: Option<Instant>,
}

struct Lists {
    agents: Vec<AgentEntry>,
    agents_age: Age,
    /// What the registry said about each chosen app. Nothing when it has it no more.
    raw: BTreeMap<String, Option<Value>>,
    picks: Vec<AppEntry>,
    apps_age: Age,
    found: BTreeMap<String, AppEntry>,
    icons: HashMap<String, String>,
}

/// What is needed to make a `Market`.
pub struct Parts<'a> {
    pub data: &'a Path,
    pub agents: Arc<Agents>,
    pub test: Option<String>,
    /// Whether agents can be installed here.
    pub installs: bool,
}

/// How often something changed.
#[derive(Debug, Clone, Copy, Default)]
pub struct News {
    all: u64,
    /// The agents that can be used here.
    pub agents: u64,
}

pub struct Market {
    store: Arc<Store>,
    agents: Arc<Agents>,
    /// Where the agents are.
    folder: PathBuf,
    sites: Sites,
    installs: bool,
    platforms: Vec<String>,
    /// Read when somebody asks for the first time.
    lists: OnceCell<Mutex<Lists>>,
    installed: Mutex<BTreeMap<String, Arc<Installed>>>,
    /// The files of versions before, which a session can still use.
    older: Mutex<Vec<(String, Weak<Files>)>>,
    jobs: Mutex<BTreeMap<String, Job>>,
    /// What went wrong, with the fingerprint of what was installed.
    failed: Mutex<BTreeMap<String, (String, Value)>>,
    looking: [tokio::sync::Mutex<()>; 2],
    room: Arc<Semaphore>,
    /// For the pictures of apps that were found.
    logos: Semaphore,
    /// The publishers that gave no answer, and since when.
    silent: Mutex<HashMap<String, Instant>>,
    changes: watch::Sender<News>,
}

impl Market {
    pub async fn open(parts: Parts<'_>) -> Result<Arc<Self>> {
        let market = Arc::new(Self {
            store: Arc::clone(&parts.agents.store),
            agents: parts.agents,
            folder: parts.data.join("agents"),
            sites: Sites::new(parts.test)?,
            installs: parts.installs,
            platforms: read::platforms(),
            lists: OnceCell::new(),
            installed: Mutex::default(),
            older: Mutex::default(),
            jobs: Mutex::default(),
            failed: Mutex::default(),
            looking: Default::default(),
            room: Arc::new(Semaphore::new(MAX_INSTALLS)),
            logos: Semaphore::new(logos::AT_ONCE),
            silent: Mutex::default(),
            changes: watch::Sender::new(News::default()),
        });
        if market.installs {
            market.load().await?;
        }
        Ok(market)
    }

    /// Changes after every change of a list or of an agent.
    pub fn changes(&self) -> watch::Receiver<News> {
        self.changes.subscribe()
    }

    fn changed(&self) {
        self.changes.send_modify(|news| news.all += 1);
    }

    /// There is another agent, or one less, or one with another picture.
    fn changed_agents(&self) {
        self.changes.send_modify(|news| {
            news.all += 1;
            news.agents += 1;
        });
    }

    async fn lists(&self) -> Result<&Mutex<Lists>> {
        let read = || async {
            let saved = self.store.read(read_saved).await?;
            anyhow::Ok(Mutex::new(self.first(saved)))
        };
        self.lists.get_or_try_init(read).await
    }

    fn first(&self, saved: Saved) -> Lists {
        let mut lists = Lists {
            agents: Vec::new(),
            agents_age: Age::default(),
            raw: BTreeMap::new(),
            picks: Vec::new(),
            apps_age: Age::default(),
            found: BTreeMap::new(),
            icons: saved.icons,
        };
        for (url, svg) in own_icons() {
            if let Entry::Vacant(place) = lists.icons.entry(url)
                && let Ok(icon) = icon_address(svg.as_bytes())
            {
                place.insert(icon);
            }
        }
        let from = |kind: &str| {
            let (at, body) = saved.lists.get(kind)?;
            Some((*at, serde_json::from_str::<Value>(body).ok()?))
        };
        let read = from("agents").and_then(|(at, body)| Some((Some(at), self.entries(&body)?)));
        // The own copy always has a list.
        let read = read.or_else(|| Some((None, self.entries(&own_agents())?)));
        if let Some((at, (agents, left_out))) = read {
            lists.agents = agents;
            lists.agents_age.read_at = at;
            lists.agents_age.left_out = left_out;
        }
        for (pick, answer) in picks().iter().zip(own_apps()) {
            lists.raw.insert(pick.id.clone(), Some(answer));
        }
        if let Some((at, Value::Object(body))) = from("apps") {
            lists.apps_age.read_at = Some(at);
            for (name, answer) in body {
                if let Some(known) = lists.raw.get_mut(&name) {
                    *known = Some(answer).filter(|answer| !answer.is_null());
                }
            }
        }
        lists.choose();
        for body in saved.found {
            if let Some(entry) = serde_json::from_str(&body).ok().as_ref().and_then(found) {
                lists.found.insert(entry.id.clone(), entry);
            }
        }
        lists
    }

    /// The agents of an answer. Nothing when it is no list, or an empty one.
    fn entries(&self, answer: &Value) -> Option<(Vec<AgentEntry>, usize)> {
        let (mut agents, left_out) = read::agents(answer, &self.platforms)?;
        for entry in &mut agents {
            // A download from this computer or without `https` only works in a test.
            entry.ways.retain(|way| match way {
                Way::Program { url, .. } => {
                    Address::read(url).is_ok_and(|url| self.sites.reach(&url).is_some())
                }
                Way::Npm { .. } | Way::Uv { .. } => true,
            });
            entry.looks_like = like_an_agent(entry);
        }
        (!agents.is_empty()).then_some((agents, left_out))
    }

    /// Reads a list again when it is old. With `force`, always. An error is for the log.
    async fn look(self: &Arc<Self>, what: What, force: bool) -> Result<()> {
        let market = Arc::clone(self);
        let asked = Instant::now();
        // It goes on when the app that asked is gone. Another one waits for the same answer.
        let work = self.agents.tasks.spawn(async move {
            let stop = market.agents.stop.clone();
            tokio::select! {
                done = market.look_now(what, force, asked) => done,
                () = stop.cancelled() => Ok(()),
            }
        });
        work.await?
    }

    async fn look_now(&self, what: What, force: bool, asked: Instant) -> Result<()> {
        let _only = self.looking[what as usize].lock().await;
        let lists = self.lists().await?;
        {
            let lists = lock(lists);
            let age = lists.age(what);
            let looked = age.looked;
            // Somebody else looked while this one waited.
            if looked.is_some_and(|looked| looked > asked) {
                return Ok(());
            }
            let rests = looked.is_some_and(|looked| looked.elapsed() < REST);
            if !force && (rests || !what.is_old(age.read_at)) {
                return Ok(());
            }
        }
        let done = match what {
            What::Agents => self.look_at_agents(lists).await?,
            What::Apps => self.look_at_apps(lists).await?,
        };
        {
            let mut lists = lock(lists);
            let age = lists.age_mut(what);
            age.looked = Some(Instant::now());
            age.problem = done.err();
        }
        self.changed();
        if what == What::Agents {
            self.fetch_icons(lists).await?;
        }
        Ok(())
    }

    async fn look_at_agents(&self, lists: &Mutex<Lists>) -> Result<Result<(), Trouble>> {
        let answer = match self.sites.json(&self.sites.agents).await {
            Ok(answer) => answer,
            Err(problem) => return Ok(Err(problem.into())),
        };
        let Some((agents, left_out)) = self.entries(&answer) else {
            return Ok(Err(Trouble::Strange));
        };
        // Such an answer is more likely to be a fault than the truth.
        if agents.len() * 2 < lock(lists).agents.len() {
            return Ok(Err(Trouble::Fewer));
        }
        let at = self.save_list(What::Agents, answer.to_string()).await?;
        let mut lists = lock(lists);
        lists.agents = agents;
        lists.agents_age.read_at = Some(at);
        lists.agents_age.left_out = left_out;
        Ok(Ok(()))
    }

    async fn look_at_apps(&self, lists: &Mutex<Lists>) -> Result<Result<(), Trouble>> {
        let mut answers = Vec::new();
        for some in picks().chunks(AT_ONCE) {
            let asked = some.iter().map(|pick| self.sites.app(&pick.id));
            let said = join_all(asked).await;
            answers.extend(some.iter().map(|pick| pick.id.clone()).zip(said));
        }
        let mut raw = lock(lists).raw.clone();
        let (mut news, mut gone, mut problem) = (0, 0, None);
        for (name, answer) in answers {
            match answer {
                Ok(answer) => {
                    gone += usize::from(answer.is_none());
                    news += 1;
                    raw.insert(name, answer);
                }
                Err(found) => problem = Some(Trouble::from(found)),
            }
        }
        if news == 0 {
            return Ok(Err(problem.unwrap_or(Trouble::Strange)));
        }
        if gone * 2 > raw.len() {
            return Ok(Err(Trouble::Fewer));
        }
        let body = raw
            .iter()
            .map(|(name, answer)| (name.clone(), answer.clone().into()));
        let body = Value::Object(body.collect::<Map<_, _>>());
        let at = self.save_list(What::Apps, body.to_string()).await?;
        let mut lists = lock(lists);
        lists.raw = raw;
        lists.choose();
        lists.apps_age.read_at = Some(at);
        Ok(problem.map_or(Ok(()), Err))
    }

    async fn save_list(&self, what: What, body: String) -> Result<i64> {
        let at = now_ms();
        let write = move |conn: &Connection| {
            let sql =
                "INSERT OR REPLACE INTO market_lists (kind, read_at, body) VALUES (?1, ?2, ?3)";
            conn.execute(sql, params![what.kind(), at, body])?;
            Ok(())
        };
        self.store.write(write)?.await.context("not saved")??;
        Ok(at)
    }

    /// The pictures that are missing. They must be at the place of the list, so that nobody else
    /// hears of it.
    async fn fetch_icons(&self, lists: &Mutex<Lists>) -> Result<()> {
        let here: HashSet<String> = lock(&self.installed)
            .values()
            .filter_map(|here| here.icon.clone())
            .collect();
        let (missing, old, mut size) = {
            let lists = lock(lists);
            let wanted: HashSet<_> = { lists.agents.iter() }
                .filter_map(|entry| entry.icon.as_deref())
                .collect();
            let missing = { wanted.iter() }
                .filter(|url| !lists.icons.contains_key(**url))
                .filter_map(|url| Address::read(url).ok())
                .filter(|url| url.origin() == self.sites.agents.origin());
            let missing: Vec<_> = missing.collect();
            let known = lists.icons.iter();
            let (used, old): (Vec<_>, Vec<_>) =
                known.partition(|(url, _)| wanted.contains(url.as_str()) || here.contains(*url));
            let old: Vec<String> = old.into_iter().map(|(url, _)| url.clone()).collect();
            let size: usize = used.iter().map(|(_, icon)| icon.len()).sum();
            (missing, old, size)
        };
        if missing.is_empty() && old.is_empty() {
            return Ok(());
        }
        let mut found = Vec::new();
        let until = Instant::now() + ICONS_TIME;
        for some in missing.chunks(AT_ONCE) {
            let icons = join_all(some.iter().map(|url| self.sites.icon(url)));
            let Ok(icons) = tokio::time::timeout_at(until.into(), icons).await else {
                break;
            };
            for (url, icon) in some.iter().zip(icons) {
                let Some(icon) = icon.filter(|icon| size + icon.len() <= MAX_ICONS) else {
                    continue;
                };
                size += icon.len();
                found.push((url.to_string(), icon));
            }
        }
        let (saved, gone) = (found.clone(), old.clone());
        let write = move |conn: &Connection| {
            for url in gone {
                conn.execute("DELETE FROM market_icons WHERE url = ?1", [url])?;
            }
            for (url, icon) in saved {
                let sql = "INSERT OR REPLACE INTO market_icons (url, icon) VALUES (?1, ?2)";
                conn.execute(sql, params![url, icon])?;
            }
            Ok(())
        };
        self.store.write(write)?.await.context("not saved")??;
        for (id, here) in &*lock(&self.installed) {
            let icon = found
                .iter()
                .find(|(url, _)| Some(url) == here.icon.as_ref());
            if let Some((_, icon)) = icon {
                self.agents.draw(id, icon);
            }
        }
        {
            let mut lists = lock(lists);
            for url in &old {
                lists.icons.remove(url);
            }
            lists.icons.extend(found);
        }
        self.changed_agents();
        Ok(())
    }

    /// Asks the registry about one app that was found before. It can be gone since then.
    async fn look_at_app(self: &Arc<Self>, id: String) -> Result<()> {
        let lists = self.lists().await?;
        if !lock(lists).found.contains_key(&id) {
            return Ok(());
        }
        // Without an answer, the saved one stays.
        if let Ok(answer) = self.sites.app(&id).await {
            self.keep(lists, vec![(id, answer)]).await?;
        }
        Ok(())
    }

    /// Asks the registry for these words. Gives the names of the apps that it knows.
    async fn search(self: &Arc<Self>, words: &str) -> Result<Result<Vec<String>, Trouble>> {
        let path = format!(
            "/v0.1/servers?limit={MAX_SEARCH}&version=latest&search={}",
            encoded(words)
        );
        let answer = match self.sites.apps.at(&path) {
            Ok(to) => self.sites.json(&to).await,
            Err(problem) => Err(problem),
        };
        let answer = match answer {
            Ok(answer) => answer,
            Err(problem) => return Ok(Err(problem.into())),
        };
        let Some(servers) = answer["servers"].as_array() else {
            return Ok(Err(Trouble::Strange));
        };
        let lists = self.lists().await?;
        let (mut names, mut news) = (Vec::new(), Vec::new());
        for server in servers.iter().take(MAX_SEARCH) {
            let Some(name) = server["server"]["name"].as_str() else {
                continue;
            };
            let is_pick = picks().iter().any(|pick| pick.id == name);
            let known = found(server);
            if known.is_some() {
                names.push(name.to_owned());
            }
            if !is_pick {
                news.push((name.to_owned(), known.map(|_| server.clone())));
            }
        }
        self.keep(lists, news).await?;
        Ok(Ok(names))
    }

    /// Saves what the registry said about apps. Nothing takes one away.
    async fn keep(&self, lists: &Mutex<Lists>, news: Vec<(String, Option<Value>)>) -> Result<()> {
        // One that was taken back is still an answer, and no entry.
        let news: Vec<_> = { news.into_iter() }
            .map(|(name, answer)| {
                let entry = answer.as_ref().and_then(found);
                (
                    name,
                    entry.and_then(|entry| Some((entry, answer?.to_string()))),
                )
            })
            .collect();
        let rows: Vec<_> = { news.iter() }
            .map(|(name, known)| {
                let body = known.as_ref().map(|(_, body)| body.clone());
                (name.clone(), body)
            })
            .collect();
        let at = now_ms();
        let write = move |conn: &Connection| {
            for (name, body) in rows {
                match body {
                    Some(body) => conn.execute(
                        "INSERT OR REPLACE INTO market_apps (name, found_at, body)
                         VALUES (?1, ?2, ?3)",
                        params![name, at, body],
                    )?,
                    None => conn.execute("DELETE FROM market_apps WHERE name = ?1", [name])?,
                };
            }
            let mut old = conn.prepare(
                "DELETE FROM market_apps WHERE name IN (
                     SELECT name FROM market_apps ORDER BY found_at DESC, name LIMIT -1 OFFSET ?1
                 ) RETURNING name",
            )?;
            let old = old.query_map([MAX_FOUND as i64], |row| row.get::<_, String>(0))?;
            Ok(old.collect::<rusqlite::Result<Vec<_>>>()?)
        };
        let old = self.store.write(write)?.await.context("not saved")??;
        {
            let mut lists = lock(lists);
            for (name, known) in news {
                match known {
                    Some((entry, _)) => lists.found.insert(name, entry),
                    None => lists.found.remove(&name),
                };
            }
            for name in old {
                lists.found.remove(&name);
            }
        }
        self.changed();
        Ok(())
    }

    async fn agents_page(&self) -> Result<Value> {
        let lists = self.lists().await?;
        let has = install::Has::look();
        let lists = lock(lists);
        // Each picture stands there once, by its address.
        let mut icons = BTreeMap::new();
        let mut icon = |url: &Option<String>| {
            let (url, icon) = lists.icons.get_key_value(url.as_ref()?)?;
            icons.insert(url.clone(), icon.clone());
            Some(url)
        };
        let mut all: Vec<_> = { lists.agents.iter() }
            .map(|entry| self.agent(entry, icon(&entry.icon), &has, false))
            .collect();
        // What is installed stays here when the registry has it no more.
        for (id, here) in &*lock(&self.installed) {
            if !lists.agents.iter().any(|entry| entry.id == *id) {
                all.push(self.agent(&here.entry, icon(&here.icon), &has, true));
            }
        }
        let others = self.agents.list().into_iter().filter(|(id, known)| {
            known.of_file && !lists.agents.iter().any(|entry| entry.id == *id)
        });
        let others: Vec<_> = others
            .map(|(id, known)| json!({ "id": id, "name": known.program.name, "icon": known.icon }))
            .collect();
        let age = &lists.agents_age;
        Ok(json!({
            "agents": all,
            "icons": icons,
            "others": others,
            "readAt": age.read_at,
            "problem": age.problem,
            "leftOut": age.left_out,
            "canInstall": self.installs,
        }))
    }

    async fn apps_page(&self) -> Result<Value> {
        let lists = lock(self.lists().await?);
        // `pick` is what ADE says about a chosen one.
        let chosen = lists.picks.iter().map(|entry| {
            let pick = picks().iter().find(|pick| pick.id == entry.id);
            (entry, pick.map(|pick| &pick.page))
        });
        let all = chosen.chain(lists.found.values().map(|entry| (entry, None)));
        let all: Vec<_> = all
            .map(|(entry, pick)| {
                let mut entry = json!(entry);
                entry["pick"] = json!(pick);
                entry
            })
            .collect();
        let age = &lists.apps_age;
        Ok(json!({ "apps": all, "readAt": age.read_at, "problem": age.problem }))
    }
}

impl Lists {
    fn age(&self, what: What) -> &Age {
        match what {
            What::Agents => &self.agents_age,
            What::Apps => &self.apps_age,
        }
    }

    fn age_mut(&mut self, what: What) -> &mut Age {
        match what {
            What::Agents => &mut self.agents_age,
            What::Apps => &mut self.apps_age,
        }
    }

    /// Makes the chosen apps from what the registry said.
    fn choose(&mut self) {
        let chosen = picks().iter().filter_map(|pick| {
            let mut entry = read::app(self.raw.get(&pick.id)?.as_ref()?)?;
            entry.name.clone_from(&pick.name);
            entry.about.clone_from(&pick.about);
            Some(entry)
        });
        self.picks = chosen.collect();
    }
}

/// An app that is none of the chosen ones.
fn found(answer: &Value) -> Option<AppEntry> {
    let mut entry = read::app(answer)?;
    entry.looks_like = like_an_app(&entry);
    Some(entry)
}

/// The bones of the names that everybody knows, with who has them.
fn like_an_app(entry: &AppEntry) -> Option<String> {
    static KNOWN: LazyLock<Vec<(String, Vec<String>)>> = LazyLock::new(|| {
        let chosen = picks().iter().zip(own_apps()).filter_map(|(pick, answer)| {
            let entry = read::app(&answer)?;
            Some((bones(&pick.name), vec![entry.publisher]))
        });
        // ADE has these two itself.
        let own = [
            ("GitHub", ["github.com", "github.com/github"]),
            ("GitLab", ["gitlab.com", "github.com/gitlab-org"]),
        ];
        let own = own.map(|(name, by)| (bones(name), by.map(str::to_owned).to_vec()));
        chosen.chain(own).collect()
    });
    let last = entry.id.split('/').next_back().unwrap_or_default();
    let names = [bones(&entry.name), bones(last)];
    let (_, by) = { KNOWN.iter() }.find(|(known, by)| {
        names.contains(known) && !by.iter().any(|by| is_of(&entry.publisher, by))
    })?;
    by.first().cloned()
}

/// Whether this publisher is that one, or a part of its domain.
fn is_of(publisher: &str, other: &str) -> bool {
    publisher == other
        || (!other.contains('/')
            && publisher
                .strip_suffix(other)
                .is_some_and(|start| start.ends_with('.') && !publisher.contains('/')))
}

fn like_an_agent(entry: &AgentEntry) -> Option<String> {
    static KNOWN: LazyLock<Vec<(String, String, String)>> = LazyLock::new(|| {
        let own = own_agents();
        let all = own["agents"].as_array().into_iter().flatten();
        let text = |entry: &Value, name: &str| entry[name].as_str().unwrap_or_default().to_owned();
        all.map(|entry| {
            let name = text(entry, "name");
            (text(entry, "id"), bones(&name), name)
        })
        .collect()
    });
    if KNOWN.iter().any(|(id, ..)| *id == entry.id) {
        return None;
    }
    let names = [bones(&entry.name), bones(&entry.id)];
    let known = KNOWN.iter().find(|(_, bones, _)| names.contains(bones));
    known.map(|(_, _, name)| name.clone())
}

/// What the database has, as it is there.
struct Saved {
    lists: HashMap<String, (i64, String)>,
    found: Vec<String>,
    icons: HashMap<String, String>,
}

fn read_saved(conn: &Connection) -> Result<Saved> {
    let mut lists = HashMap::new();
    for kind in [What::Agents, What::Apps].map(What::kind) {
        let sql = "SELECT read_at, body FROM market_lists WHERE kind = ?1";
        let row = conn
            .query_row(sql, [kind], |row| Ok((row.get(0)?, row.get(1)?)))
            .optional()?;
        lists.extend(row.map(|row| (kind.to_owned(), row)));
    }
    let mut found = conn.prepare("SELECT body FROM market_apps")?;
    let found = found.query_map([], |row| row.get(0))?;
    let found = found.collect::<rusqlite::Result<_>>()?;
    let mut icons = conn.prepare("SELECT url, icon FROM market_icons")?;
    let icons = icons.query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?;
    let icons = icons.collect::<rusqlite::Result<_>>()?;
    Ok(Saved {
        lists,
        found,
        icons,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, title: &str) -> Option<String> {
        let remote = json!({ "type": "streamable-http", "url": "https://acme.example/mcp" });
        let server = json!({ "name": name, "title": title, "version": "1", "remotes": [remote] });
        found(&json!({ "server": server })).unwrap().looks_like
    }

    #[test]
    fn a_name_that_somebody_else_has_should_be_noticed() {
        let notion = Some("notion.com".to_owned());
        assert_eq!(entry("com.notion/mcp", "Notion"), None);
        assert_eq!(entry("com.notion.labs/x", "Notion"), None);
        assert_eq!(entry("io.github.acme/notion-mcp-server", ""), notion);
        assert_eq!(entry("io.github.acme/x", "N\u{43e}tion"), notion);
        assert_eq!(entry("com.evil-notion/mcp", "Notion MCP"), notion);
        assert_eq!(entry("io.github.acme/x", "Acme"), None);
        let github = Some("github.com".to_owned());
        assert_eq!(entry("io.github.acme/github", ""), github);
        assert_eq!(entry("io.github.github/github-mcp-server", "GitHub"), None);
    }

    #[test]
    fn a_new_agent_with_a_known_name_should_be_noticed() {
        let of = |id: &str, name: &str| {
            let entry = json!({ "id": id, "name": name, "version": "1.0.0" });
            let (read, _) = read::agents(&json!({ "agents": [entry] }), &[]).unwrap();
            like_an_agent(&read[0])
        };
        let own = own_agents();
        let (id, name) = (&own["agents"][0]["id"], &own["agents"][0]["name"]);
        let (id, name) = (id.as_str().unwrap(), name.as_str().unwrap());
        assert_eq!(of(id, name), None);
        assert_eq!(of("other", name).as_deref(), Some(name));
        assert_eq!(of("other", "Something of its own"), None);
    }

    #[test]
    fn only_the_places_of_the_lists_should_be_asked() {
        let sites = Sites::new(None).unwrap();
        let reach = |text: &str| sites.reach(&Address::read(text).unwrap());
        assert_eq!(reach("https://acme.example/x"), Some(Reach::Public));
        assert_eq!(reach("http://localhost:5000/x"), None);
        let sites = Sites::new(Some("http://localhost:5000".to_owned())).unwrap();
        let reach = |text: &str| sites.reach(&Address::read(text).unwrap());
        assert_eq!(reach("http://localhost:5000/x"), Some(Reach::Any));
        assert_eq!(reach("http://localhost:5001/x"), None);
        assert!(Sites::new(Some("https://acme.example".to_owned())).is_err());
        assert_eq!(
            encoded("com.notion/mcp \u{e9}&"),
            "com.notion%2Fmcp%20%C3%A9%26"
        );
    }

    #[test]
    fn the_files_that_come_with_ade_should_be_read() {
        assert_eq!(picks().len(), own_apps().len());
        for (pick, answer) in picks().iter().zip(own_apps()) {
            let entry = read::app(&answer).expect(&pick.id);
            assert_eq!(entry.id, pick.id);
            assert!(!entry.ways.is_empty(), "{} can't be connected", pick.id);
            assert!(!entry.hidden, "{}", pick.id);
            assert_eq!(pick.page.examples.len(), 2, "{}", pick.id);
            let pages = [
                Some(&pick.page.website),
                pick.page.privacy.as_ref(),
                pick.page.terms.as_ref(),
            ];
            for page in pages.into_iter().flatten() {
                assert!(
                    page.starts_with("https://") && Address::read(page).is_ok(),
                    "{page}"
                );
            }
        }
        let icons = own_icons();
        let agents = own_agents();
        for entry in agents["agents"].as_array().unwrap() {
            let icon = icons.get(entry["icon"].as_str().unwrap()).unwrap();
            assert!(icon_address(icon.as_bytes()).is_ok());
            // An installed agent gets it from here, because it is never fetched.
            assert!(own_icon(entry["icon"].as_str().unwrap()).is_some());
            assert!(logos::is_plain_drawing(icon.as_bytes()), "{entry}");
        }
        let npm = |package: &str| read::Way::Npm {
            package: package.to_owned(),
            version: "1.0.0".to_owned(),
            args: Vec::new(),
            env: BTreeMap::new(),
        };
        let claude = npm("@agentclientprotocol/claude-agent-acp");
        assert!(ask_mode("claude-acp", &claude).is_some());
        assert!(ask_mode("acme", &claude).is_none());
        assert!(ask_mode("claude-acp", &npm("@acme/claude-agent-acp")).is_none());
        // And what makes it say what it thinks.
        let env = env_of("claude-acp", &claude);
        assert_eq!(env["CLAUDE_CODE_THINKING_DISPLAY"], "summarized");
        assert!(env_of("acme", &claude).is_empty());
    }
}
