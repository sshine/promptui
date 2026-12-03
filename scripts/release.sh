#!/usr/bin/env bash
# Release helpers for the crates in this workspace.
#
# Cargo can inherit the package version from [workspace.package], but it cannot
# inherit the version requirement of a workspace dependency. version-check keeps
# the two in step, and `cargo set-version --workspace` updates both together.
set -euo pipefail

crates=(
    promptui-core
    promptui-code
    promptui-markdown
    promptui-media
    promptui-qrcode
    promptui-keymap
    promptui-terminal
    promptui-embedded-terminal
)
user_agent="promptui-release"

workspace_version() {
    cargo metadata --no-deps --format-version 1 |
        jq -r '.packages[] | select(.name == "promptui-core") | .version'
}

published_version() {
    local crate="$1"
    local version="$2"
    curl -sS -A "$user_agent" "https://crates.io/api/v1/crates/$crate/versions" 2>/dev/null |
        jq -r --arg version "$version" \
            '.versions[]? | select(.num == $version) | .num' || true
}

crate_status() {
    local crate="$1"
    curl -sS -A "$user_agent" -o /dev/null -w '%{http_code}' \
        "https://crates.io/api/v1/crates/$crate" || true
}

collect_missing() {
    local version="$1"
    local crate published status

    missing=()
    old=()
    new=()
    for crate in "${crates[@]}"; do
        published="$(published_version "$crate" "$version")"
        if [ -z "$published" ]; then
            missing+=("$crate")
            status="$(crate_status "$crate")"
            if [ "$status" = "404" ]; then
                new+=("$crate")
            else
                old+=("$crate")
            fi
        fi
    done
}

publish_packages() {
    local -a packages=("$@")
    local -a args=()
    local crate

    for crate in "${packages[@]}"; do
        args+=(--package "$crate")
    done
    cargo publish --locked "${args[@]}"
}

check_packages() {
    local -a packages=("$@")
    local -a args=()
    local crate

    for crate in "${packages[@]}"; do
        args+=(--package "$crate")
    done
    cargo publish --locked --dry-run --allow-dirty "${args[@]}"
}

version_check() {
    local tag="${1:-}"
    local versions count want deps tag_version manifest

    for manifest in Cargo.toml crates/*/Cargo.toml examples/Cargo.toml; do
        if [ "$manifest" = "Cargo.toml" ]; then
            continue
        fi
        if ! grep -qx 'version\.workspace = true' "$manifest"; then
            echo "$manifest does not inherit the workspace version" >&2
            exit 1
        fi
    done

    versions="$(cargo metadata --no-deps --format-version 1 |
        jq -r '.packages[].version' | sort -u)"
    count="$(printf '%s\n' "$versions" | sed '/^$/d' | wc -l | tr -d ' ')"
    if [ "$count" != "1" ]; then
        echo "workspace crates do not share one version: $(echo "$versions" | tr '\n' ' ')" >&2
        exit 1
    fi

    want="$versions"
    deps="$(sed -n 's/^promptui-[a-z-]* = { version = "\([^"]*\)".*/\1/p' Cargo.toml | sort -u)"
    if [ "$deps" != "$want" ]; then
        echo "workspace dependency versions do not match $want: $(echo "$deps" | tr '\n' ' ')" >&2
        exit 1
    fi

    if [ -n "$tag" ]; then
        tag_version="${tag#v}"
        if [ "$tag_version" != "$want" ]; then
            echo "tag $tag does not match workspace version $want" >&2
            exit 1
        fi
    fi

    echo "workspace crates and internal dependencies are at $want"
}

release_status() {
    local version="$1"
    local crate published state missing_count=0

    printf '%-28s %-10s %s\n' "crate" "version" "status"
    for crate in "${crates[@]}"; do
        published="$(published_version "$crate" "$version")"
        if [ -n "$published" ]; then
            state="published"
        elif [ "$(crate_status "$crate")" = "404" ]; then
            state="missing (new crate)"
            missing_count=$((missing_count + 1))
        else
            state="missing (new version)"
            missing_count=$((missing_count + 1))
        fi
        printf '%-28s %-10s %s\n' "$crate" "$version" "$state"
    done

    if [ "$missing_count" -eq 0 ]; then
        echo "All publishable crates at $version are already on crates.io"
    else
        echo "$missing_count crate(s) at $version still need publishing"
    fi
}

release_check() {
    local version="$1"

    collect_missing "$version"
    if [ "${#missing[@]}" -eq 0 ]; then
        echo "All publishable crates at $version are already on crates.io"
        return
    fi

    echo "Dry run for: ${missing[*]}"
    check_packages "${missing[@]}"
}

release_publish() {
    local version="$1"

    collect_missing "$version"
    if [ "${#missing[@]}" -eq 0 ]; then
        echo "All publishable crates at $version are already on crates.io"
        return
    fi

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
}

command="${1:-}"
case "$command" in
    version-check)
        shift
        version_check "$@"
        ;;
    status)
        release_status "$(workspace_version)"
        ;;
    check)
        release_check "$(workspace_version)"
        ;;
    publish)
        release_publish "$(workspace_version)"
        ;;
    *)
        echo "usage: $0 {version-check [tag]|status|check|publish}" >&2
        exit 2
        ;;
esac
