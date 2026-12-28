//! The agents of the modes in Ajustes › Agentes, and the pieces of them the conversation shows: the icon, the name and the
//! seal of what the mode may do. The list is one row per agent; "Editar" opens one agent's instruction and model under its
//! row. The shell keeps the agents and checks every value, and the seal only repeats the mode's rule, which the shell
//! applies. The rules that do not touch the page are here too, so that they are tested natively.

use leptos::prelude::*;
use lume_core::ai::local::ModelRoute;
use lume_core::limits::agents::MAXIMUM_INSTRUCTION_BYTES;
use serde::Deserialize;
use serde_json::json;

use crate::dom;
use crate::ipc::{self, Failure, Outcome};
use crate::local_panel;
use crate::model_picker::{self, CatalogView};
use crate::sidebar::Shared;

/// The shell's commands of the agents.
pub const LIST: &str = "agents_list";
pub const SET: &str = "agents_set";
pub const RESTORE: &str = "agents_restore";

/// The modes in the order the shell lists them.
pub const MODES: [&str; 3] = ["review", "build", "docs"];

/// One agent as the shell sends it. The name is the shell's and is not edited.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct Agent {
    pub mode: String,
    pub name: String,
    pub instruction: String,
    #[serde(default)]
    pub model: Option<String>,
}

/// Reads a reply that carries the agents: one agent for each mode, and nothing else.
pub fn settle(outcome: Outcome) -> Result<Vec<Agent>, Failure> {
    let text = ipc::reply(outcome)?;
    let agents: Vec<Agent> = serde_json::from_str(&text).map_err(|_| ipc::invalid_response())?;
    let complete = agents.len() == MODES.len()
        && MODES
            .iter()
            .all(|mode| agents.iter().filter(|agent| agent.mode == *mode).count() == 1);
    if complete {
        Ok(agents)
    } else {
        Err(ipc::invalid_response())
    }
}

/// The page ids of one agent's controls. Each mode has its own, so each label names exactly one control.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ids {
    pub testid: &'static str,
    pub editor: &'static str,
    pub instruction: &'static str,
    pub size: &'static str,
    pub models: &'static str,
    pub typed: &'static str,
}

pub fn ids_of(mode: &str) -> Ids {
    match mode {
        "build" => Ids {
            testid: "agent-build",
            editor: "agent-build-editor",
            instruction: "agent-build-instruction",
            size: "agent-build-size",
            models: "agent-build-models",
            typed: "agent-build-typed",
        },
        "docs" => Ids {
            testid: "agent-docs",
            editor: "agent-docs-editor",
            instruction: "agent-docs-instruction",
            size: "agent-docs-size",
            models: "agent-docs-models",
            typed: "agent-docs-typed",
        },
        _ => Ids {
            testid: "agent-review",
            editor: "agent-review-editor",
            instruction: "agent-review-instruction",
            size: "agent-review-size",
            models: "agent-review-models",
            typed: "agent-review-typed",
        },
    }
}

/// The name of a mode's agent, as the shell names it.
pub fn name_of(mode: &str) -> &'static str {
    match mode {
        "build" => "Construção",
        "docs" => "Documentação",
        _ => "Revisão",
    }
}

/// The one line under an agent's name.
pub fn description_of(mode: &str) -> &'static str {
    match mode {
        "build" => "Responde em Construir e propõe alterações",
        "docs" => "Responde em Documentar e propõe textos em Markdown",
        _ => "Responde em Revisar com análise e achados",
    }
}

/// The seal of what a mode may do: the rule the shell applies to the mode, in two words.
pub fn permission_of(mode: &str) -> &'static str {
    match mode {
        "build" => "Propõe",
        "docs" => "Só .md",
        _ => "Só lê",
    }
}

/// The longer words of the seal, for its tooltip and for screen readers.
pub fn permission_hint(mode: &str) -> &'static str {
    match mode {
        "build" => "Propõe alterações, cada uma espera a sua aprovação",
        "docs" => "Propõe alterações só em arquivos Markdown",
        _ => "Só lê o projeto e não cria alterações",
    }
}

/// The model an agent answers with, as the list shows it.
pub fn model_words(model: Option<&str>) -> String {
    model.map_or_else(
        || "Padrão do projeto".to_string(),
        |text| ModelRoute::parse(text).map_or_else(|_| text.to_string(), |route| route.label()),
    )
}

