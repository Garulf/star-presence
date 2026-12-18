use std::{collections::HashMap, sync::LazyLock};

use prost_reflect::{
    DescriptorPool, DynamicMessage, FieldDescriptor, Kind, MessageDescriptor, Value,
};
use serde::Serialize;

use crate::{settings::LocationDetail, telemetry::Frame};

#[derive(Clone, Serialize)]
pub struct Field {
    pub id: String,
    pub label: String,
    pub group: String,
    pub privacy: Option<&'static str>,
    #[serde(skip)]
    path: Vec<FieldDescriptor>,
}

static FRAME: LazyLock<MessageDescriptor> = LazyLock::new(|| {
    DescriptorPool::decode(include_bytes!(concat!(env!("OUT_DIR"), "/telemetry.bin")).as_slice())
        .unwrap()
        .get_message_by_name("sc.game.telemetry.v1.TelemetryStreamResponse")
        .unwrap()
});

static CATALOG: LazyLock<Vec<Field>> = LazyLock::new(|| {
    let mut fields: Vec<_> = [("ship", "Ship"), ("location", "Location")]
        .into_iter()
        .map(|(id, label)| Field {
            id: id.into(),
            label: label.into(),
            group: "Overview".into(),
            privacy: privacy_group(id),
            path: vec![],
        })
        .collect();
    collect_fields(&FRAME, &mut Vec::new(), &mut fields);
    fields.sort_by_key(|field| match field.group.as_str() {
        "Overview" => 0,
        "Instruments" => 1,
        "Vitals" => 2,
        "Vehicle" => 3,
        "Player" => 4,
        "Location" => 5,
        "Frame" => 7,
        _ => 6,
    });
    fields
});

pub fn catalog() -> Vec<Field> {
    CATALOG.clone()
}

fn collect_fields(
    message: &MessageDescriptor,
    path: &mut Vec<FieldDescriptor>,
    fields: &mut Vec<Field>,
) {
    for field in message.fields() {
        path.push(field.clone());
        if let Kind::Message(child) = field.kind() {
            collect_fields(&child, path, fields);
        } else {
            let id = path
                .iter()
                .map(FieldDescriptor::name)
                .collect::<Vec<_>>()
                .join(".");
            let (group, label) = describe(&id);
            fields.push(Field {
                privacy: privacy_group(&id),
                id,
                group: group.into(),
                label,
                path: path.clone(),
            });
        }
        path.pop();
    }
}

pub fn privacy_group(id: &str) -> Option<&'static str> {
    match id {
        "ship"
        | "vehicle.state.name"
        | "vehicle.state.class_name"
        | "vehicle.state.type"
        | "vehicle.state.manufacturer"
        | "actor.state.seat_name" => Some("ship"),
        "location" => Some("location"),
        _ if id.starts_with("actor.state.location.")
            || id.starts_with("vehicle.state.quantum_travel.destination.") =>
        {
            Some("location")
        }
        _ => None,
    }
}

fn describe(id: &str) -> (&'static str, String) {
    let groups = [
        ("actor.vitals.", "Vitals"),
        ("actor.environment.", "Environment"),
        ("actor.state.location.", "Location"),
        ("actor.state.tracked_contract.", "Contract"),
        ("actor.state.", "Player"),
        ("vehicle.state.flight.settings.", "Flight controls"),
        ("vehicle.state.flight.instruments.", "Instruments"),
        ("vehicle.state.flight.state.", "Flight"),
        ("vehicle.state.annunciators.", "Warnings"),
        ("vehicle.state.power.", "Power"),
        ("vehicle.state.quantum_travel.", "Quantum travel"),
        ("vehicle.state.", "Vehicle"),
        ("weapons.", "Weapons"),
        ("turret.", "Turret"),
        ("events.events.", "Events"),
        ("force_feedback.", "Force feedback"),
        ("game.debug.network.", "Network"),
        ("game.debug.", "Performance"),
        ("game.", "Game"),
        ("header.", "Frame"),
    ];
    let (group, key) = groups
        .into_iter()
        .find_map(|(prefix, group)| id.strip_prefix(prefix).map(|key| (group, key)))
        .unwrap_or(("Other", id));
    let label = match (group, key) {
        ("Vehicle", "health") => "Hull health",
        ("Vehicle", "name") => "Vehicle name",
        ("Vehicle", "type") => "Vehicle type",
        ("Vehicle", "master_mode.mode") => "Master mode",
        ("Vehicle", "shields.level") => "Shields",
        ("Vehicle", "shields.faces") => "Shield faces",
        ("Quantum travel", "state") => "Quantum travel",
        ("Quantum travel", "destination.display_name") => "Destination",
        ("Location", "hierarchy.display_name") => "Location names",
        ("Location", "hierarchy.id") => "Location IDs",
        ("Location", "jurisdiction.display_name") => "Jurisdiction",
        ("Player", "crime_stat") => "CrimeStat",
        ("Flight", "is_landed") => "Landed",
        ("Game", "state") => "Game state",
        ("Events", "type") => "Event",
        ("Instruments", "vertical_speed_indicator") => "Vertical speed",
        ("Weapons", "weapons.name") => "Weapon names",
        ("Warnings", _) => return (group, key.to_uppercase()),
        _ => {
            let key = key.strip_prefix("details.").unwrap_or(key);
            let key = key.strip_suffix(".current").unwrap_or(key);
            let key = key
                .strip_suffix("_ms")
                .or_else(|| key.strip_suffix("_mb"))
                .or_else(|| key.strip_suffix("_seconds"))
                .or_else(|| key.strip_suffix("_m"))
                .or_else(|| key.strip_suffix("_percent"))
                .unwrap_or(key);
            return (group, readable(key));
        }
    };
    (group, label.into())
}

