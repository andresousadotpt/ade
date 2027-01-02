//! Turns the updates of an agent into events and rows. It knows which rows are open, and which
//! approvals wait. It sends nothing itself.

use std::collections::HashSet;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::value::RawValue;
use serde_json::{Value, json};

use crate::acp::{CompactionPatch, Permission, ToolPatch};
use crate::agents::lock;
use crate::connected::Entry;
use crate::content::preview;
use crate::describe::{Tool, shorten, start_of, visible_line};
use crate::mcp::{self, Call};
use crate::model::{
    Action, Choice, Compaction, Content, EventBody, Field, Image, Level, OptionKind, Reply, Said,
    Status, Step, ToolOf, Waiting,
};
use crate::questions::{self, Question};
use crate::run::Done;
use crate::shown_page::Page;
use crate::store::{Reached, Work};

/// The longest `detail` in an event or a row. The full text is saved as the row's output.
pub const MAX_DETAIL: usize = 16 * 1024;
/// One event holds at most this much text, and one row at most this much.
const MAX_DELTA: usize = 64 * 1024;
const MAX_TEXT_ROW: usize = 1024 * 1024;
/// What open tool calls and approvals may hold in memory.
const MAX_HELD_BYTES: usize = 64 * 1024 * 1024;
const MAX_HELD: usize = 1_000;
const MAX_ENDED: usize = 10_000;
/// What ADE keeps of one thought.
const MAX_THOUGHT: usize = 256 * 1024;
const THOUGHT_CUT: &str = "\n\n[ADE keeps the first 256 KiB of this]";
/// The verb of the row that says that the agent made the context of its model smaller.
pub const COMPACT: &str = "Compact";
/// Limits of what an app can show as buttons.
const MAX_CHOICES: usize = 20;
const MAX_CHOICE_NAME: usize = 1_000;
const MAX_STEP: usize = 1_000;
/// The summary of a compaction, and the reason why it failed.
const MAX_SUMMARY: usize = 1024 * 1024;
const MAX_REASON: usize = 300;
/// What an agent can show in one turn.
const MAX_IMAGES: usize = 100;
const MAX_IMAGE_BYTES: u64 = 200 * 1024 * 1024;

const UNASKED: &str = "A command ran without a question, because the agent's own settings allow \
                       it. This session has text that other people wrote, so look at what it did";
pub const ONLY_ONCE: &str = "This session has text that other people wrote, so each answer counts only \
                         once";

/// The agent sent more than this server is willing to hold.
#[derive(Debug)]
pub struct TooMuch;

struct Text {
    row_id: String,
    message_id: Option<String>,
    bytes: usize,
}

struct OpenTool {
    id: String,
    row_id: String,
    tool: Tool,
    /// The size of the messages about it.
    bytes: usize,
    /// It is a tool of ADE, whose own row says more.
    hidden: bool,
    /// The agent asked the user for it.
    asked: bool,
    /// When it began, or when the user allowed it.
    since: Instant,
}

/// What the row of a tool call says.
#[derive(PartialEq)]
struct Label {
    verb: &'static str,
    target: String,
    app: Option<ToolOf>,
}

struct Ask {
    row_id: String,
    /// The id of the call that it is about.
    call: String,
    request: Box<RawValue>,
    options: Vec<(String, OptionKind)>,
}

struct OpenQuestion {
    row_id: String,
    request: Box<RawValue>,
    fields: Vec<Field>,
}

/// A row of ADE itself that is open: a secret, or a command. It does not belong to the turn.
struct OwnRow {
    row_id: String,
    /// Nothing while a command runs.
    waits_for: Option<Waiting>,
}

#[derive(Clone, Copy, PartialEq)]
enum Compacting {
    Runs,
    Worked,
    Failed,
    Stopped,
}

/// The newest time that the agent made the context of its model smaller.
struct Compacted {
    id: String,
    row_id: String,
    since: Instant,
    state: Compacting,
    sizes: Compaction,
    /// The next size is the one after it.
    size_follows: bool,
    reason: String,
    summary: String,
    ms: Option<i64>,
    /// More came after its end, and no event has it yet.
    changed: bool,
}

/// What the agent thinks now, or thought last. It is here until the next thought, so that somebody
/// who looks at it can read on while it is saved.
#[derive(Clone, Default)]
pub struct Thinking(Arc<Mutex<Thought>>);

#[derive(Default)]
struct Thought {
    row_id: String,
    text: String,
}

impl Thinking {
    pub fn read(&self, row_id: &str) -> Option<String> {
        let thought = lock(&self.0);
        (thought.row_id == row_id).then(|| thought.text.clone())
    }

    fn start(&self, row_id: String) {
        *lock(&self.0) = Thought {
            row_id,
            text: String::new(),
        };
    }

    fn add(&self, text: &str) {
        let mut thought = lock(&self.0);
        // Only once, because the note makes it longer than that.
        if thought.text.len() > MAX_THOUGHT {
            return;
        }
        let room = MAX_THOUGHT - thought.text.len();
        thought.text.push_str(start_of(text, room));
        if text.len() > room {
            thought.text.push_str(THOUGHT_CUT);
        }
    }
}

/// A request of the agent that is over, with the result to send.
pub struct Closed {
    pub request: Box<RawValue>,
    pub result: Value,
}

