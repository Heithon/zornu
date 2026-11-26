set windows-shell := ["cmd.exe", "/D", "/C"]

default:
    @just --list

setup:
    pnpm --dir ui install --frozen-lockfile

gen-types:
    cargo run --locked -q -p zornu-types --example export_contracts

check:
    cargo fmt --all -- --check
    cargo check --locked --workspace --all-targets
    cargo clippy --locked --workspace --all-targets -- -D warnings
    cargo run --locked -q -p zornu-types --example export_contracts -- --check
    pnpm --dir ui check

test: _node-tests
    cargo test --locked --workspace --all-targets

_node-tests:
    node --test scripts/generated-guard.test.mjs scripts/credential-form.test.mjs scripts/phase3-probes.test.mjs

test-redteam: _node-tests
    cargo test --locked -p zornu-core --test asset_store store_rejects_
    cargo test --locked -p zornu-core --test checkout
    cargo test --locked -p zornu-core --test project_index
    cargo test --locked -p zornu-core --test project_index three_project_wal_torture -- --ignored --exact --nocapture
    cargo test --locked -p zornu-core --lib
    cargo test --locked -p zornu-worker --lib --test isolation --test connector_output
    cargo test --locked -p zornu-server --lib

bench-search:
    cargo test --locked --release -p zornu-core --test asset_index mixed_search_10000 -- --ignored --exact --nocapture

dev:
    pnpm --dir ui dev

build-ui:
    pnpm --dir ui build

serve: build-ui
    cargo run --locked -p zornu-cli --features embed-ui -- serve

build-single: build-ui
    cargo build --locked -p zornu-cli --features embed-ui --release

release: check test build-single
    node --test scripts/single-binary.test.mjs scripts/phase2.test.mjs scripts/phase3.test.mjs
