//! The data types of the contracts in `docs/speed-test.md`, `docs/real-agent.md`,
//! `docs/sessions.md`, `docs/chat.md`, `docs/variables.md` and `docs/issues.md`.

use std::collections::BTreeMap;

use crate::checks::{Check, Judge};
use crate::comments::Comment;
use crate::named::Named;
use crate::outside::{CodeRef, Outside};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Status {
    Running,
    NeedsYou,
    Done,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Session {
    pub id: String,
    pub title: String,
    pub project: String,
    pub agent: String,
    pub status: Status,
    pub last_seq: i64,
    pub row_count: i64,
    pub updated_at: i64,
    /// Belongs to a real agent, and is not made up.
    pub live: bool,
    /// When the status last changed.
    pub status_at: i64,
    /// What a session that needs the user waits for.
    pub waiting: Option<Waiting>,
    /// The user decided that it needs nothing more.
    pub settled: bool,
    /// Nothing for a made-up session.
    pub folder: Option<String>,
    pub branch: Option<String>,
    /// ADE made a separate copy of the project for it.
    pub worktree: bool,
    /// Nothing without Git.
    pub changes: Option<ChangeCounts>,
    /// Files with the value of a secret in them. Nothing when none was found.
    pub exposed: Option<Exposed>,
    /// The name of the model, for people.
    pub model: Option<String>,
    /// The agent can read a message in the middle of a turn.
    pub steers: bool,
    /// The agent can take images. Nothing until it has said so or not.
    pub sees_images: Option<bool>,
    /// It got text that other people wrote. So every yes of the user counts only once.
    pub guarded: bool,
    /// The issues and requests that it belongs to.
    pub items: Vec<CodeRef>,
    /// Agents of another server use it.
    pub link: Option<Linked>,
    /// The session here whose agent started it. `docs/helpers.md` is the contract.
    pub asker: Option<String>,
    /// It only answers questions about that session. `docs/beside-the-chat.md` is the contract.
    pub side: bool,
    /// A schedule started it. Apps hear only what they need.
    #[serde(serialize_with = "for_apps")]
    pub schedule: Option<OfSchedule>,
    /// A limit ended its last turn. `docs/chat.md` is the contract.
    pub limit: Option<Limit>,
    /// The user wants to see it later. `docs/sessions.md` is the contract.
    pub snoozed: Option<Snoozed>,
    /// Others got the same task.
    pub several: Option<Several>,
    #[serde(flatten)]
    pub begun: Begun,
}

/// A limit that ended the turn of a session, until something else happens in it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Limit {
    /// When it ends. Nothing when nobody said.
    pub until: Option<i64>,
    /// The session goes on by itself then.
    pub waits: bool,
    /// The user chose that, and not the setting.
    #[serde(default)]
    pub chosen: bool,
    /// When it ended the turn.
    #[serde(default)]
    pub since: i64,
}

/// A session that is out of the way until a time, or until it needs the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snoozed {
    pub until: i64,
    pub since: i64,
}

/// The sessions that got the same task at the same time. `docs/several-models.md` is the contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Several {
    pub id: String,
    pub title: String,
    /// The short id of the commit that all of them began with.
    pub base: String,
    /// Its place among them, from 0.
    pub at: usize,
}

impl Session {
    /// Nobody sees a side chat or a helper in the list, and what is settled is away already.
    pub fn can_sleep(&self) -> bool {
        !self.settled && !self.side && self.asker.is_none()
    }

    /// The schedule, as long as nobody is there. What it allows counts only until then.
    pub fn alone(&self) -> Option<&OfSchedule> {
        self.schedule.as_ref().filter(|schedule| !schedule.over)
    }

    /// It goes on by itself when a limit ends.
    pub fn waits_for_limit(&self) -> bool {
        self.limit.is_some_and(|limit| limit.waits)
    }

    /// A schedule started it, and the user has written nothing in it since its run.
    pub fn nobody_came(&self) -> bool {
        let schedule = self.schedule.as_ref();
        schedule.is_some_and(|schedule| !schedule.over || !schedule.heard)
    }
}

