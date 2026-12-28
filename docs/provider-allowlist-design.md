# Provider endpoint allowlist: design

- **Status:** Partly implemented: OpenRouter (section 13) and the local presets Ollama and LM Studio (section 13.2). The rest is a proposal.
- **Date:** 2026-11-17.
- **Scope:** the endpoints of the Chat Completions adapter (built-in presets and "Other").
- **Related:** [architecture](architecture.md), [the chat](provider-chat.md), [ADR 0002](adr/0002-envelope-provider-credentials.md).

## 1. Policy being designed

From the maintainer's brief:

- allowed hosts are a fixed built-in list plus hosts the user approves explicitly;
- HTTPS is required, except loopback for local models;
- every resolved address and every redirect is checked, so no request reaches an internal network or a loopback service the user did not authorize;
- provider keys stay in the main process, and the renderer sees only "configured: yes or no".

For OpenRouter and the local presets all four hold. Hosts approved by the person are not implemented.

## 2. Threat model

Assets:

- **A1** provider API keys, which live only in the main process and are encrypted as in ADR 0002;
- **A2** workspace context, which is sent to the endpoint on every run (source excerpts, conversation, tool output);
- **A3** internal network services and cloud metadata endpoints reachable from the user's machine.

Threats:

- **T1** Mistake: the user types an internal address, an unexpected port, or plain HTTP for a remote provider.
- **T2** DNS answers mix public and private addresses, or change between the check and the connection (rebinding).
- **T3** Redirect: an approved host answers with a 3xx pointing at an internal or loopback target.
- **T4** Forged configuration: a compromised or buggy renderer calls the configuration IPC with an endpoint or approval the user did not see.
- **T5** Indirect: workspace files or model output try to change the endpoint or the approvals. No agent tool may reach the configuration.
- **T6** Credential misdirection: a key is sent to a host other than the one it was saved for, for example after the endpoint is edited.

Out of scope: a malicious host the user approved; a compromised operating system or user account; certificate pinning to vendors; a process already running as the user that impersonates a local preset.

## 3. Current behavior

OpenRouter is the only approved remote endpoint. The local endpoints are two presets on loopback, Ollama and LM Studio, off
until the person turns one on (section 13.2). Section 13 says how each open question is answered in the code
(`crates/lume-core/src/ai/network.rs`, `crates/lume-core/src/ai/local.rs`, `crates/lume-app/src/provider_transport.rs`). There
is no endpoint typed by the person and no screen for approvals.

## 4. Gaps against the policy

- **G1. Local endpoints.** Closed for the presets: they pass the address check like the remote ones (section 13.2). Private-network hosts are not implemented.
- **G2. Per-host approval.** Hosts approved by the person are designed here and not implemented.

## 5. Built-in host list (proposal)

Each preset maps to one host on port 443 (loopback presets use their local port). Selecting a preset is the approval for its host. The sources are the pages read on 2026-11-17.

| Preset | Host | Base URL used by Lume | Vendor source | Status |
| --- | --- | --- | --- | --- |
| Gemini | `generativelanguage.googleapis.com` | `https://generativelanguage.googleapis.com/v1beta/openai` | Google AI Studio, OpenAI compatibility page (`https://aistudio.google.com/docs/openai`; the `ai.google.dev` address redirects there). The page quotes the base URL with a trailing slash. | Confirmed |
| OpenRouter | `openrouter.ai` | `https://openrouter.ai/api/v1` | `https://openrouter.ai/docs/quickstart`, section "Using the OpenAI SDK". Its examples use the Responses API, not Chat Completions. | Base URL confirmed; the Chat Completions path is not shown on that page |
| DeepSeek | `api.deepseek.com` | `https://api.deepseek.com` | `https://api-docs.deepseek.com/`, parameter table, `base_url (OpenAI)` | Confirmed |
| Groq | `api.groq.com` | `https://api.groq.com/openai/v1` | `https://console.groq.com/docs/openai`: "change the `base_url` to `https://api.groq.com/openai/v1`" | Confirmed |
| Mistral | `api.mistral.ai` | `https://api.mistral.ai/v1` | `https://docs.mistral.ai/api/`. The page read was truncated. The only URL on it is the example `https://api.mistral.ai/v1/chat/completions`; no base URL is labelled. | **Not confirmed** as a base URL |
| xAI | `api.x.ai` | `https://api.x.ai/v1` | `https://docs.x.ai/developers/rest-api-reference`, "Base URLs" table: `https://api.x.ai`, with no path. The page read also used a different name for the API in one sentence, which must be checked by hand before citing it. | Host confirmed; the `/v1` path is **not** confirmed. Read the Chat Completions reference first |
| Ollama | `127.0.0.1`, port 11434 | `http://127.0.0.1:11434/v1` | `https://docs.ollama.com/openai`, read on 2026-12-28. Its examples use `http://localhost:11434/v1/`, and it lists `/v1/models` and `/v1/chat/completions` with streaming. | Port and paths confirmed on the page; not tried against a real server |
| LM Studio | `127.0.0.1`, port 1234 | `http://127.0.0.1:1234/v1` | `https://lmstudio.ai/docs/developer/openai-compat`, read on 2026-12-28. Its examples assume port 1234, and it lists `/v1/models` and `/v1/chat/completions`. | Port and paths confirmed on the page; not tried against a real server |

