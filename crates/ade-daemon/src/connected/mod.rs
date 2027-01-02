//! Apps that give tools to agents: tool servers of the Model Context Protocol, each with its
//! accounts. `docs/connected-apps.md` is the contract.
//!
//! The server stands between the agent and the app. What is secret in an account is sealed in the
//! database, and goes only to the address or the program of its app.

mod gateway;
mod http;
mod program;
mod signin;
mod talk;
mod wire;

use std::collections::{BTreeMap, HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::{Context, Result};
use axum::http::header::AUTHORIZATION;
use axum::http::{HeaderMap, HeaderName, HeaderValue};
use rusqlite::{Connection, OptionalExtension, Row, params};
use serde::{Deserialize, Serialize, Serializer};
use tokio::sync::{Semaphore, oneshot, watch};
use tokio::time::Instant;
use tokio_util::sync::CancellationToken;
use tokio_util::task::TaskTracker;
use zeroize::Zeroizing;

use crate::agents::lock;
use crate::describe::visible_line;
use crate::environment::check_with_command;
use crate::http::Failure;
use crate::log;
use crate::process::Program;
use crate::secret::Secret;
use crate::setups::{SetupApp, print_of};
use crate::store::{Store, now_ms};
use crate::variables::{key_for_sealing, read_key, seal_text, unseal};
use program::{Running, Start};
use signin::{Brought, Client, Started, Tokens, Wanted};
use talk::{About, Era, Fail, Talk, Tool};

pub use wire::{Address, Head, Out, PATIENCE, Reach, send, within};

pub use gateway::{AppCall, Asked, Entry, Verdict};
pub use http::{SIGNED_IN, at_home, routes};

const MAX_APPS: usize = 50;
const MAX_ACCOUNTS: usize = 100;
const MAX_FIELDS: usize = 32;
const MAX_VALUE: usize = 16 * 1024;
/// In letters.
const MAX_NAME: usize = 60;
const MAX_COMMAND: usize = 4_000;
const MAX_ARGS: usize = 100;
const MAX_PROGRAMS: usize = 50;
/// How many versions of one tool a user can have seen.
const MAX_PRINTS: usize = 20;
/// How long a sign-in waits for the browser, and how many of them wait.
const SIGN_IN_TIME: Duration = Duration::from_secs(10 * 60);
const MAX_SIGN_INS: usize = 10;
/// How long ADE asks an address that is not connected, and how many of them at once.
const ASK_TIME: Duration = Duration::from_secs(25);
const MAX_ASKED: usize = 3;
/// A list of tools that is older is read again when an agent starts.
const OLD_LIST_MS: i64 = 60 * 60 * 1000;
const PROJECT_ALL: &str = "*";
const FOLDER: &str = "programs";

/// What an app says when it wants a sign-in.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Challenge {
    metadata: Option<String>,
    scope: Option<String>,
    is_public: bool,
}

/// Why something with an app did not work. The words for it are ADE's own.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Problem {
    SignIn(Box<Challenge>),
    /// It doesn't say how one signs in.
    NoSignIn,
    /// The sign-in server wants a name that the user must get there. With who gets the sign-in.
    ClientId(String),
    Ended,
    /// What it would need, when the app says it.
    NoRights(Option<String>),
    /// It surely heard nothing.
    Unreachable,
    Certificate,
    Strange,
    /// It answered that it is broken.
    Broken,
    Busy,
    /// Nobody knows what became of it.
    Unsure,
    /// It wants an answer that ADE can't give.
    Asks,
    /// It doesn't know this session any more, and did nothing.
    Forgotten,
    /// The program did not start. With its last words.
    Program(String),
}

/// Why a change was refused. The text is for the user.
#[derive(Debug)]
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

fn bad(words: impl Into<String>) -> Refusal {
    Refusal::Bad(words.into())
}

/// Where the tools of an app are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(untagged, deny_unknown_fields)]
pub enum Place {
    Web {
        url: String,
    },
    Program {
        command: String,
        #[serde(default)]
        args: Vec<String>,
    },
}

#[derive(Debug, Clone)]
struct AppRow {
    id: String,
    name: String,
    place: Place,
    about: About,
    added_at: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum How {
    None,
    /// Headers, or variables of a program.
    Fields,
    Browser,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum State {
    Ok,
    Ended,
    /// The app wants more rights than this sign-in has.
    Rights,
}

#[derive(Debug, Clone)]
struct Account {
    id: String,
    app: String,
    given_name: Option<String>,
    how: How,
    /// The names of its headers or variables.
    fields: Vec<String>,
    state: State,
    /// The rights that the app asked for.
    wants: Option<String>,
    tools: Vec<Tool>,
    left_out: i64,
    looked_at: i64,
    used_at: Option<i64>,
    /// The agent that used it last, and its project.
    used_by: Option<(String, String)>,
    /// The agents that may use it, by their ids. Nothing for all of them, also those to come.
    agents: Option<Vec<String>>,
    /// Another one each time that the user says who may use it.
    stamp: String,
    added_at: i64,
}

/// Who wants to use an account: the agent of a session in its project.
#[derive(Debug, Clone, Copy)]
pub struct Who<'a> {
    pub project: Option<&'a str>,
    /// Nothing when there is no agent yet.
    pub agent: Option<&'a str>,
}

/// From the one that lets the most through.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Rule {
    Allow,
    Ask,
    Block,
}

/// What the user said about a tool, and the prints of it that they saw.
#[derive(Debug, Clone)]
struct Ruled {
    rule: Rule,
    prints: Vec<String>,
    /// Another one after each change, so that an older yes counts no more.
    stamp: String,
}

/// Why a tool asks, although nobody said so.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
pub enum News {
    New,
    Changed,
}

/// The rule that counts now.
fn counts(ruled: Option<&Ruled>, tool: &Tool) -> (Rule, Option<News>) {
    match ruled {
        None => (Rule::Ask, Some(News::New)),
        Some(Ruled { rule, prints, .. }) if prints.contains(&tool.print) => (*rule, None),
        Some(Ruled {
            rule: Rule::Block, ..
        }) => (Rule::Block, Some(News::Changed)),
        Some(_) => (Rule::Ask, Some(News::Changed)),
    }
}

/// Everything secret in an account.
#[derive(Default)]
struct Hidden {
    fields: Vec<(String, Secret)>,
    /// What comes after a word such as `Bearer` in a field. An app can show only this part.
    parts: Vec<(String, Secret)>,
    tokens: Option<Tokens>,
}

impl Hidden {
    fn new(fields: Vec<(String, Secret)>, tokens: Option<Tokens>) -> Self {
        let parts = fields.iter().filter_map(|(name, value)| {
            let (_, part) = value.reveal().split_once(' ')?;
            let part = part.trim();
            (!part.is_empty()).then(|| (name.clone(), Secret::new(part.to_owned())))
        });
        Self {
            parts: parts.collect(),
            fields,
            tokens,
        }
    }

    /// What must never reach an agent, each with a name for it.
    fn values(&self) -> Vec<(&str, &Secret)> {
        let mut all: Vec<_> = self
            .fields
            .iter()
            .chain(&self.parts)
            .map(|(name, value)| (name.as_str(), value))
            .collect();
        if let Some(tokens) = &self.tokens {
            all.push(("token", &tokens.access));
            all.extend(tokens.refresh.iter().map(|token| ("token", token)));
            all.extend(tokens.client.secret.iter().map(|secret| ("secret", secret)));
        }
        all
    }

    fn headers(&self) -> Result<HeaderMap, Problem> {
        let mut headers = HeaderMap::new();
        let mut put = |name: &str, value: &str| {
            let name = HeaderName::try_from(name).map_err(|_| Problem::Strange)?;
            let mut value = HeaderValue::from_str(value).map_err(|_| Problem::Strange)?;
            value.set_sensitive(true);
            headers.insert(name, value);
            Ok::<_, Problem>(())
        };
        for (name, value) in &self.fields {
            put(name, value.reveal())?;
        }
        if let Some(tokens) = &self.tokens {
            let access = tokens.access.reveal();
            let mut text = Zeroizing::new(String::with_capacity(7 + access.len()));
            text.push_str("Bearer ");
            text.push_str(access);
            put(AUTHORIZATION.as_str(), &text)?;
        }
        Ok(headers)
    }
}

