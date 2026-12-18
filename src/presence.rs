use crate::telemetry::{
    ActorState, CrewRole, Frame, GameState, Location, LocationName, Locomotion, VehicleState,
};

use crate::{
    fields,
    settings::{LocationDetail, Settings, Visibility},
};

#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize)]
pub struct Presence {
    pub details: String,
    pub state: Option<String>,
}

impl Presence {
    pub fn from_frame(frame: &Frame, settings: &Settings) -> Option<Self> {
        if let Some(game) = &frame.game
            && matches!(game.state(), GameState::FrontEnd | GameState::Loading)
        {
            return None;
        }

        let ids: Vec<_> = settings
            .lines
            .iter()
            .flatten()
            .map(String::as_str)
            .filter(|id| !matches!(*id, "ship" | "location"))
            .collect();
        let mut values = if ids.is_empty() {
            Default::default()
        } else {
            fields::values(frame, &ids, settings.location_detail)
        };
        let actor = frame.actor.as_ref().and_then(|frame| frame.state.as_ref());
        let mut redacted = std::collections::HashSet::new();
        let mut lines = settings.lines.iter().filter_map(|line| {
            let parts: Vec<_> = line
                .iter()
                .filter_map(|id| {
                    let value = match id.as_str() {
                        "ship" => ship(frame, actor),
                        "location" => location_label(actor?.location.as_ref(), settings),
                        _ => values.remove(id).and_then(|v| label(&v)),
                    }?;
                    let (visibility, placeholder) = match fields::privacy_group(id) {
                        Some("ship") => (settings.ship_visibility, "Ship redacted"),
                        Some("location") => (settings.location_visibility, "Location redacted"),
                        _ => return Some(value),
                    };
                    match visibility {
                        Visibility::Show => Some(value),
                        Visibility::Hide => None,
                        Visibility::Redact => {
                            redacted.insert(placeholder).then(|| placeholder.to_owned())
                        }
                    }
                })
                .collect();
            let line = discord_text(parts.join(" · "));
            (line.chars().count() >= 2).then_some(line)
        });
        Some(Self {
            details: lines.next()?,
            state: lines.next(),
        })
    }
}

fn ship(frame: &Frame, actor: Option<&ActorState>) -> Option<String> {
    let vehicle = frame
        .vehicle
        .as_ref()
        .and_then(|frame| frame.state.as_ref());
    vehicle
        .and_then(ship_model)
        .map(|model| match actor.map(ActorState::crew_role) {
            Some(CrewRole::Pilot) => format!("Piloting {model}"),
            Some(CrewRole::Gunner) => format!("Gunner aboard {model}"),
            _ => format!("Aboard {model}"),
        })
        .or_else(|| actor.and_then(on_foot))
}

fn on_foot(actor: &ActorState) -> Option<String> {
    match actor.locomotion() {
        Locomotion::OnFoot => Some("On foot".into()),
        Locomotion::Eva => Some("EVA".into()),
        _ => None,
    }
}

fn label(text: &str) -> Option<String> {
    let label = text.split_whitespace().collect::<Vec<_>>().join(" ");
    (!label.is_empty()).then_some(label)
}

fn ship_model(vehicle: &VehicleState) -> Option<String> {
    let name = label(&vehicle.class_name).or_else(|| label(&vehicle.name))?;
    // Instance names can end in an entity ID, e.g. MISC_Prospector_877602860529.
    let model = match name.rsplit_once('_') {
        Some((model, id)) if id.len() >= 6 && id.bytes().all(|b| b.is_ascii_digit()) => model,
        _ => &name,
    };
    label(&model.replace('_', " "))
}

fn location_label(location: Option<&Location>, settings: &Settings) -> Option<String> {
    let detail = settings.location_detail;
    if detail == LocationDetail::Custom {
        return label(&settings.location_text);
    }
    let location = location?;
    let mut names: Vec<_> = detail
        .levels(&location.hierarchy)
        .iter()
        .filter_map(place_name)
        .collect();
    names.dedup();
    if !names.is_empty() {
        return Some(names.join(" / "));
    }
    match detail {
        LocationDetail::Full | LocationDetail::Jurisdiction => {
            location.jurisdiction.as_ref().and_then(place_name)
        }
        _ => None,
    }
}

fn place_name(place: &LocationName) -> Option<String> {
    label(&place.display_name)
}

