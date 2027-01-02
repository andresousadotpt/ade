//! The messages of the Agent Client Protocol, version 1, that this server uses: one JSON-RPC
//! message on each line. The names come from the official schema:
//! <https://agentclientprotocol.com/protocol/v1/schema>.
//!
//! This is written by hand. The `agent-client-protocol` crate (5.10.0) reads lines and queues
//! messages without any limit, and it had several breaking releases in 2026. This server needs
//! strict limits and a small part of the protocol.
//!
//! Everything here comes from the agent, so nothing here is trusted.

use serde::de::{DeserializeOwned, IgnoredAny};
use serde::{Deserialize, Deserializer};
use serde_json::value::RawValue;
use serde_json::{Value, json};
use tokio::io::{AsyncBufReadExt, AsyncRead, BufReader};

use crate::describe::{self, visible_line};
use crate::mcp::Call;
use crate::methods::{self, SignedIn};
use crate::model::{AgentCommand, Image, Step, StepStatus};

/// The longest message that an agent may send.
const MAX_MESSAGE: usize = 32 * 1024 * 1024;
/// How many steps of a plan are shown.
const MAX_STEPS: usize = 100;

pub const AUTH_REQUIRED: i64 = -32_000;
/// A plan or a budget is used up. A draft: <https://agentclientprotocol.com/rfds/quotas-and-limits>
pub const QUOTA_EXCEEDED: i64 = -32_003;
pub const INVALID_PARAMS: i64 = -32_602;
pub const METHOD_NOT_FOUND: i64 = -32_601;

/// Why no more messages can be read from an agent.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Broken {
    /// The process has ended, or closed its output.
    Gone,
    TooLarge,
    Unreadable,
}

/// Splits output into lines, with a limit on the length of each.
pub struct Lines<R> {
    reader: BufReader<R>,
    line: Vec<u8>,
}

impl<R: AsyncRead + Unpin> Lines<R> {
    pub fn new(reader: R) -> Self {
        Self {
            reader: BufReader::with_capacity(64 * 1024, reader),
            line: Vec::new(),
        }
    }

    /// The next line. Nothing is lost when the caller stops waiting and calls again.
    pub async fn next(&mut self) -> Result<Vec<u8>, Broken> {
        loop {
            let bytes = self.reader.fill_buf().await.map_err(|_| Broken::Gone)?;
            if bytes.is_empty() {
                return Err(Broken::Gone);
            }
            let end = bytes.iter().position(|&byte| byte == b'\n');
            let part = &bytes[..end.unwrap_or(bytes.len())];
            if self.line.len() + part.len() > MAX_MESSAGE {
                return Err(Broken::TooLarge);
            }
            self.line.extend_from_slice(part);
            let used = part.len() + usize::from(end.is_some());
            self.reader.consume(used);
            if end.is_some() {
                return Ok(std::mem::take(&mut self.line));
            }
        }
    }
}

/// No `Debug`: some of these are private.
pub enum Message {
    Response {
        id: i64,
        result: Result<Box<RawValue>, RpcError>,
    },
    /// Something that happened in a session.
    Update { session: String, update: Update },
    /// `session/request_permission`.
    Permission { id: Box<RawValue>, ask: Permission },
    /// `elicitation/create`: a form for the user, or a link to open.
    Elicitation { id: Box<RawValue>, ask: Elicitation },
    /// `elicitation/complete`, with the agent's id of the question.
    LinkDone { id: String },
    /// `auth/status_update`.
    AuthStatus(SignedIn),
    /// The agent no longer needs the answer to this request.
    Withdrawn { id: Box<RawValue> },
    /// A request that gets an error as its answer.
    Refused { id: Box<RawValue>, code: i64 },
    /// Something that this server does not use.
    Other,
}

#[derive(Debug, Default, Deserialize)]
pub struct RpcError {
    pub code: i64,
    #[serde(default)]
    pub message: String,
    /// It may have any shape.
    #[serde(default)]
    data: Option<Box<RawValue>>,
}

