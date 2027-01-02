//! SQLite storage: one writer thread, a few read connections.
//!
//! **Order of work.** An event is numbered, saved and committed, and only then made visible to
//! sockets. So a number that an app has seen is always on disk, and a restarted server continues
//! after it.
//!
//! **Grouping.** The writer commits at once if the last commit was at least [`GROUP`] ago.
//! Otherwise it collects events until then. A lone event has no added delay, and a busy server
//! makes at most 125 commits a second, however many events arrive.
//!
//! **Text that is still streaming** is not in its row. A reader joins it from the events, and the
//! final text is saved in the row when it ends. This keeps the cost of each new piece small,
//! however long the text is.

use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::path::PathBuf;
use std::sync::mpsc::{Receiver, RecvTimeoutError, SyncSender, sync_channel};
use std::sync::{Arc, Mutex, PoisonError};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use anyhow::{Context, Result, anyhow, bail};
use rusqlite::{Connection, OptionalExtension, params};
use tokio::sync::{Notify, oneshot, watch};

use crate::agents::lock;
use crate::back::{Back, Noted, Point};
use crate::backup;
use crate::clean;
use crate::git;
use crate::log;
use crate::model::{
    AgentCommand, AskState, Begun, ChangeCounts, CommandState, Compaction, Environment, Event,
    EventBody, Exposed, Helper, Image, Level, Limit, Linked, OfSchedule, Permission, ProposalState,
    QuestionState, Queue, Reply, Row, RowBody, Said, SecretState, SentCode, Session, Several,
    Snoozed, Status, Step, ToolState, Turn, Waiting,
};
use crate::options::{self, Chosen, Offer};
use crate::outside::{CodeRef, MAX_ITEMS};
use crate::restart::{COPIED, STOPPED};
use crate::transcript::row_id;
use crate::turns::{self, LastTurn};
use crate::usage::Used;
use crate::{project_commands, schedules, shared, usage};

pub const DB_FILE: &str = "ade.sqlite3";

/// How long events may be collected before they are committed and sent together.
const GROUP: Duration = Duration::from_millis(8);
/// More missed events than this gives a reset instead of a replay.
pub const MAX_REPLAY_EVENTS: i64 = 2_000;
/// More waiting bytes than this gives a reset instead of a replay.
const MAX_WAITING_BYTES: i64 = 4 * 1024 * 1024;
/// Limits of one `events` message, so that a replay never holds much memory.
const CHUNK_EVENTS: i64 = 500;
const CHUNK_BYTES: usize = 256 * 1024;
const MAX_IDLE_READERS: usize = 4;
/// A turn in which nothing happened for so long doesn't go on after a restart.
pub const TOO_OLD: i64 = 7 * 24 * 60 * 60 * 1000;
/// A turn that was cut off so soon after it went on counts as one more in a row.
const SOON: i64 = 5 * 60 * 1000;
/// So often in a row ADE goes on by itself with a session that is soon cut off again.
pub const MOST_TRIES: u32 = 2;
/// So often ADE goes on after a limit before the user does something in the session.
const MOST_ALONE: u32 = 10;
/// The longest wait for the end of a limit that no user chose. A month has one of these.
const LONGEST_WAIT: i64 = 35 * 24 * 60 * 60 * 1000;
/// The longest event that is made by joining pieces of text.
const MAX_JOINED: usize = 64 * 1024;