/// What is known of an account while the server runs.
struct Live {
    era: tokio::sync::Mutex<Option<Era>>,
    program: tokio::sync::Mutex<Option<Arc<Running>>>,
    /// Only one of these at a time, because an old token can be worth nothing after it.
    renewing: tokio::sync::Mutex<()>,
    /// Ends its program. Another one comes with each new sign-in.
    end: Mutex<CancellationToken>,
}

/// An account as a question finds it. This is taken before its sign-in is read, so that no program
/// goes on with an old one.
struct Using {
    live: Arc<Live>,
    end: CancellationToken,
}

/// What ADE asks an app.
enum Question<'a> {
    /// What it is, and which tools it has.
    Meet,
    Call {
        tool: &'a Tool,
        arguments: &'a serde_json::Value,
        time: Duration,
    },
}

enum Said {
    Met(About, Vec<Tool>, usize),
    Result(serde_json::Value),
}

impl Question<'_> {
    async fn put(&self, talk: &Talk<'_>) -> Result<Said, Fail> {
        match self {
            Self::Meet => {
                let about = talk.meet().await?;
                let (tools, left_out) = talk.tools().await?;
                Ok(Said::Met(about, tools, left_out))
            }
            Self::Call {
                tool,
                arguments,
                time,
            } => Ok(Said::Result(talk.call(tool, arguments, *time).await?)),
        }
    }
}

impl Said {
    fn met(self) -> Result<(About, Vec<Tool>, usize), Problem> {
        match self {
            Self::Met(about, tools, left_out) => Ok((about, tools, left_out)),
            Self::Result(_) => Err(Problem::Strange),
        }
    }
}

/// A sign-in that waits for the browser.
struct Pending {
    started: Started,
    /// An account that gets a new sign-in. Otherwise it becomes one.
    renews: Option<String>,
    new: New,
    until: Instant,
}

/// What a user wants to connect.
pub struct New {
    place: Place,
    name: Option<String>,
    given_name: Option<String>,
}

pub struct Connected {
    store: Arc<Store>,
    keys: PathBuf,
    /// Where programs start, each in a folder of its own.
    folder: PathBuf,
    live: Mutex<HashMap<String, Arc<Live>>>,
    sign_ins: Mutex<HashMap<String, Pending>>,
    /// By the state of the sign-in.
    browsers: Mutex<HashMap<String, oneshot::Sender<http::Back>>>,
    /// One change at a time.
    changing: tokio::sync::Mutex<()>,
    changes: watch::Sender<u64>,
    room: Arc<Semaphore>,
    /// For addresses that are not connected.
    asking: Semaphore,
    tasks: TaskTracker,
    stop: CancellationToken,
}

/// What was made to ask an address goes, also when nobody waits for the answer any more.
struct Left<'a> {
    connected: &'a Connected,
    id: &'a str,
}

impl Drop for Left<'_> {
    fn drop(&mut self) {
        self.connected.let_go(self.id);
    }
}

impl Connected {
    pub fn new(
        data: &Path,
        store: Arc<Store>,
        tasks: TaskTracker,
        stop: CancellationToken,
    ) -> Self {
        Self {
            store,
            keys: data.join("keys"),
            folder: data.join(FOLDER),
            live: Mutex::default(),
            sign_ins: Mutex::default(),
            browsers: Mutex::default(),
            changing: tokio::sync::Mutex::default(),
            changes: watch::Sender::new(0),
            room: Arc::new(Semaphore::new(MAX_PROGRAMS)),
            asking: Semaphore::new(MAX_ASKED),
            tasks,
            stop,
        }
    }

    /// Changes after every change of an app.
    pub fn changes(&self) -> watch::Receiver<u64> {
        self.changes.subscribe()
    }

    fn changed(&self) {
        self.changes.send_modify(|count| *count += 1);
    }

    fn live(&self, id: &str) -> Arc<Live> {
        let mut live = lock(&self.live);
        let live = live.entry(id.to_owned()).or_insert_with(|| {
            Arc::new(Live {
                era: tokio::sync::Mutex::default(),
                program: tokio::sync::Mutex::default(),
                renewing: tokio::sync::Mutex::default(),
                end: Mutex::new(self.stop.child_token()),
            })
        });
        Arc::clone(live)
    }

    fn using(&self, id: &str) -> Using {
        let live = self.live(id);
        let end = lock(&live.end).clone();
        Using { live, end }
    }

    /// Forgets an account, and ends its program, also in the middle of a call.
    fn let_go(&self, id: &str) {
        if let Some(live) = lock(&self.live).remove(id) {
            lock(&live.end).cancel();
        }
        let _ = std::fs::remove_dir_all(self.folder.join(id));
    }

