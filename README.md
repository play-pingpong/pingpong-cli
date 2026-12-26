<a href="https://www.playpingpong.app/"><img src="https://www.playpingpong.app/logo.png" alt="PingPong" width="96" height="96"></a>

# PingPong CLI

**Run your API tests from the terminal and in CI.** `pingpong` sends HTTP requests, checks the responses, and runs whole test projects that are stored as plain text files in your repository. It is a single program written in Rust and needs no runtime such as Node.js.

[![Test](https://github.com/play-pingpong/pingpong-cli/actions/workflows/test.yml/badge.svg)](https://github.com/play-pingpong/pingpong-cli/actions)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)

> **Status: in development.** There is no release yet, so you have to [build it from source](#installation). The program that is available on npm today is the Node version, [`@pingpong-js/cli`](https://www.npmjs.com/package/@pingpong-js/cli). This one will replace it.

## About PingPong

[PingPong](https://github.com/play-pingpong) is an open-source toolkit for working with HTTP APIs. Its idea is that you describe a request once, in a plain text file, and use it everywhere. You can create requests in the [web app](https://www.playpingpong.app/table/), keep them in Git next to your code, and run them with this program on your computer and in CI. All tools follow the same [project format](https://github.com/play-pingpong/pingpong-format) and pass the same test cases, so a check gives the same result everywhere.

## What it can do

- **Run projects:** all test suites of a project with one command, with clear results and exit codes for CI
- **Send single requests:** with headers, files, checks, a proxy, or many at once
- **Work with variables:** environments for development, staging and production, and values from one response in the next request
- **Keep state between commands:** cookies, a history and saved collections
- **Fit into scripts:** the response goes to stdout and everything else to stderr, and results are available as JSON

## Installation

You need [Rust](https://www.rust-lang.org/tools/install) 1.89 or newer.

```bash
git clone --recurse-submodules https://github.com/play-pingpong/pingpong-cli.git
cd pingpong-cli
cargo install --path crates/pingpong-cli
pingpong --version
```

This installs `pingpong` in `~/.cargo/bin`. The Node version has the same name. If both are installed, the first one in your `PATH` is used.

## Quick start

```bash
# Send a request. LeMock is a free API for practicing.
pingpong send GET https://api.lemock.dev/users/1

# Check the response
pingpong send GET https://api.lemock.dev/users/1 --assert "status == 200" "body.id == 1"

# Run all test suites of a project
pingpong run my-api
```

## Contents

[Running a project](#running-a-project) · [Sending a request](#sending-a-request) · [Checks](#checks) · [Environments](#environments) · [Cookies and history](#cookies-and-history) · [Collections](#collections) · [Settings](#settings) · [Stored data](#stored-data) · [Exit codes](#exit-codes) · [Limitations](#limitations) · [Development](#development)

## Running a project

A project is a folder with one text file for each request, described in the [project format](https://github.com/play-pingpong/pingpong-format). The web app creates one when you export a collection.

```bash
pingpong run my-api                                # all suites
pingpong run my-api suites/smoke.suite.yaml        # one suite
pingpong run my-api --env staging                  # with environments/staging.yml
```

```
Smoke (dev)
  ✓ users/login.yml 200, 31 ms
      ✓ res.status eq 200
  ✗ users/profile.yml 200, 12 ms
      ✗ res.body.name eq Ada, found "Bob"

2 requests: 1 passed, 1 failed
```

- **Without a suite** in the project, all its requests run in the order the web app shows them. One that doesn't check its status then needs a 2xx.
- **Secrets** are never in the project. Set them as environment variables: `PINGPONG_SECRET_password` for the secret `password`. Write `_` for a `-` or `.` in the name.
- **`--json`** prints one line of JSON for each suite, in the shape the format describes.
- **A failed check** shows the value it found. Keep that in mind for checks on tokens when others can read the log.

### Using it in CI

The program ends with an [exit code](#exit-codes) other than 0 as soon as something fails, so the job stops:

```yaml
- run: pingpong run my-api --env staging
  env:
    PINGPONG_SECRET_password: ${{ secrets.API_PASSWORD }}
```

## Sending a request

```bash
pingpong send GET https://api.lemock.dev/users
pingpong send POST https://api.example.com/users -H "X-Key: abc" -d '{"name":"Ann"}'
```

| Option | What it does |
|---|---|
| `-H`, `--header "Name: value"` | Adds one or more headers |
| `-d`, `--data <text>` | The body, or `@` and the path of a file with it. JSON is sent as `application/json` and the rest as `text/plain`, unless a header says something else. |
| `-f`, `--file name=@path` | Uploads one or more files in a form |
| `-a`, `--assert "<check>"` | One or more [checks](#checks) of the answer. If one fails, the command does too. |
| `-p`, `--pick <path>` | Prints only a part of a JSON answer, such as `$.user.name`. Text is printed without quotes, for use in scripts. |
| `-e`, `--extract name=$.path` | Keeps one or more values of a JSON answer in the [environment](#environments) in use, for the next command |
| `-c`, `--concurrent <count>` | Sends the request this many times at once and prints how long the answers took |
| `-t`, `--timeout <ms>` | How long to wait for the answer, instead of the [setting](#settings) `defaultTimeout`. 0 waits forever. |
| `-x`, `--proxy <url>` | Sends it through a proxy, such as `http://name:password@localhost:8080`. Without it, environment variables such as `HTTPS_PROXY` and `NO_PROXY` count. |
| `--no-redirect` | Shows a redirect instead of following it |
| `--no-body` | Doesn't print the body |
| `--show-headers` | Also prints the headers of the answer |
| `--no-cookies` | Sends no [cookies](#cookies-and-history) and keeps none |
| `--no-save` | Doesn't keep the request in the [history](#cookies-and-history), nor the values of `--extract` |

`-H`, `-f`, `-a` and `-e` take everything up to the next option, so write the method and the url first.

The answer goes to stdout, and its status and the checks go to stderr, so `pingpong send GET <url> | jq` works.

## Checks

```bash
pingpong send GET https://api.lemock.dev/users/1 -a "status == 200" "time < 2000" "body.id == 1" "body.email exists"
```

| Check | Reads |
|---|---|
| `status`, `time` | The status, and the time in milliseconds. Compare them with `==` `!=` `<` `<=` `>` `>=`. |
| `header.content-type` | A header, with the value in quotes: `header.content-type contains "json"` |
| `body.user.name`, `body.items[0].id`, `body.items.length` | A value in a JSON answer |

Besides the comparisons, headers and values also have `contains`, `startsWith`, `endsWith` and `exists`. These are the checks of the Node CLI. Projects have [their own](https://github.com/play-pingpong/pingpong-format#assertions), which are stricter: there, the text `"7"` isn't equal to the number 7.

## Environments

An environment has variables that `send` fills in, in the url, headers and body.

```bash
pingpong env:create dev
pingpong env:set dev api https://api.lemock.dev
pingpong env:use dev

pingpong send GET "{{api}}/orders/3" --extract "customer=$.customer_id"
pingpong send GET "{{api}}/customers/{{customer}}"
```

| Command | What it does |
|---|---|
| `env` | Lists the environments and shows which one is in use |
| `env:create <name>` | Creates one. If it exists already, nothing changes. |
| `env:set <name> <key> <value>` | Sets a variable |
| `env:get <name> [key]` | Prints one variable, or all of them |
| `env:use <name>` | Chooses the one that `send` uses |
| `env:delete <name>` | Deletes one, after asking |

- `{{name}}` and `${name}` are filled in, and an unknown name is an error. `$name` is filled in too, but stays as it is when there is no such variable, because it is often just text, as in GraphQL.
- In a shell, write texts with `$` in single quotes. Otherwise the shell fills them in first.
- They are saved on [this computer](#stored-data), not in a project.
- A [project](#running-a-project) doesn't use them. It has its own in its folder.

## Cookies and history

`send` keeps the cookies of a server and sends them with the next command. A `Cookie` header that you write yourself is sent instead of them. It also keeps every request that got an answer, with the answer. With `-c`, it sends the cookies but keeps nothing.

| Command | What it does |
|---|---|
| `cookies` | Lists the cookies |
| `cookies:clear [domain]` | Deletes the cookies of a domain, or all of them after asking |
| `cookies:export <file>`, `cookies:import <file>` | Writes them to a file, or replaces them with the ones in a file |
| `history` | Shows the last 20 requests, newest first |
| `history --clear` | Deletes the history, after asking |
| `history --export <file>`, `history --import <file>` | Writes it to a file, or replaces it with the one in a file |

## Collections

A collection is a list of requests on this computer. They run in order, and a request can use values from the answers before it.

```bash
pingpong collection:create shop --base-url https://api.lemock.dev
pingpong collection:add shop get-order -m GET -u /orders/3 -a "status == 200" -e "customer=$.customer_id"
pingpong collection:add shop get-customer -m GET -u "/customers/{{customer}}" -a "status == 200"
pingpong collection:run shop
```

| Command | What it does |
|---|---|
| `collection` | Lists the collections |
| `collection:create <name>` | Creates one. `--base-url` goes before every url that doesn't start with `http`. If the collection exists already, its requests stay. |
| `collection:add <collection> <name>` | Adds a request, or replaces the one with this name. `-m` is the method and `-u` the url. `-H`, `-d`, `-e` and `-a` are the same as in `send`. |
| `collection:run <name> [request]` | Sends all requests, or only one |
| `collection:export <name> <file>`, `collection:import <file>` | Writes one to a file, or reads it from there |
| `collection:delete <name>` | Deletes one, after asking |

`collection:run` uses the environment in use, or another one with `--env <name>`. With `--file` it takes a file instead of a name. It stops at the first request that fails. The requests of a run share cookies and extracted values, and nothing of it is kept afterwards.

To share requests with others or with the web app, use a [project](#running-a-project).

## Settings

`config` prints all settings, `config --get <key>` prints one, and `config --set <key>=<value>` changes one.

| Setting | Default | What it does |
|---|---|---|
| `defaultTimeout` | 30000 | Milliseconds that `send` waits for an answer |
| `maxHistoryItems` | 100 | How many requests the history keeps |
| `autoSaveHistory` | true | Whether `send` adds to the history |
| `theme` | dark | Has no effect. The Node CLI has it too. |

## Stored data

Environments, cookies, history, collections and settings are files in `~/.config/pingpong`, the same ones that the Node CLI uses. Only you can read them, but they aren't encrypted, and the history has headers and bodies as they were sent, with tokens and passwords. Use `--no-save` for requests that shouldn't be written down. Files that you export get the usual permissions of new files, so others on the computer may be able to read them.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | `send` got an answer, whatever its status, and no check failed. `run` passed everything. |
| 1 | A failed check, no answer, a part of the answer that isn't there, an unknown variable, something unsupported, or nothing to run |
| 2 | The command itself is wrong |

## Limitations

These things don't work yet:

- **Load tests and the interactive mode** of the Node version (`load`, `collection:run --load` and `request`). They come next.
- **OAuth 2.0:** a request that uses it is reported as an error.
- **Whole workspaces:** run one of the collections in it instead. When you export that collection from the web app, you can include the shared environments it uses.
- **Private certificates:** servers whose certificate only your company trusts can't be reached.

## Development

### Project structure

```
pingpong-cli/
├── crates/
│   ├── pingpong-core/   The library: reads projects, builds and sends requests, runs suites
│   └── pingpong-cli/    The program: reads the command line and prints the results
└── format/              Git submodule: pingpong-format, with the shared test cases
```

The library contains everything that isn't about the command line, because a desktop app is planned that will use it too.

### Commands

```bash
git submodule update --init     # only if you cloned without --recurse-submodules
cargo test                      # all tests
cargo fmt                       # format the code
cargo clippy --all-targets      # find common mistakes
```

`cargo test` runs every test case of the project format, and the finished program against a local server. GitHub runs the same tests on Linux, macOS and Windows for each pull request.

## Contributing

Bug reports and pull requests are welcome. Please read the [contributing guide](https://github.com/play-pingpong/.github/blob/trunk/CONTRIBUTING.md) first, and report security problems [privately](https://github.com/play-pingpong/.github/blob/trunk/SECURITY.md). For questions, see the [support page](https://www.playpingpong.app/support).

## Related projects

- [pingpong-format](https://github.com/play-pingpong/pingpong-format): the specification of the project format
- [pingpong-pwa](https://github.com/play-pingpong/pingpong-pwa): the web app that creates projects
- [pingpong-js](https://github.com/play-pingpong/pingpong-js): the HTTP client for JavaScript, and the Node version of this program

## License

[MIT](LICENSE). PingPong is a product of [0xlabs.space](https://www.0xlabs.space), developed by [0xdps](https://www.dps.codes/).
