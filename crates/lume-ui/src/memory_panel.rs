//! Memória: what the person keeps about the current project. A memory starts as a candidate and is used only here: no
//! question carries it to the provider, and the screen says so. A delete asks for confirmation in place.

use leptos::prelude::*;
use lume_core::brain_memory::{
    BrainMemory, BrainMemoryKind, BrainMemorySource, BrainMemoryStatus, allowed_transition,
};
use lume_core::library::MemoryPage;
use lume_core::limits::collection_page::BRAIN_MEMORIES;
use serde_json::{Value, json};

use crate::dom;
use crate::ipc::{self, Failure};
use crate::library_panel::{self, confirmation, date_words};
use crate::select;
use crate::sidebar::Shared;

const LIST: &str = "brain_list";
const CREATE: &str = "brain_create";
const UPDATE: &str = "brain_update";
const DELETE: &str = "brain_delete";

const DELETE_WORDS: &str =
    "A memória é apagada deste projeto, com o histórico dela. Não há como desfazer.";

/// The request the person can paste in the chat, so an answer brings the block that `brain_extract` reads.
const EXTRACTION_REQUEST: &str = r#"Liste até 5 fatos ou decisões deste projeto que valem lembrar. Responda com um único bloco ```lume-memories em JSON: [{"kind":"decision","scope":"workspace","content":"..."}]. Os valores de kind são fact, decision, preference, constraint e learning."#;

const KINDS: [(BrainMemoryKind, &str, &str); 5] = [
    (BrainMemoryKind::Fact, "fact", "Fato"),
    (BrainMemoryKind::Decision, "decision", "Decisão"),
    (BrainMemoryKind::Preference, "preference", "Preferência"),
    (BrainMemoryKind::Constraint, "constraint", "Restrição"),
    (BrainMemoryKind::Learning, "learning", "Aprendizado"),
];

const FILTERS: [(Option<BrainMemoryStatus>, &str, &str); 5] = [
    (None, "all", "Todas"),
    (
        Some(BrainMemoryStatus::Candidate),
        "candidate",
        "Candidatas",
    ),
    (Some(BrainMemoryStatus::Active), "active", "Ativas"),
    (
        Some(BrainMemoryStatus::Outdated),
        "outdated",
        "Desatualizadas",
    ),
    (Some(BrainMemoryStatus::Archived), "archived", "Arquivadas"),
];

/// The moves the person can make, with the words of each button.
const MOVES: [(BrainMemoryStatus, &str); 3] = [
    (BrainMemoryStatus::Active, "Ativar"),
    (BrainMemoryStatus::Outdated, "Marcar como desatualizada"),
    (BrainMemoryStatus::Archived, "Arquivar"),
];

#[derive(Debug, Clone, PartialEq)]
enum View {
    Loading,
    Ready(Vec<BrainMemory>),
    Failed(String),
}

/// The memory the form writes: a new one, or an edit of a saved one.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Form {
    New,
    Edit(String),
}

#[derive(Clone, Copy)]
struct State {
    shared: Shared,
    list: RwSignal<View>,
    filter: RwSignal<&'static str>,
    more: RwSignal<bool>,
    busy: RwSignal<bool>,
    error: RwSignal<Option<String>>,
    form: RwSignal<Option<Form>>,
    kind: RwSignal<&'static str>,
    content: RwSignal<String>,
    confirming: RwSignal<Option<String>>,
    /// The number of the newest read; an older reply is dropped.
    reading: RwSignal<u64>,
}

fn kind_word(kind: BrainMemoryKind) -> (&'static str, &'static str) {
    KINDS
        .iter()
        .find(|(item, _, _)| *item == kind)
        .map_or(("fact", "Fato"), |(_, value, word)| (value, word))
}

fn status_word(status: BrainMemoryStatus) -> &'static str {
    match status {
        BrainMemoryStatus::Candidate => "Candidata",
        BrainMemoryStatus::Active => "Ativa",
        BrainMemoryStatus::Outdated => "Desatualizada",
        BrainMemoryStatus::Archived => "Arquivada",
    }
}

