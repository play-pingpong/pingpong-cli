<a href="https://www.playpingpong.app/"><img src="https://www.playpingpong.app/logo.png" alt="PingPong" width="96" height="96"></a>

# PingPong for Rust

The PingPong command line program. It sends requests and runs [PingPong projects](https://github.com/play-pingpong/pingpong-js/tree/trunk/format) in a terminal or in CI: the same folders that the web app imports and exports.

It will replace the Node CLI, [`@pingpong-js/cli`](https://github.com/play-pingpong/pingpong-js/tree/trunk/packages/cli). Until then that one is the released version, and this one has to be built from source.

## Build it

Needs [Rust](https://www.rust-lang.org/tools/install) 1.89 or newer.

```bash
git clone --recurse-submodules https://github.com/play-pingpong/pingpong-rust.git
cd pingpong-rust
cargo install --path crates/pingpong-cli
```

This puts `pingpong` in `~/.cargo/bin`. If the Node CLI is installed too, both have the same name and the first one in your `PATH` is used.

## Send a request

```bash
pingpong send GET https://api.lemock.dev/users
pingpong send POST https://api.lemock.dev/users -H "X-Key: abc" -d '{"name":"Ann"}'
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
| `-t`, `--timeout <ms>` | How long to wait for the answer. The default is 30000, and 0 waits forever. |
| `-x`, `--proxy <url>` | Sends it through a proxy, such as `http://name:password@localhost:8080`. Without it, environment variables such as `HTTPS_PROXY` and `NO_PROXY` count. |
| `--no-redirect` | Shows a redirect instead of following it |
| `--no-body` | Doesn't print the body |
| `--show-headers` | Also prints the headers of the answer |
| `--no-save` | Doesn't keep the values of `--extract` |

`-H`, `-f`, `-a` and `-e` take everything up to the next option, so write the method and the url first.

The answer goes to stdout, and its status and the checks go to stderr, so `pingpong send GET <url> | jq` works.

### Checks

```bash
pingpong send GET https://api.lemock.dev/users/1 -a "status == 200" "time < 2000" "body.id == 1" "body.email exists"
```

| Check | Reads |
|---|---|
| `status`, `time` | The status, and the time in milliseconds. Compare them with `==` `!=` `<` `<=` `>` `>=`. |
| `header.content-type` | A header, with the value in quotes: `header.content-type contains "json"` |
| `body.user.name`, `body.items[0].id`, `body.items.length` | A value in a JSON answer |

Besides the comparisons, headers and values also have `contains`, `startsWith`, `endsWith` and `exists`. These are the checks of the Node CLI. Projects have [their own](https://github.com/play-pingpong/pingpong-js/tree/trunk/format#assertions), which are stricter: there, the text `"7"` isn't equal to the number 7.

### Environments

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
- They are saved in `~/.config/pingpong/environments.json`, the same file that the Node CLI uses. It isn't encrypted. This program saves it so that only you can read it, but versions of the Node CLI before 2.0.1 make it readable for every account on the computer again.
- A [project](#run-a-project) doesn't use them. It has its own in its folder.

## Run a project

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

### In CI

```yaml
- run: pingpong run my-api --env staging
  env:
    PINGPONG_SECRET_password: ${{ secrets.API_PASSWORD }}
```

## Exit codes

| Code | Meaning |
|---|---|
| 0 | `send` got an answer, whatever its status, and no check failed. `run` passed everything. |
| 1 | A failed check, no answer, a part of the answer that isn't there, an unknown variable, something unsupported, or nothing to run |
| 2 | The command itself is wrong |

## Not supported yet

- These commands of the Node CLI: `cookies`, `history`, `config`, `collection`, `load` and `request`. `send` doesn't keep cookies or a history yet, so it has no `--no-cookies`. They come next, in this order.
- OAuth 2.0. A request that uses it is an error.
- Whole workspaces. Run one of the collections in it. An export of that collection from the web app can include the shared environments it uses.
- Servers with a certificate that only your company trusts

## Work on it

| Folder | What is in it |
|---|---|
| `crates/pingpong-core` | The library: reads projects, builds and sends requests, runs suites |
| `crates/pingpong-cli` | The program: reads the command and prints the result |
| `pingpong-js` | A submodule at a fixed commit, for the test cases in `format/cases` |

```bash
git submodule update --init     # once, if you cloned without --recurse-submodules
cargo test
cargo fmt
cargo clippy --all-targets
```

`cargo test` runs every case of the format, and the built program against a local server.

## All PingPong repositories

| Repository | What is in it | State |
|---|---|---|
| [pingpong-js](https://github.com/play-pingpong/pingpong-js) | Browser extension, web app, `core`, `fetch`, Node CLI, plugins and website | In use |
| [pingpong-format](https://github.com/play-pingpong/pingpong-format) | The project format: its description, schema and test cases | Reserved |
| **pingpong-rust** | Engine and command line program in Rust, possibly a desktop app later | In development |
| [pingpong-python](https://github.com/play-pingpong/pingpong-python) | Library and runner for Python | Reserved |
| [pingpong-go](https://github.com/play-pingpong/pingpong-go) | Library and runner for Go | Reserved |

Clients share no code. They read and write the same project files and pass the same test cases, so a collection made with one works in all of them.
