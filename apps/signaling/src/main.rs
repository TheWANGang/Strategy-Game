//! Signaling server binary.

use std::env;
use std::net::SocketAddr;
use std::time::Duration;

use axum::Router;
use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::get;
use metrics::counter;
use metrics::gauge;
use metrics_exporter_prometheus::{PrometheusBuilder, PrometheusHandle};
use tokio::net::TcpListener;
use tracing_subscriber::EnvFilter;

use signaling::{ServerConfig, serve};

/// Bind and serve until the process ends.
///
/// The default WebSocket address is `127.0.0.1:9000`; pass `--bind` to override
/// it. Metrics are served at `/metrics` on `127.0.0.1:9001` by default; pass
/// `--metrics-bind` to override that address.
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    init_tracing()?;
    let (bind, metrics_bind) = bind_addrs()?;
    let listener = TcpListener::bind(&bind).await?;
    let metrics_listener = TcpListener::bind(metrics_bind).await?;
    let metrics_handle = PrometheusBuilder::new().install_recorder()?;
    gauge!("signaling_active_peers").set(0.0);
    gauge!("signaling_active_websocket_connections").set(0.0);
    let upkeep_handle = metrics_handle.clone();
    tokio::spawn(async move {
        let mut ticker = tokio::time::interval(Duration::from_mins(1));
        loop {
            ticker.tick().await;
            upkeep_handle.run_upkeep();
        }
    });
    let metrics_app = metrics_router(metrics_handle);
    tracing::info!(
        websocket_bind = %listener.local_addr()?,
        metrics_bind = %metrics_bind,
        "signaling server listening"
    );
    tokio::select! {
        result = serve(listener, ServerConfig::default()) => result?,
        result = axum::serve(metrics_listener, metrics_app) => result?,
    }
    Ok(())
}

fn metrics_router(handle: PrometheusHandle) -> Router {
    Router::new()
        .route("/healthz", get(health_check))
        .route("/metrics", get(metrics_scrape))
        .with_state(handle)
}

async fn health_check() -> StatusCode {
    StatusCode::OK
}

async fn metrics_scrape(State(handle): State<PrometheusHandle>) -> String {
    counter!("signaling_metrics_scrapes_total").increment(1);
    tracing::info!("Prometheus metrics scraped");
    handle.render()
}

/// Parse `--bind` and `--metrics-bind`.
fn bind_addrs() -> Result<(String, SocketAddr), Box<dyn std::error::Error + Send + Sync>> {
    let mut args = std::env::args().skip(1);
    let mut bind = String::from("127.0.0.1:9000");
    let mut metrics_bind = SocketAddr::from(([127, 0, 0, 1], 9001));
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--bind" => {
                bind = args.next().ok_or("--bind requires an address")?;
            }
            "--metrics-bind" => {
                metrics_bind = args
                    .next()
                    .ok_or("--metrics-bind requires an address")?
                    .parse()?;
            }
            other => return Err(format!("unknown argument `{other}`").into()),
        }
    }
    Ok((bind, metrics_bind))
}

#[derive(Debug, PartialEq, Eq)]
enum LogFormat {
    Text,
    Json,
}

fn parse_log_format(value: Option<&str>) -> Result<LogFormat, std::io::Error> {
    match value.unwrap_or("text") {
        "text" => Ok(LogFormat::Text),
        "json" => Ok(LogFormat::Json),
        _ => Err(std::io::Error::new(
            std::io::ErrorKind::InvalidInput,
            "LOG_FORMAT must be either `text` or `json`",
        )),
    }
}

fn init_tracing() -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
    let format_value = match env::var("LOG_FORMAT") {
        Ok(value) => Some(value),
        Err(env::VarError::NotPresent) => None,
        Err(error) => return Err(error.into()),
    };
    let log_format = parse_log_format(format_value.as_deref())?;
    let filter = match env::var("RUST_LOG") {
        Ok(value) => EnvFilter::try_new(value)?,
        Err(env::VarError::NotPresent) => EnvFilter::new("info"),
        Err(error) => return Err(error.into()),
    };

    match log_format {
        LogFormat::Text => tracing_subscriber::fmt()
            .with_env_filter(filter)
            .try_init()?,
        LogFormat::Json => tracing_subscriber::fmt()
            .with_env_filter(filter)
            .json()
            .try_init()?,
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::{LogFormat, metrics_router, parse_log_format};
    use axum::body::Body;
    use axum::http::{Request, StatusCode};
    use metrics_exporter_prometheus::PrometheusBuilder;
    use tower::ServiceExt;

    #[tokio::test]
    async fn health_route_returns_success() {
        let handle = PrometheusBuilder::new()
            .install_recorder()
            .expect("install recorder");
        let request = Request::builder()
            .uri("/healthz")
            .body(Body::empty())
            .expect("build request");

        let response = metrics_router(handle)
            .oneshot(request)
            .await
            .expect("health response");

        assert_eq!(response.status(), StatusCode::OK);
    }

    #[test]
    fn log_format_defaults_to_text() {
        assert_eq!(
            parse_log_format(None).expect("default format is valid"),
            LogFormat::Text
        );
    }

    #[test]
    fn log_format_accepts_text_and_json() {
        assert_eq!(
            parse_log_format(Some("text")).expect("text format is valid"),
            LogFormat::Text
        );
        assert_eq!(
            parse_log_format(Some("json")).expect("JSON format is valid"),
            LogFormat::Json
        );
    }

    #[test]
    fn log_format_rejects_unknown_values() {
        assert!(parse_log_format(Some("pretty")).is_err());
    }
}
