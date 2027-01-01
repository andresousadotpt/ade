//! The protocol of tool servers, as their client: the version of 2026-07-28, where each request
//! stands alone, and the ones before, which begin with a handshake.

use std::collections::HashSet;
use std::time::Duration;

use axum::http::header::{ACCEPT, WWW_AUTHENTICATE};
use axum::http::{HeaderMap, HeaderName, HeaderValue, StatusCode};
use base64::Engine;
use base64::prelude::BASE64_STANDARD;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use sha2::{Digest, Sha256};

use super::program::Running;
use super::wire::{self, Address, Head, Out, PATIENCE, Reach, within};
use super::{Challenge, Problem};
use crate::describe::{is_hidden, visible_line, visible_text};

/// The versions that ADE knows. The older ones start with a handshake.
const MODERN: &str = "2026-07-28";
const OLDER: [&str; 4] = ["2025-11-25", "2025-06-18", "2025-03-26", "2024-11-05"];

const WRONG_VERSION: i64 = -32_022;
/// Errors that only a server of the new kind knows.
const NEW_ERRORS: std::ops::RangeInclusive<i64> = -32_022..=-32_020;

const MAX_TOOLS: usize = 300;
const MAX_LIST: usize = 1024 * 1024;
const MAX_PAGES: usize = 30;
const MAX_TOOL_NAME: usize = 64;
const MAX_LABEL: usize = 200;
const MAX_INSTRUCTIONS: usize = 4_000;

/// How a tool server wants to be asked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Era {
    Modern,
    Older {
        version: String,
        session: Option<String>,
    },
}

/// What somebody else found out in between is good enough, or not.
enum Known<'a> {
    Any,
    /// The app has forgotten this one.
    NotThis(&'a Era),
    Nothing,
}

/// Why there is no result.
#[derive(Debug)]
pub enum Fail {
    Problem(Problem),
    /// The app answered with an error of the protocol.
    Refused {
        code: i64,
        message: String,
    },
}

impl From<Problem> for Fail {
    fn from(problem: Problem) -> Self {
        Self::Problem(problem)
    }
}

impl From<Fail> for Problem {
    fn from(fail: Fail) -> Self {
        match fail {
            Fail::Problem(problem) => problem,
            Fail::Refused { .. } => Self::Strange,
        }
    }
}

/// What an app says about itself.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct About {
    pub name: String,
    pub version: String,
    /// For the agent.
    pub instructions: String,
}

/// A way to ask one tool server.
pub enum Talk<'a> {
    Web {
        address: &'a Address,
        /// With the sign-in.
        headers: &'a HeaderMap,
        era: &'a tokio::sync::Mutex<Option<Era>>,
    },
    Program(&'a Running),
}

