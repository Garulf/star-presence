use std::sync::LazyLock;

use crate::telemetry::*;

pub(crate) fn frame() -> &'static Frame {
    static EXAMPLE: LazyLock<Frame> = LazyLock::new(|| {
        let axis = Some(AxisFeedback {
            resistance: 0.4,
            damping: 0.2,
        });
        let axes = Some(FeedbackAxes {
            x: axis,
            y: axis,
            z: axis,
        });
        Frame {
            header: Some(FrameHeader {
                sequence: 482,
                game_time_unix_ms: 1_800_000_000_000,
            }),
            actor: Some(actor()),
            vehicle: Some(VehicleFrame {
                state: Some(ship()),
            }),
            game: Some(game()),
            weapons: Some(WeaponsFrame {
                settings: Some(WeaponsSettings::default()),
                preset_name: "Lasers".into(),
                preset_index: 1,
                weapons: vec![WeaponState {
                    name: "Laser repeater".into(),
                    is_powered: true,
                    ready_to_fire: true,
                    contained_in_preset: true,
                }],
                countermeasures: vec![Countermeasures {
                    r#type: countermeasures::CountermeasureType::Decoy as i32,
                    amount: 24,
                }],
            }),
            events: Some(EventsFrame {
                events: vec![GameEvent {
                    r#type: game_event::GameEventType::ActorEnterSeat as i32,
                }],
            }),
            force_feedback: Some(ForceFeedbackFrame {
                angular: axes,
                linear: axes,
                ..Default::default()
            }),
            turret: Some(TurretFrame::default()),
        }
    });
    &EXAMPLE
}

fn place(name: &str) -> LocationName {
    LocationName {
        id: name.to_ascii_lowercase(),
        display_name: name.into(),
    }
}

fn actor() -> ActorFrame {
    let gauge = |current| {
        Some(Gauge {
            current,
            max: 100.0,
        })
    };
    ActorFrame {
        state: Some(ActorState {
            player_name: "Pilot".into(),
            locomotion: Locomotion::Seated as i32,
            crew_role: CrewRole::Pilot as i32,
            seat_name: "Pilot seat".into(),
            operator_mode: Some(ActorOperatorMode::Flight as i32),
            uec_balance: 125_000,
            crime_stat: 0,
            location: Some(Location {
                hierarchy: vec![place("Stanton"), place("Crusader"), place("Orison")],
                jurisdiction: Some(place("UEE")),
                armistice_zone: true,
            }),
            tracked_contract: Some(ActorContract {
                revision: 1,
                details: Some(ContractDetails {
                    contract_id: "survey-01".into(),
                    title: "Mineral survey".into(),
                    giver_name: "Mining Guild".into(),
                    current_objective: Some(ContractObjective {
                        text: "Scan the deposit".into(),
                    }),
                    objectives_completed: 1,
                    objectives_total: 3,
                    ends_at_unix_ms: Some(1_800_003_600_000),
                }),
            }),
        }),
        vitals: Some(ActorVitals {
            health: gauge(98.0),
            oxygen: gauge(100.0),
            hunger: gauge(84.0),
            thirst: gauge(78.0),
            body_temperature: Some(Gauge {
                current: 37.0,
                max: 42.0,
            }),
            heart_rate: 72.0,
            gravity: 1.0,
            pressure: 1.0,
            intoxication_level: 0,
        }),
        environment: Some(ActorEnvironment {
            external_temperature: 21.0,
            ambient_radiation_rate: 0.0,
            breathable_atmosphere: true,
        }),
    }
}

