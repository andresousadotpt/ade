//! What the user wrote in a session, for the **up** key in the message box. `docs/chat.md` is the
//! contract.

use std::sync::Arc;

use anyhow::Result;
use rusqlite::{Connection, params};
use serde::Serialize;

use crate::model::RowBody;
use crate::named::Named;
use crate::store::Store;

const MOST: usize = 20;
/// After this much text, no further message comes along.
const MOST_TEXT: usize = 256 * 1024;

#[derive(Debug, Serialize)]
struct Written {
    row: i64,
    text: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    files: Vec<String>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    named: Vec<Named>,
}

#[derive(Debug, Serialize)]
pub struct AllWritten {
    messages: Vec<Written>,
    more: bool,
}

pub async fn written(store: &Arc<Store>, num: i64, before: Option<i64>) -> Result<AllWritten> {
    let before = before.unwrap_or(i64::MAX);
    store.read(move |conn| look(conn, num, before)).await
}

fn look(conn: &Connection, num: i64, before: i64) -> Result<AllWritten> {
    let mut statement = conn.prepare_cached(
        "SELECT idx, body FROM rows
          WHERE session = ?1 AND idx < ?2 AND body ->> 'type' = 'user'
          ORDER BY idx DESC",
    )?;
    let mut rows = statement.query(params![num, before])?;
    let (mut messages, mut size) = (Vec::new(), 0);
    while let Some(row) = rows.next()? {
        // What ADE or another agent said has an author.
        let RowBody::User {
            text,
            files,
            named,
            from: None,
            ..
        } = serde_json::from_str(row.get_ref(1)?.as_str()?)?
        else {
            continue;
        };
        if text.trim().is_empty() {
            continue;
        }
        if messages.len() == MOST || size >= MOST_TEXT {
            return Ok(AllWritten {
                messages,
                more: true,
            });
        }
        size += text.len();
        messages.push(Written {
            row: row.get(0)?,
            text,
            files,
            named,
        });
    }
    Ok(AllWritten {
        messages,
        more: false,
    })
}
