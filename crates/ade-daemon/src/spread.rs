//! Keeps the variables of this server and the shared settings together: takes what an app sealed for
//! this server, and gives the others locked copies of what is here. `docs/server-variables.md` and
//! `docs/backup.md` are the contracts.

use std::sync::Arc;
use std::time::Duration;

use anyhow::{Result, anyhow};

use crate::shared::boxes::News;
use crate::shared::saves::Wanted;
use crate::{App, log};

/// After an error, such as a full disk.
const PAUSE: Duration = Duration::from_secs(30);
/// How many boxes are opened at a time.
const AT_ONCE: usize = 16;

pub async fn run(app: Arc<App>) {
    let mut shared = app.shared.changes();
    let mut own = app.agents.variables.values();
    loop {
        // What comes while it looks makes it look again.
        shared.mark_unchanged();
        own.mark_unchanged();
        let pause = match once(&app).await {
            Ok(()) => Duration::MAX,
            Err(error) => {
                log(format_args!("cannot share the variables: {error:#}"));
                PAUSE
            }
        };
        tokio::select! {
            () = app.stop.cancelled() => return,
            _ = shared.changed() => {}
            _ = own.changed() => {}
            () = tokio::time::sleep(pause) => {}
        }
    }
}

async fn once(app: &App) -> Result<()> {
    give_and_take(app).await?;
    save_for_kits(app).await
}

/// Seals the variables for the kits of other computers, and says which kit this one has.
async fn save_for_kits(app: &App) -> Result<()> {
    let kit = app.backup.recipient().await?;
    let said = app.shared.say_kit(kit.as_deref()).await;
    said.map_err(|failure| anyhow!(failure.1))?;
    let Some(wanted) = app.shared.wanted_saves().await? else {
        return Ok(());
    };
    let Wanted {
        group,
        kits,
        asked,
        said,
    } = wanted;
    let saves = app
        .agents
        .variables
        .seal_for_kits(&kits, asked, said)
        .await?;
    if saves.is_empty() {
        return Ok(());
    }
    let said = app.shared.say_saves(&group, &kits, saves).await;
    said.map_err(|failure| anyhow!(failure.1))
}

async fn give_and_take(app: &App) -> Result<()> {
    let variables = &app.agents.variables;
    let mine = app.shared.my_variables(&variables.taken().await?).await?;
    // Opening them takes a while, and the user can save something in between.
    // One that only controls others gets no variables, and still loses those that are taken away. What
    // waits for it is taken when it runs agents again.
    let is_wanted = |one: &News| !app.client || one.sealed.is_none();
    let (news, later): (Vec<_>, Vec<_>) = mine.news.into_iter().partition(is_wanted);
    let mut news = news.into_iter().peekable();
    while news.peek().is_some() {
        let some = news.by_ref().take(AT_ONCE).collect();
        variables.take(mine.place.clone(), some).await?;
    }
    if mine.alone {
        return Ok(());
    }
    let key = variables.recipient().await?;
    let key = (mine.recipient.as_ref() != Some(&key)).then_some(key);
    let mut unsaid = variables.unsaid(mine.place.clone(), app.client).await?;
    // Saying that it is gone would take away the new one that waits.
    unsaid.keep(|id| !later.iter().any(|one| one.id == id));
    if key.is_none() && unsaid.boxes.is_empty() {
        return Ok(());
    }
    let said = app
        .shared
        .say_variables(&mine.group, key.as_deref(), &unsaid.boxes);
    let told = said.await.map_err(|failure| anyhow!(failure.1))?;
    if let Some(told) = told {
        variables.said(mine.place, unsaid, told).await?;
    }
    Ok(())
}