/// The mode name of a value of the shell, as a static name, or `None` when it is not a mode.
pub fn static_mode(mode: &str) -> Option<&'static str> {
    MODES.iter().copied().find(|known| *known == mode)
}

/// The payload of `agents_set`: the mode, the instruction, and the model, which is `null` for the project's.
pub fn set_payload(mode: &str, instruction: &str, model: Option<&str>) -> String {
    json!({"input": {"mode": mode, "instruction": instruction, "model": model}}).to_string()
}

/// The payload of `agents_restore`.
pub fn restore_payload(mode: &str) -> String {
    json!({"input": {"mode": mode}}).to_string()
}

/// What the person changed for an agent: its instruction, and its own model or `None` for the project's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Draft {
    pub instruction: String,
    pub model: Option<String>,
}

/// Whether a draft can be saved: its instruction has text, fits the limit in bytes, and differs from the saved one. The
/// shell checks the same limit; this check only keeps the button off when the answer is known in advance.
pub fn can_save(draft: &Draft, saved: &Agent) -> bool {
    let instruction = draft.instruction.trim();
    let fits = !instruction.is_empty() && draft.instruction.len() <= MAXIMUM_INSTRUCTION_BYTES;
    let changed = instruction != saved.instruction.trim() || draft.model != saved.model;
    fits && changed
}

/// The size of an instruction against its limit, in the bytes the shell counts: "94 B / 4 KiB", "1,5 KiB / 4 KiB".
pub fn size_words(text: &str) -> String {
    let limit = MAXIMUM_INSTRUCTION_BYTES / 1024;
    let bytes = text.len();
    if bytes < 1024 {
        format!("{bytes} B / {limit} KiB")
    } else {
        let tenths = (bytes * 10 + 512) / 1024;
        format!("{},{} KiB / {limit} KiB", tenths / 10, tenths % 10)
    }
}

/// Whether an instruction is past the limit, so the counter reads as an error.
pub fn too_long(text: &str) -> bool {
    text.len() > MAXIMUM_INSTRUCTION_BYTES
}

/// The icon of a mode's agent: a lens for Revisão, code brackets for Construção, a page for Documentação.
pub fn icon(mode: &str) -> AnyView {
    match mode {
        "build" => view! {
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <path d="m8 7-5 5 5 5" />
                <path d="m16 7 5 5-5 5" />
            </svg>
        }
        .into_any(),
        "docs" => view! {
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <path d="M14 3H6a2 2 0 0 0-2 2v14a2 2 0 0 0 2 2h12a2 2 0 0 0 2-2V9z" />
                <path d="M14 3v6h6" />
                <path d="M8 13h8M8 17h5" />
            </svg>
        }
        .into_any(),
        _ => view! {
            <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
                <circle cx="11" cy="11" r="7" />
                <path d="m20 20-3.5-3.5" />
            </svg>
        }
        .into_any(),
    }
}

/// The seal of a mode, drawn as a small tag. Its class follows the rule, not the agent.
pub fn seal(mode: &str) -> impl IntoView {
    let class = match mode {
        "build" => "seal seal--propose",
        "docs" => "seal seal--docs",
        _ => "seal",
    };
    view! { <span class=class title=permission_hint(mode)>{permission_of(mode)}</span> }
}

/// One agent: what the shell last saved, and the draft the person is changing. Its signals belong to the group, so a save
/// or a restore updates them in place.
#[derive(Clone, Copy)]
struct Editor {
    mode: &'static str,
    saved: RwSignal<Agent>,
    instruction: RwSignal<String>,
    model: RwSignal<Option<String>>,
    picking: RwSignal<bool>,
    typed: RwSignal<String>,
    busy: RwSignal<bool>,
    notice: RwSignal<Option<&'static str>>,
    failure: RwSignal<Option<String>>,
    picker_error: RwSignal<Option<String>>,
}

impl Editor {
    fn of(agent: Agent) -> Option<Self> {
        let mode = static_mode(&agent.mode)?;
        Some(Self {
            mode,
            instruction: RwSignal::new(agent.instruction.clone()),
            model: RwSignal::new(agent.model.clone()),
            saved: RwSignal::new(agent),
            picking: RwSignal::new(false),
            typed: RwSignal::new(String::new()),
            busy: RwSignal::new(false),
            notice: RwSignal::new(None),
            failure: RwSignal::new(None),
            picker_error: RwSignal::new(None),
        })
    }