Not in the list: regional hosts such as `eu.openrouter.ai`. They need an explicit approval.

## 6. Approval flow (proposal)

**Presets.** Selecting a preset approves its host and port. The host is fixed in code, so the user cannot change it through the form.

**Other endpoints.**

1. The user enters a URL in Settings, under "Other".
2. Before the save is accepted, the UI shows the host, the scheme, the port and the address scope (section 7), and says that the workspace context and the key will be sent to that host. A host without an approval is refused with `host-not-approved`.
3. On confirmation, the main process records an approval: host, port, scope and the time of approval. The renderer reads the list of approvals only to show them in Settings.
4. Approvals are per host and port. Changing either needs a new approval. An approval never names an IP address: every request still resolves the name and applies section 8.
5. The user can revoke an approval. Connections on that host are disabled with `host-not-approved` and kept, not deleted.
6. A saved key is bound to the endpoint it was entered for. Changing the host requires entering the key again (T6).

**Scopes.**

- `public` (default): every resolved address must be public, as today.
- `private-network`: a local-source endpoint on RFC 1918 or IPv6 unique-local addresses, such as another machine on the LAN. It needs its own confirmation text.
- `loopback`: a loopback host on a port that is not a preset port.

**Always refused,** even with an approval: link-local `169.254.0.0/16` and `fe80::/10` (where cloud metadata lives), `0.0.0.0/8`, `::`, multicast (`224.0.0.0/4`, `ff00::/8`), and the names `localhost` for remote sources and `metadata.google.internal`. Other reserved ranges stay refused unless a scope above names them.

## 7. Address scope and ports

| Source | Scheme | Addresses allowed | Port | Needs approval |
| --- | --- | --- | --- | --- |
| `remote` | HTTPS only | `public` only | 443 by default | A preset, or an approval for another port |
| `local` | HTTPS | `public`, `private-network` or `loopback`, as approved | Any | A preset, or an approval with the matching scope |
| `local` | HTTP | `loopback` only | Any | A preset, or an approval with scope `loopback` |

## 8. DNS and redirect handling

For every request, not only when the connection is saved:

1. Parse the URL once and refuse credentials, query and fragment, as today.
2. If the host is an IP literal, that address is the only one. Otherwise resolve all A and AAAA records once (`lookup` with `all: true`, as today).
3. Check every address against the scope of the approval. One disallowed address refuses the whole request. Today this rule runs only for `remote`; it applies to every source under this design, which closes G1.
4. Connect only to the checked snapshot, through a pinned lookup (`createPinnedLookup`, as today). The socket must not resolve the name again during the request, so an answer that changes after the check is never used (T2).
5. Never follow a redirect. A 3xx response is a protocol error, as today (`redirect: 'error'` and the pinned request, which does not follow redirects) (T3).
6. Keep the existing timeout and `AbortSignal` behaviour.

The check runs on every request, so a host whose DNS changes between two runs is checked again on the second. The pinning closes the gap inside one request.

## 9. Changes to the IPC contract

The renderer keeps its rule: it sees `credentialConfigured` and never the key. The proposed changes, which must land together (AGENTS.md, "native capability" rule):

