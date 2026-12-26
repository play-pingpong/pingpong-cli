# Developing the command line

This guide is for people who work on the code. What the program does, and how to use it, is described in the [readme](README.md).

## Requirements

- [Rust](https://www.rust-lang.org/tools/install) 1.89 or newer, with `rustfmt` and `clippy`
- Git, because the test cases of the project format are a submodule

## Setup

```bash
git clone --recurse-submodules https://github.com/play-pingpong/pingpong-cli.git
cd pingpong-cli
cargo test
cargo run -- send GET https://api.lemock.dev/users/1
```

If you cloned without `--recurse-submodules`, run `git submodule update --init` once.

## Commands

| Command | What it does |
|---|---|
| `cargo run -- <arguments>` | Builds and starts the program |
| `cargo test` | Runs all tests |
| `cargo fmt` | Formats the code |
| `cargo clippy --all-targets` | Finds common mistakes |
| `cargo build --release` | Builds the optimized program as `target/release/pingpong` |

## Project structure

```
pingpong-cli/
├── crates/
│   ├── pingpong-core/   The engine: reads projects, builds and sends requests, runs suites
│   └── pingpong-cli/    The program: reads the command line and prints the results
└── format/              Git submodule: pingpong-format, with the shared test cases
```

## How it works

**The engine doesn't know about the command line.** Everything about projects, requests, checks and runs is in `pingpong-core`, because a desktop app is planned that will use it too. Please keep it that way: code that prints something or reads arguments belongs in `pingpong-cli`.

**The format decides what is right.** How a check behaves, how variables are filled in and what counts as an error is defined in the [specification](https://github.com/play-pingpong/pingpong-format/blob/trunk/SPECIFICATION.md) and its test cases. If the program should behave differently, the change starts there.

**There are two kinds of checks.** Projects use those of the format. The short checks of `send` and `collection`, such as `status == 200`, are quick to type and compare less strictly: the text `"7"` is equal to the number 7.

**Other programs read the JSON output** of `pingpong run --json` and the exit codes. Adding a field is fine, but changing or removing one breaks them. The test `the_json_output_keeps_its_shape` watches over it.

**Saved data** is in `~/.config/pingpong`, in one JSON file for each kind. Fields that the program doesn't know are kept.

## Tests

`cargo test` runs

- every test case of the project format against the engine
- the finished program against a local server, with a temporary home folder, so your own data isn't touched

For each pull request, GitHub runs the tests on Linux, and checks the format and the lints. Linux, macOS and Windows all run them in a release, before anything is published.

## Programs and packages

The workflow [Build the programs](.github/workflows/build.yml) tests and builds the program for Linux, macOS and Windows, and makes everything from it that people can install: packages for Debian, Fedora, Alpine and Arch, a Docker image, and the files for Homebrew and Scoop. It installs and starts each of them on a real system, apart from Scoop. On Linux, everything is linked into the program, so it doesn't matter which distribution it runs on.

The workflow publishes nothing. You find the files at the run itself, where they are deleted after a week. Every release uses it. When you change something about the packages, start it by hand on GitHub under **Actions** and choose your branch.

To pack the program for your own system, run for example `scripts/pack.sh aarch64-apple-darwin macos-arm64`. The result is in `dist/`.

## Releasing a version

1. Set the version in `Cargo.toml` and run `cargo check`, which updates `Cargo.lock`.
2. Describe the changes in `CHANGELOG.md`, with the version and the date as the heading. This text becomes the release notes.
3. When both are in `trunk`, push the tag: `git tag v1.0.0 && git push origin v1.0.0`.

The workflow [Release](.github/workflows/release.yml) does the rest. It stops before it builds anything if the tag, the program and the changelog don't fit together, and publishes only when all packages work:

| Where | What |
|---|---|
| GitHub | The programs, the packages, their checksums and the install script. `v1` moves to the new version, for people who use the GitHub Action. |
| `ghcr.io/play-pingpong/pingpong` | The Docker image |
| [0xdps/homebrew-packages](https://github.com/0xdps/homebrew-packages) and [0xdps/scoop-bucket](https://github.com/0xdps/scoop-bucket) | The new version for Homebrew and Scoop, through a pull request that is merged right away |
| GitHub Pages of this repository | The folder that Debian and Ubuntu install and update from. The release starts the workflow [Update the packages for apt](.github/workflows/apt.yml) for it, which you can also start by hand. |

**To try a release first,** use a version such as `1.0.0-rc.1`. It only goes to GitHub, marked as a pre-release, and to Docker. Nobody gets it by updating.

The release needs two secrets of the repository: `LISTS_TOKEN`, a token that may change the two lists for Homebrew and Scoop, and `APT_KEY`, the private key that signs the folder for Debian and Ubuntu.

## Contributing

The [contributing guide](https://github.com/play-pingpong/.github/blob/trunk/CONTRIBUTING.md) explains how we work together: branches, pull requests and reviews. Report security problems [privately](https://github.com/play-pingpong/.github/blob/trunk/SECURITY.md).
