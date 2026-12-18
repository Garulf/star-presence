use anyhow::{Context, Result};
use prost::{Enumeration, Message};
use tonic::{Streaming, client::Grpc, codegen::http::uri::PathAndQuery, transport::Endpoint};
use tonic_prost::ProstCodec;

const STREAM_PATH: &str = "/sc.game.telemetry.v1.GameTelemetryService/TelemetryStream";

pub async fn subscribe(port: u16) -> Result<Streaming<Frame>> {
    let channel = Endpoint::from_shared(format!("http://127.0.0.1:{port}"))?
        .connect()
        .await?;
    let mut client = Grpc::new(channel);
    client
        .ready()
        .await
        .context("telemetry service unavailable")?;
    let response = client
        .server_streaming(
            tonic::Request::new(()),
            PathAndQuery::from_static(STREAM_PATH),
            ProstCodec::default(),
        )
        .await?;
    Ok(response.into_inner())
}

// Partial sc.game.telemetry.v1 schema for PTU 5.0.205.26720. Prost skips all other fields.
#[derive(Clone, PartialEq, Message)]
pub struct Frame {
    #[prost(message, optional, tag = "3")]
    pub vehicle: Option<VehicleFrame>,
    #[prost(message, optional, tag = "6")]
    pub actor: Option<ActorFrame>,
    #[prost(message, optional, tag = "9")]
    pub game: Option<GameFrame>,
}

#[derive(Clone, PartialEq, Message)]
pub struct GameFrame {
    #[prost(enumeration = "GameState", tag = "1")]
    pub state: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Enumeration)]
pub enum GameState {
    Unspecified = 0,
    FrontEnd = 1,
    Loading = 2,
    InGame = 3,
}

#[derive(Clone, PartialEq, Message)]
pub struct VehicleFrame {
    #[prost(message, optional, tag = "2")]
    pub state: Option<VehicleState>,
}

#[derive(Clone, PartialEq, Message)]
pub struct VehicleState {
    #[prost(string, tag = "1")]
    pub name: String,
    #[prost(string, tag = "2")]
    pub class_name: String,
}

#[derive(Clone, PartialEq, Message)]
pub struct ActorFrame {
    #[prost(message, optional, tag = "2")]
    pub state: Option<ActorState>,
}

#[derive(Clone, PartialEq, Message)]
pub struct ActorState {
    #[prost(enumeration = "Locomotion", tag = "1")]
    pub locomotion: i32,
    #[prost(enumeration = "CrewRole", tag = "2")]
    pub crew_role: i32,
    #[prost(message, optional, tag = "6")]
    pub location: Option<Location>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Enumeration)]
pub enum Locomotion {
    Unspecified = 0,
    OnFoot = 1,
    Eva = 2,
    Seated = 3,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Enumeration)]
pub enum CrewRole {
    Unspecified = 0,
    Pilot = 1,
    Gunner = 2,
    Crew = 3,
}

#[derive(Clone, PartialEq, Message)]
pub struct Location {
    #[prost(message, repeated, tag = "1")]
    pub hierarchy: Vec<LocationName>,
    #[prost(message, optional, tag = "2")]
    pub jurisdiction: Option<LocationName>,
}

#[derive(Clone, PartialEq, Message)]
pub struct LocationName {
    #[prost(string, tag = "1")]
    pub id: String,
    #[prost(string, tag = "2")]
    pub display_name: String,
}