impl RpcError {
    /// When the limit ends that this is about, in milliseconds, if the agent said so.
    pub fn resets_at(&self) -> Option<i64> {
        let data = self.data.as_ref()?;
        let data: Value = serde_json::from_str(data.get()).ok()?;
        let at: jiff::Timestamp = data["resetsAt"].as_str()?.parse().ok()?;
        Some(at.as_millisecond())
    }
}

/// How many commands an agent may have, and how long their names and texts may be.
/// How long the name of a point in the memory of an agent can be.
const MAX_POINT: usize = 1024;
const MAX_COMMANDS: usize = 200;
const MAX_COMMAND_NAME: usize = 100;
const MAX_COMMAND_TEXT: usize = 300;

#[derive(Debug)]
pub enum Update {
    Text {
        text: String,
        message_id: Option<String>,
    },
    /// What the agent thinks.
    Thought(String),
    /// An image in a message.
    Picture {
        picture: Picture,
        message_id: Option<String>,
    },
    /// The whole plan, which replaces the one before.
    Plan(Vec<Step>),
    /// `new` for `tool_call`, otherwise `tool_call_update`.
    Tool {
        patch: ToolPatch,
        new: bool,
    },
    Mode(String),
    /// The complete commands that the agent knows.
    Commands(Vec<AgentCommand>),
    /// The agent's own name for the session.
    Title(String),
    /// The complete options of the session.
    Settings(Settings),
    /// What one or more calls of a model used, and the model when the agent knows it.
    Tokens {
        model: Option<String>,
        usage: Usage,
    },
    /// The cost of the whole session until now, and how many tokens are in the context.
    State {
        cost: Option<Cost>,
        used: Option<u64>,
    },
    Compaction(CompactionPatch),
    /// More of the summary.
    CompactionText {
        id: String,
        text: String,
    },
    /// The agent can make a new session that knows what this one knows now, from this point.
    Point(String),
    Other,
}

/// The agent makes the context of its model smaller. Missing parts stay as they were.
#[derive(Debug, Default)]
pub struct CompactionPatch {
    pub id: String,
    pub status: Option<String>,
    /// The whole summary until now.
    pub summary: Option<String>,
    pub error: Option<String>,
}

/// Counts of tokens. This is a draft of ACP, so each part can be missing.
#[derive(Debug, Default, Clone, Copy, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Usage {
    pub total_tokens: Option<u64>,
    pub input_tokens: Option<u64>,
    pub output_tokens: Option<u64>,
    pub cached_read_tokens: Option<u64>,
    pub cached_write_tokens: Option<u64>,
    pub thought_tokens: Option<u64>,
}

#[derive(Debug, Deserialize)]
pub struct Cost {
    pub amount: f64,
    pub currency: String,
}

/// The parts of a tool call that a message sets. Missing parts stay as they were.
#[derive(Debug, Default, Clone)]
pub struct ToolPatch {
    pub id: String,
    /// The agent's own name of the tool. This is not in ACP, but some agents send it.
    pub name: Option<String>,
    pub title: Option<String>,
    pub kind: Option<String>,
    pub status: Option<String>,
    pub content: Option<Vec<ToolContent>>,
    pub paths: Option<Vec<String>>,
    pub input: Option<Box<RawValue>>,
    /// More output of a command. This is not in ACP, but a common habit: some agents send command
    /// output only this way, in `_meta`, even to a client that did not ask for it.
    pub streamed: Option<String>,
    /// The exit code of a command, from the same place.
    pub exit_code: Option<i64>,
}

/// An image as an agent sends it: its data as Base64, or only the place of its file.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pub data: Option<String>,
    pub uri: Option<String>,
    name: Option<String>,
}