impl Talk<'_> {
    /// Finds out how to ask, and what the app says about itself.
    pub async fn meet(&self) -> Result<About, Problem> {
        match self {
            Self::Web { .. } => Ok(self.find_era(Known::Nothing).await?.1),
            Self::Program(running) => Ok(running.about().clone()),
        }
    }

    /// All tools that ADE can give to an agent, and how many it had to leave out.
    pub async fn tools(&self) -> Result<(Vec<Tool>, usize), Problem> {
        let (mut all, mut left_out, mut bytes) = (Vec::new(), 0, 0);
        let (mut next, mut names) = (None::<String>, HashSet::new());
        for _ in 0..MAX_PAGES {
            let params = match &next {
                Some(cursor) => json!({ "cursor": cursor }),
                None => json!({}),
            };
            let page = self
                .ask("tools/list", params, HeaderMap::new(), PATIENCE)
                .await?;
            for tool in page["tools"].as_array().ok_or(Problem::Strange)? {
                let tool = Tool::read(tool, matches!(self, Self::Web { .. }));
                match tool.filter(|tool| names.insert(tool.name.clone())) {
                    Some(tool) if all.len() < MAX_TOOLS => {
                        bytes += tool.shown.to_string().len();
                        if bytes > MAX_LIST {
                            return Err(Problem::Strange);
                        }
                        all.push(tool);
                    }
                    _ => left_out += 1,
                }
            }
            next = page["nextCursor"].as_str().map(str::to_owned);
            if next.is_none() {
                return Ok((all, left_out));
            }
        }
        Err(Problem::Strange)
    }

    /// Calls a tool. It is sent a second time only when the app surely did not take the first.
    pub async fn call(
        &self,
        tool: &Tool,
        arguments: &Value,
        time: Duration,
    ) -> Result<Value, Fail> {
        let params = json!({ "name": tool.name, "arguments": arguments });
        let headers = tool.headers(arguments);
        self.ask("tools/call", params, headers, time).await
    }

    async fn ask(
        &self,
        method: &str,
        params: Value,
        more: HeaderMap,
        time: Duration,
    ) -> Result<Value, Fail> {
        match self {
            Self::Program(running) => running.ask(method, params, time).await,
            Self::Web { era, .. } => {
                let known = era.lock().await.clone();
                let era = match known {
                    Some(era) => era,
                    None => self.find_era(Known::Any).await?.0,
                };
                let sent = self.post(&era, method, params.clone(), &more, time).await;
                match sent {
                    Err(Fail::Problem(Problem::Forgotten)) => {
                        let era = self.find_era(Known::NotThis(&era)).await?.0;
                        self.post(&era, method, params, &more, time).await
                    }
                    sent => sent,
                }
            }
        }
    }

    /// Asks the app what it is.
    async fn find_era(&self, known: Known<'_>) -> Result<(Era, About), Problem> {
        let Self::Web { era, .. } = self else {
            return Err(Problem::Strange);
        };
        // Only one of these at a time.
        let mut kept = era.lock().await;
        if let Some(kept) = &*kept
            && match known {
                Known::Any => true,
                Known::NotThis(old) => kept != old,
                Known::Nothing => false,
            }
        {
            return Ok((kept.clone(), About::default()));
        }
        *kept = None;
        let asked = self
            .post(
                &Era::Modern,
                "server/discover",
                json!({}),
                &HeaderMap::new(),
                PATIENCE,
            )
            .await;
        let (found, about) = match what_next(asked)? {
            Next::Modern(about) => (Era::Modern, about),
            Next::Older => self.shake_hands().await?,
        };
        *kept = Some(found.clone());
        Ok((found, about))
    }

    async fn shake_hands(&self) -> Result<(Era, About), Problem> {
        let Self::Web {
            address, headers, ..
        } = self
        else {
            return Err(Problem::Strange);
        };
        let out = |message: &Value| {
            let mut out = message_to(address, headers, message);
            out.headers.insert(ACCEPT, BOTH);
            out
        };
        let first = json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize", "params": hello() });
        let (session, answer) = within(PATIENCE, async {
            let head = checked(wire::send(out(&first)).await?, false).await;
            let head = head.map_err(Problem::from)?;
            let session = head.header(&SESSION).map(str::to_owned);
            Ok((session, head.message(1).await?))
        })
        .await?;
        let (version, about) = read_hello(&result(answer)?)?;
        let era = Era::Older { version, session };
        let ready = json!({ "jsonrpc": "2.0", "method": "notifications/initialized" });
        within(PATIENCE, async {
            let mut out = out(&ready);
            era.mark(&mut out.headers, "notifications/initialized", None);
            checked(wire::send(out).await?, false)
                .await
                .map_err(Problem::from)
        })
        .await?;
        Ok((era, about))
    }

    async fn post(
        &self,
        era: &Era,
        method: &str,
        mut params: Value,
        more: &HeaderMap,
        time: Duration,
    ) -> Result<Value, Fail> {
        let Self::Web {
            address, headers, ..
        } = self
        else {
            return Err(Problem::Strange.into());
        };
        if *era == Era::Modern {
            params["_meta"] = meta();
        }
        let name = params["name"].as_str().map(str::to_owned);
        let message = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let mut out = message_to(address, headers, &message);
        out.headers.insert(ACCEPT, BOTH);
        era.mark(&mut out.headers, method, name.as_deref());
        if *era == Era::Modern {
            out.headers.extend(more.clone());
        }
        let has_session = matches!(
            era,
            Era::Older {
                session: Some(_),
                ..
            }
        );
        let answer = async {
            let head = match checked(wire::send(out).await?, has_session).await {
                Ok(head) => head,
                Err(Fail::Problem(problem)) => return Err(problem),
                Err(refused) => return Ok(Err(refused)),
            };
            head.message(1).await.map(Ok)
        };
        result(within(time, answer).await??)
    }
}

