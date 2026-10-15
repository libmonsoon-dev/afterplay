use afterplay::app::App;
use afterplay::discovery;
use afterplay::http;

use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    let server_cfg = http::Config::new(http::DEFAULT_PORT);
    let discovery_cfg = discovery::Config::new(server_cfg.port, discovery::DEFAULT_PORT);
    let server = http::Server::new(server_cfg).await?;
    let discovery = discovery::Service::new(discovery_cfg).await?;

    let app = App::new(discovery, server);
    let cancel = CancellationToken::new();

    let mut interrupt = signal(SignalKind::interrupt())?;
    let mut hangup = signal(SignalKind::hangup())?;
    let mut terminate = signal(SignalKind::terminate())?;

    tokio::spawn({
        let cancel = cancel.clone();
        async move {
            let signal = tokio::select! {
                _ = interrupt.recv() => "SIGINT",
                _ = hangup.recv() => "SIGHUP",
                _ = terminate.recv() => "SIGTERM",
            };
            tracing::info!(signal, "shutdown signal received");
            cancel.cancel();
        }
    });

    app.start(&cancel).await;
    Ok(())
}