fn discord_text(mut text: String) -> String {
    if let Some((end, _)) = text.char_indices().nth(128) {
        text.truncate(end);
    }
    text
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::{ActorFrame, GameFrame, VehicleFrame};
    use prost::Message;

    fn location(display_name: &str) -> LocationName {
        LocationName {
            display_name: display_name.into(),
            ..Default::default()
        }
    }

    fn player(actor: ActorState) -> Frame {
        Frame {
            actor: Some(ActorFrame {
                state: Some(actor),
                ..Default::default()
            }),
            ..Default::default()
        }
    }

    #[test]
    fn decodes_ptu_wire_fields_and_skips_unrelated_data() {
        // A vehicle, an actor with a player name, and an in-game frame.
        let packet = b"\x1a\x13\x12\x11\x12\x0fMISC_Prospector\x32\x19\x12\x17\x08\x03\x10\x01\x32\x0a\x0a\x08\x12\x06Orison\x4a\x05Pilot\x4a\x02\x08\x03";
        let frame = Frame::decode(packet.as_slice()).unwrap();
        let presence = Presence::from_frame(&frame, &Settings::default()).unwrap();
        assert_eq!(presence.details, "Piloting MISC Prospector");
        assert_eq!(presence.state.as_deref(), Some("Orison"));
        let custom = Settings {
            lines: [vec!["location".into(), "ship".into()], vec![]],
            ..Default::default()
        };
        let combined = Presence::from_frame(&frame, &custom).unwrap();
        assert_eq!(combined.details, "Orison · Piloting MISC Prospector");
        assert_eq!(combined.state, None);
    }

    #[test]
    fn privacy_applies_to_shortcuts_and_raw_fields() {
        let mut frame = player(ActorState {
            location: Some(Location {
                hierarchy: vec![location("Orison")],
                ..Default::default()
            }),
            ..Default::default()
        });
        frame.vehicle = Some(VehicleFrame {
            state: Some(VehicleState {
                class_name: "MISC_Prospector".into(),
                ..Default::default()
            }),
        });
        let mut settings = Settings {
            lines: [
                vec!["ship".into(), "vehicle.state.class_name".into()],
                vec![
                    "actor.state.location.hierarchy.display_name".into(),
                    "location".into(),
                ],
            ],
            ship_visibility: Visibility::Redact,
            location_visibility: Visibility::Redact,
            ..Default::default()
        };
        let private = Presence::from_frame(&frame, &settings).unwrap();
        assert_eq!(private.details, "Ship redacted");
        assert_eq!(private.state.as_deref(), Some("Location redacted"));
        settings.ship_visibility = Visibility::Hide;
        let only_location = Presence::from_frame(&frame, &settings).unwrap();
        assert_eq!(only_location.details, "Location redacted");
        assert_eq!(only_location.state, None);
        settings.location_visibility = Visibility::Hide;
        assert!(Presence::from_frame(&frame, &settings).is_none());
    }

    #[test]
    fn preserves_location_order_and_switches_to_on_foot() {
        let frame = player(ActorState {
            locomotion: 1,
            location: Some(Location {
                hierarchy: vec![
                    location("Stanton"),
                    location("Hurston"),
                    location("Hurston"),
                    location(" Lorville "),
                ],
                jurisdiction: Some(location("UEE")),
                ..Default::default()
            }),
            ..Default::default()
        });
        let presence = Presence::from_frame(&frame, &Settings::default()).unwrap();
        assert_eq!(presence.details, "On foot");
        assert_eq!(
            presence.state.as_deref(),
            Some("Stanton / Hurston / Lorville")
        );
    }

    #[test]
    fn selects_location_detail_before_formatting_or_discarding_blanks() {
        let mut place = Location {
            hierarchy: ["Stanton", "Crusader", "Daymar", "Shubin"]
                .map(location)
                .into(),
            jurisdiction: Some(location("UEE")),
            ..Default::default()
        };
        for (detail, expected) in [
            (LocationDetail::Full, "Stanton / Crusader / Daymar / Shubin"),
            (LocationDetail::First, "Stanton"),
            (LocationDetail::FirstTwo, "Stanton / Crusader"),
            (LocationDetail::FirstThree, "Stanton / Crusader / Daymar"),
            (LocationDetail::Last, "Shubin"),
            (LocationDetail::Jurisdiction, "UEE"),
        ] {
            let settings = Settings {
                location_detail: detail,
                ..Default::default()
            };
            assert_eq!(
                location_label(Some(&place), &settings).as_deref(),
                Some(expected)
            );
        }
        let mut settings = Settings {
            location_detail: LocationDetail::First,
            ..Default::default()
        };
        place.hierarchy[0] = location(" ");
        place.hierarchy[0].id = "internal_record_name".into();
        assert_eq!(location_label(Some(&place), &settings), None);
        place.hierarchy.clear();
        settings.location_detail = LocationDetail::Last;
        assert_eq!(location_label(Some(&place), &settings), None);
        place.hierarchy.push(location("Pyro"));
        settings.location_detail = LocationDetail::FirstThree;
        assert_eq!(
            location_label(Some(&place), &settings).as_deref(),
            Some("Pyro")
        );
        place.jurisdiction = None;
        settings.location_detail = LocationDetail::Jurisdiction;
        assert_eq!(location_label(Some(&place), &settings), None);
    }

    #[test]
    fn location_detail_restricts_raw_pills_and_respects_privacy() {
        let frame = player(ActorState {
            location: Some(Location {
                hierarchy: ["Stanton", "Crusader", "Orison"]
                    .map(|name| LocationName {
                        id: name.to_lowercase(),
                        display_name: name.into(),
                    })
                    .into(),
                jurisdiction: Some(location("UEE")),
                ..Default::default()
            }),
            ..Default::default()
        });
        let mut settings = Settings {
            location_detail: LocationDetail::First,
            lines: [
                vec!["location".into()],
                vec![
                    "actor.state.location.hierarchy.display_name".into(),
                    "actor.state.location.hierarchy.id".into(),
                ],
            ],
            ..Default::default()
        };
        let view = Presence::from_frame(&frame, &settings).unwrap();
        assert_eq!(view.details, "Stanton");
        assert_eq!(
            view.state.as_deref(),
            Some("Location names Stanton · Location IDs stanton")
        );
        settings.location_detail = LocationDetail::Custom;
        settings.location_text = " On  patrol ".into();
        settings.lines[1].push("actor.state.location.jurisdiction.display_name".into());
        let view = Presence::from_frame(&frame, &settings).unwrap();
        assert_eq!(view.details, "On patrol");
        assert_eq!(view.state, None);
        settings.location_visibility = Visibility::Redact;
        assert_eq!(
            Presence::from_frame(&frame, &settings).unwrap().details,
            "Location redacted"
        );
        settings.location_visibility = Visibility::Hide;
        assert!(Presence::from_frame(&frame, &settings).is_none());
    }

    #[test]
    fn falls_back_to_jurisdiction_and_can_hide_it() {
        let frame = player(ActorState {
            location: Some(Location {
                hierarchy: vec![location(" ")],
                jurisdiction: Some(location("Pyro")),
                ..Default::default()
            }),
            ..Default::default()
        });
        assert_eq!(
            Presence::from_frame(&frame, &Settings::default())
                .unwrap()
                .details,
            "Pyro"
        );
        let mut custom = Settings::default();
        custom.lines[1].clear();
        assert_eq!(Presence::from_frame(&frame, &custom), None);
    }

    #[test]
    fn ignores_instance_id_and_prefers_class() {
        let mut ship = VehicleState {
            name: "AEGS_Avenger_Titan_877343717547".into(),
            class_name: String::new(),
            ..Default::default()
        };
        assert_eq!(ship_model(&ship).unwrap(), "AEGS Avenger Titan");
        ship.class_name = "RSI_Aurora_MR".into();
        assert_eq!(ship_model(&ship).unwrap(), "RSI Aurora MR");
    }

    #[test]
    fn empty_front_end_and_loading_frames_clear_presence() {
        assert_eq!(
            Presence::from_frame(&Frame::default(), &Settings::default()),
            None
        );
        let mut frame = Frame {
            vehicle: Some(VehicleFrame {
                state: Some(VehicleState {
                    name: "Gladius".into(),
                    ..Default::default()
                }),
            }),
            ..Default::default()
        };
        assert_eq!(
            Presence::from_frame(&frame, &Settings::default())
                .unwrap()
                .details,
            "Aboard Gladius"
        );
        for state in [1, 2] {
            frame.game = Some(GameFrame {
                state,
                ..Default::default()
            });
            assert_eq!(Presence::from_frame(&frame, &Settings::default()), None);
        }
    }

    #[test]
    fn bounds_text_without_splitting_utf8() {
        assert_eq!(discord_text("星".repeat(150)), "星".repeat(128));
    }
}
