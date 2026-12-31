//! Turns the updates of an agent into events and rows. It knows which rows are open, and which
//! approvals wait. It sends nothing itself.

use std::collections::HashSet;
use std::hash::{BuildHasher, BuildHasherDefault, DefaultHasher};

use serde_json::value::RawValue;

use crate::acp::{Permission, ToolPatch};
use crate::content::preview;
use crate::describe::{Tool, start_of, visible_line};
use crate::model::{Action, Choice, EventBody, Level, Status};
use crate::store::Work;

/// The longest `detail` in an event or a row. The full text is saved as the row's output.
const MAX_DETAIL: usize = 16 * 1024;
/// One event holds at most this much text, and one row at most this much.
const MAX_DELTA: usize = 64 * 1024;
const MAX_TEXT_ROW: usize = 1024 * 1024;
/// What open tool calls and approvals may hold in memory.
const MAX_HELD_BYTES: usize = 64 * 1024 * 1024;
const MAX_HELD: usize = 1_000;
const MAX_ENDED: usize = 10_000;
/// Limits of what an app can show as buttons.
const MAX_CHOICES: usize = 20;
const MAX_CHOICE_NAME: usize = 1_000;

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
}

struct Ask {
    row_id: String,
    request: Box<RawValue>,
    options: Vec<String>,
}

#[derive(Default)]
pub struct Transcript {
    folder: String,
    /// During a turn, the status after an approval is `running`. Otherwise it is `done`.
    working: bool,
    text: Option<Text>,
    tools: Vec<OpenTool>,
    asks: Vec<Ask>,
    /// The tool calls that have ended, because agents can still send updates about them.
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

    pub fn has_open_asks(&self) -> bool {
        !self.asks.is_empty()
    }

    pub fn has_open_rows(&self) -> bool {
        self.has_open_text() || self.has_open_asks() || !self.tools.is_empty()
    }

    /// Paths inside this folder are shown without it.
    pub fn set_folder(&mut self, folder: String) {
        self.folder = folder;
    }

    pub fn user(&mut self, text: String) {
        self.close_text();
        let row_id = row_id("user");
        self.add(EventBody::User { row_id, text });
        self.begin();
    }

    /// A turn starts.
    pub fn begin(&mut self) {
        self.close_text();
        self.working = true;
        self.add(EventBody::Status {
            status: Status::Running,
        });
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

    pub fn close_text(&mut self) {
        if let Some(Text { row_id, .. }) = self.text.take() {
            self.add(EventBody::TextEnd { row_id });
        }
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
                let described = patch.title.is_some()
                    || patch.kind.is_some()
                    || patch.paths.is_some()
                    || patch.input.is_some();
                let label = |tool: &Tool| (tool.verb(), tool.target(&self.folder));
                let before = described.then(|| label(&open.tool));
                open.tool.change(patch);
                open.bytes = open.bytes.max(bytes);
                if let Some(before) = before
                    && let (verb, target) = label(&open.tool)
                    && before != (verb, target.clone())
                {
                    self.add(EventBody::ToolUpdate {
                        row_id: open.row_id.clone(),
                        verb: verb.to_owned(),
                        target,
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
                };
                open.tool.change(patch);
                self.add(EventBody::ToolStart {
                    row_id: open.row_id.clone(),
                    verb: open.tool.verb().to_owned(),
                    target: open.tool.target(&self.folder),
                });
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

    fn end_tool(&mut self, open: &OpenTool, ok: bool, last_content: bool) {
        if self.ended.len() > MAX_ENDED {
            self.ended.clear();
        }
        self.ended.insert(short(&open.id));
        let (output, result) = open.tool.end(&self.folder, ok, last_content);
        self.add(EventBody::ToolEnd {
            row_id: open.row_id.clone(),
            ok,
            result,
            preview: preview(&output),
            output_bytes: output.len() as i64,
        });
        self.work.outputs.push((open.row_id.clone(), output));
    }

    fn check_held(&self) -> Result<(), TooMuch> {
        let bytes: usize = self
            .tools
            .iter()
            .map(|open| open.bytes + open.tool.streamed_bytes())
            .sum();
        if bytes > MAX_HELD_BYTES || self.tools.len() + self.asks.len() > MAX_HELD {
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
        let known = self.tools.iter().any(|open| open.id == id);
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
        let options = choices.iter().map(|choice| choice.id.clone()).collect();
        let event = EventBody::Ask {
            row_id: row_id.clone(),
            title: tool.heading(&self.folder),
            detail: start_of(&full, MAX_DETAIL).to_owned(),
            detail_bytes: full.len() as i64,
            options: choices,
        };
        self.add(event);
        self.work.outputs.push((row_id.clone(), full));
        if self.asks.is_empty() {
            self.add(EventBody::Status {
                status: Status::NeedsYou,
            });
        }
        self.asks.push(Ask {
            row_id,
            request,
            options,
        });
        self.check_held()?;
        Ok(None)
    }

    /// Accepts an answer, and gives the agent's request that it belongs to.
    pub fn answer(&mut self, row_id: &str, option: &str) -> Result<Box<RawValue>, &'static str> {
        let position = self
            .asks
            .iter()
            .position(|ask| ask.row_id == row_id)
            .ok_or("This approval is no longer open")?;
        if !self.asks[position].options.iter().any(|id| id == option) {
            return Err("The agent did not offer this answer");
        }
        Ok(self.end_ask(position, Some(option.to_owned())))
    }

    /// Closes an approval that the agent takes back.
    pub fn withdraw(&mut self, request: &RawValue) -> Option<Box<RawValue>> {
        let position = self
            .asks
            .iter()
            .position(|ask| ask.request.get() == request.get())?;
        Some(self.end_ask(position, None))
    }

    /// Closes every approval, and gives the requests that must be answered with `cancelled`.
    pub fn cancel_asks(&mut self) -> Vec<Box<RawValue>> {
        let mut requests = Vec::new();
        while !self.asks.is_empty() {
            requests.push(self.end_ask(0, None));
        }
        requests
    }

    fn end_ask(&mut self, position: usize, answer: Option<String>) -> Box<RawValue> {
        let ask = self.asks.remove(position);
        self.add(EventBody::AskEnd {
            row_id: ask.row_id,
            answer,
        });
        if self.asks.is_empty() {
            let status = if self.working {
                Status::Running
            } else {
                Status::Done
            };
            self.add(EventBody::Status { status });
        }
        ask.request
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

    /// Ends the turn: closes every open row, adds the notice, and sets the status to `done`.
    pub fn finish(&mut self, notice: Option<(Level, String, Option<Action>)>) {
        self.close_text();
        for ask in std::mem::take(&mut self.asks) {
            self.add(EventBody::AskEnd {
                row_id: ask.row_id,
                answer: None,
            });
        }
        for open in std::mem::take(&mut self.tools) {
            self.end_tool(&open, false, false);
        }
        if let Some((level, text, action)) = notice {
            self.notice_with(level, text, action);
        }
        self.working = false;
        self.add(EventBody::Status {
            status: Status::Done,
        });
    }

    fn add(&mut self, body: EventBody) {
        self.work.bodies.push(body);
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
    fn open_tools_should_have_a_limit() {
        let mut transcript = Transcript::default();
        let big = 30 * 1024 * 1024;
        transcript.tool(patch("1", "pending"), true, big).unwrap();
        transcript.tool(patch("2", "pending"), true, big).unwrap();
        assert!(transcript.tool(patch("3", "pending"), true, big).is_err());
    }
}
