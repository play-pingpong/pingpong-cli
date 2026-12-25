<a href="https://www.playpingpong.app/"><img src="https://www.playpingpong.app/logo.png" alt="PingPong" width="96" height="96"></a>

# PingPong for Rust

Reserved for a PingPong engine in Rust, with a command line program and possibly a desktop app on top of it.

**Nothing is here yet**, and whether the CLI moves to Rust is not decided. Until then the CLI is [`@pingpong-js/cli`](https://github.com/play-pingpong/pingpong-js/tree/trunk/packages/cli).

## What it has to do

Read [PingPong projects](https://github.com/play-pingpong/pingpong-js/tree/trunk/format), run their requests and suites, and pass the test cases of the format.

## All PingPong repositories

| Repository | What is in it | State |
|---|---|---|
| [pingpong-js](https://github.com/play-pingpong/pingpong-js) | Browser extension, web app, `core`, `fetch`, Node CLI, plugins and website | In use |
| [pingpong-format](https://github.com/play-pingpong/pingpong-format) | The project format: its description, schema and test cases | Reserved |
| **pingpong-rust** | Engine, CLI and desktop app in Rust | Reserved |
| [pingpong-python](https://github.com/play-pingpong/pingpong-python) | Library and runner for Python | Reserved |
| [pingpong-go](https://github.com/play-pingpong/pingpong-go) | Library and runner for Go | Reserved |

Clients share no code. They read and write the same project files and pass the same test cases, so a collection made with one works in all of them.
