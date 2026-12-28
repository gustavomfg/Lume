# Status and security reviews

Each section records a change that crossed a trust boundary or changed behaviour: what changed, what was checked and what
was not. Newest first at the top, then in order of date. Names are the current ones.

## One identity and a new database (2026-12-23) [security-review]

- **Identity.** The application, its crates, binary, installers, data folder, vault, log and block names are `lume`. The
  application identifier is `io.github.gustavomfg.lume`, and so is the prefix of the credential service. The purpose string
  authenticated with the vault document is `lume/provider-credentials`.
- **Consequence.** An installed 0.1.0 is another application to the operating system: Lume installs beside it, starts with an
  empty data folder, and asks for the provider key again. The old data, vault and master key are not read, converted or
  deleted.
- **Unchanged.** The updater's public key, endpoint and `requireSignedVersion`; the Content-Security-Policy; the commands and
  their grants; the vault's cipher, order of writes and file checks.
- **Database.** The schema starts at version 1, in one strict file ([database.md](database.md)). A file without the Lume mark
  is refused untouched. The import of backups written by the earlier formats is gone, and a row without its parent now
  refuses the whole import; before, it was dropped.
- **Removed.** The C++ rollback worker, which nothing built or started, and the migration of an earlier product's data folder.
- **Checked:** `cargo test --workspace`, clippy (native and WebAssembly), `npm test`, `check:csp` and `check:ui` on Linux. Not
  checked: installers of the new name, Windows and macOS, and a real provider call.

## Suggestions restored: analysis and generated change (2026-11-24) [security-review]

- `suggestions_analyze` passes the chat's checks (switch, authorized project, consent, OpenRouter model, key), sends the
  chat's context (sensitive and ignored files excluded, caps kept) and runs on the chat's `ChatControl`
  (`provider_chat_cancel` stops it). The reply never reaches the window; only a character count does.
- The reply is untrusted: `lume_core::suggestion_analysis::read_reply` refuses a missing, invalid or truncated snapshot (nothing
  stored), keeps at most 10 suggestions, discards one over a bound or with a repeated identity, and drops any affected file
  that fails `check_relative_path`, is sensitive or is ignored. Storage is the existing reconciliation (schema unchanged).
- `suggestions_status` only changes the status. `suggestion_generate_change` requires an accepted suggestion, reads its
  affected files through `resolve_target`/`read_base`, and records only blocks for those files as pending changes through
  the existing journal; nothing is written to the project before approval in Construir.
- `suggestions_list` reads a project's suggestions (every status, at most 200) after the authorization check.
- Interface: Revisar has the tabs Conversa and Sugestões. Model text is shown as text (affected files never as links;
  reasoning and proposed changes through `markdown.rs`). Checked in Chromium with a mocked shell, light and dark: no page
  error, no link, image or script in the tab, filter and failure states shown. Not checked in a real window.

## Chat findings saved in Sugestões (2026-11-24) [security-review]

- While "Salvar achados do chat em Sugestões" is on (default; `chatFindingsEnabled`, `provider_chat_set_findings`), the chat's
  instructions ask for a `lume-suggestions` block only for a concrete problem. The shell reads it from the complete
  answer only (a failed or cancelled answer saves nothing) with `read_findings`: the analysis validator, at most 5, bounds,
  affected files confined to the project, duplicates by identity; an invalid block saves nothing. Storage is the existing
  reconciliation, so a new finding is "Nova" and a known one keeps its status. The window only gets the count.

## Context, evidence and memory of Sugestões (2026-11-24) [security-review]

- A call carries the project tree (names and sizes, at most 2,000, no sensitive or ignored file, no link followed) and the
  chosen files (`context_tree`, `context_selection_set`; the choice is kept per project under the hidden `maintenance.`
  prefix, default = the top level). The caps stay 32 KiB per file and 128 KiB in all. Consent is now `openrouter-v2`, so every
  project is asked again; the card names the tree and the earlier suggestions.
- Evidence: the model gives `path:start-end`; the shell keeps it only when the file's text was sent and the lines exist, reads
  at most 12 lines from the disk with the change path rules (no link, no sensitive file), and stores that excerpt with the
  source `lume:verificada` in the existing `evidence` column. Older rows show "evidência não verificada".
