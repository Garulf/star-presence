use crate::telemetry::{
    ActorState, CrewRole, Frame, GameState, Location, LocationName, Locomotion, VehicleState,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Presence {
    pub details: String,
    pub state: Option<String>,
}

impl Presence {
    pub fn from_frame(frame: &Frame, hide_location: bool) -> Option<Self> {
        if let Some(game) = &frame.game
            && matches!(game.state(), GameState::FrontEnd | GameState::Loading)
        {
            return None;
        }

        let actor = frame.actor.as_ref().and_then(|frame| frame.state.as_ref());
        let vehicle = frame
            .vehicle
            .as_ref()
            .and_then(|frame| frame.state.as_ref());
        let activity = vehicle
            .and_then(ship_model)
            .map(|model| match actor.map(ActorState::crew_role) {
                Some(CrewRole::Pilot) => format!("Piloting {model}"),
                Some(CrewRole::Gunner) => format!("Gunner aboard {model}"),
                _ => format!("Aboard {model}"),
            })
            .or_else(|| actor.and_then(on_foot));

        let location = if hide_location {
            None
        } else {
            actor
                .and_then(|actor| actor.location.as_ref())
                .and_then(location_label)
        };

        let (details, state) = match activity {
            Some(activity) => (activity, location),
            None => (location?, None),
        };
        Some(Self {
            details: discord_text(details),
            state: state.map(discord_text),
        })
    }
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

fn location_label(location: &Location) -> Option<String> {
    let mut names: Vec<_> = location.hierarchy.iter().filter_map(place_name).collect();
    names.dedup();
    if names.is_empty() {
        location.jurisdiction.as_ref().and_then(place_name)
    } else {
        Some(names.join(" / "))
    }
}

fn place_name(place: &LocationName) -> Option<String> {
    label(&place.display_name).or_else(|| label(&place.id.replace('_', " ")))
}

fn discord_text(mut text: String) -> String {
    text.truncate(text.floor_char_boundary(128));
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
            actor: Some(ActorFrame { state: Some(actor) }),
            ..Default::default()
        }
    }

    #[test]
    fn decodes_ptu_wire_fields_and_skips_unrelated_data() {
        // A vehicle, an actor with a player name, and an in-game frame.
        let packet = b"\x1a\x13\x12\x11\x12\x0fMISC_Prospector\x32\x19\x12\x17\x08\x03\x10\x01\x32\x0a\x0a\x08\x12\x06Orison\x4a\x05Pilot\x4a\x02\x08\x03";
        let frame = Frame::decode(packet.as_slice()).unwrap();
        let presence = Presence::from_frame(&frame, false).unwrap();
        assert_eq!(presence.details, "Piloting MISC Prospector");
        assert_eq!(presence.state.as_deref(), Some("Orison"));
        assert_eq!(Presence::from_frame(&frame, true).unwrap().state, None);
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
            }),
            ..Default::default()
        });
        let presence = Presence::from_frame(&frame, false).unwrap();
        assert_eq!(presence.details, "On foot");
        assert_eq!(
            presence.state.as_deref(),
            Some("Stanton / Hurston / Lorville")
        );
    }

    #[test]
    fn falls_back_to_jurisdiction_and_can_hide_it() {
        let frame = player(ActorState {
            location: Some(Location {
                hierarchy: vec![location(" ")],
                jurisdiction: Some(location("Pyro")),
            }),
            ..Default::default()
        });
        assert_eq!(Presence::from_frame(&frame, false).unwrap().details, "Pyro");
        assert_eq!(Presence::from_frame(&frame, true), None);
    }

    #[test]
    fn ignores_instance_id_and_prefers_class() {
        let mut ship = VehicleState {
            name: "AEGS_Avenger_Titan_877343717547".into(),
            class_name: String::new(),
        };
        assert_eq!(ship_model(&ship).unwrap(), "AEGS Avenger Titan");
        ship.class_name = "RSI_Aurora_MR".into();
        assert_eq!(ship_model(&ship).unwrap(), "RSI Aurora MR");
    }

    #[test]
    fn empty_front_end_and_loading_frames_clear_presence() {
        assert_eq!(Presence::from_frame(&Frame::default(), false), None);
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
            Presence::from_frame(&frame, false).unwrap().details,
            "Aboard Gladius"
        );
        for state in [1, 2] {
            frame.game = Some(GameFrame { state });
            assert_eq!(Presence::from_frame(&frame, false), None);
        }
    }

    #[test]
    fn bounds_text_without_splitting_utf8() {
        assert_eq!(discord_text("星".repeat(50)), "星".repeat(42));
    }
}