const SCHEMA: &str = "
-- side: the last event of the asker that a side chat heard of. Without one, it is no side chat.
-- back: the last event with which the user went back to an earlier message, or 0.
CREATE TABLE IF NOT EXISTS sessions (
    num        INTEGER PRIMARY KEY,
    id         TEXT NOT NULL UNIQUE,
    title      TEXT NOT NULL,
    project    TEXT NOT NULL,
    agent      TEXT NOT NULL,
    status     TEXT NOT NULL,
    last_seq   INTEGER NOT NULL,
    row_count  INTEGER NOT NULL,
    updated_at INTEGER NOT NULL,
    status_at  INTEGER NOT NULL DEFAULT 0,
    waiting    TEXT,
    settled    INTEGER NOT NULL DEFAULT 0,
    branch     TEXT,
    worktree   INTEGER NOT NULL DEFAULT 0,
    changes    TEXT,
    exposed    TEXT,
    model      TEXT,
    steers     INTEGER NOT NULL DEFAULT 0,
    sees_images INTEGER,
    guarded    INTEGER NOT NULL DEFAULT 0,
    link       TEXT,
    asker      TEXT,
    side       INTEGER,
    begun      TEXT,
    schedule   TEXT,
    items      TEXT,
    limited    TEXT,
    snoozed    TEXT,
    back       INTEGER NOT NULL DEFAULT 0,
    several    TEXT
);
-- json is the complete event, exactly as it is sent.
CREATE TABLE IF NOT EXISTS events (
    session INTEGER NOT NULL,
    seq     INTEGER NOT NULL,
    json    TEXT NOT NULL,
    PRIMARY KEY (session, seq)
) WITHOUT ROWID;
CREATE TABLE IF NOT EXISTS rows (
    session   INTEGER NOT NULL,
    idx       INTEGER NOT NULL,
    id        TEXT NOT NULL,
    first_seq INTEGER NOT NULL,
    last_seq  INTEGER NOT NULL,
    ts        INTEGER NOT NULL,
    body      TEXT NOT NULL,
    PRIMARY KEY (session, idx)
) WITHOUT ROWID;
CREATE UNIQUE INDEX IF NOT EXISTS rows_by_id ON rows (session, id);
-- Apart from the rows, so that reading rows never touches large outputs.
CREATE TABLE IF NOT EXISTS outputs (
    session INTEGER NOT NULL,
    row_id  TEXT NOT NULL,
    text    TEXT NOT NULL,
    PRIMARY KEY (session, row_id)
);
-- Sessions with a real agent. agent_session is the agent's own id, needed to continue it.
-- base is the commit that was current at the start, or empty when there was none. rev and digest
-- belong to the last look at the changes. offers, chosen, commands and queue are JSON.
-- project_key is the real path of the main repository. tool_server is the name of ADE's tools in this session.
-- stage is how far the turn is: 1 when the agent has the message, 2 when the user stops it, 3 when
-- the message goes to the agent at this moment. tries is
-- how often in a row ADE went on with it after a restart or a limit, and tried_at when it last did.
-- alone counts that after limits until the user does something. cut is when
-- a turn did its last thing that the end of a server cut off, until that goes on or says that it
-- waits. process is the number of the last agent process and its start, in seconds.
-- prepare: empty while the commands for a new copy still have to run, then what the agent hears of
-- them, and nothing when it has. cleans: 1 while the commands still have to clean up after it.
-- back: the user went back to an earlier message, and the agent has not heard of it. JSON.
-- going_back: the files go back at this moment, and this commit has what was in them until then.
-- own_title: ADE made the title out of the task, and the agent can give a better one.
CREATE TABLE IF NOT EXISTS live (
    session       INTEGER PRIMARY KEY,
    folder        TEXT NOT NULL,
    agent_session TEXT,
    base          TEXT,
    rev           INTEGER NOT NULL DEFAULT 0,
    digest        TEXT,
    offers        TEXT,
    chosen        TEXT,
    commands      TEXT,
    queue         TEXT,
    project_key   TEXT,
    tool_server   TEXT,
    own_title     INTEGER NOT NULL DEFAULT 0,
    stage         INTEGER NOT NULL DEFAULT 0,
    tries         INTEGER NOT NULL DEFAULT 0,
    tried_at      INTEGER NOT NULL DEFAULT 0,
    alone         INTEGER NOT NULL DEFAULT 0,
    cut           INTEGER NOT NULL DEFAULT 0,
    process       TEXT,
    prepare       TEXT,
    cleans        INTEGER NOT NULL DEFAULT 0,
    back          TEXT,
    going_back    TEXT
);
-- Which file this was, so that a copy is known as one. ended_at is when a server last ended by itself.
CREATE TABLE IF NOT EXISTS last_server (
    id       INTEGER PRIMARY KEY CHECK (id = 1),
    file     TEXT NOT NULL,
    ended_at INTEGER NOT NULL DEFAULT 0
);
-- What each agent offered for its last new session, as JSON.
CREATE TABLE IF NOT EXISTS offers (
    agent TEXT PRIMARY KEY,
    json  TEXT NOT NULL
);
-- What each agent said that it can do, when it last started.
CREATE TABLE IF NOT EXISTS abilities (
    agent       TEXT PRIMARY KEY,
    steers      INTEGER NOT NULL,
    sees_images INTEGER NOT NULL,
    continues   INTEGER NOT NULL DEFAULT 0
);
-- How the last use of each agent went, as JSON, and when.
CREATE TABLE IF NOT EXISTS last_uses (
    agent TEXT PRIMARY KEY,
    how   TEXT NOT NULL,
    at    INTEGER NOT NULL
);
-- The turns of live sessions, as JSON.
CREATE TABLE IF NOT EXISTS turns (
    session INTEGER NOT NULL,
    num     INTEGER NOT NULL,
    json    TEXT NOT NULL,
    PRIMARY KEY (session, num)
) WITHOUT ROWID;
-- Image files that the server keeps, and the rows that show them.
CREATE TABLE IF NOT EXISTS images (
    id       TEXT PRIMARY KEY,
    json     TEXT NOT NULL,
    added_at INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS image_uses (
    session INTEGER NOT NULL,
    idx     INTEGER NOT NULL,
    image   TEXT NOT NULL,
    PRIMARY KEY (session, idx, image)
) WITHOUT ROWID;
CREATE INDEX IF NOT EXISTS image_uses_by_image ON image_uses (image);
-- The separate copies of projects that ADE made. path is the top folder, without links.
CREATE TABLE IF NOT EXISTS copies (
    path    TEXT PRIMARY KEY,
    project TEXT NOT NULL,
    session TEXT
);
-- Copies that are being made. What is in here when a server starts has no session, and is removed.
CREATE TABLE IF NOT EXISTS half_copies (
    path       TEXT PRIMARY KEY,
    repository TEXT NOT NULL,
    branch     TEXT NOT NULL,
    base       TEXT NOT NULL
);
-- The highest number that a deleted session had, so that no other one gets it again.
CREATE TABLE IF NOT EXISTS gone_sessions (
    one INTEGER PRIMARY KEY CHECK (one = 1),
    num INTEGER NOT NULL
);
-- Connected phones. key_hash is the SHA-256 of the key, which only the phone has.
CREATE TABLE IF NOT EXISTS phones (
    id           TEXT PRIMARY KEY,
    name         TEXT NOT NULL,
    key_hash     BLOB NOT NULL,
    added_at     INTEGER NOT NULL,
    last_seen_at INTEGER NOT NULL
);
-- The requests that are looked at for a session. json has all of it.
CREATE TABLE IF NOT EXISTS code_watches (
    num  INTEGER PRIMARY KEY,
    id   TEXT NOT NULL UNIQUE,
    json TEXT NOT NULL
);
-- Accounts at GitHub and GitLab. sealed holds the token and everything that says what it is for,
-- encrypted. It is empty when a program such as gh has the token.
CREATE TABLE IF NOT EXISTS code_accounts (
    id          TEXT PRIMARY KEY,
    kind        TEXT NOT NULL,
    address     TEXT NOT NULL,
    login       TEXT NOT NULL,
    name        TEXT NOT NULL,
    given_name  TEXT,
    how         TEXT NOT NULL,
    rights      TEXT,
    ends_at     INTEGER,
    state       TEXT NOT NULL,
    certificate TEXT,
    added_at    INTEGER NOT NULL,
    sealed      BLOB
);
-- Apps that give tools to agents. place is an address or a command, as JSON. about is what the app
-- says about itself. See docs/connected-apps.md.
CREATE TABLE IF NOT EXISTS tool_apps (
    id       TEXT PRIMARY KEY,
    name     TEXT NOT NULL,
    place    TEXT NOT NULL UNIQUE,
    about    TEXT NOT NULL,
    added_at INTEGER NOT NULL
);
-- Their accounts. fields has the names of the headers or variables, and sealed has everything
-- secret together with what it is for, encrypted. wants has the rights that the app asked for.
-- agents has the ids of the agents that may use it, as JSON. Nothing is every agent. stamp is new
-- each time that the user says who may use it.
CREATE TABLE IF NOT EXISTS tool_accounts (
    id         TEXT PRIMARY KEY,
    app        TEXT NOT NULL,
    given_name TEXT,
    how        TEXT NOT NULL,
    fields     TEXT NOT NULL,
    state      TEXT NOT NULL,
    wants      TEXT,
    tools      TEXT NOT NULL,
    left_out   INTEGER NOT NULL,
    looked_at  INTEGER NOT NULL,
    used_at    INTEGER,
    added_at   INTEGER NOT NULL,
    sealed     BLOB,
    used_agent   TEXT,
    used_project TEXT,
    agents       TEXT,
    stamp        TEXT
);
-- What a tool may do. prints has the versions of it that the user saw, and stamp is new with each
-- change.
CREATE TABLE IF NOT EXISTS tool_rules (
    app    TEXT NOT NULL,
    tool   TEXT NOT NULL,
    rule   TEXT NOT NULL,
    prints TEXT NOT NULL,
    stamp  TEXT NOT NULL,
    PRIMARY KEY (app, tool)
);
-- Which projects may use an account. * is every project.
CREATE TABLE IF NOT EXISTS tool_projects (
    account TEXT NOT NULL,
    project TEXT NOT NULL,
    PRIMARY KEY (account, project)
);
-- The marketplace: what the registries said, as they said it. body is JSON. See docs/marketplace.md.
CREATE TABLE IF NOT EXISTS market_lists (
    kind    TEXT PRIMARY KEY,
    read_at INTEGER NOT NULL,
    body    TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS market_apps (
    name     TEXT PRIMARY KEY,
    found_at INTEGER NOT NULL,
    body     TEXT NOT NULL
);
CREATE TABLE IF NOT EXISTS market_icons (
    url  TEXT PRIMARY KEY,
    icon TEXT NOT NULL
);
-- The picture of each publisher of an app that was found. Without one when it has none.
CREATE TABLE IF NOT EXISTS market_logos (
    publisher TEXT PRIMARY KEY,
    read_at   INTEGER NOT NULL,
    kind      TEXT,
    body      BLOB
);
-- The agents that ADE installed here, each with everything that starts it.
CREATE TABLE IF NOT EXISTS market_agents (
    id   TEXT PRIMARY KEY,
    body TEXT NOT NULL
);
-- Variables. sealed holds the value and everything that says what it is for, encrypted.
CREATE TABLE IF NOT EXISTS variables (
    id          TEXT PRIMARY KEY,
    name        TEXT NOT NULL,
    kind        TEXT NOT NULL,
    project     TEXT,
    environment TEXT,
    sealed      BLOB NOT NULL,
    rev         INTEGER NOT NULL,
    created_at  INTEGER NOT NULL,
    updated_at  INTEGER NOT NULL,
    used_at     INTEGER,
    unseen      INTEGER NOT NULL DEFAULT 0,
    value_at    INTEGER NOT NULL DEFAULT 0
);
CREATE UNIQUE INDEX IF NOT EXISTS variables_by_place
    ON variables (name, coalesce(project, ''), coalesce(environment, ''));
-- Which change of the shared settings a variable came from or went into. grp is their group, and rev
-- the one of the variable at that time. gone: the change took it away.
CREATE TABLE IF NOT EXISTS variable_boxes (
    id      TEXT PRIMARY KEY,
    grp     TEXT NOT NULL,
    machine TEXT NOT NULL,
    number  INTEGER NOT NULL,
    print   TEXT NOT NULL,
    at      INTEGER NOT NULL,
    rev     INTEGER NOT NULL,
    gone    INTEGER NOT NULL
);
-- The sessions that agents of other servers use, for each of their own sessions and each project.
CREATE TABLE IF NOT EXISTS link_sessions (
    machine     TEXT NOT NULL,
    far_session TEXT NOT NULL,
    project     TEXT NOT NULL,
    session     TEXT NOT NULL,
    branch      TEXT NOT NULL,
    PRIMARY KEY (machine, far_session, project)
);
-- When each link was last used.
CREATE TABLE IF NOT EXISTS link_uses (
    machine TEXT PRIMARY KEY,
    used_at INTEGER NOT NULL
);
-- The commands that a link may run again, when its rule is the automatic one.
CREATE TABLE IF NOT EXISTS link_commands (
    machine TEXT NOT NULL,
    project TEXT NOT NULL,
    command TEXT NOT NULL,
    folder  TEXT NOT NULL,
    PRIMARY KEY (machine, project, command, folder)
);
-- The commands that used secrets. command never has a value in it.
CREATE TABLE IF NOT EXISTS uses (
    num       INTEGER PRIMARY KEY,
    at        INTEGER NOT NULL,
    session   TEXT NOT NULL,
    agent     TEXT NOT NULL,
    command   TEXT NOT NULL,
    names     TEXT NOT NULL,
    exit_code INTEGER
);
";

/// Columns that older databases do not have: the table, the name, and the rest.
const NEW_COLUMNS: &[(&str, &str, &str)] = &[
    ("sessions", "status_at", "INTEGER NOT NULL DEFAULT 0"),
    ("sessions", "waiting", "TEXT"),
    ("sessions", "limited", "TEXT"),
    ("sessions", "snoozed", "TEXT"),
    ("sessions", "back", "INTEGER NOT NULL DEFAULT 0"),
    ("sessions", "several", "TEXT"),
    ("live", "back", "TEXT"),
    ("live", "going_back", "TEXT"),
    ("sessions", "settled", "INTEGER NOT NULL DEFAULT 0"),
    ("sessions", "branch", "TEXT"),
    ("sessions", "worktree", "INTEGER NOT NULL DEFAULT 0"),
    ("sessions", "changes", "TEXT"),
    ("sessions", "exposed", "TEXT"),
    ("sessions", "model", "TEXT"),
    ("sessions", "steers", "INTEGER NOT NULL DEFAULT 0"),
    ("sessions", "sees_images", "INTEGER"),
    ("sessions", "guarded", "INTEGER NOT NULL DEFAULT 0"),
    ("sessions", "link", "TEXT"),
    ("sessions", "asker", "TEXT"),
    ("sessions", "side", "INTEGER"),
    ("sessions", "begun", "TEXT"),
    ("sessions", "schedule", "TEXT"),
    ("sessions", "items", "TEXT"),
    ("live", "base", "TEXT"),
    ("live", "own_title", "INTEGER NOT NULL DEFAULT 0"),
    ("copies", "is_foreign", "INTEGER NOT NULL DEFAULT 0"),
    ("phones", "push", "TEXT"),
    ("variables", "unseen", "INTEGER NOT NULL DEFAULT 0"),
    ("variables", "value_at", "INTEGER NOT NULL DEFAULT 0"),
    ("shared_machines", "control", "INTEGER NOT NULL DEFAULT 0"),
    ("shared_machines", "host", "TEXT"),
    ("live", "stage", "INTEGER NOT NULL DEFAULT 0"),
    ("live", "tries", "INTEGER NOT NULL DEFAULT 0"),
    ("live", "tried_at", "INTEGER NOT NULL DEFAULT 0"),
    ("live", "alone", "INTEGER NOT NULL DEFAULT 0"),
    ("live", "cut", "INTEGER NOT NULL DEFAULT 0"),
    ("live", "process", "TEXT"),
    ("live", "prepare", "TEXT"),
    ("live", "cleans", "INTEGER NOT NULL DEFAULT 0"),
    ("abilities", "continues", "INTEGER NOT NULL DEFAULT 0"),
    ("live", "rev", "INTEGER NOT NULL DEFAULT 0"),
    ("live", "digest", "TEXT"),
    ("live", "offers", "TEXT"),
    ("live", "chosen", "TEXT"),
    ("live", "queue", "TEXT"),
    ("live", "project_key", "TEXT"),
    ("live", "tool_server", "TEXT"),
    ("live", "commands", "TEXT"),
    ("tool_accounts", "used_agent", "TEXT"),
    ("tool_accounts", "used_project", "TEXT"),
    ("tool_accounts", "agents", "TEXT"),
    ("tool_accounts", "stamp", "TEXT"),
    ("schedule_runs", "event", "INTEGER"),
    ("schedule_runs", "about", "TEXT"),
];

/// A session and its number in the database.
#[derive(Debug, Clone)]
pub struct Entry {
    pub num: i64,
    pub session: Session,
    /// Grows when its options change, so that apps ask for them again. Not saved.
    pub options_rev: u64,
    /// The same for the commands of its agent.
    pub commands_rev: u64,
    /// The messages that wait.
    pub queue: Arc<Queue>,
    /// The turn that runs, or the last one.
    pub turn: Option<Arc<LastTurn>>,
    /// Which project its secrets belong to, and the name of ADE's tools. Nothing for a made-up
    /// session, and for an older one until its agent starts.
    pub project_key: Option<String>,
    pub tool_server: Option<String>,
    /// The last event of its asker that a side chat heard of.
    pub side_heard: i64,
    /// The last event with which the user went back to an earlier message, or 0.
    pub back: i64,
}

impl Entry {
    pub fn new(num: i64, session: Session) -> Self {
        Self {
            num,
            session,
            options_rev: 0,
            commands_rev: 0,
            queue: Arc::default(),
            turn: None,
            project_key: None,
            tool_server: None,
            side_heard: 0,
            back: 0,
        }
    }
}

/// The committed state of every session, by id.
pub type Sessions = HashMap<String, Entry>;

/// The answer after a commit: the number of the last event.
pub type Saved = oneshot::Receiver<Result<i64, String>>;

/// What a real agent adds to its session, in one transaction.
#[derive(Default)]
pub struct Work {
    pub create: Option<NewSession>,
    pub agent_session: Option<String>,
    /// The full texts of rows, by row id.
    pub outputs: Vec<(String, String)>,
    pub bodies: Vec<EventBody>,
    /// What the session waits for, if it needs the user after these events.
    pub waiting: Option<Waiting>,
    pub look: Option<Look>,
    /// What the last search for known values found.
    pub exposed: Option<Option<Exposed>>,
    pub options: Option<Options>,
    /// What the agent announced. Complete each time.
    pub commands: Option<Vec<AgentCommand>>,
    /// The user's decision. It counts only when the session is done and no message waits.
    pub settled: Option<bool>,
    /// The commands that clean up run when this settles the session, unless it is settled already.
    pub cleans_up: bool,
    /// They have run, or can't.
    pub cleaned: bool,
    /// A limit ended the turn, or keeps the session from going on.
    pub reached: Option<Reached>,
    /// Whether the session goes on by itself when its limit ends.
    pub waits_for_limit: Option<bool>,
    /// It waits for the same limit longer, until then.
    pub later: Option<i64>,
    /// All of this is only for a session that still waits for the limit that ends then. Otherwise
    /// nothing is saved, and the answer is `GONE`.
    pub while_waits: Option<i64>,
    /// Only if the user has not settled it. Otherwise nothing is saved, and the answer is `GONE`.
    pub only_open: bool,
    /// The turn goes on after a limit, without the user.
    pub goes_on_alone: bool,
    /// The user puts it away until this time, or wakes it.
    pub snooze: Option<Option<i64>>,
    /// It comes back if its time is over.
    pub wakes: bool,
    /// New image files that the agent sent.
    pub images: Vec<Image>,
    /// The messages that wait after these events.
    pub queue: Option<Arc<Queue>>,
    /// A turn starts with the first of these events.
    pub turn_starts: bool,
    /// How often in a row ADE went on with it after a restart. Nothing when that doesn't change.
    pub tries: Option<u32>,
    /// It doesn't go on after the restart, and says so.
    pub rests: bool,
    /// The process of its agent, with its start.
    pub process: Option<String>,
    pub stage: Option<Stage>,
    /// The commands for the new copy have run, and this is what the agent hears of them. Nothing in
    /// it when it has heard.
    pub prepared: Option<Option<String>>,
    /// The user went back to an earlier message, and this is what the agent needs for it. Nothing in
    /// it when it has heard.
    pub back: Option<Option<Back>>,
    /// The files go back from now on, and this commit has what was in them. Nothing in it when that
    /// is over.
    pub returning: Option<Option<String>>,
    /// What was in the files right before the message of this turn.
    pub noted: Option<Noted>,
    /// Where the memory of the agent is at the end of this turn.
    pub after: Option<Point>,
    /// The turn ends with the last of these events.
    pub turn_ends: bool,
    /// What the turn used, or what came after the last one.
    pub used: Option<Used>,
    pub abilities: Option<Abilities>,
    /// The project and the name of ADE's tools, for a session from before they were noted.
    pub place: Option<(Option<String>, String)>,
    /// It gets text that other people wrote. This never ends.
    pub guard: bool,
    /// From now on, it asks for each step.
    pub ask_again: bool,
    /// The run of a schedule is over, and whether it needs the user.
    pub run_over: Option<bool>,
    /// The user wrote something after the run of a schedule.
    pub heard: bool,
    /// A side chat heard what was said in its asker, up to this event.
    pub side_heard: Option<i64>,
    /// An issue or a request that the session belongs to from now on.
    pub item: Option<CodeRef>,
    /// A name from the agent. It counts only when ADE made the one before out of the task.
    pub title: Option<String>,
}

/// What an agent said that it can do.
#[derive(Debug, Clone, Copy)]
pub struct Abilities {
    /// Read a message in the middle of a turn.
    pub steers: bool,
    pub sees_images: bool,
    /// Go on with an earlier session.
    pub continues: bool,
}

/// How far a turn is.
#[derive(Debug, Clone, Copy)]
pub enum Stage {
    /// The agent has the message.
    Given = 1,
    /// The user wants it to end.
    Stopped = 2,
    /// The agent gets the message now.
    Sends = 3,
}

/// Whether the agent got the last message before the end of the server.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Got {
    No,
    /// It ended just then.
    Maybe,
    Yes,
}

/// A turn that the end of the last server cut off, and that can go on.
pub struct Cut {
    pub session: String,
    pub got: Got,
    /// How often in a row ADE went on with it already.
    pub tries: u32,
}

/// What a look at the folder of a session found.
pub struct Look {
    pub base: Option<String>,
    pub branch: Option<String>,
    pub changes: Option<ChangeCounts>,
    /// Of the content of the changes.
    pub digest: Option<String>,
}

/// What can be chosen in a session now.
pub struct Options {
    pub offers: Vec<Offer>,
    pub chosen: Chosen,
    /// Also keep them as what this agent offers for a new session.
    pub for_new_sessions: bool,
}

impl Work {
    /// About how much memory this needs.
    pub fn size(&self) -> usize {
        let outputs: usize = self.outputs.iter().map(|(_, text)| text.len()).sum();
        let texts: usize = self
            .bodies
            .iter()
            .map(|body| match body {
                EventBody::TextDelta { text, .. } => text.len(),
                EventBody::Question { fields, .. } => {
                    serde_json::to_string(fields).map_or(0, |json| json.len())
                }
                _ => 0,
            })
            .sum();
        outputs + texts
    }

    /// There is nothing but events.
    fn has_only_events(&self) -> bool {
        self.create.is_none()
            && self.agent_session.is_none()
            && self.outputs.is_empty()
            && self.waiting.is_none()
            && self.look.is_none()
            && self.exposed.is_none()
            && self.options.is_none()
            && self.commands.is_none()
            && self.settled.is_none()
            && !self.cleans_up
            && !self.cleaned
            && self.reached.is_none()
            && self.waits_for_limit.is_none()
            && self.later.is_none()
            && self.while_waits.is_none()
            && !self.only_open
            && !self.goes_on_alone
            && self.snooze.is_none()
            && !self.wakes
            && self.images.is_empty()
            && self.queue.is_none()
            && !self.turn_starts
            && !self.turn_ends
            && self.tries.is_none()
            && !self.rests
            && self.process.is_none()
            && self.prepared.is_none()
            && self.back.is_none()
            && self.returning.is_none()
            && self.noted.is_none()
            && self.after.is_none()
            && self.stage.is_none()
            && self.used.is_none()
            && self.abilities.is_none()
            && self.place.is_none()
            && !self.guard
            && !self.ask_again
            && self.run_over.is_none()
            && !self.heard
            && self.side_heard.is_none()
            && self.item.is_none()
            && self.title.is_none()
    }
}

pub struct NewSession {
    pub title: String,
    /// ADE made the title out of the task, so the agent can give a better one.
    pub own_title: bool,
    pub project: String,
    pub agent: String,
    pub folder: String,
    pub worktree: bool,
    pub branch: Option<String>,
    /// The commit that is current now. Empty when there is none, and nothing if it is not known.
    pub base: Option<String>,
    pub chosen: Chosen,
    pub model: Option<String>,
    /// The top folder of the copy that ADE made for it.
    pub copy: Option<String>,
    /// Of the project, also when the session works in a copy.
    pub project_key: Option<String>,
    pub tool_server: String,
    /// It is for agents of another server.
    pub link: Option<Linked>,
    /// The session whose agent asked for it.
    pub asker: Option<String>,
    pub side: bool,
    pub schedule: Option<OfSchedule>,
    pub several: Option<Several>,
    pub begun: Begun,
    /// The commands for a new copy run before its first message.
    pub prepare: bool,
}

/// What the server must know to continue a session with a real agent.
pub struct LiveSession {
    pub folder: String,
    pub agent_session: Option<String>,
    pub base: Option<String>,
    pub rev: i64,
    pub digest: Option<String>,
    pub offers: Option<Vec<Offer>>,
    pub chosen: Chosen,
    /// Empty while the commands for the new copy still have to run, and then what the agent hears.
    pub prepare: Option<String>,
    /// The user went back to an earlier message, and the agent has not heard of it.
    pub back: Option<Back>,
}

/// A limit that a session has reached.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Reached {
    pub until: Option<i64>,
    /// Goes on by itself then, unless that went wrong before.
    pub waits: bool,
    /// How often in a row that went wrong, if it is known.
    pub tries: Option<u32>,
}