#[derive(Default)]
pub struct Transcript {
    folder: String,
    /// The name of ADE's tools in this session.
    tool_server: Option<String>,
    apps: Vec<Entry>,
    /// The session has text that other people wrote.
    guarded: bool,
    /// Calls that the agent asked for before it described them.
    asked: HashSet<u64>,
    /// The user knows that a command of this turn ran without a question.
    told_unasked: bool,
    /// A turn runs.
    working: bool,
    /// How long the agent worked in it, until the last change of the status.
    busy: Duration,
    /// Nothing while it waits for the user.
    busy_since: Option<Instant>,
    text: Option<Text>,
    /// The row of the thought that goes on, and since when.
    thought: Option<(String, Instant)>,
    thinking: Thinking,
    /// When the agent got its message, or when the last thing in the chat happened.
    last: Option<Instant>,
    tools: Vec<OpenTool>,
    asks: Vec<Ask>,
    questions: Vec<OpenQuestion>,
    own: Vec<OwnRow>,
    /// The newest row, if it shows images. More of them can join it.
    gallery: Option<String>,
    plan: Option<(String, Vec<Step>)>,
    /// The ids of the images of this turn, and their size together.
    shown: HashSet<String>,
    shown_bytes: u64,
    /// The turn has more images than that.
    images_left_out: bool,
    /// Something happened that may have changed files, or that the user will look at.
    look: bool,
    compacted: Option<Compacted>,
    /// How many tokens the agent last said that the context has.
    used: Option<i64>,
    /// The tool calls and compactions that have ended, because agents can still send updates about them.
    ended: HashSet<u64>,
    work: Work,
}

impl Transcript {
    /// What must be saved since the last call.
    pub fn take(&mut self) -> Work {
        std::mem::take(&mut self.work)
    }

    pub fn has_open_text(&self) -> bool {
        self.text.is_some()
    }

    /// Something is over as soon as nothing more comes for a moment.
    pub fn waits_for_more(&self) -> bool {
        self.has_open_text()
            || self.thought.is_some()
            || self.compacted.as_ref().is_some_and(|last| last.changed)
    }

    /// The agent makes the context of its model smaller now. It can do that between turns.
    pub fn is_compacting(&self) -> bool {
        let last = self.compacted.as_ref();
        last.is_some_and(|last| last.state == Compacting::Runs)
    }

    /// The agent waits for the user. This does not count the rows of ADE itself.
    pub fn has_open_asks(&self) -> bool {
        !self.asks.is_empty() || !self.questions.is_empty()
    }

    /// Whether it is time to look at the files again. True only once.
    pub fn take_look(&mut self) -> bool {
        std::mem::take(&mut self.look)
    }

    pub fn has_open_rows(&self) -> bool {
        self.has_open_text()
            || self.thought.is_some()
            || self.has_open_asks()
            || !self.tools.is_empty()
            || self.is_compacting()
    }

    /// Where others can read what the agent thinks.
    pub fn set_thinking(&mut self, thinking: Thinking) {
        self.thinking = thinking;
    }

    /// The agent has its message from now on.
    pub fn sent(&mut self) {
        self.last = Some(Instant::now());
    }

    /// Paths inside this folder are shown without it.
    pub fn set_folder(&mut self, folder: String) {
        self.folder = folder;
    }

    /// Calls of these tools get no row.
    pub fn set_tool_server(&mut self, name: String) {
        self.tool_server = Some(name);
    }

    /// The apps that the agent can use, so that their calls get a name that people know.
    pub fn set_apps(&mut self, apps: Vec<Entry>) {
        self.apps = apps;
    }

    /// What the row of a tool call says.
    fn label(&self, tool: &Tool) -> Label {
        // A command must not look like the tool of an app.
        let of_app = (!tool.is_work()).then(|| mcp::app_tool(&self.apps, &[tool.call()]));
        let Some((app, tool)) = of_app.flatten() else {
            return Label {
                verb: tool.verb(),
                target: tool.target(&self.folder),
                app: None,
            };
        };
        let line = |text: &str| visible_line(text).into_owned();
        Label {
            verb: "Use",
            target: line(&format!("{tool} of {}", app.label)),
            app: Some(ToolOf {
                account: app.account.clone(),
                name: line(&app.label),
                tool: line(&tool),
            }),
        }
    }

    /// From now on, no answer counts more than once.
    pub fn guard(&mut self) {
        self.guarded = true;
    }

    /// A message of the user, or of ADE, that starts a turn.
    pub fn user(&mut self, said: &Said) {
        self.say(said);
        self.begin();
    }

    /// A message that the agent reads in the middle of a turn.
    pub fn say(&mut self, said: &Said) {
        self.close_text();
        let row_id = row_id("user");
        self.add(EventBody::User {
            row_id,
            text: said.text.clone(),
            images: said.images.clone(),
            files: said.files.clone(),
            named: said.named.clone(),
            comments: said.comments.clone(),
            from: said.from,
            outside: said.outside.clone(),
        });
    }

    // ---- The status ----

    fn status(&self) -> Status {
        let mut own = self.own.iter().map(|row| row.waits_for);
        if self.waiting().is_some() {
            Status::NeedsYou
        } else if self.working || self.is_compacting() || own.any(|waits_for| waits_for.is_none()) {
            Status::Running
        } else {
            Status::Done
        }
    }

    /// An approval holds up the agent more surely than a question, so it goes first. ADE's own rows
    /// come last, the oldest one first.
    fn waiting(&self) -> Option<Waiting> {
        if !self.asks.is_empty() {
            Some(Waiting::Approval)
        } else if !self.questions.is_empty() {
            Some(Waiting::Question)
        } else {
            self.own.iter().find_map(|row| row.waits_for)
        }
    }

    /// Makes a change, and then tells the new status if it is another one.
    fn change<T>(&mut self, change: impl FnOnce(&mut Self) -> T) -> T {
        let before = self.status();
        let result = change(self);
        self.work.waiting = self.waiting();
        let status = self.status();
        if status != before {
            self.look |= status == Status::NeedsYou;
            self.add(EventBody::Status { status });
        }
        result
    }

    // ---- The rows of ADE itself ----

