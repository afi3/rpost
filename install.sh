#!/bin/sh
set -eu

REPO="afi3/rpost"
DEFAULT_VERSION="0.1.0"

info() { printf '%s\n' "$*"; }
die() { printf 'error: %s\n' "$*" >&2; exit 1; }

need() {
    command -v "$1" >/dev/null 2>&1 || die "butuh '$1' di PATH"
}

need curl
need tar
need mktemp
need install

uname_s=$(uname -s 2>/dev/null || true)
uname_m=$(uname -m 2>/dev/null || true)

case "$uname_s" in
    Linux)
        case "$uname_m" in
            x86_64|amd64) default_target="x86_64-unknown-linux-gnu" ;;
            aarch64|arm64) die "build Linux aarch64 belum tersedia; build dari source: https://github.com/$REPO#build-dan-jalankan" ;;
            *) die "arsitektur Linux tidak didukung: $uname_m" ;;
        esac
        ;;
    Darwin)
        default_target="universal-apple-darwin"
        ;;
    *)
        die "OS tidak didukung: $uname_s (hanya Linux x86_64 dan macOS)"
        ;;
esac

target="${RP_TARGET:-$default_target}"

version="${RP_VERSION:-}"
if [ -z "$version" ]; then
    latest=$(curl -fsSL "https://api.github.com/repos/$REPO/releases/latest" 2>/dev/null \
        | sed -n 's/.*"tag_name"[[:space:]]*:[[:space:]]*"\([^"]*\)".*/\1/p' \
        | head -n 1 || true)
    version=${latest:-$DEFAULT_VERSION}
fi
version=${version#v}
[ -n "$version" ] || die "versi tidak valid"

tag="v$version"
asset="rpost-${tag}-${target}.tar.gz"
base_url="${RP_BASE_URL:-https://github.com/$REPO/releases/download/$tag}"
install_dir="${RP_INSTALL_DIR:-$HOME/.local/bin}"

info "Memasang rpost $tag untuk $target"
info "Sumber: $base_url"

tmp=$(mktemp -d "${TMPDIR:-/tmp}/rpost.XXXXXX")
trap 'rm -rf "$tmp"' EXIT INT TERM

curl -fL --retry 3 --retry-delay 1 -o "$tmp/$asset" "$base_url/$asset"
curl -fL --retry 3 --retry-delay 1 -o "$tmp/checksums.txt" "$base_url/checksums.txt"

if ! grep "  ${asset}\$" "$tmp/checksums.txt" > "$tmp/expected.sha256"; then
    die "checksum untuk $asset tidak ditemukan"
fi

if command -v sha256sum >/dev/null 2>&1; then
    (cd "$tmp" && sha256sum -c expected.sha256 >/dev/null)
elif command -v shasum >/dev/null 2>&1; then
    (cd "$tmp" && shasum -a 256 -c expected.sha256 >/dev/null)
else
    die "butuh sha256sum atau shasum untuk verifikasi checksum"
fi

tar -xzf "$tmp/$asset" -C "$tmp"
[ -f "$tmp/rp" ] || die "binary rp tidak ditemukan di arsip"

mkdir -p "$install_dir"
install -m 0755 "$tmp/rp" "$install_dir/rp"

info "Terpasang: $install_dir/rp"
case ":$PATH:" in
    *":$install_dir:"*) ;;
    *) info "Tambahkan ke PATH: export PATH=\"$install_dir:\$PATH\"" ;;
esac