    fn draft(&self) -> Draft {
        Draft {
            instruction: self.instruction.get(),
            model: self.model.get(),
        }
    }

    fn savable(&self) -> bool {
        can_save(&self.draft(), &self.saved.get())
    }

    /// Puts the draft back to what the shell saved.
    fn reset(&self) {
        self.saved.with_untracked(|agent| {
            self.instruction.set(agent.instruction.clone());
            self.model.set(agent.model.clone());
        });
        self.picking.set(false);
        self.failure.set(None);
        self.notice.set(None);
    }
}

/// Puts the shell's values of one mode into its editor, and leaves the other editors as the person left them.
fn apply(editors: RwSignal<Vec<Editor>>, mode: &str, agents: Vec<Agent>) {
    let Some(agent) = agents.into_iter().find(|agent| agent.mode == mode) else {
        return;
    };
    let Some(editor) =
        editors.with_untracked(|list| list.iter().find(|editor| editor.mode == mode).copied())
    else {
        return;
    };
    editor.instruction.set(agent.instruction.clone());
    editor.model.set(agent.model.clone());
    editor.saved.set(agent);
}

/// Sends one command for an editor and shows what became of it.
fn run(
    shared: Shared,
    editor: Editor,
    editors: RwSignal<Vec<Editor>>,
    command: &'static str,
    payload: String,
    done: &'static str,
) {
    editor.busy.set(true);
    editor.notice.set(None);
    editor.failure.set(None);
    ipc::call_with(command, &payload, move |outcome| {
        editor.busy.set(false);
        match settle(outcome) {
            Ok(agents) => {
                apply(editors, editor.mode, agents);
                editor.picking.set(false);
                editor.notice.set(Some(done));
                // The agent may answer from another provider now, so the context is planned again.
                shared.local.version.update(|count| *count += 1);
            }
            Err(failure) => editor.failure.set(Some(failure.message)),
        }
    });
}

fn save(shared: Shared, editor: Editor, editors: RwSignal<Vec<Editor>>) {
    let draft = editor.draft();
    let payload = set_payload(editor.mode, &draft.instruction, draft.model.as_deref());
    run(shared, editor, editors, SET, payload, "Agente salvo");
}

fn restore(shared: Shared, editor: Editor, editors: RwSignal<Vec<Editor>>) {
    let payload = restore_payload(editor.mode);
    run(
        shared,
        editor,
        editors,
        RESTORE,
        payload,
        "Padrão restaurado",
    );
}

