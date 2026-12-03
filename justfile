# Default recipe: list available commands
default:
    @just --list

# Format all code (Rust + Nix)
fmt:
    treefmt

# Check formatting (Rust + Nix)
fmt-check:
    treefmt --fail-on-change --no-cache

# Run clippy lints
lint:
    cargo clippy --all-targets --all-features -- -D warnings

# Run all tests
test:
    cargo test --all-features

# Run tests with verbose output
test-verbose:
    cargo test --all-features -- --nocapture

# Build release
build:
    cargo build --release --all-features

demo:
    cargo run -p promptui-examples --bin chat

demo2:
    cargo run -p promptui-examples --bin demo2

demo3:
    cargo run -p promptui-examples --bin demo3

# Generate documentation
doc *args='':
    cargo doc --no-deps --all-features {{args}}

# Crates that stay out of packaging because they are not published yet
unpublished_excludes := "--exclude promptui-examples --exclude promptui-media --exclude promptui-qrcode --exclude promptui-three"

# Verify Cargo.lock is in step with the manifests
lock-check:
    cargo metadata --locked --format-version 1 > /dev/null

# Verify every publishable member packages cleanly
package-check:
    cargo package --locked --workspace {{unpublished_excludes}} --allow-dirty

# Verify every publishable crate without uploading any of them
publish-check:
    cargo publish --locked --workspace --dry-run --allow-dirty

# Publish every publishable crate, in dependency order
publish:
    #!/usr/bin/env bash
    set -euo pipefail
    version="$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[] | select(.name == "promptui-core") | .version')"
    for crate in promptui-core promptui-code promptui-markdown promptui-keymap promptui-terminal promptui-embedded-terminal; do
        published="$(curl -sS -A promptui-release "https://crates.io/api/v1/crates/$crate/versions" 2>/dev/null | jq -r --arg version "$version" '.versions[]? | select(.num == $version) | .num' || true)"
        if [ -n "$published" ]; then
            echo "$crate v$version is already published" >&2
            exit 1
        fi
    done
    # crates.io allows a burst of five brand-new crate names, then one every ten minutes.
    # The first release therefore stages five crates and waits before the sixth. Later
    # versions of an existing crate do not count as new crate names.
    status="$(curl -sS -A promptui-release -o /dev/null -w '%{http_code}' https://crates.io/api/v1/crates/promptui-core || true)"
    if [ "$status" = "200" ]; then
        cargo publish --locked --workspace
    else
        cargo publish --locked \
            --package promptui-core \
            --package promptui-code \
            --package promptui-markdown \
            --package promptui-keymap \
            --package promptui-terminal
        echo "Waiting for the new-crate rate limit before publishing promptui-embedded-terminal."
        sleep 620
        cargo publish --locked --package promptui-embedded-terminal
    fi

# Assert the release tag, every crate version and every internal dependency agree
check-version version:
    #!/usr/bin/env bash
    set -euo pipefail
    want="{{version}}"
    want="${want#v}"
    versions="$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[].version' | sort -u)"
    if [ "$versions" != "$want" ]; then
        echo "tag {{version}} does not match workspace versions: $(echo "$versions" | tr '\n' ' ')" >&2
        exit 1
    fi
    deps="$(sed -n 's/^promptui-[a-z-]* = { version = "\([^"]*\)".*/\1/p' Cargo.toml | sort -u)"
    if [ "$deps" != "$want" ]; then
        echo "tag {{version}} does not match internal dependency versions: $(echo "$deps" | tr '\n' ' ')" >&2
        exit 1
    fi

# Run CI checks locally
ci: fmt-check lint test doc build lock-check package-check publish-check
    @echo "All CI checks passed!"

# Watch for changes and run tests
watch:
    cargo watch -x test

# Clean build artifacts
clean:
    cargo clean
