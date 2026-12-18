use std::{future::pending, sync::Arc};

use anyhow::{Context, Result};
use tokio::sync::{mpsc, watch};

use crate::settings::{Privacy, Settings, Store, Visibility};

#[cfg(target_os = "linux")]
mod linux;
#[cfg(windows)]
mod windows;

#[cfg(target_os = "linux")]
const ICON_SIZE: usize = 32;
#[cfg(target_os = "linux")]
const ICON_RGBA: &[u8; ICON_SIZE * ICON_SIZE * 4] =
    include_bytes!(concat!(env!("OUT_DIR"), "/tray.rgba"));

const CHOICES: [(&str, Visibility); 3] = [
    ("Show", Visibility::Show),
    ("Redact", Visibility::Redact),
    ("Hide", Visibility::Hide),
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    Settings,
    Both(Visibility),
    Ship(Visibility),
    Location(Visibility),
    Quit,
}

impl Action {
    fn apply(self, settings: &mut Settings) {
        match self {
            Self::Ship(mode) => settings.ship_visibility = mode,
            Self::Location(mode) => settings.location_visibility = mode,
            Self::Both(mode) => {
                settings.ship_visibility = mode;
                settings.location_visibility = mode;
            }
            Self::Settings | Self::Quit => unreachable!(),
        }
    }
}

pub fn open_settings(url: &str) {
    if let Err(err) = open::that_detached(url) {
        eprintln!("Open the settings URL in your browser ({err}).");
    }
}

pub async fn run(store: Arc<Store>, url: String, disabled: bool) -> Result<()> {
    if disabled {
        return pending().await;
    }
    let (tx, mut actions) = mpsc::unbounded_channel();
    let mut settings = store.subscribe();
    let (privacy, menu) = watch::channel(settings.borrow_and_update().privacy());
    #[cfg(target_os = "linux")]
    let _tray = match linux::start(tx, menu).await {
        Ok(tray) => tray,
        Err(err) => {
            eprintln!("System tray unavailable ({err}). Use the settings URL and Ctrl+C to quit.");
            return pending().await;
        }
    };
    #[cfg(windows)]
    let _tray = windows::start(tx, menu).context("Could not start the system tray")?;

    loop {
        tokio::select! {
            changed = settings.changed() => {
                changed?;
                let current = settings.borrow_and_update().privacy();
                privacy.send_if_modified(|last| {
                    if current == *last { return false; }
                    *last = current;
                    true
                });
            }
            action = actions.recv() => match action.context("System tray closed unexpectedly")? {
                Action::Settings => open_settings(&url),
                Action::Quit => return Ok(()),
                action => {
                    let result = store.edit(None, move |settings| action.apply(settings)).await;
                    if result.is_err() && action == Action::Location(Visibility::Show)
                        && store.current().needs_location_label() {
                        open_settings(&format!("{url}#location-label"));
                        continue;
                    }
                    result.context("Could not save tray privacy changes. Stopped sharing.")?;
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn privacy_changes_preserve_layout_and_persist_together() {
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let initial = Settings {
            lines: [vec!["location".into()], vec!["ship".into()]],
            ..Default::default()
        };
        let store = Store::new(path.clone(), initial.clone());
        let mut changes = store.subscribe();
        for action in [
            Action::Both(Visibility::Redact),
            Action::Ship(Visibility::Hide),
        ] {
            store.edit(None, move |s| action.apply(s)).await.unwrap();
            assert!(changes.has_changed().unwrap());
            assert_eq!(*changes.borrow_and_update(), Settings::load(&path).unwrap());
        }
        let settings = store.current();
        assert_eq!(settings.lines, initial.lines);
        assert_eq!(settings.ship_visibility, Visibility::Hide);
        assert_eq!(settings.location_visibility, Visibility::Redact);
    }
}