    /// Opens a row for a secret or a command. `waits_for` is nothing when the command runs already.
    pub fn open_own(&mut self, row_id: String, body: EventBody, waits_for: Option<Waiting>) {
        self.close_text();
        self.change(|this| {
            this.add(body);
            this.own.push(OwnRow { row_id, waits_for });
        });
    }

    /// The open row of this tool of an app. Nothing when there are several, and nobody knows which.
    pub fn app_row(&self, account: &str, name: &str) -> Option<String> {
        let mut same = self.tools.iter().filter(|open| {
            let app = self.label(&open.tool).app;
            app.is_some_and(|app| app.account == account && app.tool == name)
        });
        let only = same.next().filter(|_| same.next().is_none())?;
        Some(only.row_id.clone())
    }

    /// The user answered what this tool waited for. That time is not the time that it took.
    pub fn goes_on(&mut self, row_id: &str) {
        for open in self.tools.iter_mut().filter(|open| open.row_id == row_id) {
            open.since = Instant::now();
        }
    }

    /// The user allowed a command.
    pub fn start_own(&mut self, row_id: &str) {
        self.change(|this| {
            this.add(EventBody::CommandStart {
                row_id: row_id.to_owned(),
            });
            for row in this.own.iter_mut().filter(|row| row.row_id == row_id) {
                row.waits_for = None;
            }
        });
    }

    /// A command on another server went on.
    pub fn went_on(&mut self, body: EventBody) {
        self.add(body);
    }

    /// `body` says how it ended.
    pub fn end_own(&mut self, row_id: &str, body: EventBody) {
        self.change(|this| {
            this.add(body);
            this.own.retain(|row| row.row_id != row_id);
        });
    }

    /// ADE itself does something before or after the work of the agent. Gives the row.
    pub fn begin_step(&mut self, verb: &str, target: &str) -> String {
        self.close_text();
        let row_id = row_id("step");
        self.add(EventBody::ToolStart {
            row_id: row_id.clone(),
            verb: verb.to_owned(),
            target: target.to_owned(),
            app: None,
            compaction: None,
            thought: false,
        });
        row_id
    }

    pub fn end_step(&mut self, row_id: String, done: &Done, how: &str) {
        let ok = done.exit_code == Some(0);
        self.add(EventBody::ToolEnd {
            row_id: row_id.clone(),
            ok,
            result: if ok { "" } else { how }.to_owned(),
            exit_code: done.exit_code.map(i64::from),
            ms: done.ms.and_then(|ms| i64::try_from(ms).ok()),
            preview: preview(&done.output),
            output_bytes: done.output.len() as i64,
            images: Vec::new(),
            compaction: None,
        });
        self.output(row_id, done.output.clone());
    }

    /// The turn that ends now was ended by a limit.
    pub fn reached(&mut self, reached: Reached) {
        self.work.reached = Some(reached);
    }

    /// The turn that begins now goes on after a limit, and no user wanted it at this moment.
    pub fn goes_on_alone(&mut self) {
        self.work.goes_on_alone = true;
    }

    /// The session doesn't go on by itself when its limit ends.
    pub fn end_wait(&mut self) {
        self.work.waits_for_limit = Some(false);
    }

    /// The output of a command, which may have changed files.
    pub fn output(&mut self, row_id: String, output: String) {
        self.work.outputs.push((row_id, output));
        self.look = true;
    }

    /// A page in the chat, which is over as soon as it is there.
    pub fn show_page(&mut self, page: Page) {
        self.close_text();
        let row_id = row_id("page");
        self.add(EventBody::Page {
            row_id: row_id.clone(),
            title: page.title,
            height: page.height,
        });
        self.work.outputs.push((row_id, page.html));
    }

    /// Everything that a card of ADE is about, when the card shows only its start.
    pub fn full_detail(&mut self, row_id: String, detail: String) {
        self.work.outputs.push((row_id, detail));
    }