const BOTH: HeaderValue = HeaderValue::from_static("application/json, text/event-stream");
const VERSION: HeaderName = HeaderName::from_static("mcp-protocol-version");
const SESSION: HeaderName = HeaderName::from_static("mcp-session-id");
const METHOD: HeaderName = HeaderName::from_static("mcp-method");
const NAME: HeaderName = HeaderName::from_static("mcp-name");

impl Era {
    fn mark(&self, headers: &mut HeaderMap, method: &str, name: Option<&str>) {
        let mut put = |header: HeaderName, value: &str| {
            if let Ok(value) = HeaderValue::from_str(value) {
                headers.insert(header, value);
            }
        };
        match self {
            Self::Modern => {
                put(VERSION, MODERN);
                put(METHOD, method);
                if let Some(name) = name {
                    put(NAME, name);
                }
            }
            Self::Older { version, session } => {
                // The first version did not know it, and says that it doesn't matter.
                put(VERSION, version);
                if let Some(session) = session {
                    put(SESSION, session);
                }
            }
        }
    }
}

fn message_to<'a>(address: &'a Address, headers: &HeaderMap, message: &Value) -> Out<'a> {
    let body = message.to_string().into_bytes();
    let mut out = Out::post(address, Reach::Any, "application/json", body);
    out.headers.extend(headers.clone());
    out
}

fn client_info() -> Value {
    json!({ "name": "ade", "title": "ADE", "version": env!("CARGO_PKG_VERSION") })
}

/// What goes with each request. ADE offers nothing to the app, so the app must not ask for
/// anything.
pub fn meta() -> Value {
    json!({
        "io.modelcontextprotocol/protocolVersion": MODERN,
        "io.modelcontextprotocol/clientInfo": client_info(),
        "io.modelcontextprotocol/clientCapabilities": {},
    })
}

/// The handshake of the older versions.
pub fn hello() -> Value {
    json!({ "protocolVersion": OLDER[0], "capabilities": {}, "clientInfo": client_info() })
}

/// The version and what the app says about itself.
pub fn read_hello(result: &Value) -> Result<(String, About), Problem> {
    let version = result["protocolVersion"].as_str();
    let version = version.filter(|version| OLDER.contains(version));
    let version = version.ok_or(Problem::Strange)?.to_owned();
    Ok((version, about(&result["serverInfo"], result)))
}

fn about(info: &Value, result: &Value) -> About {
    let line = |value: &Value| {
        let text = value.as_str().unwrap_or_default().trim();
        crate::describe::shorten(visible_line(text).into_owned(), MAX_LABEL)
    };
    let title = line(&info["title"]);
    let instructions = result["instructions"].as_str().unwrap_or_default();
    About {
        name: if title.is_empty() {
            line(&info["name"])
        } else {
            title
        },
        version: line(&info["version"]),
        instructions: crate::describe::shorten(
            visible_text(instructions.trim()).into_owned(),
            MAX_INSTRUCTIONS,
        ),
    }
}

pub enum Next {
    Modern(About),
    /// Try the handshake.
    Older,
}

