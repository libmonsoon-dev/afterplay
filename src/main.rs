#[cfg(feature = "ssr")]
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    use std::sync::Arc;

    use tokio::signal::unix::{SignalKind, signal};
    use tokio::sync::RwLock;

    use afterplay::sync::{SyncController, SyncIdentity};
    use afterplay::{app::App, backup, database::sqlite, discovery, http};

    tracing_subscriber::fmt::init();

    let sqlite_config = sqlite::Config::new()?;
    let backup_cfg = sqlite_config.file_path().map(backup::Config::new);
    let sqlite = sqlite::Sqlite::new(sqlite_config).await?;
    let sqlite = Arc::new(sqlite);

    let server_cfg = http::Config::new(http::DEFAULT_PORT);
    let discovery_cfg = discovery::Config::new(server_cfg.port, discovery::DEFAULT_PORT);
    let discovery = discovery::Service::new(discovery_cfg).await?;

    let sync = Arc::new(RwLock::new(SyncController::new(SyncIdentity {
        peer_id: discovery.id(),
        site_id: sqlite.site_id().await?,
    })));
    let leptos_options = leptos::config::get_configuration(None)
        .expect("leptos configuration")
        .leptos_options;
    let server = http::Server::new(
        server_cfg,
        leptos_options,
        Arc::clone(&sqlite),
        Arc::clone(&sync),
        backup_cfg.clone(),
    )
    .await?;

    let app = App::new(discovery, server, Arc::clone(&sqlite), sync, backup_cfg);
    let cancel = tokio_util::sync::CancellationToken::new();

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

#[cfg(not(feature = "ssr"))]
pub fn main() {
    // no client-side main function; see web.rs for the hydration entry point
}