struct Append {
    session: String,
    work: Work,
    /// Pieces of text that arrive together may become one event.
    join: bool,
    replies: Vec<oneshot::Sender<Result<i64, String>>>,
    /// It came too late, and was not saved.
    gone: bool,
}

impl Append {
    fn new(session: &str, work: Work, join: bool) -> (Self, Saved) {
        let (reply, answer) = oneshot::channel();
        let job = Self {
            session: session.to_owned(),
            work,
            join,
            replies: vec![reply],
            gone: false,
        };
        (job, answer)
    }
}

#[expect(
    clippy::large_enum_variant,
    reason = "nearly every job is the large one, and a box would cost time for each event"
)]
enum Job {
    Append(Append),
    /// All of them are saved, or none.
    Together(Vec<Append>),
    /// A session and its helpers, which the user has settled. First nothing of them may change any
    /// more, and then they are deleted.
    Leave(Vec<String>, oneshot::Sender<bool>),
    Remove(Vec<String>, oneshot::Sender<Result<bool>>),
    /// Anything that is not part of a session.
    Other(Other),
}

type Other = Box<dyn FnOnce(&Connection) + Send>;
type Leaving = Arc<Mutex<HashSet<String>>>;

/// What the user reads who opens a session while it is being deleted.
pub const LEAVING: &str = "ADE is deleting this session";
/// The answer to work that was only for a session that waits for a limit, or that is not settled.
pub const GONE: &str = "this session does not wait for that limit any more";

/// Nothing of these sessions changes for as long as this lives.
pub struct Left {
    family: Vec<String>,
    leaving: Leaving,
}

impl Drop for Left {
    fn drop(&mut self) {
        let mut leaving = lock(&self.leaving);
        leaving.retain(|id| !self.family.contains(id));
    }
}

pub struct Store {
    path: PathBuf,
    writer: SyncSender<Job>,
    readers: Mutex<Vec<Connection>>,
    sessions: watch::Receiver<Sessions>,
    /// A session waits for the end of a limit from now on.
    pub limited: Arc<Notify>,
    /// A session sleeps from now on.
    pub snoozed: Arc<Notify>,
    /// The sessions that are being deleted. Nothing of them is saved.
    leaving: Leaving,
    /// Commands and helpers on other servers that were open when the last server here ended: the
    /// machine, and the row.
    lost: Mutex<Vec<(String, String)>>,
    /// The turns that were cut off then, and can go on. The latest one is first.
    cut: Mutex<Vec<Cut>>,
    /// The agents of the last server, which may still run.
    left: Mutex<Vec<String>>,
}

/// The next events for a socket.
pub enum Pull {
    /// `last` is the number of the last event in `json`, a JSON array.
    Events {
        json: String,
        last: i64,
        more: bool,
    },
    UpToDate,
    /// Too far behind, or ahead of the database.
    Reset {
        seq: i64,
    },
}

impl Store {
    pub fn open(folder: &Path) -> Result<Arc<Self>> {
        let path = folder.join(DB_FILE);
        let mut conn = Connection::open(&path).context("cannot open the database")?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        // FULL syncs the log at each commit, before readers can see it. NORMAL would survive a
        // crash of this process, but not one of the whole machine. On a Mac, only `fullfsync`
        // also empties the cache of the disk, which a power cut would lose. It costs about
        // 0.5 ms for each commit. Other systems ignore it, because their sync already does this.
        conn.pragma_update(None, "synchronous", "FULL")?;
        conn.pragma_update(None, "fullfsync", true)?;
        conn.execute_batch(SCHEMA)?;
        conn.execute_batch(shared::SCHEMA)?;
        conn.execute_batch(backup::SCHEMA)?;
        conn.execute_batch(schedules::SCHEMA)?;
        conn.execute_batch(schedules::EVENTS_SCHEMA)?;
        conn.execute_batch(usage::SCHEMA)?;
        conn.execute_batch(project_commands::SCHEMA)?;
        add_new_columns(&mut conn)?;

        let mut sessions = load_sessions(&conn)?;
        let Ended { lost, cut, left } = end_interrupted(&mut conn, &mut sessions, &path)?;
        let (publish, committed) = watch::channel(sessions.clone());
        let (writer, jobs) = sync_channel(1024);
        let leaving = Leaving::default();
        let gone = Arc::clone(&leaving);
        let limited = Arc::new(Notify::new());
        let snoozed = Arc::new(Notify::new());
        let times = [Arc::clone(&limited), Arc::clone(&snoozed)];
        std::thread::Builder::new()
            .name("store-writer".into())
            .spawn(move || write_loop(conn, &jobs, sessions, &publish, &gone, &times))?;
        Ok(Arc::new(Self {
            path,
            writer,
            readers: Mutex::default(),
            sessions: committed,
            limited,
            snoozed,
            leaving,
            lost: Mutex::new(lost),
            cut: Mutex::new(cut),
            left: Mutex::new(left),
        }))
    }

    pub fn take_cut(&self) -> Vec<Cut> {
        std::mem::take(&mut *lock(&self.cut))
    }

    pub fn take_left(&self) -> Vec<String> {
        std::mem::take(&mut *lock(&self.left))
    }

    pub fn take_lost(&self) -> Vec<(String, String)> {
        std::mem::take(&mut *crate::agents::lock(&self.lost))
    }

    /// What is needed to go on with the last turn of this session, which a limit has ended.
    pub async fn cut_now(self: &Arc<Self>, session: &str) -> Result<Option<Cut>> {
        let entry = self.sessions.borrow().get(session).cloned();
        let Some(entry) = entry else {
            return Ok(None);
        };
        let read = self.read(move |conn| {
            // The limit has settled the count.
            let cut = can_go_on(conn, &entry, now_ms(), 0)?;
            let shows_nothing: bool = conn
                .prepare_cached(
                    "SELECT body ->> 'type' = 'user' FROM rows
                      WHERE session = ?1 AND body ->> 'type' != 'notice' ORDER BY idx DESC LIMIT 1",
                )?
                .query_row([entry.num], |row| row.get(0))
                .optional()?
                .unwrap_or_default();
            Ok(cut.map(|cut| match cut.got {
                // It can have refused the message before it took it into its session.
                Got::Yes if shows_nothing => Cut {
                    got: Got::Maybe,
                    ..cut
                },
                _ => cut,
            }))
        });
        read.await
    }

    /// The committed state. It changes after each commit, never before.
    pub fn sessions(&self) -> watch::Receiver<Sessions> {
        self.sessions.clone()
    }

    pub fn session_num(&self, id: &str) -> Option<i64> {
        self.sessions.borrow().get(id).map(|entry| entry.num)
    }

    /// Every session, newest first.
    pub fn list(&self) -> Vec<Session> {
        newest_first(&self.sessions.borrow())
    }

    /// Queues events. The order of calls is the order of numbers. The answer arrives after the
    /// commit, with the number of the last event.
    pub fn append(&self, session: &str, bodies: Vec<EventBody>) -> Result<Saved> {
        let work = Work {
            bodies,
            ..Work::default()
        };
        self.queue(session, work, false)
    }

    /// Saves it, and waits for that.
    pub async fn save_now(&self, session: &str, work: Work) -> Result<(), String> {
        let saved = self
            .save(session, work)
            .map_err(|error| error.to_string())?;
        match saved.await {
            Ok(saved) => saved.map(drop),
            Err(_) => Err("the server is stopping".to_owned()),
        }
    }

    /// Like `append`, for a session with a real agent.
    pub fn save(&self, session: &str, work: Work) -> Result<Saved> {
        self.queue(session, work, true)
    }

    /// Makes new sessions. All of them are saved, or none.
    pub async fn create(&self, all: Vec<(String, Work)>) -> Result<(), String> {
        let (mut jobs, mut answers) = (Vec::new(), Vec::new());
        for (session, work) in all {
            let (job, answer) = Append::new(&session, work, false);
            jobs.push(job);
            answers.push(answer);
        }
        self.writer
            .try_send(Job::Together(jobs))
            .map_err(|_| "the server is too busy to save this")?;
        for answer in answers {
            answer.await.map_err(|_| "the server is stopping")??;
        }
        Ok(())
    }

    fn queue(&self, session: &str, work: Work, join: bool) -> Result<Saved> {
        let (job, answer) = Append::new(session, work, join);
        self.writer
            .try_send(Job::Append(job))
            .map_err(|_| anyhow!("the server is too busy to save this"))?;
        Ok(answer)
    }

    /// Queues `work` for the writer thread, which has the only connection that writes. Once
    /// queued, it runs even if nobody waits for the answer.
    pub fn write<T: Send + 'static>(
        &self,
        work: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> Result<oneshot::Receiver<Result<T>>> {
        let (reply, answer) = oneshot::channel();
        let work = move |conn: &Connection| {
            let _ = reply.send(work(conn));
        };
        self.writer
            .try_send(Job::Other(Box::new(work)))
            .map_err(|_| anyhow!("the server is too busy to save this"))?;
        Ok(answer)
    }

    /// Keeps an agent's session and its helpers as they are, before they are deleted. Nothing when
    /// it isn't settled, or when something of it works.
    pub async fn leave(&self, family: &[String]) -> Result<Option<Left>> {
        let (reply, answer) = oneshot::channel();
        self.writer
            .try_send(Job::Leave(family.to_vec(), reply))
            .map_err(|_| anyhow!("the server is too busy to save this"))?;
        Ok(answer.await?.then(|| Left {
            family: family.to_vec(),
            leaving: Arc::clone(&self.leaving),
        }))
    }

    /// Deletes an agent's session and its helpers, when it is settled and nothing of it works. Says
    /// whether they are gone.
    pub async fn remove(&self, family: Vec<String>) -> Result<bool> {
        let (reply, answer) = oneshot::channel();
        self.writer
            .try_send(Job::Remove(family, reply))
            .map_err(|_| anyhow!("the server is too busy to save this"))?;
        answer.await?
    }

    /// Makes the database smaller when much of it is empty. It takes long when it is large, and
    /// nothing is saved meanwhile. So it waits for another time when something works.
    pub async fn give_back_room(&self) -> Result<()> {
        let sessions = self.sessions();
        let works = move || {
            let sessions = sessions.borrow();
            sessions.values().any(|e| e.session.status != Status::Done)
        };
        let given = self.write(move |conn| {
            let count = |what| conn.pragma_query_value(None, what, |row| row.get::<_, i64>(0));
            let (all, free) = (count("page_count")?, count("freelist_count")?);
            if free * 4 > all && !works() {
                conn.execute_batch("VACUUM; PRAGMA wal_checkpoint(TRUNCATE);")?;
            }
            Ok(())
        })?;
        given.await?
    }

    /// Runs `work` with a read connection, away from the async threads.
    pub async fn read<T: Send + 'static>(
        self: &Arc<Self>,
        work: impl FnOnce(&Connection) -> Result<T> + Send + 'static,
    ) -> Result<T> {
        let store = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            let idle = store.lock_readers().pop();
            let conn = match idle {
                Some(conn) => conn,
                None => {
                    let conn = Connection::open(&store.path)?;
                    conn.pragma_update(None, "query_only", true)?;
                    conn
                }
            };
            let result = work(&conn);
            let mut readers = store.lock_readers();
            if readers.len() < MAX_IDLE_READERS {
                readers.push(conn);
            }
            result
        })
        .await?
    }

    fn lock_readers(&self) -> std::sync::MutexGuard<'_, Vec<Connection>> {
        self.readers.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

pub fn newest_first(sessions: &Sessions) -> Vec<Session> {
    let mut list: Vec<_> = sessions.values().map(|e| e.session.clone()).collect();
    list.sort_by(|a, b| {
        b.updated_at
            .cmp(&a.updated_at)
            .then_with(|| a.id.cmp(&b.id))
    });
    list
}

// ---- Writing ----

fn write_loop(
    mut conn: Connection,
    jobs: &Receiver<Job>,
    mut sessions: Sessions,
    publish: &watch::Sender<Sessions>,
    leaving: &Leaving,
    [limited, snoozed]: &[Arc<Notify>; 2],
) {
    let mut last_commit: Option<Instant> = None;
    while let Ok(first) = jobs.recv() {
        let mut batch = match first {
            Job::Append(job) => vec![job],
            Job::Together(jobs) => jobs,
            Job::Other(work) => {
                work(&conn);
                continue;
            }
            Job::Leave(family, reply) => {
                let _ = reply.send(leave(&sessions, leaving, family));
                continue;
            }
            Job::Remove(family, reply) => {
                let _ = reply.send(remove(&mut conn, &mut sessions, publish, &family));
                continue;
            }
        };
        let (mut leaves, mut removes) = (Vec::new(), Vec::new());
        let mut others = Vec::new();
        let deadline = last_commit.map(|at| at + GROUP);
        loop {
            let wait = deadline.map_or(Duration::ZERO, |at| {
                at.saturating_duration_since(Instant::now())
            });
            match jobs.recv_timeout(wait) {
                Ok(Job::Append(job)) => add_to_batch(&mut batch, job),
                Ok(Job::Together(jobs)) => batch.extend(jobs),
                Ok(Job::Other(work)) => others.push(work),
                Ok(Job::Leave(family, reply)) => leaves.push((family, reply)),
                Ok(Job::Remove(family, reply)) => removes.push((family, reply)),
                Err(RecvTimeoutError::Timeout | RecvTimeoutError::Disconnected) => break,
            }
            if batch.len() >= 1024 {
                break;
            }
        }

        refuse(&mut batch, &sessions, leaving);
        match save(&mut conn, &sessions, &mut batch) {
            Ok(changed) => {
                last_commit = Some(Instant::now());
                for (id, entry) in &changed {
                    sessions.insert(id.clone(), entry.clone());
                }
                let waits = changed.values().any(|one| one.session.waits_for_limit());
                let sleeps = changed.values().any(|one| one.session.snoozed.is_some());
                publish.send_modify(|state| state.extend(changed));
                if waits {
                    limited.notify_one();
                }
                if sleeps {
                    snoozed.notify_one();
                }
                for job in batch {
                    let answer = sessions
                        .get(&job.session)
                        .map(|entry| entry.session.last_seq)
                        .ok_or_else(|| "unknown session".to_owned());
                    let answer = if job.gone {
                        Err(GONE.to_owned())
                    } else {
                        answer
                    };
                    for reply in job.replies {
                        // The caller may have gone. The events are saved either way.
                        let _ = reply.send(answer.clone());
                    }
                }
            }
            // Nothing was committed and `sessions` is unchanged, so the numbers are free again.
            Err(error) => {
                log(format_args!("saving failed: {error:#}"));
                for reply in batch.into_iter().flat_map(|job| job.replies) {
                    let _ = reply.send(Err("saving failed".to_owned()));
                }
            }
        }
        for work in others {
            work(&conn);
        }
        for (family, reply) in leaves {
            let _ = reply.send(leave(&sessions, leaving, family));
        }
        for (family, reply) in removes {
            let _ = reply.send(remove(&mut conn, &mut sessions, publish, &family));
        }
    }
}