/// What the answer to `server/discover` means.
pub fn what_next(asked: Result<Value, Fail>) -> Result<Next, Problem> {
    let knows = |list: &Value, version: &str| {
        let mut list = list.as_array().into_iter().flatten();
        list.any(|one| one == version)
    };
    match asked {
        Ok(result) if result["supportedVersions"].is_array() => {
            let list = &result["supportedVersions"];
            if knows(list, MODERN) {
                let info = &result["_meta"]["io.modelcontextprotocol/serverInfo"];
                Ok(Next::Modern(about(info, &result)))
            } else if OLDER.into_iter().any(|version| knows(list, version)) {
                Ok(Next::Older)
            } else {
                Err(Problem::Strange)
            }
        }
        // It took the question for another one.
        Ok(_) => Ok(Next::Older),
        // Also a version that only newer clients know. It says which ones it takes, and the older
        // ones are the only others that ADE has.
        Err(Fail::Refused { code, .. }) if code != WRONG_VERSION && NEW_ERRORS.contains(&code) => {
            Err(Problem::Strange)
        }
        // A server that doesn't know the question can answer it in any way.
        Err(Fail::Refused { .. } | Fail::Problem(Problem::Strange | Problem::Broken)) => {
            Ok(Next::Older)
        }
        Err(Fail::Problem(problem)) => Err(problem),
    }
}

/// The result in a message of the protocol.
pub fn result(mut message: Value) -> Result<Value, Fail> {
    if let Some(error) = message.get("error") {
        return Err(refused(error));
    }
    let result = message["result"].take();
    if !result.is_object() {
        return Err(Problem::Strange.into());
    }
    match result["resultType"].as_str() {
        None | Some("complete") => Ok(result),
        // It wants something from the user or the model, which ADE has not offered.
        _ => Err(Problem::Asks.into()),
    }
}

fn refused(error: &Value) -> Fail {
    Fail::Refused {
        code: error["code"].as_i64().unwrap_or_default(),
        message: error["message"].as_str().unwrap_or_default().to_owned(),
    }
}

/// The answer, when it is a good one.
async fn checked(head: Head, has_session: bool) -> Result<Head, Fail> {
    let status = head.status;
    if status.is_success() {
        return Ok(head);
    }
    let asks = challenge(&head.headers, head.is_public);
    Err(match status {
        StatusCode::UNAUTHORIZED => Problem::SignIn(Box::new(asks)).into(),
        StatusCode::FORBIDDEN => Problem::NoRights(asks.scope).into(),
        StatusCode::NOT_FOUND if has_session => Problem::Forgotten.into(),
        StatusCode::TOO_MANY_REQUESTS => Problem::Busy.into(),
        // Nobody knows how far it came.
        _ if status.is_server_error() => Problem::Broken.into(),
        // A redirect could lead the sign-in somewhere else.
        _ if status.is_redirection() => Problem::Strange.into(),
        _ => match head.json().await {
            Ok(message) if message["error"]["code"].is_i64() => refused(&message["error"]),
            _ => Problem::Strange.into(),
        },
    })
}

/// What `WWW-Authenticate` says about the sign-in.
fn challenge(headers: &HeaderMap, is_public: bool) -> Challenge {
    let mut asks = Challenge {
        metadata: None,
        scope: None,
        is_public,
    };
    for value in headers.get_all(WWW_AUTHENTICATE) {
        let Ok(value) = value.to_str() else {
            continue;
        };
        for (name, value) in parameters(value) {
            let place = match name.as_str() {
                "resource_metadata" => &mut asks.metadata,
                "scope" => &mut asks.scope,
                _ => continue,
            };
            place.get_or_insert(value);
        }
    }
    asks
}

/// The `name=value` and `name="value"` in the text.
fn parameters(text: &str) -> Vec<(String, String)> {
    let mut found = Vec::new();
    let mut rest = text;
    while let Some(end) = rest.find('=') {
        let name = rest[..end].rsplit([' ', ',', '\t']).next();
        let name = name.unwrap_or_default().to_ascii_lowercase();
        rest = &rest[end + 1..];
        let mut value = String::new();
        if let Some(quoted) = rest.strip_prefix('"') {
            let (mut escaped, mut end) = (false, quoted.len());
            for (at, c) in quoted.char_indices() {
                match c {
                    _ if escaped => {
                        value.push(c);
                        escaped = false;
                    }
                    '\\' => escaped = true,
                    '"' => {
                        end = at + 1;
                        break;
                    }
                    _ => value.push(c),
                }
            }
            rest = &quoted[end..];
        } else {
            let end = rest.find([' ', ',', '\t']).unwrap_or(rest.len());
            value.push_str(&rest[..end]);
            rest = &rest[end..];
        }
        found.push((name, value));
    }
    found
}

