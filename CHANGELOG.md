# Changelog

This file lists what changes for the people who use PingPong CLI. The versions follow [Semantic Versioning](https://semver.org): your scripts and pipelines keep working until the first number changes. That includes the exit codes and the output of `pingpong run --json`.

## 1.1.0 (not released)

### New

- `pingpong run --junit <file>` writes the results to a JUnit XML file for GitHub, GitLab and Jenkins.
- `pingpong run --data <file>` runs everything once for each row of a CSV or JSON file.
- `pingpong run` also takes one request, or a folder of requests.
- OAuth 2.0 with the flow `client_credentials` works.
- `--cacert`, `--cert` and `--key` for servers with a certificate of your company, or that ask for yours. They work in `run`, `send`, `load`, `collection:run` and `curl`.

### Safer

- A redirect to another server only takes the headers `Accept`, `Accept-Language`, `Content-Type` and `User-Agent` with it. API keys and other headers stay behind.
- Extracted values are no longer printed, only their names.
- `collection:run --file` uses no environment unless you give `--env`. `collection:import` shows where the requests go and which variables they use.
- Links that lead out of a project folder, and links to folders, are no longer followed or skipped quietly. They are errors.
- An answer larger than 100 MB is an error. So are variables that would grow past 10 million characters or 100 levels.
- Names and messages from files and servers can't send codes to your terminal or commands to GitHub Actions, and neither can the answers that `collection:run` prints.

### Stricter projects

These can make a run fail that passed before:

- An unknown field at the top of a request file or in its `runtime` is an error, such as `asserts` instead of `assertions`. Fields that start with `x-` are fine.
- A `.yaml` file with a request in it is an error, because requests end in `.yml`.

## 1.0.2 (2026-12-27)

- An empty secret counts as missing. Before, the request was sent without its token, for example when the name of a secret is wrong in GitHub Actions.

## 1.0.1 (2026-12-26)

- While you wait for an answer, the terminal shows that something is happening and for how long. In a project, it also says which request is on its way. Pipes, CI and `pingpong curl -s` don't get it.

## 1.0.0 (2026-12-26)

The first release.

### Projects

- `pingpong run` runs the test suites of a project, or all collections of a workspace, on your computer or in a pipeline. It gives the same results as the web app.
- It ends with an exit code other than 0 as soon as something fails: a check, an unknown variable, something that isn't supported, or a server that doesn't answer.
- Secrets come from environment variables, so they are never in the project.
- `--json` gives the results to other programs.

### Requests

- `pingpong send` sends a request, with checks, file uploads, a proxy, and values that you keep for the next command.
- `pingpong curl` runs a curl command as it is, so you can paste the examples from the documentation of an API.
- `pingpong request` asks for the parts of a request one by one.
- `pingpong load` shows how a server behaves when many people use it at the same time.

### On your computer

- Environments, collections, cookies, a history and settings are kept between commands. Only you can read them.
- It is a single program for Linux, macOS and Windows, and needs nothing else.

### Known limits

- Requests that use OAuth 2.0 are reported as an error.
- Servers whose certificate only your company trusts can't be reached.
