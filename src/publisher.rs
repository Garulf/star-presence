use std::time::Duration;

use anyhow::{Context, Result};
use tokio::{
    sync::watch,
    time::{Instant, sleep, sleep_until, timeout},
};

use crate::{RETRY, discord::Discord, presence::Presence, settings::Privacy};

const IPC_TIMEOUT: Duration = Duration::from_secs(4);
const UPDATE_INTERVAL: Duration = Duration::from_secs(5);

#[derive(Clone, PartialEq)]
pub struct Update {
    pub app_id: String,
    pub presence: Presence,
    pub privacy: Privacy,
}

pub async fn publish(mut rx: watch::Receiver<Option<Update>>) {
    let mut last_error = String::new();
    while rx.wait_for(Option::is_some).await.is_ok() {
        if rx.has_changed().is_err() {
            return;
        }
        let app_id = rx.borrow().as_ref().map(|update| update.app_id.clone());
        let Some(app_id) = app_id else { continue };
        if let Err(error) = connected(&app_id, &mut rx, &mut last_error).await {
            let message = format!("{error:#}");
            if message != last_error {
                eprintln!("Discord unavailable ({message}). Retrying in 5 seconds.");
                last_error = message;
            }
            tokio::select! {
                _ = sleep(RETRY) => {},
                _ = rx.wait_for(Option::is_none) => {},
            }
        }
    }
}

async fn connected(
    app_id: &str,
    rx: &mut watch::Receiver<Option<Update>>,
    last_error: &mut String,
) -> Result<()> {
    let mut discord = timeout(IPC_TIMEOUT, Discord::connect(app_id))
        .await
        .context("handshake timed out")??;
    let mut sent: Option<Update> = None;
    let mut next_update = Instant::now();
    while rx.has_changed().is_ok() {
        let Some(current) = rx.borrow_and_update().clone() else {
            break;
        };
        if current.app_id != app_id {
            break;
        }
        let changed = sent
            .as_ref()
            .is_none_or(|last| last.presence != current.presence);
        let privacy_changed = sent
            .as_ref()
            .is_some_and(|last| last.privacy != current.privacy);
        if changed && (privacy_changed || Instant::now() >= next_update) {
            timeout(
                IPC_TIMEOUT,
                discord.set_activity(&current.presence.details, current.presence.state.as_deref()),
            )
            .await
            .context("activity update timed out")??;
            if sent.is_none() {
                eprintln!("Sharing activity on Discord.");
            }
            last_error.clear();
            sent = Some(current);
            next_update = Instant::now() + UPDATE_INTERVAL;
            continue;
        }
        tokio::select! {
            result = discord.wait_for_disconnect() => return result,
            _ = rx.changed() => {},
            _ = sleep_until(next_update), if changed => {},
        }
    }

    if sent.is_some() {
        timeout(IPC_TIMEOUT, discord.clear_activity())
            .await
            .context("clearing activity timed out")??;
        eprintln!("Discord activity cleared.");
    }
    Ok(())
}