    /// What the agent has said so far about a tool call that is open.
    pub fn open_call(&self, id: &str) -> Option<Call<'_>> {
        let open = self.tools.iter().find(|open| open.id == id)?;
        Some(open.tool.call())
    }

    /// Every file that a call changes, when the agent says that it only edits files.
    pub fn edits(&self, patch: &ToolPatch) -> Option<Vec<String>> {
        // Without a call before, the chat would have no row for it.
        let known = self.tools.iter().find(|open| open.id == patch.id)?;
        let mut tool = known.tool.clone();
        // It can't first be a command, or about another file, and then ask for this one.
        let mut paths = tool.edits()?;
        tool.change(patch.clone());
        paths.extend(tool.edits()?);
        Some(paths)
    }

    /// Whether a call edits files, or could. A command that the agent calls one is none.
    pub fn may_edit(&self, patch: &ToolPatch) -> bool {
        let known = self.tools.iter().find(|open| open.id == patch.id);
        known.is_none_or(|known| {
            let mut tool = known.tool.clone();
            let before = tool.may_edit();
            tool.change(patch.clone());
            before || tool.may_edit()
        })
    }

    /// The command that a call runs, when it is nothing else.
    pub fn command(&self, patch: &ToolPatch, folder: &str) -> Option<String> {
        // Without a call before, the chat would have no row for it.
        let known = self.tools.iter().find(|open| open.id == patch.id)?;
        let mut tool = known.tool.clone();
        let is_new = tool.is_empty_command();
        let before = tool.command(folder);
        tool.change(patch.clone());
        let now = tool.command(folder)?;
        // It can't first say something else and then ask for this one.
        (is_new || before.as_ref() == Some(&now)).then_some(now)
    }

    fn is_own(&self, tool: &Tool) -> bool {
        let server = self.tool_server.as_deref();
        server.is_some_and(|server| mcp::own_tool(server, &[tool.call()]).is_some())
    }

    /// A turn goes on.
    pub fn works(&self) -> bool {
        self.working
    }

    /// A turn starts.
    pub fn begin(&mut self) {
        self.close_text();
        self.working = true;
        self.plan = None;
        self.shown.clear();
        self.shown_bytes = 0;
        self.images_left_out = false;
        self.asked.clear();
        self.told_unasked = false;
        self.work.turn_starts = true;
        (self.busy, self.busy_since) = (Duration::ZERO, None);
        self.tell_status();
    }

    fn tell_status(&mut self) {
        self.work.waiting = self.waiting();
        let status = self.status();
        self.add(EventBody::Status { status });
    }

    pub fn text(&mut self, text: &str, message_id: Option<String>) {
        if text.is_empty() {
            return;
        }
        let same = self.text.as_ref().is_some_and(|open| {
            let other = open.message_id.is_some() && message_id.is_some();
            open.bytes < MAX_TEXT_ROW && !(other && open.message_id != message_id)
        });
        if !same {
            self.close_text();
        }
        let mut open = self.text.take().unwrap_or_else(|| {
            let row_id = row_id("text");
            self.add(EventBody::TextStart {
                row_id: row_id.clone(),
            });
            Text {
                row_id,
                message_id,
                bytes: 0,
            }
        });
        open.bytes += text.len();
        let mut rest = text;
        while !rest.is_empty() {
            let (piece, after) = rest.split_at(start_of(rest, MAX_DELTA).len());
            rest = after;
            self.add(EventBody::TextDelta {
                row_id: open.row_id.clone(),
                // SQLite would end the text there when it joins the pieces.
                text: piece.replace('\0', "\u{fffd}"),
            });
        }
        self.text = Some(open);
    }

    /// The text comes only with the row's output, so that an app that doesn't show it has no work.
    pub fn thought(&mut self, text: &str) {
        if self.thought.is_none() {
            // Some agents begin with an empty one, which says nothing.
            if text.trim().is_empty() {
                return;
            }
            self.close_text();
            let row_id = row_id("thought");
            let since = self.last.unwrap_or_else(Instant::now);
            self.add(EventBody::ToolStart {
                row_id: row_id.clone(),
                verb: "Think".to_owned(),
                target: String::new(),
                app: None,
                compaction: None,
                thought: true,
            });
            self.thinking.start(row_id.clone());
            self.thought = Some((row_id, since));
        }
        self.thinking.add(text);
    }

    fn close_thought(&mut self) {
        let Some((row_id, since)) = self.thought.take() else {
            return;
        };
        let text = self.thinking.read(&row_id).unwrap_or_default();
        self.add(EventBody::ToolEnd {
            row_id: row_id.clone(),
            ok: true,
            result: String::new(),
            exit_code: None,
            ms: i64::try_from(since.elapsed().as_millis()).ok(),
            preview: String::new(),
            output_bytes: text.len() as i64,
            images: Vec::new(),
            compaction: None,
        });
        self.work.outputs.push((row_id, text));
    }

    /// Closes what the agent writes or thinks, because something else follows.
    pub fn close_text(&mut self) {
        self.close_thought();
        if let Some(Text { row_id, .. }) = self.text.take() {
            self.add(EventBody::TextEnd { row_id });
        }
        if let Some(last) = self.compacted.take_if(|last| last.changed) {
            self.end_compacted(last);
        }
    }

    // ---- Compacting ----

    /// The agent says how many tokens are in the context. Some say 0 when they don't know it.
    pub fn context(&mut self, used: u64) {
        let Some(used) = i64::try_from(used).ok().filter(|used| *used > 0) else {
            return;
        };
        self.used = Some(used);
        let Some(last) = &mut self.compacted else {
            return;
        };
        let smaller = last.sizes.before.is_some_and(|before| used < before);
        if last.state == Compacting::Runs {
            if smaller {
                last.sizes.after = Some(used);
                last.size_follows = false;
            }
        } else if std::mem::take(&mut last.size_follows) && smaller {
            last.sizes.after = Some(used);
            last.changed = true;
            self.close_text();
        }
    }

    pub fn compact(&mut self, patch: CompactionPatch) {
        if !self.is_compacted(&patch.id) {
            return;
        }
        self.change(|this| {
            let Some(mut last) = this.compacted.take() else {
                return;
            };
            if let Some(summary) = patch.summary {
                last.summary = start_of(&summary, MAX_SUMMARY).to_owned();
                last.changed = true;
            }
            if let Some(reason) = patch.error {
                last.reason = shorten(visible_line(reason.trim()).into_owned(), MAX_REASON);
            }
            // Other words are from a newer version of ACP, and it goes on.
            let state = match patch.status.as_deref() {
                Some("completed") => Compacting::Worked,
                Some("failed") => Compacting::Failed,
                Some("cancelled") => Compacting::Stopped,
                _ => last.state,
            };
            if state == last.state {
                last.changed &= state != Compacting::Runs;
                this.compacted = Some(last);
                return;
            }
            if last.state == Compacting::Runs {
                last.ms = i64::try_from(last.since.elapsed().as_millis()).ok();
            }
            last.state = state;
            this.end_compacted(last);
        });
    }

    pub fn compact_text(&mut self, id: &str, text: &str) {
        if !self.is_compacted(id) {
            return;
        }
        if let Some(last) = &mut self.compacted {
            let room = MAX_SUMMARY - last.summary.len();
            last.summary.push_str(start_of(text, room));
            last.changed = last.state != Compacting::Runs;
        }
    }

    /// Makes this compaction the newest one. False when a newer one has followed already.
    fn is_compacted(&mut self, id: &str) -> bool {
        if self.compacted.as_ref().is_some_and(|last| last.id == id) {
            return true;
        }
        // Apart from the ids of tools.
        let known = short(&format!("compaction {id}"));
        if self.ended.contains(&known) {
            return false;
        }
        self.change(|this| {
            this.stop_compacting();
            this.close_text();
            if this.ended.len() > MAX_ENDED {
                this.ended.clear();
            }
            this.ended.insert(known);
            let row_id = row_id("compaction");
            let sizes = Compaction {
                before: this.used,
                ..Compaction::default()
            };
            this.add(EventBody::ToolStart {
                row_id: row_id.clone(),
                verb: COMPACT.to_owned(),
                target: "context".to_owned(),
                app: None,
                compaction: Some(sizes),
                thought: false,
            });
            this.compacted = Some(Compacted {
                id: id.to_owned(),
                row_id,
                since: Instant::now(),
                state: Compacting::Runs,
                sizes,
                size_follows: true,
                reason: String::new(),
                summary: String::new(),
                ms: None,
                changed: false,
            });
        });
        true
    }

    /// Nobody goes on with it, as far as ADE knows.
    pub fn stop_compacting(&mut self) {
        if !self.is_compacting() {
            return;
        }
        self.change(|this| {
            if let Some(mut last) = this.compacted.take() {
                last.state = Compacting::Stopped;
                last.ms = i64::try_from(last.since.elapsed().as_millis()).ok();
                this.end_compacted(last);
            }
        });
    }

    /// Says how it ended, and what came later.
    fn end_compacted(&mut self, mut last: Compacted) {
        last.changed = false;
        let sizes = last.sizes.before.zip(last.sizes.after);
        let result = match last.state {
            Compacting::Failed if last.reason.is_empty() => "failed".to_owned(),
            Compacting::Failed => last.reason.clone(),
            Compacting::Stopped => "stopped".to_owned(),
            _ => sizes.map_or(String::new(), |(before, after)| {
                format!("{} → {}", thousands(before), thousands(after))
            }),
        };
        last.sizes.stopped = last.state == Compacting::Stopped;
        self.add(EventBody::ToolEnd {
            row_id: last.row_id.clone(),
            ok: last.state == Compacting::Worked,
            result,
            exit_code: None,
            ms: last.ms,
            preview: preview(&last.summary),
            output_bytes: last.summary.len() as i64,
            images: Vec::new(),
            compaction: Some(last.sizes),
        });
        let output = (last.row_id.clone(), last.summary.clone());
        self.work.outputs.push(output);
        self.compacted = Some(last);
    }

    /// Nothing more of these can be shown in this turn.
    pub fn leaves_images_out(&self) -> bool {
        self.images_left_out
    }

    /// Counts an image of the agent. False when it is one too many, which the user reads once.
    pub fn take_image(&mut self, image: &Image) -> bool {
        if self.shown.contains(&image.id) {
            return true;
        }
        let bytes = self.shown_bytes + image.bytes;
        if self.shown.len() >= MAX_IMAGES || bytes > MAX_IMAGE_BYTES {
            self.images_left_out = true;
            self.notice(
                Level::Info,
                "The agent sent more images than ADE shows for one message. The rest is left out",
            );
            return false;
        }
        self.shown.insert(image.id.clone());
        self.shown_bytes = bytes;
        self.work.images.push(image.clone());
        true
    }

    /// Shows an image in a message of the agent.
    pub fn image(&mut self, image: Image) {
        self.close_text();
        let gallery = self.gallery.take().unwrap_or_else(|| row_id("images"));
        self.add(EventBody::Image {
            row_id: gallery.clone(),
            index: 0,
            image,
        });
        self.gallery = Some(gallery);
    }

    /// Takes over the whole plan of the turn.
    pub fn plan(&mut self, mut entries: Vec<Step>) {
        for entry in &mut entries {
            entry.text = shorten(visible_line(entry.text.trim()).into_owned(), MAX_STEP);
        }
        let same = match &self.plan {
            Some((_, before)) => *before == entries,
            None => entries.is_empty(),
        };
        if same || !self.working {
            return;
        }
        let row_id = match self.plan.take() {
            Some((row_id, _)) => row_id,
            None => {
                self.close_text();
                row_id("plan")
            }
        };
        self.add(EventBody::Plan {
            row_id: row_id.clone(),
            index: 0,
            entries: entries.clone(),
        });
        self.plan = Some((row_id, entries));
    }

    /// `bytes` is the size of the message.
    pub fn tool(&mut self, mut patch: ToolPatch, new: bool, bytes: usize) -> Result<(), TooMuch> {
        let status = patch.status.take();
        let last_content = patch.content.is_some();
        let position = self.tools.iter().position(|open| open.id == patch.id);
        let open = match position {
            Some(position) => {
                let mut open = self.tools.remove(position);
                // Pieces of output come often, and never change these.
                let described = patch.name.is_some()
                    || patch.title.is_some()
                    || patch.kind.is_some()
                    || patch.paths.is_some()
                    || patch.input.is_some()
                    || patch.content.is_some()
                    || open.hidden;
                let before = described.then(|| self.label(&open.tool));
                open.tool.change(patch);
                open.bytes = open.bytes.max(bytes);
                if open.hidden {
                    // It was not what it seemed to be.
                    if !self.is_own(&open.tool) {
                        open.hidden = false;
                        self.start_tool(&open);
                    }
                } else if let Some(before) = before
                    && let label = self.label(&open.tool)
                    && before != label
                {
                    self.add(EventBody::ToolUpdate {
                        row_id: open.row_id.clone(),
                        verb: label.verb.to_owned(),
                        target: label.target,
                        app: label.app,
                    });
                }
                open
            }
            // Some agents first mention a tool in an update, when it is already done.
            None if new || (patch.title.is_some() && !self.ended.contains(&short(&patch.id))) => {
                self.close_text();
                let mut open = OpenTool {
                    id: std::mem::take(&mut patch.id),
                    row_id: row_id("tool"),
                    tool: Tool::default(),
                    bytes,
                    hidden: false,
                    asked: false,
                    since: Instant::now(),
                };
                open.asked = self.asked.remove(&short(&open.id));
                open.tool.change(patch);
                open.hidden = self.is_own(&open.tool);
                if !open.hidden {
                    self.start_tool(&open);
                }
                open
            }
            // A late word about a tool that has ended.
            None => return Ok(()),
        };
        match status.as_deref() {
            Some(status @ ("completed" | "failed")) => {
                self.end_tool(&open, status == "completed", last_content);
            }
            _ => {
                let at = position.unwrap_or(self.tools.len());
                self.tools.insert(at, open);
            }
        }
        self.check_held()
    }

    fn start_tool(&mut self, open: &OpenTool) {
        let label = self.label(&open.tool);
        self.add(EventBody::ToolStart {
            row_id: open.row_id.clone(),
            verb: label.verb.to_owned(),
            target: label.target,
            app: label.app,
            compaction: None,
            thought: false,
        });
    }

    fn end_tool(&mut self, open: &OpenTool, ok: bool, last_content: bool) {
        if self.ended.len() > MAX_ENDED {
            self.ended.clear();
        }
        self.ended.insert(short(&open.id));
        if open.hidden {
            return;
        }
        self.look |= !matches!(open.tool.verb(), "Read" | "Search" | "Fetch" | "Think");
        let (output, result) = open.tool.end(&self.folder, ok, last_content);
        self.add(EventBody::ToolEnd {
            row_id: open.row_id.clone(),
            ok,
            result,
            exit_code: open.tool.exit_code(),
            ms: i64::try_from(open.since.elapsed().as_millis()).ok(),
            preview: preview(&output),
            output_bytes: output.len() as i64,
            images: open.tool.images(),
            compaction: None,
        });
        self.work.outputs.push((open.row_id.clone(), output));
        let ran = open.tool.verb() == "Run" && (ok || open.tool.exit_code().is_some());
        if self.guarded && ran && !open.asked && !self.told_unasked {
            self.told_unasked = true;
            self.notice(Level::Error, UNASKED);
        }
    }

    fn check_held(&self) -> Result<(), TooMuch> {
        let bytes: usize = self
            .tools
            .iter()
            .map(|open| open.bytes + open.tool.streamed_bytes())
            .sum();
        let held = self.tools.len() + self.asks.len() + self.questions.len();
        if bytes > MAX_HELD_BYTES || held > MAX_HELD {
            return Err(TooMuch);
        }
        Ok(())
    }

    /// Opens an approval. Gives back the request if it cannot be shown.
    pub fn ask(
        &mut self,
        request: Box<RawValue>,
        permission: Permission,
        bytes: usize,
    ) -> Result<Option<Box<RawValue>>, TooMuch> {
        let Permission { tool, options, .. } = permission;
        self.close_text();
        // Usually the agent has already described the tool, and this repeats or completes it.
        let id = tool.id.clone();
        let mut known = false;
        for open in self.tools.iter_mut().filter(|open| open.id == id) {
            open.asked = true;
            known = true;
        }
        if !known && self.asked.len() < MAX_ENDED {
            self.asked.insert(short(&id));
        }
        let described;
        let tool = if known {
            self.tool(tool, false, bytes)?;
            self.tools
                .iter()
                .find(|open| open.id == id)
                .map(|t| &t.tool)
        } else {
            let mut only = Tool::default();
            only.change(tool);
            described = only;
            Some(&described)
        };

        let choices: Vec<Choice> = options
            .into_iter()
            .map(|mut option| {
                // Nobody but ADE can promise this.
                if option.kind == OptionKind::AllowSession {
                    option.kind = OptionKind::AllowAlways;
                }
                option
            })
            .filter(|option| !(self.guarded && option.kind == OptionKind::AllowAlways))
            .map(|option| Choice {
                id: option.option_id,
                name: visible_line(&option.name).into_owned(),
                kind: option.kind,
            })
            .collect();
        let unclear = choices.iter().enumerate().any(|(index, choice)| {
            choice.name.len() > MAX_CHOICE_NAME
                || choice.id.len() > MAX_CHOICE_NAME
                || choices[..index].iter().any(|other| other.id == choice.id)
        });
        let (Some(tool), false, 1..=MAX_CHOICES) = (tool, unclear, choices.len()) else {
            self.notice(
                Level::Error,
                "The agent asked for an approval that ADE cannot show, so it was refused",
            );
            return Ok(Some(request));
        };

        let full = tool.detail(&self.folder);
        let row_id = row_id("ask");
        let options = choices.iter();
        let options = options.map(|choice| (choice.id.clone(), choice.kind));
        let options = options.collect();
        let event = EventBody::Ask {
            row_id: row_id.clone(),
            title: tool.heading(&self.folder),
            detail: start_of(&full, MAX_DETAIL).to_owned(),
            detail_bytes: full.len() as i64,
            options: choices,
            tool: self
                .tools
                .iter()
                .find(|open| open.id == id && !open.hidden)
                .map(|open| open.row_id.clone()),
        };
        self.change(|this| {
            this.add(event);
            this.work.outputs.push((row_id.clone(), full));
            this.asks.push(Ask {
                row_id,
                call: id,
                request,
                options,
            });
        });
        self.check_held()?;
        Ok(None)
    }

    pub fn question(&mut self, request: Box<RawValue>, question: Question) -> Result<(), TooMuch> {
        self.close_text();
        let row_id = row_id("question");
        self.change(|this| {
            this.add(EventBody::Question {
                row_id: row_id.clone(),
                message: question.message,
                fields: question.fields.clone(),
            });
            this.questions.push(OpenQuestion {
                row_id,
                request,
                fields: question.fields,
            });
        });
        self.check_held()
    }

    /// Accepts the user's reply to a question. Without content, the user declined. An error is for
    /// the user to read, and leaves the question open.
    pub fn reply(&mut self, row_id: &str, content: Option<Content>) -> Result<Closed, String> {
        let position = self
            .questions
            .iter()
            .position(|question| question.row_id == row_id)
            .ok_or("This question is no longer open")?;
        Ok(match content {
            Some(content) => {
                let answer = questions::check(&self.questions[position].fields, content)?;
                let request = self.end_question(position, Reply::Answered, Some(answer.content));
                let result = json!({ "action": "accept", "content": answer.for_agent });
                Closed { request, result }
            }
            None => Closed {
                request: self.end_question(position, Reply::Declined, None),
                result: json!({ "action": "decline" }),
            },
        })
    }

    fn end_question(
        &mut self,
        position: usize,
        result: Reply,
        content: Option<Content>,
    ) -> Box<RawValue> {
        self.change(|this| {
            let question = this.questions.remove(position);
            this.add(EventBody::QuestionEnd {
                row_id: question.row_id,
                result,
                content,
            });
            question.request
        })
    }

    fn cancel_question(&mut self, position: usize) -> Closed {
        Closed {
            request: self.end_question(position, Reply::Cancelled, None),
            result: no_reply(),
        }
    }

    fn cancel_ask(&mut self, position: usize) -> Closed {
        Closed {
            request: self.end_ask(position, None),
            result: no_answer(),
        }
    }

    /// Accepts an answer, and gives the agent's request that it belongs to.
    pub fn answer(&mut self, row_id: &str, option: &str) -> Result<Box<RawValue>, &'static str> {
        let position = self
            .asks
            .iter()
            .position(|ask| ask.row_id == row_id)
            .ok_or("This approval is no longer open")?;
        let mut options = self.asks[position].options.iter();
        match options.find(|(id, _)| id == option) {
            None => return Err("The agent did not offer this answer"),
            // It was offered before there was such a text.
            Some((_, OptionKind::AllowAlways)) if self.guarded => return Err(ONLY_ONCE),
            Some(_) => {}
        }
        Ok(self.end_ask(position, Some(option.to_owned())))
    }

    /// Closes an approval or question that the agent takes back.
    pub fn withdraw(&mut self, request: &RawValue) -> Option<Closed> {
        let same = |other: &RawValue| other.get() == request.get();
        if let Some(position) = self.asks.iter().position(|ask| same(&ask.request)) {
            return Some(self.cancel_ask(position));
        }
        let position = self.questions.iter().position(|q| same(&q.request))?;
        Some(self.cancel_question(position))
    }

    /// Closes every approval and question. The agent must still get the results.
    pub fn cancel_asks(&mut self) -> Vec<Closed> {
        let mut closed = Vec::new();
        while !self.asks.is_empty() {
            closed.push(self.cancel_ask(0));
        }
        while !self.questions.is_empty() {
            closed.push(self.cancel_question(0));
        }
        closed
    }

    fn end_ask(&mut self, position: usize, answer: Option<String>) -> Box<RawValue> {
        self.change(|this| {
            let ask = this.asks.remove(position);
            // The time that it waited for the user is not the time that it took.
            for open in this.tools.iter_mut().filter(|open| open.id == ask.call) {
                open.since = Instant::now();
            }
            this.add(EventBody::AskEnd {
                row_id: ask.row_id,
                answer,
            });
            ask.request
        })
    }

    pub fn notice(&mut self, level: Level, text: impl Into<String>) {
        self.notice_with(level, text, None);
    }

    fn notice_with(&mut self, level: Level, text: impl Into<String>, action: Option<Action>) {
        self.close_text();
        self.add(EventBody::Notice {
            row_id: row_id("notice"),
            level,
            text: text.into(),
            action,
        });
    }

    /// Ends the turn: closes every open row, adds the notice, and sets the status to `done`. Gives
    /// what the agent still waits for, if it lives on.
    pub fn finish(&mut self, notice: Option<(Level, String, Option<Action>)>) -> Vec<Closed> {
        self.close_text();
        let mut closed = Vec::new();
        for ask in std::mem::take(&mut self.asks) {
            self.add(EventBody::AskEnd {
                row_id: ask.row_id,
                answer: None,
            });
            closed.push(Closed {
                request: ask.request,
                result: no_answer(),
            });
        }
        for question in std::mem::take(&mut self.questions) {
            self.add(EventBody::QuestionEnd {
                row_id: question.row_id,
                result: Reply::Cancelled,
                content: None,
            });
            closed.push(Closed {
                request: question.request,
                result: no_reply(),
            });
        }
        for open in std::mem::take(&mut self.tools) {
            self.end_tool(&open, false, false);
        }
        if let Some((level, text, action)) = notice {
            self.notice_with(level, text, action);
        }
        self.work.turn_ends = self.working;
        self.working = false;
        self.look = true;
        self.tell_status();
        closed
    }

    /// How long the agent worked in this turn. The time when it waited for the user doesn't count.
    pub fn busy(&self) -> Duration {
        self.busy
            + self
                .busy_since
                .map_or(Duration::ZERO, |since| since.elapsed())
    }

    fn add(&mut self, body: EventBody) {
        if let EventBody::Status { status } = body {
            self.busy = self.busy();
            self.busy_since = (status == Status::Running).then(Instant::now);
        }
        if !matches!(body, EventBody::Status { .. }) {
            self.gallery = None;
        }
        self.last = Some(Instant::now());
        self.work.bodies.push(body);
    }
}

