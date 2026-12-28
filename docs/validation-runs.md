# Validation runs

"Validar" (Construir) runs the checks a project already has: its compiler, its linter, its tests. This is the only place where
Lume starts a process. The person starts each run and confirms the exact command every time.

**A run is not isolated.** It executes the project's own code (build scripts, macros, npm scripts, tests, configuration files of
the tools) with the permissions of the person. That code can read and delete files, use the network and start programs. The
confirmation says so. The rules below limit what Lume hands over and what it leaves behind; they do not limit the project's code.

## Parts

| Part | Where |
|---|---|
| Fixed list of checks, detection, contracts of the window | `lume_core::validation_checks` |
| Cleaning, redaction and bounds of the output | `lume_core::process_output` |
| Bounds | `lume_core::limits::validation_run` |
| Process: program, environment, group, end | `crates/lume-app/src/validation_process.rs` |
| Service and commands | `crates/lume-app/src/project_validation.rs` |
| Records | `crates/lume-db/src/validation_store.rs` |
| Area and notice | `crates/lume-ui/src/validation_panel.rs` |

## Which checks

| Identifier | Command | Offered when the root of the project has |
|---|---|---|
| `cargo-check`, `cargo-test`, `cargo-clippy` | `cargo check`, `cargo test`, `cargo clippy` | `Cargo.toml` |
| `npm-test`, `npm-lint`, `npm-build`, `npm-typecheck` | `npm run <script>` | that script in `package.json` (the placeholder of `npm init` does not count) |
| `pytest` | `pytest` | `pytest.ini`, or a pytest section in `pyproject.toml`, `setup.cfg` or `tox.ini` |

A new check is a new line in the list, reviewed as code. A manifest is a regular file of up to 256 KiB; a link is not read. The
window shows the text of an npm script, so the person sees what `npm run` will execute. npm also runs the `pre` and `post`
scripts of the same name, which are not shown.

## Commands

| Command | Input | Reply |
|---|---|---|
| `validation_overview` | `{ workspace }` | the checks, the run that is going on, the latest 10 runs |
| `validation_start` | `{ workspace, check }` and a channel | nothing; the channel carries one event when the run ends |
| `validation_cancel` | none | nothing |
| `operations_interrupted` | none | what this start of Lume found interrupted |

The project must be authorized. `check` is an identifier of the list. Any other field (a command, an argument, a folder, an
environment) is refused. The manifests are read again at the start, so a check that is no longer offered is refused.

The confirmation is a step of the window, like the approval of a file change. The shell does not ask a second time: code that
controlled the window could start one of the listed checks of an authorized project, and nothing else. No answer of a model, no
suggestion and no agent reaches `validation_start`.

## The process

- **Program**: looked for in the absolute folders of `PATH`, then in the `bin` folder of Cargo. A folder inside the project, a file
  that is a link into the project and a relative folder are skipped. The process receives the same filtered `PATH`.
- **Arguments**: fixed, with no shell in between. npm itself uses a shell to run the scripts of the project.
- **Environment**: `HOME`, `USER`, `LOGNAME`, `LANG`, `LC_ALL`, `LC_CTYPE`, `TZ`, `TMPDIR`, `CARGO_HOME` and `RUSTUP_HOME` when they
  exist, the filtered `PATH`, and `CI=true`, `NO_COLOR=1`, `CARGO_TERM_COLOR=never`, `TERM=dumb`. No variable of Lume, no proxy
  and no credential. The files under `HOME` stay readable, `~/.npmrc` included.
- **Folder**: the canonical root of the project. **Input**: none.
- **Group**: the process starts its own process group. The group gets SIGKILL when the process ends, on a cancel, after 15 minutes,
  when the project is removed from Lume and when Lume closes. SIGTERM, SIGINT and SIGHUP to Lume end it too. The first process is
  reaped only after the signal, so the signal cannot reach another process with a reused identifier.
- **One at a time**, over all projects. A backup is not imported while a check runs.

What this does not cover:

- A process that leaves the group on purpose (`setsid`, a daemon, a service manager) keeps running.
- When Lume itself gets SIGKILL or the machine loses power, a check may keep running until it ends.
- Windows needs a job object to end a process tree. Lume does not have one yet, so there it says that no check can run.

## The output

The output is untrusted. The output and the errors are read together. Each line loses its terminal sequences, control characters
and invisible or direction characters. A private key block is hidden. The credential rules of the log redaction
(`log_redaction`) run next, so a message such as `error: 'name'` stays, with two more rules: `NAME_TOKEN=value` and the user of
an address. The redaction knows shapes of secrets: a password printed alone in a line is kept in the database and shown.

Lume keeps the first 12 KiB and the last 36 KiB, with the number of lines left out, and at most 8 KiB of a line. The bound holds in
memory while the process runs. The latest 20 runs of a project keep their output. The window draws it as text.

## The records

A start writes, in one transaction: an execution (`validating`), its command (`running`), the validation run (`running`) and the link
between them. An end updates them, with an error record when there is one.

| How it ended | Validation run | Command | Execution |
|---|---|---|---|
| exit code 0 | `passed` | `passed` | `completed` |
| another code, a signal, the time limit | `failed` | `failed` | `failed` |
| a cancel, the close of Lume | `cancelled` | `cancelled` | `cancelled` |
| the process could not start | `blocked` | `failed` | `failed` |

The schema asks for a conversation in every execution. Each project has one, "Validações do projeto", that only holds its checks;
it has no message and Conversas does not list it.

A run is not tied to the changes that were approved before it. Approved changes live in a journal file, and the link of the schema
points to the `changes` table, which nothing writes yet. The link only says `after-decision`: the check read the files as they were.

## After an interruption

When the store opens, `operation_recovery` marks what was running as failed. The window shows a closed notice with what this start
found: checks and index runs, each one once. The notice does not come back on the next start; the run stays in the list. Nothing is
repeated or undone.
