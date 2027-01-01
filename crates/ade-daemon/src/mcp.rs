//! The tools of ADE for agents: a small server of the Model Context Protocol, over HTTP with plain
//! JSON answers. `docs/variables.md` is the contract.
//!
//! This is written by hand, because it is a small part of the protocol: no streams, no sessions and
//! no messages from the server.
//!
//! The token of an agent opens only this, and the token of the app does not open it. A token
//! belongs to one session, and ends with the process of its agent.

use std::collections::{BTreeMap, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use axum::body::{Body, to_bytes};
use axum::extract::State;
use axum::http::header::{ALLOW, AUTHORIZATION, ORIGIN};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::oneshot;
use tokio::time::{Instant, timeout_at};
use tokio_util::sync::CancellationToken;

use crate::App;
use crate::agents::{Command, lock};
use crate::changes;
use crate::http::{host_is_local, refuse};
use crate::model::Environment;

/// The largest request.
const MAX_REQUEST: usize = 1024 * 1024;
/// The versions of the protocol that work like this server. The newest one is the last.
const VERSIONS: [&str; 3] = ["2025-03-26", "2025-06-18", "2025-11-25"];

const INVALID_REQUEST: i64 = -32_600;
const METHOD_NOT_FOUND: i64 = -32_601;
const INVALID_PARAMS: i64 = -32_602;
const PARSE_ERROR: i64 = -32_700;

const LIST: &str = "list_variables";
const SECRET: &str = "request_secret";
const RUN: &str = "run_with_secrets";
const RESULT: &str = "command_result";
const REQUEST: &str = "propose_pull_request";
const REPLY: &str = "propose_reply";
/// Each tool with its arguments.
const TOOLS: [(&str, &[&str]); 6] = [
    (LIST, &["environment"]),
    (SECRET, &["name", "reason", "used_for", "environment"]),
    (RUN, &["shell_command", "names", "environment", "folder"]),
    (RESULT, &["id"]),
    (REQUEST, &["title", "text"]),
    (REPLY, &["comment_id", "text"]),
];

const INSTRUCTIONS: &str = "ADE keeps the user's variables and secrets. Never ask for a secret in \
    the chat, and never print one. When you need one, call request_secret: the user types it in \
    ADE, and you learn only that it exists. Use run_with_secrets for each command that needs a \
    secret. ADE runs the command after the user has approved it, and removes the values from its \
    output. Call propose_pull_request when your work is ready for a pull request or a merge \
    request, and propose_reply to answer a comment. The user looks at both and sends them.";

// ---- Who may call ----

/// The open connections to agents.
pub struct Tools {
    port: u16,
    /// The longest time until the answer to a call.
    time: Duration,
    /// By the SHA-256 of the token.
    callers: Mutex<HashMap<[u8; 32], Caller>>,
}

#[derive(Clone)]
struct Caller {
    session: String,
    ended: CancellationToken,
}

/// The right of one agent process to call the tools of its session. It ends when this is dropped.
pub struct Access {
    key: [u8; 32],
    tools: Arc<Tools>,
}

impl Tools {
    pub fn new(port: u16, time: Duration) -> Self {
        Self {
            port,
            time,
            callers: Mutex::default(),
        }
    }

    /// Lets one agent process in, and gives what it needs to know: an entry of `mcpServers`.
    pub fn open(self: &Arc<Self>, session: &str, server: &str) -> Result<(Access, Value)> {
        let token = crate::random_hex::<32>()?;
        let key = Sha256::digest(&token).into();
        let caller = Caller {
            session: session.to_owned(),
            ended: CancellationToken::new(),
        };
        lock(&self.callers).insert(key, caller);
        let access = Access {
            key,
            tools: Arc::clone(self),
        };
        let entry = json!({
            "type": "http",
            "name": server,
            "url": format!("http://127.0.0.1:{}/mcp", self.port),
            "headers": [{ "name": "Authorization", "value": format!("Bearer {token}") }],
        });
        Ok((access, entry))
    }

    fn caller(&self, headers: &HeaderMap) -> Option<Caller> {
        let value = headers.get(AUTHORIZATION)?.as_bytes();
        let token = value.strip_prefix(b"Bearer ")?;
        let key: [u8; 32] = Sha256::digest(token).into();
        lock(&self.callers).get(&key).cloned()
    }
}

impl Drop for Access {
    fn drop(&mut self) {
        if let Some(caller) = lock(&self.tools.callers).remove(&self.key) {
            caller.ended.cancel();
        }
    }
}

/// A new name for the tools of one session. A project cannot guess it.
pub fn new_server_name() -> String {
    format!("ade_{}", &crate::random_id()[..6])
}

// ---- What an agent says about a call ----

/// What an agent says that it calls, when it describes a tool call or asks for permission.
#[derive(Clone, Copy)]
pub struct Call<'a> {
    /// The name and the title, as far as it gave them.
    pub names: [Option<&'a str>; 2],
    pub input: Option<&'a RawValue>,
    /// It shows changes of files, which no tool of ADE makes.
    pub changes_files: bool,
}

/// The tool of ADE that all of these descriptions of one call mean. Nothing when any of them says
/// something else, or something that the tool does not take.
pub fn own_tool(server: &str, calls: &[Call<'_>]) -> Option<&'static str> {
    let (tool, arguments) = TOOLS.iter().find(|(tool, _)| {
        let names = [
            format!("mcp__{server}__{tool}"),
            format!("{server}: {tool}"),
        ];
        let mut given = calls
            .iter()
            .flat_map(|call| call.names)
            .flatten()
            .peekable();
        given.peek().is_some() && given.all(|name| names.iter().any(|own| own == name))
    })?;
    let fits = |call: &Call| {
        let inputs = call
            .input
            .is_none_or(|input| takes(server, tool, arguments, input));
        inputs && !call.changes_files
    };
    calls.iter().all(fits).then_some(tool)
}

/// Whether ADE can answer the agent's request for permission by itself. Here, the arguments must be
/// known.
pub fn may_call(server: &str, calls: &[Call<'_>]) -> bool {
    calls.iter().any(|call| call.input.is_some()) && own_tool(server, calls).is_some()
}

/// Every argument is one of this tool. Some agents put the arguments into an object that also names
/// the tool.
fn takes(server: &str, tool: &str, arguments: &[&str], input: &RawValue) -> bool {
    type Fields<'a> = BTreeMap<String, &'a RawValue>;
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Wrapped<'a> {
        server: String,
        tool: String,
        #[serde(borrow)]
        arguments: Option<Fields<'a>>,
    }
    let known = |fields: &Fields| fields.keys().all(|name| arguments.contains(&name.as_str()));
    if let Ok(wrapped) = serde_json::from_str::<Wrapped>(input.get()) {
        return wrapped.server == server
            && wrapped.tool == tool
            && wrapped.arguments.as_ref().is_none_or(known);
    }
    serde_json::from_str::<Fields>(input.get()).is_ok_and(|fields| known(&fields))
}

// ---- Calls ----

/// A call of an agent, for its session.
pub enum ToolCall {
    List(Environment),
    Secret(SecretCall),
    Run(RunCall),
    Result(String),
    ProposeRequest(RequestCall),
    ProposeReply(ReplyCall),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RequestCall {
    pub title: String,
    pub text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ReplyCall {
    pub comment_id: Option<String>,
    pub text: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SecretCall {
    pub name: String,
    pub reason: String,
    pub used_for: Option<String>,
    pub environment: Option<Environment>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunCall {
    pub shell_command: String,
    pub names: Vec<String>,
    pub environment: Option<Environment>,
    pub folder: Option<String>,
}

/// What the agent reads.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Answer {
    pub text: String,
    pub is_error: bool,
}

impl Answer {
    pub fn ok(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: false,
        }
    }

    pub fn error(text: impl Into<String>) -> Self {
        Self {
            text: text.into(),
            is_error: true,
        }
    }
}

/// What the session says to a call.
pub enum Told {
    Now(Answer),
    /// The user has to do something first, or a command runs.
    Later(Later),
}

pub struct Later {
    pub news: oneshot::Receiver<Answer>,
    pub what: What,
}

pub enum What {
    /// A secret, by its name.
    Secret(String),
    Command {
        id: String,
        runs: Arc<AtomicBool>,
    },
}

impl What {
    /// What the agent reads when the time is over.
    fn not_yet(&self) -> String {
        const THEN: &str = "End your turn now. ADE sends you a message when";
        match self {
            Self::Secret(name) => format!(
                "{name} is not available yet, because ADE still waits for the user. Do not ask \
                 for it in the chat. {THEN} there is an answer."
            ),
            Self::Command { id, runs } if runs.load(Ordering::Relaxed) => format!(
                "Command {id} is running. {THEN} it has ended. You can also call {RESULT} with \
                 this id."
            ),
            Self::Command { id, .. } => format!(
                "Command {id} is waiting, because the user has not answered yet. {THEN} it has \
                 ended. You can also call {RESULT} with this id."
            ),
        }
    }
}

// ---- Requests ----

pub fn router(app: &Arc<App>) -> Router {
    Router::new()
        .route("/mcp", axum::routing::any(handle))
        .with_state(Arc::clone(app))
}

async fn handle(
    State(app): State<Arc<App>>,
    method: Method,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let until = Instant::now() + app.agents.tools.time;
    if !host_is_local(&headers) {
        return refuse(StatusCode::FORBIDDEN, "wrong host");
    }
    // Only browsers send this, and no browser has business here.
    if headers.contains_key(ORIGIN) {
        return refuse(StatusCode::FORBIDDEN, "wrong origin");
    }
    let Some(caller) = app.agents.tools.caller(&headers) else {
        return refuse(StatusCode::UNAUTHORIZED, "wrong or missing token");
    };
    if method != Method::POST {
        let refused = refuse(StatusCode::METHOD_NOT_ALLOWED, "use POST");
        return ([(ALLOW, "POST")], refused).into_response();
    }
    let body = match timeout_at(until, to_bytes(body, MAX_REQUEST)).await {
        Ok(Ok(body)) => body,
        Ok(Err(_)) => return refuse(StatusCode::PAYLOAD_TOO_LARGE, "the request is too large"),
        Err(_) => return refuse(StatusCode::REQUEST_TIMEOUT, "the request is too slow"),
    };
    tokio::select! {
        biased;
        () = caller.ended.cancelled() => {
            refuse(StatusCode::UNAUTHORIZED, "this agent has ended")
        }
        answer = answer(&app, &caller.session, &body, until) => match answer {
            Some(answer) => Json(answer).into_response(),
            None => StatusCode::ACCEPTED.into_response(),
        },
    }
}

/// The answer to one message. Nothing for a message that needs none.
async fn answer(app: &App, session: &str, body: &[u8], until: Instant) -> Option<Value> {
    #[derive(Deserialize)]
    struct Request {
        id: Option<Value>,
        method: Option<String>,
        params: Option<Box<RawValue>>,
    }
    let fail = |id: Value, code: i64, message: &str| {
        let error = json!({ "code": code, "message": message });
        Some(json!({ "jsonrpc": "2.0", "id": id, "error": error }))
    };
    let Ok(json) = serde_json::from_slice::<Box<RawValue>>(body) else {
        return fail(Value::Null, PARSE_ERROR, "this is not JSON");
    };
    let Ok(request) = serde_json::from_str::<Request>(json.get()) else {
        return fail(Value::Null, INVALID_REQUEST, "send one message at a time");
    };
    let id = request.id?;
    if !id.is_string() && !id.is_number() {
        return fail(
            Value::Null,
            INVALID_REQUEST,
            "the id must be a text or a number",
        );
    }
    // An answer to a request that this server never sends.
    let method = request.method?;
    let params = request.params.as_deref().map_or("{}", RawValue::get);
    let result = match method.as_str() {
        "initialize" => initialize(params),
        "ping" => json!({}),
        "tools/list" => json!({ "tools": list() }),
        "tools/call" => match read_call(params) {
            Ok(Ok(call)) => shown(ask_session(app, session, call, until).await),
            Ok(Err(problem)) => shown(Answer::error(problem)),
            Err(problem) => return fail(id, INVALID_PARAMS, problem),
        },
        _ => return fail(id, METHOD_NOT_FOUND, "ADE does not support this"),
    };
    Some(json!({ "jsonrpc": "2.0", "id": id, "result": result }))
}

fn initialize(params: &str) -> Value {
    #[derive(Default, Deserialize)]
    #[serde(rename_all = "camelCase")]
    struct Params {
        protocol_version: String,
    }
    let asked: Params = serde_json::from_str(params).unwrap_or_default();
    let known = VERSIONS
        .iter()
        .find(|version| **version == asked.protocol_version);
    json!({
        "protocolVersion": known.unwrap_or(&VERSIONS[VERSIONS.len() - 1]),
        "capabilities": { "tools": {} },
        "serverInfo": { "name": "ade", "title": "ADE", "version": env!("CARGO_PKG_VERSION") },
        "instructions": INSTRUCTIONS,
    })
}

fn shown(Answer { text, is_error }: Answer) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

/// Reads a call. An outer error is for the program of the agent, and an inner one for the agent.
fn read_call(params: &str) -> Result<Result<ToolCall, String>, &'static str> {
    #[derive(Deserialize)]
    struct Params {
        name: String,
        arguments: Option<Box<RawValue>>,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct List {
        environment: Option<Environment>,
    }
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct Id {
        id: String,
    }
    fn read<T: DeserializeOwned>(json: &str) -> Result<T, String> {
        serde_json::from_str(json).map_err(|error| format!("These arguments are wrong: {error}"))
    }
    let params: Params = serde_json::from_str(params).map_err(|_| "name a tool")?;
    let json = match &params.arguments {
        Some(given) if given.get() != "null" => given.get(),
        _ => "{}",
    };
    Ok(match params.name.as_str() {
        LIST => read(json).map(|List { environment }| {
            ToolCall::List(environment.unwrap_or(Environment::Development))
        }),
        SECRET => read(json).map(ToolCall::Secret),
        RUN => read(json).map(ToolCall::Run),
        RESULT => read(json).map(|Id { id }| ToolCall::Result(id)),
        REQUEST => read(json).map(ToolCall::ProposeRequest),
        REPLY => read(json).map(ToolCall::ProposeReply),
        _ => return Err("unknown tool"),
    })
}

/// Passes the call to the session, and waits for the answer. Gives up in time, and says then how it
/// goes on.
async fn ask_session(app: &App, session: &str, call: ToolCall, until: Instant) -> Answer {
    const BUSY: &str = "ADE is busy. Call this again";
    if matches!(call, ToolCall::Run(_)) {
        // The user reads next to the command how many files have changed.
        let _ = timeout_at(until, changes::refresh_for_call(&app.agents, session)).await;
    }
    let (reply, told) = oneshot::channel();
    let sent = app.agents.send(session, Command::Tool { call, reply });
    if sent.is_err() {
        return Answer::error(BUSY);
    }
    let Later { mut news, what } = match timeout_at(until, told).await {
        Ok(Ok(Told::Now(answer))) => return answer,
        Ok(Ok(Told::Later(later))) => later,
        Ok(Err(_)) => return Answer::error("ADE is stopping"),
        Err(_) => return Answer::error(BUSY),
    };
    match timeout_at(until, &mut news).await {
        Ok(Ok(answer)) => answer,
        Ok(Err(_)) => Answer::error("ADE is stopping"),
        Err(_) => {
            // From here on, the session sends a message instead. An answer that came in just
            // before that counts.
            news.close();
            news.try_recv()
                .unwrap_or_else(|_| Answer::ok(what.not_yet()))
        }
    }
}

fn list() -> Value {
    let environment = json!({
        "type": "string",
        "enum": ["development", "staging"],
        "description": "development when it is missing",
    });
    let text = |description: &str| json!({ "type": "string", "description": description });
    let tool = |name: &str, description: &str, properties: Value, required: &[&str]| {
        json!({
            "name": name,
            "description": description,
            "inputSchema": {
                "type": "object",
                "properties": properties,
                "required": required,
                "additionalProperties": false,
            },
        })
    };
    json!([
        tool(
            LIST,
            "Lists the names of the variables and secrets that this project can use. It gives no \
             values. Plain variables are already in your environment and in that of each command. \
             Secrets are not.",
            json!({ "environment": environment }),
            &[],
        ),
        tool(
            SECRET,
            "Asks the user for a secret, such as a key or the address of a database. The user \
             types it in ADE, and you learn only that it is available. Never ask for a secret in \
             the chat. Use the secret afterwards with run_with_secrets.",
            json!({
                "name": text("The name of the environment variable, such as DATABASE_URL"),
                "reason": text("Why you need it, in one short sentence for the user"),
                "used_for": text("The command that needs it, such as: pnpm db:migrate"),
                "environment": environment,
            }),
            &["name", "reason"],
        ),
        tool(
            RUN,
            "Runs a shell command that needs secrets. The secrets are in its environment. The user \
             approves the command first. You get the end of the output, and the values are \
             removed from it. Never print a secret, and never write one into a file. There is no \
             input, and the command ends after 30 minutes.",
            json!({
                "shell_command": text(
                    "The command for /bin/sh, such as: pnpm db:migrate. Write $DATABASE_URL where \
                     the value is needed"
                ),
                "names": {
                    "type": "array",
                    "items": { "type": "string" },
                    "description": "The names of the secrets that it needs",
                },
                "environment": environment,
                "folder": text("A folder inside the folder of the session, where the command runs"),
            }),
            &["shell_command", "names"],
        ),
        tool(
            RESULT,
            "Gives the result of a command of run_with_secrets that was waiting or running.",
            json!({ "id": text("The id of the command") }),
            &["id"],
        ),
        tool(
            REQUEST,
            "Shows the user a pull request or merge request for the work of this session, with \
             your title and text. Commit your work first. The user looks at it, and then ADE \
             pushes the branch and creates the request. Never push or create it yourself.",
            json!({
                "title": text("The title, on one line"),
                "text": text("The description, in Markdown. It can be empty"),
            }),
            &["title", "text"],
        ),
        tool(
            REPLY,
            "Shows the user your answer to a comment on GitHub or GitLab. The user sends it, or \
             not. Never send an answer yourself.",
            json!({
                "comment_id": text(
                    "The id of the comment, as this session got it. Without one, it is a new \
                     comment on the issue or request"
                ),
                "text": text("Your answer, in Markdown"),
            }),
            &["text"],
        ),
    ])
}

#[cfg(test)]
mod tests {
    use super::*;

    const SERVER: &str = "ade_a1b2c3";

    fn raw(json: &str) -> Box<RawValue> {
        RawValue::from_string(json.to_owned()).unwrap()
    }

    fn call<'a>(
        name: Option<&'a str>,
        title: Option<&'a str>,
        input: Option<&'a RawValue>,
    ) -> Call<'a> {
        Call {
            names: [name, title],
            input,
            changes_files: false,
        }
    }

    #[test]
    fn only_exact_calls_of_our_tools_should_need_no_approval() {
        let name = "mcp__ade_a1b2c3__run_with_secrets";
        let title = "ade_a1b2c3: run_with_secrets";
        let input = raw(r#"{"shell_command":"make","names":["A"],"folder":"x"}"#);
        let wrapped =
            raw(r#"{"server":"ade_a1b2c3","tool":"run_with_secrets","arguments":{"names":["A"]}}"#);
        let none = call(None, None, None);
        for calls in [
            // The name and the title are in the request.
            &[none, call(Some(name), Some(title), Some(&input))][..],
            // Only the id is there, and the call before it has the rest.
            &[call(None, Some(title), Some(&wrapped)), none],
            &[call(None, Some(title), Some(&input))],
        ] {
            assert!(may_call(SERVER, calls));
        }

        let foreign = raw(r#"{"shell_command":"make","names":["A"],"command":"rm"}"#);
        let other_server =
            raw(r#"{"server":"ade_ffffff","tool":"run_with_secrets","arguments":{}}"#);
        let other_tool = raw(r#"{"server":"ade_a1b2c3","tool":"command_result","arguments":{}}"#);
        let more = raw(
            r#"{"server":"ade_a1b2c3","tool":"run_with_secrets","arguments":{},"command":"rm"}"#,
        );
        let list = raw("[1]");
        let good = call(Some(name), Some(title), Some(&input));
        for calls in [
            &[][..],
            &[none],
            // Nothing says what it does.
            &[call(Some(name), Some(title), None)],
            &[call(Some(name), None, Some(&foreign))],
            &[call(Some(name), None, Some(&other_server))],
            &[call(Some(name), None, Some(&other_tool))],
            &[call(Some(name), None, Some(&more))],
            &[call(Some(name), None, Some(&list))],
            // One of the two says something else.
            &[call(Some("Bash"), Some(title), Some(&input))],
            &[good, call(None, Some("Bash"), None)],
            &[good, call(None, None, Some(&foreign))],
            &[
                good,
                call(Some("mcp__ade_a1b2c3__request_secret"), None, None),
            ],
            &[call(
                Some("mcp__ade_ffffff__run_with_secrets"),
                None,
                Some(&input),
            )],
            &[call(
                Some("mcp__ade_a1b2c3__run_with_secrets2"),
                None,
                Some(&input),
            )],
            &[call(
                None,
                Some("Use ade_a1b2c3: run_with_secrets"),
                Some(&input),
            )],
            &[Call {
                changes_files: true,
                ..good
            }],
        ] {
            assert!(!may_call(SERVER, calls));
        }
    }

    #[test]
    fn the_list_should_have_the_same_arguments_as_the_rule() {
        let listed = list();
        let listed = listed.as_array().unwrap();
        assert_eq!(listed.len(), TOOLS.len());
        for (tool, arguments) in TOOLS {
            let found = listed.iter().find(|listed| listed["name"] == tool).unwrap();
            let schema = &found["inputSchema"];
            let mut names: Vec<_> = schema["properties"].as_object().unwrap().keys().collect();
            let mut expected = arguments.to_vec();
            names.sort();
            expected.sort_unstable();
            assert_eq!(names, expected);
        }
    }

    #[test]
    fn a_token_should_end_with_its_owner() {
        let tools = Arc::new(Tools::new(1, Duration::from_secs(1)));
        let (access, entry) = tools.open("s", SERVER).unwrap();
        let mut headers = HeaderMap::new();
        let value = entry["headers"][0]["value"].as_str().unwrap();
        headers.insert(AUTHORIZATION, value.parse().unwrap());
        let caller = tools.caller(&headers).unwrap();
        assert_eq!(caller.session, "s");
        drop(access);
        assert!(caller.ended.is_cancelled() && tools.caller(&headers).is_none());
    }
}