- Memory: an analysis carries up to 30 earlier suggestions (title, status, last reason; at most 3 KiB) as data. A refusal may
  carry a one-line reason in `result` through `suggestions_status`. The schema is unchanged.
- `check:ui` knew neither `suggestions_list` (the lamp's count, since `d5e1e01`) nor `context_tree`; its mock now answers both.

## Portable Linux package (2026-11-25)

- `build-installers.yml` (Linux job) also writes `Lume_<version>_linux-x86_64.tar.gz` with `scripts/package-linux-portable.sh`:
  the release binary as `lume`, `icon.png`, an example `lume.desktop` and a `LEIA-ME.txt` with the system packages (Arch:
  `webkit2gtk-4.1 gtk3`; Debian and Ubuntu: `libwebkit2gtk-4.1-0 libgtk-3-0`). It is in the run's artifacts and in
  `SHA256SUMS`. Nothing is signed, and no updater artifact changes. It is the Linux build for systems where the AppImage's
  embedded WebKit runs without hardware acceleration.
- The Linux job checks the three files. Its checks were joined with `&&` on one line, which `bash -e` does not stop on, so a
  missing file did not fail the step; each check is now a line of its own.
- Checked here: the script ran on the release binary of this machine. The archive has the executable mode, the root owner and
  the three files; the binary links `webkit2gtk-4.1`, `gtk-3`, `soup-3` and `javascriptcoregtk-4.1`, which the list covers.
  Not checked: a run of the workflow on GitHub, and the package on another distribution.

## Chat findings say what became of them (2026-11-25)

- Cause of the silence: `store_findings` returned 0 for every case that stored nothing (no block, a block that does not read,
  every finding refused by a bound or repeated, a store or project error), and the shell sent an event only when it saved
  at least one. Nothing told the person why.
- Every complete answer now sends one `findings` event before `done`, with a status and two counts: `off` (the switch in
  Ajustes is off), `absent` (no block), `invalid` (the block does not read), `empty` (`[]`), `discarded` (every finding refused
  by a bound or repeated), `saved` (`saved` stored, `discarded` refused) and `failed` (the project or the store refused). Only
  the status and the counts travel; the words under the answer are the interface's.
- The line under the answer (`chat-findings-status`) always says which one it was. "Abrir Sugestões" appears only when findings
  were saved, and only then the list and the lamp are read again (`suggestions_version`).
- The instruction asks for the block whenever the answer names a concrete problem, even when the text already describes it,
  and shows a minimal finding. A test reads that example with the validator of a reply, so the example is a stored finding.
- Checked here: `lume-core` tests (the example reads), `lume-app/tests/findings_report.rs` (each status, and a project that is
  not saved fails), `lume-ui` tests (the frame, the words of each status, the run's lifecycle) and the Chromium check (two
  scenarios: no block, and saved with one refused; 34 of 34 passed). Not checked: a real provider reply, and how often models
  follow the stronger instruction; that needs a call with a real key.
- Not marked `[security-review]`: no validation, storage or capability changed. The window receives a status and two counts,
  never the model's text.

## Agents as profiles of the modes (2026-11-26) [security-review]

- Each mode has one agent in Ajustes › Agentes. The name follows the mode. The instruction is text of up to 4 KiB, with line
  endings normalized and control characters refused. The model is the project's when empty, or an identifier that passes
  `validated_model_id`. The three agents are one settings value, `agentProfiles`, a JSON list, written with the defaults on the
  first run. A stored value that does not pass the checks reads as the default of its mode, and the next save writes a valid list.
- The Review agent's default instruction is the sentence the chat already had. The rules the shell adds after it are fixed in
  `provider_chat::RULES`. `the_default_agent_sends_the_prompt_the_chat_always_sent` compares the prompt with the former text.
- The chat sends the instruction and the model of the Review agent. The answer names the agent and its model through an `agent`
  frame, sent once before the first delta. Analysis and change generation keep their prompts and the project's model.
- Commands `agents_list`, `agents_set` (mode, instruction, model) and `agents_restore` (mode) are in `command_names`, the main
  window's capability, and the contract test. A refused value is `InvalidInput` and saves nothing.
- Trust boundary: the instruction goes into the provider's system prompt, so the window now chooses part of what the provider is
  asked. What the shell permits does not depend on it. An agent has no permission field, and a stored profile with an unknown
  field is ignored. The proposals of a complete answer still pass the same checks (blocks, paths, sensitive names) before they
  are recorded as pending.
- Known gaps, not changed in this round:
  - The Review chat records a complete answer's `lume-change` blocks as pending changes, as before. The task asked that Review
    only read and produce findings. `AGENTS.md` allows Review to record proposed changes as pending, so the two disagree; this
    round keeps the behavior and leaves the decision to the owner.
  - In Documentar only Markdown changes are listed. That is a filter of the interface. The shell does not refuse a
    non-Markdown change for the Docs mode when it is approved.
  - The Build and Docs agents are stored and editable, but nothing calls them yet.
- Checked: `lume-core/tests/agents.rs` (19 tests), `lume-app/tests/agents_flow.rs` (6), the chat flow tests (the default prompt,
  an instruction changing only the start, the agent's model), `lume-ui` native tests (the agent frame, the panel's rules),
  `capabilities.rs` (the contract list), `cargo test --workspace` (906 passed), wasm clippy, `trunk build --release`,
  `npm test` (37/37), `check:csp`, and `check:ui` (34 of 34, with the agents flow on the ready scenarios). Not checked: a real
  OpenRouter call with an agent's instruction or model, and the agent's name in the answer's header in a real window. The
  Chromium mock does not send the `agent` frame; the session test covers it.

## Mode permissions in the shell, and the agents answer in their modes (2026-11-27) [security-review]

- The shell applies each mode's rule when an answer records its changes. `lume_core::agents::change_rule`: Revisar records
  nothing (`provider_chat::record_proposals` returns an empty result before it reads the blocks); Construir keeps every path
  refusal that already existed; Documentar accepts only `lume_core::file_change::is_markdown` paths and refuses the rest with
  `MARKDOWN_ONLY_NOTICE`. The notice reaches the window in `chat` `proposed`, as `notice`. No instruction or model is an input
  of the rule. Three tests in `crates/lume-app/tests/mode_permissions.rs` cover one rule each.
- The chat request names its mode (`review`, `build`, `docs`), and the shell picks that mode's agent. The answer's header shows
  the agent's name and model. The default Revisão prompt changed: it no longer asks for `lume-change` blocks, because Revisão
  records none. The Construção and Documentação agents have their own chat defaults, not the change-generation sentence.
- Construir and Documentar get a conversation button in the top bar. It opens the same conversation, with the mode's agent.
  Findings stay a Revisão feature: an answer in another mode does not save suggestions.
- "Gerar alteração" (Sugestões, in Revisar) records its change under Construção's rule. This is a choice of this round: the
  button still sits in Revisar, but the change it creates is an implementation step and waits in Construir. Moving the button
  out of Revisar is a separate interface change.
- Changed from the 2026-11-26 section: its gap "the Review chat records blocks as pending" is closed; its gap "Build and Docs
  agents are not called" is closed; its gap "Docs `.md` only in the interface" is closed for proposals, and stays open for
  approvals (below).
- Known gap: the shell does not refuse the approval of a non-Markdown change inside Documentar. The shell does not store which
  mode proposed a change, so `file_change_approve` cannot tell where the approval comes from.
- Known gap: `file_change_propose`, the command the window could call directly, takes no mode and keeps Construção's rule. The
  interface does not call it.
- Checked: `lume-app/tests/mode_permissions.rs` (3), `provider_chat_flow.rs` (25, with the mode and the new default prompt),
  `agents_flow.rs` (6), `lume-ui` native tests (89), and the Chromium check of the proposal flow (now asked in Construir, with the
  agent's name). Not checked: a real OpenRouter call from Construir or Documentar.

## Several agents answer one question (2026-12-04) [security-review]

- The composer shows a chip for each agent. A click turns an agent on or off; one stays on, three at most
  (`lume_core::limits::agents::MAXIMUM_AGENTS_PER_QUESTION`). The default is the mode's agent alone. With two or more, the
  composer says "N agentes · o custo multiplica". The gear beside the chips opens the first agent's editor in Ajustes.
- `provider_chat_send` takes `agents` (optional, 1 to 3, no repeats; `lume_core::agents::agent_set`). The checks of the
  question (switch, size, project, consent, key) hold for every agent: a project without consent refuses all of them. Each
  agent's model is resolved apart (`provider_chat::prepare_agents`); an agent without a model fails alone in its card, and the
  question is refused only when no agent has one. The project is read once and the key resolved once; each agent makes one call
  with its own instruction, model and mode rules, under the same context and size limits as before. No agent sees another's
  answer and no agent calls another: the shell starts at most three calls per question and nothing starts more.
- `ChatControl::start_all` runs one task per agent. The question is busy until the last task ends, and a cancel aborts every
  task. Every channel event is `AgentEvent { agent, ...event }`, and a failure ends only its agent's answer.
- Proposals pass the rule of the agent that proposed them (`record_proposals` with that agent's mode). `FileChange` gains
  `agent`, written only when set, so journals written before read unchanged. Construir and Documentar name the agent of each
  pending change. Two agents proposing one file leave two pending changes; the second approval meets the existing conflict
  check. Findings stay Revisão-only; the store lock serializes saves, so the existing deduplication applies.
- The answers are one card per agent: one alone, two side by side, three in tabs (arrow keys move between tabs). Each card shows
  its state (escrevendo, pronto, erro). One save writes one message, with each agent's answer, name and model in its metadata.
- Trust boundary: the window now chooses how many provider calls a question makes (up to three) and which modes' rules apply to
  the answers. The rules themselves are the shell's, per agent; no window value widens them.
- Known gap: there is no command or screen that reopens a saved conversation in the chat. The metadata keeps each agent's
  answer apart for when it exists; this round does not add the reopening.
- Checked: `lume-core` tests (the agent limit, the journal with and without `agent`), `provider_chat_flow.rs` (29, with the limit,
  consent for every agent, an agent without a model failing alone, the event shape, and two parallel calls against the fake
  provider where one is refused and the other completes), `mode_permissions.rs` (4, with three agents on one answer and two
  changes to one file), `lume-ui` native tests (94), and `check:ui` (35, with three agents in tabs and two side by side, in light
  and dark). Not checked: real OpenRouter calls with several agents, and the real window.

## Fewer false "version does not exist" findings, and incomplete answers (2026-12-04)

- Every agent's prompt carries `lume_core::agents::VERSION_RULE` after its own rules: the model's knowledge may be out of date, a
  version the project uses is assumed to exist, and a doubt is written as "não verificado". It is in the shell's fixed rules, not
  in the default instructions, so an edited instruction keeps it. The analysis and the findings instructions also carry
  `VERSION_FINDINGS_RULE` (no high or critical finding on a version alone).
- `suggestion_analysis::mark_external`, run after the evidence check for analyses and chat findings: a suggestion whose text
  says a version or release does not exist gets an evidence item `lume:externa` and a capped severity (low; medium when it
  has evidence verified on the disk). Sugestões shows "Afirmação externa, não verificada". The test for it is a text
  heuristic, so a claim worded otherwise is not marked.
- Construir shows "Mexe em dependências, confira se compila." beside the build warning for manifests, lock files and toolchain
  pins (`file_change::touches_dependencies`).
- Incomplete answers: a stream that times out or is cut, or an answer that ends inside a `lume-change` block
  (`ProposedBlocks::unclosed`, new code `answer-incomplete`), records no change and saves no finding. The card says so and
  offers "Tentar de novo" for that agent alone. The stall timeout goes from 30 s to 90 s and the whole request from 120 s to
  300 s; a call that fails before any text (timeout, cut, transport, unavailable) is made once more.
- Not marked `[security-review]`: no command, capability, validation or stored format changed; the prompts gain fixed text and
  the transport keeps its policy, with wider time bounds and at most two calls per agent.
- Checked: core tests (external claims, dependency files, the cut block), `provider_chat_flow.rs` (the version rule for every
  mode and instruction, the automatic retry before text, none after text, only one), `mode_permissions.rs` (a cut answer
  records nothing), `lume-ui` native tests (95), and `check:ui` (35, with the retry of an incomplete answer). Not checked: a
  real slow model on OpenRouter.

## The vault without a system keyring, and the unrecoverable vault (2026-12-16) [security-review]

- Diagnosis before the change. Without a Secret Service on D-Bus, `zbus_secret_service_keyring_store::Store::new` failed, every
  save returned `secure-storage-unavailable` and the key field showed "O sistema operacional não oferece armazenamento seguro de
  credenciais. Nada foi salvo." With the service present but the old master key gone (a removed GNOME Keyring), the document
  stayed, every status, save and question failed with `master-key-missing`, shown as "Não foi possível acessar o armazenamento
  seguro de credenciais. Cadastre a chave novamente.", and a new save failed the same way: no screen offered the reset. With the
  service working, the key was saved and read.
- `lume-secrets`: the master key has a source (`keys::KeySource`): the operating system store, or on Unix a private file
  (`key_file::KeyFile`). `ProviderCredentialVault::select` chooses without asking: an existing key file; else the store when it
  holds the key or passes a write/read/delete probe; else the file. A store that refuses access while secrets exist fails
  instead of switching. The envelope and the documents are unchanged (ADR 0002, amendment of 2026-12-16).
- The file: `$XDG_DATA_HOME/lume-vault/master.key` (default `~/.local/share/lume-vault/`), or `<data-dir>/vault/` with
  `--data-dir`; folder 0700 and file 0600 from creation, temporary file synced and hard-linked into place (never replaces a key),
  folder synced. Owner, modes and symbolic links are checked before every read; a failure is `insecure-key-file` (command code
  `vault-insecure`) and the file is not used. Key bytes are zeroed; no error, log or reply carries them or the path.
- Commands `vault_status` (`{ method, unrecoverable }`) and `vault_reset` (no argument), in `command_names.rs`, the capability
  and the ACL test. `master-key-missing` now maps to `vault-unrecoverable`. The reset clears the document, the index, the
  master key and the saved key reference; projects, conversations and settings stay.
- Ajustes › Modelo: the unrecoverable card with "Redefinir cofre", the line Cofre (Chaveiro do sistema / Arquivo local) with
  Redefinir, a reset confirmed in place, and, on a local file, the warning and the spending-limit tip in the key field. Windows
  keeps the store only, with the existing message.
- Trust boundary: provider credentials may now rest under a master key kept in a user file instead of the operating system
  store, on Unix systems where the store does not work. The protection is the file mode and owner, which does not stop a
  program running as the same user; the interface says so. Two new commands reach the vault; neither returns a secret.
- Checked: `lume-secrets` tests (`key_file.rs`, 7), `lume-app` tests (`vault_reset.rs`, 2; `credentials.rs`, the error
  mapping; `capabilities.rs`, the inventory), `lume-ui` native tests, and `check:ui` (36, with a lost vault reset on a local
  file). Not checked: a real Secret Service without a default collection, KWallet, macOS without a usable Keychain, and the
  real window.

## The context takes every file that fits the model, by default (2026-12-16) [security-review]

- Budget per model (`lume_core::ai::context::budget_bytes`): the files and the tree take at most 60% of the context window of
  the smallest model among the agents, at 4 bytes per token, never more than 2 MiB per request. A model missing from the
  model list counts as 32k tokens. The shell reads the window from the model list it keeps (read when the chat is on). The
  per-file cap goes from 32 KiB to 64 KiB, with its own reader (`context_files::read_context_text`); the evidence checks keep
  the reader and caps of a proposed change.
- Automatic context (`context_files::plan`): every folder, without entering what the project's `.gitignore` files ignore
  (`lume_core::ai::gitignore`, no new dependency) or the dependency and build folders (the list gains `vendor`, `venv`,
  `__pycache__`, `.gradle`, `Pods` and others). Lock files, minified files, maps, generated files, binaries and images are
  skipped by name; sensitive names never go. The order (`context::prioritize`): README and manifests, entry points, files
  named in the question, the 20 most recently changed, then the rest from the smallest. A file that does not fit no longer
  stops the selection: a later, smaller file may still go. The tree (names only) always goes.
- "Escolher arquivos" keeps its per-project choice until "Automático" (was "Usar o padrão"), under the same budget.
- `context_tree` and `context_selection_set` take `agents` and return `plan` (files, bytes, tokens, the window, the budget,
  the left-out files with their reasons, at most 500 listed, and the counts per rule). No new command. The composer shows
  "Contexto: N arquivos · ~X mil tokens · de Y mil do modelo", multiplied by the agents when there are two or more, and "Ver
  lista". The legacy top-level reader `provider_chat::project_context` is removed.
- Consent: `CONSENT_VERSION` goes to `openrouter-v3`; every project is asked again. The card shows the real count and size of
  the plan, the exclusions applied and the destination (OpenRouter, openrouter.ai). There is no local provider yet, so the
  rule that a local provider needs no consent has nothing to apply to.
- Trust boundary: much more of a project leaves the machine per request (up to 2 MiB instead of 128 KiB, from every folder).
  The sensitive-name rules, the path rules and the evidence checks are unchanged; `.gitignore` adds exclusions, never
  inclusions.
- Checked: core tests (budget per model and the 2 MiB cap, priority order, recent files, generated and binary names,
  `.gitignore` matching), `context_files.rs` (sensitive and gitignored files never in the files or the tree, recursion, the
  question's file raised, budget for a small and a huge model, consent v2 asks again), `lume-ui` native tests (indicator,
  multiplication, reasons), and `check:ui` (36, with the indicator, the list and the consent numbers). Not checked: a real
  large project against OpenRouter, the token estimate against a real tokenizer, and the real window.

## Local providers, prototype (2026-12-28) [security-review]

- Ajustes › Modelo local turns on Ollama (`127.0.0.1:11434`) or LM Studio (`127.0.0.1:1234`), tests the connection and lists
  the server's models. A local model can be the default of a project or of an agent.
- The window sends a preset, never an address. Calls use the preset's fixed loopback address and port through the existing
  policy (address checked and pinned, no proxy, no redirect, time and size caps). The remote approvals did not change.
- The OpenRouter key is not read or sent for a local model; a test reads the received requests. A question that only local
  models answer needs no consent and no key; one OpenRouter agent makes the whole question need both. Ollama cloud models
  are refused by their tag.
- Not checked: a real Ollama or LM Studio, the real window, Windows and macOS. Known limits: the context window of a local
  model is assumed to be 32k tokens; a renamed cloud model, a remote device of LM Studio and another program on the port are
  not detected. See `docs/provider-allowlist-design.md`, section 13.2.

## Backup, local copies and damaged database, prototype (2026-12-28) [security-review]

- Ajustes › Dados exports and imports a JSON backup and lists the local copies of the database. The shell opens the dialogs;
  the window has no dialog permission and receives file names only. An import is limited to 64 MiB, checked whole in an empty
  in-memory database, shown as a preview kept in the main process, and written in one transaction after a confirmation and a
  local copy. It is refused while a provider answers or a project is indexed.
- A document with a `maintenance.*` setting is refused, since it could grant a consent. References to the vault are kept.
- A damaged database no longer stops the start: the window offers the checked copies, and every other command returns
  `database-damaged` until the person restores one. The damaged files go to quarantine.
- After an import or a restore every project is unauthorized and without consent until its folder is chosen again;
  `workspace_add` now authorizes a saved, unauthorized project chosen in the picker.
- Not checked: the native dialogs and the real window. Missing: restoring a copy while the database is healthy, a way out when
  no copy is intact, and an encrypted backup.

## Project index, prototype (2026-12-28) [security-review]

- Revisar has an "Índice do projeto" panel: a run records the files, exclusions, stack evidence, symbols and text units of an
  authorized project in the local database, and the person searches them. Details are in [project-index.md](project-index.md).
- A run uses the exclusion rules of the chat's context: no link is followed, and sensitive, ignored, dependency and build files
  are never opened. Only the path and the reason of an excluded file are kept. The search applies the current rules again.
- The database now holds the text of the indexed files; removing the project removes it. Nothing is sent to a provider. One
  run goes on at a time, outside the store lock, bounded and cancellable.
- Limits: symbols come from a line-based heuristic (Rust, TypeScript/JavaScript, Python); the text search is lexical, with
  whole words and no embeddings; indexing is manual. Not checked in the real window.

## Conversations, memories and projects, prototype (2026-12-28) [security-review]

- Conversas lists the saved conversations of a project, opens one with each agent's answer, continues it and deletes it after
  a confirmation. This closes the reopening gap of 2026-12-04. The earlier messages are not sent to the model, and the screen
  says so. Memória lists, creates, edits and deletes the memories of a project; they are not sent to a provider.
- The sidebar marks a favourite and removes a project from the list. Files are not touched, and conversations and suggestions
  stay; memories, the model and the consent are deleted, so a folder added again asks for the consent.
- `file_change_propose`, `models_set_bindings` and `artifacts_delete` were removed. The first took no mode, which closes that
  known gap of 2026-11-27. `conversations_list` answers for one authorized project instead of all of them, the memory commands
  name the project, and `suggestions_create` stores one bounded suggestion the person wrote.
- Fixed: Aceitar, Adiar and a refusal without a reason sent a null `result`, which the contract refuses.
- Not checked in the real window.

## Protected undo, prototype (2026-12-28) [security-review]

- "Desfazer" in Construir and Documentar runs the `lume-native` worker, one per undo. It moves the approved file aside as
  `.lume-rollback-<operation>-<file>.after` and publishes the earlier version, so an edit made at the same moment is kept. A
  file that the change created is moved aside too. The retained files are named on the screen, never deleted by the shell, and
  left out of the index, the context tree and the chat context.
- Conflict, revoked, unsupported, missing worker and unknown leave the change applied, with the reason and whether the file was
  moved. "Desfazer sem proteção" (`file_change_undo_unprotected`) is the earlier undo; the shell accepts it only after an attempt
  that could not run and certainly moved nothing.
- Trust boundary: the shell starts a child process, found only beside its own executable, without a shell and with an empty
  environment, 15 seconds per command and one second at the close. The window sends a change id only. The operation journals are
  in `<data folder>/rollback/`, without file content.
- Offered on Linux only (tmpfs, ext4, Btrfs), from the launcher or the portable package. The other installers do not hold the
  worker. macOS and Windows wait for a restore on a real volume, and Windows also for the folder holder in the client.
- Checked with the real worker on tmpfs: restore, edit before and during the undo, replaced folder, missing, killed and hanging
  worker, shutdown. Not checked: the real window, the installers, a person's own volume. Known limit: an undo that worked but
  lost its confirmation stays unknown. See [native-rollback-v1.md](native-rollback-v1.md).

## Project health, prototype (2026-12-28) [security-review]

- Revisar has a "Saúde do projeto" panel: the person starts an evaluation that applies fixed rules to the project index, the
  suggestions and the validation runs, and sees the signals with their evidence, how each check was decided, the change since
  the previous evaluation and a short history. The rules are in [project-health.md](project-health.md).
- There is no grade. A category without data says "Sem dados", and stale or incomplete data never shows that a problem is
  gone. Insights join two or more signals, and the person may mark one as resolved.
- Three commands (`project_health_report`, `project_health_evaluate`, `project_health_resolve_insight`) answer for an authorized
  project. Nothing is sent to a provider and no command runs. The project is only listed, with the exclusion rules of the index;
  no file is opened except the `.gitignore` files. Sensitive paths and paths outside the project are not kept or shown.
- An evaluation is refused while the project is indexed, and checks the authorization again before it saves.
- Limits: tests, CI, licence and lock files are recognized by name; an edited file is noticed only by the next evaluation; old
  evaluations are not pruned. Not checked in the real window.

## Validation runs, prototype (2026-12-28) [security-review]

- Construir has a "Validar" area: it offers the checks that the manifests of the project have, from a fixed list
  (`lume_core::validation_checks`), and runs one at a time after a confirmation of the exact command and folder. This is the
  first time Lume starts a program of the person's system. Details and limits are in [validation-runs.md](validation-runs.md).
- Trust boundary: a run executes the project's own code with the permissions of the person. It is not isolated, and the window
  says so. The window sends an authorized project and the identifier of a check; a command, argument, folder or environment is
  refused. No answer of a model, suggestion or agent starts a run. The confirmation is a step of the window, as an approval is.
- The program is found outside the project and starts without a shell, with a short environment (no Lume variable, proxy or
  credential), no input and its own process group. The group is ended when the check ends, on a cancel, after 15 minutes, when the
  project is removed and when Lume closes or gets SIGTERM, SIGINT or SIGHUP.
- The output is bounded, loses its terminal sequences, is redacted and is drawn as text. The execution, its command, its error,
  the validation run and their link are recorded. A backup import waits for the check.
- A notice lists what this start found interrupted. Nothing is repeated or undone.
- Known limits: a process that leaves the group survives, and so does a check when Lume gets SIGKILL; Windows runs no check; tools
  inside a virtual environment of the project are not used; a run is not tied to the approved changes.
- Checked once by hand through the service, on temporary projects: real cargo (check, clippy, test) and npm (test, lint). Not
  checked: pytest, the real window, macOS, and a build for Windows.
