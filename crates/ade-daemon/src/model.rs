//! The data types of the contracts in `docs/speed-test.md` and `docs/real-agent.md`.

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