/// The run of a schedule that a session is. `docs/schedules.md` is the contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfSchedule {
    pub id: String,
    pub name: String,
    /// What may run without a question.
    pub commands: Vec<Allowed>,
    /// What the last run with a result said.
    pub before: Option<String>,
    /// The run has ended. From then on, it is a session like any other.
    pub over: bool,
    /// It ended because it needed the user, and nobody has looked after it since.
    pub waits: bool,
    /// The user wrote something after the end of the run.
    #[serde(default)]
    pub heard: bool,
    /// An event started it, and not a time.
    #[serde(default)]
    pub event: bool,
}

fn for_apps<S: serde::Serializer>(run: &Option<OfSchedule>, to: S) -> Result<S::Ok, S::Error> {
    let run = run.as_ref().map(|run| {
        serde_json::json!({
            "id": run.id, "name": run.name, "over": run.over, "waits": run.waits,
        })
    });
    run.serialize(to)
}

/// A command that the user allowed for a schedule.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Allowed {
    pub command: String,
    /// The secrets that it gets, in order. With one, it is a command of ADE's tool.
    pub names: Vec<String>,
}

/// What the user chose for a session when it began. `docs/setups.md` is the contract.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Begun {
    /// The name of the setup.
    #[serde(default)]
    pub setup: Option<String>,
    #[serde(default)]
    pub permission: Permission,
    /// The accounts of connected apps that the agent gets. Nothing for all of its project.
    #[serde(default)]
    pub apps: Option<Vec<String>>,
}

/// What may happen without asking the user.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Permission {
    #[default]
    Ask,
    /// Changes of files in the separate copy.
    Edits,
}

/// Who uses a session from another server. `docs/links.md` is the contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Linked {
    pub machine: String,
    /// What it was called here when the session began.
    pub name: String,
    /// The session of the agent, on its own server.
    pub session: String,
    pub title: String,
    /// It has an agent of this server, which works for that one. Otherwise it has none.
    #[serde(default)]
    pub helper: bool,
}

/// A task for another agent. The command is what it has to do.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Helper {
    pub title: String,
    /// Its id, on its server.
    pub agent: String,
    pub name: String,
    pub model: Option<String>,
    /// On this server. On another one, it is next to the name of the server.
    pub session: Option<String>,
    /// The commit that it began with.
    pub begins: Option<String>,
    /// It needs the user.
    pub waits: bool,
    /// It has read what other people wrote, so the agent that asked hears nothing of it.
    pub withheld: bool,
    pub work: Option<HelperWork>,
}

/// What it did, as one commit on top of the one that it began with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HelperWork {
    pub commit: String,
    pub files: usize,
    pub added: usize,
    pub removed: usize,
    /// The first of the files.
    #[serde(default)]
    pub names: Vec<String>,
    /// The first of those that are not in it, because they look like secrets.
    pub left_out: Vec<String>,
    /// How many more.
    pub more: usize,
    /// The user brought it into the folder of the session that asked.
    pub brought: bool,
}

/// More about a command that has to do with a link or with another agent.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Place {
    /// It writes this file, and the command is the content.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub write: Option<String>,
    /// It is on another server.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub server: Option<OnServer>,
    /// The code that it works on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub code: Option<SentCode>,
    /// After a yes, the same command needs no other one.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub again: bool,
    /// It is a task for another agent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub helper: Option<Helper>,
    /// It is a check, such as the tests.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub check: Option<Judge>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OnServer {
    pub machine: String,
    pub name: String,
    pub stage: Stage,
    /// Where it is there.
    pub session: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Stage {
    /// The code is on its way.
    Sends,
    /// The other server makes its copy ready.
    Prepares,
    /// Somebody has to say yes there.
    Waits,
    Runs,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SentCode {
    /// Also the one that ADE made for what was not committed.
    pub commit: String,
    /// How many files were not committed.
    pub uncommitted: usize,
    /// The first of those that stayed behind, because they look like secrets.
    pub left_out: Vec<String>,
    /// How many more.
    pub more: usize,
}

/// The files that changed and have the value of a secret in them. Never the value.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Exposed {
    pub files: Vec<ExposedFile>,
    /// How many more there are.
    pub more: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExposedFile {
    /// Inside the folder of the session.
    pub path: String,
    pub names: Vec<String>,
}

/// An image file that the server keeps. The type and the size come from the file itself.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Image {
    /// The SHA-256 of the content.
    pub id: String,
    #[serde(rename = "type")]
    pub kind: ImageKind,
    pub width: u32,
    pub height: u32,
    pub bytes: u64,
    pub name: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum ImageKind {
    #[serde(rename = "image/png")]
    Png,
    #[serde(rename = "image/jpeg")]
    Jpeg,
    #[serde(rename = "image/gif")]
    Gif,
    #[serde(rename = "image/webp")]
    Webp,
}

impl ImageKind {
    pub fn mime_type(self) -> &'static str {
        match self {
            Self::Png => "image/png",
            Self::Jpeg => "image/jpeg",
            Self::Gif => "image/gif",
            Self::Webp => "image/webp",
        }
    }
}

