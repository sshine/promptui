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

# Run the centred text-input undo playground
demo-undo:
    cargo run -p promptui-examples --bin undo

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

# Report which publishable crate versions are already on crates.io
release-status:
    bash scripts/release.sh status

# Verify every crate version that still needs publishing
publish-check:
    bash scripts/release.sh check

# Publish crate versions that are not on the registry yet, in dependency order
publish:
    bash scripts/release.sh publish

# Assert every crate and internal dependency uses the workspace version
version-check:
    bash scripts/release.sh version-check

# Set the workspace version and internal dependency requirements together
bump version:
    cargo set-version --workspace {{version}}

# Assert the release tag names the workspace version
check-version version:
    bash scripts/release.sh version-check {{version}}

# Run CI checks locally
ci: fmt-check lint test doc build lock-check version-check package-check publish-check
    @echo "All CI checks passed!"

# Watch for changes and run tests
watch:
    cargo watch -x test

# Clean build artifacts
clean:
    cargo clean