fn readable(key: &str) -> String {
    let mut text = key
        .split(['_', '.'])
        .map(|word| match word {
            "id" | "uec" | "fps" | "gpu" | "vram" | "ifcs" | "scm" | "hud" | "esp" | "nav"
            | "ui" | "vtol" | "eta" | "eva" | "g" => word.to_uppercase(),
            "unix" => "Unix".into(),
            _ => word.to_string(),
        })
        .collect::<Vec<_>>()
        .join(" ");
    text[..1].make_ascii_uppercase();
    text
}

pub fn values(frame: &Frame, ids: &[&str], detail: LocationDetail) -> HashMap<String, String> {
    let mut result = HashMap::new();
    if ids.iter().all(|id| matches!(*id, "ship" | "location")) {
        return result;
    }
    let mut message = DynamicMessage::new(FRAME.clone());
    if message.transcode_from(frame).is_err() {
        return result;
    }
    for field in CATALOG
        .iter()
        .filter(|f| !f.path.is_empty() && ids.contains(&f.id.as_str()))
    {
        let mut parts = Vec::new();
        collect_values(&message, &field.path, &field.id, detail, &mut parts);
        if !parts.is_empty() {
            result.insert(
                field.id.clone(),
                format!("{} {}", field.label, parts.join(", ")),
            );
        }
    }
    result
}

fn collect_values(
    message: &DynamicMessage,
    path: &[FieldDescriptor],
    id: &str,
    detail: LocationDetail,
    parts: &mut Vec<String>,
) {
    let Some((field, rest)) = path.split_first() else {
        return;
    };
    if field.supports_presence() && !message.has_field(field) {
        return;
    }
    let raw = message.get_field(field);
    let values = raw
        .as_list()
        .unwrap_or_else(|| std::slice::from_ref(raw.as_ref()));
    let values = match field.name() {
        "hierarchy" => detail.levels(values),
        "jurisdiction" if detail == LocationDetail::Custom => return,
        _ => values,
    };
    for value in values {
        if let Value::Message(child) = value {
            collect_values(child, rest, id, detail, parts);
        } else if let Some(text) = display_value(value, field, id) {
            parts.push(text);
        }
    }
}

fn display_value(value: &Value, field: &FieldDescriptor, id: &str) -> Option<String> {
    let text = match value {
        Value::Bool(true) => "Yes".into(),
        Value::Bool(false) => "No".into(),
        Value::String(s) => s.split_whitespace().collect::<Vec<_>>().join(" "),
        Value::EnumNumber(number) => {
            let Kind::Enum(enumeration) = field.kind() else {
                return None;
            };
            let variant = enumeration.get_value(*number)?;
            let prefix = enumeration.default_value();
            let prefix = prefix.name().strip_suffix("UNSPECIFIED")?;
            let name = variant.name().strip_prefix(prefix)?;
            if name == "UNSPECIFIED" {
                return None;
            }
            readable(&name.to_ascii_lowercase())
        }
        Value::F32(n) => number(id, f64::from(*n))?,
        Value::F64(n) => number(id, *n)?,
        Value::U32(n) if id.ends_with("_mb") => format!("{n} MB"),
        Value::I64(n) if id.ends_with("_unix_ms") => format!("{n} ms"),
        Value::I32(n) => n.to_string(),
        Value::U32(n) => n.to_string(),
        Value::I64(n) => n.to_string(),
        Value::U64(n) => n.to_string(),
        _ => return None,
    };
    (!text.is_empty()).then_some(text)
}