/// When the agent should read a message that waits.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum When {
    NextStep,
    AfterTurn,
}

/// Who wrote a message, when it was not the user.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Author {
    Ade,
    /// The agent that this session works for.
    Asker,
}

/// What the user says to the agent, or ADE itself.
#[derive(Debug, Clone, Default)]
pub struct Said {
    pub text: String,
    pub images: Vec<Image>,
    /// The paths that the user chose from the list, inside the folder of the session.
    pub files: Vec<String>,
    /// The models, agents and servers that the user chose from the same list.
    pub named: Vec<Named>,
    pub comments: Vec<Comment>,
    pub from: Option<Author>,
    /// What other people wrote, for this message.
    pub outside: Option<Outside>,
}

impl Said {
    /// Makes one message of two.
    pub fn add(&mut self, next: Self) {
        if !self.text.is_empty() && !next.text.is_empty() {
            self.text.push_str("\n\n");
        }
        self.text.push_str(&next.text);
        self.images.extend(next.images);
        self.files.extend(next.files);
        self.named.extend(next.named);
        self.comments.extend(next.comments);
        // It is a message of the user as soon as one of them is.
        self.from = self.from.and(next.from);
        self.outside = self.outside.take().or(next.outside);
    }
}

impl From<Queued> for Said {
    fn from(message: Queued) -> Self {
        Self {
            text: message.text,
            images: message.images,
            files: message.files,
            named: message.named,
            comments: message.comments,
            from: message.from,
            outside: message.outside,
        }
    }
}

/// Something that an agent does when a message starts with `/` and this name. All three are its
/// own text.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AgentCommand {
    pub name: String,
    pub description: String,
    pub hint: Option<String>,
}

/// A message that waits while the agent works. `Waiting` in the contract.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queued {
    pub id: String,
    pub text: String,
    pub images: Vec<Image>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub files: Vec<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub named: Vec<Named>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub comments: Vec<Comment>,
    pub when: When,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub from: Option<Author>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub outside: Option<Outside>,
}

/// The messages that wait in one session. It is only paused when there is at least one.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Queue {
    pub paused: bool,
    pub messages: Vec<Queued>,
    /// The one that is on its way into the turn. Nobody knows yet whether the agent has it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub on_its_way: Option<String>,
}

/// One step of the agent's plan.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Step {
    pub text: String,
    pub status: StepStatus,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StepStatus {
    Pending,
    InProgress,
    Completed,
}

/// The work that follows one message. `start`, `end` and `keep` are row indexes.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Turn {
    pub start: i64,
    /// The last row. Nothing while the turn runs.
    pub end: Option<i64>,
    pub started_at: i64,
    pub ended_at: Option<i64>,
    pub steps: usize,
    pub images: usize,
    /// The commands that were tests, a build or the like.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub checks: Vec<Check>,
    /// The rows that stay visible when the turn is folded.
    pub keep: Vec<i64>,
    /// The changes of the session grew during it.
    pub changed: bool,
    /// Small steps that one line can stand for, while the turn is not folded.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub small: Vec<SmallSteps>,
}

/// Steps that only looked at something, with nothing between them. `start` and `end` are row indexes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct SmallSteps {
    pub start: i64,
    /// The last row.
    pub end: i64,
    pub ms: i64,
    /// So many of them are thoughts, and no tool calls.
    #[serde(default, skip_serializing_if = "is_zero")]
    pub thoughts: i64,
}

fn is_zero(count: &i64) -> bool {
    *count == 0
}