impl Picture {
    /// What to call it, as the agent wrote it.
    pub fn name(&self) -> String {
        let uri = self.uri.as_ref().filter(|uri| !uri.starts_with("data:"));
        let name = self.name.as_ref().filter(|name| !name.is_empty()).or(uri);
        name.cloned().unwrap_or_default()
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ToolContent {
    Text(String),
    /// Not looked at yet.
    Picture(Picture),
    Image(Image),
    Diff {
        path: String,
        old: Option<String>,
        new: String,
    },
}

impl ToolPatch {
    /// What the agent says here that it calls.
    pub fn call(&self) -> Call<'_> {
        let mut content = self.content.iter().flatten();
        Call {
            names: [self.name.as_deref(), self.title.as_deref()],
            input: self.input.as_deref(),
            changes_files: content.any(|content| matches!(content, ToolContent::Diff { .. })),
        }
    }
}

#[derive(Debug)]
pub struct Permission {
    pub session: String,
    pub tool: ToolPatch,
    pub options: Vec<PermissionOption>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PermissionOption {
    pub option_id: String,
    pub name: String,
    pub kind: crate::model::OptionKind,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Elicitation {
    pub mode: String,
    /// Nothing when it belongs to a request, such as a sign-in.
    pub session_id: Option<String>,
    /// The fields of a form, as JSON Schema.
    pub requested_schema: Option<Box<RawValue>>,
    pub url: Option<String>,
    pub elicitation_id: Option<String>,
    #[serde(default)]
    pub message: String,
}

/// Reads one line. An error means that it is not a JSON-RPC message at all. Contents that are
/// new or wrong inside a good message do no harm: updates are skipped and requests are refused.
pub fn read(line: &mut [u8]) -> Result<Message, Broken> {
    #[derive(Deserialize)]
    struct Envelope<'a> {
        id: Option<Box<RawValue>>,
        method: Option<String>,
        #[serde(borrow)]
        params: Option<&'a RawValue>,
        result: Option<Box<RawValue>>,
        error: Option<RpcError>,
    }
    replace_lone_surrogates(line);
    let message: Envelope = serde_json::from_slice(line).map_err(|_| Broken::Unreadable)?;
    let params = message.params.map_or("null", RawValue::get);

    Ok(match (message.method.as_deref(), message.id) {
        (Some("session/request_permission"), Some(id)) => match permission(params) {
            Ok(ask) => Message::Permission { id, ask },
            Err(_) => Message::Refused {
                id,
                code: INVALID_PARAMS,
            },
        },
        (Some("elicitation/create"), Some(id)) => match serde_json::from_str(params) {
            Ok(ask) => Message::Elicitation { id, ask },
            Err(_) => Message::Refused {
                id,
                code: INVALID_PARAMS,
            },
        },
        (Some(_), Some(id)) => Message::Refused {
            id,
            code: METHOD_NOT_FOUND,
        },
        (Some("elicitation/complete"), None) => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Complete {
                elicitation_id: String,
            }
            serde_json::from_str(params).map_or(Message::Other, |done: Complete| {
                Message::LinkDone {
                    id: done.elicitation_id,
                }
            })
        }
        (Some("auth/status_update"), None) => {
            methods::read_status(params).map_or(Message::Other, Message::AuthStatus)
        }
        (Some("session/update"), None) => update(params).unwrap_or(Message::Other),
        (Some("$/cancel_request"), None) => {
            #[derive(Deserialize)]
            #[serde(rename_all = "camelCase")]
            struct Cancel {
                request_id: Box<RawValue>,
            }
            serde_json::from_str(params).map_or(Message::Other, |cancel: Cancel| {
                Message::Withdrawn {
                    id: cancel.request_id,
                }
            })
        }
        (Some(_), None) => Message::Other,
        (None, id) => {
            // An answer. This server numbers its requests, so any other id is not for it.
            let Some(id) = id.and_then(|id| id.get().parse().ok()) else {
                return Ok(Message::Other);
            };
            let result = match (message.error, message.result) {
                (Some(error), _) => Err(error),
                (None, Some(result)) => Ok(result),
                (None, None) => Ok(RawValue::NULL.to_owned()),
            };
            Message::Response { id, result }
        }
    })
}

fn update(params: &str) -> serde_json::Result<Message> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Params<'a> {
        session_id: String,
        #[serde(borrow)]
        update: &'a RawValue,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Kind {
        session_update: String,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Chunk {
        content: Block,
        message_id: Option<String>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Mode {
        current_mode_id: String,
    }
    #[derive(Deserialize)]
    struct Info {
        #[serde(default)]
        title: Option<String>,
    }
    #[derive(Deserialize)]
    struct Calls {
        model: Option<String>,
        usage: Usage,
    }
    #[derive(Deserialize)]
    struct State {
        cost: Option<Cost>,
        used: Option<u64>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Compaction {
        compaction_id: String,
        status: Option<String>,
        // Without it, the summary stays. With `null`, it goes.
        #[serde(default, deserialize_with = "there")]
        summary: Option<Option<Vec<Block>>>,
        #[serde(default)]
        error: Option<Value>,
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct CompactionChunk {
        compaction_id: String,
        content: Block,
    }
    fn there<'de, D: Deserializer<'de>, T: Deserialize<'de>>(
        value: D,
    ) -> Result<Option<Option<T>>, D::Error> {
        Option::deserialize(value).map(Some)
    }
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Cursor {
        cursor_id: String,
        #[serde(default)]
        capabilities: SessionCapabilities,
    }
    let text = |block: Block| match block.read() {
        ToolContent::Text(text) => text,
        _ => String::new(),
    };

    let Params { session_id, update } = serde_json::from_str(params)?;
    let update = update.get();
    let kind: Kind = serde_json::from_str(update)?;
    let update = match kind.session_update.as_str() {
        "agent_thought_chunk" => {
            let Chunk { content, .. } = serde_json::from_str(update)?;
            match content.read() {
                ToolContent::Text(text) => Update::Thought(text),
                _ => Update::Other,
            }
        }
        "agent_message_chunk" => {
            let Chunk {
                content,
                message_id,
            } = serde_json::from_str(update)?;
            match content.read() {
                ToolContent::Picture(picture) => Update::Picture {
                    picture,
                    message_id,
                },
                ToolContent::Text(text) => Update::Text { text, message_id },
                _ => Update::Other,
            }
        }
        "plan" => Update::Plan(plan(update)?),
        "tool_call" | "tool_call_update" => Update::Tool {
            patch: tool(update)?,
            new: kind.session_update == "tool_call",
        },
        "current_mode_update" => {
            Update::Mode(serde_json::from_str::<Mode>(update)?.current_mode_id)
        }
        "session_info_update" => match serde_json::from_str::<Info>(update) {
            Ok(Info { title: Some(title) }) => Update::Title(title),
            _ => Update::Other,
        },
        "available_commands_update" => Update::Commands(commands(update)?),
        "config_option_update" => Update::Settings(serde_json::from_str(update)?),
        // Without these the work still goes on, so one that ADE can't read is no problem.
        "token_usage" => match serde_json::from_str::<Calls>(update) {
            Ok(Calls { model, usage }) => Update::Tokens { model, usage },
            Err(_) => Update::Other,
        },
        "usage_update" => match serde_json::from_str::<State>(update) {
            Ok(State { cost, used }) => Update::State { cost, used },
            Err(_) => Update::Other,
        },
        "compaction_update" => match serde_json::from_str::<Compaction>(update) {
            Ok(said) => Update::Compaction(CompactionPatch {
                id: said.compaction_id,
                status: said.status,
                summary: said.summary.map(|blocks| {
                    let blocks = blocks.unwrap_or_default().into_iter();
                    blocks.map(text).collect()
                }),
                error: said.error.and_then(|error| match error {
                    Value::String(text) => Some(text),
                    other => other["message"].as_str().map(str::to_owned),
                }),
            }),
            Err(_) => Update::Other,
        },
        "compaction_summary_chunk" => match serde_json::from_str::<CompactionChunk>(update) {
            Ok(said) => Update::CompactionText {
                id: said.compaction_id,
                text: text(said.content),
            },
            Err(_) => Update::Other,
        },
        "cursor_update" => match serde_json::from_str::<Cursor>(update) {
            Ok(said) if said.capabilities.fork.is_some() && said.cursor_id.len() <= MAX_POINT => {
                Update::Point(said.cursor_id)
            }
            _ => Update::Other,
        },
        _ => Update::Other,
    };
    Ok(Message::Update {
        session: session_id,
        update,
    })
}

/// A name that does not fit is left out: the app could not send it as the agent wrote it.
fn commands(update: &str) -> serde_json::Result<Vec<AgentCommand>> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Commands {
        #[serde(default)]
        available_commands: Vec<Value>,
    }
    #[derive(Deserialize)]
    struct Known {
        name: String,
        #[serde(default)]
        description: Option<String>,
        #[serde(default)]
        input: Option<Value>,
    }

    let Commands { available_commands } = serde_json::from_str(update)?;
    let line = |text: &str| {
        let words: Vec<_> = text.split_whitespace().collect();
        describe::shorten(
            visible_line(&words.join(" ")).into_owned(),
            MAX_COMMAND_TEXT,
        )
    };
    let known = available_commands.into_iter().filter_map(|command| {
        let command: Known = serde_json::from_value(command).ok()?;
        let name = command.name;
        let fits = !name.is_empty()
            && name.chars().count() <= MAX_COMMAND_NAME
            && !name.contains(char::is_whitespace)
            && visible_line(&name) == name;
        let hint = command
            .input
            .as_ref()
            .and_then(|input| input["hint"].as_str());
        fits.then(|| AgentCommand {
            name,
            description: line(&command.description.unwrap_or_default()),
            hint: hint.map(line).filter(|hint| !hint.is_empty()),
        })
    });
    Ok(known.take(MAX_COMMANDS).collect())
}

fn plan(update: &str) -> serde_json::Result<Vec<Step>> {
    #[derive(Deserialize)]
    struct Plan {
        entries: Vec<Entry>,
    }
    #[derive(Deserialize)]
    struct Entry {
        content: String,
        #[serde(default)]
        status: String,
    }
    let entries = serde_json::from_str::<Plan>(update)?.entries.into_iter();
    Ok(entries
        .take(MAX_STEPS)
        .map(|entry| Step {
            text: entry.content,
            status: match entry.status.as_str() {
                "in_progress" => StepStatus::InProgress,
                "completed" => StepStatus::Completed,
                _ => StepStatus::Pending,
            },
        })
        .collect())
}

fn permission(params: &str) -> serde_json::Result<Permission> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Params<'a> {
        session_id: String,
        #[serde(borrow)]
        tool_call: &'a RawValue,
        options: Vec<PermissionOption>,
    }
    let params: Params = serde_json::from_str(params)?;
    Ok(Permission {
        session: params.session_id,
        tool: tool(params.tool_call.get())?,
        options: params.options,
    })
}

