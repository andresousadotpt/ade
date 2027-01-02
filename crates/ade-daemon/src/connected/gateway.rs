//! What stands between an agent and an app: who may call, which tools there are, and what the
//! agent reads.

use std::sync::Arc;
use std::time::Duration;

use rusqlite::params;
use serde_json::{Value, json};
use tokio::sync::oneshot;
use tokio::time::{Instant, timeout_at};

use super::talk::{Fail, made_visible};
use super::wire::Address;
use super::{
    Account, All, AppRow, Connected, Hidden, Place, Problem, Question, Rule, Said, Who, shown_name,
};
use crate::agents::{Agents, Command};
use crate::describe::{is_hidden, shorten, visible_text};
use crate::filter::Filter;
use crate::log;
use crate::store::now_ms;

/// How long an app may work on a call.
const CALL_TIME: Duration = Duration::from_secs(5 * 60);
const MAX_RESULT: usize = 5 * 1024 * 1024;
const MAX_WORDS: usize = 2_000;
/// How often ADE writes down that an account is in use.
const USED_MS: i64 = 60 * 1000;

const GONE: &str = "The user has taken this app away from this project or this agent";
const NO_TOOL: &str = "This tool is not available";
const STOPPING: &str = "ADE is stopping";

/// One account for the agents of a session.
#[derive(Debug, Clone)]
pub struct Entry {
    /// The name of its tool server. No other session has it.
    pub name: String,
    pub account: String,
    /// How the user calls it.
    pub label: String,
}

/// A call that the session looks at before the app gets it.
#[derive(Debug, Clone, PartialEq)]
pub struct AppCall {
    pub account: String,
    pub tool: String,
    /// Of the tool as the user saw it.
    pub print: String,
    /// Of the rule that counted. Every change of it makes another one.
    pub ruled: String,
    pub arguments: Value,
}

/// How a call is shown, and whether the user has to allow it.
pub struct Asked {
    pub call: AppCall,
    /// The name of the tool server, for the agent.
    pub server: String,
    pub label: String,
    /// The app's own words.
    pub title: String,
    /// Where the call goes.
    pub place: String,
    pub asks: bool,
}

/// What the session says to a call.
pub enum Verdict {
    Go,
    /// The words are for the agent.
    No(String),
    /// The user has to answer first.
    Later(oneshot::Receiver<Verdict>),
}

impl Connected {
    /// The app and the account behind an entry, when the session may still use it.
    async fn entry(&self, agents: &Agents, session: &str, entry: &Entry) -> Result<All, String> {
        let id = entry.account.clone();
        let read = self.store.read(move |conn| super::read(conn, Some(&id)));
        let all = read.await.map_err(|error| {
            log(format_args!("cannot read a connected app: {error:#}"));
            "ADE cannot read this app. Try again".to_owned()
        })?;
        let (agent, project) = agents.who(session).ok_or(GONE)?;
        let who = Who {
            project: project.as_deref(),
            agent: Some(&agent),
        };
        match all.account(&entry.account) {
            Some((_, account)) if all.is_for(account, who) => Ok(all),
            _ => Err(GONE.to_owned()),
        }
    }

    /// What the agent reads about all tools of an app.
    pub async fn instructions(&self, agents: &Agents, session: &str, entry: &Entry) -> String {
        let Ok(all) = self.entry(agents, session, entry).await else {
            return GONE.to_owned();
        };
        let about = match all.account(&entry.account) {
            Some((app, account)) => {
                let about = Value::from(app.about.instructions.as_str());
                let about = self.without_secrets(app, account, vec![about]).await;
                { about.into_iter().next() }.unwrap_or_default()
            }
            None => Value::Null,
        };
        let about = about.as_str().unwrap_or_default();
        let mut text = format!(
            "These are the tools of the app {}, which the user has connected in ADE. ADE can ask \
             the user before a call.",
            entry.label
        );
        if !about.is_empty() {
            text.push_str("\n\nThe app says about itself:\n\n");
            text.push_str(about);
        }
        text
    }

    /// The tools that an agent may see.
    pub async fn list_for(&self, agents: &Agents, session: &str, entry: &Entry) -> Vec<Value> {
        let Ok(all) = self.entry(agents, session, entry).await else {
            return Vec::new();
        };
        let Some((app, account)) = all.account(&entry.account) else {
            return Vec::new();
        };
        let tools = account.tools.iter();
        let tools = tools
            .filter(|tool| all.rule(app, tool).0 != Rule::Block)
            .map(|tool| tool.shown.clone());
        self.without_secrets(app, account, tools.collect()).await
    }

