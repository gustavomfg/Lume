# Project health

"Saúde do projeto" (Revisar, the pulse in the top bar) applies fixed rules to what Lume already holds of an authorized project
and shows what they found, with the evidence. The person starts each evaluation. Nothing is sent to a provider, no command
runs, and there is no grade: the data does not support one, so the `score` of every category is stored as null.

## Parts

| Part | Where |
|---|---|
| Rules | `lume_core::health_rules` |
| Contracts of the window, identity of a state, change between evaluations | `lume_core::project_health` |
| Stored shapes | `lume_core::engineering_intelligence` |
| Bounds | `lume_core::limits::project_health`, `limits::engineering_intelligence` |
| Facts, evaluation, report and commands | `crates/lume-app/src/project_health.rs` |
| Save as one unit | `lume_db::health_store`, `repositories::engineering_intelligence` |
| Tables | `engineering_signals`, `engineering_health_snapshots`, `engineering_insights` |
| Panel | `crates/lume-ui/src/health_panel.rs` |

## What an evaluation reads

- The project index: the files with their sizes, the exclusions, and the last run. Sensitive exclusions are dropped first.
- The 200 most recently updated suggestions of the project.
- The last validation run of each kind that passed or failed. A cancelled, blocked or running one says nothing.
- A listing of the project (names, sizes, times), with the exclusion rules of the index. It is compared with the index and with
  the time of the validation runs, to know what is stale. No file is opened, except the `.gitignore` files.

An evaluation is refused while the project is being indexed.

## What a check may conclude

| Basis | Meaning |
|---|---|
| Concluded | The data is complete and current. |
| Limited | The data supports a problem that was found, but not that there is none. |
| No data | Nothing was recorded. The text starts with "Sem dados". |

A category is `assessed` when all its checks concluded, `not-assessed` when none had data, and `partial` otherwise. Since
suggestions never conclude, a category that counts them is at most `partial`. An assessed category with no signal means that
these checks found nothing, not that the project is healthy.

The index is reliable when its last run completed and reached every file, no indexed file was added, changed or removed since,
and its evidence was not marked stale. Otherwise its checks are limited, its signals are marked stale and lose 30 points of
confidence. That something is missing is a signal only when the listing is complete and no file was added after it.

Confidence is the quality of the evidence, fixed per rule. It is not a probability, and not a model's confidence.

## Rules (policy version 3)

| Signal | Category | Severity | Found when | No data when |
|---|---|---|---|---|
| `index-outdated` | Developer experience | info | the index is not reliable | not indexed |
| `index-failures` | Developer experience | low | a file could not be read by the index | not indexed |
| `large-source-files` | Architecture | low | a source file is over 100 KiB, or was left out of the index by its size | no source file |
| `tests-missing` | Testing | medium | no known test name or folder, and no `cfg(test)` in the text | no code file (HTML, CSS, SQL and shell scripts do not count) |
| `readme-missing` | Documentation | low | no README at the root | not indexed |
| `license-missing` | Documentation | info | no LICENSE, LICENCE, COPYING or UNLICENSE at the root, nor a LICENSES folder | not indexed |
| `ci-missing` | Release | low | no file of a known CI service | not indexed |
| `lock-missing` | Dependencies | low | `Cargo.toml`, `package.json`, `go.mod`, `composer.json`, `Gemfile` or `pubspec.yaml` without a lock in its folder or above | none of these manifests |
| `validation-failed-test`, `-build` | Testing, Release | high | the last run failed | no run that passed or failed |
| `validation-failed-typecheck`, `-lint` | Developer experience | medium | the last run failed | no run that passed or failed |
| `validation-failed-smoke` | Testing | high | the last run failed | the check is left out when there is no run |
| `open-suggestions-<category>` | see below | the highest one | a high or critical suggestion is new, in analysis, accepted or deferred | no suggestion of the category |

Suggestions count in: architecture and cleanup, Architecture; testing and bug, Testing; security, Security; documentation,
Documentation; dependency, Dependencies; performance, Performance; accessibility, Developer experience.

A passed run is limited when a project file changed after it started. `pyproject.toml` and `requirements.txt` are not checked
for a lock: the first often holds only settings, and the second may pin its versions.

A change to what a rule concludes must change `POLICY_VERSION`. Evaluations of two versions are not compared, and signals of an
older version are resolved.

## Signals, evaluations and insights

- A signal has one row per rule and project. It is resolved only when the data shows that it is gone. Otherwise it stays open,
  and the panel says that the last evaluation could not confirm it.
- An evaluation with the same state as the last one is not stored again. A state that returns after another one is stored as a
  new evaluation. The panel shows the last evaluation, the change since the previous one and the last 10.
- The panel says when the index, the validation runs or the serious open suggestions are newer than the evaluation. It does not
  list the project to do so, so an edited file is noticed only by the next evaluation.
- An insight joins two or more signals and suggests a first step. The three are: a failed validation with serious suggestions
  open; no tests and no CI; no tests and very large files. An insight is resolved when one of its signals is, or by the person.
  One the person resolved opens again only after its problem went away and came back.
