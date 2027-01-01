//! The data types of the contracts in `docs/speed-test.md`, `docs/real-agent.md` and
//! `docs/sessions.md`.

use std::collections::BTreeMap;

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
    /// The name of the model, for people.
    pub model: Option<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Waiting {
    Approval,
    Question,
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
    },
    ToolEnd {
        row_id: String,
        ok: bool,
        result: String,
        preview: String,
        output_bytes: i64,
    },
    ToolUpdate {
        row_id: String,
        verb: String,
        target: String,
    },
    Ask {
        row_id: String,
        title: String,
        detail: String,
        detail_bytes: i64,
        options: Vec<Choice>,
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
    },
    Text {
        text: String,
        done: bool,
    },
    Tool {
        verb: String,
        target: String,
        state: ToolState,
        result: String,
        preview: String,
        output_bytes: i64,
    },
    Ask {
        title: String,
        detail: String,
        detail_bytes: i64,
        options: Vec<Choice>,
        state: AskState,
        answer: Option<String>,
    },
    Question {
        message: String,
        fields: Vec<Field>,
        state: QuestionState,
        content: Option<Content>,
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