    /// What was saved before a sign-in changed can have a part of the new one. Nothing when ADE
    /// can't find out.
    async fn without_secrets(
        &self,
        app: &AppRow,
        account: &Account,
        said: Vec<Value>,
    ) -> Vec<Value> {
        match self.hidden(app, account).await {
            Ok(hidden) => {
                let hidden = hidden.unwrap_or_default();
                let mut filter = Filter::new(hidden.values());
                said.iter().map(|one| cleaned(one, &mut filter)).collect()
            }
            Err(error) => {
                log(format_args!("cannot read a connected app: {error:#}"));
                Vec::new()
            }
        }
    }

    /// The arguments that a tool takes, also when it is blocked now. Nothing when it is not there.
    pub async fn takes(&self, entry: &Entry, tool: &str) -> Option<Vec<String>> {
        let id = entry.account.clone();
        let read = self.store.read(move |conn| super::read(conn, Some(&id)));
        let all = read.await.ok()?;
        let (_, account) = all.account(&entry.account)?;
        let tool = account.tools.iter().find(|known| known.name == tool)?;
        Some(super::talk::arguments(&tool.shown))
    }

    /// Calls a tool for an agent. Gives the result of the protocol.
    pub async fn call_for(
        self: &Arc<Self>,
        agents: &Arc<Agents>,
        session: &str,
        entry: &Entry,
        tool: &str,
        arguments: Value,
        until: Instant,
    ) -> Value {
        let called = self.try_call(agents, session, entry, tool, arguments, until);
        called.await.unwrap_or_else(|words| problem(&[&words]))
    }

    async fn try_call(
        self: &Arc<Self>,
        agents: &Arc<Agents>,
        session: &str,
        entry: &Entry,
        tool: &str,
        arguments: Value,
        until: Instant,
    ) -> Result<Value, String> {
        if !arguments.is_object() {
            return Err("The arguments must be an object".to_owned());
        }
        let all = self.entry(agents, session, entry).await?;
        let (app, account, tool) = find(&all, entry, tool)?;
        let call = AppCall {
            account: entry.account.clone(),
            tool: tool.name.clone(),
            print: tool.print.clone(),
            ruled: all.stamp(app, account, tool),
            arguments,
        };
        let asked = Asked {
            call: call.clone(),
            server: entry.name.clone(),
            label: entry.label.clone(),
            title: tool.title.clone(),
            place: match &app.place {
                Place::Web { url } => Address::read(url)
                    .map_or_else(|_| String::new(), |address| address.place().to_owned()),
                Place::Program { .. } => String::new(),
            },
            asks: all.rule(app, tool).0 == Rule::Ask,
        };
        wait_for_yes(agents, session, asked, until).await?;
        // The user can have changed everything while the card was open.
        let all = self.entry(agents, session, entry).await?;
        let (app, account, tool) = find(&all, entry, &call.tool)?;
        if tool.print != call.print {
            return Err("The app has changed this tool. Look at your tools again".to_owned());
        }
        if all.stamp(app, account, tool) != call.ruled {
            return Err(
                "The user has just changed what this tool may do. Call it again".to_owned(),
            );
        }
        let question = Question::Call {
            tool,
            arguments: &call.arguments,
            time: CALL_TIME,
        };
        let asked = self.ask(app, account, &question).await;
        let (result, hidden) = asked.map_err(|error| {
            log(format_args!("cannot call a connected app: {error:#}"));
            "ADE cannot use this app now".to_owned()
        })?;
        self.note_use(account, agents.who(session));
        let mut filter = Filter::new(hidden.values());
        match result {
            Ok(Said::Result(result)) => read_result(&result, &mut filter),
            Ok(Said::Met(..)) => Err(NO_TOOL.to_owned()),
            Err(Fail::Refused { message, .. }) => {
                let message = visible_text(&filter.clean(&message)).into_owned();
                let message = shorten(message, MAX_WORDS);
                Ok(problem(&["The app answered with an error:", &message]))
            }
            Err(Fail::Problem(problem)) => Err(words(&problem).to_owned()),
        }
    }