/// Marks the sessions that are about to be deleted. Only this thread knows their last state.
fn leave(sessions: &Sessions, leaving: &Leaving, family: Vec<String>) -> bool {
    let mut leaving = lock(leaving);
    // A side chat can have begun since somebody looked.
    let has_all = sessions.values().all(|entry| {
        let Session { id, asker, .. } = &entry.session;
        let of = asker.as_ref().filter(|_| entry.session.side);
        of.is_none_or(|of| !family.contains(of) || family.contains(id))
    });
    // Another request may delete them already.
    let may = has_all
        && clean::is_over(sessions, &family)
        && !family.iter().any(|id| leaving.contains(id));
    if may {
        leaving.extend(family);
    }
    may
}

/// Takes what is for a session that is being deleted out of the batch.
fn refuse(batch: &mut Vec<Append>, sessions: &Sessions, leaving: &Leaving) {
    let leaving = lock(leaving);
    // Nobody would ever delete a side chat that begins after its session has gone.
    let is_late = |new: &NewSession| {
        let asker = new.asker.as_ref().filter(|_| new.side);
        asker.is_some_and(|asker| leaving.contains(asker) || !sessions.contains_key(asker))
    };
    let goes = |job: &mut Append| {
        leaving.contains(&job.session) || job.work.create.as_ref().is_some_and(is_late)
    };
    for job in batch.extract_if(.., goes) {
        for reply in job.replies {
            let _ = reply.send(Err(LEAVING.to_owned()));
        }
    }
}

/// Everything of these sessions, in one transaction. What they used stays for the page Usage.
fn remove(
    conn: &mut Connection,
    sessions: &mut Sessions,
    publish: &watch::Sender<Sessions>,
    family: &[String],
) -> Result<bool> {
    // Here and not before, because only this thread knows the last state.
    if !clean::is_over(sessions, family) {
        return Ok(false);
    }
    let tx = conn.transaction()?;
    for id in family {
        let num = sessions[id].num;
        for table in [
            "events",
            "rows",
            "outputs",
            "live",
            "turns",
            "image_uses",
            "usage_costs",
        ] {
            tx.execute(&format!("DELETE FROM {table} WHERE session = ?1"), [num])?;
        }
        tx.execute("DELETE FROM sessions WHERE num = ?1", [num])?;
        tx.execute("DELETE FROM link_sessions WHERE session = ?1", [id])?;
        tx.execute("UPDATE copies SET session = NULL WHERE session = ?1", [id])?;
        tx.execute(
            "INSERT INTO gone_sessions VALUES (1, ?1)
             ON CONFLICT (one) DO UPDATE SET num = MAX(num, excluded.num)",
            [num],
        )?;
    }
    tx.commit()?;
    for id in family {
        sessions.remove(id);
    }
    publish.send_modify(|state| {
        for id in family {
            state.remove(id);
        }
    });
    Ok(true)
}

/// Brings an older database up to date.
fn add_new_columns(conn: &mut Connection) -> Result<()> {
    let tx = conn.transaction()?;
    for (table, name, kind) in NEW_COLUMNS {
        let known: bool = tx.query_row(
            "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)",
            [table, name],
            |row| row.get(0),
        )?;
        if !known {
            tx.execute_batch(&format!("ALTER TABLE {table} ADD COLUMN {name} {kind}"))?;
        }
    }
    tx.execute_batch(
        "UPDATE sessions SET status_at = updated_at WHERE status_at = 0;
         UPDATE sessions SET waiting = 'approval' WHERE status = 'needs_you' AND waiting IS NULL;",
    )?;
    Ok(tx.commit()?)
}

/// Adds a job, or joins its piece of text to the previous one of the same row.
fn add_to_batch(batch: &mut Vec<Append>, job: Append) {
    if job.join
        && job.work.has_only_events()
        && let [EventBody::TextDelta { row_id, text }] = job.work.bodies.as_slice()
        && let Some(before) = batch.iter_mut().rev().find(|j| j.session == job.session)
        && let Some(EventBody::TextDelta {
            row_id: same,
            text: start,
        }) = before.work.bodies.last_mut()
        && same == row_id
        && start.len() + text.len() <= MAX_JOINED
    {
        start.push_str(text);
        before.replies.extend(job.replies);
    } else {
        batch.push(job);
    }
}

/// Saves a batch in one transaction, and returns the sessions that changed.
fn save(conn: &mut Connection, sessions: &Sessions, batch: &mut [Append]) -> Result<Sessions> {
    let tx = conn.transaction()?;
    let mut changed = Sessions::new();
    let now = now_ms();
    for job in batch {
        if let Some(new) = &job.work.create {
            let entry = create_session(&tx, &job.session, new, sessions, &changed)?;
            changed.insert(job.session.clone(), entry);
        } else if !changed.contains_key(&job.session) {
            let Some(entry) = sessions.get(&job.session) else {
                continue;
            };
            changed.insert(job.session.clone(), entry.clone());
        }
        if let Some(entry) = changed.get_mut(&job.session) {
            if let Some(until) = job.work.while_waits {
                let limit = entry.session.limit.filter(|limit| limit.waits);
                job.gone = limit.and_then(|limit| limit.until) != Some(until);
                if job.gone {
                    continue;
                }
            }
            if job.work.only_open && entry.session.settled {
                job.gone = true;
                continue;
            }
            let before = Before::of(entry);
            if let Some(agent_session) = &job.work.agent_session {
                tx.prepare_cached("UPDATE live SET agent_session = ?2 WHERE session = ?1")?
                    .execute(params![entry.num, agent_session])?;
                usage::begin(&tx, entry.num)?;
            }
            if let Some((project_key, tool_server)) = &job.work.place {
                tx.prepare_cached(
                    "UPDATE live SET project_key = ?2, tool_server = ?3 WHERE session = ?1",
                )?
                .execute(params![entry.num, project_key, tool_server])?;
                entry.project_key.clone_from(project_key);
                entry.tool_server = Some(tool_server.clone());
            }
            if let Some(abilities) = job.work.abilities {
                save_abilities(&tx, entry, abilities)?;
            }
            for image in &job.work.images {
                save_image(&tx, image)?;
            }
            if job.work.turn_starts {
                turns::start(entry, now);
                tx.prepare_cached("UPDATE live SET stage = 0, cleans = 0 WHERE session = ?1")?
                    .execute([entry.num])?;
                // Somebody is there.
                if let Some(schedule) = &mut entry.session.schedule {
                    schedule.waits = false;
                }
            }
            if job.work.turn_starts || job.work.rests {
                tx.prepare_cached("UPDATE live SET cut = 0 WHERE session = ?1")?
                    .execute([entry.num])?;
            }
            if let Some(tries) = job.work.tries {
                let sql = "UPDATE live SET tries = ?2, tried_at = ?3 WHERE session = ?1";
                tx.prepare_cached(sql)?
                    .execute(params![entry.num, tries, now])?;
            }
            // Only the user begins the other count again.
            if job.work.tries == Some(0) || job.work.waits_for_limit == Some(true) {
                tx.prepare_cached("UPDATE live SET alone = 0 WHERE session = ?1")?
                    .execute([entry.num])?;
            } else if job.work.goes_on_alone {
                tx.prepare_cached("UPDATE live SET alone = alone + 1 WHERE session = ?1")?
                    .execute([entry.num])?;
            }
            if let Some(process) = &job.work.process {
                tx.prepare_cached("UPDATE live SET process = ?2 WHERE session = ?1")?
                    .execute(params![entry.num, process])?;
            }
            if job.work.cleaned {
                tx.prepare_cached("UPDATE live SET cleans = 0 WHERE session = ?1")?
                    .execute([entry.num])?;
            }
            if let Some(prepared) = &job.work.prepared {
                tx.prepare_cached("UPDATE live SET prepare = ?2 WHERE session = ?1")?
                    .execute(params![entry.num, prepared])?;
            }
            if let Some(back) = &job.work.back {
                let back = back.as_ref().map(serde_json::to_string).transpose()?;
                tx.prepare_cached("UPDATE live SET back = ?2 WHERE session = ?1")?
                    .execute(params![entry.num, back])?;
            }
            if let Some(commit) = &job.work.returning {
                tx.prepare_cached("UPDATE live SET going_back = ?2 WHERE session = ?1")?
                    .execute(params![entry.num, commit])?;
            }
            if let Some(stage) = job.work.stage {
                tx.prepare_cached("UPDATE live SET stage = ?2 WHERE session = ?1")?
                    .execute(params![entry.num, stage as i64])?;
            }
            for (row_id, text) in &job.work.outputs {
                save_output(&tx, entry.num, row_id, text)?;
            }
            let needed = entry.session.status == Status::NeedsYou;
            // Small steps are over when another row follows, or when the last one of them ends.
            let mut steps = Vec::new();
            for body in &job.work.bodies {
                let before = entry.session.row_count;
                apply(&tx, entry, now, body.clone())?;
                if let EventBody::ToolEnd { row_id, .. } = body {
                    steps.extend(index_of(&tx, entry.num, row_id)?);
                } else if entry.session.row_count > before && before > 0 {
                    steps.push(before - 1);
                }
            }
            if !steps.is_empty() && !job.work.turn_ends {
                steps.sort_unstable();
                turns::note_small(&tx, entry, &steps)?;
            }
            if job.work.turn_starts || job.work.turn_ends {
                turns::save(&tx, entry, job.work.turn_ends.then_some(now))?;
            }
            if job.work.noted.is_some() || job.work.after.is_some() {
                let (noted, after) = (job.work.noted.as_ref(), job.work.after.as_ref());
                turns::note_way_back(&tx, entry, noted, after)?;
            }
            if let Some(used) = &job.work.used {
                usage::note(&tx, entry, used, now)?;
            }
            if let Some(queue) = &job.work.queue {
                tx.prepare_cached("UPDATE live SET queue = ?2 WHERE session = ?1")?
                    .execute(params![entry.num, serde_json::to_string(&**queue)?])?;
                entry.queue = Arc::clone(queue);
            }
            let can_settle = entry.queue.messages.is_empty();
            let session = &mut entry.session;
            // Somebody answered what its run had asked.
            if let Some(schedule) = &mut session.schedule
                && schedule.event
                && needed
                && session.status != Status::NeedsYou
            {
                schedule.waits = false;
            }
            if session.status == Status::NeedsYou && job.work.waiting.is_some() {
                session.waiting = job.work.waiting;
            }
            if let Some(settled) = job.work.settled
                && session.status == Status::Done
                && (can_settle || !settled)
            {
                if settled && !session.settled && job.work.cleans_up {
                    tx.prepare_cached("UPDATE live SET cleans = 1 WHERE session = ?1")?
                        .execute([entry.num])?;
                }
                session.settled = settled;
                if let Some(schedule) = session.schedule.as_mut().filter(|_| settled) {
                    schedule.waits = false;
                }
            }
            if let Some(reached) = job.work.reached {
                entry.session.limit = can_go_on(&tx, entry, now, now)?
                    .map(|cut| reach(&tx, entry.num, reached, cut.tries, now))
                    .transpose()?;
            }
            if let Some(limit) = &mut entry.session.limit {
                if let Some(waits) = job.work.waits_for_limit {
                    limit.waits = waits && limit.until.is_some();
                    limit.chosen = limit.waits;
                }
                limit.until = job.work.later.or(limit.until);
            }
            if entry.session.settled {
                entry.session.limit = None;
            }
            if let Some(look) = &job.work.look {
                save_look(&tx, entry, look)?;
                turns::note_changes(&tx, entry, now)?;
            }
            entry.session.guarded |= job.work.guard;
            if job.work.ask_again {
                entry.session.begun.permission = Permission::Ask;
            }
            if let (Some(waits), Some(schedule)) = (job.work.run_over, &mut entry.session.schedule)
            {
                (schedule.over, schedule.waits) = (true, waits);
                schedule.commands.clear();
                entry.session.begun.permission = Permission::Ask;
            }
            if job.work.heard
                && let Some(schedule) = entry.session.schedule.as_mut().filter(|one| one.over)
            {
                schedule.heard = true;
            }
            if let Some(heard) = job.work.side_heard {
                entry.side_heard = heard;
            }
            if let Some(item) = &job.work.item {
                let items = &mut entry.session.items;
                items.retain(|other| other != item);
                items.push(item.clone());
                // The oldest one goes.
                let many = items.len().saturating_sub(MAX_ITEMS);
                items.drain(..many);
            }
            if let Some(title) = &job.work.title {
                let sql = "SELECT own_title FROM live WHERE session = ?1";
                let is_own = tx
                    .prepare_cached(sql)?
                    .query_row([entry.num], |row| row.get(0));
                if is_own.optional()? == Some(true) {
                    entry.session.title.clone_from(title);
                }
            }
            if let Some(exposed) = &job.work.exposed {
                entry.session.exposed.clone_from(exposed);
            }
            if let Some(options) = &job.work.options {
                save_options(&tx, entry, options)?;
            }
            if let Some(commands) = &job.work.commands {
                tx.prepare_cached("UPDATE live SET commands = ?2 WHERE session = ?1")?
                    .execute(params![entry.num, serde_json::to_string(commands)?])?;
                entry.commands_rev += 1;
            }
            let needs = before.needs(entry, &job.work);
            snooze(entry, &job.work, &before, needs, now);
            let asker = entry.session.asker.clone().filter(|_| needs);
            wake_askers(asker, sessions, &mut changed);
        }
    }
    for entry in changed.values() {
        save_session(&tx, entry)?;
    }
    tx.commit()?;
    Ok(changed)
}

