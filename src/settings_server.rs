use std::{net::Ipv4Addr, path::PathBuf, sync::Arc};

use anyhow::{Context, Result};
use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, Request, State},
    http::{HeaderValue, StatusCode, header},
    middleware::{self, Next},
    response::{Html, IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use tokio::{
    net::TcpListener,
    sync::{Mutex, watch},
};

use crate::{
    example, fields,
    presence::Presence,
    settings::Settings,
    telemetry::{self, Authorization, Frame},
};

struct App {
    settings: watch::Sender<Settings>,
    path: PathBuf,
    frame: watch::Receiver<Option<Frame>>,
    authorization: watch::Sender<Option<Authorization>>,
    saving: Mutex<()>,
}

pub async fn start(
    settings: watch::Sender<Settings>,
    path: PathBuf,
    frame: watch::Receiver<Option<Frame>>,
    authorization: watch::Sender<Option<Authorization>>,
) -> Result<String> {
    let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, 0))
        .await
        .context("Could not open the local settings page")?;
    let host = listener.local_addr()?.to_string();
    let base = format!("/{:032x}/", rand::random::<u128>());
    let url = format!("http://{host}{base}");
    let router = Router::new()
        .route(&base, get(async || Html(include_str!("settings.html"))))
        .route(&format!("{base}config"), get(config).put(save))
        .route(&format!("{base}preview"), post(preview))
        .route(&format!("{base}telemetry"), post(set_telemetry))
        .with_state(Arc::new(App {
            settings,
            path,
            frame,
            authorization,
            saving: Mutex::new(()),
        }))
        .layer(DefaultBodyLimit::max(64 * 1024))
        .layer(middleware::from_fn_with_state(host, local_only));

    tokio::spawn(async move {
        if let Err(error) = axum::serve(listener, router).await {
            eprintln!("Settings server stopped ({error})");
        }
    });
    Ok(url)
}

async fn local_only(State(host): State<String>, request: Request, next: Next) -> Response {
    let headers = request.headers();
    let foreign_origin = headers
        .get(header::ORIGIN)
        .is_some_and(|origin| origin.as_bytes() != format!("http://{host}").as_bytes());
    if foreign_origin
        || headers.get(header::HOST).map(HeaderValue::as_bytes) != Some(host.as_bytes())
    {
        return StatusCode::FORBIDDEN.into_response();
    }

    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(
            "default-src 'none'; connect-src 'self'; script-src 'unsafe-inline'; style-src 'unsafe-inline'; img-src 'self' data:; frame-ancestors 'none'; base-uri 'none'; form-action 'none'",
        ),
    );
    response
}

async fn config(State(app): State<Arc<App>>) -> Json<Value> {
    Json(json!({
        "settings": app.settings.borrow().clone(),
        "fields": fields::catalog(),
    }))
}

type HttpError = (StatusCode, String);

async fn set_telemetry(
    State(app): State<Arc<App>>,
    Json(passphrase): Json<String>,
) -> Result<StatusCode, HttpError> {
    let value = telemetry::authorization(&passphrase).map_err(|_| {
        (
            StatusCode::BAD_REQUEST,
            "Use the passphrase copied from Game Telemetry.".into(),
        )
    })?;
    app.authorization.send_replace(Some(value));
    Ok(StatusCode::NO_CONTENT)
}

fn validate(settings: &Settings) -> Result<(), HttpError> {
    settings
        .validate()
        .map_err(|err| (StatusCode::BAD_REQUEST, err.to_string()))
}

async fn preview(
    State(app): State<Arc<App>>,
    Json(settings): Json<Settings>,
) -> Result<Json<Value>, HttpError> {
    validate(&settings)?;
    let frame = app.frame.borrow();
    let activity = Presence::from_frame(
        frame.as_ref().unwrap_or_else(|| example::frame()),
        &settings,
    );
    Ok(Json(json!({"live": frame.is_some(), "activity": activity})))
}

