#!/usr/bin/env bash
# Makes the folder that Debian and Ubuntu install and update from:
#   packaging/apt.sh dist out
# It is signed with the private key in $APT_KEY. The public one is out/pingpong.asc.
set -euo pipefail
packages=$(cd "$1" && pwd)
mkdir -p "$2"
cd "$2"

mkdir -p pool dists/stable/main/binary-{amd64,arm64}
for package in "$packages"/pingpong-linux-*.deb; do
  # Only files with a name like pingpong_1.0.0_amd64.deb get into the list below
  cp "$package" "pool/$(dpkg-deb --show --showformat='${Package}_${Version}_${Architecture}' "$package").deb"
done
for arch in amd64 arm64; do
  apt-ftparchive --arch "$arch" packages pool > "dists/stable/main/binary-$arch/Packages"
  [ -s "dists/stable/main/binary-$arch/Packages" ] || { echo "There is no package for $arch"; exit 1; }
  gzip -k9 "dists/stable/main/binary-$arch/Packages"
done
apt-ftparchive \
  -o APT::FTPArchive::Release::Origin=PingPong -o APT::FTPArchive::Release::Label=PingPong \
  -o APT::FTPArchive::Release::Suite=stable -o APT::FTPArchive::Release::Codename=stable \
  -o APT::FTPArchive::Release::Architectures="amd64 arm64" -o APT::FTPArchive::Release::Components=main \
  release dists/stable > Release
mv Release dists/stable/Release

# In a folder of its own, so the key isn't left on the machine
GNUPGHOME=$(mktemp -d)
export GNUPGHOME
trap 'gpgconf --kill all; rm -rf "$GNUPGHOME"' EXIT
gpg --batch --quiet --import <<< "$APT_KEY"
gpg --batch --yes --armor --export > pingpong.asc
gpg --batch --yes --clearsign --output dists/stable/InRelease dists/stable/Release
gpg --batch --yes --armor --detach-sign --output dists/stable/Release.gpg dists/stable/Release