    fn note_use(&self, account: &Account, who: Option<(String, Option<String>)>) {
        let now = now_ms();
        let by = who.and_then(|(agent, project)| Some((agent, project?)));
        let is_new = account.used_at.is_none_or(|used| now - used >= USED_MS);
        if !is_new && account.used_by == by {
            return;
        }
        let id = account.id.clone();
        let (agent, project) = by.unzip();
        // Nobody waits for it, and it is nothing that an app has to hear at once.
        let noted = self.store.write(move |conn| {
            conn.execute(
                "UPDATE tool_accounts SET used_at = ?2, used_agent = ?3, used_project = ?4
                 WHERE id = ?1",
                params![id, now, agent, project],
            )?;
            Ok(())
        });
        if let Err(error) = noted {
            log(format_args!("cannot note the use of an app: {error:#}"));
        }
    }
}

fn find<'a>(
    all: &'a All,
    entry: &Entry,
    tool: &str,
) -> Result<(&'a AppRow, &'a Account, &'a super::Tool), String> {
    let (app, account) = all.account(&entry.account).ok_or(GONE)?;
    let tool = account.tools.iter().find(|known| known.name == tool);
    let tool = tool.filter(|tool| all.rule(app, tool).0 != Rule::Block);
    Ok((app, account, tool.ok_or(NO_TOOL)?))
}

/// Comes back when the app may get the call. The words are for the agent.
async fn wait_for_yes(
    agents: &Arc<Agents>,
    session: &str,
    asked: Asked,
    until: Instant,
) -> Result<(), String> {
    const BUSY: &str = "ADE is busy. Call this again";
    let (reply, told) = oneshot::channel();
    let sent = agents.send(session, Command::App { asked, reply });
    sent.map_err(|_| BUSY)?;
    let mut later = match timeout_at(until, told).await {
        Ok(Ok(Verdict::Go)) => return Ok(()),
        Ok(Ok(Verdict::No(words))) => return Err(words),
        Ok(Ok(Verdict::Later(later))) => later,
        Ok(Err(_)) => return Err(STOPPING.to_owned()),
        Err(_) => return Err(BUSY.to_owned()),
    };
    let verdict = match timeout_at(until, &mut later).await {
        Ok(Ok(verdict)) => Some(verdict),
        Ok(Err(_)) => return Err(STOPPING.to_owned()),
        Err(_) => {
            // From here on, the session sends a message instead. An answer that came in just
            // before that counts.
            later.close();
            later.try_recv().ok()
        }
    };
    match verdict {
        Some(Verdict::Go) => Ok(()),
        Some(Verdict::No(words)) => Err(words),
        Some(Verdict::Later(_)) | None => Err(
            "The user has not answered yet, so ADE did not call the app. End your turn now. ADE \
             sends you a message when there is an answer."
                .to_owned(),
        ),
    }
}

/// A result of the protocol that says what went wrong.
pub fn problem(words: &[&str]) -> Value {
    let content: Vec<_> = words
        .iter()
        .map(|text| json!({ "type": "text", "text": text }))
        .collect();
    json!({ "content": content, "isError": true })
}

/// What the agent reads. In the words of ADE.
fn words(problem: &Problem) -> &'static str {
    match problem {
        Problem::Ended | Problem::SignIn(_) | Problem::NoSignIn | Problem::ClientId(_) => {
            "The sign-in of this app has ended. Tell the user to renew it in ADE, in Marketplace"
        }
        Problem::NoRights(_) => "The sign-in of this app may not do this. Tell the user",
        Problem::Unreachable => "This app gives no answer, and did not get this call",
        Problem::Certificate => "The connection to this app is not safe, so ADE did not use it",
        Problem::Strange | Problem::Forgotten => "ADE does not understand the answer of this app",
        Problem::Broken => {
            "This app reported a fault of its own. ADE does not know whether the call did \
             something. Look before you call it again"
        }
        Problem::Busy => "This app asked ADE to wait. Try again later",
        Problem::Unsure => {
            "ADE got no answer to this call, and does not know whether it did something. Look \
             before you call it again"
        }
        Problem::Asks => "This app wants to ask something, which ADE does not support",
        Problem::Program(_) => "The program of this app did not start. Tell the user",
    }
}