    async fn save<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let done = self.store.write(work)?.await.context("not saved")??;
        self.changed();
        Ok(done)
    }

    // ---- What is there ----

    async fn all(&self) -> Result<All> {
        self.store.read(|conn| read(conn, None)).await
    }

    // ---- Asking an app ----

    /// What is secret in this account. Nothing when it can't be opened.
    async fn hidden(&self, app: &AppRow, account: &Account) -> Result<Option<Hidden>> {
        if account.how == How::None {
            return Ok(Some(Hidden::default()));
        }
        let (keys, label) = (self.keys.clone(), label(app, &account.id)?);
        let id = account.id.clone();
        let open = move |conn: &Connection| {
            let sealed: Option<Vec<u8>> = conn
                .prepare_cached("SELECT sealed FROM tool_accounts WHERE id = ?1")?
                .query_row([&id], |row| row.get(0))
                .optional()?
                .flatten();
            Ok(sealed.and_then(|sealed| open_hidden(&unseal(&sealed, &read_key(&keys)?)?, &label)))
        };
        self.store.read(open).await
    }

    /// Asks the app with the sign-in of this account. A call that it refused because of the sign-in
    /// is made again with a new token, when there can be one.
    async fn ask(
        self: &Arc<Self>,
        app: &AppRow,
        account: &Account,
        question: &Question<'_>,
    ) -> Result<(Result<Said, Fail>, Hidden)> {
        let using = self.using(&account.id);
        let Some(mut hidden) = self.hidden(app, account).await? else {
            self.note(account, State::Ended, None).await?;
            return Ok((Err(Problem::Ended.into()), Hidden::default()));
        };
        let can_renew = |hidden: &Hidden| {
            let tokens = hidden.tokens.as_ref();
            tokens.is_some_and(|tokens| tokens.refresh.is_some())
        };
        if can_renew(&hidden) && hidden.tokens.as_ref().is_some_and(Tokens::is_old) {
            hidden = match self.renew(app, account, hidden).await? {
                Ok(new) => new,
                Err((problem, old)) => return Ok((Err(problem.into()), old)),
            };
        }
        let mut result = { self.ask_once(app, &account.id, &using, &hidden, question) }.await;
        if matches!(result, Err(Fail::Problem(Problem::SignIn(_)))) && can_renew(&hidden) {
            hidden = match self.renew(app, account, hidden).await? {
                Ok(new) => new,
                Err((problem, old)) => return Ok((Err(problem.into()), old)),
            };
            result = { self.ask_once(app, &account.id, &using, &hidden, question) }.await;
        }
        let result = match result {
            Err(Fail::Problem(Problem::SignIn(_))) => {
                self.note(account, State::Ended, None).await?;
                Err(Problem::Ended.into())
            }
            Err(Fail::Problem(Problem::NoRights(Some(wants)))) => {
                // It is saved as it is, and everybody with the page sees it.
                let wants = Some(wants).filter(|wants| {
                    signin::is_scope(wants) && matches!(gateway::shows(&hidden, wants), Ok(false))
                });
                self.note(account, State::Rights, wants.clone()).await?;
                Err(Problem::NoRights(wants).into())
            }
            // One call that is allowed says nothing about the one that was not.
            Ok(done) => {
                if account.state == State::Ended {
                    self.note(account, State::Ok, None).await?;
                }
                Ok(done)
            }
            other => other,
        };
        Ok((result, hidden))
    }

    async fn ask_once(
        &self,
        app: &AppRow,
        id: &str,
        using: &Using,
        hidden: &Hidden,
        question: &Question<'_>,
    ) -> Result<Said, Fail> {
        match &app.place {
            Place::Web { url } => {
                let address = Address::read(url).map_err(|_| Problem::Strange)?;
                let talk = Talk::Web {
                    address: &address,
                    headers: &hidden.headers()?,
                    era: &using.live.era,
                };
                question.put(&talk).await
            }
            Place::Program { command, args } => {
                let mut again = false;
                loop {
                    let running = { self.running(using, app, id, hidden, command, args) }.await?;
                    let result = question.put(&Talk::Program(&running)).await;
                    // It was just ending, and heard nothing.
                    if !again && matches!(result, Err(Fail::Problem(Problem::Unreachable))) {
                        again = true;
                        continue;
                    }
                    return result;
                }
            }
        }
    }

    /// The program of this account, which starts when it doesn't run.
    async fn running(
        &self,
        using: &Using,
        app: &AppRow,
        id: &str,
        hidden: &Hidden,
        command: &str,
        args: &[String],
    ) -> Result<Arc<Running>, Problem> {
        let mut kept = using.live.program.lock().await;
        if let Some(running) = kept.as_ref().filter(|running| !running.is_over()) {
            return Ok(Arc::clone(running));
        }
        *kept = None;
        // It was disconnected or renewed since its values were read.
        if using.end.is_cancelled() {
            return Err(Problem::Unreachable);
        }
        let folder = self.folder.join(id);
        let made = std::fs::create_dir_all(&folder);
        made.map_err(|error| Problem::Program(format!("ADE can't make its folder: {error}")))?;
        let slot = Arc::clone(&self.room).try_acquire_owned();
        let slot =
            slot.map_err(|_| Problem::Program("Too many programs run already".to_owned()))?;
        let running = Running::start(Start {
            program: Program {
                name: app.name.clone(),
                command: command.to_owned(),
                args: args.to_vec(),
                ask_mode: None,
                icon: None,
                env: Vec::new(),
                set: BTreeMap::new(),
                files: None,
            },
            folder: &folder,
            variables: { hidden.fields.iter() }
                .map(|(name, value)| (name.as_str(), value))
                .collect(),
            slot,
            stop: using.end.clone(),
            tasks: &self.tasks,
        })
        .await?;
        let running = Arc::new(running);
        *kept = Some(Arc::clone(&running));
        Ok(running)
    }

    /// Gets new tokens, and saves them before anybody uses them. Gives the old ones back when it
    /// didn't work. It goes on when nobody waits any more: the old ones can be worth nothing by
    /// then, and the new ones would be lost.
    async fn renew(
        self: &Arc<Self>,
        app: &AppRow,
        account: &Account,
        old: Hidden,
    ) -> Result<Result<Hidden, (Problem, Hidden)>> {
        let (me, app, account) = (Arc::clone(self), app.clone(), account.clone());
        let work = async move { me.renew_now(&app, &account, old).await };
        self.tasks.spawn(work).await?
    }

    async fn renew_now(
        &self,
        app: &AppRow,
        account: &Account,
        old: Hidden,
    ) -> Result<Result<Hidden, (Problem, Hidden)>> {
        let live = self.live(&account.id);
        let _one = live.renewing.lock().await;
        // Somebody else can have done it while this one waited.
        let Some(mut now) = self.hidden(app, account).await? else {
            return Ok(Err((Problem::Ended, old)));
        };
        let is_new = match (&now.tokens, &old.tokens) {
            (Some(now), Some(old)) => !now.access.is_same(&old.access),
            _ => false,
        };
        if is_new {
            return Ok(Ok(now));
        }
        let Some(tokens) = &mut now.tokens else {
            return Ok(Err((Problem::Ended, old)));
        };
        if let Err(problem) = tokens.renew().await {
            if problem == Problem::Ended {
                self.note(account, State::Ended, None).await?;
            }
            return Ok(Err((problem, old)));
        }
        let sealed = self.seal(app, &account.id, &now).await?;
        let id = account.id.clone();
        let write = move |conn: &Connection| {
            let sql = "UPDATE tool_accounts SET sealed = ?2 WHERE id = ?1";
            Ok(conn.execute(sql, params![id, sealed])? > 0)
        };
        let saved = self.store.write(write)?.await.context("not saved")??;
        if !saved {
            // It was disconnected meanwhile.
            return Ok(Err((Problem::Ended, old)));
        }
        Ok(Ok(now))
    }

    async fn seal(&self, app: &AppRow, id: &str, hidden: &Hidden) -> Result<Vec<u8>> {
        let text = hidden_text(&label(app, id)?, hidden)?;
        let keys = self.keys.clone();
        let seal = move || seal_text(&[key_for_sealing(&keys)?.to_public()], &text);
        tokio::task::spawn_blocking(seal).await?
    }

    async fn note(&self, account: &Account, state: State, wants: Option<String>) -> Result<()> {
        if account.state == state && account.wants == wants {
            return Ok(());
        }
        let (id, state) = (account.id.clone(), word(&state)?);
        self.save(move |conn| {
            let sql = "UPDATE tool_accounts SET state = ?2, wants = ?3 WHERE id = ?1";
            conn.execute(sql, params![id, state, wants])?;
            Ok(())
        })
        .await
    }

    // ---- Connecting ----

    /// Connects an app, or another account of one that is here.
    async fn add(
        &self,
        new: New,
        fields: Vec<(String, Secret)>,
    ) -> Result<Result<(String, String), Refusal>> {
        let on_web = matches!(new.place, Place::Web { .. });
        if let Err(words) = check_fields(&fields, on_web) {
            return Ok(Err(Refusal::Bad(words)));
        }
        let all = self.all().await?;
        let known = all.apps.iter().find(|app| app.place == new.place);
        // The same sign-in twice would only be the same tools twice.
        if let Some(app) = known {
            for account in all.accounts.iter().filter(|account| account.app == app.id) {
                let Some(other) = self.hidden(app, account).await? else {
                    continue;
                };
                let same = other.fields.len() == fields.len()
                    && other
                        .fields
                        .iter()
                        .zip(&fields)
                        .all(|(a, b)| a.0 == b.0 && a.1.is_same(&b.1));
                if same && other.tokens.is_none() {
                    return Ok(Err(Refusal::Exists));
                }
            }
        }
        let hidden = Hidden::new(fields, None);
        self.connect(new, hidden).await
    }

    /// Asks the app what it can do, and saves it with its sign-in.
    async fn connect(&self, new: New, hidden: Hidden) -> Result<Result<(String, String), Refusal>> {
        let all = self.all().await?;
        let known = all.apps.iter().find(|app| app.place == new.place).cloned();
        if all.accounts.len() >= MAX_ACCOUNTS || (known.is_none() && all.apps.len() >= MAX_APPS) {
            let words = format!("There is room for {MAX_APPS} apps and {MAX_ACCOUNTS} accounts");
            return Ok(Err(Refusal::Bad(words)));
        }
        let (is_new, mut app) = match known {
            Some(app) => (false, app),
            None => (
                true,
                AppRow {
                    id: crate::random_id(),
                    name: String::new(),
                    place: new.place,
                    about: About::default(),
                    added_at: now_ms(),
                },
            ),
        };
        let id = crate::random_id();
        let met = self.meet(&app, &id, &hidden).await;
        let (about, tools, left_out) = match met {
            Ok(met) => met,
            Err(problem) => {
                self.let_go(&id);
                return Ok(Err(problem.into()));
            }
        };
        if is_new {
            app.name = new
                .name
                .or_else(|| Some(about.name.clone()).filter(|name| !name.is_empty()))
                .unwrap_or_else(|| place_name(&app.place));
            app.name = crate::describe::shorten(app.name, MAX_NAME);
        }
        app.about = about;
        let account = Account {
            id: id.clone(),
            app: app.id.clone(),
            given_name: new.given_name,
            how: match &hidden {
                Hidden {
                    tokens: Some(_), ..
                } => How::Browser,
                Hidden { fields, .. } if fields.is_empty() => How::None,
                _ => How::Fields,
            },
            fields: hidden.fields.iter().map(|(name, _)| name.clone()).collect(),
            state: State::Ok,
            wants: None,
            tools,
            left_out: left_out as i64,
            looked_at: now_ms(),
            used_at: None,
            used_by: None,
            agents: None,
            stamp: String::new(),
            added_at: now_ms(),
        };
        let sealed = match account.how {
            How::None => None,
            _ => Some(self.seal(&app, &id, &hidden).await?),
        };
        let _one = self.changing.lock().await;
        let app_id = app.id.clone();
        self.save(move |conn| {
            let change = conn.unchecked_transaction()?;
            // Two dialogs can have found the same app.
            let place = serde_json::to_string(&app.place)?;
            let there: Option<String> = change
                .query_row(
                    "SELECT id FROM tool_apps WHERE place = ?1",
                    [&place],
                    |row| row.get(0),
                )
                .optional()?;
            if there.as_ref().is_some_and(|there| *there != app.id) {
                anyhow::bail!("the same app was added at the same time");
            }
            if there.is_none() {
                change.execute(
                    "INSERT INTO tool_apps (id, name, place, about, added_at)
                     VALUES (?1, ?2, ?3, '', ?4)",
                    params![app.id, app.name, place, app.added_at],
                )?;
            }
            write_about(&change, &app.id, &app.about)?;
            change.execute(
                "INSERT INTO tool_accounts
                     (id, app, given_name, how, fields, state, tools, left_out, looked_at,
                      added_at, sealed)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11)",
                params![
                    account.id,
                    account.app,
                    account.given_name,
                    word(&account.how)?,
                    serde_json::to_string(&account.fields)?,
                    word(&account.state)?,
                    serde_json::to_string(&account.tools)?,
                    account.left_out,
                    account.looked_at,
                    account.added_at,
                    sealed
                ],
            )?;
            // What a tool may do at first. Only for a new app: the page shows what came later as new.
            let first = if there.is_none() {
                &account.tools[..]
            } else {
                &[]
            };
            for tool in first {
                let rule = if tool.reads_only {
                    Rule::Allow
                } else {
                    Rule::Ask
                };
                change.execute(
                    "INSERT OR IGNORE INTO tool_rules (app, tool, rule, prints, stamp)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    params![
                        account.app,
                        tool.name,
                        word(&rule)?,
                        serde_json::to_string(&[&tool.print])?,
                        crate::random_id()
                    ],
                )?;
            }
            change.commit()?;
            Ok(())
        })
        .await?;
        Ok(Ok((app_id, id)))
    }

    async fn meet(
        &self,
        app: &AppRow,
        id: &str,
        hidden: &Hidden,
    ) -> Result<(About, Vec<Tool>, usize), Problem> {
        let met = self
            .ask_once(app, id, &self.using(id), hidden, &Question::Meet)
            .await?
            .met()?;
        // An app could show the secret as a name or a text, and this is saved as it is.
        if gateway::shows(hidden, &(&met.0, &met.1))? {
            return Err(Problem::Strange);
        }
        Ok(met)
    }

    /// Reads the tools of an account again.
    async fn look(self: &Arc<Self>, id: &str) -> Result<Result<(), Refusal>> {
        let all = self.all().await?;
        let Some((app, account)) = all.account(id) else {
            return Ok(Err(Refusal::Unknown));
        };
        let (found, hidden) = self.ask(app, account, &Question::Meet).await?;
        let found = found.map_err(Problem::from).and_then(Said::met);
        let (about, tools, left_out) = match found {
            Ok(found) => found,
            Err(problem) => return Ok(Err(problem.into())),
        };
        match gateway::shows(&hidden, &(&about, &tools)) {
            Ok(false) => {}
            Ok(true) => return Ok(Err(Problem::Strange.into())),
            Err(problem) => return Ok(Err(problem.into())),
        }
        let (app, id) = (app.id.clone(), account.id.clone());
        self.save(move |conn| {
            write_about(conn, &app, &about)?;
            conn.execute(
                "UPDATE tool_accounts SET tools = ?2, left_out = ?3, looked_at = ?4 WHERE id = ?1",
                params![
                    id,
                    serde_json::to_string(&tools)?,
                    left_out as i64,
                    now_ms()
                ],
            )?;
            Ok(())
        })
        .await?;
        Ok(Ok(()))
    }

    // ---- Signing in with the browser ----

    /// Where one signs in for this app.
    async fn sign_in_place(&self, place: &Place) -> Result<Wanted, Problem> {
        let Place::Web { url } = place else {
            return Err(Problem::NoSignIn);
        };
        let address = Address::read(url).map_err(|_| Problem::Strange)?;
        let talk = Talk::Web {
            address: &address,
            headers: &HeaderMap::new(),
            era: &tokio::sync::Mutex::new(None),
        };
        let asks = match talk.meet().await {
            Err(Problem::SignIn(asks)) => asks,
            Err(problem) => return Err(problem),
            // Some let everybody look, and ask only before a call.
            Ok(_) => match talk.tools().await {
                Err(Problem::SignIn(asks)) => asks,
                Err(problem) => return Err(problem),
                Ok(_) => return Err(Problem::NoSignIn),
            },
        };
        signin::find(&address, &asks).await
    }

    /// What an address says about itself without a sign-in: its name and version when it says them,
    /// how many tools it has, how one signs in, and its name here when it is connected already.
    /// Saves nothing.
    /// It ends when nobody waits for it, because its caller drops it.
    async fn ask_about(&self, place: &Place) -> Result<Result<serde_json::Value, Refusal>> {
        let Ok(_one) = self.asking.try_acquire() else {
            return Ok(Err(bad("ADE asks other addresses already. Try again")));
        };
        tokio::select! {
            () = self.stop.cancelled() => Ok(Err(bad("ADE is stopping"))),
            asked = tokio::time::timeout(ASK_TIME, self.ask_place(place)) => {
                asked.unwrap_or(Ok(Err(Problem::Unsure.into())))
            }
        }
    }

    async fn ask_place(&self, place: &Place) -> Result<Result<serde_json::Value, Refusal>> {
        let all = self.all().await?;
        let known = all.apps.iter().find(|app| app.place == *place);
        let app = AppRow {
            id: String::new(),
            name: String::new(),
            place: place.clone(),
            about: About::default(),
            added_at: 0,
        };
        let id = crate::random_id();
        let _left = Left {
            connected: self,
            id: &id,
        };
        let met = self.meet(&app, &id, &Hidden::default()).await;
        let mut said = match met {
            Ok((about, tools, _)) => serde_json::json!({
                "how": How::None,
                // As long as a name may be here.
                "name": about.name.chars().take(MAX_NAME).collect::<String>().trim(),
                "version": about.version,
                "tools": tools.len(),
            }),
            Err(Problem::SignIn(_)) => match self.sign_in_place(place).await {
                Ok(wanted) => serde_json::json!({
                    "how": How::Browser,
                    "server": wanted.server.gets(),
                }),
                Err(_) => serde_json::json!({ "how": How::Fields }),
            },
            Err(problem) => return Ok(Err(problem.into())),
        };
        if let Some(app) = known {
            said["connected"] = app.name.as_str().into();
        }
        Ok(Ok(said))
    }

    /// Begins a sign-in. Gives its id, the address for the browser, the state, and who gets the
    /// sign-in. `seen`: who that was when the user typed the client.
    async fn start_sign_in(
        &self,
        mut new: New,
        renews: Option<(String, bool)>,
        client: Option<Client>,
        seen: Option<String>,
        back: String,
    ) -> Result<Result<(String, String, String, String), Refusal>> {
        let all = self.all().await?;
        let mut more = Vec::new();
        if let Some((id, asks_more)) = &renews {
            let Some((app, account)) = all.account(id) else {
                return Ok(Err(Refusal::Unknown));
            };
            if account.how != How::Browser {
                return Ok(Err(bad("This account has no sign-in with the browser")));
            }
            new.place = app.place.clone();
            // The app chose these, so they are for the user to agree to.
            more.extend(account.wants.clone().filter(|_| *asks_more));
            if let Some(tokens) = self.hidden(app, account).await?.and_then(|h| h.tokens) {
                more.extend(tokens.scope);
            }
        }
        let mut wanted = match self.sign_in_place(&new.place).await {
            Ok(wanted) => wanted,
            Err(problem) => return Ok(Err(problem.into())),
        };
        wanted.add_scopes(&more);
        let client = match client {
            Some(client) => Some(client),
            None => self.typed_client(&all, &new.place, &wanted).await?,
        };
        let server = wanted.server.gets();
        // It would go to somebody that the user never saw.
        if let (Some(client), Some(seen)) = (&client, seen)
            && client.typed
            && seen != server
        {
            let words = "The app names another sign-in server than before. Begin again";
            return Ok(Err(bad(words)));
        }
        let (started, url) = match signin::start(wanted, client, back).await {
            Ok(started) => started,
            Err(problem) => return Ok(Err(problem.into())),
        };
        let (id, state) = (crate::random_id(), started.state().to_owned());
        let mut waiting = lock(&self.sign_ins);
        waiting.retain(|_, pending| pending.until > Instant::now());
        if waiting.len() >= MAX_SIGN_INS {
            return Ok(Err(bad("Too many sign-ins wait already")));
        }
        let pending = Pending {
            started,
            renews: renews.map(|(id, _)| id),
            new,
            until: Instant::now() + SIGN_IN_TIME,
        };
        waiting.insert(id.clone(), pending);
        Ok(Ok((id, url, state, server)))
    }

    /// The name that the user typed for another account of this app, when it is for the same
    /// sign-in server.
    async fn typed_client(
        &self,
        all: &All,
        place: &Place,
        wanted: &Wanted,
    ) -> Result<Option<Client>> {
        for account in &all.accounts {
            let Some((app, _)) = all.account(&account.id) else {
                continue;
            };
            if app.place != *place || account.how != How::Browser {
                continue;
            }
            let tokens = self.hidden(app, account).await?.and_then(|h| h.tokens);
            if let Some(tokens) = tokens
                && tokens.client.typed
                && tokens.issuer == wanted.server.issuer
            {
                return Ok(Some(tokens.client));
            }
        }
        Ok(None)
    }

    fn cancel_sign_in(&self, id: &str) {
        lock(&self.sign_ins).remove(id);
    }

    async fn finish_sign_in(
        &self,
        id: &str,
        brought: Brought,
    ) -> Result<Result<(String, String), Refusal>> {
        let pending = lock(&self.sign_ins).remove(id);
        let pending = pending.filter(|pending| pending.until > Instant::now());
        let Some(pending) = pending else {
            return Ok(Err(bad("This sign-in is over. Begin it again")));
        };
        let tokens = match pending.started.finish(brought).await {
            Ok(tokens) => tokens,
            Err(problem) => return Ok(Err(problem.into())),
        };
        let hidden = Hidden::new(Vec::new(), Some(tokens));
        match pending.renews {
            None => self.connect(pending.new, hidden).await,
            Some(id) => self.replace(&id, hidden).await,
        }
    }

    /// Gives an account another sign-in, when it works.
    async fn replace(&self, id: &str, hidden: Hidden) -> Result<Result<(String, String), Refusal>> {
        let all = self.all().await?;
        let Some((app, account)) = all.account(id) else {
            return Ok(Err(Refusal::Unknown));
        };
        // As another one, so that the old one goes on if this doesn't work.
        let trial = crate::random_id();
        let met = self.meet(app, &trial, &hidden).await;
        self.let_go(&trial);
        let (about, tools, left_out) = match met {
            Ok(met) => met,
            Err(problem) => return Ok(Err(problem.into())),
        };
        let live = self.live(id);
        let _one = live.renewing.lock().await;
        let sealed = self.seal(app, id, &hidden).await?;
        let names: Vec<_> = hidden.fields.iter().map(|(name, _)| name).collect();
        let (names, app, id) = (
            serde_json::to_string(&names)?,
            app.id.clone(),
            account.id.clone(),
        );
        let (app_id, account_id) = (app.clone(), id.clone());
        let found = self
            .save(move |conn| {
                write_about(conn, &app, &about)?;
                let sql = "UPDATE tool_accounts
                     SET sealed = ?2, fields = ?3, tools = ?4, left_out = ?5, looked_at = ?6,
                         state = 'ok', wants = NULL
                     WHERE id = ?1";
                let tools = serde_json::to_string(&tools)?;
                let changed = params![id, sealed, names, tools, left_out as i64, now_ms()];
                Ok(conn.execute(sql, changed)? > 0)
            })
            .await?;
        // What knows the old sign-in starts again. A program ends also in the middle of a call.
        std::mem::replace(&mut *lock(&live.end), self.stop.child_token()).cancel();
        *live.era.lock().await = None;
        *live.program.lock().await = None;
        Ok(if found {
            Ok((app_id, account_id))
        } else {
            Err(Refusal::Unknown)
        })
    }

    /// Other values for the same headers or variables.
    async fn renew_fields(
        &self,
        id: &str,
        fields: Vec<(String, Secret)>,
    ) -> Result<Result<(String, String), Refusal>> {
        let all = self.all().await?;
        let Some((app, account)) = all.account(id) else {
            return Ok(Err(Refusal::Unknown));
        };
        if account.how != How::Fields {
            return Ok(Err(bad("This account has no values to renew")));
        }
        let on_web = matches!(app.place, Place::Web { .. });
        if let Err(words) = check_fields(&fields, on_web) {
            return Ok(Err(Refusal::Bad(words)));
        }
        if fields.is_empty() {
            return Ok(Err(bad("Write the new values first")));
        }
        let hidden = Hidden::new(fields, None);
        self.replace(id, hidden).await
    }

    // ---- Changes ----

    async fn remove(&self, id: &str) -> Result<bool> {
        let _one = self.changing.lock().await;
        let account = id.to_owned();
        let removed = self
            .save(move |conn| {
                let change = conn.unchecked_transaction()?;
                let gone = change.execute("DELETE FROM tool_accounts WHERE id = ?1", [&account])?;
                change.execute("DELETE FROM tool_projects WHERE account = ?1", [&account])?;
                let empty = "NOT IN (SELECT app FROM tool_accounts)";
                change.execute(&format!("DELETE FROM tool_rules WHERE app {empty}"), [])?;
                change.execute(&format!("DELETE FROM tool_apps WHERE id {empty}"), [])?;
                change.commit()?;
                Ok(gone > 0)
            })
            .await?;
        if removed {
            self.let_go(id);
        }
        Ok(removed)
    }

    async fn call_account(&self, id: &str, name: Option<String>) -> Result<bool> {
        let id = id.to_owned();
        self.save(move |conn| {
            let sql = "UPDATE tool_accounts SET given_name = ?2 WHERE id = ?1";
            Ok(conn.execute(sql, params![id, name])? > 0)
        })
        .await
    }

    async fn call_app(&self, id: &str, name: String) -> Result<bool> {
        let id = id.to_owned();
        self.save(move |conn| {
            let sql = "UPDATE tool_apps SET name = ?2 WHERE id = ?1";
            Ok(conn.execute(sql, params![id, name])? > 0)
        })
        .await
    }

    /// Says which projects may use an account.
    /// Says who may use an account: its projects, its agents, or both at once. What is missing
    /// stays. The list of agents can be nothing, for all of them.
    async fn give(
        &self,
        id: &str,
        projects: Option<Vec<String>>,
        agents: Option<Option<Vec<String>>>,
    ) -> Result<bool> {
        let id = id.to_owned();
        let stamp = crate::random_id();
        self.save(move |conn| {
            let change = conn.unchecked_transaction()?;
            let sql = "UPDATE tool_accounts SET stamp = ?2 WHERE id = ?1";
            let found = change.execute(sql, params![id, stamp])? > 0;
            if let Some(agents) = agents.filter(|_| found) {
                let agents = agents.map(|agents| serde_json::to_string(&agents));
                let sql = "UPDATE tool_accounts SET agents = ?2 WHERE id = ?1";
                change.execute(sql, params![id, agents.transpose()?])?;
            }
            if let Some(projects) = projects.filter(|_| found) {
                change.execute("DELETE FROM tool_projects WHERE account = ?1", [&id])?;
                for project in &projects {
                    change.execute(
                        "INSERT OR IGNORE INTO tool_projects (account, project) VALUES (?1, ?2)",
                        [&id, project],
                    )?;
                }
            }
            change.commit()?;
            Ok(found)
        })
        .await
    }

    /// Says what tools may do. Refused when one of them is not what the user saw.
    async fn rule(&self, app: &str, rules: Vec<NewRule>) -> Result<Result<(), Refusal>> {
        let _one = self.changing.lock().await;
        let all = self.all().await?;
        if !all.apps.iter().any(|one| one.id == app) {
            return Ok(Err(Refusal::Unknown));
        }
        let mut changes = Vec::new();
        for NewRule { tool, rule, prints } in rules {
            let now: HashSet<_> = all
                .accounts
                .iter()
                .filter(|account| account.app == app)
                .flat_map(|account| &account.tools)
                .filter(|known| known.name == tool)
                .map(|known| &known.print)
                .collect();
            if now.is_empty() || now.iter().any(|print| !prints.contains(print)) {
                let words = format!("{tool} has changed since you saw it. Look at it again");
                return Ok(Err(bad(words)));
            }
            let mut seen: Vec<_> = now.into_iter().cloned().collect();
            // An older version keeps its no, and never gets a yes that was for this one.
            let before = all.rules.get(&(app.to_owned(), tool.clone()));
            let before = before.filter(|ruled| rule >= ruled.rule);
            for print in before.iter().flat_map(|ruled| &ruled.prints) {
                if seen.len() < MAX_PRINTS && !seen.contains(print) {
                    seen.push(print.clone());
                }
            }
            changes.push((tool, word(&rule)?, serde_json::to_string(&seen)?));
        }
        let app = app.to_owned();
        self.save(move |conn| {
            let change = conn.unchecked_transaction()?;
            for (tool, rule, prints) in &changes {
                change.execute(
                    "INSERT OR REPLACE INTO tool_rules (app, tool, rule, prints, stamp)
                     VALUES (?1, ?2, ?3, ?4, ?5)",
                    [&app, tool, rule, prints, &crate::random_id()],
                )?;
            }
            change.commit()?;
            Ok(())
        })
        .await?;
        Ok(Ok(()))
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NewRule {
    tool: String,
    rule: Rule,
    /// Of this tool in each account, as the user saw it.
    prints: Vec<String>,
}

// ---- The database ----

/// Everything, without what is secret.
struct All {
    apps: Vec<AppRow>,
    accounts: Vec<Account>,
    /// By the app and the tool.
    rules: BTreeMap<(String, String), Ruled>,
    /// By the account.
    projects: HashMap<String, Vec<String>>,
}

impl All {
    fn account(&self, id: &str) -> Option<(&AppRow, &Account)> {
        let account = self.accounts.iter().find(|account| account.id == id)?;
        let app = self.apps.iter().find(|app| app.id == account.app)?;
        Some((app, account))
    }

    /// Whether the agents of this project may use an account, whichever they are.
    fn is_for_project(&self, account: &Account, project: Option<&str>) -> bool {
        let projects = self.projects.get(&account.id).into_iter().flatten();
        { projects }.any(|one| one == PROJECT_ALL || Some(one.as_str()) == project)
    }

    /// Whether this agent may use an account in this project.
    fn is_for(&self, account: &Account, who: Who<'_>) -> bool {
        self.is_for_project(account, who.project) && account.takes(who.agent)
    }

    fn rule(&self, app: &AppRow, tool: &Tool) -> (Rule, Option<News>) {
        let ruled = self.rules.get(&(app.id.clone(), tool.name.clone()));
        counts(ruled, tool)
    }

    /// Another text after each change of what the tool may do, and of who may use the account. A yes
    /// from before doesn't count then.
    fn stamp(&self, app: &AppRow, account: &Account, tool: &Tool) -> String {
        let ruled = self.rules.get(&(app.id.clone(), tool.name.clone()));
        let ruled = ruled.map_or("", |ruled| &ruled.stamp);
        format!("{ruled} {}", account.stamp)
    }
}

impl Account {
    /// Whether this agent may use it. Without an agent, whether there can be one.
    fn takes(&self, agent: Option<&str>) -> bool {
        match (&self.agents, agent) {
            (None, _) => true,
            (Some(agents), Some(agent)) => agents.iter().any(|one| one == agent),
            (Some(agents), None) => !agents.is_empty(),
        }
    }
}

/// Everything, or only what belongs to one account.
fn read(conn: &Connection, only: Option<&str>) -> Result<All> {
    let mut apps = conn.prepare_cached(
        "SELECT * FROM tool_apps
         WHERE ?1 IS NULL OR id = (SELECT app FROM tool_accounts WHERE id = ?1)
         ORDER BY added_at, id",
    )?;
    let apps = apps
        .query_and_then([only], read_app)?
        .collect::<Result<_>>()?;
    let mut accounts = conn.prepare_cached(
        "SELECT id, app, given_name, how, fields, state, wants, tools, left_out, looked_at,
                used_at, used_agent, used_project, agents, stamp, added_at
         FROM tool_accounts WHERE ?1 IS NULL OR id = ?1 ORDER BY added_at, id",
    )?;
    let accounts = accounts.query_and_then([only], read_account)?;
    let accounts = accounts.collect::<Result<_>>()?;
    let mut rules = BTreeMap::new();
    let mut query = conn.prepare_cached(
        "SELECT app, tool, rule, prints, stamp FROM tool_rules
         WHERE ?1 IS NULL OR app = (SELECT app FROM tool_accounts WHERE id = ?1)",
    )?;
    let mut rows = query.query([only])?;
    while let Some(row) = rows.next()? {
        let ruled = Ruled {
            rule: from_word(&row.get::<_, String>(2)?)?,
            prints: serde_json::from_str(&row.get::<_, String>(3)?)?,
            stamp: row.get(4)?,
        };
        rules.insert((row.get(0)?, row.get(1)?), ruled);
    }
    let mut projects: HashMap<String, Vec<String>> = HashMap::new();
    let mut query = conn.prepare_cached(
        "SELECT account, project FROM tool_projects
         WHERE ?1 IS NULL OR account = ?1 ORDER BY project",
    )?;
    let mut rows = query.query([only])?;
    while let Some(row) = rows.next()? {
        projects.entry(row.get(0)?).or_default().push(row.get(1)?);
    }
    Ok(All {
        apps,
        accounts,
        rules,
        projects,
    })
}

fn read_app(row: &Row<'_>) -> Result<AppRow> {
    Ok(AppRow {
        id: row.get("id")?,
        name: row.get("name")?,
        place: serde_json::from_str(&row.get::<_, String>("place")?)?,
        about: serde_json::from_str(&row.get::<_, String>("about")?).unwrap_or_default(),
        added_at: row.get("added_at")?,
    })
}

fn read_account(row: &Row<'_>) -> Result<Account> {
    let text = |name: &str| row.get::<_, String>(name);
    Ok(Account {
        id: row.get("id")?,
        app: row.get("app")?,
        given_name: row.get("given_name")?,
        how: from_word(&text("how")?)?,
        fields: serde_json::from_str(&text("fields")?)?,
        state: from_word(&text("state")?)?,
        wants: row.get("wants")?,
        tools: serde_json::from_str(&text("tools")?)?,
        left_out: row.get("left_out")?,
        looked_at: row.get("looked_at")?,
        used_at: row.get("used_at")?,
        used_by: { row.get::<_, Option<String>>("used_agent")? }
            .zip(row.get::<_, Option<String>>("used_project")?),
        agents: { row.get::<_, Option<String>>("agents")? }
            .map(|agents| serde_json::from_str(&agents))
            .transpose()?,
        stamp: { row.get::<_, Option<String>>("stamp")? }.unwrap_or_default(),
        added_at: row.get("added_at")?,
    })
}

fn write_about(conn: &Connection, app: &str, about: &About) -> Result<()> {
    let about = serde_json::to_string(about)?;
    conn.execute(
        "UPDATE tool_apps SET about = ?2 WHERE id = ?1",
        params![app, about],
    )?;
    Ok(())
}

fn word(value: &impl Serialize) -> Result<String> {
    let value = serde_json::to_value(value)?;
    Ok(value.as_str().context("not a word")?.to_owned())
}

fn from_word<T: serde::de::DeserializeOwned>(text: &str) -> Result<T> {
    Ok(serde_json::from_value(text.into())?)
}

// ---- What is sealed ----

/// Writes the value itself. Only for the text that is sealed.
struct Bare<'a>(&'a Secret);