/// What a session waits for after a limit. The count of tries is settled now, because the time
/// until the limit ends is no time in which the agent worked.
fn reach(conn: &Connection, num: i64, reached: Reached, tries: u32, now: i64) -> Result<Limit> {
    let tries = reached.tries.unwrap_or(tries);
    let alone: u32 = conn
        .prepare_cached("UPDATE live SET tries = ?2 WHERE session = ?1 RETURNING alone")?
        .query_row(params![num, tries], |row| row.get(0))?;
    let until = reached.until.filter(|until| *until > now);
    let is_near = until.is_some_and(|until| until - now < LONGEST_WAIT);
    Ok(Limit {
        until,
        waits: reached.waits && is_near && tries < MOST_TRIES && alone < MOST_ALONE,
        chosen: false,
        since: now,
    })
}

/// What a session was before a piece of work, to know what is new in it.
struct Before {
    status: Status,
    waiting: Option<Waiting>,
    left: bool,
    /// So many messages of the user wait.
    written: usize,
}

impl Before {
    fn of(entry: &Entry) -> Self {
        let Session {
            status,
            waiting,
            schedule,
            ..
        } = &entry.session;
        let written = entry.queue.messages.iter();
        Self {
            status: *status,
            waiting: *waiting,
            left: schedule.as_ref().is_some_and(|schedule| schedule.waits),
            written: written.filter(|one| one.from.is_none()).count(),
        }
    }

    /// The session needs the user for something new.
    fn needs(&self, entry: &Entry, work: &Work) -> bool {
        let now = Self::of(entry);
        let asks = |body: &EventBody| {
            matches!(
                body,
                EventBody::Ask { .. }
                    | EventBody::Question { .. }
                    | EventBody::Secret { .. }
                    | EventBody::Proposal { .. }
                    | EventBody::Command {
                        state: CommandState::Waiting,
                        ..
                    }
            )
        };
        let is_new = self.status != Status::NeedsYou || self.waiting != now.waiting;
        now.status == Status::NeedsYou && (is_new || work.bodies.iter().any(asks))
            || now.left && !self.left
    }
}

/// Puts a session away, or brings it back. `docs/sessions.md` says what does.
fn snooze(entry: &mut Entry, work: &Work, before: &Before, needs: bool, now: i64) {
    if let Some(until) = work.snooze {
        let until = until.filter(|until| *until > now && entry.session.can_sleep());
        entry.session.snoozed = until.map(|until| Snoozed { until, since: now });
    }
    let Some(snoozed) = entry.session.snoozed else {
        return;
    };
    let waits = entry.session.waits_for_limit();
    let wakes = |body: &EventBody| match body {
        EventBody::User { from, .. } => from.is_none(),
        EventBody::Notice { level, .. } => *level == Level::Error && !waits,
        _ => false,
    };
    let is_back = needs
        || work.wakes && snoozed.until <= now
        || work.bodies.iter().any(wakes)
        || Before::of(entry).written > before.written;
    if needs {
        // The list and the notifications say since when.
        entry.session.status_at = now;
    }
    if is_back || !entry.session.can_sleep() {
        entry.session.snoozed = None;
    }
}

/// An agent needs the user that works for these, and for those that they work for.
fn wake_askers(mut asker: Option<String>, sessions: &Sessions, changed: &mut Sessions) {
    while let Some(id) = asker.take() {
        let Some(entry) = changed.get(&id).or_else(|| sessions.get(&id)) else {
            return;
        };
        asker = entry.session.asker.clone();
        if entry.session.snoozed.is_some() {
            let mut entry = entry.clone();
            entry.session.snoozed = None;
            changed.insert(id, entry);
        }
    }
}

fn create_session(
    conn: &Connection,
    id: &str,
    new: &NewSession,
    sessions: &Sessions,
    changed: &Sessions,
) -> Result<Entry> {
    let used = sessions.values().chain(changed.values()).map(|e| e.num);
    let gone = conn
        .prepare_cached("SELECT num FROM gone_sessions")?
        .query_row([], |row| row.get(0))
        .optional()?;
    let num = used.max().max(gone).unwrap_or(0) + 1;
    conn.execute(
        "INSERT INTO live (session, folder, base, chosen, project_key, tool_server, own_title, prepare)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8)",
        params![
            num,
            new.folder,
            new.base,
            serde_json::to_string(&new.chosen)?,
            new.project_key,
            new.tool_server,
            new.own_title,
            new.prepare.then_some(""),
        ],
    )?;
    if let Some(copy) = &new.copy {
        save_copy(conn, copy, &new.project, id)?;
    }
    let abilities = read_abilities(conn, &new.agent)?;
    let mut entry = Entry::new(
        num,
        Session {
            id: id.to_owned(),
            title: new.title.clone(),
            project: new.project.clone(),
            agent: new.agent.clone(),
            // Nothing starts by itself when it is for somebody else.
            status: match new.link {
                Some(_) => Status::Done,
                None => Status::Running,
            },
            last_seq: 0,
            row_count: 0,
            updated_at: 0,
            live: true,
            status_at: now_ms(),
            waiting: None,
            settled: false,
            folder: Some(new.folder.clone()),
            branch: new.branch.clone(),
            worktree: new.worktree,
            changes: None,
            exposed: None,
            model: new.model.clone(),
            steers: abilities.is_some_and(|abilities| abilities.steers),
            sees_images: abilities.map(|abilities| abilities.sees_images),
            guarded: false,
            items: Vec::new(),
            link: new.link.clone(),
            asker: new.asker.clone(),
            side: new.side,
            limit: None,
            snoozed: None,
            several: new.several.clone(),
            schedule: new.schedule.clone(),
            begun: new.begun.clone(),
        },
    );
    entry.project_key.clone_from(&new.project_key);
    entry.tool_server = Some(new.tool_server.clone());
    Ok(entry)
}

fn save_abilities(conn: &Connection, entry: &mut Entry, new: Abilities) -> Result<()> {
    entry.session.steers = new.steers;
    entry.session.sees_images = Some(new.sees_images);
    conn.prepare_cached(
        "INSERT OR REPLACE INTO abilities (agent, steers, sees_images, continues)
         VALUES (?1, ?2, ?3, ?4)",
    )?
    .execute(params![
        entry.session.agent,
        new.steers,
        new.sees_images,
        new.continues
    ])?;
    Ok(())
}

/// Nothing before the first start of this agent.
pub fn read_abilities(conn: &Connection, agent: &str) -> Result<Option<Abilities>> {
    Ok(conn
        .prepare_cached("SELECT steers, sees_images, continues FROM abilities WHERE agent = ?1")?
        .query_row([agent], |row| {
            Ok(Abilities {
                steers: row.get(0)?,
                sees_images: row.get(1)?,
                continues: row.get(2)?,
            })
        })
        .optional()?)
}

pub fn read_all_abilities(conn: &Connection) -> Result<HashMap<String, Abilities>> {
    let mut statement =
        conn.prepare("SELECT agent, steers, sees_images, continues FROM abilities")?;
    let abilities = statement.query_map([], |row| {
        let abilities = Abilities {
            steers: row.get(1)?,
            sees_images: row.get(2)?,
            continues: row.get(3)?,
        };
        Ok((row.get(0)?, abilities))
    })?;
    Ok(abilities.collect::<rusqlite::Result<_>>()?)
}

/// Notes that the server has this image file.
pub fn save_image(conn: &Connection, image: &Image) -> Result<()> {
    conn.prepare_cached("INSERT OR REPLACE INTO images (id, json, added_at) VALUES (?1, ?2, ?3)")?
        .execute(params![image.id, serde_json::to_string(image)?, now_ms()])?;
    Ok(())
}

/// When a session showed pages since then, without those that are not in the chat any more.
pub fn read_page_times(conn: &Connection, session: i64, since: i64) -> Result<Vec<i64>> {
    let mut statement = conn.prepare(
        "SELECT ts FROM rows WHERE session = ?1 AND ts > ?2 AND body ->> 'type' = 'page'
         ORDER BY idx",
    )?;
    let times = statement.query_map([session, since], |row| row.get(0))?;
    Ok(times.collect::<rusqlite::Result<_>>()?)
}

pub fn read_image(conn: &Connection, id: &str) -> Result<Option<Image>> {
    let json: Option<String> = conn
        .prepare_cached("SELECT json FROM images WHERE id = ?1")?
        .query_row([id], |row| row.get(0))
        .optional()?;
    Ok(json.map(|json| serde_json::from_str(&json)).transpose()?)
}

pub fn save_copy(conn: &Connection, path: &str, project: &str, session: &str) -> Result<()> {
    conn.prepare_cached(
        "INSERT OR REPLACE INTO copies (path, project, session, is_foreign)
         VALUES (?1, ?2, ?3, ?4)",
    )?
    .execute(params![
        path,
        project,
        session,
        git::is_foreign(Path::new(path))
    ])?;
    // It is whole, and somebody uses it.
    conn.prepare_cached("DELETE FROM half_copies WHERE path = ?1")?
        .execute([path])?;
    Ok(())
}

fn save_look(conn: &Connection, entry: &mut Entry, look: &Look) -> Result<()> {
    entry.session.branch.clone_from(&look.branch);
    entry.session.changes = look.changes;
    // Without Git, the last number stays, so that it still grows when Git is back.
    conn.prepare_cached(
        "UPDATE live SET base = ?2, digest = ?3, rev = coalesce(?4, rev) WHERE session = ?1",
    )?
    .execute(params![
        entry.num,
        look.base,
        look.digest,
        look.changes.map(|changes| changes.rev)
    ])?;
    Ok(())
}

fn save_options(conn: &Connection, entry: &mut Entry, new: &Options) -> Result<()> {
    let offers = serde_json::to_string(&new.offers)?;
    conn.prepare_cached("UPDATE live SET offers = ?2, chosen = ?3 WHERE session = ?1")?
        .execute(params![
            entry.num,
            offers,
            serde_json::to_string(&new.chosen)?
        ])?;
    if new.for_new_sessions {
        conn.prepare_cached("INSERT OR REPLACE INTO offers (agent, json) VALUES (?1, ?2)")?
            .execute(params![entry.session.agent, offers])?;
    }
    let shown = options::with_choices(new.offers.clone(), &new.chosen);
    entry.session.model = options::model_name(&shown);
    entry.options_rev += 1;
    Ok(())
}

/// What the end of the last server left behind.
struct Ended {
    /// Commands and helpers that may still run on other servers: the machine, and the row.
    lost: Vec<(String, String)>,
    /// The turns that can go on.
    cut: Vec<Cut>,
    left: Vec<String>,
}

/// What a file is known by, also after the computer started again. A copy is another one.
fn name_of(file: &Path) -> Result<String> {
    let about = std::fs::metadata(file)?;
    let made = about.created().ok();
    let made = made.and_then(|made| made.duration_since(std::time::UNIX_EPOCH).ok());
    Ok(format!(
        "{} {}",
        std::os::unix::fs::MetadataExt::ino(&about),
        made.map_or(0, |made| made.as_millis())
    ))
}

