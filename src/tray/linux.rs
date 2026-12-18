use anyhow::Result;
use ksni::{
    Icon, MenuItem, ToolTip, TrayMethods,
    menu::{RadioGroup, RadioItem, StandardItem, SubMenu},
};
use tokio::{
    sync::{mpsc::UnboundedSender, watch},
    task::JoinHandle,
};

use super::{Action, CHOICES, ICON_RGBA, ICON_SIZE, Privacy};
use crate::settings::Visibility;

pub(super) struct Tray {
    handle: ksni::Handle<Indicator>,
    updates: JoinHandle<()>,
}

impl Drop for Tray {
    fn drop(&mut self) {
        self.updates.abort();
        drop(self.handle.shutdown());
    }
}

pub(super) async fn start(
    tx: UnboundedSender<Action>,
    mut privacy: watch::Receiver<Privacy>,
) -> Result<Tray> {
    let indicator = Indicator {
        tx,
        privacy: *privacy.borrow_and_update(),
    };
    let handle = indicator.spawn().await?;
    let updater = handle.clone();
    let updates = tokio::spawn(async move {
        while privacy.changed().await.is_ok() {
            let next = *privacy.borrow_and_update();
            if updater.update(|tray| tray.privacy = next).await.is_none() {
                break;
            }
        }
    });
    Ok(Tray { handle, updates })
}

struct Indicator {
    tx: UnboundedSender<Action>,
    privacy: Privacy,
}

impl Indicator {
    fn send(&self, action: Action) {
        let _ = self.tx.send(action);
    }
}

impl ksni::Tray for Indicator {
    fn id(&self) -> String {
        env!("CARGO_PKG_NAME").into()
    }

    fn title(&self) -> String {
        "Star Presence".into()
    }

    fn tool_tip(&self) -> ToolTip {
        ToolTip {
            title: self.title(),
            description: format!(
                "Ship: {:?} · Location: {:?}",
                self.privacy.ship, self.privacy.location
            ),
            ..Default::default()
        }
    }

    fn icon_pixmap(&self) -> Vec<Icon> {
        let mut data = ICON_RGBA.to_vec();
        for pixel in data.as_chunks_mut::<4>().0 {
            pixel.rotate_right(1);
        }
        vec![Icon {
            width: ICON_SIZE as i32,
            height: ICON_SIZE as i32,
            data,
        }]
    }

    fn activate(&mut self, _x: i32, _y: i32) {
        self.send(Action::Settings);
    }

    fn menu(&self) -> Vec<MenuItem<Self>> {
        vec![
            command("Open settings", Action::Settings),
            MenuItem::Separator,
            command("Redact both", Action::Both(Visibility::Redact)),
            command("Hide both", Action::Both(Visibility::Hide)),
            visibility_menu("Ship", self.privacy.ship, Action::Ship),
            visibility_menu("Location", self.privacy.location, Action::Location),
            MenuItem::Separator,
            command("Quit", Action::Quit),
        ]
    }
}

fn command(label: &str, action: Action) -> MenuItem<Indicator> {
    StandardItem {
        label: label.into(),
        activate: Box::new(move |tray: &mut Indicator| tray.send(action)),
        ..Default::default()
    }
    .into()
}

fn visibility_menu(
    label: &str,
    current: Visibility,
    action: fn(Visibility) -> Action,
) -> MenuItem<Indicator> {
    let group = RadioGroup {
        selected: CHOICES
            .iter()
            .position(|&(_, mode)| mode == current)
            .unwrap(),
        options: CHOICES
            .map(|(label, _)| RadioItem {
                label: label.into(),
                ..Default::default()
            })
            .into(),
        select: Box::new(move |tray: &mut Indicator, index| {
            tray.send(action(CHOICES[index].1));
        }),
    };
    SubMenu {
        label: label.into(),
        submenu: vec![group.into()],
        ..Default::default()
    }
    .into()
}

#[cfg(test)]
mod tests {
    use super::*;
    use ksni::Tray as _;

    #[test]
    fn menu_reports_saved_visibility_and_dispatches_actions() {
        let (tx, mut rx) = tokio::sync::mpsc::unbounded_channel();
        let mut tray = Indicator {
            tx,
            privacy: Privacy {
                ship: Visibility::Redact,
                location: Visibility::Hide,
            },
        };
        tray.activate(0, 0);
        assert_eq!(rx.try_recv().unwrap(), Action::Settings);
        for item in tray.menu() {
            match item {
                MenuItem::Standard(item) => (item.activate)(&mut tray),
                MenuItem::SubMenu(submenu) => {
                    let [MenuItem::RadioGroup(group)] = submenu.submenu.as_slice() else {
                        panic!("Expected visibility choices");
                    };
                    let expected = match submenu.label.as_str() {
                        "Ship" => "Redact",
                        "Location" => "Hide",
                        _ => panic!("Unexpected submenu"),
                    };
                    assert_eq!(group.options[group.selected].label, expected);
                    (group.select)(&mut tray, 0);
                }
                MenuItem::Separator => (),
                _ => panic!("Unexpected menu item"),
            }
        }
        for action in [
            Action::Settings,
            Action::Both(Visibility::Redact),
            Action::Both(Visibility::Hide),
            Action::Ship(Visibility::Show),
            Action::Location(Visibility::Show),
            Action::Quit,
        ] {
            assert_eq!(rx.try_recv().unwrap(), action);
        }
    }
}
