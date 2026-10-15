use afterplay::app::App;
use afterplay::discovery;

use tokio::signal::unix::{SignalKind, signal};
use tokio_util::sync::CancellationToken;

const SERVICE_PORT: u16 = 4000;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    tracing_subscriber::fmt::init();

    let config = discovery::Config::new(SERVICE_PORT, discovery::DEFAULT_PORT);
    let discovery = discovery::Service::new(config).await?;

    let app = App::new(discovery);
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