impl Serialize for Bare<'_> {
    fn serialize<S: Serializer>(&self, to: S) -> Result<S::Ok, S::Error> {
        to.serialize_str(self.0.reveal())
    }
}

/// Says what the sealed text belongs to.
fn label(app: &AppRow, account: &str) -> Result<String> {
    Ok(serde_json::to_string(&(account, &app.place))?)
}

/// The label on one line, and then everything secret.
fn hidden_text(label: &str, hidden: &Hidden) -> Result<Zeroizing<Vec<u8>>> {
    #[derive(Serialize)]
    struct Sealed<'a> {
        fields: Vec<(&'a str, Bare<'a>)>,
        tokens: Option<SealedTokens<'a>>,
    }
    #[derive(Serialize)]
    struct SealedTokens<'a> {
        issuer: &'a str,
        server: &'a str,
        takes_header: bool,
        public: bool,
        client: &'a str,
        client_secret: Option<Bare<'a>>,
        typed: bool,
        resource: &'a str,
        scope: Option<&'a str>,
        access: Bare<'a>,
        refresh: Option<Bare<'a>>,
        ends_at: Option<i64>,
    }
    let tokens = hidden.tokens.as_ref().map(|tokens| SealedTokens {
        issuer: &tokens.issuer,
        server: &tokens.server,
        takes_header: tokens.takes_header,
        public: tokens.public,
        client: &tokens.client.id,
        client_secret: tokens.client.secret.as_ref().map(Bare),
        typed: tokens.client.typed,
        resource: &tokens.resource,
        scope: tokens.scope.as_deref(),
        access: Bare(&tokens.access),
        refresh: tokens.refresh.as_ref().map(Bare),
        ends_at: tokens.ends_at,
    });
    let fields = hidden.fields.iter();
    let sealed = Sealed {
        fields: fields
            .map(|(name, value)| (name.as_str(), Bare(value)))
            .collect(),
        tokens,
    };
    let values: usize = hidden
        .values()
        .iter()
        .map(|(_, value)| value.reveal().len())
        .sum();
    // Large enough from the start, because growing would leave a copy behind.
    let mut text = Zeroizing::new(Vec::with_capacity(label.len() + 6 * values + 32 * 1024));
    text.extend_from_slice(label.as_bytes());
    text.push(b'\n');
    serde_json::to_writer(&mut *text, &sealed)?;
    Ok(text)
}