/// The app that a tool is from.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ToolOf {
    /// The id of the account.
    pub account: String,
    /// How the user calls it.
    pub name: String,
    pub tool: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Waiting {
    Approval,
    Question,
    /// For the value of a secret.
    Value,
    /// For the approval of a command that uses secrets.
    Command,
    /// For the user to send something that the agent wrote.
    Proposal,
}

/// Where a variable is used. Without one, it is used in both.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Environment {
    Development,
    Staging,
}

/// What became of a request for a secret.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretState {
    Waiting,
    Saved,
    /// Only for this session, and only in memory.
    Session,
    Declined,
    Cancelled,
}

/// What an agent wants to send to GitHub or GitLab.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Proposed {
    /// A new pull request or merge request.
    Request,
    /// An answer to a comment, or to an item.
    Reply,
}

/// What became of it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ProposalState {
    Waiting,
    Sent,
    Declined,
    Cancelled,
}

/// The place of a secret that the user just saved.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SavedFor {
    pub all_projects: bool,
    pub environment: Option<Environment>,
}

/// What became of a command that uses secrets.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum CommandState {
    Waiting,
    Running,
    Done,
    Refused,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct ChangeCounts {
    /// Grows when the content is not what it was at the last look.
    pub rev: i64,
    pub files: usize,
    pub added: usize,
    pub removed: usize,
}

/// One thing that an agent asks. The key is the agent's own.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Field {
    pub key: String,
    pub title: String,
    pub description: String,
    pub required: bool,
    #[serde(flatten)]
    pub kind: FieldKind,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum FieldKind {
    Text {
        default: Option<String>,
        max_length: Option<u64>,
    },
    Choice {
        options: Vec<Pick>,
        default: Option<String>,
        /// The key of the agent's separate field for an own answer.
        custom: Option<String>,
    },
    Choices {
        options: Vec<Pick>,
        default: Vec<String>,
        min: Option<u64>,
        max: Option<u64>,
        custom: Option<String>,
    },
    Number {
        integer: bool,
        default: Option<serde_json::Number>,
        min: Option<serde_json::Number>,
        max: Option<serde_json::Number>,
    },
    YesNo {
        default: Option<bool>,
    },
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Pick {
    pub value: String,
    pub title: String,
    pub description: String,
}

/// The user's answers, by the key of the field.
pub type Content = BTreeMap<String, Value>;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    YesNo(bool),
    Number(serde_json::Number),
    Text(String),
    Texts(Vec<String>),
}