fn number(id: &str, value: f64) -> Option<String> {
    // The landed altitude sentinel is FLT_MAX.
    if !value.is_finite() || value.abs() >= f64::from(f32::MAX) {
        return None;
    }
    let unit = match id.rsplit('.').next()? {
        "hydrogen_fuel" | "quantum_fuel" | "output" | "reserves" | "level" | "faces" | "health"
        | "spool_ratio" | "calibration_ratio" => return Some(format!("{:.0}%", value * 100.0)),
        "altitude" | "radar_altitude" | "remaining_distance_m" => " m",
        "speed" | "vertical_speed_indicator" => " m/s",
        "atmospheric_density" => " kg/m³",
        "heading" => "°",
        "heart_rate" => " bpm",
        "eta_seconds" => " s",
        "gravity" => " G",
        "external_temperature" => " °C",
        "packet_loss_percent" => "%",
        key if key.ends_with("_ms") => " ms",
        _ if id.contains(".g_meter.") => " G",
        _ if id.contains(".body_temperature.") => " °C",
        _ => "",
    };
    let decimal = format!("{value:.2}");
    let decimal = decimal.trim_end_matches('0').trim_end_matches('.');
    Some(format!("{decimal}{unit}"))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::telemetry::{
        ActorFrame, ActorState, VehicleFlight, VehicleFlightInstruments, VehicleFrame,
        VehicleShields, VehicleState, WeaponState, WeaponsFrame,
    };
    use std::collections::HashSet;

    #[test]
    fn catalog_exposes_only_metadata_for_every_leaf_and_the_two_defaults() {
        let fields = catalog();
        assert_eq!(fields[0].id, "ship");
        assert_eq!(fields[1].id, "location");
        assert_eq!(fields.len(), 181);
        let unique: HashSet<_> = fields.iter().map(|field| &field.id).collect();
        assert_eq!(unique.len(), fields.len());
        for field in fields {
            let data = serde_json::to_value(&field).unwrap();
            assert_eq!(
                data,
                serde_json::json!({
                    "id": field.id, "label": field.label,
                    "group": field.group, "privacy": field.privacy
                })
            );
            assert_ne!(field.group, "Other");
            assert!(!field.label.is_empty());
        }
    }

    #[test]
    fn repeated_messages_and_scalars_preserve_order() {
        let frame = Frame {
            weapons: Some(WeaponsFrame {
                weapons: ["Laser", "Cannon"]
                    .into_iter()
                    .map(|name| WeaponState {
                        name: name.into(),
                        ..Default::default()
                    })
                    .collect(),
                ..Default::default()
            }),
            vehicle: Some(VehicleFrame {
                state: Some(VehicleState {
                    shields: Some(VehicleShields {
                        level: 0.75,
                        faces: vec![1.0, 0.5],
                    }),
                    ..Default::default()
                }),
            }),
            ..Default::default()
        };
        let ids = ["weapons.weapons.name", "vehicle.state.shields.faces"];
        let fields = values(&frame, &ids, LocationDetail::Full);
        assert_eq!(fields[ids[0]], "Weapon names Laser, Cannon");
        assert_eq!(fields[ids[1]], "Shield faces 100%, 50%");
    }

    #[test]
    fn only_selected_present_fields_are_formatted() {
        let frame = Frame {
            actor: Some(ActorFrame {
                state: Some(ActorState {
                    locomotion: 2,
                    player_name: "Private".into(),
                    ..Default::default()
                }),
                ..Default::default()
            }),
            vehicle: Some(VehicleFrame {
                state: Some(VehicleState {
                    flight: Some(VehicleFlight {
                        instruments: Some(VehicleFlightInstruments {
                            speed: 32.,
                            hydrogen_fuel: 0.78,
                            altitude: Some(f32::MAX),
                            ..Default::default()
                        }),
                        ..Default::default()
                    }),
                    ..Default::default()
                }),
            }),
            ..Default::default()
        };
        let ids = [
            "actor.state.locomotion",
            "vehicle.state.flight.instruments.speed",
            "vehicle.state.flight.instruments.hydrogen_fuel",
            "actor.state.crime_stat",
            "vehicle.state.flight.instruments.altitude",
            "vehicle.state.flight.instruments.quantum_fuel",
            "actor.vitals.heart_rate",
            "unknown",
            "ship",
        ];
        let fields = values(&frame, &ids, LocationDetail::Full);
        assert_eq!(fields.len(), 4);
        assert_eq!(fields[ids[0]], "Locomotion EVA");
        assert_eq!(fields[ids[1]], "Speed 32 m/s");
        assert_eq!(fields[ids[2]], "Hydrogen fuel 78%");
        assert_eq!(fields[ids[3]], "CrimeStat 0");
    }
}