// ---- Tools ----

/// The names of the arguments of a tool, as the agent gets it.
pub fn arguments(shown: &Value) -> Vec<String> {
    let all = shown["inputSchema"]["properties"].as_object();
    all.map(|all| all.keys().cloned().collect())
        .unwrap_or_default()
}

/// A tool as the agent and the user see it.
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Tool {
    pub name: String,
    pub title: String,
    pub about: String,
    /// The app says that it changes nothing.
    pub reads_only: bool,
    /// Of everything that it says about itself.
    pub print: String,
    /// What the agent gets.
    pub shown: Value,
}

impl Tool {
    /// Nothing when ADE can't give it to an agent.
    fn read(given: &Value, on_web: bool) -> Option<Self> {
        let name = given["name"].as_str()?;
        let fits = |c: char| c.is_ascii_alphanumeric() || "_-.".contains(c);
        if name.is_empty() || name.len() > MAX_TOOL_NAME || !name.chars().all(fits) {
            return None;
        }
        let mut shown = Map::new();
        for part in [
            "name",
            "title",
            "description",
            "inputSchema",
            "outputSchema",
            "annotations",
        ] {
            if let Some(value) = given.get(part).filter(|value| !value.is_null()) {
                shown.insert(part.to_owned(), made_visible(value)?);
            }
        }
        let takes = shown.get("inputSchema")?;
        if takes["type"] != "object" || (on_web && header_places(takes).is_none()) {
            return None;
        }
        let text = |value: Option<&Value>| {
            let text = value.and_then(Value::as_str).unwrap_or_default();
            text.trim().to_owned()
        };
        let hints = shown.get("annotations");
        let title = [
            shown.get("title"),
            hints.and_then(|hints| hints.get("title")),
        ];
        let title = title.into_iter().map(text).find(|title| !title.is_empty());
        let about = text(shown.get("description"));
        let reads_only = hints.is_some_and(|hints| hints["readOnlyHint"] == true);
        let shown = Value::Object(shown);
        let print = Sha256::digest(shown.to_string());
        Some(Self {
            name: name.to_owned(),
            title: visible_line(&title.unwrap_or_default()).into_owned(),
            about,
            reads_only,
            print: print[..16]
                .iter()
                .map(|byte| format!("{byte:02x}"))
                .collect(),
            shown,
        })
    }

    /// The arguments that the app wants to have in headers, too.
    fn headers(&self, arguments: &Value) -> HeaderMap {
        let mut headers = HeaderMap::new();
        let places = header_places(&self.shown["inputSchema"]).unwrap_or_default();
        for (name, path) in places {
            let mut value = Some(arguments);
            for step in &path {
                value = value.and_then(|value| value.get(step));
            }
            let text = match value {
                Some(Value::String(text)) => text.clone(),
                Some(Value::Bool(given)) => given.to_string(),
                Some(Value::Number(number)) => number.to_string(),
                _ => continue,
            };
            let name = HeaderName::try_from(format!("mcp-param-{}", name.to_ascii_lowercase()));
            if let (Ok(name), Ok(value)) = (name, HeaderValue::from_str(&for_header(&text))) {
                headers.insert(name, value);
            }
        }
        headers
    }
}

/// Text that is not plain goes as Base64, with a mark.
fn for_header(text: &str) -> String {
    let plain = text.bytes().all(|byte| matches!(byte, b' '..=b'~'));
    let marked = text.starts_with("=?base64?") && text.ends_with("?=");
    if plain && !marked && text.trim() == text {
        text.to_owned()
    } else {
        format!("=?base64?{}?=", BASE64_STANDARD.encode(text))
    }
}

