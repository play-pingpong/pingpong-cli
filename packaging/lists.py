"""Writes the formula for Homebrew and the manifest for Scoop, from the checksums of a release:

  python3 packaging/lists.py 1.0.0 dist/SHA256SUMS out
"""

import json
import pathlib
import sys

version, sums_file, folder = sys.argv[1:4]
address = f"https://github.com/play-pingpong/pingpong-cli/releases/download/v{version}"
sums = dict(reversed(line.split(maxsplit=1)) for line in pathlib.Path(sums_file).read_text().splitlines())


def source(name):
    return f'url "{address}/{name}"\n      sha256 "{sums[name]}"'


formula = f"""\
# Written by the release of https://github.com/play-pingpong/pingpong-cli. Changes here are lost.
class Pingpong < Formula
  desc "Run the API tests of a PingPong project, and send requests"
  homepage "https://www.playpingpong.app"
  version "{version}"
  license "MIT"

  on_macos do
    on_arm do
      {source("pingpong-macos-arm64.tar.gz")}
    end
    on_intel do
      {source("pingpong-macos-x64.tar.gz")}
    end
  end

  on_linux do
    on_arm do
      {source("pingpong-linux-arm64.tar.gz")}
    end
    on_intel do
      {source("pingpong-linux-x64.tar.gz")}
    end
  end

  def install
    bin.install "pingpong"
    prefix.install "THIRD-PARTY-LICENSES.txt"
  end

  test do
    assert_match version.to_s, shell_output("#{{bin}}/pingpong --version")
  end
end
"""

windows = "pingpong-windows-x64"
manifest = {
    "version": version,
    "description": "Runs the API tests of a PingPong project, and sends requests",
    "homepage": "https://www.playpingpong.app",
    "license": "MIT",
    "architecture": {"64bit": {"url": f"{address}/{windows}.zip", "hash": sums[f"{windows}.zip"], "extract_dir": windows}},
    "bin": "pingpong.exe",
    "checkver": {"github": "https://github.com/play-pingpong/pingpong-cli"},
    "autoupdate": {
        "architecture": {"64bit": {"url": f"https://github.com/play-pingpong/pingpong-cli/releases/download/v$version/{windows}.zip"}}
    },
}

for path, text in {"Formula/pingpong.rb": formula, "bucket/pingpong.json": json.dumps(manifest, indent=4) + "\n"}.items():
    file = pathlib.Path(folder, path)
    file.parent.mkdir(parents=True, exist_ok=True)
    file.write_text(text, newline="\n")