fn ship() -> VehicleState {
    let nominal = vehicle_annunciator::AnnunciatorState::Nominal as i32;
    VehicleState {
        name: "Prospector".into(),
        class_name: "MISC_Prospector".into(),
        manufacturer: "MISC".into(),
        r#type: VehicleType::Spaceship as i32,
        lights_enabled: true,
        doors: Some(VehicleDoorState {
            open_state: vehicle_door_state::DoorOpenState::Closed as i32,
            lock_state: vehicle_door_state::DoorLockState::Locked as i32,
        }),
        annunciators: Some(VehicleAnnunciator {
            pwr: nominal,
            wpn: nominal,
            thr: nominal,
            shld: nominal,
            cool: nominal,
            qdrv: nominal,
            radr: nominal,
            prox: nominal,
            hit: nominal,
            misl: nominal,
        }),
        flight: Some(flight()),
        power: Some(VehiclePowerState {
            powerplants: true,
            engines: true,
            weapons: true,
            coolers: true,
            life_support: true,
            gravity_generators: true,
            sensors: true,
            shield_generators: true,
            shield_emitters: true,
        }),
        shields: Some(VehicleShields {
            level: 0.98,
            faces: vec![1.0, 0.96],
        }),
        health: Some(1.0),
        master_mode: Some(VehicleMasterModeState {
            mode: VehicleMasterMode::Scm as i32,
            spooled: false,
        }),
        quantum_travel: Some(VehicleQuantumTravel {
            state: QuantumTravelState::Idle as i32,
            destination: Some(place("Daymar")),
            remaining_distance_m: Some(450_000.0),
            eta_seconds: Some(12.0),
            ..Default::default()
        }),
    }
}

fn flight() -> VehicleFlight {
    let retracted = Some(VehicleComponentDeploymentState::Retracted as i32);
    let enabled = Some(Availability {
        enabled: true,
        active: true,
    });
    VehicleFlight {
        state: Some(VehicleFlightState {
            is_landed: false,
            gear: retracted,
            vtol: retracted,
            transformation: retracted,
        }),
        settings: Some(VehicleFlightSettings {
            ifcs_coupled: enabled,
            ifcs_esp: enabled,
            ifcs_gravity_compensation: enabled,
            ifcs_g_safe: enabled,
            ifcs_cruise_mode: Some(Availability {
                enabled: true,
                active: false,
            }),
            ifcs_speed_limiter: enabled,
            ifcs_proximity_assist: enabled,
            ifcs_proximity_assist_landing: enabled,
            ifcs_stability: enabled,
            ifcs_core: enabled,
            ifcs_wind_compensation: enabled,
            ifcs_command_behaviour: enabled,
            ..Default::default()
        }),
        instruments: Some(VehicleFlightInstruments {
            speed: 246.0,
            altitude: Some(1840.0),
            radar_altitude: 800.0,
            vertical_speed_indicator: 12.0,
            atmospheric_density: 1.2,
            heading: 90.0,
            hydrogen_fuel: 0.91,
            quantum_fuel: Some(0.82),
            g_meter: Some(Gauge {
                current: 1.0,
                max: 5.0,
            }),
            boost: Some(VehicleThrusterBoost {
                reserves: 0.92,
                ..Default::default()
            }),
        }),
    }
}

fn game() -> GameFrame {
    GameFrame {
        state: GameState::InGame as i32,
        game_mode: "PU".into(),
        menu_open: false,
        debug: Some(GameDebugInfo {
            fps: 65.0,
            frame_time_ms: 15.38,
            main_thread_ms: 9.0,
            render_thread_ms: 12.0,
            gpu_ms: Some(11.0),
            vram: Some(VideoMemory {
                used_mb: 8124,
                budget_mb: 12288,
            }),
            network: Some(NetworkStats {
                ping_ms: 32.0,
                packet_loss_percent: 0.0,
                bits_per_second_in: 400_000,
                bits_per_second_out: 96_000,
            }),
            server: Some(ServerPerformance {
                fps: 30.0,
                min_frame_time_ms: 28.0,
                max_frame_time_ms: 40.0,
                hitch_count: 0,
            }),
            universe_time_unix_ms: 31_100_000_000_000,
            shard_id: Some("sample-01".into()),
            shard_name: Some("Example shard".into()),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{fields, presence::Presence, settings::Settings};

    #[test]
    fn every_picker_field_has_an_example_value() {
        let frame = frame();
        let settings = Settings::default();
        let activity = Presence::from_frame(frame, &settings).unwrap();
        assert_eq!(activity.details, "Piloting MISC Prospector");
        assert_eq!(
            activity.state.as_deref(),
            Some("Stanton / Crusader / Orison")
        );
        let catalog = fields::catalog();
        let ids: Vec<_> = catalog
            .iter()
            .skip(2)
            .map(|field| field.id.as_str())
            .collect();
        let values = fields::values(frame, &ids, settings.location_detail);
        for id in ids {
            assert!(values.contains_key(id), "No sample value for {id}");
        }
        assert_eq!(values["vehicle.state.shields.level"], "98%");
        assert_eq!(values["vehicle.state.flight.instruments.speed"], "246 m/s");
    }
}
