//! The tools of ADE for agents: a small server of the Model Context Protocol, over HTTP with plain
//! JSON answers. `docs/variables.md` is the contract.
//!
//! This is written by hand, because it is a small part of the protocol: no streams, no sessions and
//! no messages from the server.
//!
//! The token of an agent opens only this, and the token of the app does not open it. A token
//! belongs to one session, and ends with the process of its agent.

use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use anyhow::Result;
use axum::body::{Body, to_bytes};
use axum::extract::{Path, State};
use axum::http::header::{ALLOW, AUTHORIZATION, ORIGIN};
use axum::http::{HeaderMap, Method, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::{Json, Router};
use serde::Deserialize;
use serde::de::DeserializeOwned;
use serde_json::value::RawValue;
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use tokio::sync::{oneshot, watch};
use tokio::time::{Instant, timeout_at};
use tokio_util::sync::CancellationToken;

use crate::App;
use crate::agents::{Command, lock};
use crate::changes;
use crate::connected::Entry;
use crate::helpers;
use crate::http::{host_is_local, refuse};
use crate::links::LinkedCall;
use crate::links::away::{self, AgentThere};
use crate::model::Environment;
use crate::schedules::FinishCall;
use crate::shown_page::PageCall;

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
const SERVERS: &str = "linked_servers";
const LOOK: &str = "look_on_server";
const RUN_THERE: &str = "run_on_server";
const WRITE_THERE: &str = "write_on_server";
const AGENTS: &str = "list_agents";
const HELPER: &str = "start_helper";
const FINISH: &str = "finish_run";
const PAGE: &str = "show_page";
/// Each tool with its arguments.
const TOOLS: [(&str, &[&str]); 14] = [
    (PAGE, &["title", "html", "height"]),
    (FINISH, &["result", "line"]),
    (LIST, &["environment"]),
    (SECRET, &["name", "reason", "used_for", "environment"]),
    (RUN, &["shell_command", "names", "environment", "folder"]),
    (RESULT, &["id"]),
    (REQUEST, &["title", "text"]),
    (REPLY, &["comment_id", "text"]),
    (SERVERS, &[]),
    (LOOK, &["server", "project", "session", "path", "list"]),
    (RUN_THERE, &["server", "shell_command", "project", "folder"]),
    (WRITE_THERE, &["server", "path", "text", "project"]),
    (AGENTS, &["server"]),
    (
        HELPER,
        &[
            "title", "task", "agent", "model", "server", "project", "helper",
        ],
    ),
];

const INSTRUCTIONS: &str = "ADE keeps the user's variables and secrets. Never ask for a secret in \
    the chat, and never print one. When you need one, call request_secret: the user types it in \
    ADE, and you learn only that it exists. Use run_with_secrets for each command that needs a \
    secret. ADE runs the command after the user has approved it, and removes the values from its \
    output. Call propose_pull_request when your work is ready for a pull request or a merge \
    request, and propose_reply to answer a comment. The user looks at both and sends them. Call \
    show_page when a chart, a diagram or a sketch of a screen says more than text.";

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
    /// The apps that its tools can come from.
    apps: Arc<Vec<Entry>>,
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

    pub fn port(&self) -> u16 {
        self.port
    }

    /// Lets one agent process in, and gives what it needs to know: the entries of `mcpServers`.
    /// ADE's own tools are the first one.
    pub fn open(
        self: &Arc<Self>,
        session: &str,
        server: &str,
        apps: Vec<Entry>,
    ) -> Result<(Access, Vec<Value>)> {
        let token = crate::random_hex::<32>()?;
        let key = Sha256::digest(&token).into();
        let entry = |name: &str, path: &str| {
            json!({
                "type": "http",
                "name": name,
                "url": format!("http://127.0.0.1:{}/mcp{path}", self.port),
                "headers": [{ "name": "Authorization", "value": format!("Bearer {token}") }],
            })
        };
        let mut entries = vec![entry(server, "")];
        entries.extend(
            apps.iter()
                .map(|app| entry(&app.name, &format!("/{}", app.name))),
        );
        let caller = Caller {
            session: session.to_owned(),
            apps: Arc::new(apps),
            ended: CancellationToken::new(),
        };
        lock(&self.callers).insert(key, caller);
        let access = Access {
            key,
            tools: Arc::clone(self),
        };
        Ok((access, entries))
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
    let (tool, arguments) = TOOLS
        .iter()
        .find(|(tool, _)| all_name(server, tool, calls))?;
    all_fit(server, tool, arguments, calls).then_some(tool)
}

/// The tool of an app that all of these descriptions of one call name.
pub fn app_tool<'a>(apps: &'a [Entry], calls: &[Call<'_>]) -> Option<(&'a Entry, String)> {
    let first = calls.iter().flat_map(|call| call.names).flatten().next()?;
    apps.iter().find_map(|app| {
        let tool = first
            .strip_prefix(&format!("mcp__{}__", app.name))
            .or_else(|| first.strip_prefix(&format!("{}: ", app.name)))?;
        all_name(&app.name, tool, calls).then(|| (app, tool.to_owned()))
    })
}

/// Whether ADE can answer the agent's request to use this tool of an app, which `app_tool` found.
pub fn may_call_app(server: &str, tool: &str, arguments: &[&str], calls: &[Call<'_>]) -> bool {
    calls.iter().any(|call| call.input.is_some()) && all_fit(server, tool, arguments, calls)
}

fn all_name(server: &str, tool: &str, calls: &[Call<'_>]) -> bool {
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
}

fn all_fit(server: &str, tool: &str, arguments: &[&str], calls: &[Call<'_>]) -> bool {
    calls.iter().all(|call| {
        let inputs = call
            .input
            .is_none_or(|input| takes(server, tool, arguments, input));
        inputs && !call.changes_files
    })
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
    Page(PageCall),
    /// An agent of another server asks.
    Linked(Box<LinkedCall>),
    /// Something for another server.
    Away(AwayCall),
    /// A task for another agent.
    Helper(HelperCall),
}

/// What needs no session to answer it.
enum OwnCall {
    Servers,
    Look(LookCall),
    Agents(AgentsCall),
    Finish(FinishCall),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AgentsCall {
    server: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HelperCall {
    pub title: String,
    pub task: String,
    pub agent: Option<String>,
    pub model: Option<String>,
    pub server: Option<String>,
    pub project: Option<String>,
    /// The id of a helper that goes on.
    pub helper: Option<String>,
    /// What the other server says about this agent. ADE fills it in.
    #[serde(skip)]
    pub there: Option<AgentThere>,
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

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct LookCall {
    pub server: String,
    pub project: Option<String>,
    pub session: Option<String>,
    pub path: Option<String>,
    #[serde(default)]
    pub list: bool,
}

pub enum AwayCall {
    Run(RunThere),
    Write(WriteThere),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RunThere {
    pub server: String,
    pub shell_command: String,
    pub project: Option<String>,
    pub folder: Option<String>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub struct WriteThere {
    pub server: String,
    pub path: String,
    pub text: String,
    pub project: Option<String>,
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
        runs: Arc<watch::Sender<bool>>,
    },
    /// A helper, by its id.
    Helper(String),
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
            Self::Command { id, runs } if *runs.borrow() => format!(
                "Command {id} is running. {THEN} it has ended. You can also call {RESULT} with \
                 this id."
            ),
            Self::Helper(id) => format!(
                "The helper {id} is not done yet. {THEN} it has ended. You can also call {RESULT} \
                 with this id."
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
        .route("/mcp/{name}", axum::routing::any(handle_app))
        .with_state(Arc::clone(app))
}

async fn handle(
    State(app): State<Arc<App>>,
    method: Method,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let until = Instant::now() + app.agents.tools.time;
    respond(
        &app,
        &method,
        &headers,
        body,
        until,
        async |caller, request| answer(&app, &caller.session, request, until).await,
    )
    .await
}

/// The tools of an app that the user has connected.
async fn handle_app(
    State(app): State<Arc<App>>,
    Path(name): Path<String>,
    method: Method,
    headers: HeaderMap,
    body: Body,
) -> Response {
    let until = Instant::now() + app.agents.tools.time;
    respond(
        &app,
        &method,
        &headers,
        body,
        until,
        async |caller, request| {
            // Another session may have such an app. This one hears nothing about it.
            let entry = caller.apps.iter().find(|entry| entry.name == name);
            answer_app(&app, &caller.session, entry?, request, until).await
        },
    )
    .await
}

/// Checks who asks, and gives the answer to one message.
async fn respond(
    app: &App,
    method: &Method,
    headers: &HeaderMap,
    body: Body,
    until: Instant,
    answer: impl AsyncFnOnce(&Caller, Request) -> Option<Result<Value, Wrong>>,
) -> Response {
    if !host_is_local(headers) {
        return refuse(StatusCode::FORBIDDEN, "wrong host");
    }
    // Only browsers send this, and no browser has business here.
    if headers.contains_key(ORIGIN) {
        return refuse(StatusCode::FORBIDDEN, "wrong origin");
    }
    let Some(caller) = app.agents.tools.caller(headers) else {
        return refuse(StatusCode::UNAUTHORIZED, "wrong or missing token");
    };
    if *method != Method::POST {
        let refused = refuse(StatusCode::METHOD_NOT_ALLOWED, "use POST");
        return ([(ALLOW, "POST")], refused).into_response();
    }
    let body = match timeout_at(until, to_bytes(body, MAX_REQUEST)).await {
        Ok(Ok(body)) => body,
        Ok(Err(_)) => return refuse(StatusCode::PAYLOAD_TOO_LARGE, "the request is too large"),
        Err(_) => return refuse(StatusCode::REQUEST_TIMEOUT, "the request is too slow"),
    };
    let fail = |id: Value, Wrong(code, message): Wrong| {
        let error = json!({ "code": code, "message": message });
        Json(json!({ "jsonrpc": "2.0", "id": id, "error": error })).into_response()
    };
    let (id, request) = match read_request(&body) {
        Ok(Some(request)) => request,
        // It needs no answer.
        Ok(None) => return StatusCode::ACCEPTED.into_response(),
        Err(wrong) => return fail(Value::Null, wrong),
    };
    tokio::select! {
        biased;
        () = caller.ended.cancelled() => {
            refuse(StatusCode::UNAUTHORIZED, "this agent has ended")
        }
        answer = answer(&caller, request) => match answer {
            Some(Ok(result)) => {
                Json(json!({ "jsonrpc": "2.0", "id": id, "result": result })).into_response()
            }
            Some(Err(wrong)) => fail(id, wrong),
            None => refuse(StatusCode::NOT_FOUND, "unknown app"),
        },
    }
}

/// A request, without its id.
struct Request {
    method: String,
    params: Option<Box<RawValue>>,
}

impl Request {
    fn params(&self) -> &str {
        self.params.as_deref().map_or("{}", RawValue::get)
    }
}

/// An error of the protocol, for the program of the agent.
struct Wrong(i64, &'static str);

/// Nothing for a message that needs no answer.
fn read_request(body: &[u8]) -> Result<Option<(Value, Request)>, Wrong> {
    #[derive(Deserialize)]
    struct Given {
        id: Option<Value>,
        method: Option<String>,
        params: Option<Box<RawValue>>,
    }
    let json = serde_json::from_slice::<Box<RawValue>>(body);
    let json = json.map_err(|_| Wrong(PARSE_ERROR, "this is not JSON"))?;
    let given = serde_json::from_str::<Given>(json.get());
    let given = given.map_err(|_| Wrong(INVALID_REQUEST, "send one message at a time"))?;
    let Some(id) = given.id else {
        return Ok(None);
    };
    if !id.is_string() && !id.is_number() {
        return Err(Wrong(INVALID_REQUEST, "the id must be a text or a number"));
    }
    // Without a method, it is an answer to a request that this server never sends.
    let params = given.params;
    Ok(given.method.map(|method| (id, Request { method, params })))
}

const NOT_SUPPORTED: Wrong = Wrong(METHOD_NOT_FOUND, "ADE does not support this");

/// The answer to a message about the tools of an app.
async fn answer_app(
    app: &App,
    session: &str,
    entry: &Entry,
    request: Request,
    until: Instant,
) -> Option<Result<Value, Wrong>> {
    #[derive(Deserialize)]
    struct Params {
        name: String,
        arguments: Option<Value>,
    }
    let (agents, connected) = (&app.agents, &app.agents.connected);
    Some(Ok(match request.method.as_str() {
        "initialize" => {
            let about = connected.instructions(agents, session, entry).await;
            initialize(request.params(), &about)
        }
        "ping" => json!({}),
        "tools/list" => json!({ "tools": connected.list_for(agents, session, entry).await }),
        "tools/call" => match serde_json::from_str::<Params>(request.params()) {
            Ok(Params { name, arguments }) => {
                let arguments = arguments.filter(|given| !given.is_null());
                let arguments = arguments.unwrap_or_else(|| json!({}));
                connected
                    .call_for(agents, session, entry, &name, arguments, until)
                    .await
            }
            Err(_) => return Some(Err(Wrong(INVALID_PARAMS, "name a tool"))),
        },
        _ => return Some(Err(NOT_SUPPORTED)),
    }))
}

/// The answer to a message about ADE's own tools.
async fn answer(
    app: &App,
    session: &str,
    request: Request,
    until: Instant,
) -> Option<Result<Value, Wrong>> {
    Some(Ok(match request.method.as_str() {
        "initialize" => initialize(request.params(), INSTRUCTIONS),
        "ping" => json!({}),
        "tools/list" => {
            let alone = is_alone(app, session);
            let helpers = !alone && helpers::may_start(&app.agents, session);
            let links = !alone && has_links(app).await;
            json!({ "tools": list(links, helpers, has_run(app, session)) })
        }
        "tools/call" => match read_call(request.params()) {
            Ok(Ok(Read::Session(call))) => shown(ask_session(app, session, call, until).await),
            Ok(Ok(Read::Own(call))) => {
                let answer = timeout_at(until, ask_server(app, session, call)).await;
                let late = |_| Answer::error("The other server did not answer in time");
                shown(answer.unwrap_or_else(late))
            }
            Ok(Err(problem)) => shown(Answer::error(problem)),
            Err(problem) => return Some(Err(Wrong(INVALID_PARAMS, problem))),
        },
        _ => return Some(Err(NOT_SUPPORTED)),
    }))
}

fn initialize(params: &str, instructions: &str) -> Value {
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
        "instructions": instructions,
    })
}

fn shown(Answer { text, is_error }: Answer) -> Value {
    json!({ "content": [{ "type": "text", "text": text }], "isError": is_error })
}

/// Reads a call. An outer error is for the program of the agent, and an inner one for the agent.
fn read_call(params: &str) -> Result<Result<Read, String>, &'static str> {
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
    #[derive(Deserialize)]
    #[serde(deny_unknown_fields)]
    struct None {}
    fn read<T: DeserializeOwned>(json: &str) -> Result<T, String> {
        serde_json::from_str(json).map_err(|error| format!("These arguments are wrong: {error}"))
    }
    let params: Params = serde_json::from_str(params).map_err(|_| "name a tool")?;
    let json = match &params.arguments {
        Some(given) if given.get() != "null" => given.get(),
        _ => "{}",
    };
    let own = match params.name.as_str() {
        SERVERS => Some(read(json).map(|None {}| OwnCall::Servers)),
        LOOK => Some(read(json).map(OwnCall::Look)),
        AGENTS => Some(read(json).map(OwnCall::Agents)),
        FINISH => Some(read(json).map(OwnCall::Finish)),
        _ => None,
    };
    if let Some(own) = own {
        return Ok(own.map(Read::Own));
    }
    let call = match params.name.as_str() {
        LIST => read(json).map(|List { environment }| {
            ToolCall::List(environment.unwrap_or(Environment::Development))
        }),
        SECRET => read(json).map(ToolCall::Secret),
        RUN => read(json).map(ToolCall::Run),
        RESULT => read(json).map(|Id { id }| ToolCall::Result(id)),
        REQUEST => read(json).map(ToolCall::ProposeRequest),
        REPLY => read(json).map(ToolCall::ProposeReply),
        PAGE => read(json).map(ToolCall::Page),
        RUN_THERE => read(json).map(|call| ToolCall::Away(AwayCall::Run(call))),
        WRITE_THERE => read(json).map(|call| ToolCall::Away(AwayCall::Write(call))),
        HELPER => read(json).map(ToolCall::Helper),
        _ => return Err("unknown tool"),
    };
    Ok(call.map(Read::Session))
}

enum Read {
    Session(ToolCall),
    Own(OwnCall),
}

/// Whether agents here may use another server now.
async fn has_links(app: &App) -> bool {
    let targets = app.shared.targets().await;
    targets.is_ok_and(|targets| !targets.is_empty())
}

/// A schedule started it, and nobody is there, or came after it.
pub fn is_alone(app: &App, session: &str) -> bool {
    let session = app.agents.session(session);
    session.is_some_and(|session| session.nobody_came())
}

/// The run of a schedule works in it now.
fn has_run(app: &App, session: &str) -> bool {
    let session = app.agents.session(session);
    session.is_some_and(|session| session.alone().is_some())
}

/// What an agent can't do when nobody is there.
const NOT_ALONE: &str = "A schedule started this session, so you work alone here. You have no \
    helpers and no other servers";

async fn ask_server(app: &App, session: &str, call: OwnCall) -> Answer {
    let alone = is_alone(app, session);
    let answer = match call {
        OwnCall::Finish(_) if !has_run(app, session) => {
            Err("No schedule waits for a result here. Write it in your answer".to_owned())
        }
        OwnCall::Finish(call) => app.agents.alone.says(session, call),
        _ if alone => Err(NOT_ALONE.to_owned()),
        OwnCall::Servers => away::servers(app, session).await,
        OwnCall::Look(call) => away::look(app, session, call).await,
        OwnCall::Agents(AgentsCall {
            server: Some(server),
        }) => away::agents(&app.links, &server).await,
        OwnCall::Agents(_) => {
            let own = app.agents.session(session).map(|session| session.agent);
            let all = helpers::shown(&app.agents, false).await;
            all.map(|all| helpers::words(&all, own.as_deref()))
        }
    };
    match answer {
        Ok(text) => Answer::ok(text),
        Err(words) => Answer::error(words),
    }
}

/// Passes the call to the session, and waits for the answer. Gives up in time, and says then how it
/// goes on.
async fn ask_session(app: &App, session: &str, call: ToolCall, until: Instant) -> Answer {
    const BUSY: &str = "ADE is busy. Call this again";
    if matches!(call, ToolCall::Away(_) | ToolCall::Helper(_)) && is_alone(app, session) {
        return Answer::error(NOT_ALONE);
    }
    if matches!(call, ToolCall::Run(_)) {
        // The user reads next to the command how many files have changed.
        let _ = timeout_at(until, changes::refresh_for_call(&app.agents, session)).await;
    }
    let mut call = call;
    if let ToolCall::Helper(call) = &mut call
        && let (Some(server), Some(agent), None) = (&call.server, &call.agent, &call.helper)
    {
        // Here, because the other server can take its time, and the session has to hear the user.
        let there = away::agent_there(&app.links, server, agent, call.model.as_deref());
        call.there = match timeout_at(until, there).await {
            Ok(Ok(there)) => Some(there),
            Ok(Err(problem)) => return Answer::error(problem),
            Err(_) => return Answer::error("The other server did not answer in time"),
        };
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

fn list(with_links: bool, with_helpers: bool, for_schedule: bool) -> Value {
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
    let mut tools = vec![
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
            "Waits for the end of a helper, or of a command of run_with_secrets or run_on_server \
             that was waiting or running, and gives the result.",
            json!({ "id": text("The id of the command or the helper") }),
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
        tool(
            PAGE,
            "Shows the user a page in the chat: a chart, a diagram, a table or a sketch of a \
             screen. Write HTML with CSS and SVG, all of it in html. Draw charts as SVG. There are \
             no scripts, no links, no forms, no network and no animations, and fields take no text. \
             Filters, blend modes, masks, 3D and fixed positions are left out. A picture has to \
             be a PNG, JPEG or WebP as a data: address in an img. At most 5,000 elements. Leave \
             out html, head, meta and link. The background, the font and \
             the colours fit the app already. Use its colours as var(--text), --dim, --background, \
             --surface, --border, --ok, --warning, --error, --info, and --series-1 to --series-6 \
             in this order for the parts of a chart. The page is as wide as the chat, from 320 to \
             800 pixels, so give an svg a viewBox and no fixed width.",
            json!({
                "title": text("What it shows, on one line with at most 100 characters"),
                "html": text("The page, at most 256 KB"),
                "height": {
                    "type": "integer",
                    "description": "How high it is in the chat in pixels, from 80 to 800. 360 when \
                        it is missing. What is higher scrolls",
                },
            }),
            &["title", "html"],
        ),
    ];
    if for_schedule {
        tools.push(tool(
            FINISH,
            "Says how this run of a schedule went. Call it once, at the end of your work. Nobody \
             reads the chat when there is nothing new.",
            json!({
                "result": {
                    "type": "string",
                    "enum": ["nothing_new", "news"],
                    "description": "nothing_new only when you looked at everything that you were \
                        asked to, and there is nothing that the user should know",
                },
                "line": text("What you found, on one line with at most 300 characters"),
            }),
            &["result", "line"],
        ));
    }
    if with_helpers {
        let there =
            text("The name of another server, from linked_servers. Without one, it is this one");
        tools.extend([
            tool(
                AGENTS,
                "Lists the agents that can help you, with their models.",
                json!({ "server": there }),
                &[],
            ),
            tool(
                HELPER,
                "Hands a part of your work to another agent, which works at the same time as you, \
                 in a copy of its own of your code as it is now. Use it for work that stands on \
                 its own, or when another model fits better. At most 3 work at once. It answers \
                 at once with an id: call command_result with it to get the answer of the helper, \
                 and the commit with its work. Nothing that it changes comes into your files by \
                 itself. The user sees what it does, and answers what it asks.",
                json!({
                    "title": text("What it does, in a few words for the user"),
                    "task": text(
                        "Everything that it needs to know: the goal, the files, how to check it, \
                         and what it should answer. It does not know this chat"
                    ),
                    "agent": text(
                        "The id of the agent, from list_agents. Without one, it is the same as \
                         you. Needed on another server"
                    ),
                    "model": text("The model, from list_agents. Without one, it is the same as yours, or the usual one of another agent"),
                    "server": there,
                    "project": text(
                        "On another server: the name or the id of the project there. Without one, \
                         it is the same project as in this session"
                    ),
                    "helper": text(
                        "The id of a helper that has ended. It goes on with this task, and knows \
                         what it did before. Leave out its agent, its model and its server"
                    ),
                }),
                &["title", "task"],
            ),
        ]);
    }
    if !with_links {
        return Value::Array(tools);
    }
    let server = text("The name of the server, from linked_servers");
    let project = text(
        "The name or the id of the project there. Without one, it is the same project as in this \
         session",
    );
    tools.extend([
        tool(
            SERVERS,
            "Lists the other servers of the user that you can use, with their system, what you may \
             do there, and their projects.",
            json!({}),
            &[],
        ),
        tool(
            LOOK,
            "Reads something on another server of the user. Without a session and a path, it lists \
             the sessions of the project. With a session, it gives its messages. With a path, it \
             gives the text of this file, or the names of the files in this folder when list is \
             true.",
            json!({
                "server": server,
                "project": project,
                "session": text("The id of a session there"),
                "path": text("A file or a folder inside the project there"),
                "list": { "type": "boolean", "description": "Give the names of files" },
            }),
            &["server"],
        ),
        tool(
            RUN_THERE,
            "Runs a shell command on another server of the user, such as a build or a test for \
             its system. ADE sends the code of this session first, also what is not committed, \
             into a separate copy there. Files that Git ignores and files with secrets stay here. \
             What the command changes stays there. The user may have to approve it there. You get \
             the end of the output. There is no input, and the command ends after 30 minutes.",
            json!({
                "server": server,
                "shell_command": text("The command for /bin/sh, such as: pnpm install && pnpm test"),
                "project": project,
                "folder": text("A folder inside the folder of this session, where the command runs"),
            }),
            &["server", "shell_command"],
        ),
        tool(
            WRITE_THERE,
            "Writes a file into the separate copy that run_on_server uses, such as settings that \
             only this server needs. Use it only for files that Git ignores or does not know: \
             each run puts the others back to the code of this session. Change the code itself \
             here. Never write a secret.",
            json!({
                "server": server,
                "path": text("The file, inside the folder of this session"),
                "text": text("All of its text, at most 4,000 characters"),
                "project": project,
            }),
            &["server", "path", "text"],
        ),
    ]);
    Value::Array(tools)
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
    fn only_exact_calls_of_a_connected_app_should_need_no_approval() {
        let entry = |name: &str| Entry {
            name: name.to_owned(),
            account: name.to_owned(),
            label: "Linear".to_owned(),
        };
        let apps = [entry("linear_a1b2c3"), entry("linear2_a1b2c3")];
        let input = raw(r#"{"title":"x"}"#);
        let found = |calls: &[Call<'_>]| {
            let (app, tool) = app_tool(&apps, calls)?;
            let may = may_call_app(&app.name, &tool, &["title"], calls);
            Some((app.name.clone(), tool, may))
        };
        let name = Some("mcp__linear2_a1b2c3__make__it");
        let title = Some("linear2_a1b2c3: make__it");
        let yes = Some(("linear2_a1b2c3".to_owned(), "make__it".to_owned(), true));
        assert_eq!(found(&[call(name, title, Some(&input))]), yes);
        assert_eq!(
            found(&[call(None, title, Some(&input)), call(None, None, None)]),
            yes
        );
        let foreign = raw(r#"{"title":"x","command":"rm"}"#);
        assert!(!found(&[call(name, None, Some(&foreign))]).unwrap().2);
        assert!(!found(&[call(name, None, None)]).unwrap().2);
        for calls in [
            [call(Some("Bash"), title, Some(&input))],
            [call(name, Some("linear_a1b2c3: make__it"), Some(&input))],
            [call(Some("mcp__linear_ffffff__make"), None, Some(&input))],
            [call(None, None, Some(&input))],
        ] {
            assert_eq!(found(&calls), None);
        }
    }

    #[test]
    fn the_list_should_have_the_same_arguments_as_the_rule() {
        let listed = list(true, true, true);
        let listed = listed.as_array().unwrap();
        assert_eq!(listed.len(), TOOLS.len());
        let short = [(false, true), (true, false), (false, false)];
        let short = short.map(|(links, helpers)| list(links, helpers, false));
        assert_eq!(short.map(|all| all.as_array().unwrap().len()), [9, 11, 7]);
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
        let (access, entry) = tools.open("s", SERVER, Vec::new()).unwrap();
        let mut headers = HeaderMap::new();
        let value = entry[0]["headers"][0]["value"].as_str().unwrap();
        headers.insert(AUTHORIZATION, value.parse().unwrap());
        let caller = tools.caller(&headers).unwrap();
        assert_eq!(caller.session, "s");
        drop(access);
        assert!(caller.ended.is_cancelled() && tools.caller(&headers).is_none());
    }
}