/// Nothing when it belongs to something else.
fn open_hidden(text: &[u8], label: &str) -> Option<Hidden> {
    #[derive(Deserialize)]
    struct Sealed {
        fields: Vec<(String, Secret)>,
        tokens: Option<SealedTokens>,
    }
    #[derive(Deserialize)]
    struct SealedTokens {
        issuer: String,
        server: String,
        takes_header: bool,
        public: bool,
        client: String,
        client_secret: Option<Secret>,
        typed: bool,
        resource: String,
        scope: Option<String>,
        access: Secret,
        refresh: Option<Secret>,
        ends_at: Option<i64>,
    }
    let end = text.iter().position(|&byte| byte == b'\n')?;
    if &text[..end] != label.as_bytes() {
        return None;
    }
    let sealed: Sealed = serde_json::from_slice(&text[end + 1..]).ok()?;
    let tokens = sealed.tokens.map(|tokens| Tokens {
        issuer: tokens.issuer,
        server: tokens.server,
        takes_header: tokens.takes_header,
        public: tokens.public,
        client: Client {
            id: tokens.client,
            secret: tokens.client_secret,
            typed: tokens.typed,
        },
        resource: tokens.resource,
        scope: tokens.scope,
        access: tokens.access,
        refresh: tokens.refresh,
        ends_at: tokens.ends_at,
    });
    Some(Hidden::new(sealed.fields, tokens))
}