fn list_payload(workspace: &str, offset: usize, filter: &str) -> String {
    let mut input = json!({ "workspace": workspace, "offset": offset, "limit": BRAIN_MEMORIES });
    if let Some((Some(status), _, _)) = FILTERS.iter().find(|(_, value, _)| *value == filter) {
        input["status"] = json!(status);
    }
    json!({ "input": input }).to_string()
}

impl State {
    fn load(self, offset: usize) {
        let Some(workspace) = self.shared.current.get_untracked() else {
            return;
        };
        let number = self.reading.get_untracked() + 1;
        self.reading.set(number);
        if offset == 0 {
            self.list.set(View::Loading);
        }
        self.busy.set(offset > 0);
        self.error.set(None);
        let payload = list_payload(&workspace, offset, self.filter.get_untracked());
        ipc::call_with(LIST, &payload, move |outcome| {
            if self.reading.try_get_untracked() != Some(number) {
                return;
            }
            self.busy.set(false);
            let page = ipc::reply(outcome).and_then(|text| {
                serde_json::from_str::<MemoryPage>(&text).map_err(|_| ipc::invalid_response())
            });
            match page {
                Ok(page) => {
                    self.more.set(page.has_more);
                    self.list.update(|list| match list {
                        // A change moves its memory to the top, so a later page can repeat one that is on screen.
                        View::Ready(items) if offset > 0 => {
                            for memory in page.items {
                                if !items.iter().any(|item| item.id == memory.id) {
                                    items.push(memory);
                                }
                            }
                        }
                        _ => *list = View::Ready(page.items),
                    });
                }
                Err(failure) if offset > 0 => self.error.set(Some(failure.message)),
                Err(failure) => self.list.set(View::Failed(failure.message)),
            }
        });
    }

    /// Runs a write with the project in its input. The list is read again after it, so the order is the store's.
    fn write(self, command: &'static str, mut input: Value) {
        let Some(workspace) = self.shared.current.get_untracked() else {
            return;
        };
        input["workspace"] = json!(workspace);
        self.busy.set(true);
        self.error.set(None);
        ipc::call_with(
            command,
            &json!({ "input": input }).to_string(),
            move |outcome| {
                if self.busy.is_disposed()
                    || self.shared.current.get_untracked().as_deref() != Some(workspace.as_str())
                {
                    return;
                }
                self.busy.set(false);
                match ipc::reply(outcome) {
                    Ok(_) => {
                        self.form.set(None);
                        self.confirming.set(None);
                        self.load(0);
                    }
                    Err(failure) => self.error.set(Some(refusal_words(failure))),
                }
            },
        );
    }

    fn save(self) {
        let content = self.content.get_untracked().trim().to_string();
        let kind = self.kind.get_untracked();
        match self.form.get_untracked() {
            Some(Form::New) => self.write(CREATE, json!({ "kind": kind, "content": content })),
            Some(Form::Edit(id)) => self.write(
                UPDATE,
                json!({ "memoryId": id, "kind": kind, "content": content }),
            ),
            None => {}
        }
    }

    fn edit(self, form: Form, kind: &'static str, content: String) {
        self.error.set(None);
        self.confirming.set(None);
        self.kind.set(kind);
        self.content.set(content);
        self.form.set(Some(form));
        dom::next_frame(|| dom::focus("memory-content"));
    }
}

/// The contract refuses a text that looks like a credential with the general code, so the words name the reasons.
fn refusal_words(failure: Failure) -> String {
    if failure.code == "invalid-input" {
        "A memória não foi salva: escreva de 1 a 8.000 caracteres, sem chaves nem senhas."
            .to_string()
    } else {
        failure.message
    }
}

