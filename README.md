<a href="https://www.playpingpong.app/"><img src="https://www.playpingpong.app/logo.png" alt="PingPong" width="96" height="96"></a>

# PingPong CLI

**Your API tests, on every commit.** `pingpong` runs the test suites of your project in a terminal and in CI/CD. One command says whether your API still works, and one exit code stops the pipeline when it doesn't.

[![Newest version](https://img.shields.io/github/v/release/play-pingpong/pingpong-cli?label=version)](https://github.com/play-pingpong/pingpong-cli/releases/latest)
[![License: MIT](https://img.shields.io/badge/License-MIT-yellow.svg)](LICENSE)

## Why PingPong

PingPong is part of building an API, from day one. It isn't one more testing tool that comes in when the work is done.

Usually, the same knowledge about an API is written down again and again: as a request someone tries out, as a shared collection, as a test, as a script for CI and as documentation. The copies drift apart, and nobody knows which one is right. With PingPong, the first request you try while writing an endpoint **becomes** the test that protects it, the collection your team shares and the check that runs before every release. It is all kept as plain text in your project, so it grows with your API.

[Read the whole story](https://github.com/play-pingpong) and see how a project develops from the first request to CI.

## What the command line adds

You build requests, checks and test suites in the [web app](https://www.playpingpong.app/table/) while you write your API. The command line is what makes them work for you every day:

- **In your pipeline** it runs all suites before a release, so a broken API doesn't get out.
- **In your terminal** it answers "did I break something?" without leaving your editor.
- **In your scripts** it sends requests, picks values out of responses and passes them on.

It reads the same project folder as the app and gives the same results, because both have to pass the same [test cases](https://github.com/play-pingpong/pingpong-format). It is a single program and needs no runtime such as Node.js.

## Installation

**macOS**, with [Homebrew](https://brew.sh):

```bash
brew install 0xdps/packages/pingpong
```

**Linux and macOS**, with the install script. It checks the download and doesn't need `sudo`:

```bash
curl -fsSL https://github.com/play-pingpong/pingpong-cli/releases/latest/download/install.sh | sh
```

**Windows**, with [Scoop](https://scoop.sh):

```powershell
scoop bucket add 0xdps https://github.com/0xdps/scoop-bucket
scoop install pingpong
```

**Debian and Ubuntu**, with updates through `apt`:

```bash
sudo mkdir -p /etc/apt/keyrings
sudo curl -fsSL https://play-pingpong.github.io/pingpong-cli/pingpong.asc -o /etc/apt/keyrings/pingpong.asc
echo "deb [signed-by=/etc/apt/keyrings/pingpong.asc] https://play-pingpong.github.io/pingpong-cli stable main" | sudo tee /etc/apt/sources.list.d/pingpong.list
sudo apt update && sudo apt install pingpong
```

**Docker**, with your project in the current folder:

```bash
docker run --rm -v "$PWD:/work" ghcr.io/play-pingpong/pingpong run my-api
```

In **GitHub Actions**, use the [action](#using-it-in-ci).

To update, run the install script again, or use `brew upgrade`, `scoop update pingpong` or `apt upgrade`.

### Downloading a file

All files are at the [newest release](https://github.com/play-pingpong/pingpong-cli/releases/latest). The ones with `x64` are for Intel and AMD, and the ones with `arm64` for ARM and Apple chips.

| System | File | Install it with |
|---|---|---|
| Fedora, Red Hat | `.rpm` | `sudo dnf install ./pingpong-linux-x64.rpm` |
| Alpine | `.apk` | `apk add --allow-untrusted pingpong-linux-x64.apk` |
| Arch | `.pkg.tar.zst` | `sudo pacman -U pingpong-linux-x64.pkg.tar.zst` |
| Any Linux, macOS | `.tar.gz` | Unpack it, and move `pingpong` into a folder of your `PATH` |
| Windows | `.zip` | Unpack it, and move `pingpong.exe` into a folder of your `PATH` |

**On a Mac,** macOS blocks the program when you downloaded it with a browser, because it isn't signed with an Apple account. Allow it once with `xattr -d com.apple.quarantine pingpong`. With Homebrew or the install script, you don't need this.

To build the program yourself, see [DEVELOPMENT.md](DEVELOPMENT.md).

## Get started

**Run a project.** In the web app, choose **Export** in the menu of a collection, and unpack the file into your repository, for example as `my-api`. Then run it:

```bash
pingpong run my-api
```

**Or start with a single request.** [LeMock](https://www.lemock.dev) is a free API for practicing:

```bash
pingpong send GET https://api.lemock.dev/users/1 --assert "status == 200" "body.id == 1"
```

**Or paste a curl command.** Most documentation shows its examples for curl. Put `pingpong` in front of one, and it runs as it is:

```bash
pingpong curl -X POST https://api.example.com/users -H "Accept: application/json" -d "name=Ann"
```

## Contents

[Running a project](#running-a-project) · [Sending a request](#sending-a-request) · [Using curl commands](#using-curl-commands) · [Checks](#checks) · [Environments](#environments) · [Cookies and history](#cookies-and-history) · [Collections](#collections) · [Load tests](#load-tests) · [Settings](#settings) · [Stored data](#stored-data) · [Exit codes](#exit-codes) · [Limitations](#limitations)

## Running a project

A project is a folder with one text file for each request, described in the [project format](https://github.com/play-pingpong/pingpong-format). The web app creates one when you export a collection.

```bash
pingpong run my-api                                # all suites
pingpong run my-api suites/smoke.suite.yaml        # one suite
pingpong run my-api --env staging                  # with environments/staging.yml
pingpong run my-api users/login.yml                # one request
pingpong run my-api users                          # the requests of one folder
```

```
Smoke (dev)
  ✓ users/login.yml 200, 31 ms
      ✓ res.status eq 200
  ✗ users/profile.yml 200, 12 ms
      ✗ res.body.name eq Ada, found "Bob"

2 requests: 1 passed, 1 failed
```

- **Without a suite** in the project, all its requests run in the order the web app shows them. One that doesn't check its status then needs a 2xx. The same goes for one request or one folder that you name.
- **Secrets** are never in the project. Set them as environment variables: `PINGPONG_SECRET_password` for the secret `password`. Write `_` for a `-` or `.` in the name. When one is missing or empty, the request isn't sent, and the result says which.
- **A failed check** shows the value it found. Keep that in mind for checks on tokens when others can read the log.
- **A file with a mistake** is an error. An unknown field is one too, so a misspelled `assertions` can't be left out quietly. Your own fields that start with `x-` are fine. Requests end in `.yml`, so a `.yaml` file with a request in it is an error. When suites run, a broken request that no suite uses is only a note.
- **Links** are only followed to files inside the project folder. A link to a folder, or to a file outside, is an error.
- **Redirects** to another server only take the headers `Accept`, `Accept-Language`, `Content-Type` and `User-Agent` with them. All others can hold a key or a login.
- **An answer** can have at most 100 MB, also after unpacking it.

| Option | What it does |
|---|---|
| `-e`, `--env <name>` | The environment to use instead of the suite's own |
| `--json` | Prints the results for other programs, see [JSON output](#json-output) |
| `--junit <file>` | Also writes the results to a JUnit XML file, see [Using it in CI](#using-it-in-ci) |
| `--data <file>` | Runs everything once for each row of a CSV or JSON file, see [Data files](#data-files) |
| `--cacert`, `--cert`, `--key` | [Certificates](#certificates) of your own |

### Data files

A data file runs the same tests with different values. Each column is a [variable](https://github.com/play-pingpong/pingpong-format/blob/trunk/SPECIFICATION.md#variables), and each row is one round:

```csv
email,expected
ann@example.com,200
nobody@example.com,404
```

```bash
pingpong run my-api --data users.csv
```

- The file is CSV with the names in its first line, or a JSON list of objects. The fields of a CSV file can be separated by `,`, `;` or a tab.
- A value from the file comes first, before the variables of the project. Text is used as it is, also when it looks like `{{name}}`.
- Each round starts without cookies and saved values. A failed round doesn't stop the next one.
- The output and the JUnit file say which row a result belongs to. There is no limit on the number of rows.

### OAuth 2.0

A request can use OAuth 2.0 with the flow `client_credentials`. The program asks for a token, and uses it again until it ends. Keep the client secret in a [secret variable](#running-a-project). Flows that need a browser to sign in, such as `authorization_code`, are an error.

### Certificates

Some servers have a certificate that only your company trusts, or ask for one from you. `run`, `send`, `load`, `collection:run` and `curl` take these options. All files are in PEM form.

| Option | What it does |
|---|---|
| `--cacert <file>` | Trusts the certificates in this file, in addition to the usual ones |
| `--cert <file>` | Your own certificate |
| `--key <file>` | Its key. Without it, the key is read from the file of `--cert`. A key with a password isn't supported. |

### Several collections in one project

A project can hold several collections, and environments that all of them share. Its folder has a `workspace.yml` then. The web app exports one from the project menu at the top. You run it in the same way:

```bash
pingpong run orbit-store --env staging                        # all collections
pingpong run orbit-store collections/store-api                # one collection
pingpong run orbit-store collections/store-api/suites/smoke.suite.yaml
```

The collections run in the order in which `workspace.yml` lists them, and you get one result for all of them. If one collection is broken, that is an error, but the others still run.

The environment you choose can be one that the project shares, one of a collection, or both. If both have an environment with this name, the values of the collection come first. When neither has it, the collection is reported as an error and nothing is sent.

### Using it in CI

The program ends with an [exit code](#exit-codes) other than 0 as soon as something fails, so the job stops. In GitHub Actions:

```yaml
- uses: play-pingpong/pingpong-cli@v1
- run: pingpong run my-api --env staging
  env:
    PINGPONG_SECRET_password: ${{ secrets.API_PASSWORD }}
```

`v1` is the newest version that starts with 1. To stay on one version, write `pingpong-cli@v1.0.0`. In other pipelines, use the [install script or the Docker image](#installation).

**To see the results in your CI system,** write them to a JUnit XML file. GitHub, GitLab and Jenkins can read it. In GitLab:

```yaml
api-tests:
  image:
    name: ghcr.io/play-pingpong/pingpong
    entrypoint: [""]
  script:
    - pingpong run my-api --junit results.xml
  artifacts:
    when: always
    reports:
      junit: results.xml
```

The file has one test suite for each suite and one test case for each request. It says which checks failed and what they expected. It doesn't have the values they found, because these can be secret. It is also written when something fails.

### JSON output

With `--json`, `pingpong run` prints one line for each suite, so that other programs can read the results. Messages about anything that couldn't run at all go to stderr, and the [exit code](#exit-codes) is the same as without `--json`. This is one line, written over several here:

```json
{
  "suite": "Smoke",
  "environment": "dev",
  "passed": false,
  "steps": [
    {
      "request": "users/login.yml",
      "outcome": "passed",
      "status": 200,
      "responseTime": 31,
      "assertions": [{ "expression": "res.status", "operator": "eq", "value": "200", "passed": true }],
      "extracted": ["token"]
    },
    { "request": "users/profile.yml", "outcome": "error", "error": "Unknown variable {{id}}" },
    { "request": "users/logout.yml", "outcome": "skipped" }
  ]
}
```

| Field | Meaning |
|---|---|
| `suite` | The name of the suite, or of the collection when it has no suites |
| `environment` | The environment that was used. It is missing when there was none. |
| `collection` | The folder of the collection. Only a project with a `workspace.yml` has it. |
| `round` | The number of the row, starting at 1. Only `--data` has it. |
| `passed` | Whether every step passed |
| `outcome` | `passed`, `failed` when a check failed, `error` when the request couldn't be sent or a value was missing, or `skipped` when an earlier step stopped the suite |
| `status`, `responseTime` | The status, and the time in milliseconds. They are missing when there was no answer. |
| `assertions` | The checks as they are written in the project, and whether each one passed |
| `extracted` | The names of the values that were saved for later steps. The values themselves are never printed, because they can be secret. |
| `error` | What went wrong, in words. The wording can change, so don't compare it. |

New fields can be added in later versions. The ones above keep their names and meaning.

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
| `--no-redirect` | Shows a redirect instead of following it. A redirect to another server only takes the headers `Accept`, `Accept-Language`, `Content-Type` and `User-Agent` with it. |
| `--cacert`, `--cert`, `--key` | [Certificates](#certificates) of your own |
| `--no-body` | Doesn't print the body |
| `--show-headers` | Also prints the headers of the answer |
| `--no-cookies` | Sends no [cookies](#cookies-and-history) and keeps none |
| `--no-save` | Doesn't keep the request in the [history](#cookies-and-history), nor the values of `--extract` |

`-H`, `-f`, `-a` and `-e` take everything up to the next option, so write the method and the url first.

The answer goes to stdout, and its status and the checks go to stderr, so `pingpong send GET <url> | jq` works.

### Step by step

If you don't want to write a request in one line, let the program ask you for its parts:

```bash
pingpong request
```

It asks for the method, the url, the headers and the body one after another. If something can't be right, such as a header without a colon, it says why and asks again. Then it sends the request in the same way as `send`, with your variables and cookies, and adds it to the history.

## Using curl commands

You don't have to translate the examples in the documentation of an API. Copy the whole curl command, type `pingpong` and a space, and paste it:

```bash
pingpong curl https://api.lemock.dev/users/1
```

This also works for commands over several lines, and for the ones that a browser copies with **Copy as cURL**.

The request is the one that curl would send. For example, `-d` sends a form unless a header says something else, and a redirect is only followed with `-L`. In a terminal, a JSON answer is shown in a readable way, and the request is added to your [history](#cookies-and-history). With `-L`, a redirect to another server only takes the headers `Accept`, `Accept-Language`, `Content-Type` and `User-Agent` with it, so your keys stay where you sent them. Your saved cookies and environments aren't used, because the command should do the same for everybody.

These options work:

| What for | Options |
|---|---|
| Request | `-X`, `-H`, `-A`, `-e`, `-b "name=value"`, `-u name:password`, `--oauth2-bearer`, `--url` |
| Data | `-d`, `--data-raw`, `--data-binary`, `--data-urlencode`, `--json`, `-G`, `-F`, `--form-string`, `-T` |
| Connection | `-L`, `--max-redirs`, `-m`, `-x`, `-k`, `--compressed`, `--cacert`, `-E`, `--cert`, `--key` |
| Output | `-i`, `-I`, `-o`, `-O`, `-s`, `-v`, `-f`, `--fail-with-body` |

A few others, such as `-S`, `--http2` or `--retry`, are accepted and have no effect. If a command has an option that isn't supported, `pingpong` names it and sends nothing. The same happens when the url still has a placeholder such as `{id}` in it.

With `-k`, any certificate is accepted, as in curl. Only use it for servers that are yours.

## Checks

```bash
pingpong send GET https://api.lemock.dev/users/1 -a "status == 200" "time < 2000" "body.id == 1" "body.email exists"
```

| Check | Reads |
|---|---|
| `status`, `time` | The status, and the time in milliseconds. Compare them with `==` `!=` `<` `<=` `>` `>=`. |
| `header.content-type` | A header, with the value in quotes: `header.content-type contains "json"` |
| `body.user.name`, `body.items[0].id`, `body.items.length` | A value in a JSON answer |

Besides the comparisons, headers and values also have `contains`, `startsWith`, `endsWith` and `exists`. Projects have [their own](https://github.com/play-pingpong/pingpong-format/blob/trunk/SPECIFICATION.md#assertions), which are stricter: there, the text `"7"` isn't equal to the number 7.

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

`collection:run` uses the environment in use, or another one with `--env <name>`. With `--file` it takes a file instead of a name. Such a file can come from someone else, so it only gets an environment that you name with `--env`. `collection:import` shows which servers the requests go to and which variables they use. Have a look before you run them. It stops at the first request that fails. The requests of a run share cookies and extracted values, and nothing of it is kept afterwards. Answers are printed so that they are safe in a log. To get one exactly as it came, use `send`.

To share requests with others or with the web app, use a [project](#running-a-project).

## Load tests

A load test shows how your API behaves when many people use it at the same time. Only run it against servers that are yours, or where you have permission.

```bash
pingpong load http://localhost:3000/users -n 500 -c 20         # 500 requests from 20 users
pingpong load http://localhost:3000/users -t 60 --rate 50      # one minute, at most 50 per second
pingpong collection:run shop --load -n 100 -c 10               # a whole collection, 100 times
```

```
500 requests in 6.4 s, 78.1 per second, 21.3 KB per second
3 failed (0.6%)

Fastest 31 ms, average 48 ms, slowest 210 ms
50% within 45 ms, 95% within 90 ms, 99% within 180 ms

200: 497
503: 3

What failed:
  3x 503 Service Unavailable
```

| Option | What it does |
|---|---|
| `-n`, `--requests <count>` | How many requests to send. The default is 100, or no limit with `--duration`. |
| `-c`, `--concurrency <count>` | How many users send at the same time. The default is 10. Each one waits for an answer before sending again. |
| `-t`, `--duration <seconds>` | Stops sending after this time |
| `-r`, `--ramp-up <seconds>` | Starts the users one after another over this time |
| `--rate <count>` | The most requests to send in a second |
| `-m`, `-H`, `-d`, `--timeout` | The method, headers, body and timeout, as in `send` |
| `-o`, `--output <file>` | Writes the results to a file as JSON |
| `-q`, `--quiet` | Prints nothing. The exit code still says whether a request failed. |

A request fails when there is no answer, or one with a status of 400 or more.

With `collection:run --load`, `-n` is how often the collection runs (10 by default), `-c` is 5 by default, and `-d` is the duration. Each run is somebody new: it starts without cookies and extracted values, and ends at the first failure. If a request has checks, they decide whether it failed, and not its status.

## Settings

`config` prints all settings, `config --get <key>` prints one, and `config --set <key>=<value>` changes one.

| Setting | Default | What it does |
|---|---|---|
| `defaultTimeout` | 30000 | Milliseconds that `send` waits for an answer |
| `maxHistoryItems` | 100 | How many requests the history keeps |
| `autoSaveHistory` | true | Whether `send` adds to the history |

## Stored data

Environments, cookies, history, collections and settings are files in `~/.config/pingpong`. Only you can read them, but they aren't encrypted, and the history has headers and bodies as they were sent, with tokens and passwords. Use `--no-save` for requests that shouldn't be written down. Files that you export get the usual permissions of new files, so others on the computer may be able to read them.

## Exit codes

| Code | Meaning |
|---|---|
| 0 | `send` got an answer, whatever its status, and no check failed. `run` passed everything. In a load test, no request failed. |
| 1 | A failed check, no answer, a part of the answer that isn't there, an unknown variable, something unsupported, or nothing to run |
| 2 | The command itself is wrong |

## Limitations

These things don't work yet:

- **OAuth 2.0:** only the flow `client_credentials` works. Flows that need a browser to sign in are reported as an error.
- **Certificates:** a key with a password isn't supported, and neither are the certificate settings inside a project.

## The PingPong family

Every product can be used on its own. The web app, the command line and Core all work with the same projects.

| Product | Use it to | Status |
|---|---|---|
| [**Web app**](https://www.playpingpong.app/table/) | Build requests, collections and test suites, run them, and see why something failed | Available |
| [**Browser extension**](https://github.com/play-pingpong/pingpong-extension) | Let the web app reach servers that don't allow requests from web pages | Available for [Chrome](https://chromewebstore.google.com/detail/pingpong-api-testing-tool/gbabdmkdmcdoiniobiijnlkamaplleaa) and [Firefox](https://addons.mozilla.org/firefox/addon/pingpong-api-testing-tool/), in review for Safari |
| [**Core**](https://www.npmjs.com/package/@pingpong-js/core) | Run projects from your own JavaScript code | Available |
| [**Fetch**](https://www.npmjs.com/package/@pingpong-js/fetch) | Call APIs from your application | Available |
| [**Project format**](https://github.com/play-pingpong/pingpong-format) | Understand the files of a project, or build a tool of your own | Available |

## Help and development

- **Questions and problems:** the [support page](https://www.playpingpong.app/support) helps with common ones and says how to reach us.
- **Bugs and ideas:** open an [issue](https://github.com/play-pingpong/pingpong-cli/issues).
- **Working on the code:** [DEVELOPMENT.md](DEVELOPMENT.md) explains the setup, the structure and the tests. The [contributing guide](https://github.com/play-pingpong/.github/blob/trunk/CONTRIBUTING.md) applies to all PingPong projects.
- **Security problems:** please report them [privately](https://github.com/play-pingpong/.github/blob/trunk/SECURITY.md).

## License

[MIT](LICENSE). PingPong is a product of [0xlabs.space](https://www.0xlabs.space), developed by [0xdps](https://www.dps.codes/).
