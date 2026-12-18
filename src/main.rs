mod presence;
mod telemetry;

use std::{num::NonZeroU16, time::Duration};

use anyhow::{Context, Result};
use clap::Parser;
use presence::Presence;
use tokio::{
    sync::watch,
    time::{sleep, timeout},
};

const RETRY: Duration = Duration::from_secs(5);
const STALE: Duration = Duration::from_secs(10);

#[derive(Parser)]
#[command(version, about)]
struct Options {
    /// Local Star Citizen telemetry port
    #[arg(long, default_value = "2942")]
    port: NonZeroU16,

    /// Omit location from the activity
    #[arg(long)]
    hide_location: bool,
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let options = Options::parse();
    let (tx, rx) = watch::channel(None);
    let monitor = async move {
        tokio::select! {
            _ = follow_game(options.port.get(), options.hide_location, &tx) => Ok(()),
            result = tokio::signal::ctrl_c() => result,
        }
    };
    let (result, ()) = tokio::join!(monitor, preview(rx));
    result?;
    Ok(())
}

async fn follow_game(port: u16, hide_location: bool, tx: &watch::Sender<Option<Presence>>) {
    let mut previous_error = String::new();
    eprintln!("Waiting for Star Citizen on 127.0.0.1:{port}...");
    loop {
        let result = read_stream(port, hide_location, tx, &mut previous_error).await;
        if tx.borrow().is_some() {
            tx.send_replace(None);
        }
        if let Err(error) = result {
            let message = format!("{error:#}");
            if message != previous_error {
                eprintln!("Telemetry unavailable ({message}). Retrying every 5 seconds.");
                previous_error = message;
            }
        }
        sleep(RETRY).await;
    }
}

async fn read_stream(
    port: u16,
    hide_location: bool,
    tx: &watch::Sender<Option<Presence>>,
    previous_error: &mut String,
) -> Result<()> {
    let mut stream = timeout(STALE, telemetry::subscribe(port))
        .await
        .context("subscription timed out")??;
    let mut first = true;
    loop {
        let frame = timeout(STALE, stream.message())
            .await
            .context("no telemetry for 10 seconds")??
            .context("stream ended")?;
        if first {
            previous_error.clear();
            eprintln!("Receiving Star Citizen telemetry.");
            first = false;
        }
        let next = Presence::from_frame(&frame, hide_location);
        if next != *tx.borrow() {
            tx.send_replace(next);
        }
    }
}

async fn preview(mut rx: watch::Receiver<Option<Presence>>) {
    while rx.changed().await.is_ok() {
        match &*rx.borrow_and_update() {
            Some(presence) => {
                println!("{}", presence.details);
                if let Some(state) = &presence.state {
                    println!("  {state}");
                }
            }
            None => println!("Activity cleared."),
        }
    }
}
