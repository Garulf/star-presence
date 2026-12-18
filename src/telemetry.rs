use anyhow::{Context, Result};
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

include!(concat!(env!("OUT_DIR"), "/sc.game.telemetry.v1.rs"));

pub type Frame = TelemetryStreamResponse;
pub type Location = ActorLocation;
pub type CrewRole = ActorCrewRole;
pub type Locomotion = ActorLocomotionState;
