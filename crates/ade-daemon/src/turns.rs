//! The turns of a session: where each one starts and ends, and what stays visible when the app
//! folds it.

use std::sync::Arc;

use anyhow::Result;
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};

use crate::back::{Noted, Point};
use crate::checks::Checks;
use crate::describe::MAX_TARGET;
use crate::model::{
    AskState, CommandState, Level, OptionKind, RowBody, SmallSteps, ToolState, Turn,
};
use crate::store::Entry;

/// The look at the files that belongs to a turn is over by this long after its end. Later changes
/// are not from the turn.
const LAST_LOOK_MS: i64 = 15_000;

/// One line for fewer small steps than this would save nothing.
const LEAST_SMALL: i64 = 3;

/// The newest turn, with what only the server needs to know about it.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct LastTurn {
    pub num: i64,
    pub turn: Turn,
    /// The `rev` of the changes when it started. Nothing before the first look.
    base_rev: Option<i64>,
    /// The row with its plan.
    pub plan: Option<String>,
    /// What was in the files right before the agent got its message.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub files: Option<Noted>,
    /// Where the memory of the agent was at its end.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub after: Option<Point>,
}

/// Starts a turn at the next row. `save` must follow.
pub fn start(entry: &mut Entry, now: i64) {
    let last = entry.turn.as_ref().map_or(0, |last| last.num);
    entry.turn = Some(Arc::new(LastTurn {
        num: last + 1,
        turn: Turn {
            start: entry.session.row_count,
            end: None,
            started_at: now,
            ended_at: None,
            steps: 0,
            images: 0,
            checks: Vec::new(),
            keep: Vec::new(),
            changed: false,
            small: Vec::new(),
        },
        base_rev: entry.session.changes.map(|changes| changes.rev),
        plan: None,
        files: None,
        after: None,
    }));
}

/// Remembers how to go back to the start of this turn, or to the start of the next one.
pub fn note_way_back(
    conn: &Connection,
    entry: &mut Entry,
    files: Option<&Noted>,
    after: Option<&Point>,
) -> Result<()> {
    if let Some(last) = entry.turn.as_mut() {
        let last = Arc::make_mut(last);
        last.files = files.cloned().or(last.files.take());
        last.after = after.cloned().or(last.after.take());
        write(conn, entry.num, last)?;
    }
    Ok(())
}

/// The turn that began with this row, and the one before it.
pub fn at(
    conn: &Connection,
    session: i64,
    row: i64,
) -> Result<Option<(LastTurn, Option<LastTurn>)>> {
    let read = |sql: &str, by: i64| -> Result<Option<LastTurn>> {
        let json = conn
            .prepare_cached(sql)?
            .query_row([session, by], |row| row.get::<_, String>(0));
        let json = json.optional()?;
        Ok(json.map(|json| serde_json::from_str(&json)).transpose()?)
    };
    let sql = "SELECT json FROM turns WHERE session = ?1 AND json -> 'turn' ->> 'start' = ?2";
    let Some(turn) = read(sql, row)? else {
        return Ok(None);
    };
    let sql = "SELECT json FROM turns WHERE session = ?1 AND num < ?2 ORDER BY num DESC LIMIT 1";
    let before = read(sql, turn.num)?;
    Ok(Some((turn, before)))
}

/// Forgets the turns that began with this row or later.
pub fn go_back(conn: &Connection, entry: &mut Entry, row: i64) -> Result<()> {
    let sql = "DELETE FROM turns WHERE session = ?1 AND json -> 'turn' ->> 'start' >= ?2";
    conn.prepare_cached(sql)?.execute([entry.num, row])?;
    entry.turn = read_last(conn, entry.num)?.map(Arc::new);
    Ok(())
}

