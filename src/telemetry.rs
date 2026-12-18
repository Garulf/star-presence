use anyhow::{Context, Result, ensure};
use tonic::metadata::{Ascii, MetadataValue};
use tonic::{Streaming, client::Grpc, codegen::http::uri::PathAndQuery, transport::Endpoint};
use tonic_prost::ProstCodec;

const STREAM_PATH: &str = "/sc.game.telemetry.v1.GameTelemetryService/TelemetryStream";

pub type Authorization = MetadataValue<Ascii>;

pub fn authorization(passphrase: &str) -> Result<Authorization> {
    ensure!(
        (1..=128).contains(&passphrase.len())
            && passphrase.trim() == passphrase
            && passphrase.bytes().all(|byte| (0x20..=0x7e).contains(&byte)),
        "Use 1 to 128 printable ASCII characters without leading or trailing spaces."
    );
    let mut value: Authorization = format!("Bearer {passphrase}").parse()?;
    value.set_sensitive(true);
    Ok(value)
}

pub async fn subscribe(port: u16, auth: Option<&Authorization>) -> Result<Streaming<Frame>> {
    let channel = Endpoint::from_shared(format!("http://127.0.0.1:{port}"))?
        .connect()
        .await?;
    let mut client = Grpc::new(channel);
    client
        .ready()
        .await
        .context("telemetry service unavailable")?;
    let mut request = tonic::Request::new(());
    if let Some(auth) = auth {
        request.metadata_mut().insert("authorization", auth.clone());
    }
    let response = client
        .server_streaming(
            request,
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bearer_metadata_is_sensitive_and_preserves_internal_spaces() {
        let header = authorization("test value!").unwrap();
        assert_eq!(header.to_str().unwrap(), "Bearer test value!");
        assert!(header.is_sensitive());
        assert!(!format!("{header:?}").contains("test value!"));
    }

    #[test]
    fn validates_telemetry_passphrase_limits() {
        assert!(authorization("~").is_ok());
        assert!(authorization(&"x".repeat(128)).is_ok());
        for value in [
            "",
            " x",
            "x ",
            "x\ty",
            "x\ny",
            "á",
            "\x7f",
            &"x".repeat(129),
        ] {
            assert!(authorization(value).is_err());
        }
    }
}
