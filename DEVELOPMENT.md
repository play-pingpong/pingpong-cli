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

GitHub runs the tests on Linux, macOS and Windows for each pull request, and checks the format and the lints.

## Programs for all systems

The workflow [Build the programs](.github/workflows/build.yml) builds the program for Linux, macOS and Windows, packs it together with the licenses of the packages it contains, and starts each one to see that it works. On Linux, everything is linked into the program, so it doesn't matter which distribution it runs on.

The workflow publishes nothing. You find the files at the run itself, where they are deleted after a week. Start it by hand on GitHub under **Actions**. It also runs for pull requests that change it or the scripts.

To pack the program for your own system, run for example `scripts/pack.sh aarch64-apple-darwin macos-arm64`. The result is in `dist/`.

## Contributing

The [contributing guide](https://github.com/play-pingpong/.github/blob/trunk/CONTRIBUTING.md) explains how we work together: branches, pull requests and reviews. Report security problems [privately](https://github.com/play-pingpong/.github/blob/trunk/SECURITY.md).
