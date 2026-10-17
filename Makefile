SHELL=/bin/bash -o pipefail

dev:
	cargo watch \
		--exec "check --no-default-features --features=hydrate" \
		--exec "check" \
		--clear

dev-server:
	cargo leptos watch

build:
	cargo leptos build

lint:
	cargo clippy -- -D warnings

fmt:
	cargo fmt -- --check
	leptosfmt --check ./**/*.rs

migration:
	diesel migration generate $(MIGRATION_NAME)

test:
	cargo test
