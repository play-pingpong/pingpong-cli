#!/usr/bin/env bash
# Prepares dist/docker, the folder that the image is built from, from dist/pingpong-linux-*.tar.gz
set -euo pipefail
cd "$(dirname "$0")/.."
for pair in x64=amd64 arm64=arm64; do
  name=pingpong-linux-${pair%=*}
  folder=dist/docker/${pair#*=}
  mkdir -p "$folder/usr/local/bin" "$folder/usr/share/doc/pingpong"
  tar -xzf "dist/$name.tar.gz" -C "$folder/usr/share/doc/pingpong" --strip-components=1
  mv "$folder/usr/share/doc/pingpong/pingpong" "$folder/usr/local/bin/"
done
cp packaging/Dockerfile dist/docker/