/// Counts what is in the running turn, and ends it if there is a time for that.
pub fn save(conn: &Connection, entry: &mut Entry, ended_at: Option<i64>) -> Result<()> {
    let Some(last) = entry.turn.as_mut().filter(|last| last.turn.end.is_none()) else {
        return Ok(());
    };
    let last = Arc::make_mut(last);
    if ended_at.is_some() {
        last.turn.end = Some(entry.session.row_count - 1);
        last.turn.ended_at = ended_at;
    }
    count(conn, entry.num, &mut last.turn)?;
    write(conn, entry.num, last)
}

/// Remembers which row has the plan of the running turn.
pub fn set_plan(
    conn: &Connection,
    session: i64,
    turn: &mut Option<Arc<LastTurn>>,
    row_id: &str,
) -> Result<()> {
    if let Some(last) = turn.as_mut().filter(|last| last.turn.end.is_none()) {
        let last = Arc::make_mut(last);
        last.plan = Some(row_id.to_owned());
        write(conn, session, last)?;
    }
    Ok(())
}

/// Notes after a look at the files whether they changed during the last turn.
pub fn note_changes(conn: &Connection, entry: &mut Entry, now: i64) -> Result<()> {
    let (Some(last), Some(changes)) = (&mut entry.turn, entry.session.changes) else {
        return Ok(());
    };
    let over = |at: i64| now - at > LAST_LOOK_MS;
    if last.turn.changed || last.turn.ended_at.is_some_and(over) {
        return Ok(());
    }
    let changed = match last.base_rev {
        Some(base) => changes.rev > base,
        // The first look of the session can find what was there before. So the agent must also have
        // used a tool that can change files.
        None => changes.files > 0 && may_have_written(conn, entry.num, &last.turn)?,
    };
    if changed || last.base_rev.is_none() {
        let last = Arc::make_mut(last);
        last.turn.changed = changed;
        last.base_rev.get_or_insert(changes.rev);
        write(conn, entry.num, last)?;
    }
    Ok(())
}

fn may_have_written(conn: &Connection, session: i64, turn: &Turn) -> Result<bool> {
    Ok(conn.query_row(
        "SELECT EXISTS (
           SELECT 1 FROM rows WHERE session = ?1 AND idx >= ?2
              AND (body ->> 'type' = 'command' AND body ->> 'state' IN ('running', 'done')
                   OR body ->> 'type' = 'tool'
                      AND body ->> 'verb' NOT IN ('Read', 'Search', 'Fetch', 'Think', 'Compact')))",
        params![session, turn.start],
        |row| row.get(0),
    )?)
}

fn write(conn: &Connection, session: i64, last: &LastTurn) -> Result<()> {
    conn.prepare_cached("INSERT OR REPLACE INTO turns (session, num, json) VALUES (?1, ?2, ?3)")?
        .execute(params![session, last.num, serde_json::to_string(last)?])?;
    Ok(())
}

