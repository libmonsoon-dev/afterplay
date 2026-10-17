use std::net::{Ipv4Addr, SocketAddr};

use leptos::prelude::*;
use leptos_axum::{LeptosRoutes, file_and_error_handler_with_context, generate_route_list};
use tokio::net::TcpListener;
use tokio::sync::watch;
use tokio_util::sync::CancellationToken;
use utoipa::OpenApi;
use utoipa_axum::router::OpenApiRouter;
use utoipa_swagger_ui::SwaggerUi;

use crate::contract::server::ServerTrait;
use crate::database::sqlite::Sqlite;
use crate::dto::DiscoveredPeer;
use crate::web::app::{App, shell};

use super::Config;
use super::api;
use super::apidoc::ApiDoc;
use super::state::AppState;

pub struct Server {
    listener: TcpListener,
    leptos_options: LeptosOptions,
    db: std::sync::Arc<Sqlite>,
}

impl Server {
    pub async fn new(
        cfg: Config,
        leptos_options: LeptosOptions,
        db: std::sync::Arc<Sqlite>,
    ) -> anyhow::Result<Self> {
        let listener =
            TcpListener::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, cfg.port))).await?;
        Ok(Self {
            listener,
            leptos_options,
            db,
        })
    }

    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.listener.local_addr()
    }
}

impl ServerTrait for Server {
    async fn run(
        self,
        cancel: &CancellationToken,
        peers: watch::Receiver<Vec<DiscoveredPeer>>,
    ) -> anyhow::Result<()> {
        let addr = self.listener.local_addr()?;
        let Self {
            listener,
            leptos_options,
            db,
        } = self;

        let routes = generate_route_list(App);
        let app_state = AppState {
            leptos_options,
            db,
            peers,
        };

        let (router, api) = OpenApiRouter::with_openapi(ApiDoc::openapi())
            .nest("/api", api::router())
            .fallback(file_and_error_handler_with_context::<AppState, _>(
                {
                    let app_state = app_state.clone();
                    move || provide_context(app_state.clone())
                },
                shell,
            ))
            .split_for_parts();

        let router = router
            .leptos_routes_with_context(
                &app_state,
                routes,
                {
                    let app_state = app_state.clone();
                    move || provide_context(app_state.clone())
                },
                {
                    let app_state = app_state.clone();
                    move || shell(app_state.leptos_options.clone())
                },
            )
            .with_state(app_state)
            .merge(SwaggerUi::new("/swagger-ui").url("/apidoc/openapi.json", api));

        tracing::info!(%addr, "http server listening");
        axum::serve(listener, router)
            .with_graceful_shutdown({
                let cancel = cancel.clone();
                async move { cancel.cancelled().await }
            })
            .await?;
        Ok(())
    }
}