// ---- What a user gives ----

impl Place {
    /// The same place, always written in the same way. The error is for the user.
    fn clean(self) -> Result<Self, String> {
        match self {
            Self::Web { url } => Ok(Self::Web {
                url: Address::read(&url)?.to_string(),
            }),
            Self::Program { command, args } => {
                let command = command.trim().to_owned();
                let parts = || std::iter::once(&command).chain(&args);
                let long = parts().map(String::len).sum::<usize>() > MAX_COMMAND;
                if command.is_empty() {
                    return Err("Write a command".to_owned());
                }
                if long || args.len() > MAX_ARGS {
                    return Err("This command is too long".to_owned());
                }
                // What is shown must be what runs.
                if parts().any(|part| visible_line(part) != part.as_str()) {
                    return Err("This command has characters that can't be seen".to_owned());
                }
                Ok(Self::Program { command, args })
            }
        }
    }
}

/// A name for an app that says none.
fn place_name(place: &Place) -> String {
    match place {
        Place::Web { url } => {
            Address::read(url).map_or_else(|_| url.clone(), |address| address.host().to_owned())
        }
        Place::Program { command, .. } => {
            let name = Path::new(command).file_name();
            name.map_or_else(
                || command.clone(),
                |name| name.to_string_lossy().into_owned(),
            )
        }
    }
}