fn tool(json: &str) -> serde_json::Result<ToolPatch> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Raw<'a> {
        tool_call_id: String,
        #[serde(default, deserialize_with = "text")]
        name: Option<String>,
        title: Option<String>,
        kind: Option<String>,
        status: Option<String>,
        #[serde(borrow)]
        content: Option<Vec<&'a RawValue>>,
        locations: Option<Vec<Location>>,
        raw_input: Option<Box<RawValue>>,
        #[serde(rename = "_meta", borrow)]
        meta: Option<&'a RawValue>,
    }
    #[derive(Deserialize)]
    struct Location {
        path: String,
    }
    #[derive(Default, Deserialize)]
    struct Meta {
        terminal_output: Option<Output>,
        terminal_output_delta: Option<Output>,
        terminal_exit: Option<Exit>,
    }
    #[derive(Deserialize)]
    struct Output {
        data: String,
    }
    #[derive(Deserialize)]
    struct Exit {
        exit_code: Option<i64>,
    }
    /// Something else than a text is no error, because it is not in ACP.
    fn text<'de, D: serde::Deserializer<'de>>(given: D) -> Result<Option<String>, D::Error> {
        let given = Value::deserialize(given)?;
        Ok(given.as_str().map(str::to_owned))
    }
    let raw: Raw = serde_json::from_str(json)?;
    // Its shape is free, so a surprise there is no error.
    let meta: Meta = raw
        .meta
        .and_then(|meta| serde_json::from_str(meta.get()).ok())
        .unwrap_or_default();
    let content = raw.content.map(|items| {
        items
            .into_iter()
            .filter_map(|item| tool_content(item.get()))
            .collect()
    });
    Ok(ToolPatch {
        id: raw.tool_call_id,
        name: raw.name,
        title: raw.title,
        kind: raw.kind,
        status: raw.status,
        content,
        paths: raw
            .locations
            .map(|places| places.into_iter().map(|place| place.path).collect()),
        input: raw.raw_input,
        streamed: meta
            .terminal_output_delta
            .or(meta.terminal_output)
            .map(|output| output.data),
        exit_code: meta.terminal_exit.and_then(|exit| exit.exit_code),
    })
}