/// When the last server ended by itself, or nothing when this is a copy of its data. From now on,
/// this is the file.
fn last_end(conn: &Connection, path: &Path) -> Result<Option<i64>> {
    let name = name_of(path)?;
    let last: Option<(String, i64)> = conn
        .query_row("SELECT file, ended_at FROM last_server", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .optional()?;
    conn.execute(
        "INSERT INTO last_server (id, file) VALUES (1, ?1)
         ON CONFLICT (id) DO UPDATE SET file = excluded.file",
        [&name],
    )?;
    // It is from before ADE noted this.
    let Some((file, ended_at)) = last else {
        return Ok(Some(0));
    };
    Ok((file == name).then_some(ended_at))
}

/// Notes that the server ends by itself now.
pub fn note_end(conn: &Connection) -> Result<()> {
    conn.execute("UPDATE last_server SET ended_at = ?1", [now_ms()])?;
    Ok(())
}

/// Ends the turns that a previous server left open, and everything that waits for the user. Made-up
/// sessions are left alone.
fn end_interrupted(conn: &mut Connection, sessions: &mut Sessions, path: &Path) -> Result<Ended> {
    let mut lost = Vec::new();
    let mut cut = Vec::new();
    let tx = conn.transaction()?;
    let last_end = last_end(&tx, path)?;
    // A server that could not start left these.
    let before: HashMap<i64, i64> = tx
        .prepare("SELECT session, cut FROM live WHERE cut != 0")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let working = |entry: &&mut Entry| {
        let open = entry.session.status != Status::Done;
        entry.session.live && (open || before.contains_key(&entry.num))
    };
    // The sessions of the first one wait already, and their work must not be done twice.
    if last_end.is_none() {
        for entry in sessions.values_mut() {
            if let Some(limit) = &mut entry.session.limit
                && limit.waits
            {
                limit.waits = false;
                save_session(&tx, entry)?;
            }
        }
    }
    for entry in sessions.values_mut().filter(working) {
        let open: Vec<(String, String, Option<String>)> = tx
            .prepare(
                "SELECT id, CASE WHEN body ->> 'compaction' IS NOT NULL THEN 'compaction'
                      WHEN body ->> 'thought' THEN 'thought' ELSE body ->> 'type' END,
                    body ->> '$.server.machine' FROM rows WHERE session = ?1
                   AND (body ->> 'done' = 0
                        OR body ->> 'state' IN ('running', 'open', 'waiting'))
                 ORDER BY idx",
            )?
            .query_map([entry.num], |row| {
                Ok((row.get(0)?, row.get(1)?, row.get(2)?))
            })?
            .collect::<rusqlite::Result<_>>()?;
        let far = open.iter();
        lost.extend(far.filter_map(|(row_id, _, far)| Some((far.clone()?, row_id.clone()))));
        let mut bodies: Vec<EventBody> = open
            .into_iter()
            .map(|(row_id, kind, _)| match kind.as_str() {
                "text" => EventBody::TextEnd { row_id },
                "ask" => EventBody::AskEnd {
                    row_id,
                    answer: None,
                },
                "question" => EventBody::QuestionEnd {
                    row_id,
                    result: Reply::Cancelled,
                    content: None,
                },
                "secret" => EventBody::SecretEnd {
                    row_id,
                    state: SecretState::Cancelled,
                    saved_for: None,
                },
                "proposal" => EventBody::ProposalEnd {
                    row_id,
                    state: ProposalState::Cancelled,
                    url: None,
                },
                "command" => EventBody::CommandEnd {
                    row_id,
                    state: CommandState::Cancelled,
                    exit_code: None,
                    ms: None,
                    hidden: 0,
                    problem: None,
                },
                kind => EventBody::ToolEnd {
                    row_id,
                    ok: kind == "thought",
                    compaction: (kind == "compaction").then(|| Compaction {
                        stopped: true,
                        ..Compaction::default()
                    }),
                    result: if kind == "thought" { "" } else { "failed" }.to_owned(),
                    exit_code: None,
                    ms: None,
                    preview: String::new(),
                    output_bytes: 0,
                    images: Vec::new(),
                },
            })
            .collect();
        let at = before.get(&entry.num).copied();
        let worked = at.is_some() || has_work(&tx, entry)?;
        let at = at.unwrap_or(entry.session.updated_at);
        let can_go_on = match last_end {
            Some(end) if worked => can_go_on(&tx, entry, at, end.max(at))?,
            _ => None,
        };
        tx.prepare_cached("UPDATE live SET cut = ?2 WHERE session = ?1")?
            .execute(params![entry.num, can_go_on.as_ref().map_or(0, |_| at)])?;
        if let Some(one) = can_go_on {
            // Whether it does is for the one who knows the rules, and who says so if it doesn't.
            cut.push((at, one));
        } else if worked && entry.session.link.is_none() {
            bodies.push(EventBody::Notice {
                row_id: row_id("notice"),
                level: Level::Error,
                text: if last_end.is_some() { STOPPED } else { COPIED }.to_owned(),
                action: None,
            });
        }
        if entry.session.status != Status::Done {
            bodies.push(EventBody::Status {
                status: Status::Done,
            });
        }
        for body in bodies {
            apply(&tx, entry, now_ms(), body)?;
        }
        turns::save(&tx, entry, Some(now_ms()))?;
        save_session(&tx, entry)?;
    }
    say_half_returned(&tx, sessions, last_end.is_none())?;
    // The agents in a copy belong to the server of the first one.
    let left = if last_end.is_none() {
        tx.execute("UPDATE live SET process = NULL, cleans = 0", [])?;
        // The first one looks at these requests.
        tx.execute(
            "UPDATE code_watches SET json = json_set(json, '$.watch.ended', 'copied')
              WHERE json ->> '$.watch.ended' IS NULL",
            [],
        )?;
        Vec::new()
    } else {
        tx.prepare("SELECT process FROM live WHERE process IS NOT NULL")?
            .query_map([], |row| row.get(0))?
            .collect::<rusqlite::Result<_>>()?
    };
    tx.commit()?;
    cut.sort_by_key(|(at, _)| std::cmp::Reverse(*at));
    let cut = cut.into_iter().map(|(_, one)| one).collect();
    Ok(Ended { lost, cut, left })
}

/// The server ended while it put files back, so some can be as they were and others not.
fn say_half_returned(conn: &Connection, sessions: &mut Sessions, is_copy: bool) -> Result<()> {
    let half: HashMap<i64, String> = conn
        .prepare("SELECT session, going_back FROM live WHERE going_back IS NOT NULL")?
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    if half.is_empty() {
        return Ok(());
    }
    conn.execute("UPDATE live SET going_back = NULL", [])?;
    // The files belong to the server of the first one.
    for entry in sessions.values_mut().filter(|_| !is_copy) {
        let Some(commit) = half.get(&entry.num) else {
            continue;
        };
        let body = EventBody::Notice {
            row_id: row_id("notice"),
            level: Level::Error,
            text: crate::back::half_done(commit),
            action: None,
        };
        apply(conn, entry, now_ms(), body)?;
        save_session(conn, entry)?;
    }
    Ok(())
}

/// Whether the end of the server cuts off something that the agent of this session does, or waits
/// for. A secret or a command can stay open after the turn. Then the agent loses no work.
pub fn has_work(conn: &Connection, entry: &Entry) -> Result<bool> {
    let turn = entry.turn.as_ref();
    if turn.is_none_or(|last| last.turn.end.is_none()) {
        return Ok(true);
    }
    // ADE would have told it what the helper said.
    Ok(conn
        .prepare_cached(
            "SELECT EXISTS (SELECT 1 FROM rows WHERE session = ?1 AND body ->> 'type' = 'command'
               AND body ->> 'state' = 'running' AND body ->> 'helper' IS NOT NULL)",
        )?
        .query_row([entry.num], |row| row.get(0))?)
}

/// What is needed to go on with the turn of this session, unless it should rest. `last` is when the
/// last thing happened in it, and `end` when the server ended.
pub fn can_go_on(conn: &Connection, entry: &Entry, last: i64, end: i64) -> Result<Option<Cut>> {
    let session = &entry.session;
    // Somebody else asked for these, and is gone or asks again.
    let is_for_others = session.link.is_some() || session.asker.is_some() || session.side;
    if is_for_others || session.alone().is_some() || now_ms() - last > TOO_OLD {
        return Ok(None);
    }
    let (stage, tries, tried_at, has_begun): (i64, u32, i64, bool) = conn.query_row(
        "SELECT stage, tries, tried_at, agent_session IS NOT NULL FROM live WHERE session = ?1",
        [entry.num],
        |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?, row.get(3)?)),
    )?;
    let continues = read_abilities(conn, &session.agent)?.is_some_and(|can| can.continues);
    if stage == Stage::Stopped as i64 || (has_begun && !continues) {
        return Ok(None);
    }
    Ok(Some(Cut {
        session: session.id.clone(),
        // Before it has shown anything, an agent may have nothing that it could go on with.
        got: match stage {
            _ if !has_begun => Got::No,
            stage if stage == Stage::Given as i64 => Got::Yes,
            stage if stage == Stage::Sends as i64 => Got::Maybe,
            _ => Got::No,
        },
        tries: if end - tried_at < SOON { tries } else { 0 },
    }))
}

/// Saves one event, and updates its row and `entry`. The caller saves `entry` and commits.
pub fn apply(conn: &Connection, entry: &mut Entry, ts: i64, mut body: EventBody) -> Result<()> {
    let num = entry.num;
    let session = &mut entry.session;
    let seq = session.last_seq + 1;
    let ts = ts.max(session.updated_at);

    match &mut body {
        EventBody::User {
            row_id,
            text,
            images,
            files,
            named,
            comments,
            from,
            outside,
        } => {
            let row = RowBody::User {
                text: text.clone(),
                images: images.clone(),
                files: files.clone(),
                named: named.clone(),
                comments: comments.clone(),
                from: *from,
                outside: outside.clone(),
            };
            session.settled = false;
            session.limit = None;
            save_uses(conn, num, session.row_count, images)?;
            insert_row(conn, num, session, row_id, seq, ts, &row)?;
        }
        EventBody::Image {
            row_id,
            index,
            image,
        } => {
            let known = index_of(conn, num, row_id)?;
            *index = known.unwrap_or(session.row_count);
            save_uses(conn, num, *index, std::slice::from_ref(image))?;
            if known.is_some() {
                let mut row = read_body(conn, num, row_id)?;
                let RowBody::Images { images } = &mut row else {
                    bail!("an image in a row that has no images");
                };
                images.push(image.clone());
                finish_row(conn, num, row_id, seq, &row)?;
            } else {
                let images = vec![image.clone()];
                let row = RowBody::Images { images };
                insert_row(conn, num, session, row_id, seq, ts, &row)?;
            }
        }
        EventBody::Plan {
            row_id,
            index,
            entries,
        } => {
            let known = index_of(conn, num, row_id)?;
            *index = known.unwrap_or(session.row_count);
            let row = RowBody::Plan {
                entries: entries.clone(),
            };
            if known.is_some() {
                finish_row(conn, num, row_id, seq, &row)?;
            } else {
                insert_row(conn, num, session, row_id, seq, ts, &row)?;
                turns::set_plan(conn, num, &mut entry.turn, row_id)?;
            }
        }
        EventBody::TextStart { row_id } => {
            let row = RowBody::Text {
                text: String::new(),
                done: false,
            };
            insert_row(conn, num, session, row_id, seq, ts, &row)?;
        }
        EventBody::TextDelta { row_id, .. } => {
            let changed = conn
                .prepare_cached("UPDATE rows SET last_seq = ?3 WHERE session = ?1 AND id = ?2")?
                .execute(params![num, &*row_id, seq])?;
            if changed != 1 {
                bail!("text for an unknown row");
            }
        }
        EventBody::TextEnd { row_id } => {
            let first: i64 = conn
                .prepare_cached("SELECT first_seq FROM rows WHERE session = ?1 AND id = ?2")?
                .query_row(params![num, &*row_id], |row| row.get(0))?;
            let row = RowBody::Text {
                text: join_text(conn, num, row_id, first, seq)?,
                done: true,
            };
            finish_row(conn, num, row_id, seq, &row)?;
        }
        EventBody::ToolStart {
            row_id,
            verb,
            target,
            app,
            compaction,
            thought,
        } => {
            let row = RowBody::Tool {
                thought: *thought,
                compaction: *compaction,
                verb: verb.clone(),
                target: target.clone(),
                app: app.clone(),
                state: ToolState::Running,
                result: String::new(),
                exit_code: None,
                ms: None,
                preview: String::new(),
                output_bytes: 0,
                images: Vec::new(),
            };
            insert_row(conn, num, session, row_id, seq, ts, &row)?;
        }
        EventBody::ToolEnd {
            row_id,
            ok,
            result,
            exit_code,
            ms,
            preview,
            output_bytes,
            images,
            compaction,
        } => {
            if !images.is_empty()
                && let Some(index) = index_of(conn, num, row_id)?
            {
                save_uses(conn, num, index, images)?;
            }
            let RowBody::Tool {
                verb,
                target,
                app,
                thought,
                ..
            } = read_body(conn, num, row_id)?
            else {
                bail!("a tool ended in a row that is not a tool");
            };
            let row = RowBody::Tool {
                verb,
                target,
                app,
                thought,
                compaction: *compaction,
                state: if *ok {
                    ToolState::Ok
                } else {
                    ToolState::Failed
                },
                result: result.clone(),
                exit_code: *exit_code,
                ms: *ms,
                preview: preview.clone(),
                output_bytes: *output_bytes,
                images: images.clone(),
            };
            finish_row(conn, num, row_id, seq, &row)?;
        }
        EventBody::ToolUpdate {
            row_id,
            verb,
            target,
            app,
        } => {
            let mut row = read_body(conn, num, row_id)?;
            let RowBody::Tool {
                verb: old_verb,
                target: old_target,
                app: old_app,
                ..
            } = &mut row
            else {
                bail!("a tool changed in a row that is not a tool");
            };
            old_verb.clone_from(verb);
            old_target.clone_from(target);
            old_app.clone_from(app);
            finish_row(conn, num, row_id, seq, &row)?;
        }
        EventBody::Ask {
            row_id,
            title,
            detail,
            detail_bytes,
            options,
            tool,
        } => {
            let row = RowBody::Ask {
                title: title.clone(),
                detail: detail.clone(),
                detail_bytes: *detail_bytes,
                options: options.clone(),
                state: AskState::Open,
                answer: None,
                tool: tool.clone(),
            };
            insert_row(conn, num, session, row_id, seq, ts, &row)?;
        }
        EventBody::AskEnd { row_id, answer } => {
            let mut row = read_body(conn, num, row_id)?;
            let RowBody::Ask {
                state,
                answer: chosen,
                ..
            } = &mut row
            else {
                bail!("an answer in a row that is not an approval");
            };
            *state = match answer {
                Some(_) => AskState::Answered,
                None => AskState::Cancelled,
            };
            chosen.clone_from(answer);
            finish_row(conn, num, row_id, seq, &row)?;
        }
        EventBody::Notice {
            row_id,
            level,
            text,
            action,
        } => {
            let row = RowBody::Notice {
                level: *level,
                text: text.clone(),
                action: *action,
            };
            insert_row(conn, num, session, row_id, seq, ts, &row)?;
        }
        EventBody::Question {
            row_id,
            message,
            fields,
        } => {
            let row = RowBody::Question {
                message: message.clone(),
                fields: fields.clone(),
                state: QuestionState::Open,
                content: None,
            };
            insert_row(conn, num, session, row_id, seq, ts, &row)?;
        }
        EventBody::QuestionEnd {
            row_id,
            result,
            content,
        } => {
            let mut row = read_body(conn, num, row_id)?;
            let RowBody::Question {
                state,
                content: saved,
                ..
            } = &mut row
            else {
                bail!("a reply in a row that is not a question");
            };
            *state = (*result).into();
            saved.clone_from(content);
            finish_row(conn, num, row_id, seq, &row)?;
        }
        EventBody::Secret {
            row_id,
            name,
            reason,
            used_for,
            environment,
            project,
        } => {
            let row = RowBody::Secret {
                name: name.clone(),
                reason: reason.clone(),
                used_for: used_for.clone(),
                environment: *environment,
                project: project.clone(),
                state: SecretState::Waiting,
                saved_for: None,
            };
            insert_row(conn, num, session, row_id, seq, ts, &row)?;
        }
        EventBody::SecretEnd {
            row_id,
            state: new,
            saved_for: place,
        } => {
            let mut row = read_body(conn, num, row_id)?;
            let RowBody::Secret {
                state, saved_for, ..
            } = &mut row
            else {
                bail!("a secret ended in a row that is not a secret");
            };
            (*state, *saved_for) = (*new, *place);
            finish_row(conn, num, row_id, seq, &row)?;
        }
        EventBody::Command {
            row_id,
            command,
            names,
            environment,
            folder,
            state,
            cautions,
            place,
        } => {
            let row = RowBody::Command {
                command: command.clone(),
                names: names.clone(),
                environment: *environment,
                folder: folder.clone(),
                state: *state,
                exit_code: None,
                ms: None,
                hidden: 0,
                cautions: cautions.clone(),
                place: place.clone(),
                problem: None,
            };
            insert_row(conn, num, session, row_id, seq, ts, &row)?;
        }
        EventBody::Proposal {
            row_id,
            what,
            title,
            text,
            to,
            comment_id,
            item,
        } => {
            let row = RowBody::Proposal {
                what: *what,
                title: title.clone(),
                text: text.clone(),
                to: to.clone(),
                comment_id: comment_id.clone(),
                item: item.clone(),
                state: ProposalState::Waiting,
                url: None,
            };
            insert_row(conn, num, session, row_id, seq, ts, &row)?;
        }
        EventBody::Page {
            row_id,
            title,
            height,
        } => {
            let row = RowBody::Page {
                title: title.clone(),
                height: *height,
            };
            insert_row(conn, num, session, row_id, seq, ts, &row)?;
        }
        EventBody::ProposalEnd {
            row_id,
            state: new,
            url: place,
        } => {
            let mut row = read_body(conn, num, row_id)?;
            let RowBody::Proposal { state, url, .. } = &mut row else {
                bail!("a proposal ended in a row that is not one");
            };
            (*state, *url) = (*new, place.clone());
            finish_row(conn, num, row_id, seq, &row)?;
        }
        EventBody::CommandStart { row_id } => {
            let mut row = read_body(conn, num, row_id)?;
            let RowBody::Command { state, .. } = &mut row else {
                bail!("a command started in a row that is not a command");
            };
            *state = CommandState::Running;
            finish_row(conn, num, row_id, seq, &row)?;
        }
        EventBody::CommandAway {
            row_id,
            stage: new,
            session: far,
            code: sent,
        } => {
            let mut row = read_body(conn, num, row_id)?;
            let RowBody::Command { place, .. } = &mut row else {
                bail!("a command went on in a row that is not a command");
            };
            if let Some(server) = &mut place.server {
                server.stage = *new;
                server.session = far.clone().or(server.session.take());
            }
            if let Some(sent) = sent {
                place.code = Some(SentCode::clone(sent));
            }
            finish_row(conn, num, row_id, seq, &row)?;
        }
        // The user went back to before it, just now.
        EventBody::Helper { row_id, .. } if index_of(conn, num, row_id)?.is_none() => return Ok(()),
        EventBody::Helper { row_id, helper } => {
            let mut row = read_body(conn, num, row_id)?;
            let RowBody::Command { place, .. } = &mut row else {
                bail!("news of a helper in a row that is not one");
            };
            place.helper = Some(Helper::clone(helper));
            finish_row(conn, num, row_id, seq, &row)?;
        }
        EventBody::CommandEnd {
            row_id,
            state: new,
            exit_code: code,
            ms: time,
            hidden: count,
            problem: why,
        } => {
            let mut row = read_body(conn, num, row_id)?;
            let RowBody::Command {
                state,
                exit_code,
                ms,
                hidden,
                problem,
                ..
            } = &mut row
            else {
                bail!("a command ended in a row that is not a command");
            };
            (*state, *exit_code, *ms, *hidden) = (*new, *code, *time, *count);
            problem.clone_from(why);
            finish_row(conn, num, row_id, seq, &row)?;
        }
        EventBody::Back { row, .. } => {
            let row = *row;
            session.row_count = row;
            session.settled = false;
            session.limit = None;
            entry.back = seq;
            go_back(conn, num, row, ts)?;
            turns::go_back(conn, entry, row)?;
        }
        EventBody::Status { status } => {
            if session.status != *status {
                session.status_at = ts;
            }
            session.status = *status;
            session.settled &= *status == Status::Done;
            session.limit = session.limit.filter(|_| *status == Status::Done);
            session.waiting = match status {
                Status::NeedsYou => session.waiting.or(Some(Waiting::Approval)),
                Status::Running | Status::Done => None,
            };
        }
    }

    let json = serde_json::to_string(&Event { seq, ts, body })?;
    conn.prepare_cached("INSERT INTO events (session, seq, json) VALUES (?1, ?2, ?3)")?
        .execute(params![num, seq, json])?;
    entry.session.last_seq = seq;
    entry.session.updated_at = ts;
    Ok(())
}