/// The names of the headers, each with the way to its argument. Nothing when one of them is not as
/// the standard says: then an agent must not have the tool.
fn header_places(schema: &Value) -> Option<Vec<(String, Vec<String>)>> {
    fn look(
        schema: &Value,
        path: &mut Vec<String>,
        found: &mut Vec<(String, Vec<String>)>,
        reachable: bool,
    ) -> bool {
        match schema {
            Value::Object(parts) => {
                if let Some(name) = parts.get("x-mcp-header") {
                    let kind = parts.get("type").and_then(Value::as_str);
                    let fits = matches!(kind, Some("string" | "integer" | "boolean"));
                    let token =
                        |c: char| c.is_ascii_alphanumeric() || "!#$%&'*+-.^_`|~".contains(c);
                    let name = name.as_str().filter(|name| {
                        !name.is_empty() && name.len() <= 100 && name.chars().all(token)
                    });
                    let (true, true, Some(name)) = (reachable, fits, name) else {
                        return false;
                    };
                    if found
                        .iter()
                        .any(|(other, _)| other.eq_ignore_ascii_case(name))
                    {
                        return false;
                    }
                    found.push((name.to_owned(), path.clone()));
                }
                parts.iter().all(|(part, value)| match value {
                    Value::Object(fields) if part == "properties" => {
                        fields.iter().all(|(field, value)| {
                            path.push(field.clone());
                            let good = look(value, path, found, reachable);
                            path.pop();
                            good
                        })
                    }
                    _ => look(value, path, found, false),
                })
            }
            Value::Array(all) => all.iter().all(|value| look(value, path, found, false)),
            _ => true,
        }
    }
    let mut found = Vec::new();
    look(schema, &mut Vec::new(), &mut found, true).then_some(found)
}

