#!/bin/sh
# Installs PingPong CLI on Linux and macOS, and in Git Bash on Windows:
#
#   curl -fsSL https://github.com/play-pingpong/pingpong-cli/releases/latest/download/install.sh | sh
#
# Settings, as environment variables:
#   VERSION      such as 1.0.0. Without it, the newest one.
#   INSTALL_DIR  where the program goes. Without it, /usr/local/bin if you may write there, and ~/.local/bin if not.
set -eu

fail() {
  echo "pingpong: $1" >&2
  exit 1
}

download() { # url, file
  if command -v curl > /dev/null; then
    curl -fsSL --retry 3 "$1" -o "$2"
  elif command -v wget > /dev/null; then
    wget -q "$1" -O "$2"
  else
    fail "curl or wget is needed to download it"
  fi || fail "Can't download $1"
}

checksum() { # file
  if command -v sha256sum > /dev/null; then
    sha256sum "$1"
  elif command -v shasum > /dev/null; then
    shasum -a 256 "$1"
  else
    fail "sha256sum or shasum is needed to check the download"
  fi | cut -d ' ' -f 1
}

# Everything is in a function, so nothing runs when the download of this script stops halfway
main() {
  case $(uname -s) in
    Linux) system=linux ;;
    Darwin) system=macos ;;
    MINGW* | MSYS* | CYGWIN*) system=windows ;;
    *) fail "There is no program for $(uname -s). You can build it: https://github.com/play-pingpong/pingpong-cli" ;;
  esac
  case $(uname -m) in
    x86_64 | amd64) machine=x64 ;;
    arm64 | aarch64) machine=arm64 ;;
    *) fail "There is no program for $(uname -m). You can build it: https://github.com/play-pingpong/pingpong-cli" ;;
  esac
  # Windows on ARM runs the other one
  [ "$system" = windows ] && machine=x64

  releases=https://github.com/play-pingpong/pingpong-cli/releases
  if [ -n "${VERSION:-}" ]; then
    from=$releases/download/v${VERSION#v}
  else
    from=$releases/latest/download
  fi
  # Only for trying this script with other files
  from=${PINGPONG_DOWNLOADS:-$from}

  name=pingpong-$system-$machine
  program=pingpong
  archive=$name.tar.gz
  if [ "$system" = windows ]; then
    program=pingpong.exe
    archive=$name.zip
  fi

  folder=$(mktemp -d)
  trap 'rm -rf "$folder"' EXIT
  echo "Downloading $archive"
  download "$from/$archive" "$folder/$archive"
  download "$from/SHA256SUMS" "$folder/SHA256SUMS"
  expected=$(grep " [ *]\{0,1\}$archive\$" "$folder/SHA256SUMS" | cut -d ' ' -f 1)
  [ -n "$expected" ] || fail "There is no checksum for $archive"
  [ "$(checksum "$folder/$archive")" = "$expected" ] || fail "The checksum of $archive is wrong, so nothing was installed"
  if [ "$system" = windows ]; then
    unzip -q "$folder/$archive" -d "$folder"
  else
    tar -xzf "$folder/$archive" -C "$folder"
  fi

  if [ -n "${INSTALL_DIR:-}" ]; then
    to=$INSTALL_DIR
  elif [ -d /usr/local/bin ] && [ -w /usr/local/bin ]; then
    to=/usr/local/bin
  else
    to=$HOME/.local/bin
  fi
  mkdir -p "$to"
  # Moved into place in one step, so a running program isn't damaged
  cp "$folder/$name/$program" "$to/$program.new"
  chmod 755 "$to/$program.new"
  mv -f "$to/$program.new" "$to/$program"
  echo "Installed $("$to/$program" --version) in $to"

  case ":$PATH:" in
    *":$to:"*) ;;
    *) echo "Add it to your PATH, for example with: export PATH=\"$to:\$PATH\"" ;;
  esac
}

main