/// Deletes this row and all that came after it. The events stay.
fn go_back(conn: &Connection, num: i64, row: i64, now: i64) -> Result<()> {
    // The user can send them again, so they count as new.
    conn.prepare_cached(
        "UPDATE images SET added_at = ?3 WHERE id IN
            (SELECT image FROM image_uses WHERE session = ?1 AND idx >= ?2)",
    )?
    .execute([num, row, now])?;
    for sql in [
        "DELETE FROM outputs WHERE session = ?1
            AND row_id IN (SELECT id FROM rows WHERE session = ?1 AND idx >= ?2)",
        "DELETE FROM image_uses WHERE session = ?1 AND idx >= ?2",
        "DELETE FROM rows WHERE session = ?1 AND idx >= ?2",
    ] {
        conn.prepare_cached(sql)?.execute([num, row])?;
    }
    conn.prepare_cached(
        "UPDATE live SET agent_session = NULL, stage = 0, cut = 0, tries = 0, alone = 0
         WHERE session = ?1",
    )?
    .execute([num])?;
    Ok(())
}

fn insert_row(
    conn: &Connection,
    num: i64,
    session: &mut Session,
    id: &str,
    seq: i64,
    ts: i64,
    body: &RowBody,
) -> Result<()> {
    conn.prepare_cached(
        "INSERT INTO rows (session, idx, id, first_seq, last_seq, ts, body)
         VALUES (?1, ?2, ?3, ?4, ?4, ?5, ?6)",
    )?
    .execute(params![
        num,
        session.row_count,
        id,
        seq,
        ts,
        serde_json::to_string(body)?
    ])?;
    session.row_count += 1;
    Ok(())
}

fn index_of(conn: &Connection, num: i64, row_id: &str) -> Result<Option<i64>> {
    Ok(conn
        .prepare_cached("SELECT idx FROM rows WHERE session = ?1 AND id = ?2")?
        .query_row(params![num, row_id], |row| row.get(0))
        .optional()?)
}

/// Notes which images a row shows, so that their files stay.
fn save_uses(conn: &Connection, num: i64, index: i64, images: &[Image]) -> Result<()> {
    for image in images {
        conn.prepare_cached("INSERT OR IGNORE INTO image_uses VALUES (?1, ?2, ?3)")?
            .execute(params![num, index, image.id])?;
    }
    Ok(())
}

pub fn read_body(conn: &Connection, num: i64, row_id: &str) -> Result<RowBody> {
    let body: String = conn
        .prepare_cached("SELECT body FROM rows WHERE session = ?1 AND id = ?2")?
        .query_row(params![num, row_id], |row| row.get(0))?;
    Ok(serde_json::from_str(&body)?)
}

/// The text that a session began with. Empty when nobody wrote one.
pub fn first_message(conn: &Connection, num: i64) -> Result<String> {
    let body: Option<String> = conn
        .prepare_cached("SELECT body FROM rows WHERE session = ?1 AND idx = 0")?
        .query_row([num], |row| row.get(0))
        .optional()?;
    let body = body.and_then(|body| serde_json::from_str(&body).ok());
    Ok(match body {
        Some(RowBody::User { text, .. }) => text,
        _ => String::new(),
    })
}

fn finish_row(conn: &Connection, num: i64, id: &str, seq: i64, body: &RowBody) -> Result<()> {
    conn.prepare_cached("UPDATE rows SET last_seq = ?3, body = ?4 WHERE session = ?1 AND id = ?2")?
        .execute(params![num, id, seq, serde_json::to_string(body)?])?;
    Ok(())
}

pub fn create_tables(conn: &Connection) -> Result<()> {
    Ok(conn.execute_batch(SCHEMA)?)
}

pub fn save_session(conn: &Connection, entry: &Entry) -> Result<()> {
    let s = &entry.session;
    conn.prepare_cached(
        "INSERT INTO sessions
             (num, id, title, project, agent, worktree, status, last_seq, row_count, updated_at,
              status_at, waiting, settled, branch, changes, model, steers, sees_images, exposed,
              guarded, items, link, asker, begun, schedule, side, limited,
              snoozed, back, several)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17, ?18,
             ?19, ?20, ?21, ?22, ?23, ?24, ?25, ?26, ?27, ?28, ?29, ?30)
         ON CONFLICT (num) DO UPDATE SET status = ?7, last_seq = ?8, row_count = ?9,
             updated_at = ?10, status_at = ?11, waiting = ?12, settled = ?13, branch = ?14,
             changes = ?15, model = ?16, steers = ?17, sees_images = ?18,
             exposed = ?19, guarded = ?20, items = ?21, title = ?3, begun = ?24,
             schedule = ?25, side = ?26, limited = ?27, snoozed = ?28,
             back = ?29",
    )?
    .execute(params![
        entry.num,
        s.id,
        s.title,
        s.project,
        s.agent,
        s.worktree,
        status_name(s.status),
        s.last_seq,
        s.row_count,
        s.updated_at,
        s.status_at,
        s.waiting.map(|waiting| match waiting {
            Waiting::Approval => "approval",
            Waiting::Question => "question",
            Waiting::Value => "value",
            Waiting::Command => "command",
            Waiting::Proposal => "proposal",
        }),
        s.settled,
        s.branch,
        s.changes
            .map(|changes| serde_json::to_string(&changes))
            .transpose()?,
        s.model,
        s.steers,
        s.sees_images,
        (s.exposed.as_ref())
            .map(serde_json::to_string)
            .transpose()?,
        s.guarded,
        (!s.items.is_empty())
            .then(|| serde_json::to_string(&s.items))
            .transpose()?,
        s.link.as_ref().map(serde_json::to_string).transpose()?,
        s.asker,
        (s.begun != Begun::default())
            .then(|| serde_json::to_string(&s.begun))
            .transpose()?,
        s.schedule.as_ref().map(serde_json::to_string).transpose()?,
        s.side.then_some(entry.side_heard),
        s.limit
            .map(|limit| serde_json::to_string(&limit))
            .transpose()?,
        s.snoozed
            .map(|snoozed| serde_json::to_string(&snoozed))
            .transpose()?,
        entry.back,
        s.several.as_ref().map(serde_json::to_string).transpose()?,
    ])?;
    Ok(())
}

pub fn save_output(conn: &Connection, num: i64, row_id: &str, text: &str) -> Result<()> {
    conn.prepare_cached(
        "INSERT OR REPLACE INTO outputs (session, row_id, text) VALUES (?1, ?2, ?3)",
    )?
    .execute(params![num, row_id, text])?;
    Ok(())
}

fn status_name(status: Status) -> &'static str {
    match status {
        Status::Running => "running",
        Status::NeedsYou => "needs_you",
        Status::Done => "done",
    }
}

pub fn now_ms() -> i64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .ok()
        .and_then(|since| i64::try_from(since.as_millis()).ok())
        .unwrap_or(0)
}

// ---- Reading ----

const SESSION_COLUMNS: &str =
    "num, id, title, project, agent, status, last_seq, row_count, updated_at,
     (SELECT folder FROM live WHERE live.session = sessions.num) AS folder,
     (SELECT queue FROM live WHERE live.session = sessions.num) AS queue,
     (SELECT project_key FROM live WHERE live.session = sessions.num) AS project_key,
     (SELECT tool_server FROM live WHERE live.session = sessions.num) AS tool_server,
     status_at, waiting, settled, branch, worktree, changes, model, steers, sees_images, exposed,
     guarded, items, link, asker, begun, schedule, side, limited, snoozed, back,
     several";

fn read_entry(row: &rusqlite::Row<'_>) -> rusqlite::Result<Entry> {
    let status: String = row.get("status")?;
    let waiting: Option<String> = row.get("waiting")?;
    let folder: Option<String> = row.get("folder")?;
    let changes: Option<String> = row.get("changes")?;
    let exposed: Option<String> = row.get("exposed")?;
    let queue: Option<String> = row.get("queue")?;
    let items: Option<String> = row.get("items")?;
    let link: Option<String> = row.get("link")?;
    let begun: Option<String> = row.get("begun")?;
    let schedule: Option<String> = row.get("schedule")?;
    let side: Option<i64> = row.get("side")?;
    let limited: Option<String> = row.get("limited")?;
    let snoozed: Option<String> = row.get("snoozed")?;
    let several: Option<String> = row.get("several")?;
    let mut queue: Queue = queue
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default();
    // After a restart, none of them starts by itself. They follow a turn that goes on.
    queue.paused = !queue.messages.is_empty();
    Ok(Entry {
        queue: Arc::new(queue),
        project_key: row.get("project_key")?,
        tool_server: row.get("tool_server")?,
        side_heard: side.unwrap_or_default(),
        back: row.get("back")?,
        ..Entry::new(
            row.get("num")?,
            Session {
                id: row.get("id")?,
                title: row.get("title")?,
                project: row.get("project")?,
                agent: row.get("agent")?,
                status: match status.as_str() {
                    "running" => Status::Running,
                    "needs_you" => Status::NeedsYou,
                    _ => Status::Done,
                },
                last_seq: row.get("last_seq")?,
                row_count: row.get("row_count")?,
                updated_at: row.get("updated_at")?,
                live: folder.is_some(),
                status_at: row.get("status_at")?,
                waiting: waiting.map(|waiting| match waiting.as_str() {
                    "question" => Waiting::Question,
                    "value" => Waiting::Value,
                    "command" => Waiting::Command,
                    "proposal" => Waiting::Proposal,
                    _ => Waiting::Approval,
                }),
                settled: row.get("settled")?,
                folder,
                branch: row.get("branch")?,
                worktree: row.get("worktree")?,
                changes: changes.and_then(|json| serde_json::from_str(&json).ok()),
                exposed: exposed.and_then(|json| serde_json::from_str(&json).ok()),
                model: row.get("model")?,
                steers: row.get("steers")?,
                sees_images: row.get("sees_images")?,
                guarded: row.get("guarded")?,
                items: items
                    .and_then(|json| serde_json::from_str(&json).ok())
                    .unwrap_or_default(),
                link: link.and_then(|json| serde_json::from_str(&json).ok()),
                asker: row.get("asker")?,
                side: side.is_some(),
                limit: limited.and_then(|json| serde_json::from_str(&json).ok()),
                snoozed: snoozed.and_then(|json| serde_json::from_str(&json).ok()),
                several: several.and_then(|json| serde_json::from_str(&json).ok()),
                schedule: schedule.and_then(|json| serde_json::from_str(&json).ok()),
                begun: begun.map_or_else(Begun::default, |json| {
                    // One that can't be read gives less, and not all.
                    serde_json::from_str(&json).unwrap_or_else(|_| Begun {
                        apps: Some(Vec::new()),
                        ..Begun::default()
                    })
                }),
            },
        )
    })
}

