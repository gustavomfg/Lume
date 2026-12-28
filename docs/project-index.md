# Project index

"Índice do projeto" (Revisar, the magnifier in the top bar) keeps a local index of an authorized project and searches it.
The person starts each run. Nothing is sent to a provider.

## Parts

| Part | Where |
|---|---|
| Contracts of the window and the shell | `lume_core::project_index` |
| Symbol scanner | `lume_core::symbol_scan` |
| Language, text units, stack, excerpt | `lume_core::project_scan` |
| Bounds | `lume_core::limits::project_index` |
| Run, search and commands | `crates/lume-app/src/project_index.rs` |
| Tables | `project_index_*`, `project_stack_evidence`, `semantic_index_runs`, `semantic_units` |
| Panel | `crates/lume-ui/src/index_panel.rs` |

## What a run does

1. Lists the project as the chat's context does: no link followed, the `.gitignore` files and the dependency and build folders
   left out, sensitive names blocked. Lock files, generated and binary files, and files past the bounds are left out too.
2. Removes from the index the files that are gone or are now left out, and records the exclusions. An exclusion keeps the path
   and the reason, never the content. This includes the path of a sensitive file, which the window shows only as a count.
3. Reads the other files outside the store's lock and saves them in batches. A file with the same size, times and mode is not
   read. A file with the same SHA-256 is not analysed.
4. Records the stack from the manifests and the languages from the file extensions.

One run goes on at a time. It ends `completed`, `cancelled` or `failed`. The batches saved before a cancel stay. A run cut by the
end of the application is recorded the next time the store opens (`operation_recovery`).

A change to what the scanner or the text units produce must change `SCANNER_VERSION`, so that unchanged files are analysed again.

## What the search is

- **Symbols**: a part of the name, without case. The scanner reads Rust, TypeScript, JavaScript and Python line by line. It is
  a heuristic: it can miss a declaration, or take a line of a multi-line string for one. The end of a body is not known.
- **Text**: the FTS5 index of `semantic_units`. Every word must be in the same unit of up to 40 lines, whole, without case or
  accents. The units are stored as `lexical-only`: there are no embeddings, and the search does not compare meaning.

The database holds the text of the indexed files. It lives in the data folder, with its restrictive permissions, and removing the
project from Lume removes its index.