async fn save(
    State(app): State<Arc<App>>,
    Json(settings): Json<Settings>,
) -> Result<StatusCode, HttpError> {
    validate(&settings)?;
    tokio::task::spawn_blocking(move || {
        let _guard = app.saving.blocking_lock();
        settings.save(&app.path)?;
        app.settings.send_replace(settings);
        Ok(())
    })
    .await
    .context("Could not finish saving settings")
    .and_then(|result| result)
    .map_err(|error| (StatusCode::INTERNAL_SERVER_ERROR, format!("{error:#}")))?;
    Ok(StatusCode::NO_CONTENT)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{
        io::{AsyncReadExt, AsyncWriteExt},
        net::TcpStream,
    };

    async fn request(url: &str, method: &str, route: &str, origin: &str, body: &str) -> String {
        let (host, base) = url
            .strip_prefix("http://")
            .unwrap()
            .split_once('/')
            .unwrap();
        let mut socket = TcpStream::connect(host).await.unwrap();
        let message = format!(
            "{method} /{base}{route} HTTP/1.1\r\nHost: {host}\r\n{origin}\
             Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        socket.write_all(message.as_bytes()).await.unwrap();
        let mut response = String::new();
        socket.read_to_string(&mut response).await.unwrap();
        response
    }

    #[tokio::test]
    async fn preview_is_private_and_only_saving_publishes_settings() {
        let (tx, rx) = watch::channel(Settings::default());
        let (feed, frame) = watch::channel(None);
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join("settings.json");
        let (auth_tx, auth_rx) = watch::channel(None);
        let url = start(tx, path.clone(), frame, auth_tx).await.unwrap();
        let (_, token) = url.trim_end_matches('/').rsplit_once('/').unwrap();
        assert_eq!(token.len(), 32);
        let public = url.replace(token, "wrong");
        assert!(
            request(&public, "GET", "config", "", "")
                .await
                .starts_with("HTTP/1.1 404")
        );

        let response = request(&url, "GET", "config", "", "").await;
        assert!(response.contains("cache-control: no-store"));
        let (_, body) = response.split_once("\r\n\r\n").unwrap();
        let config: Value = serde_json::from_str(body).unwrap();
        let body = config["settings"].to_string();
        let foreign = "Origin: https://example.org\r\n";
        let phrase = r#""test input""#;
        assert!(
            request(&url, "POST", "telemetry", foreign, phrase)
                .await
                .starts_with("HTTP/1.1 403")
        );
        assert!(
            request(&url, "POST", "telemetry", "", r#""""#)
                .await
                .starts_with("HTTP/1.1 400")
        );
        assert!(auth_rx.borrow().is_none());
        assert!(
            request(&url, "POST", "telemetry", "", phrase)
                .await
                .starts_with("HTTP/1.1 204")
        );
        assert_eq!(auth_rx.borrow().as_ref().unwrap(), "Bearer test input");
        assert!(
            !request(&url, "GET", "config", "", "")
                .await
                .contains("test input")
        );
        assert!(
            request(&url, "PUT", "config", foreign, &body)
                .await
                .starts_with("HTTP/1.1 403")
        );
        for live in [false, true] {
            if live {
                feed.send_replace(Some(Frame::default()));
            }
            let response = request(&url, "POST", "preview", "", &body).await;
            let preview: Value =
                serde_json::from_str(response.split_once("\r\n\r\n").unwrap().1).unwrap();
            assert_eq!(preview["live"], live);
            if live {
                assert!(preview["activity"].is_null());
            } else {
                assert_eq!(preview["activity"]["details"], "Piloting MISC Prospector");
                assert_eq!(preview["activity"]["state"], "Stanton / Crusader / Orison");
            }
        }
        assert!(!rx.has_changed().unwrap());
        assert!(!path.exists());

        assert!(
            request(&url, "PUT", "config", "", &body)
                .await
                .starts_with("HTTP/1.1 204")
        );
        assert!(rx.has_changed().unwrap());
        assert!(path.is_file());
        assert!(
            !std::fs::read_to_string(path)
                .unwrap()
                .contains("test input")
        );
    }
}