fn load_sessions(conn: &Connection) -> Result<Sessions> {
    let mut statement = conn.prepare(&format!("SELECT {SESSION_COLUMNS} FROM sessions"))?;
    let entries = statement.query_map([], read_entry)?;
    let mut sessions = Sessions::new();
    for entry in entries {
        let mut entry = entry?;
        entry.turn = turns::read_last(conn, entry.num)?.map(Arc::new);
        // An older ADE that used this data since knows nothing of limits.
        if let Some(limit) = entry.session.limit {
            let ended = entry.turn.as_ref().map(|last| last.turn.ended_at);
            if ended.is_some_and(|at| at.is_none_or(|at| at > limit.since)) {
                entry.session.limit = None;
                conn.execute(
                    "UPDATE sessions SET limited = NULL WHERE num = ?1",
                    [entry.num],
                )?;
            }
        }
        sessions.insert(entry.session.id.clone(), entry);
    }
    Ok(sessions)
}

/// A part of the chat, with the session as it was at the same commit.
pub struct Page {
    pub session: Session,
    pub rows: Vec<Row>,
    /// Of the running turn.
    pub plan: Option<Vec<Step>>,
    /// What waits for the user, also when it is not in `rows`.
    pub open: Vec<Row>,
    /// The last event with which the user went back, or 0.
    pub back: i64,
}

/// Of what waits for the user, so many approvals come with their whole text. An app asks for the
/// text of the others when it shows them.
const WHOLE_ASKS: usize = 10;
/// The start of the others, in bytes.
const ASK_START: usize = 200;

/// Rows from `start`, or the last rows.
pub fn read_rows(conn: &Connection, num: i64, start: Option<i64>, limit: i64) -> Result<Page> {
    // One transaction, so that the session, the rows and the streaming text agree.
    let tx = conn.unchecked_transaction()?;
    let Entry { session, back, .. } = tx
        .prepare_cached(&format!(
            "SELECT {SESSION_COLUMNS} FROM sessions WHERE num = ?1"
        ))?
        .query_row([num], read_entry)?;
    let start = start.unwrap_or(session.row_count - limit).max(0);
    let mut statement = tx.prepare_cached(
        "SELECT id, idx, first_seq, last_seq, ts, body FROM rows
         WHERE session = ?1 AND idx >= ?2 AND idx < ?3 ORDER BY idx",
    )?;
    let mut found = statement.query(params![num, start, start.saturating_add(limit)])?;
    let mut rows = Vec::new();
    while let Some(row) = found.next()? {
        let mut row = read_row(row)?;
        if let RowBody::Text { text, done: false } = &mut row.body {
            *text = join_text(&tx, num, &row.id, row.first_seq, row.last_seq)?;
        }
        rows.push(row);
    }
    // Nothing waits in a session that is done, and this looks at every row.
    let mut open = Vec::new();
    if session.live && session.status == Status::NeedsYou {
        let mut statement = tx.prepare_cached(
            "SELECT id, idx, first_seq, last_seq, ts, body FROM rows
             WHERE session = ?1 AND body ->> 'state' IN ('waiting', 'open') ORDER BY idx",
        )?;
        let mut found = statement.query([num])?;
        while let Some(row) = found.next()? {
            let mut row = read_row(row)?;
            if let RowBody::Ask { detail, .. } = &mut row.body
                && open.len() >= WHOLE_ASKS
            {
                let end = detail.floor_char_boundary(ASK_START);
                detail.truncate(end);
            }
            open.push(row);
        }
    }
    let plan = match turns::read_last(&tx, num)? {
        Some(LastTurn {
            turn: Turn { end: None, .. },
            plan: Some(row_id),
            ..
        }) => match read_body(&tx, num, &row_id)? {
            RowBody::Plan { entries } if !entries.is_empty() => Some(entries),
            _ => None,
        },
        _ => None,
    };
    Ok(Page {
        session,
        rows,
        plan,
        open,
        back,
    })
}

fn read_row(row: &rusqlite::Row<'_>) -> Result<Row> {
    Ok(Row {
        id: row.get(0)?,
        index: row.get(1)?,
        first_seq: row.get(2)?,
        last_seq: row.get(3)?,
        ts: row.get(4)?,
        body: serde_json::from_str(row.get_ref(5)?.as_str()?)?,
    })
}

/// Every image in the chat of a session, with the index of its row.
pub fn read_images(conn: &Connection, num: i64) -> Result<Vec<(i64, Image)>> {
    let mut statement = conn.prepare_cached(
        "SELECT idx, body FROM rows WHERE session = ?1
            AND idx IN (SELECT idx FROM image_uses WHERE session = ?1) ORDER BY idx",
    )?;
    let mut found = statement.query([num])?;
    let mut images = Vec::new();
    while let Some(row) = found.next()? {
        let index: i64 = row.get(0)?;
        let body: RowBody = serde_json::from_str(row.get_ref(1)?.as_str()?)?;
        images.extend(body.images().iter().map(|image| (index, image.clone())));
    }
    Ok(images)
}

/// Joins the pieces of one text row from its events.
pub fn join_text(
    conn: &Connection,
    num: i64,
    row_id: &str,
    first: i64,
    last: i64,
) -> Result<String> {
    let mut statement = conn.prepare_cached(
        "SELECT json ->> 'text' FROM events
         WHERE session = ?1 AND seq BETWEEN ?2 AND ?3
           AND json ->> 'kind' = 'text_delta' AND json ->> 'rowId' = ?4
         ORDER BY seq",
    )?;
    let mut pieces = statement.query(params![num, first, last, row_id])?;
    let mut text = String::new();
    while let Some(piece) = pieces.next()? {
        text.push_str(piece.get_ref(0)?.as_str()?);
    }
    Ok(text)
}

/// A row of ADE itself, for an answer of the user.
pub enum OwnRow {
    /// With the environment that the agent asked for.
    Secret(Environment),
    Command,
    Proposal,
}

/// Nothing when the session has no such row.
pub fn read_own_row(conn: &Connection, num: i64, row_id: &str) -> Result<Option<OwnRow>> {
    let body: Option<String> = conn
        .prepare_cached("SELECT body FROM rows WHERE session = ?1 AND id = ?2")?
        .query_row(params![num, row_id], |row| row.get(0))
        .optional()?;
    Ok(
        match body.as_deref().map(serde_json::from_str).transpose()? {
            Some(RowBody::Secret { environment, .. }) => Some(OwnRow::Secret(environment)),
            Some(RowBody::Command { .. }) => Some(OwnRow::Command),
            Some(RowBody::Proposal { .. }) => Some(OwnRow::Proposal),
            _ => None,
        },
    )
}

pub fn read_output(conn: &Connection, num: i64, row_id: &str) -> Result<Option<String>> {
    Ok(conn
        .prepare_cached("SELECT text FROM outputs WHERE session = ?1 AND row_id = ?2")?
        .query_row(params![num, row_id], |row| row.get(0))
        .optional()?)
}

/// Whether the commands still have to clean up after this session.
pub fn has_to_clean(conn: &Connection, num: i64) -> Result<bool> {
    let found = conn
        .prepare_cached("SELECT cleans FROM live WHERE session = ?1")?
        .query_row([num], |row| row.get(0));
    Ok(found.optional()?.unwrap_or_default())
}

/// The sessions whose commands did not clean up before the last server ended.
pub fn read_unclean(conn: &Connection) -> Result<Vec<String>> {
    let mut statement = conn.prepare(
        "SELECT id FROM sessions JOIN live ON session = num WHERE cleans = 1 AND settled",
    )?;
    let ids = statement.query_map([], |row| row.get(0))?;
    Ok(ids.collect::<rusqlite::Result<_>>()?)
}

/// What is needed to continue a session. Nothing for a made-up one.
pub fn read_live(conn: &Connection, num: i64) -> Result<Option<LiveSession>> {
    let json = |row: &rusqlite::Row<'_>, name: &str| -> rusqlite::Result<String> {
        Ok(row.get::<_, Option<String>>(name)?.unwrap_or_default())
    };
    Ok(conn
        .prepare_cached("SELECT * FROM live WHERE session = ?1")?
        .query_row([num], |row| {
            Ok(LiveSession {
                folder: row.get("folder")?,
                agent_session: row.get("agent_session")?,
                base: row.get("base")?,
                rev: row.get("rev")?,
                digest: row.get("digest")?,
                offers: serde_json::from_str(&json(row, "offers")?).ok(),
                chosen: serde_json::from_str(&json(row, "chosen")?).unwrap_or_default(),
                prepare: row.get("prepare")?,
                back: serde_json::from_str(&json(row, "back")?).ok(),
            })
        })
        .optional()?)
}

/// What the agent of this session announced last. Empty for a made-up session.
pub fn read_commands(conn: &Connection, num: i64) -> Result<Vec<AgentCommand>> {
    let json: Option<Option<String>> = conn
        .prepare_cached("SELECT commands FROM live WHERE session = ?1")?
        .query_row([num], |row| row.get(0))
        .optional()?;
    Ok(json
        .flatten()
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default())
}

/// What this agent offered for its last new session.
pub fn read_offers(conn: &Connection, agent: &str) -> Result<Vec<Offer>> {
    let json: Option<String> = conn
        .prepare_cached("SELECT json FROM offers WHERE agent = ?1")?
        .query_row([agent], |row| row.get(0))
        .optional()?;
    Ok(json
        .and_then(|json| serde_json::from_str(&json).ok())
        .unwrap_or_default())
}

/// The last message of the user or of ADE, if the agent refused it because nobody was signed in.
/// This looks at how the last turn ended, so it also works after a restart, and only once.
pub fn read_refused_message(conn: &Connection, num: i64) -> Result<Option<Said>> {
    let refused: bool = conn.query_row(
        "SELECT EXISTS (
           SELECT 1
             FROM (SELECT seq, json FROM events
                    WHERE session = ?1 AND json ->> 'kind' = 'status'
                    ORDER BY seq DESC LIMIT 1) AS ended
             JOIN events AS reason ON reason.session = ?1 AND reason.seq = ended.seq - 1
            WHERE ended.json ->> 'status' = 'done'
              AND reason.json ->> 'kind' = 'notice'
              AND reason.json ->> 'action' = 'sign_in')",
        [num],
        |row| row.get(0),
    )?;
    if refused {
        read_last_message(conn, num)
    } else {
        Ok(None)
    }
}

/// The last message of the session.
fn read_last_message(conn: &Connection, num: i64) -> Result<Option<Said>> {
    let body: Option<String> = conn
        .query_row(
            "SELECT body FROM rows WHERE session = ?1 AND body ->> 'type' = 'user'
              ORDER BY idx DESC LIMIT 1",
            [num],
            |row| row.get(0),
        )
        .optional()?;
    Ok(match body {
        Some(body) => said(serde_json::from_str(&body)?),
        None => None,
    })
}

fn said(body: RowBody) -> Option<Said> {
    match body {
        RowBody::User {
            text,
            images,
            files,
            named,
            comments,
            from,
            outside,
        } => Some(Said {
            text,
            images,
            files,
            named,
            comments,
            from,
            outside,
        }),
        _ => None,
    }
}

/// What the last turn got, as one message, when the agent knows nothing of it: the message that it
/// began with, and those that came into it. A turn without a first message sent the one before again.
pub fn read_unheard(conn: &Connection, num: i64) -> Result<Option<Said>> {
    let start: Option<i64> = conn
        .query_row(
            "SELECT idx FROM turns JOIN rows ON rows.session = turns.session
                    AND idx = turns.json ->> '$.turn.start' AND body ->> 'type' = 'user'
              WHERE turns.session = ?1 ORDER BY num DESC LIMIT 1",
            [num],
            |row| row.get(0),
        )
        .optional()?;
    let Some(start) = start else {
        return read_last_message(conn, num);
    };
    let mut statement = conn.prepare(
        "SELECT body FROM rows WHERE session = ?1 AND idx >= ?2 AND body ->> 'type' = 'user'
          ORDER BY idx",
    )?;
    let bodies = statement.query_map([num, start], |row| row.get::<_, String>(0))?;
    let mut all: Option<Said> = None;
    for body in bodies {
        let Some(next) = said(serde_json::from_str(&body?)?) else {
            continue;
        };
        match &mut all {
            Some(all) => all.add(next),
            None => all = Some(next),
        }
    }
    Ok(all)
}

/// The comment with this id, as this session got it last: its title, and where it belongs.
pub fn read_comment(conn: &Connection, num: i64, id: &str) -> Result<Option<(String, CodeRef)>> {
    let mut statement = conn.prepare_cached(
        "SELECT body FROM rows WHERE session = ?1 AND body ->> 'type' = 'user'
            AND body ->> 'outside' IS NOT NULL ORDER BY idx DESC",
    )?;
    let mut rows = statement.query([num])?;
    while let Some(row) = rows.next()? {
        let body: RowBody = serde_json::from_str(row.get_ref(0)?.as_str()?)?;
        let RowBody::User {
            outside: Some(outside),
            ..
        } = body
        else {
            continue;
        };
        let mut parts = outside.parts.into_iter();
        if let Some(part) = parts.find(|part| part.id.as_deref() == Some(id)) {
            return Ok(outside.item.map(|item| (part.title, item)));
        }
    }
    Ok(None)
}

/// Reads the next events after `after`, or says that the reader is too far behind.
pub fn pull(conn: &Connection, num: i64, after: i64) -> Result<Pull> {
    // One transaction, so that no commit can land between the check and the read.
    let tx = conn.unchecked_transaction()?;
    let newest: i64 = tx
        .prepare_cached("SELECT last_seq FROM sessions WHERE num = ?1")?
        .query_row([num], |row| row.get(0))?;
    if after == newest {
        return Ok(Pull::UpToDate);
    }
    if after > newest || newest - after > MAX_REPLAY_EVENTS {
        return Ok(Pull::Reset { seq: newest });
    }

    let mut statement = tx.prepare_cached(
        "SELECT seq, json FROM events WHERE session = ?1 AND seq > ?2 ORDER BY seq LIMIT ?3",
    )?;
    let mut events = statement.query(params![num, after, CHUNK_EVENTS])?;
    let mut json = String::from("[");
    let mut last = after;
    while let Some(event) = events.next()? {
        if last > after {
            json.push(',');
        }
        last = event.get(0)?;
        json.push_str(event.get_ref(1)?.as_str()?);
        if json.len() >= CHUNK_BYTES {
            break;
        }
    }
    json.push(']');

    let more = last < newest;
    if more {
        let waiting: i64 = tx
            .prepare_cached(
                "SELECT sum(octet_length(json)) FROM events WHERE session = ?1 AND seq > ?2",
            )?
            .query_row(params![num, after], |row| row.get(0))?;
        if waiting > MAX_WAITING_BYTES {
            return Ok(Pull::Reset { seq: newest });
        }
    }
    Ok(Pull::Events { json, last, more })
}
