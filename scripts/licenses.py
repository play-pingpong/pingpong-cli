"""Prints the licenses of all packages that are part of the program for one system."""

import json
import pathlib
import subprocess
import sys

command = ["cargo", "metadata", "--format-version", "1", "--locked", "--filter-platform", sys.argv[1]]
data = json.loads(subprocess.run(command, check=True, stdout=subprocess.PIPE).stdout)
packages = {package["id"]: package for package in data["packages"]}
nodes = {node["id"]: node for node in data["resolve"]["nodes"]}

# Only what ends up in the program, not what is needed to build or test it
found = set()
waiting = [package["id"] for package in data["packages"] if package["name"] == "pingpong-cli"]
while waiting:
    current = waiting.pop()
    if current not in found:
        found.add(current)
        for other in nodes[current]["deps"]:
            if any(kind["kind"] is None for kind in other["dep_kinds"]):
                waiting.append(other["pkg"])

others = [packages[id] for id in found if packages[id]["source"]]
sys.stdout.reconfigure(encoding="utf-8", newline="\n")
print("PingPong CLI contains these open source packages. Thank you to everyone who works on them.")
for package in sorted(others, key=lambda package: (package["name"], package["version"])):
    print(f"\n{'=' * 80}\n{package['name']} {package['version']}\nLicense: {package['license']}\n{package['repository'] or ''}\n")
    folder = pathlib.Path(package["manifest_path"]).parent
    texts = [file for file in sorted(folder.iterdir()) if file.is_file() and file.name.upper().startswith(("LICENSE", "LICENCE", "COPYING", "COPYRIGHT", "NOTICE", "UNLICENSE"))]
    for file in texts:
        print(f"--- {file.name}\n{file.read_text(encoding='utf-8', errors='replace').strip()}\n")
    if not texts:
        print("The package has no license text of its own.\n", end="")
        print(f"no license text: {package['name']} ({package['license']})", file=sys.stderr)