/// Nothing when it is empty.
fn clean_label(text: &str) -> Result<Option<String>, String> {
    let text = text.trim();
    if text.chars().count() > MAX_NAME || visible_line(text) != text {
        return Err(format!(
            "A name has at most {MAX_NAME} letters, on one line"
        ));
    }
    Ok((!text.is_empty()).then(|| text.to_owned()))
}

/// Headers that ADE or the connection sets.
const OWN_HEADERS: [&str; 14] = [
    "accept",
    "connection",
    "content-encoding",
    "content-length",
    "content-type",
    "expect",
    "host",
    "keep-alive",
    "proxy-connection",
    "te",
    "trailer",
    "transfer-encoding",
    "upgrade",
    "user-agent",
];

/// The error is for the user, and has no value in it.
fn check_fields(fields: &[(String, Secret)], on_web: bool) -> Result<(), String> {
    if fields.len() > MAX_FIELDS {
        return Err(format!("At most {MAX_FIELDS} values fit"));
    }
    let mut names = HashSet::new();
    for (name, value) in fields {
        let small = name.to_ascii_lowercase();
        if on_web {
            let is_own = OWN_HEADERS.contains(&small.as_str()) || small.starts_with("mcp-");
            if name.len() > 100 || HeaderName::try_from(name.as_str()).is_err() || is_own {
                return Err(format!(
                    "{} can't be a header here",
                    visible_line(&crate::describe::shorten(name.clone(), 100))
                ));
            }
        } else {
            check_with_command(name)?;
        }
        if !names.insert(if on_web { small } else { name.clone() }) {
            return Err(format!("{name} is there twice"));
        }
        let text = value.reveal();
        if text.is_empty() || text.len() > MAX_VALUE || text.contains('\0') {
            return Err(format!("The value of {name} is empty or too long"));
        }
        let fits = |byte: u8| (b' '..=b'~').contains(&byte);
        if on_web && (!text.bytes().all(fits) || text.trim() != text) {
            return Err(format!("The value of {name} doesn't fit in a header"));
        }
    }
    Ok(())
}

// ---- For agents ----

impl Connected {
    /// The accounts that an agent may use in a project, each with a name for its tools. `own` is
    /// the name of ADE's tools in this session. No project can guess its end.
    /// With `only`, no others.
    pub async fn for_project(
        self: &Arc<Self>,
        who: Who<'_>,
        own: &str,
        only: Option<&[String]>,
    ) -> Vec<Entry> {
        let all = match self.all().await {
            Ok(all) => all,
            Err(error) => {
                log(format_args!("cannot read the connected apps: {error:#}"));
                return Vec::new();
            }
        };
        let mark = own.rsplit('_').next().unwrap_or_default();
        let mut entries: Vec<Entry> = Vec::new();
        for (app, account) in all.accounts.iter().filter_map(|one| all.account(&one.id)) {
            let is_left = only.is_some_and(|only| !only.contains(&account.id));
            if is_left || !all.is_for(account, who) {
                continue;
            }
            let start = slug(&app.name, account.given_name.as_deref());
            let mut name = format!("{start}_{mark}");
            let mut number = 2;
            while name == own || entries.iter().any(|entry| entry.name == name) {
                name = format!("{start}{number}_{mark}");
                number += 1;
            }
            entries.push(Entry::of(name, app, account));
            if now_ms() - account.looked_at > OLD_LIST_MS {
                let (this, id) = (Arc::clone(self), account.id.clone());
                self.tasks.spawn(async move {
                    if let Err(error) = this.look(&id).await {
                        log(format_args!("cannot read the tools of an app: {error:#}"));
                    }
                });
            }
        }
        entries
    }
}

// ---- For setups ----

impl Connected {
    /// These accounts, as other servers know them. An error for one that is gone.
    pub async fn named(&self, ids: &[String]) -> Result<Vec<SetupApp>, Failure> {
        let all = self.all().await?;
        let named = ids.iter().map(|id| {
            let (app, account) = all.account(id)?;
            Some(SetupApp {
                id: id.clone(),
                app: app.name.clone(),
                account: account.given_name.clone(),
                place: print_of(&app.place),
            })
        });
        let named: Option<Vec<_>> = named.collect();
        named.ok_or_else(|| {
            let gone = "One of the apps is not connected any more".to_owned();
            Failure(axum::http::StatusCode::BAD_REQUEST, gone)
        })
    }