/// Finds out from its rows what a turn did, and which rows stay visible.
fn count(conn: &Connection, session: i64, turn: &mut Turn) -> Result<()> {
    let mut statement = conn.prepare_cached(
        "SELECT idx, body, ts FROM rows WHERE session = ?1 AND idx >= ?2 ORDER BY idx",
    )?;
    let mut rows = statement.query([session, turn.start])?;
    (turn.steps, turn.images) = (0, 0);
    turn.keep.clear();
    let mut checks = Checks::default();
    let mut last_text = None;
    let mut last_row = None;
    let mut small = Small::default();
    while let Some(row) = rows.next()? {
        let index: i64 = row.get(0)?;
        if turn.end.is_some_and(|end| index > end) {
            break;
        }
        let body: RowBody = serde_json::from_str(row.get_ref(1)?.as_str()?)?;
        let keep = match &body {
            RowBody::User { .. }
            | RowBody::Question { .. }
            | RowBody::Images { .. }
            | RowBody::Page { .. }
            | RowBody::Secret { .. }
            | RowBody::Proposal { .. }
            | RowBody::Command { .. } => true,
            RowBody::Notice { level, .. } => *level == Level::Error,
            RowBody::Ask {
                state,
                answer,
                options,
                ..
            } => {
                let refused = |id: &String| {
                    options.iter().any(|option| {
                        let rejects = matches!(
                            option.kind,
                            OptionKind::RejectOnce | OptionKind::RejectAlways
                        );
                        option.id == *id && rejects
                    })
                };
                *state == AskState::Cancelled || answer.as_ref().is_some_and(refused)
            }
            RowBody::Text { .. } => {
                last_text = Some(index);
                false
            }
            RowBody::Tool { compaction, .. } => compaction.is_some(),
            RowBody::Plan { .. } => false,
        };
        match &body {
            RowBody::Tool {
                verb,
                target,
                state,
                exit_code,
                images,
                compaction: None,
                thought: false,
                ..
            } => {
                turn.steps += 1;
                turn.images += images.len();
                match verb.as_str() {
                    "Run" => {
                        // The end of a long command is not there, and it can change what the
                        // code means.
                        let whole = target.chars().count() <= MAX_TARGET;
                        checks.ran(index, target, exit_code.filter(|_| whole));
                    }
                    "Edit" | "Write" | "Delete" | "Move" if *state == ToolState::Ok => {
                        checks.file_changed()
                    }
                    _ => {}
                }
            }
            RowBody::Command {
                command,
                state: CommandState::Done,
                exit_code,
                place,
                ..
            } if place.helper.is_none() => {
                checks.ran(index, command, exit_code.map(i64::from));
            }
            RowBody::Images { images } => turn.images += images.len(),
            _ => {}
        }
        if keep {
            turn.keep.push(index);
        }
        small.row(NearStep {
            index,
            at: row.get(2)?,
            took: took(&body),
            thought: is_thought(&body),
        });
        last_row = Some((index, body));
    }
    turn.small = small.into_list();
    turn.checks = checks.into_list();
    turn.keep.extend(last_text);
    // The last row can say how the turn ended, such as "Stopped".
    if let Some((index, RowBody::Notice { .. })) = last_row
        && turn.end.is_some()
    {
        turn.keep.push(index);
    }
    turn.keep.sort_unstable();
    turn.keep.dedup();
    Ok(())
}

/// Looks again for small steps around these rows of the running turn. It reads only those and the
/// small steps beside them, because this happens with each new row.
pub fn note_small(conn: &Connection, entry: &mut Entry, around: &[i64]) -> Result<()> {
    let Some(last) = entry.turn.as_mut().filter(|last| last.turn.end.is_none()) else {
        return Ok(());
    };
    let mut before = conn.prepare_cached(
        "SELECT idx, body, ts FROM rows WHERE session = ?1 AND idx BETWEEN ?2 AND ?3 ORDER BY idx DESC",
    )?;
    let mut after = conn.prepare_cached(
        "SELECT idx, body, ts FROM rows WHERE session = ?1 AND idx > ?2 ORDER BY idx",
    )?;
    let mut list = last.turn.small.clone();
    let mut looked = -1;
    for &at in around {
        if at <= looked || at < last.turn.start {
            continue;
        }
        let mut near = Vec::new();
        let mut rows = before.query([entry.num, last.turn.start, at])?;
        while let Some(row) = rows.next()? {
            let step = small_step(row)?;
            let go_on = step.took.is_some();
            near.push(step);
            if !go_on {
                break;
            }
        }
        near.reverse();
        let mut rows = after.query([entry.num, at])?;
        while near.last().is_some_and(|step| step.took.is_some())
            && let Some(row) = rows.next()?
        {
            near.push(small_step(row)?);
        }
        let (Some(first), Some(end)) = (near.first(), near.last()) else {
            continue;
        };
        let (first, end) = (first.index, end.index);
        looked = end;
        let mut small = Small::default();
        for step in near {
            small.row(step);
        }
        list.retain(|steps| steps.end < first || steps.start > end);
        list.extend(small.into_list());
    }
    list.sort_unstable_by_key(|steps| steps.start);
    if list != last.turn.small {
        let last = Arc::make_mut(last);
        last.turn.small = list;
        write(conn, entry.num, last)?;
    }
    Ok(())
}