impl Value {
    /// For a person, or for an agent that reads about it.
    pub fn shown(&self) -> String {
        match self {
            Self::YesNo(true) => "yes".to_owned(),
            Self::YesNo(false) => "no".to_owned(),
            Self::Number(number) => number.to_string(),
            Self::Text(text) => text.clone(),
            Self::Texts(texts) => texts.join(", "),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Reply {
    Answered,
    Declined,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum OptionKind {
    AllowOnce,
    /// Only ADE offers this, for the tools of an app.
    AllowSession,
    AllowAlways,
    RejectOnce,
    RejectAlways,
}

/// One way to answer an approval, in the agent's words. `Option` in the contract.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Choice {
    pub id: String,
    pub name: String,
    pub kind: OptionKind,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Level {
    Info,
    Error,
}

/// What the user can do about a notice.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Action {
    SignIn,
}

#[derive(Debug, Serialize)]
pub struct Event {
    pub seq: i64,
    pub ts: i64,
    #[serde(flatten)]
    pub body: EventBody,
}

#[derive(Debug, Clone, Serialize)]
#[serde(
    tag = "kind",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum EventBody {
    User {
        row_id: String,
        text: String,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        images: Vec<Image>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        files: Vec<String>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        named: Vec<Named>,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        comments: Vec<Comment>,
        #[serde(skip_serializing_if = "Option::is_none")]
        from: Option<Author>,
        #[serde(skip_serializing_if = "Option::is_none")]
        outside: Option<Outside>,
    },
    /// Adds an image to a row, which is new unless the event before it had the same one.
    Image {
        row_id: String,
        /// Of the row. The store fills it in.
        index: i64,
        image: Image,
    },
    /// Makes the plan of the turn, or replaces it.
    Plan {
        row_id: String,
        /// Of the row. The store fills it in.
        index: i64,
        entries: Vec<Step>,
    },
    TextStart {
        row_id: String,
    },
    TextDelta {
        row_id: String,
        text: String,
    },
    TextEnd {
        row_id: String,
    },
    ToolStart {
        row_id: String,
        verb: String,
        target: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        app: Option<ToolOf>,
        #[serde(skip_serializing_if = "Option::is_none")]
        compaction: Option<Compaction>,
        /// What the agent thinks. Its text is the output.
        #[serde(skip_serializing_if = "std::ops::Not::not")]
        thought: bool,
    },
    /// Once for each tool. A compaction can have several, when the agent says more later.
    ToolEnd {
        row_id: String,
        ok: bool,
        result: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        exit_code: Option<i64>,
        /// How long it took, without the time that it waited for the user.
        #[serde(skip_serializing_if = "Option::is_none")]
        ms: Option<i64>,
        preview: String,
        output_bytes: i64,
        #[serde(skip_serializing_if = "Vec::is_empty")]
        images: Vec<Image>,
        #[serde(skip_serializing_if = "Option::is_none")]
        compaction: Option<Compaction>,
    },
    ToolUpdate {
        row_id: String,
        verb: String,
        target: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        app: Option<ToolOf>,
    },
    Ask {
        row_id: String,
        title: String,
        detail: String,
        detail_bytes: i64,
        options: Vec<Choice>,
        /// The row of the tool that waits for the answer.
        #[serde(skip_serializing_if = "Option::is_none")]
        tool: Option<String>,
    },
    AskEnd {
        row_id: String,
        /// The id of the chosen option. Nothing means cancelled.
        answer: Option<String>,
    },
    Question {
        row_id: String,
        message: String,
        fields: Vec<Field>,
    },
    QuestionEnd {
        row_id: String,
        result: Reply,
        content: Option<Content>,
    },
    /// The agent asks for the value of a secret.
    Secret {
        row_id: String,
        name: String,
        reason: String,
        used_for: Option<String>,
        environment: Environment,
        /// The name of the project.
        project: String,
    },
    SecretEnd {
        row_id: String,
        state: SecretState,
        saved_for: Option<SavedFor>,
    },
    /// The agent asks to run a command with secrets, or the user has allowed it before.
    Command {
        row_id: String,
        command: String,
        names: Vec<String>,
        environment: Environment,
        folder: String,
        state: CommandState,
        #[serde(default, skip_serializing_if = "Cautions::is_empty")]
        cautions: Cautions,
        #[serde(flatten)]
        place: Box<Place>,
    },
    CommandStart {
        row_id: String,
    },
    /// A command on another server went on.
    CommandAway {
        row_id: String,
        stage: Stage,
        session: Option<String>,
        code: Option<Box<SentCode>>,
    },
    /// More is known about a task for another agent.
    Helper {
        row_id: String,
        helper: Box<Helper>,
    },
    CommandEnd {
        row_id: String,
        state: CommandState,
        exit_code: Option<i32>,
        ms: Option<u64>,
        hidden: usize,
        /// Why it could not run to its end.
        #[serde(skip_serializing_if = "Option::is_none")]
        problem: Option<String>,
    },
    /// The agent shows a page. Its HTML is the output.
    Page {
        row_id: String,
        title: String,
        height: i64,
    },
    /// The agent wrote something for GitHub or GitLab.
    Proposal {
        row_id: String,
        what: Proposed,
        title: String,
        text: String,
        /// Who gets the answer, in the words of the app.
        to: String,
        comment_id: Option<String>,
        item: Option<CodeRef>,
    },
    ProposalEnd {
        row_id: String,
        state: ProposalState,
        /// Where it is now.
        url: Option<String>,
    },
    Notice {
        row_id: String,
        level: Level,
        text: String,
        #[serde(skip_serializing_if = "Option::is_none")]
        action: Option<Action>,
    },
    Status {
        status: Status,
    },
    /// The user went back: this row and all that came after it are gone.
    Back {
        /// The message that was there.
        row_id: String,
        row: i64,
    },
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Row {
    pub id: String,
    pub index: i64,
    pub first_seq: i64,
    pub last_seq: i64,
    pub ts: i64,
    #[serde(flatten)]
    pub body: RowBody,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(
    tag = "type",
    rename_all = "snake_case",
    rename_all_fields = "camelCase"
)]
pub enum RowBody {
    User {
        text: String,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        images: Vec<Image>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        files: Vec<String>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        named: Vec<Named>,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        comments: Vec<Comment>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        from: Option<Author>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        outside: Option<Outside>,
    },
    Images {
        images: Vec<Image>,
    },
    Plan {
        entries: Vec<Step>,
    },
    Text {
        text: String,
        done: bool,
    },
    Tool {
        verb: String,
        target: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        app: Option<ToolOf>,
        state: ToolState,
        result: String,
        /// The one of the command, when the program of the agent said it.
        #[serde(default, skip_serializing_if = "Option::is_none")]
        exit_code: Option<i64>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        ms: Option<i64>,
        preview: String,
        output_bytes: i64,
        #[serde(default, skip_serializing_if = "Vec::is_empty")]
        images: Vec<Image>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        compaction: Option<Compaction>,
        /// What the agent thinks. Its text is the output.
        #[serde(default, skip_serializing_if = "std::ops::Not::not")]
        thought: bool,
    },
    Ask {
        title: String,
        detail: String,
        detail_bytes: i64,
        options: Vec<Choice>,
        state: AskState,
        answer: Option<String>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        tool: Option<String>,
    },
    Question {
        message: String,
        fields: Vec<Field>,
        state: QuestionState,
        content: Option<Content>,
    },
    Secret {
        name: String,
        reason: String,
        used_for: Option<String>,
        environment: Environment,
        project: String,
        state: SecretState,
        saved_for: Option<SavedFor>,
    },
    Command {
        command: String,
        names: Vec<String>,
        environment: Environment,
        folder: String,
        state: CommandState,
        exit_code: Option<i32>,
        ms: Option<u64>,
        hidden: usize,
        #[serde(default, skip_serializing_if = "Cautions::is_empty")]
        cautions: Cautions,
        #[serde(flatten)]
        place: Box<Place>,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        problem: Option<String>,
    },
    Page {
        title: String,
        height: i64,
    },
    Proposal {
        what: Proposed,
        title: String,
        text: String,
        to: String,
        comment_id: Option<String>,
        item: Option<CodeRef>,
        state: ProposalState,
        url: Option<String>,
    },
    Notice {
        level: Level,
        text: String,
        #[serde(default, skip_serializing_if = "Option::is_none")]
        action: Option<Action>,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum AskState {
    Open,
    Answered,
    Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum QuestionState {
    Open,
    Answered,
    Declined,
    Cancelled,
}

/// The agent makes the context of its model smaller. The sizes are in tokens.
#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub struct Compaction {
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub before: Option<i64>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<i64>,
    /// It neither worked nor failed.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub stopped: bool,
}

impl RowBody {
    pub fn images(&self) -> &[Image] {
        match self {
            Self::User { images, .. } | Self::Tool { images, .. } | Self::Images { images } => {
                images
            }
            _ => &[],
        }
    }
}

impl From<Reply> for QuestionState {
    fn from(reply: Reply) -> Self {
        match reply {
            Reply::Answered => Self::Answered,
            Reply::Declined => Self::Declined,
            Reply::Cancelled => Self::Cancelled,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolState {
    Running,
    Ok,
    Failed,
}

/// What the user has to know about the secrets of a command before allowing it. Only names.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Cautions {
    /// These came from a terminal, and the user has not looked at them in the app. An agent can add
    /// some there, too.
    pub unseen: Vec<String>,
    /// These are too short to be removed from the output, or have a line that is.
    pub short: Vec<String>,
}

impl Cautions {
    pub fn is_empty(&self) -> bool {
        self.unseen.is_empty() && self.short.is_empty()
    }

    /// Whether everything in here is in the other one, too.
    pub fn are_in(&self, shown: &Self) -> bool {
        let all = |names: &[String], shown: &[String]| names.iter().all(|n| shown.contains(n));
        all(&self.unseen, &shown.unseen) && all(&self.short, &shown.short)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn notices_from_before_actions_should_still_be_read() {
        let old = r#"{"type":"notice","level":"error","text":"x"}"#;
        let row: RowBody = serde_json::from_str(old).unwrap();
        assert!(matches!(row, RowBody::Notice { action: None, .. }));
        assert_eq!(serde_json::to_string(&row).unwrap(), old);
    }
}
