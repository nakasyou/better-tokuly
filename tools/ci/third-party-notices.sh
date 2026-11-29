#!/usr/bin/env bash
# Writes the third-party notices of the server (every Rust crate the `tokuly` binary
# contains, its licence, and where its source is) to the file named by $1, with cargo-about
# (backend/about.toml, backend/about.hbs). A crate under a licence about.toml does not
# accept, or one whose licence cannot be read, fails the run.
#
# Uses `cargo-about` from PATH when it is this version, else downloads the release binary
# (Linux, x86_64 or aarch64) and checks its SHA-256.
set -euo pipefail

out=$(realpath -m "${1:?usage: third-party-notices.sh <output.html>}")
version=0.9.3
backend=$(cd "$(dirname "$0")/../../backend" && pwd)

about=cargo-about
if ! command -v cargo-about >/dev/null || [ "$(cargo-about --version)" != "cargo-about $version" ]; then
  case "$(uname -m)" in
    x86_64) target=x86_64-unknown-linux-musl sha=3ad1e94ea1e63d69d1961f4fb15ccbbe9575d906111f96d2cb4dce6df48f71b4 ;;
    aarch64) target=aarch64-unknown-linux-musl sha=eb4d9ff6ebd2518152a8308729431a04b3836e71d2bd5ead7aea69f91a71162e ;;
    *) echo "no cargo-about release for $(uname -m)" >&2; exit 1 ;;
  esac
  dir=$(mktemp -d)
  trap 'rm -rf "$dir"' EXIT
  archive="cargo-about-$version-$target.tar.gz"
  curl --proto '=https' --tlsv1.2 -sSfL -o "$dir/$archive" \
    "https://github.com/EmbarkStudios/cargo-about/releases/download/$version/$archive"
  echo "$sha  $dir/$archive" | sha256sum --check --quiet
  tar -xzf "$dir/$archive" -C "$dir"
  about="$dir/cargo-about-$version-$target/cargo-about"
fi

cd "$backend"
# The licence texts are read from the crates' sources.
cargo fetch --locked
"$about" generate --locked --all-features --fail about.hbs -o "$out"
echo "third-party notices: $out"