/// A row, as far as small steps go.
struct NearStep {
    index: i64,
    at: i64,
    /// How long it took, if it is a small step that is over.
    took: Option<i64>,
    thought: bool,
}

fn is_thought(body: &RowBody) -> bool {
    matches!(body, RowBody::Tool { thought: true, .. })
}

fn small_step(row: &rusqlite::Row) -> Result<NearStep> {
    let body: RowBody = serde_json::from_str(row.get_ref(1)?.as_str()?)?;
    Ok(NearStep {
        index: row.get(0)?,
        at: row.get(2)?,
        took: took(&body),
        thought: is_thought(&body),
    })
}

/// How long a small step took. Nothing for other rows, and for one that is not over. A page from the
/// web is none: its address can carry something out.
fn took(body: &RowBody) -> Option<i64> {
    match body {
        RowBody::Tool {
            verb,
            state: ToolState::Ok,
            ms,
            images,
            exit_code: None | Some(0),
            ..
        } if images.is_empty() && ["Read", "Search", "Think"].contains(&verb.as_str()) => {
            Some(ms.unwrap_or(0))
        }
        _ => None,
    }
}

/// Finds the small steps that one line can stand for.
#[derive(Default)]
struct Small {
    found: Vec<SmallSteps>,
    /// The steps since the last other row, with the moment when they began.
    now: Option<(SmallSteps, i64)>,
}

impl Small {
    fn row(&mut self, step: NearStep) {
        let NearStep {
            index, at, took, ..
        } = step;
        // The newest row always stays, so that one sees what goes on. Hence this row can only
        // close what came before it.
        if let Some((steps, _)) = self.now
            && steps.end - steps.start + 1 >= LEAST_SMALL
        {
            let last = self.found.last_mut();
            match last.filter(|last| last.start == steps.start) {
                Some(last) => *last = steps,
                None => self.found.push(steps),
            }
        }
        let Some(took) = took else {
            self.now = None;
            return;
        };
        let (steps, since) = self.now.get_or_insert((
            SmallSteps {
                start: index,
                end: index,
                ms: 0,
                thoughts: 0,
            },
            at,
        ));
        steps.end = index;
        steps.thoughts += i64::from(step.thought);
        steps.ms = steps.ms.max(at + took - *since);
    }

    fn into_list(self) -> Vec<SmallSteps> {
        self.found
    }
}

pub fn read_last(conn: &Connection, session: i64) -> Result<Option<LastTurn>> {
    Ok(read(conn, session, None)?.pop())
}

/// Every turn from this number on, or only the last one. Counts again what is in a running one.
pub fn read(conn: &Connection, session: i64, from: Option<i64>) -> Result<Vec<LastTurn>> {
    let mut turns: Vec<LastTurn> = match from {
        Some(from) => conn
            .prepare_cached("SELECT json FROM turns WHERE session = ?1 AND num >= ?2 ORDER BY num")?
            .query_map([session, from], |row| row.get::<_, String>(0))?
            .map(|json| Ok(serde_json::from_str(&json?)?))
            .collect::<Result<_>>()?,
        None => conn
            .prepare_cached("SELECT json FROM turns WHERE session = ?1 ORDER BY num DESC LIMIT 1")?
            .query_row([session], |row| row.get::<_, String>(0))
            .optional()?
            .map(|json| serde_json::from_str(&json))
            .transpose()?
            .into_iter()
            .collect(),
    };
    if from.is_some()
        && let Some(last) = turns.last_mut().filter(|last| last.turn.end.is_none())
    {
        count(conn, session, &mut last.turn)?;
    }
    Ok(turns)
}