/// Skips kinds that this server does not show.
fn tool_content(json: &str) -> Option<ToolContent> {
    #[derive(Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Raw {
        #[serde(rename = "type")]
        kind: String,
        content: Option<Block>,
        path: Option<String>,
        old_text: Option<String>,
        new_text: Option<String>,
    }
    let raw: Raw = serde_json::from_str(json).ok()?;
    match raw.kind.as_str() {
        "content" => Some(raw.content?.read()),
        "diff" => Some(ToolContent::Diff {
            path: raw.path?,
            old: raw.old_text,
            new: raw.new_text.unwrap_or_default(),
        }),
        _ => None,
    }
}

/// A piece of content.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Block {
    #[serde(rename = "type")]
    kind: String,
    text: Option<String>,
    data: Option<String>,
    uri: Option<String>,
    name: Option<String>,
    mime_type: Option<String>,
    resource: Option<Resource>,
}

/// A file inside a message.
#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Resource {
    uri: Option<String>,
    mime_type: Option<String>,
    blob: Option<String>,
    text: Option<String>,
}

impl Block {
    fn read(self) -> ToolContent {
        let picture = |data: Option<String>, uri, name| {
            ToolContent::Picture(Picture {
                data: data.filter(|data| !data.is_empty()),
                uri,
                name,
            })
        };
        match (self.kind.as_str(), self.text, self.uri, self.resource) {
            ("text", Some(text), ..) => ToolContent::Text(text),
            ("image", _, uri, _) => picture(self.data, uri, self.name),
            ("resource_link", _, Some(uri), _) if is_image(&uri, self.mime_type.as_deref()) => {
                picture(None, Some(uri), self.name)
            }
            ("resource_link", _, Some(uri), _) => ToolContent::Text(uri),
            ("resource", _, _, Some(resource)) => {
                let uri = resource.uri.unwrap_or_default();
                let blob = resource
                    .blob
                    .filter(|_| is_image(&uri, resource.mime_type.as_deref()));
                match (blob, resource.text) {
                    (Some(blob), _) => picture(Some(blob), Some(uri), self.name),
                    (None, Some(text)) => ToolContent::Text(text),
                    (None, None) => ToolContent::Text(uri),
                }
            }
            (kind, ..) => ToolContent::Text(format!("[{kind}: ADE cannot show this yet]")),
        }
    }
}

