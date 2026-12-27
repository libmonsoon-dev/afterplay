use leptos::prelude::*;
use leptos_meta::{MetaTags, Stylesheet, Title, provide_meta_context};
use leptos_router::{
    SsrMode, StaticSegment,
    components::{A, Route, Router, Routes},
};

use crate::web::page::{
    BackupsPage, HomePage, LoginPage, NotFound, SettingsPage, SubscriptionsPage, SyncPage,
};

pub fn shell(options: LeptosOptions) -> impl IntoView {
    view! {
        <!DOCTYPE html>
        <html lang="en">
            <head>
                <meta charset="utf-8" />
                <meta name="viewport" content="width=device-width, initial-scale=1" />
                <AutoReload options=options.clone() />
                <HydrationScripts options />
                <MetaTags />
            </head>
            <body>
                <App />
            </body>
        </html>
    }
}

#[component]
pub fn App() -> impl IntoView {
    provide_meta_context();

    view! {
        <Stylesheet id="leptos" href="/pkg/afterplay.css" />
        <Title text="Afterplay" />
        <Router>
            <div class="layout">
                <aside class="sidebar">
                    <div class="brand">"Afterplay"</div>
                    <nav>
                        <A href="/" exact=true attr:class="sidebar-link">
                            "Home"
                        </A>
                        <A href="/sync" attr:class="sidebar-link">
                            "Sync"
                        </A>
                        <A href="/backups" attr:class="sidebar-link">
                            "Backups"
                        </A>
                        <A href="/subscriptions" attr:class="sidebar-link">
                            "Subscriptions"
                        </A>
                        <A href="/settings" attr:class="sidebar-link">
                            "Settings"
                        </A>
                        <a
                            href="/swagger-ui"
                            target="_blank"
                            rel="noopener noreferrer"
                            class="sidebar-link"
                        >
                            "Swagger UI"
                        </a>
                    </nav>
                </aside>
                <main class="main-content">
                    <Routes fallback=NotFound>
                        // Async SSR awaits the sign-in resource before sending headers,
                        // so <Redirect> can set a real HTTP status instead of a streamed
                        // client-side redirect.
                        <Route path=StaticSegment("") view=HomePage ssr=SsrMode::Async />
                        <Route path=StaticSegment("login") view=LoginPage />
                        <Route path=StaticSegment("sync") view=SyncPage />
                        <Route path=StaticSegment("backups") view=BackupsPage />
                        <Route path=StaticSegment("settings") view=SettingsPage />
                        <Route path=StaticSegment("subscriptions") view=SubscriptionsPage />
                    </Routes>
                </main>
            </div>
        </Router>
    }
}
