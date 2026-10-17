# AGENTS.md

Single-crate Rust 2024 app: **afterplay** = Leptos 0.8 web UI + axum REST API + SQLite (diesel-async) + UDP peer discovery. No README, no CI; the `Makefile` is the source of truth for commands.

## Git

- **Never commit or create/switch branches unless the prompt explicitly asks for it.** Leave changes staged or unstaged in the working tree.

## Commands (verified)

```sh
make lint        # cargo clippy -- -D warnings  (warnings fail the build)
make fmt         # cargo fmt --check + leptosfmt --check
make test        # cargo test
make build       # cargo leptos build  (outputs to target/site)
make dev-server  # cargo leptos watch  (http 127.0.0.1:8888, reload 8889)
make dev         # cargo-watch: checks BOTH feature combos on change
make migration MIGRATION_NAME=add_foo
```

Required external tools (all in `~/.cargo/bin`): `cargo-leptos`, `leptosfmt`, `cargo-watch`, `diesel`. The `wasm32-unknown-unknown` target must be installed for the hydrate build.

### The one big gotcha: two feature halves

- `ssr` (default): everything server-side; `cargo check/clippy/test` only see this half.
- `hydrate`: the WASM client entrypoint (`src/web/mod.rs::hydrate`), compiled with `--no-default-features --features=hydrate`.

Plain `cargo check` never compiles the hydrate half, so it can pass while the WASM side is broken. Verify both:

```sh
cargo check                                          # ssr
cargo check --no-default-features --features=hydrate # wasm client
```

### fmt gotcha

`make fmt` runs `leptosfmt --check ./**/*.rs`, but bash globstar is off, so the shell expands it to `./*/*.rs` and only `src/*.rs` (5 files) get checked. For full coverage use:

```sh
leptosfmt --check $(find src tests -name '*.rs')
```

The whole tree is currently leptosfmt-clean; keep it that way.

## Tests

- Fast and self-contained — no external services, no Docker. `cargo test` runs 2 unit tests (`src/app.rs`, mock-based) plus 4 integration tests in `tests/api/` in ~0.01s.
- Integration tests boot a real axum server on port 0 with a temp SQLite DB per test and run embedded migrations (`tests/api/common.rs::TestApp`). No fixture setup needed.
- Test target name is `api` (from `tests/api/main.rs`):
  - single test: `cargo test --test api health` or `cargo test serves_health`
  - remember tests only exercise the `ssr` half.
- When testing (especially manual/curl smoke tests), **assume the dev server is already running** on `127.0.0.1:8888` — do not start or restart it yourself; just hit it.

## Database / migrations

- Migrations in `migrations/` are **embedded at startup** (`src/database/sqlite/mod.rs::embed_migrations!`, `build.rs` reruns on `migrations/` changes). There is no separate migrate step and no `diesel.toml` / `src/schema.rs` codegen — `diesel` CLI is used only to scaffold migration dirs.
- `migrations/` is currently empty (only `.gitkeep`); the runtime works fine with zero migrations.
- DB path: always `dirs::data_dir()/afterplay/afterplay.sqlite` (`sqlite::Config::new()`; no env override). Tests use an in-memory DB and never touch this file.

## Run the server without cargo-leptos (verified)

The compiled binary needs Leptos config via env vars (this is how `cargo leptos` passes them):

```sh
LEPTOS_OUTPUT_NAME=afterplay LEPTOS_SITE_ROOT=target/site LEPTOS_SITE_PKG_DIR=pkg \
LEPTOS_SITE_ADDR=127.0.0.1:8888 LEPTOS_RELOAD_PORT=8889 LEPTOS_ENV=DEV \
./target/debug/afterplay
```

Requires a prior `make build` (or `cargo leptos build`) so `target/site/pkg` exists, otherwise static assets 404. Endpoints: `/api/v1/health`, `/api/v1/peer`, `/` (SSR UI), `/swagger-ui/`, `/apidoc/openapi.json`. HTTP port 8888, UDP discovery port 45678.

## Architecture notes

- `src/lib.rs` gates modules by feature: only `dto` and `web` compile under `hydrate`; `app`, `contract`, `database`, `discovery`, `http` are `ssr`-only.
- `src/main.rs` (ssr) wires `App::new(discovery, http_server)`; `src/app.rs` spawns discovery broadcast/listen, a peer registry, and the HTTP server as tasks, all shut down via a `CancellationToken` (5s join timeout) on SIGINT/SIGHUP/SIGTERM.
- `src/contract/` holds the `ServerTrait` / `DiscoveryService` traits — they exist so tests can inject mocks; new long-running components should follow this pattern.
- `src/http/server.rs` composes the axum router: OpenAPI routes nested at `/api`, Swagger UI merged at `/swagger-ui`, Leptos SSR + static files as fallback. New REST handlers go in `src/http/api/v1/` with a `#[utoipa::path]` annotation so they appear in the generated spec.
- REST handlers currently do not query the DB (pool is wired into `AppState` but unused); when adding queries, note there is no diesel schema module — decide on `diesel::dsl` vs raw SQL explicitly.
- Frontend style: Sass at `src/web/style/main.sass`, static assets in `public/` (configured via `[package.metadata.leptos]` in `Cargo.toml`).
