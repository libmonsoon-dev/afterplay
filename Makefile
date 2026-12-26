SHELL=/bin/bash -o pipefail

# cr-sqlite v0.16.3 is pinned to this nightly (see vendor/cr-sqlite/core/rs/bundle_static/rust-toolchain.toml)
CRSQLITE_TOOLCHAIN ?= nightly-2023-10-05
CRSQLITE_SRC := vendor/cr-sqlite
CRSQLITE_CORE := $(CRSQLITE_SRC)/core
# The C half of the extension; ext.h declares sqlite3_crsqlite_init.
CRSQLITE_C_SRCS := crsqlite.c changes-vtab.c ext-data.c core_init.c
CRSQLITE_TARGET ?= $(shell rustc -vV | sed -n 's/^host: //p')
export LIBSQLITE3_FLAGS := SQLITE_EXTRA_INIT=core_init

ifeq ($(findstring windows,$(CRSQLITE_TARGET)),windows)
CRSQLITE_CC ?= x86_64-w64-mingw32-gcc
CRSQLITE_AR ?= x86_64-w64-mingw32-ar
else
CRSQLITE_CC ?= cc
CRSQLITE_AR ?= ar
endif

# Archive `build.rs` links into the binary.
CRSQLITE_OUT := target/crsqlite/$(CRSQLITE_TARGET)
CRSQLITE_OUT_ABS := $(abspath $(CRSQLITE_OUT))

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

pre-commit: fmt lint test

crsqlite-src:
	git submodule update --init --recursive

# Builds target/crsqlite/<target>/libcrsqlite.a, which `build.rs` links into the binary.
# Run once, and again whenever the vendored cr-sqlite sources change.
#
# The Rust half is built in a scratch copy outside this repository: the pinned
# cargo (1.75) cannot parse this crate's `edition = "2024"` manifest, which it
# would find while walking up from inside `vendor/`.
#
# The scratch copy also lets us drop cr-sqlite's `eh_personality` definition,
# which would otherwise collide with the one std provides.
crsqlite: crsqlite-src
	@set -eu; \
	build=$$(mktemp -d); \
	trap 'rm -rf "$$build"' EXIT; \
	cp -a $(CRSQLITE_CORE) "$$build/core"; \
	perl -0pi -e 's/#\[cfg\(not\(target_family = "wasm"\)\)\]\n#\[lang = "eh_personality"\]\nextern "C" fn eh_personality\(\) \{\}\n\n//' \
		"$$build/core/rs/bundle/src/lib.rs"; \
	CRSQLITE_COMMIT_SHA=$$(git -C $(abspath $(CRSQLITE_SRC)) rev-parse HEAD) \
		CARGO_TARGET_DIR="$$build/rust" \
		rustup run $(CRSQLITE_TOOLCHAIN) cargo build --release --locked \
			--manifest-path "$$build/core/rs/bundle_static/Cargo.toml" \
			--features static,omit_load_extension --target $(CRSQLITE_TARGET); \
	mkdir -p "$$build/obj" "$$build/extract" $(CRSQLITE_OUT_ABS); \
	for src in $(CRSQLITE_C_SRCS); do \
		$(CRSQLITE_CC) -std=c99 -fPIC -c -O2 -g \
			-include sqlite3.h \
			-I"$$build/core/src" -I"$$build/core/src/sqlite" \
			"$$build/core/src/$$src" -o "$$build/obj/$${src%.c}.o"; \
	done; \
	cd "$$build/extract"; \
	$(CRSQLITE_AR) -x "$$build/rust/$(CRSQLITE_TARGET)/release/libcrsql_bundle_static.a"; \
	rm -f $(CRSQLITE_OUT_ABS)/libcrsqlite.a; \
	$(CRSQLITE_AR) -rcs $(CRSQLITE_OUT_ABS)/libcrsqlite.a *.o "$$build/obj"/*.o
	@echo "built $(CRSQLITE_OUT)/libcrsqlite.a"