fn ends_with(text: &str, ending: &str) -> bool {
    let start = text.len().checked_sub(ending.len());
    let end = start.and_then(|start| text.get(start..));
    end.is_some_and(|end| end.eq_ignore_ascii_case(ending))
}

/// Whether a link claims to lead to an image.
fn is_image(uri: &str, mime_type: Option<&str>) -> bool {
    let endings = [".png", ".jpg", ".jpeg", ".gif", ".webp"];
    mime_type.is_some_and(|kind| kind.starts_with("image/"))
        || uri.starts_with("data:image/")
        || endings.iter().any(|ending| ends_with(uri, ending))
}

// ---- From this server to the agent ----

/// The parameters of `initialize`. What `capabilities` leaves out counts as not supported.
pub fn initialize(capabilities: &Value) -> Value {
    json!({
        "protocolVersion": 1,
        "clientCapabilities": capabilities,
        "clientInfo": { "name": "ade", "title": "ADE", "version": env!("CARGO_PKG_VERSION") },
    })
}

/// The answer to a request that this server does not support.
pub fn refusal(id: &RawValue, code: i64) -> Value {
    let error = json!({ "code": code, "message": "ADE does not support this" });
    json!({ "jsonrpc": "2.0", "id": id, "error": error })
}

// ---- Answers of the agent to this server ----

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Initialized {
    pub protocol_version: i64,
    #[serde(default)]
    pub agent_capabilities: Capabilities,
    /// The ways to sign in, as the agent describes them.
    pub auth_methods: Option<Box<RawValue>>,
    /// Anything that is not in ACP itself. Its shape is free.
    #[serde(rename = "_meta", default)]
    meta: Value,
}

