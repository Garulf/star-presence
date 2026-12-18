#![cfg_attr(all(windows, not(test)), windows_subsystem = "windows")]

mod discord;
mod example;
mod fields;
mod presence;
mod publisher;
mod settings;
mod settings_server;
mod telemetry;
mod tray;

use std::{num::NonZeroU16, time::Duration};

use anyhow::{Context, Result};
use clap::Parser;
use presence::Presence;
use publisher::Update;
use settings::{Settings, Store};
use telemetry::{Authorization, Frame};
use tokio::{
    sync::watch,
    time::{sleep, timeout},
};

const RETRY: Duration = Duration::from_secs(5);
const STALE: Duration = Duration::from_secs(10);

#[derive(Parser)]
#[command(version, about)]
struct Options {
    /// Override the saved Discord Application ID for this run
    #[arg(long, env = "DISCORD_APPLICATION_ID", value_parser = settings::application_id)]
    app_id: Option<String>,

    /// Open the settings page in your browser
    #[arg(long)]
    settings: bool,

    /// Run in the terminal without a system tray icon
    #[arg(long)]
    no_tray: bool,

    /// Print activity locally without connecting to Discord
    #[arg(long)]
    dry_run: bool,

    /// Local Star Citizen telemetry port
    #[arg(long, default_value = "2942")]
    port: NonZeroU16,
}

fn main() -> Result<()> {
    #[cfg(windows)]
    let interactive = {
        use windows_sys::Win32::System::Console::*;
        unsafe {
            if GetStdHandle(STD_OUTPUT_HANDLE).is_null() {
                AttachConsole(ATTACH_PARENT_PROCESS);
            }
            !GetStdHandle(STD_ERROR_HANDLE).is_null()
        }
    };
    let result = run();
    #[cfg(windows)]
    if let Err(error) = &result
        && !interactive
    {
        use windows_sys::{Win32::UI::WindowsAndMessaging::*, core::w};
        let message: Vec<_> = format!("{error:#}").encode_utf16().chain([0]).collect();
        unsafe {
            MessageBoxW(
                std::ptr::null_mut(),
                message.as_ptr(),
                w!("Star Presence"),
                MB_ICONERROR,
            )
        };
    }
    result
}

#[tokio::main(flavor = "current_thread")]
async fn run() -> Result<()> {
    let options = Options::parse();
    let path = settings::config_path()?;
    let _instance = settings::lock_instance(&path)?;
    let settings =
        Settings::load(&path).with_context(|| format!("Could not load {}", path.display()))?;
    let needs_id = !options.dry_run && options.app_id.is_none() && settings.app_id.is_none();
    let config = Store::new(path, settings);
    let changes = config.subscribe();
    let (frames, latest) = watch::channel(None);
    let (updates, target) = watch::channel(None);

    let (auth, credentials) = watch::channel(None);
    let url = settings_server::start(config.clone(), latest.clone(), auth).await?;
    eprintln!("Settings: {url}");
    if needs_id {
        eprintln!("Enter your Discord Application ID in Settings to start sharing.");
    }
    if options.settings || needs_id {
        tray::open_settings(&url);
    }
    if options.dry_run {
        eprintln!("Preview only. Discord is disabled.");
    } else if options.app_id.is_some() {
        eprintln!("Using the Application ID override for this session.");
    }

    let run = async move {
        tokio::select! {
            _ = follow_game(options.port.get(), frames, credentials) => Ok(()),
            _ = format_updates(latest, changes, updates, &options) => Ok(()),
            result = tray::run(config, url, options.no_tray) => result,
            result = tokio::signal::ctrl_c() => result.map_err(Into::into),
        }
    };
    let (result, ()) = tokio::join!(run, publisher::publish(target));
    result?;
    Ok(())
}

async fn format_updates(
    mut frames: watch::Receiver<Option<Frame>>,
    mut changes: watch::Receiver<Settings>,
    updates: watch::Sender<Option<Update>>,
    options: &Options,
) {
    let mut previous_preview = None;
    loop {
        tokio::select! {
            event = frames.changed() => if event.is_err() { return },
            event = changes.changed() => if event.is_err() { return },
        }
        let settings = changes.borrow_and_update();
        let activity = frames
            .borrow_and_update()
            .as_ref()
            .and_then(|frame| Presence::from_frame(frame, &settings));
        if options.dry_run {
            if activity != previous_preview {
                match &activity {
                    Some(presence) => {
                        println!("{}", presence.details);
                        if let Some(state) = &presence.state {
                            println!("  {state}");
                        }
                    }
                    None => println!("Activity cleared."),
                }
                previous_preview = activity;
            }
        } else {
            let app_id = options.app_id.as_ref().or(settings.app_id.as_ref());
            let next = activity.zip(app_id).map(|(presence, id)| Update {
                app_id: id.clone(),
                presence,
                privacy: settings.privacy(),
            });
            if next != *updates.borrow() {
                updates.send_replace(next);
            }
        }
    }
}

async fn follow_game(
    port: u16,
    tx: watch::Sender<Option<Frame>>,
    mut credentials: watch::Receiver<Option<Authorization>>,
) {
    let mut previous_error = String::new();
    eprintln!("Waiting for Star Citizen on 127.0.0.1:{port}...");
    loop {
        let current = credentials.borrow_and_update().clone();
        let changed = credentials.wait_for(|next| *next != current);
        tokio::pin!(changed);
        let result = tokio::select! {
            result = read_stream(port, &tx, current.as_ref()) => result,
            next = &mut changed => {
                tx.send_replace(None);
                if next.is_err() { return; }
                continue;
            }
        };
        if tx.send_replace(None).is_some() {
            previous_error.clear();
        }
        if let Err(error) = result {
            let status = error.downcast_ref::<tonic::Status>();
            if status.is_some_and(|s| s.code() == tonic::Code::Unauthenticated) {
                eprintln!(
                    "Open Game & Discord in Settings and paste your Game Telemetry Passphrase to reconnect."
                );
                if changed.await.is_err() {
                    return;
                }
                continue;
            }
            let message = match status {
                Some(s) => format!("gRPC {}", s.code()),
                None => format!("{error:#}"),
            };
            if message != previous_error {
                eprintln!("Telemetry unavailable ({message}). Retrying every 5 seconds.");
                previous_error = message;
            }
        }
        tokio::select! {
            _ = sleep(RETRY) => {},
            next = changed => if next.is_err() { return; },
        }
    }
}

async fn read_stream(
    port: u16,
    tx: &watch::Sender<Option<Frame>>,
    auth: Option<&Authorization>,
) -> Result<()> {
    let mut stream = timeout(STALE, telemetry::subscribe(port, auth))
        .await
        .context("subscription timed out")??;
    loop {
        let frame = timeout(STALE, stream.message())
            .await
            .context("no telemetry for 10 seconds")??
            .context("stream ended")?;
        if tx.send_replace(Some(frame)).is_none() {
            eprintln!("Receiving Star Citizen telemetry.");
        }
    }
}
