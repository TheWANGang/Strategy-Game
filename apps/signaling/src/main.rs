//! Signaling server binary.

use tokio::net::TcpListener;

use signaling::{ServerConfig, serve};

/// Bind and serve until the process ends.
///
/// The default address is `127.0.0.1:9000`. Pass `--bind` to override it.
#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let bind = bind_addr()?;
    let listener = TcpListener::bind(&bind).await?;
    eprintln!("signaling listening on ws://{bind}");
    serve(listener, ServerConfig::default()).await?;
    Ok(())
}

/// Parse `--bind`, defaulting to `127.0.0.1:9000`.
fn bind_addr() -> Result<String, Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let mut bind = String::from("127.0.0.1:9000");
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--bind" => {
                bind = args.next().ok_or("--bind requires an address")?;
            }
            other => return Err(format!("unknown argument `{other}`").into()),
        }
    }
    Ok(bind)
}