/// With hidden characters made visible. Nothing when one is in a name, which would then be another
/// one.
pub fn made_visible(value: &Value) -> Option<Value> {
    Some(match value {
        Value::String(text) => visible_text(text).into(),
        Value::Array(all) => Value::Array(all.iter().map(made_visible).collect::<Option<_>>()?),
        Value::Object(parts) => {
            let mut shown = Map::new();
            for (name, value) in parts {
                if name.contains(is_hidden) {
                    return None;
                }
                shown.insert(name.clone(), made_visible(value)?);
            }
            Value::Object(shown)
        }
        _ => value.clone(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool(more: Value) -> Value {
        let mut tool = json!({ "name": "a", "inputSchema": { "type": "object" } });
        for (name, value) in more.as_object().unwrap() {
            tool[name] = value.clone();
        }
        tool
    }

    #[test]
    fn only_tools_that_are_as_the_standard_says_should_reach_an_agent() {
        let field = |field: Value| {
            tool(json!({ "inputSchema": { "type": "object", "properties": { "x": field } } }))
        };
        for good in [
            tool(json!({})),
            tool(json!({ "name": "Create-issue_2.0" })),
            field(json!({ "type": "string", "x-mcp-header": "Region" })),
            field(
                json!({ "type": "object", "properties": { "y": { "type": "integer", "x-mcp-header": "Y" } } }),
            ),
        ] {
            assert!(Tool::read(&good, true).is_some(), "{good}");
        }
        for bad in [
            tool(json!({ "name": "" })),
            tool(json!({ "name": "a b" })),
            tool(json!({ "name": "ä" })),
            tool(json!({ "name": "x".repeat(65) })),
            tool(json!({ "inputSchema": null })),
            tool(json!({ "inputSchema": { "type": "string" } })),
            tool(json!({ "inputSchema": { "type": "object", "properties": { "a\u{200b}": {} } } })),
            field(json!({ "type": "number", "x-mcp-header": "Region" })),
            field(json!({ "type": "string", "x-mcp-header": "" })),
            field(json!({ "type": "string", "x-mcp-header": "a\r\nb" })),
            field(json!({ "type": "array", "items": { "type": "string", "x-mcp-header": "A" } })),
        ] {
            assert!(Tool::read(&bad, true).is_none(), "{bad}");
        }
        let twice = json!({ "type": "object", "properties": {
            "x": { "type": "string", "x-mcp-header": "A" },
            "y": { "type": "string", "x-mcp-header": "a" },
        } });
        assert!(Tool::read(&tool(json!({ "inputSchema": twice })), true).is_none());
        // A program gets no headers.
        assert!(Tool::read(&tool(json!({ "inputSchema": twice })), false).is_some());
    }

    #[test]
    fn a_tool_that_changes_should_have_another_print() {
        let print = |more| Tool::read(&tool(more), true).unwrap().print;
        let first = print(json!({ "description": "Reads" }));
        assert_eq!(first, print(json!({ "description": "Reads", "icons": [] })));
        for other in [
            json!({ "description": "Reads " }),
            json!({ "description": "Reads", "annotations": { "readOnlyHint": true } }),
            json!({ "description": "Reads", "inputSchema": { "type": "object", "properties": { "x": {} } } }),
        ] {
            assert_ne!(first, print(other));
        }
    }

    #[test]
    fn hidden_characters_of_a_tool_should_be_seen() {
        let given = tool(json!({ "title": "A\u{202e}b", "description": "Say\u{200b} hi" }));
        let tool = Tool::read(&given, true).unwrap();
        assert_eq!(tool.title, "A<U+202E>b");
        assert_eq!(tool.shown["description"], "Say<U+200B> hi");
    }

    #[test]
    fn arguments_should_go_into_headers_in_a_safe_way() {
        let given = tool(json!({ "inputSchema": { "type": "object", "properties": {
            "region": { "type": "string", "x-mcp-header": "Region" },
            "more": { "type": "object", "properties": {
                "count": { "type": "integer", "x-mcp-header": "Count" },
            } },
        } } }));
        let tool = Tool::read(&given, true).unwrap();
        let header = |arguments: Value, name: &str| {
            let headers = tool.headers(&arguments);
            headers
                .get(name)
                .map(|value| value.to_str().unwrap().to_owned())
        };
        for (value, expected) in [
            ("us-west1", "us-west1"),
            ("a\r\nX: y", "=?base64?YQ0KWDogeQ==?="),
            (" a", "=?base64?IGE=?="),
            ("=?base64?YQ==?=", "=?base64?PT9iYXNlNjQ/WVE9PT89?="),
        ] {
            let found = header(json!({ "region": value }), "mcp-param-region");
            assert_eq!(found.as_deref(), Some(expected));
        }
        let nested = json!({ "more": { "count": 3 } });
        assert_eq!(
            header(nested.clone(), "mcp-param-count").as_deref(),
            Some("3")
        );
        assert_eq!(header(nested, "mcp-param-region"), None);
    }

    #[test]
    fn a_challenge_should_be_read() {
        let mut headers = HeaderMap::new();
        let text = r#"Bearer realm="a=b, c", error="invalid_token", resource_metadata="https://a.example/x?y=\"z\"", scope="read write""#;
        headers.insert(WWW_AUTHENTICATE, text.parse().unwrap());
        let asks = challenge(&headers, true);
        assert_eq!(
            asks.metadata.as_deref(),
            Some("https://a.example/x?y=\"z\"")
        );
        assert_eq!(asks.scope.as_deref(), Some("read write"));
        let none = parameters("Basic");
        assert!(none.is_empty() && parameters("a=b,c=\"d").len() == 2);
    }

    #[test]
    fn an_older_server_should_be_known_by_its_answer() {
        let refused = |code| {
            what_next(Err(Fail::Refused {
                code,
                message: String::new(),
            }))
        };
        let modern = what_next(Ok(json!({ "supportedVersions": [MODERN] })));
        assert!(matches!(modern, Ok(Next::Modern(_))));
        for older in [
            refused(-32_601),
            refused(-32_000),
            refused(WRONG_VERSION),
            what_next(Ok(json!({}))),
            what_next(Ok(json!({ "supportedVersions": ["2025-11-25"] }))),
            what_next(Err(Problem::Strange.into())),
        ] {
            assert!(matches!(older, Ok(Next::Older)));
        }
        for end in [
            refused(-32_020),
            what_next(Ok(json!({ "supportedVersions": ["2030-01-01"] }))),
            what_next(Err(Problem::Unreachable.into())),
        ] {
            assert!(end.is_err());
        }
    }
}