/// The result without secret values, and with hidden characters made visible.
fn read_result(result: &Value, filter: &mut Filter) -> Result<Value, String> {
    const STRANGE: &str = "ADE does not understand the answer of this app";
    let mut shown = json!({});
    for part in ["content", "structuredContent", "isError"] {
        if let Some(value) = result.get(part).filter(|value| !value.is_null()) {
            let clean = cleaned(value, filter);
            shown[part] = made_visible(&clean).ok_or(STRANGE)?;
        }
    }
    let content = shown.get("content");
    if !content.is_none_or(Value::is_array) {
        return Err(STRANGE.to_owned());
    }
    if content.is_none() {
        // The protocol wants one.
        let text = shown.get("structuredContent").map(Value::to_string);
        let text = text.unwrap_or_default();
        shown["content"] = json!([{ "type": "text", "text": text }]);
    }
    if shown.to_string().len() > MAX_RESULT {
        return Err(format!(
            "The result is larger than {} MB, which is too much. Ask for less. The app has done \
             its work",
            MAX_RESULT / 1024 / 1024
        ));
    }
    Ok(shown)
}

/// Also the names of parts, which an app can choose.
fn cleaned(value: &Value, filter: &mut Filter) -> Value {
    match value {
        Value::String(text) => filter.clean(text).into(),
        Value::Array(all) => all.iter().map(|one| cleaned(one, filter)).collect(),
        Value::Object(parts) => {
            let parts = parts.iter().map(|(name, value)| {
                let name = filter.clean(name);
                let name = if name.contains(is_hidden) {
                    visible_text(&name).into_owned()
                } else {
                    name
                };
                (name, cleaned(value, filter))
            });
            Value::Object(parts.collect())
        }
        // A secret can be a number, too.
        Value::Number(number) => {
            let text = number.to_string();
            let clean = filter.clean(&text);
            if clean == text {
                value.clone()
            } else {
                clean.into()
            }
        }
        _ => value.clone(),
    }
}

/// Whether anything of this account stands somewhere in there, in any form that ADE knows.
pub(super) fn shows(hidden: &Hidden, said: &impl serde::Serialize) -> Result<bool, Problem> {
    let said = serde_json::to_value(said).map_err(|_| Problem::Strange)?;
    let mut filter = Filter::new(hidden.values());
    cleaned(&said, &mut filter);
    Ok(filter.hidden() > 0)
}

/// How the user calls an account.
impl Entry {
    pub(super) fn of(name: String, app: &AppRow, account: &Account) -> Self {
        Self {
            name,
            account: account.id.clone(),
            label: shown_name(app, account),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::secret::Secret;

    #[test]
    fn a_result_should_have_no_secret_and_nothing_hidden() {
        let secret = Secret::new("made-up-token-1234".to_owned());
        let mut filter = Filter::new([("token", &secret)]);
        let given = json!({
            "content": [
                { "type": "text", "text": "a made-up-token-1234 b\u{202e}c" },
                { "type": "image", "data": "aGk=", "mimeType": "image/png" },
            ],
            "structuredContent": { "made-up-token-1234": ["made-up-token-1234", 7] },
            "other": "made-up-token-1234",
        });
        let read = read_result(&given, &mut filter).unwrap();
        let text = read.to_string();
        assert!(
            !text.contains("made-up-token") && !text.contains('\u{202e}'),
            "{text}"
        );
        assert!(text.contains("aGk=") && text.contains('7') && read.get("other").is_none());
        assert!(read_result(&json!({ "content": "x" }), &mut filter).is_err());
        let only = read_result(&json!({ "structuredContent": { "a": 1 } }), &mut filter).unwrap();
        assert_eq!(only["content"][0]["text"], r#"{"a":1}"#);
        let large = json!({ "content": [{ "type": "text", "text": "x".repeat(MAX_RESULT) }] });
        assert!(read_result(&large, &mut filter).is_err());
    }

    #[test]
    fn a_secret_number_should_not_be_read() {
        let secret = Secret::new("4711471147114711".to_owned());
        let mut filter = Filter::new([("token", &secret)]);
        let given = json!({ "structuredContent": { "key": 4_711_471_147_114_711_i64 } });
        let read = read_result(&given, &mut filter).unwrap().to_string();
        assert!(!read.contains("4711471147114711"), "{read}");
    }
}