impl Initialized {
    /// The agent takes a message in the middle of a turn, with `_session/steering`. This is not in
    /// ACP, but agents agreed on it.
    pub fn steers(&self) -> bool {
        self.meta["steering"]["supported"] == true
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Capabilities {
    pub load_session: bool,
    pub session_capabilities: SessionCapabilities,
    pub prompt_capabilities: PromptCapabilities,
    pub mcp_capabilities: McpCapabilities,
    pub auth: Option<AuthCapabilities>,
}

impl Capabilities {
    /// The method that goes on with an earlier session, if the agent has one.
    pub fn continue_with(&self) -> Option<&'static str> {
        match self.session_capabilities.resume {
            Some(_) => Some("session/resume"),
            None => self.load_session.then_some("session/load"),
        }
    }
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct PromptCapabilities {
    pub image: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct McpCapabilities {
    pub http: bool,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct AuthCapabilities {
    pub status: Option<IgnoredAny>,
    pub logout: Option<IgnoredAny>,
}

#[derive(Default, Deserialize)]
#[serde(default)]
pub struct SessionCapabilities {
    pub resume: Option<IgnoredAny>,
    /// A new session out of a point of an earlier one. This is a draft of ACP.
    pub fork: Option<IgnoredAny>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Prompted {
    pub stop_reason: String,
    /// Only from an agent that does not say it for each call. ACP is about to take it away.
    #[serde(default, deserialize_with = "maybe")]
    pub usage: Option<Usage>,
}

/// Nothing for what ADE can't read.
fn maybe<'de, D: Deserializer<'de>, T: DeserializeOwned>(from: D) -> Result<Option<T>, D::Error> {
    Ok(serde_json::from_value(Value::deserialize(from)?).ok())
}

/// The answer to `_session/steering`.
#[derive(Deserialize)]
pub struct Steered {
    pub outcome: String,
}

/// The settings of a session: in the answer that makes or continues it, and in later updates.
#[derive(Debug, Default, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct Settings {
    /// Only for a new session.
    pub session_id: Option<String>,
    pub modes: Option<Modes>,
    pub config_options: Option<Vec<ConfigOption>>,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Modes {
    pub current_mode_id: String,
}

#[derive(Debug, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct ConfigOption {
    pub id: String,
    pub name: Option<String>,
    pub category: Option<String>,
    pub current_value: Value,
    /// A list of choices, or of groups of choices.
    pub options: Option<Box<RawValue>>,
}

/// The option that holds the mode.
#[derive(Debug, PartialEq, Eq)]
pub struct ModeOption {
    pub id: String,
    pub current: String,
}

impl Settings {
    pub fn mode_option(&self) -> Option<ModeOption> {
        let options = self.config_options.as_deref().unwrap_or_default();
        options
            .iter()
            .find(|option| option.category.as_deref() == Some("mode"))
            .or_else(|| options.iter().find(|option| option.id == "mode"))
            .and_then(|option| {
                Some(ModeOption {
                    id: option.id.clone(),
                    current: option.current_value.as_str()?.to_owned(),
                })
            })
    }
}

/// JavaScript can cut a text in the middle of an emoji, and then writes half of a pair, such as
/// `\ud83d`. That is not text, and the JSON reader refuses the whole message. This puts `\ufffd`
/// in its place, which has the same length.
fn replace_lone_surrogates(line: &mut [u8]) {
    let unit = |line: &[u8], at: usize| -> Option<u16> {
        let digits = line.get(at..at + 6)?.strip_prefix(b"\\u")?;
        u16::from_str_radix(std::str::from_utf8(digits).ok()?, 16).ok()
    };
    let mut at = 0;
    while let Some(next) = line[at..].iter().position(|&byte| byte == b'\\') {
        at += next;
        at += match unit(line, at) {
            Some(0xd800..=0xdbff) if matches!(unit(line, at + 6), Some(0xdc00..=0xdfff)) => 12,
            Some(0xd800..=0xdfff) => {
                line[at..at + 6].copy_from_slice(b"\\ufffd");
                6
            }
            Some(_) => 6,
            // Another escape, such as `\\` or `\n`.
            None => 2,
        };
        at = at.min(line.len());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn parse(line: &str) -> Result<Message, Broken> {
        read(&mut line.as_bytes().to_vec())
    }

    fn chunk(text: &str) -> String {
        format!(
            r#"{{"jsonrpc":"2.0","method":"session/update","params":{{"sessionId":"a","update":{{"sessionUpdate":"agent_message_chunk","content":{{"type":"text","text":"{text}"}}}}}}}}"#
        )
    }

    fn text_of(line: &str) -> String {
        match parse(line) {
            Ok(Message::Update {
                update: Update::Text { text, .. },
                ..
            }) => text,
            _ => panic!("not text"),
        }
    }

    #[test]
    fn read_should_keep_text_with_half_an_emoji() {
        assert_eq!(text_of(&chunk(r"a\ud83d")), "a\u{fffd}");
        assert_eq!(text_of(&chunk(r"\ude00b")), "\u{fffd}b");
        assert_eq!(text_of(&chunk(r"\ud83d\ud83d\ude00")), "\u{fffd}😀");
        // An escaped backslash, and then plain letters.
        assert_eq!(text_of(&chunk(r"\\ud83d")), r"\ud83d");
    }

    #[test]
    fn read_should_refuse_only_what_is_not_a_message() {
        for bad in ["", "hello", "[]", "{\"id\":1", "\"text\""] {
            assert!(matches!(parse(bad), Err(Broken::Unreadable)), "{bad}");
        }
        for unknown in [
            r#"{"jsonrpc":"2.0","method":"_new/thing","params":{"a":1}}"#,
            r#"{"jsonrpc":"2.0","method":"session/update","params":{"sessionId":"a","update":{"sessionUpdate":"something_new","entries":[]}}}"#,
            r#"{"jsonrpc":"2.0","method":"session/update","params":7}"#,
        ] {
            assert!(!matches!(
                parse(unknown),
                Err(_) | Ok(Message::Refused { .. })
            ));
        }
        assert!(matches!(
            parse(r#"{"jsonrpc":"2.0","id":"x","method":"fs/read_text_file","params":{}}"#),
            Ok(Message::Refused {
                code: METHOD_NOT_FOUND,
                ..
            })
        ));
        assert!(matches!(
            parse(r#"{"jsonrpc":"2.0","id":3,"method":"session/request_permission","params":{}}"#),
            Ok(Message::Refused {
                code: INVALID_PARAMS,
                ..
            })
        ));
    }

    #[tokio::test]
    async fn lines_should_end_at_the_limit() {
        let mut lines = Lines::new(&b"one\ntwo\nrest"[..]);
        assert_eq!(lines.next().await.unwrap(), b"one");
        assert_eq!(lines.next().await.unwrap(), b"two");
        assert_eq!(lines.next().await, Err(Broken::Gone));

        let long = vec![b'x'; MAX_MESSAGE + 1];
        assert_eq!(Lines::new(&long[..]).next().await, Err(Broken::TooLarge));
    }
}
