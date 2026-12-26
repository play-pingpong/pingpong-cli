<a href="https://www.playpingpong.app/"><img src="https://www.playpingpong.app/logo.png" alt="PingPong" width="96" height="96"></a>

# PingPong CLI

The PingPong command line program, in Rust. It sends requests and runs [PingPong projects](https://github.com/play-pingpong/pingpong-format) in a terminal or in CI: the same folders that the web app imports and exports.

It will replace the Node CLI, [`@pingpong-js/cli`](https://github.com/play-pingpong/pingpong-js/tree/trunk/packages/cli). Until then that one is the released version, and this one has to be built from source.

## Build it

Needs [Rust](https://www.rust-lang.org/tools/install) 1.89 or newer.

```bash
git clone --recurse-submodules https://github.com/play-pingpong/pingpong-cli.git
cd pingpong-cli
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
| `-t`, `--timeout <ms>` | How long to wait for the answer, instead of the [setting](#settings) `defaultTimeout`. 0 waits forever. |
| `-x`, `--proxy <url>` | Sends it through a proxy, such as `http://name:password@localhost:8080`. Without it, environment variables such as `HTTPS_PROXY` and `NO_PROXY` count. |
| `--no-redirect` | Shows a redirect instead of following it |
| `--no-body` | Doesn't print the body |
| `--show-headers` | Also prints the headers of the answer |
| `--no-cookies` | Sends no [cookies](#cookies-and-history) and keeps none |
| `--no-save` | Doesn't keep the request in the [history](#cookies-and-history), nor the values of `--extract` |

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

Besides the comparisons, headers and values also have `contains`, `startsWith`, `endsWith` and `exists`. These are the checks of the Node CLI. Projects have [their own](https://github.com/play-pingpong/pingpong-format#assertions), which are stricter: there, the text `"7"` isn't equal to the number 7.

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
- They are saved on [this computer](#what-is-saved), not in a project.
- A [project](#run-a-project) doesn't use them. It has its own in its folder.

### Cookies and history

`send` keeps the cookies of a server and sends them with the next command. A `Cookie` header that you write yourself is sent instead of them. It also keeps every request that got an answer, with the answer. With `-c`, it sends the cookies but keeps nothing.

| Command | What it does |
|---|---|
| `cookies` | Lists the cookies |
| `cookies:clear [domain]` | Deletes the cookies of a domain, or all of them after asking |
| `cookies:export <file>`, `cookies:import <file>` | Writes them to a file, or replaces them with the ones in a file |
| `history` | Shows the last 20 requests, newest first |
| `history --clear` | Deletes the history, after asking |
| `history --export <file>`, `history --import <file>` | Writes it to a file, or replaces it with the one in a file |

### Collections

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

To share requests with others or with the web app, use a [project](#run-a-project).

### Settings

`config` prints all settings, `config --get <key>` prints one, and `config --set <key>=<value>` changes one.

| Setting | Default | What it does |
|---|---|---|
| `defaultTimeout` | 30000 | Milliseconds that `send` waits for an answer |
| `maxHistoryItems` | 100 | How many requests the history keeps |
| `autoSaveHistory` | true | Whether `send` adds to the history |
| `theme` | dark | Has no effect. The Node CLI has it too. |

### What is saved

Environments, cookies, history, collections and settings are files in `~/.config/pingpong`, the same ones that the Node CLI uses. Only you can read them, but they aren't encrypted, and the history has headers and bodies as they were sent, with tokens and passwords. Use `--no-save` for requests that shouldn't be written down. Files that you export get the usual permissions of new files, so others on the computer may be able to read them.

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

- These parts of the Node CLI: `load`, `collection:run --load` and `request`. They come next.
- OAuth 2.0. A request that uses it is an error.
- Whole workspaces. Run one of the collections in it. An export of that collection from the web app can include the shared environments it uses.
- Servers with a certificate that only your company trusts

## Work on it

| Folder | What is in it |
|---|---|
| `crates/pingpong-core` | The library: reads projects, builds and sends requests, runs suites |
| `crates/pingpong-cli` | The program: reads the command and prints the result |
| `format` | [pingpong-format](https://github.com/play-pingpong/pingpong-format) as a submodule at a fixed commit, for its test cases |

```bash
git submodule update --init     # once, if you cloned without --recurse-submodules
cargo test
cargo fmt
cargo clippy --all-targets
```

`cargo test` runs every case of the format, and the built program against a local server.

Clients share no code. They read and write the same project files and pass the same test cases, so a collection made with one works in all of them. The other repositories are on the [page of PingPong](https://github.com/play-pingpong).
