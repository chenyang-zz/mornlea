#!/bin/sh
set -eu

version=2.5.1
case "${XDG_CACHE_HOME:-}" in
    /*) root=$XDG_CACHE_HOME/mornlea/rust ;;
    *) root=$HOME/.cache/mornlea/rust ;;
esac
bin="$root/kache-$version"
script_dir=${0%/*}

has_binaries() {
    [ -x "$bin/kache" ] && [ -x "$bin/kache-engine" ]
}

fetch_release() {
    case "$(uname -s):$(uname -m)" in
        Darwin:arm64)
            target=aarch64-apple-darwin
            digest=012c57eb31c29f6ee29d575bf70a8fd5b27dce86a0c89447a40619b1c517a809 ;;
        Darwin:x86_64)
            target=x86_64-apple-darwin
            digest=dcf87ab0ccaeba1402cac9b371c221ee507ec4e0eaab9399c42453a178fb8c8b ;;
        Linux:aarch64)
            target=aarch64-unknown-linux-musl
            digest=183f6c69006fe37741bd0c2deb56747815349f7760695262dbca71b1bb83de93 ;;
        Linux:x86_64)
            target=x86_64-unknown-linux-musl
            digest=af8c4f205bde66cf650efd35d9d912f9d631e3a19cbe410850600186cb9d00f1 ;;
        *) echo "Unsupported Kache host" >&2; exit 1 ;;
    esac
    curl -fsSL --retry 2 -o "$stage/kache.tar.gz" \
        "https://github.com/kunobi-ninja/kache/releases/download/v$version/kache-$target.tar.gz"
    if command -v sha256sum >/dev/null 2>&1; then
        actual=$(sha256sum < "$stage/kache.tar.gz")
    else
        actual=$(shasum -a 256 < "$stage/kache.tar.gz")
    fi
    if [ "${actual%% *}" != "$digest" ]; then
        echo "Kache archive SHA-256 mismatch" >&2
        exit 1
    fi
    tar -xzf "$stage/kache.tar.gz" -C "$stage" kache kache-engine
    mkdir -p "$bin"
    mv "$stage/kache-engine" "$bin/kache-engine"
    mv "$stage/kache" "$bin/kache"
}

# Only an explicit installation can download tools. The daemon watches a stable
# config path even when the first worktree to start it is later removed.
if [ "$1" = --install ]; then
    mkdir -p "$root"
    stage=$(mktemp -d "$root/install.XXXXXX")
    trap 'rm -rf "$stage"' EXIT
    if ! has_binaries; then
        fetch_release
    fi
    if ! cmp -s "$script_dir/kache.toml" "$bin/kache.toml"; then
        cp "$script_dir/kache.toml" "$stage/kache.toml"
        mv "$stage/kache.toml" "$bin/kache.toml"
    fi
    "$bin/kache" --version
    exit 0
fi

installed() {
    has_binaries && [ -f "$bin/kache.toml" ]
}

if [ "$1" = --stats ]; then
    if ! installed; then
        echo "Run make install-rust-cache first" >&2
        exit 1
    fi
    shift
    set -- stats "$@"
else
    # Keep Clippy and sealed source exports on the toolchain Cargo selected.
    case "${1##*/}" in clippy-driver|clippy-driver.exe) exec "$@" ;; esac
    if [ "${KACHE_DISABLED:-}" = 1 ] || [ ! -e "$script_dir/../../.git" ] || ! installed; then
        exec "$@"
    fi
fi

# Registry crates compile outside the checkout, beyond project config discovery.
export KACHE_CONFIG="$bin/kache.toml"
export KACHE_CACHE_DIR="$root/store"
exec "$bin/kache" "$@"