/// The result of an approval that nobody answered.
pub fn no_answer() -> Value {
    json!({ "outcome": { "outcome": "cancelled" } })
}

/// The result of a question that nobody answered.
pub fn no_reply() -> Value {
    json!({ "action": "cancel" })
}

/// "367K" or "19.9K".
fn thousands(tokens: i64) -> String {
    let tokens = tokens as f64;
    let short = |value: f64, unit: &str| {
        let digits = usize::from(value < 99.95);
        let text = format!("{value:.digits$}");
        let text = text.strip_suffix(".0").unwrap_or(&text);
        format!("{text}{unit}")
    };
    match tokens {
        ..1_000.0 => format!("{tokens}"),
        ..999_500.0 => short(tokens / 1_000.0, "K"),
        _ => short(tokens / 1_000_000.0, "M"),
    }
}

/// Ids come from the agent and can be long.
fn short(id: &str) -> u64 {
    BuildHasherDefault::<DefaultHasher>::new().hash_one(id)
}

pub fn row_id(kind: &str) -> String {
    format!("{kind}-{}", crate::random_id())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn kinds(transcript: &mut Transcript) -> Vec<String> {
        let bodies = transcript.take().bodies;
        let kind = |body| {
            serde_json::to_value(body).unwrap()["kind"]
                .as_str()
                .map(str::to_owned)
        };
        bodies.iter().filter_map(kind).collect()
    }

    fn patch(id: &str, status: &str) -> ToolPatch {
        ToolPatch {
            id: id.into(),
            title: Some("Look around".into()),
            status: Some(status.into()),
            ..ToolPatch::default()
        }
    }

    #[test]
    fn rows_should_keep_the_order_of_text_and_tools() {
        let mut transcript = Transcript::default();
        transcript.text("a", Some("1".into()));
        transcript.text("b", Some("1".into()));
        transcript.text("c", Some("2".into()));
        transcript.tool(patch("x", "pending"), true, 10).unwrap();
        transcript.tool(patch("x", "completed"), false, 10).unwrap();
        // Late.
        transcript.tool(patch("x", "completed"), false, 10).unwrap();
        transcript.text("d", None);
        // First mentioned when it is done.
        transcript.tool(patch("y", "completed"), false, 10).unwrap();
        transcript.finish(None);
        let expected = "text_start text_delta text_delta text_end text_start text_delta text_end \
                        tool_start tool_end text_start text_delta text_end \
                        tool_start tool_end status";
        assert_eq!(kinds(&mut transcript).join(" "), expected);
    }

    #[test]
    fn an_agent_should_not_offer_an_answer_that_only_ade_can_promise() {
        let mut transcript = Transcript::default();
        let permission = Permission {
            session: "s".into(),
            tool: patch("x", "pending"),
            options: vec![crate::acp::PermissionOption {
                option_id: "a".into(),
                name: "Allow in this session".into(),
                kind: OptionKind::AllowSession,
            }],
        };
        let request = RawValue::from_string("1".into()).unwrap();
        assert!(transcript.ask(request, permission, 10).unwrap().is_none());
        let bodies = transcript.take().bodies;
        let kinds = bodies.iter().find_map(|body| match body {
            EventBody::Ask { options, .. } => Some(options.iter().map(|option| option.kind)),
            _ => None,
        });
        assert_eq!(
            kinds.unwrap().collect::<Vec<_>>(),
            [OptionKind::AllowAlways]
        );
    }

    #[test]
    fn long_text_should_be_split_without_losing_a_character() {
        let mut transcript = Transcript::default();
        let long = "é日👋".repeat(100_000);
        transcript.text(&long, None);
        transcript.text("next", None);
        let bodies = transcript.take().bodies;
        let mut joined = String::new();
        for body in &bodies {
            if let EventBody::TextDelta { text, .. } = body {
                assert!(text.len() <= MAX_DELTA);
                joined.push_str(text);
            }
        }
        assert_eq!(joined, format!("{long}next"));
    }

    #[test]
    fn images_that_follow_each_other_should_share_a_row_up_to_the_limit() {
        let image = |id: usize| Image {
            id: id.to_string(),
            kind: crate::model::ImageKind::Png,
            width: 1,
            height: 1,
            bytes: 1,
            name: "a.png".into(),
        };
        let mut transcript = Transcript::default();
        transcript.begin();
        transcript.image(image(1));
        transcript.image(image(2));
        transcript.text("a", None);
        transcript.image(image(3));
        let rows: Vec<_> = transcript
            .take()
            .bodies
            .into_iter()
            .filter_map(|body| match body {
                EventBody::Image { row_id, .. } => Some(row_id),
                _ => None,
            })
            .collect();
        assert!(rows[0] == rows[1] && rows[1] != rows[2]);

        for id in 0..MAX_IMAGES {
            assert!(transcript.take_image(&image(id)));
        }
        // The same one again is not another one.
        assert!(transcript.take_image(&image(0)));
        assert!(!transcript.leaves_images_out());
        assert!(!transcript.take_image(&image(MAX_IMAGES)));
        assert!(transcript.leaves_images_out());
        assert_eq!(kinds(&mut transcript), ["notice"]);
    }

    #[test]
    fn open_tools_should_have_a_limit() {
        let mut transcript = Transcript::default();
        let big = 30 * 1024 * 1024;
        transcript.tool(patch("1", "pending"), true, big).unwrap();
        transcript.tool(patch("2", "pending"), true, big).unwrap();
        assert!(transcript.tool(patch("3", "pending"), true, big).is_err());
    }
}
