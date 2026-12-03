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

media:
    cargo run -p promptui-examples --bin media

qrcode:
    cargo run -p promptui-examples --bin qrcode

three:
    cargo run -p promptui-examples --bin three

# Generate documentation
doc *args='':
    cargo doc --no-deps --all-features {{args}}

# Crates that stay out of packaging because they are not published yet
unpublished_excludes := "--exclude promptui-examples --exclude promptui-three"

# Verify Cargo.lock is in step with the manifests
lock-check:
    cargo metadata --locked --format-version 1 > /dev/null

# Verify every publishable member packages cleanly
package-check:
    cargo package --locked --workspace {{unpublished_excludes}} --allow-dirty

# Verify every publishable crate without uploading any of them
publish-check:
    cargo publish --locked --workspace --dry-run --allow-dirty

# Publish crate versions that are not on the registry yet, in dependency order
publish:
    #!/usr/bin/env bash
    set -euo pipefail
    version="$(cargo metadata --no-deps --format-version 1 | jq -r '.packages[] | select(.name == "promptui-core") | .version')"
    crates=(promptui-core promptui-code promptui-markdown promptui-media promptui-qrcode promptui-keymap promptui-terminal promptui-embedded-terminal)
    missing=()
    old=()
    new=()
    for crate in "${crates[@]}"; do
        published="$(curl -sS -A promptui-release "https://crates.io/api/v1/crates/$crate/versions" 2>/dev/null | jq -r --arg version "$version" '.versions[]? | select(.num == $version) | .num' || true)"
        if [ -z "$published" ]; then
            missing+=("$crate")
            status="$(curl -sS -A promptui-release -o /dev/null -w '%{http_code}' "https://crates.io/api/v1/crates/$crate" || true)"
            if [ "$status" = "404" ]; then
                new+=("$crate")
            else
                old+=("$crate")
            fi
        fi
    done
    if [ "${#missing[@]}" -eq 0 ]; then
        echo "All publishable crates at $version are already on crates.io"
        exit 0
    fi
    publish_packages() {
        local -a packages=("$@")
        local -a args=()
        for crate in "${packages[@]}"; do
            args+=(--package "$crate")
        done
        cargo publish --locked "${args[@]}"
    }
    # crates.io allows a burst of five brand-new crate names, then one every ten
    # minutes. Existing crate names do not count against that limit.
    if [ "${#new[@]}" -gt 5 ]; then
        publish_packages "${new[@]:0:5}" "${old[@]}"
        echo "Waiting for the new-crate rate limit before publishing: ${new[*]:5}"
        sleep 620
        publish_packages "${new[@]:5}"
    else
        echo "Publishing: ${missing[*]}"
        publish_packages "${missing[@]}"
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
