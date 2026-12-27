use std::net::{Ipv4Addr, SocketAddr};
use std::sync::Arc;

use axum::http::{HeaderValue, StatusCode, header};
use leptos::config::LeptosOptions;
use leptos::prelude::{provide_context, use_context};
use leptos_axum::{
    LeptosRoutes, ResponseOptions, file_and_error_handler_with_context, generate_route_list,
};
use leptos_router::components::provide_server_redirect;
use tokio::net::TcpListener;
use tokio::sync::{RwLock, watch};
use tokio_util::sync::CancellationToken;
use utoipa::OpenApi;
use utoipa_axum::router::OpenApiRouter;
use utoipa_swagger_ui::SwaggerUi;

use crate::backup;
use crate::contract::server::ServerTrait;
use crate::database::sqlite::Sqlite;
use crate::dto::DiscoveredPeer;
use crate::sync::SyncController;
use crate::web::app::{App, shell};

use super::Config;
use super::api;
use super::apidoc::ApiDoc;
use super::state::AppState;

pub struct Server {
    listener: TcpListener,
    leptos_options: LeptosOptions,
    db: Arc<Sqlite>,
    sync: Arc<RwLock<SyncController>>,
    backup: Option<backup::Config>,
}

impl Server {
    pub async fn new(
        cfg: Config,
        leptos_options: LeptosOptions,
        db: Arc<Sqlite>,
        sync: Arc<RwLock<SyncController>>,
        backup: Option<backup::Config>,
    ) -> anyhow::Result<Self> {
        let listener =
            TcpListener::bind(SocketAddr::from((Ipv4Addr::UNSPECIFIED, cfg.port))).await?;
        Ok(Self {
            listener,
            leptos_options,
            db,
            sync,
            backup,
        })
    }

    pub fn local_addr(&self) -> std::io::Result<SocketAddr> {
        self.listener.local_addr()
    }
}

/// `leptos_router::generate_route_list` sets a process-global
/// `SuppressResourceLoad` flag while it renders the route tree. If a concurrent
/// SSR request creates a `Resource` during that window, its load is suppressed
/// forever and the response stream never finishes. Serialize route generation
/// against in-flight requests so that cannot happen.
static SSR_ROUTES_LOCK: tokio::sync::RwLock<()> = tokio::sync::RwLock::const_new(());

/// Context provided to both Leptos SSR handlers and the static-file fallback.
fn provide_app_context(state: AppState) -> impl Fn() + Clone + Send + Sync + 'static {
    move || {
        provide_context(state.clone());
        // leptos_axum's default redirect emits 302 only for `Accept: text/html`,
        // and otherwise relies on a client-side redirect header. Override it so
        // every <Redirect> emits a real 303 + Location before headers are sent.
        provide_server_redirect(|path| {
            if let Some(res) = use_context::<ResponseOptions>() {
                res.set_status(StatusCode::SEE_OTHER);
                if let Ok(location) = HeaderValue::from_str(path) {
                    res.insert_header(header::LOCATION, location);
                }
            }
        });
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
            sync,
            backup,
        } = self;

        let routes = {
            let _guard = SSR_ROUTES_LOCK.write().await;
            generate_route_list(App)
        };
        let app_state = AppState {
            leptos_options,
            db,
            peers,
            sync,
            backup,
            cancel: cancel.clone(),
        };

        let (router, api) = OpenApiRouter::with_openapi(ApiDoc::openapi())
            .nest("/api", api::router())
            .fallback(file_and_error_handler_with_context::<AppState, _>(
                provide_app_context(app_state.clone()),
                shell,
            ))
            .split_for_parts();

        let router = router
            .leptos_routes_with_context(
                &app_state,
                routes,
                provide_app_context(app_state.clone()),
                {
                    let app_state = app_state.clone();
                    move || shell(app_state.leptos_options.clone())
                },
            )
            .with_state(app_state)
            .merge(SwaggerUi::new("/swagger-ui").url("/apidoc/openapi.json", api));

        // Hold a read guard for the lifetime of each request so
        // `generate_route_list` cannot suppress resources mid-render.
        let router = router.layer(axum::middleware::from_fn(
            |req: axum::extract::Request, next: axum::middleware::Next| async move {
                let _guard = SSR_ROUTES_LOCK.read().await;
                next.run(req).await
            },
        ));

        tracing::info!(%addr, "http server listening");
        axum::serve(
            listener,
            router.into_make_service_with_connect_info::<SocketAddr>(),
        )
        .with_graceful_shutdown({
            let cancel = cancel.clone();
            async move { cancel.cancelled().await }
        })
        .await?;
        Ok(())
    }
}
