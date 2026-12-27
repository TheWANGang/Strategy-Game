//! Runs the signaling server.

use std::error::Error;
use std::net::SocketAddr;
use std::time::Duration;

use axum::Router;
use axum::routing::get;
use clap::{Parser, ValueEnum};
use metrics_exporter_prometheus::{PrometheusBuilder, PrometheusHandle};
use signaling_server::{Config, Memory, router};
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

/// The signaling server: lists peers in rooms, and passes messages between them.
#[derive(Debug, Parser)]
struct Args {
    /// The host name that clients connect to, with the port if that is not the default.
    /// Clients prove who they are to this name.
    #[arg(long, env = "SIGNALING_HOST")]
    host: String,
    /// Address that clients connect to.
    #[arg(long, default_value = "127.0.0.1:9000")]
    bind: SocketAddr,
    /// Address for `/metrics` and `/healthz`.
    #[arg(long, default_value = "127.0.0.1:9001")]
    metrics_bind: SocketAddr,
    /// How to write the log. `RUST_LOG` says what to write.
    #[arg(long, env, value_enum, default_value_t)]
    log_format: LogFormat,
}

#[derive(Debug, Clone, Copy, Default, ValueEnum)]
enum LogFormat {
    #[default]
    Text,
    Json,
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let args = Args::parse();
    init_log(args.log_format)?;

    let sockets = TcpListener::bind(args.bind).await?;
    let metrics = TcpListener::bind(args.metrics_bind).await?;
    let recorder = PrometheusBuilder::new().install_recorder()?;
    tokio::spawn(maintain(recorder.clone()));
    tracing::info!(
        host = args.host,
        bind = %sockets.local_addr()?,
        metrics_bind = %metrics.local_addr()?,
        "listening"
    );

    tokio::select! {
        result = axum::serve(sockets, router(Config::new(args.host), Memory::default())) => result?,
        result = axum::serve(metrics, metrics_router(recorder)) => result?,
        result = shutdown() => {
            result?;
            tracing::info!("stopping");
        }
    }
    Ok(())
}

fn init_log(format: LogFormat) -> Result<(), Box<dyn Error>> {
    let filter = match std::env::var("RUST_LOG") {
        Ok(filter) => EnvFilter::try_new(filter)?,
        Err(_) => EnvFilter::new("info"),
    };
    let log = tracing_subscriber::fmt().with_env_filter(filter);
    match format {
        LogFormat::Text => log.init(),
        LogFormat::Json => log.json().init(),
    }
    Ok(())
}

fn metrics_router(recorder: PrometheusHandle) -> Router {
    Router::new()
        .route("/healthz", get(async || "ok"))
        .route("/metrics", get(async move || recorder.render()))
}

/// The recorder needs this now and then to stay small.
async fn maintain(recorder: PrometheusHandle) {
    let mut interval = tokio::time::interval(Duration::from_mins(1));
    loop {
        interval.tick().await;
        recorder.run_upkeep();
    }
}

/// Wait until somebody asks the server to stop. In a container it is process 1, which
/// signals do not stop by themselves.
async fn shutdown() -> std::io::Result<()> {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};

        let mut terminate = signal(SignalKind::terminate())?;
        tokio::select! {
            result = tokio::signal::ctrl_c() => result,
            _ = terminate.recv() => Ok(()),
        }
    }
    #[cfg(not(unix))]
    tokio::signal::ctrl_c().await
}

#[cfg(test)]
mod tests {
    use clap::CommandFactory;

    use super::*;

    #[test]
    fn the_arguments_make_sense() {
        Args::command().debug_assert();
    }
}
