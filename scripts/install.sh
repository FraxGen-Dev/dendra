#!/bin/sh
# Dendra one-line installer for Linux and macOS.
#
#   curl -fsSL https://github.com/FraxGen-Dev/dendra/releases/latest/download/install.sh | sh
#
# What it does: downloads the bundle for this OS and CPU (dendra-<linux|macos>-<x86_64|aarch64>.tar.gz) and
# SHA256SUMS from GitHub Releases into a temporary folder, unpacks it only if its SHA-256 matches, and puts the single
# dndr binary in ~/.local/bin. No sudo, and PATH and shell profile files are left untouched (if the folder is not on
# PATH, it only says so). The temporary folder is removed at the end.
# Run as root (`curl ... | sudo sh`) it would install into /root/.local/bin, so it stops (DENDRA_ALLOW_ROOT=1 goes ahead).
#
# Safe for `curl | sh`:
# - Everything is in the main function, called on the last line. A truncated download runs nothing.
# - set -eu: stops on failure. The new file is written under a temporary name and moved into place in one step; if it
#   stops halfway, that temporary file is removed.
# - Downloads only over https. curl's --proto '=https' also refuses redirects to http. wget has no equivalent
#   (--https-only applies only to recursive downloads), so it is not used.
#
# The checksum file comes from the same release. It catches corrupted or altered downloads, not a replaced release.
#
# Advanced environment variables:
#   DENDRA_VERSION       release version (for example 0.1.0). Default: latest.
#   DENDRA_INSTALL_BASE  where to download from: an https:// URL or a local folder (tests, mirrors). Default: GitHub Releases.
#   DENDRA_BIN_DIR       where to put dndr. Default: ~/.local/bin.
#   DENDRA_ALLOW_ROOT    1 to install as root anyway.

set -eu

# The public GitHub repository that publishes the releases.
REPO="FraxGen-Dev/dendra"

say() {
    printf '%s\n' "$*"
}

fail() {
    printf 'dendra install: %s\n' "$*" >&2
    exit 1
}

base_url() {
    if [ -n "${DENDRA_INSTALL_BASE:-}" ]; then
        printf '%s' "${DENDRA_INSTALL_BASE%/}"
    elif [ -n "${DENDRA_VERSION:-}" ]; then
        printf 'https://github.com/%s/releases/download/v%s' "$REPO" "$DENDRA_VERSION"
    else
        printf 'https://github.com/%s/releases/latest/download' "$REPO"
    fi
}

# fetch <base> <name> <output file>. https is downloaded with curl (redirects too only to https), a local folder is
# copied, plain http is refused.
fetch() {
    case "$1" in
        https://*)
            command -v curl >/dev/null 2>&1 || fail "curl is required."
            curl -fsSL --proto '=https' --tlsv1.2 -o "$3" "$1/$2"
            ;;
        *://*)
            fail "Only https:// download locations are allowed: $1"
            ;;
        *)
            cp "$1/$2" "$3"
            ;;
    esac
}

sha256() {
    if command -v sha256sum >/dev/null 2>&1; then
        sha256sum "$1" | awk '{print $1}'
    elif command -v shasum >/dev/null 2>&1; then
        shasum -a 256 "$1" | awk '{print $1}'
    else
        fail "sha256sum or shasum is required."
    fi
}

main() {
    if [ "$(id -u)" = 0 ] && [ "${DENDRA_ALLOW_ROOT:-}" != 1 ]; then
        fail "Do not run this as root (sudo). Dendra is installed per user. Run it again without sudo to put it in this user's ~/.local/bin. (To install as root anyway, set DENDRA_ALLOW_ROOT=1.)"
    fi
    case "$(uname -s)" in
        Linux) os=linux ;;
        Darwin) os=macos ;;
        *) fail "This OS is not supported yet: $(uname -s). On Windows, use install.ps1." ;;
    esac
    case "$(uname -m)" in
        x86_64 | amd64) arch=x86_64 ;;
        aarch64 | arm64) arch=aarch64 ;;
        *) fail "This CPU is not supported yet: $(uname -m)" ;;
    esac
    asset="dendra-$os-$arch.tar.gz"
    bin_dir="${DENDRA_BIN_DIR:-${HOME:?HOME is not set}/.local/bin}"
    base="$(base_url)"

    new=""
    tmp="$(mktemp -d 2>/dev/null || mktemp -d -t dendra-install)"
    trap 'rm -rf "$tmp"; [ -z "$new" ] || rm -f "$new"' EXIT
    trap 'exit 130' INT TERM

    say "Downloading Dendra from $base/$asset ..."
    fetch "$base" "$asset" "$tmp/$asset"
    fetch "$base" SHA256SUMS "$tmp/SHA256SUMS"

    expected="$(awk -v f="$asset" '$2 == f || $2 == "*" f { print tolower($1) }' "$tmp/SHA256SUMS" | head -n 1)"
    [ -n "$expected" ] || fail "SHA256SUMS has no line for $asset."
    actual="$(sha256 "$tmp/$asset")"
    [ "$actual" = "$expected" ] || fail "SHA-256 mismatch for $asset (expected $expected, got $actual). Nothing was installed."
    say "SHA-256 OK: $actual"

    mkdir "$tmp/unpacked"
    tar -xzf "$tmp/$asset" -C "$tmp/unpacked"
    [ -f "$tmp/unpacked/dndr" ] || fail "dndr is missing in $asset."

    mkdir -p "$bin_dir"
    new="$bin_dir/.dndr.new.$$"
    cp "$tmp/unpacked/dndr" "$new"
    chmod 755 "$new"
    mv -f "$new" "$bin_dir/dndr"

    say "Installed: $bin_dir/dndr"
    case ":${PATH:-}:" in
        *":$bin_dir:"*) say "Type dndr to open the web screen." ;;
        *) say "$bin_dir is not on PATH. Run \"$bin_dir/dndr\", or add it to PATH in your shell profile." ;;
    esac
    say "To uninstall: rm \"$bin_dir/dndr\" (remove the data folder ~/.local/share/dendra separately)."
}

main "$@"