pub fn panel(shared: Shared) -> impl IntoView {
    let state = State {
        shared,
        list: RwSignal::new(View::Loading),
        filter: RwSignal::new("all"),
        more: RwSignal::new(false),
        busy: RwSignal::new(false),
        error: RwSignal::new(None),
        form: RwSignal::new(None),
        kind: RwSignal::new("fact"),
        content: RwSignal::new(String::new()),
        confirming: RwSignal::new(None),
        reading: RwSignal::new(0),
    };
    Effect::new(move |_| {
        shared.current.track();
        state.filter.track();
        state.form.set(None);
        state.confirming.set(None);
        state.load(0);
    });
    let has_project = move || shared.current.with(Option::is_some);
    view! {
        <div class="sugg" data-testid="memory">
            <div class="sugg__head">
                <div class="sugg__head-txt">
                    <h1 class="h1">"Memória do projeto"</h1>
                    <p class="lead" data-testid="memory-local">
                        "Fatos e decisões que você quer lembrar. Ficam só neste computador: o Lume não envia memórias ao modelo."
                    </p>
                </div>
                <div class="sugg__head-actions">
                    <button
                        class="btn btn--primary"
                        type="button"
                        disabled=move || !has_project() || state.busy.get()
                        on:click=move |_| state.edit(Form::New, "fact", String::new())
                    >
                        "Nova memória"
                    </button>
                </div>
            </div>
            {move || (state.form.get() == Some(Form::New)).then(|| form_view(state))}
            {move || state.error.get().map(|message| view! { <p class="note note--error" role="alert">{message}</p> })}
            {move || has_project().then(|| view! {
                <div class="pick sugg__filter">
                    <label class="pick__label" for="memory-status">"Status:"</label>
                    {select::select(
                        "memory-status",
                        select::choices_of(&FILTERS),
                        Signal::derive(move || state.filter.get().to_string()),
                        "",
                        Signal::derive(|| false),
                        move |value| state.filter.set(value),
                    )}
                </div>
            })}
            {move || list_view(state)}
            {extraction_help()}
        </div>
    }
}

fn list_view(state: State) -> AnyView {
    if state.shared.current.with(Option::is_none) {
        return library_panel::no_project().into_any();
    }
    match state.list.get() {
        View::Loading => view! { <p class="note" role="status">"Carregando memórias…"</p> }.into_any(),
        View::Failed(message) => library_panel::failed(message, move || state.load(0)).into_any(),
        View::Ready(items) if items.is_empty() => view! {
            <div class="empty" data-testid="memory-empty">
                <h2 class="empty__title">"Nenhuma memória aqui"</h2>
                <p class="empty__lead">"Escreva a primeira em Nova memória, ou guarde as de uma resposta salva em Conversas."</p>
            </div>
        }
        .into_any(),
        View::Ready(items) => {
            let count = items.len();
            view! {
                <div class="list">{items.into_iter().map(|item| row(state, item)).collect_view()}</div>
                {move || state.more.get().then(|| view! {
                    <button class="btn" type="button" disabled=move || state.busy.get() on:click=move |_| state.load(count)>
                        "Carregar mais"
                    </button>
                })}
            }
            .into_any()
        }
    }
}

fn row(state: State, memory: BrainMemory) -> impl IntoView {
    let (kind, word) = kind_word(memory.kind);
    let source = match memory.source_type {
        BrainMemorySource::Manual => "escrita por você",
        _ => "vinda de uma resposta",
    };
    let meta = format!("{word} · {source} · {}", date_words(&memory.updated_at));
    let id = StoredValue::new(memory.id.clone());
    let content = StoredValue::new(memory.content.clone());
    let status = memory.status;
    let moves = MOVES
        .into_iter()
        .filter(|(to, _)| allowed_transition(status, *to))
        .map(|(to, label)| {
            view! {
                <button
                    class="btn btn--sm"
                    type="button"
                    disabled=move || state.busy.get()
                    on:click=move |_| state.write(UPDATE, json!({ "memoryId": id.get_value(), "status": to }))
                >
                    {label}
                </button>
            }
        })
        .collect_view();
    let delete_id = move || format!("delete-{}", id.get_value());
    view! {
        <div class="item" data-testid="memory-item">
            <div class="item__txt">
                <p class="body memory__text">{memory.content.clone()}</p>
                <div class="item__desc">{meta}</div>
            </div>
            <span class="tag">{status_word(status)}</span>
            <div class="sugg-row__more">
                <div class="sugg-row__actions">
                    {moves}
                    <button
                        class="btn btn--sm btn--ghost"
                        type="button"
                        disabled=move || state.busy.get()
                        on:click=move |_| state.edit(Form::Edit(id.get_value()), kind, content.get_value())
                    >
                        "Editar"
                    </button>
                    <button
                        class="btn btn--sm btn--ghost"
                        type="button"
                        id=delete_id()
                        disabled=move || state.busy.get()
                        on:click=move |_| state.confirming.set(Some(id.get_value()))
                    >
                        "Apagar"
                    </button>
                </div>
                {move || (state.form.get() == Some(Form::Edit(id.get_value()))).then(|| form_view(state))}
                {move || state.confirming.with(|open| open.as_ref() == Some(&id.get_value())).then(|| confirmation(
                    delete_id(),
                    DELETE_WORDS,
                    "Apagar memória",
                    state.busy.into(),
                    move || state.write(DELETE, json!({ "memoryId": id.get_value() })),
                    move || {
                        state.confirming.set(None);
                        dom::focus(&delete_id());
                    },
                ))}
            </div>
        </div>
    }
}

