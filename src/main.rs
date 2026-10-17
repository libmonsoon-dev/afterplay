#[cfg(feature = "ssr")]
#[tokio::main]
async fn main() -> anyhow::Result<()> {
    use afterplay::{app::App, db, discovery, http};

    tracing_subscriber::fmt::init();

    let db_path = db::database_path();
    tracing::info!(path = %db_path.display(), "using database");
    let pool = db::connect(&db_path).await?;
    db::run_migrations(&db_path).await?;

    let server_cfg = http::Config::new(http::DEFAULT_PORT);
    let discovery_cfg = discovery::Config::new(server_cfg.port, discovery::DEFAULT_PORT);
    let leptos_options = leptos::config::get_configuration(None)
        .expect("leptos configuration")
        .leptos_options;
    let server = http::Server::new(server_cfg, leptos_options, pool).await?;
    let discovery = discovery::Service::new(discovery_cfg).await?;

    let app = App::new(discovery, server);
    let cancel = tokio_util::sync::CancellationToken::new();

    let mut interrupt = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::interrupt())?;
    let mut hangup = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::hangup())?;
    let mut terminate = tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())?;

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
