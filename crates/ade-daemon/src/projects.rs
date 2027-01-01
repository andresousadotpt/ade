//! The projects that have a session here. A phone can start a session only in one of them, because
//! it can't look for folders. `docs/phone.md` is the contract.

use std::collections::HashMap;
use std::path::Path;
use std::sync::Arc;

use anyhow::Result;
use serde::Serialize;

use crate::project;
use crate::store::Store;

/// For the list of the app.
pub const MOST: usize = 50;

#[derive(Serialize)]
pub struct Project {
    pub path: String,
    pub name: String,
}

/// The last used first, at most so many. Without those whose folder is gone.
pub async fn list(store: &Arc<Store>, most: usize) -> Result<Vec<Project>> {
    let mut used: HashMap<String, i64> = HashMap::new();
    for entry in store.sessions().borrow().values() {
        if let Some(path) = &entry.project_key {
            let last = used.entry(path.clone()).or_default();
            *last = entry.session.updated_at.max(*last);
        }
    }
    let mut used: Vec<_> = used.into_iter().collect();
    used.sort_by(|(a, at), (b, bt)| bt.cmp(at).then_with(|| a.cmp(b)));
    let look = move || {
        let there = used
            .into_iter()
            .filter(|(path, _)| Path::new(path).is_dir());
        let named = there.take(most).map(|(path, _)| Project {
            name: project::name(&path),
            path,
        });
        named.collect()
    };
    Ok(tokio::task::spawn_blocking(look).await?)
}

/// Whether a session belongs to this project.
pub fn has(store: &Store, path: &str) -> bool {
    let sessions = store.sessions();
    let sessions = sessions.borrow();
    let mut projects = sessions.values().filter_map(|e| e.project_key.as_deref());
    projects.any(|project| project == path)
}
