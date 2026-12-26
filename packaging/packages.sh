#!/usr/bin/env bash
# Makes the Linux packages from dist/pingpong-linux-*.tar.gz. Needs Docker.
set -euo pipefail
cd "$(dirname "$0")/.."
VERSION=$(sed -n 's/^version = "\(.*\)"/\1/p' Cargo.toml)
VERSION=${VERSION/-rc./-rc} # Alpine doesn't accept 1.0.0_rc.1

for pair in x64=amd64 arm64=arm64; do
  name=pingpong-linux-${pair%=*}
  rm -rf dist/package
  mkdir dist/package
  tar -xzf "dist/$name.tar.gz" -C dist/package --strip-components=1
  for kind in deb rpm apk archlinux; do
    ending=${kind/archlinux/pkg.tar.zst}
    docker run --rm --user "$(id -u):$(id -g)" -v "$PWD:/work" -w /work -e "ARCH=${pair#*=}" -e "VERSION=$VERSION" \
      "ghcr.io/goreleaser/nfpm:$NFPM" package --config packaging/nfpm.yaml --packager "$kind" --target "dist/$name.$ending"
  done
done
rm -r dist/package
