//! QuiteRecover recovery engine.
//!
//! Runs on the user's own computer, started by the desktop app. It finds
//! drives, scans them for deleted files and copies found files back. It only
//! ever reads the scanned drive.
//!
//! Environment (set by the desktop app):
//!   QR_ENGINE_TOKEN        secret every request must send as `x-engine-token`
//!   QR_ENGINE_PORT         port on 127.0.0.1 (default 0 = any free port)
//!   QR_ENGINE_WATCH_STDIN  "1": quit when stdin closes, i.e. when the app quits or crashes
//!
//! On start it prints one line to stdout: `QR_ENGINE_READY {"port":12345}`.

// `as_chunks` reads worse than `chunks_exact` for the byte parsing done here.
#![allow(clippy::chunks_exact_to_as_chunks)]

mod api;
mod carve;
mod device;
mod drives;
#[cfg(target_os = "macos")]
mod dsstore;
mod error;
mod fsx;
mod model;
mod ranges;
mod recover;
mod scan;
mod thumb;
mod trash;
mod util;

use std::io::Write;

use tokio::io::AsyncReadExt;
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_writer(std::io::stderr)
        .with_env_filter(
            EnvFilter::try_from_default_env().unwrap_or_else(|_| "quiterecover_engine=info".into()),
        )
        .init();

    let token = match std::env::var("QR_ENGINE_TOKEN") {
        Ok(t) if t.len() >= 16 => t,
        _ => {
            let t = uuid::Uuid::new_v4().simple().to_string();
            tracing::warn!("QR_ENGINE_TOKEN not set, using a generated one for development: {t}");
            t
        }
    };
    let port: u16 = std::env::var("QR_ENGINE_PORT")
        .ok()
        .and_then(|p| p.parse().ok())
        .unwrap_or(0);

    let listener = TcpListener::bind(("127.0.0.1", port)).await?;
    let port = listener.local_addr()?.port();
    {
        let mut out = std::io::stdout().lock();
        writeln!(
            out,
            "QR_ENGINE_READY {}",
            serde_json::json!({ "port": port })
        )?;
        out.flush()?;
    }
    tracing::info!("engine listening on http://127.0.0.1:{port}");

    let app = api::router(api::AppState::new(token));
    axum::serve(listener, app)
        .with_graceful_shutdown(shutdown())
        .await?;
    Ok(())
}

async fn shutdown() {
    let watch_stdin = std::env::var("QR_ENGINE_WATCH_STDIN").is_ok_and(|v| v == "1");
    let stdin_closed = async {
        if watch_stdin {
            let mut stdin = tokio::io::stdin();
            let mut buf = [0u8; 64];
            while let Ok(n) = stdin.read(&mut buf).await {
                if n == 0 {
                    break;
                }
            }
        } else {
            std::future::pending::<()>().await;
        }
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {},
        _ = stdin_closed => {},
    }
    tracing::info!("engine shutting down");
}