- **Shared contracts** (`shared/ai/providerConfiguration.ts`, `shared/ai/providerConfigurationSchemas.ts`):
  - a new error code `host-not-approved` in `ProviderConfigurationErrorCode`; the message must not reveal internal addresses;
  - a `ProviderHostApproval` type with `id`, `host`, `port`, `scope` and `approvedAt`;
  - Contracts for the approval input: host length, port from 1 to 65535, and scope from an enum.
- **Main process:** `ProviderConfigurationService` create, update and diagnose check the approval before the adapter is built. A new approval store supports list, approve and revoke.
- **Commands:** list, approve and revoke, granted to the main window only, with the payload validated like every other command.
- **Error behaviour:** `host-not-approved` is returned without an address, and diagnostics do not record resolved addresses.
- **Database:** an approval table is a schema change. It would be a new migration ([database](database.md)). See question Q4 before choosing.

## 10. Test cases

To write with the implementation:

1. `local` with `https://10.0.0.5` and no approval: `host-not-approved`, and no connection attempt.
2. `local` with an approved `private-network` host: connects. The same host answering `169.254.169.254` is refused even with the approval.
3. `remote` on port 8443 without an approval: refused. With an approval: connects.
4. An approved host answers 302 to `http://127.0.0.1` or to a private address: the redirect is not followed and the request fails.
5. Rebinding: the resolver returns a public address at the check and a private one on a second lookup. The socket uses only the snapshot, and the private address is never contacted.
6. Mixed answer for a `local` source: refused.
7. A revoked approval: the next request is refused, and the connection is shown as disabled.
8. IPC: an approval from a non-main origin, or with an unknown field, is refused. The list response contains no credential.
9. A saved connection whose host is changed needs its key again.
10. A loopback port that is not a preset, without a `loopback` approval: refused.
11. When the approval table lands: a database of the previous version upgrades inside one transaction.

## 11. Questions for review

- **Q1.** Should a loopback port that is not a preset need an approval (proposed: yes), or stay open as it is today?
- **Q2.** Should `private-network` exist in the first version? The alternative is to refuse every non-loopback address for local sources, which closes G1 without a new scope.
- **Q3.** Is the approval granularity host and port (proposed), or host only?
- **Q4.** Where do approvals live? A new table needs a migration. The settings store needs none, and already holds a list (`agentProfiles`).
- **Q5.** The Mistral and xAI base URLs must be confirmed (section 5) before the built-in list is final.
- **Q6.** Should "Other" keep a single form, or add a separate confirmation step that writes the host out in full?

## 13. Answers in the code

The owner's review of this proposal is pending. Until it is recorded, the code takes the most restrictive answer to each question, and the code enforces it. Each answer can be widened later by a new decision; none is widened silently.

- **Q1.** Restrictive: the approval of a local preset covers `127.0.0.1` on that preset's own port. Any other loopback port is refused, and so is the port of another preset.
- **Q2.** Restrictive: a local source reaches loopback only. The `private-network` scope is not implemented. See `check_addresses`, `allowed_class` and the tests in `crates/lume-core/tests/provider_network.rs`.
- **Q3.** Restrictive: the approval is per host and port. A host approved on 443 does not reach 8443.
- **Q4.** Restrictive: beta 1 adds no approval table and no migration. The approvals are the built-in list in `crates/lume-core/src/ai/network.rs`. The per-project consent of beta 1 is kept in the settings store under the `maintenance.consent.openrouter.` prefix, which both readers hide. `provider_consent_grant` and `provider_consent_revoke` write it (`crates/lume-app/src/consent.rs`), and the version string is `openrouter-v3`.
- **Q5.** Restrictive: the built-in list holds OpenRouter alone; each local preset has its own approval, outside that list. Mistral and xAI are not added until their base URLs are confirmed.
- **Q6.** Restrictive: beta 1 has no "Other" endpoints. The form that would accept one does not exist yet.

Redirects are refused for every source (`check_status`). The connection timeout, the request timeout and the reply size limit are in `crates/lume-core/src/limits.rs`, module `provider_network`. `provider_transport.rs` applies them, and connects only to the addresses that were checked.

### 13.1 The model list (`GET /api/v1/models`, 2026-11-19)

