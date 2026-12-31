//! The data types of the contract in `docs/speed-test.md`.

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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ToolState {
    Running,
    Ok,
    Failed,
}
