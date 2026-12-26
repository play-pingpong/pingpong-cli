#!/usr/bin/env bash
# Builds the program for one system and packs it into dist/, for example:
#   scripts/pack.sh aarch64-apple-darwin macos-arm64
set -euo pipefail
cd "$(dirname "$0")/.."
target=$1
name=pingpong-$2

cargo build --release --locked --package pingpong-cli --target "$target"
rm -rf "dist/$name"
mkdir -p "dist/$name"
cp README.md CHANGELOG.md LICENSE "dist/$name/"
# Not on every system python3 is the name
"$(command -v python3 || command -v python)" scripts/licenses.py "$target" > "dist/$name/THIRD-PARTY-LICENSES.txt"

if [[ $target == *windows* ]]; then
  cp "target/$target/release/pingpong.exe" "dist/$name/"
  (cd dist && rm -f "$name.zip" && 7z a -bso0 "$name.zip" "$name")
else
  cp "target/$target/release/pingpong" "dist/$name/"
  tar -czf "dist/$name.tar.gz" -C dist "$name"
fi
rm -r "dist/$name"