/// The Ajustes group of the agents: a list with one row per agent. The list is read when the group is drawn. A request to
/// edit one agent (the chip over the composer) opens that agent's editor and puts the focus in its instruction.
pub fn agents_group(shared: Shared) -> impl IntoView {
    let editors = RwSignal::new(Vec::<Editor>::new());
    let loaded = RwSignal::new(false);
    let load_failure = RwSignal::new(None::<Failure>);
    let open = RwSignal::new(None::<&'static str>);
    let read = move || {
        load_failure.set(None);
        ipc::call(LIST, move |outcome| match settle(outcome) {
            Ok(agents) => {
                editors.set(agents.into_iter().filter_map(Editor::of).collect());
                loaded.set(true);
            }
            Err(failure) => load_failure.set(Some(failure)),
        });
    };
    read();
    Effect::new(move |_| {
        if !loaded.get() {
            return;
        }
        if let Some(mode) = shared.agent_edit.get() {
            shared.agent_edit.set(None);
            open.set(Some(mode));
            let target = ids_of(mode).instruction;
            dom::next_frame(move || dom::focus(target));
        }
    });
    view! {
        <div class="group" data-testid="agents">
            <div class="group__head">
                <div class="group__title">"Agentes"</div>
                <button class="btn btn--ghost btn--sm" type="button" disabled=true title="Em breve">
                    "Novo agente"
                </button>
            </div>
            <div class="list">
                {move || {
                    if let Some(failure) = load_failure.get() {
                        view! {
                            <div class="item error-card" role="alert" data-testid="agents-error">
                                <div class="item__txt">
                                    <div class="item__name">"Os agentes não puderam ser lidos"</div>
                                    <div class="item__desc">{failure.message}</div>
                                </div>
                                <button class="btn btn--sm" type="button" on:click=move |_| read()>"Tentar de novo"</button>
                            </div>
                        }
                        .into_any()
                    } else if !loaded.get() {
                        view! {
                            <div class="item" role="status" data-testid="agents-loading">
                                <div class="item__desc">"Carregando agentes…"</div>
                            </div>
                        }
                        .into_any()
                    } else if editors.with(Vec::is_empty) {
                        view! {
                            <div class="item" data-testid="agents-empty">
                                <div class="item__desc">"Nenhum agente"</div>
                            </div>
                        }
                        .into_any()
                    } else {
                        view! {
                            <For
                                each=move || editors.get()
                                key=|editor| editor.mode
                                children=move |editor| agent_view(shared, editor, editors, open)
                            />
                        }
                        .into_any()
                    }
                }}
            </div>
        </div>
    }
}

fn agent_view(
    shared: Shared,
    editor: Editor,
    editors: RwSignal<Vec<Editor>>,
    open: RwSignal<Option<&'static str>>,
) -> impl IntoView {
    let ids = ids_of(editor.mode);
    let mode = editor.mode;
    let expanded = move || open.get() == Some(mode);
    let name = move || editor.saved.with(|agent| agent.name.clone());
    let shown_model = move || {
        editor
            .saved
            .with(|agent| model_words(agent.model.as_deref()))
    };
    let own = move || editor.saved.with(|agent| agent.model.is_some());
    let toggle = move |_| {
        if expanded() {
            editor.reset();
            open.set(None);
        } else {
            editor.reset();
            open.set(Some(mode));
            dom::next_frame(move || dom::focus(ids.instruction));
        }
    };
    view! {
        <div class="item agent-row" data-testid=ids.testid>
            <span class="agent-icon" aria-hidden="true">{icon(mode)}</span>
            <div class="item__txt">
                <div class="agent-row__name">
                    <span class="item__name">{name}</span>
                    {seal(mode)}
                </div>
                <div class="item__desc agent-row__desc">{description_of(mode)}</div>
            </div>
            <span
                class=move || if own() { "agent-row__model mono" } else { "agent-row__model" }
                data-testid="agent-model"
            >
                {shown_model}
            </span>
            <button
                class="btn btn--sm"
                type="button"
                aria-expanded=move || expanded().to_string()
                aria-controls=ids.editor
                on:click=toggle
            >
                {move || if expanded() { "Fechar" } else { "Editar" }}
            </button>
        </div>
        {move || expanded().then(|| editor_view(shared, editor, editors, open))}
    }
}

fn editor_view(
    shared: Shared,
    editor: Editor,
    editors: RwSignal<Vec<Editor>>,
    open: RwSignal<Option<&'static str>>,
) -> impl IntoView {
    let ids = ids_of(editor.mode);
    let size = move || size_words(&editor.instruction.get());
    let counter_class = move || {
        if too_long(&editor.instruction.get()) {
            "agent-count is-over"
        } else {
            "agent-count"
        }
    };
    let chosen = Signal::derive(move || editor.model.get().unwrap_or_default());
    let choose = move |model: String| {
        editor.model.set(Some(model));
        editor.picking.set(false);
    };
    let cancel_pick = move || editor.picking.set(false);
    let use_typed = move || {
        let id = editor.typed.get_untracked().trim().to_string();
        if !id.is_empty() {
            editor.model.set(Some(id));
            editor.typed.set(String::new());
            editor.picking.set(false);
        }
    };
    view! {
        <div class="item item--stack agent-editor" id=ids.editor data-testid="agent-editor">
            <div class="agent-field">
                <div class="agent-field__head">
                    <label class="agent-field__label" for=ids.instruction>"Instrução"</label>
                    <span class=counter_class id=ids.size>{size}</span>
                </div>
                <textarea
                    class="field agent-instruction"
                    id=ids.instruction
                    rows="5"
                    aria-describedby=ids.size
                    prop:value=move || editor.instruction.get()
                    on:input=move |event| {
                        editor.notice.set(None);
                        editor.instruction.set(event_target_value(&event));
                    }
                    disabled=move || editor.busy.get()
                ></textarea>
                {move || {
                    editor
                        .failure
                        .get()
                        .map(|message| view! { <p class="note note--error" role="alert" data-testid="agent-error">{message}</p> })
                }}
            </div>
            <div class="agent-field">
                <div class="agent-field__head">
                    <span class="agent-field__label">"Modelo"</span>
                </div>
                <div class="agent-model">
                    <span class=move || if editor.model.with(Option::is_some) { "agent-model__current mono" } else { "agent-model__current" }>
                        {move || model_words(editor.model.get().as_deref())}
                    </span>
                    <button
                        class="btn btn--ghost btn--sm"
                        type="button"
                        aria-expanded=move || editor.picking.get().to_string()
                        disabled=move || editor.busy.get()
                        on:click=move |_| editor.picking.update(|open| *open = !*open)
                    >
                        "Trocar"
                    </button>
                    {move || {
                        editor.model.with(Option::is_some).then(|| {
                            view! {
                                <button
                                    class="btn btn--ghost btn--sm"
                                    type="button"
                                    disabled=move || editor.busy.get()
                                    on:click=move |_| {
                                        editor.model.set(None);
                                        editor.picking.set(false);
                                    }
                                >
                                    "Usar o padrão do projeto"
                                </button>
                            }
                        })
                    }}
                </div>
                {move || {
                    editor.picking.get().then(|| match shared.catalog.get() {
                        CatalogView::Failed(_) => view! {
                            {local_panel::choices(shared, chosen, choose)}
                            <div class="agent-model__typed">
                                <label class="sr-only" for=ids.typed>"Id do modelo"</label>
                                <input
                                    class="field field--mono"
                                    id=ids.typed
                                    type="text"
                                    placeholder="vendor/modelo"
                                    prop:value=move || editor.typed.get()
                                    on:input=move |event| editor.typed.set(event_target_value(&event))
                                    on:keydown=move |event: leptos::web_sys::KeyboardEvent| {
                                        if event.key() == "Enter" {
                                            event.prevent_default();
                                            use_typed();
                                        }
                                    }
                                />
                                <button class="btn btn--sm" type="button" on:click=move |_| use_typed()>"Usar"</button>
                                <button class="btn btn--ghost btn--sm" type="button" on:click=move |_| model_picker::reload(shared)>
                                    "Tentar a lista de novo"
                                </button>
                            </div>
                        }
                        .into_any(),
                        _ => model_picker::catalog_picker(shared, ids.models, chosen, choose, cancel_pick, editor.picker_error)
                            .into_any(),
                    })
                }}
            </div>
            <div class="agent-editor__foot">
                <button
                    class="btn btn--ghost btn--sm"
                    type="button"
                    disabled=move || editor.busy.get()
                    on:click=move |_| restore(shared, editor, editors)
                >
                    "Restaurar padrão"
                </button>
                {move || {
                    editor
                        .notice
                        .get()
                        .map(|words| view! { <span class="note note--ok" role="status">{words}</span> })
                }}
                <span class="agent-editor__spacer"></span>
                <button
                    class="btn btn--ghost btn--sm"
                    type="button"
                    disabled=move || editor.busy.get()
                    on:click=move |_| {
                        editor.reset();
                        open.set(None);
                    }
                >
                    "Cancelar"
                </button>
                <button
                    class="btn btn--primary btn--sm"
                    type="button"
                    disabled=move || editor.busy.get() || !editor.savable()
                    on:click=move |_| save(shared, editor, editors)
                >
                    "Salvar"
                </button>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn agent(mode: &str, instruction: &str, model: Option<&str>) -> Agent {
        Agent {
            mode: mode.to_string(),
            name: "Nome".to_string(),
            instruction: instruction.to_string(),
            model: model.map(str::to_string),
        }
    }

    fn all_three() -> String {
        serde_json::json!([
            {"mode": "review", "name": "Revisão", "instruction": "a", "model": null},
            {"mode": "build", "name": "Construção", "instruction": "b", "model": null},
            {"mode": "docs", "name": "Documentação", "instruction": "c", "model": "vendor/m"}
        ])
        .to_string()
    }

    #[test]
    fn a_reply_with_one_agent_per_mode_is_read() {
        let agents = settle(Outcome::Resolved(all_three())).expect("the three agents are read");
        assert_eq!(agents.len(), 3);
        assert_eq!(agents[2].model.as_deref(), Some("vendor/m"));
    }

    #[test]
    fn a_reply_that_misses_a_mode_or_repeats_one_is_unexpected() {
        let missing = r#"[{"mode":"review","name":"R","instruction":"a","model":null}]"#;
        assert!(settle(Outcome::Resolved(missing.to_string())).is_err());
        let repeated = serde_json::json!([
            {"mode": "review", "name": "R", "instruction": "a", "model": null},
            {"mode": "review", "name": "R", "instruction": "a", "model": null},
            {"mode": "docs", "name": "D", "instruction": "c", "model": null}
        ])
        .to_string();
        assert!(settle(Outcome::Resolved(repeated)).is_err());
    }

    #[test]
    fn a_reply_with_an_unknown_field_is_unexpected() {
        let extra = serde_json::json!([
            {"mode": "review", "name": "R", "instruction": "a", "model": null, "permissions": "all"},
            {"mode": "build", "name": "C", "instruction": "b", "model": null},
            {"mode": "docs", "name": "D", "instruction": "c", "model": null}
        ])
        .to_string();
        assert!(settle(Outcome::Resolved(extra)).is_err());
    }

    #[test]
    fn an_unavailable_shell_is_a_failure_with_its_message() {
        let failure = settle(Outcome::Unavailable).expect_err("no shell, no agents");
        assert_eq!(failure.code, "unavailable");
    }

    #[test]
    fn the_payloads_carry_the_mode_and_the_model_or_null() {
        let saved: serde_json::Value =
            serde_json::from_str(&set_payload("review", "Oi.", None)).expect("JSON");
        assert_eq!(saved["input"]["mode"], "review");
        assert_eq!(saved["input"]["instruction"], "Oi.");
        assert!(saved["input"]["model"].is_null());
        let own: serde_json::Value =
            serde_json::from_str(&set_payload("docs", "Oi.", Some("vendor/m"))).expect("JSON");
        assert_eq!(own["input"]["model"], "vendor/m");
        let restored: serde_json::Value =
            serde_json::from_str(&restore_payload("build")).expect("JSON");
        assert_eq!(restored["input"]["mode"], "build");
    }

    fn draft(instruction: &str, model: Option<&str>) -> Draft {
        Draft {
            instruction: instruction.to_string(),
            model: model.map(str::to_string),
        }
    }

    #[test]
    fn the_list_says_the_project_model_when_the_agent_has_none() {
        assert_eq!(model_words(None), "Padrão do projeto");
        assert_eq!(model_words(Some("vendor/m")), "vendor/m");
    }

    #[test]
    fn each_mode_has_its_seal_and_no_label_ends_in_a_stop() {
        assert_eq!(permission_of("review"), "Só lê");
        assert_eq!(permission_of("build"), "Propõe");
        assert_eq!(permission_of("docs"), "Só .md");
        for mode in MODES {
            for words in [description_of(mode), permission_of(mode), name_of(mode)] {
                assert!(!words.ends_with('.'), "{words}");
            }
        }
    }

    #[test]
    fn a_draft_can_be_saved_only_when_it_has_text_fits_and_changes() {
        let saved = agent("review", "Oi.", None);
        let same = draft("Oi.", None);
        assert!(!can_save(&same, &saved), "an unchanged draft is not saved");
        let changed = draft("Outro.", None);
        assert!(can_save(&changed, &saved));
        let empty = draft("  ", None);
        assert!(!can_save(&empty, &saved));
        let over = draft(&"a".repeat(MAXIMUM_INSTRUCTION_BYTES + 1), None);
        assert!(!can_save(&over, &saved));
        let only_model = draft("Oi.", Some("vendor/m"));
        assert!(
            can_save(&only_model, &saved),
            "a new model alone is a change"
        );
    }

    #[test]
    fn the_size_counts_the_bytes_the_shell_counts() {
        assert_eq!(size_words("abc"), "3 B / 4 KiB");
        assert_eq!(size_words("á"), "2 B / 4 KiB");
        assert_eq!(size_words(&"a".repeat(1536)), "1,5 KiB / 4 KiB");
        assert!(!too_long(&"a".repeat(MAXIMUM_INSTRUCTION_BYTES)));
        assert!(too_long(&"a".repeat(MAXIMUM_INSTRUCTION_BYTES + 1)));
    }

    #[test]
    fn each_mode_has_its_own_ids_and_a_known_name() {
        let ids: Vec<&str> = MODES.iter().map(|mode| ids_of(mode).instruction).collect();
        assert_eq!(ids.len(), 3);
        assert!(ids[0] != ids[1] && ids[1] != ids[2] && ids[0] != ids[2]);
        assert_eq!(static_mode("docs"), Some("docs"));
        assert_eq!(static_mode("other"), None);
    }
}