fn form_view(state: State) -> impl IntoView {
    let empty = move || state.content.with(|text| text.trim().is_empty());
    view! {
        <div class="form" data-testid="memory-form">
            <div class="pick">
                <label class="pick__label" for="memory-kind">"Tipo:"</label>
                {select::select(
                    "memory-kind",
                    select::choices_of(&KINDS),
                    Signal::derive(move || state.kind.get().to_string()),
                    "",
                    state.busy.into(),
                    move |value| state.kind.set(value),
                )}
            </div>
            <label class="pick__label" for="memory-content">"Texto"</label>
            <textarea
                class="field agent-instruction"
                id="memory-content"
                rows="4"
                maxlength="8000"
                prop:value=move || state.content.get()
                on:input=move |event| state.content.set(event_target_value(&event))
            ></textarea>
            <div class="actions actions--start">
                <button class="btn btn--sm btn--primary" type="button" disabled=move || state.busy.get() || empty() on:click=move |_| state.save()>
                    "Salvar memória"
                </button>
                <button class="btn btn--sm btn--ghost" type="button" on:click=move |_| state.form.set(None)>"Cancelar"</button>
            </div>
        </div>
    }
}

/// How an answer can bring memories: the person asks for them, saves the answer, and keeps them from Conversas.
fn extraction_help() -> impl IntoView {
    let copied = RwSignal::new(None::<bool>);
    view! {
        <p class="note">
            "Para tirar memórias de uma conversa: copie o pedido, envie-o no chat, salve a resposta e abra-a em Conversas. Elas entram como candidatas."
        </p>
        <div class="actions actions--start">
            <button
                class="btn btn--sm"
                type="button"
                on:click=move |_| dom::copy_text(EXTRACTION_REQUEST, move |done| { let _ = copied.try_set(Some(done)); })
            >
                "Copiar pedido"
            </button>
            {move || copied.get().map(|done| view! {
                <p class="note" role="status">{if done { "Copiado." } else { "Não foi possível copiar." }}</p>
            })}
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_filter_is_a_status_or_nothing() {
        let read = |filter| -> Value {
            serde_json::from_str(&list_payload("/w", 0, filter)).expect("the payload is JSON")
        };
        assert_eq!(
            read("all"),
            json!({ "input": { "workspace": "/w", "offset": 0, "limit": 50 } })
        );
        assert_eq!(read("active")["input"]["status"], "active");
    }

    #[test]
    fn the_request_to_copy_describes_a_block_the_shell_reads() {
        let block = "```lume-memories\n[{\"kind\":\"decision\",\"scope\":\"workspace\",\"content\":\"...\"}]\n```";
        let read = lume_core::brain_memory::extract_candidates(block);
        assert_eq!(read.candidates.len(), 1);
        assert!(
            EXTRACTION_REQUEST
                .contains(r#"{"kind":"decision","scope":"workspace","content":"..."}"#)
        );
    }
}