    /// The accounts here that a setup means, each with its name here, and a line for each that its
    /// agent can't use in its project.
    pub async fn find(
        &self,
        wanted: &[SetupApp],
        who: Who<'_>,
    ) -> Result<(Vec<(String, String)>, Vec<String>)> {
        let all = self.all().await?;
        let (mut found, mut missing) = (Vec::new(), Vec::new());
        for one in wanted {
            let is_same = |(app, account): &(&AppRow, &Account)| {
                print_of(&app.place) == one.place && account.given_name == one.account
            };
            // An id alone is not enough: another server can have written it beside another name.
            let same = all.account(&one.id).filter(is_same).or_else(|| {
                let mut accounts = all.accounts.iter().filter_map(|a| all.account(&a.id));
                accounts.find(is_same)
            });
            match same {
                Some((app, account)) if all.is_for(account, who) => {
                    found.push((account.id.clone(), shown_name(app, account)));
                }
                Some((app, account)) => missing.push(all.not_for(app, account, who)),
                None => {
                    let (app, account) = (visible_line(&one.app), one.account.as_deref());
                    let account = account.map(|name| format!(" ({})", visible_line(name)));
                    let account = account.unwrap_or_default();
                    missing.push(format!("The app {app}{account} is not connected here"));
                }
            }
        }
        Ok((found, missing))
    }

    /// The accounts that a project may use, as the user calls them, and which agents may.
    pub async fn names(&self, project: Option<&str>) -> Result<Vec<serde_json::Value>> {
        let all = self.all().await?;
        let accounts = all.accounts.iter().filter_map(|one| all.account(&one.id));
        let accounts = accounts.filter(|(_, account)| all.is_for_project(account, project));
        let named = accounts.map(|(app, one)| {
            serde_json::json!({
                "id": one.id,
                "name": shown_name(app, one),
                "agents": one.agents,
            })
        });
        Ok(named.collect())
    }

    /// A line for each of these accounts that an agent can't use in a project.
    pub async fn gone(&self, ids: &[String], who: Who<'_>) -> Result<Vec<String>> {
        if ids.is_empty() {
            return Ok(Vec::new());
        }
        let all = self.all().await?;
        let line = |id: &String| match all.account(id) {
            None => Some("One of the apps is not connected any more".to_owned()),
            Some((_, account)) if all.is_for(account, who) => None,
            Some((app, account)) => Some(all.not_for(app, account, who)),
        };
        Ok(ids.iter().filter_map(line).collect())
    }
}

impl All {
    fn not_for(&self, app: &AppRow, account: &Account, who: Who<'_>) -> String {
        let what = if self.is_for_project(account, who.project) {
            "agent"
        } else {
            "project"
        };
        format!("This {what} may not use {}", shown_name(app, account))
    }
}

/// How the user calls an account.
fn shown_name(app: &AppRow, account: &Account) -> String {
    match &account.given_name {
        Some(name) => format!("{} ({name})", app.name),
        None => app.name.clone(),
    }
}

/// A short name for a program to read, such as `linear_work`.
fn slug(app: &str, account: Option<&str>) -> String {
    // Many models take at most 64 characters, and the name of the tool has to fit, too.
    let part = |text: &str, max: usize| {
        let mut slug = String::new();
        for c in text.chars() {
            if c.is_ascii_alphanumeric() {
                slug.push(c.to_ascii_lowercase());
            } else if !(slug.is_empty() || slug.ends_with('_')) {
                slug.push('_');
            }
        }
        slug.truncate(max);
        slug.truncate(slug.trim_end_matches('_').len());
        slug
    };
    let account = part(account.unwrap_or_default(), 8);
    let app = part(app, if account.is_empty() { 18 } else { 10 });
    match (app.as_str(), account.as_str()) {
        ("", "") => "app".to_owned(),
        (one, "") | ("", one) => one.to_owned(),
        (app, account) => format!("{app}_{account}"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn secret(text: &str) -> Secret {
        Secret::new(text.to_owned())
    }

    fn app(url: &str) -> AppRow {
        AppRow {
            id: "app".to_owned(),
            name: "Linear".to_owned(),
            place: Place::Web {
                url: url.to_owned(),
            },
            about: About::default(),
            added_at: 0,
        }
    }

    #[test]
    fn what_is_sealed_should_open_only_for_its_own_account_and_address() {
        let hidden = Hidden::new(
            vec![("X-Key".to_owned(), secret("made-up\"\n"))],
            Some(Tokens {
                issuer: "https://login.example.com".to_owned(),
                server: "https://login.example.com/token".to_owned(),
                takes_header: true,
                public: true,
                client: Client {
                    id: "ade".to_owned(),
                    secret: Some(secret("made-up-2")),
                    typed: true,
                },
                resource: "https://mcp.example.com/".to_owned(),
                scope: None,
                access: secret("made-up-3"),
                refresh: None,
                ends_at: Some(7),
            }),
        );
        let here = app("https://mcp.example.com/");
        let label = |app: &AppRow, id: &str| super::label(app, id).unwrap();
        let text = hidden_text(&label(&here, "a"), &hidden).unwrap();
        let opened = open_hidden(&text, &label(&here, "a")).unwrap();
        assert!(opened.fields[0].1.is_same(&hidden.fields[0].1));
        let tokens = opened.tokens.unwrap();
        assert!(tokens.access.is_same(&secret("made-up-3")) && tokens.client.typed);
        assert!(open_hidden(&text, &label(&here, "b")).is_none());
        let evil = app("https://evil.example/");
        assert!(open_hidden(&text, &label(&evil, "a")).is_none());
    }

    #[test]
    fn a_tool_that_the_user_did_not_see_should_ask() {
        let tool = |print: &str| Tool {
            name: "a".to_owned(),
            title: String::new(),
            about: String::new(),
            reads_only: true,
            print: print.to_owned(),
            shown: serde_json::Value::Null,
        };
        let ruled = |rule| Ruled {
            stamp: String::new(),
            rule,
            prints: vec!["1".to_owned(), "2".to_owned()],
        };
        assert_eq!(counts(None, &tool("1")), (Rule::Ask, Some(News::New)));
        let allow = ruled(Rule::Allow);
        assert_eq!(counts(Some(&allow), &tool("2")), (Rule::Allow, None));
        let changed = Some(News::Changed);
        assert_eq!(counts(Some(&allow), &tool("3")), (Rule::Ask, changed));
        let block = ruled(Rule::Block);
        assert_eq!(counts(Some(&block), &tool("3")), (Rule::Block, changed));
    }

    #[test]
    fn a_name_for_agents_should_be_short_and_plain() {
        for (app, account, name) in [
            ("Linear", None, "linear"),
            ("Linear", Some("Work"), "linear_work"),
            ("My  App!", Some("é"), "my_app"),
            ("日本", None, "app"),
            ("A very long name of an app", Some("x"), "a_very_lon_x"),
        ] {
            assert_eq!(slug(app, account), name);
        }
    }

    #[test]
    fn fields_should_fit_where_they_go() {
        let check = |name: &str, value: &str, on_web| {
            check_fields(&[(name.to_owned(), secret(value))], on_web).is_ok()
        };
        assert!(check("Authorization", "Bearer made-up", true));
        assert!(check("LINEAR_API_KEY", "a b\nc", false));
        for (name, value) in [
            ("Host", "x"),
            ("Mcp-Method", "x"),
            ("content-LENGTH", "1"),
            ("a b", "x"),
            ("X-Key", ""),
            ("X-Key", "a\r\nb: c"),
            ("X-Key", " a"),
            ("", "x"),
        ] {
            assert!(!check(name, value, true), "{name}");
        }
        for name in ["PATH", "LD_PRELOAD", "a-b", ""] {
            assert!(!check(name, "x", false), "{name}");
        }
        let twice = [
            ("X-Key".to_owned(), secret("a")),
            ("x-key".to_owned(), secret("b")),
        ];
        assert!(check_fields(&twice, true).is_err());
    }

    #[test]
    fn a_command_should_be_what_is_shown() {
        let clean = |command: &str, arg: &str| {
            let args = vec![arg.to_owned()];
            Place::Program {
                command: command.to_owned(),
                args,
            }
            .clean()
            .is_ok()
        };
        assert!(clean("npx", "a b"));
        assert!(!clean("", "a") && !clean("npx", "a\u{202e}b") && !clean("a\nb", "c"));
    }
}