The owner asked to choose the model from OpenRouter's list instead of typing its id. The list is read with the same policy
as the chat, under the same built-in approval (`openrouter.ai`, port 443, remote source). Nothing in the approvals, the
address scope, the redirect rule or the time caps changed. What is new:

- **Path.** `https://openrouter.ai/api/v1/models` (`OPENROUTER_MODELS_PATH` in `crates/lume-core/src/ai/catalog.rs`). The
  approval is per host and port, so no new approval was needed.
- **No credential.** The endpoint is public. The request is a `GET` with `Accept: application/json` and no `Authorization`
  header, no key and no cookie (`fetch_json` in `crates/lume-app/src/provider_transport.rs`; a test reads the request the
  fake server received).
- **Own size cap.** The list is larger than a chat reply, so it has its own cap of 4 MiB
  (`limits::model_catalog::MAXIMUM_RESPONSE_BYTES`). A `Content-Length` over the cap is refused before the body is read; a
  reply without a length is cut off when it passes the cap. A list with more than 2,000 entries is refused, not shortened.
- **Untrusted content.** Only `id`, `name`, `context_length` and `pricing.prompt`/`pricing.completion` are read. An entry whose
  `id` fails `validated_model_id` is dropped; a name loses control characters and is cut to 120 characters; every other
  field is ignored. The window receives these four values and shows them as text.
- **Cache and cancel.** A list that was read is kept in memory for one hour (`ModelCatalog` in
  `crates/lume-app/src/model_catalog.rs`). One read runs at a time; `models_list_cancel` stops it. A failed or cancelled read
  is not kept.
- **Typed failures.** `models-network` (policy, DNS, connection, timeout, redirect or error status), `models-invalid` (not a
  list, or cut), `models-too-large`, `models-cancelled`, `models-busy`. No part of the reply is put in a message.

### 13.2 The local presets (Ollama and LM Studio, 2026-12-28)

The person can turn on a local provider in Ajustes › Modelo local and use its models beside OpenRouter's. The presets are in
`crates/lume-core/src/ai/local.rs`, and the calls in `crates/lume-app/src/local_provider.rs`.

- **Destination.** The window sends a preset identifier (`ollama` or `lm-studio`) and never an address; a request with any
  other field is refused. The endpoint of a call is always the constant of the preset. The host is the address `127.0.0.1`,
  so no name is resolved.
- **Policy.** The source is local: loopback only, on the preset's own port, with the address checked and pinned, no proxy, no
  redirect and the same time and size caps. The remote list (`BUILTIN_APPROVALS`) and its rules did not change.
- **Storage.** The configuration is a row of `provider_configs`, written through `ProviderConfigurations`: local source, no
  authentication, no credential. A row counts only when its address is exactly that of the preset, so a changed database cannot
  point a call elsewhere. Turning a provider off keeps the row and the models chosen from it.
- **No credential.** The OpenRouter key is not resolved for a local model, the vault is not opened, and `run_chat` drops a key
  that is given with a local source. A test reads the requests the fake server received and finds no `Authorization` header.
- **No consent.** A question that only local models answer needs no project consent and no key: nothing leaves this machine.
  When one agent of the question uses OpenRouter, the whole question needs both. The context line names the real destination.
- **Cloud models.** Ollama can offer models that run in its cloud through the local server, named with the tag `cloud` or
  ending in `-cloud`. They are left out of the list and refused as a model, since the project would leave the machine. A model
  that was copied under another name is not recognised.
- **Model identity.** A binding stores the preset as its provider and the server's identifier as its model. Where a model is one
  text (an agent's own model, the choice the window sends), it is `preset@model`. `@` is not valid in an OpenRouter identifier,
  so every stored identifier keeps its meaning.
- **Model list.** `GET /v1/models` is also the connection test. It has 10 seconds, 1 MiB and 500 entries; only `id` is read, and
  an invalid one is dropped. The list is not cached by the shell.
- **Failures.** `local-provider-off` (nothing is connected), `local-unreachable`, `local-invalid` and, in a chat,
  `local-refused`. No part of a reply is put in a message.
- **Not covered.** Another program that listens on the port of a preset receives what is sent to it: the policy proves the
  address, not the program. LM Studio can be set to use models of another device, which Lume cannot see.
