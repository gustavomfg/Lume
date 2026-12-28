//! Conversas: the saved conversations of the current project. A conversation opens to its messages, newest page first, each
//! with the question and every agent's answer the save kept apart in the metadata. The answers are untrusted text and go
//! through the same Markdown reader as a live one. From here a conversation can be continued in the chat, or deleted.

use leptos::prelude::*;
use lume_core::contracts::{Conversation, Message, Role};
use lume_core::ipc::brain::BrainMemoryExtraction;
use lume_core::ipc::conversations::{ConversationCursor, ConversationPage};
use lume_core::library::MessagePage;
use serde::Deserialize;
use serde_json::json;

use crate::agents_panel;
use crate::chat_panel::ChatState;
use crate::dom;
use crate::ipc::{self, Failure, Outcome};
use crate::library_panel::{self, confirmation, date_words};
use crate::markdown;
use crate::sidebar::Shared;

const LIST: &str = "conversations_list";
const MESSAGES: &str = "conversation_messages";
const DELETE: &str = "conversations_delete";
const EXTRACT: &str = "brain_extract";

/// The conversations and the messages of one page. A message holds every answer of its question, so its page is short.
const CONVERSATIONS_PAGE: usize = 30;
const MESSAGES_PAGE: usize = 10;
/// The start of a block of memories in an answer, which `brain_extract` reads.
const MEMORY_BLOCK: &str = "```lume-memories";

const DELETE_WORDS: &str = "A conversa é apagada com as mensagens, as sugestões e as memórias ligadas a ela. Não há como desfazer. Os arquivos do projeto não são tocados.";

/// What a list shows: its read, its rows, or why there are none.
#[derive(Debug, Clone, PartialEq)]
enum View<T> {
    Loading,
    Ready(T),
    Failed(String),
}

/// The metadata of a saved question. It comes from the store, and every field may be missing.
#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
struct Saved {
    question: Option<String>,
    #[serde(default)]
    agents: Vec<SavedAgent>,
}

#[derive(Debug, Clone, Default, PartialEq, Deserialize)]
#[serde(default)]
struct SavedAgent {
    mode: String,
    name: String,
    model: String,
    answer: String,
}

/// The question and the answers of a message. A message without readable metadata is one answer, with its text.
fn saved_of(message: &Message) -> Saved {
    let read = message
        .metadata
        .as_deref()
        .and_then(|text| serde_json::from_str::<Saved>(text).ok())
        .unwrap_or_default();
    if !read.agents.is_empty() {
        return read;
    }
    Saved {
        question: read.question,
        agents: vec![SavedAgent {
            answer: message.content.clone(),
            ..SavedAgent::default()
        }],
    }
}

fn list_payload(workspace: &str, cursor: Option<&ConversationCursor>) -> String {
    let mut input = json!({ "workspace": workspace, "limit": CONVERSATIONS_PAGE });
    if let Some(cursor) = cursor {
        input["cursor"] = json!(cursor);
    }
    json!({ "input": input }).to_string()
}

fn messages_payload(conversation: &str, offset: usize) -> String {
    json!({ "input": { "conversationId": conversation, "offset": offset, "limit": MESSAGES_PAGE } })
        .to_string()
}

fn read<T: for<'de> Deserialize<'de>>(outcome: Outcome) -> Result<T, Failure> {
    let text = ipc::reply(outcome)?;
    serde_json::from_str(&text).map_err(|_| ipc::invalid_response())
}

/// The state of the area. It is made each time the area opens, so the list is read again.
#[derive(Clone, Copy)]
struct State {
    shared: Shared,
    chat: ChatState,
    list: RwSignal<View<Vec<Conversation>>>,
    cursor: RwSignal<Option<ConversationCursor>>,
    open: RwSignal<Option<Conversation>>,
    messages: RwSignal<View<Vec<Message>>>,
    older: RwSignal<bool>,
    /// Whether another page is being read, or a delete runs.
    busy: RwSignal<bool>,
    error: RwSignal<Option<String>>,
    confirming: RwSignal<Option<String>>,
    note: RwSignal<Option<&'static str>>,
}

impl State {
    fn shows(self, workspace: &str) -> bool {
        self.shared
            .current
            .try_get_untracked()
            .flatten()
            .is_some_and(|current| current == workspace)
            && !self.list.is_disposed()
    }

    /// Reads the first page, or the one after `cursor`.
    fn load(self, workspace: String, cursor: Option<ConversationCursor>) {
        let more = cursor.is_some();
        self.error.set(None);
        if more {
            self.busy.set(true);
        } else {
            self.list.set(View::Loading);
        }
        let payload = list_payload(&workspace, cursor.as_ref());
        ipc::call_with(LIST, &payload, move |outcome| {
            if !self.shows(&workspace) {
                return;
            }
            self.busy.set(false);
            match read::<ConversationPage>(outcome) {
                Ok(page) => {
                    self.cursor.set(page.next_cursor);
                    self.list.update(|list| match list {
                        View::Ready(items) if more => items.extend(page.items),
                        _ => *list = View::Ready(page.items),
                    });
                }
                Err(failure) if more => self.error.set(Some(failure.message)),
                Err(failure) => self.list.set(View::Failed(failure.message)),
            }
        });
    }

    fn open(self, conversation: Conversation) {
        self.note.set(None);
        self.confirming.set(None);
        self.open.set(Some(conversation.clone()));
        self.messages.set(View::Loading);
        self.read_messages(conversation.id, 0);
    }

    /// Reads the newest messages, or the ones before the `offset` newest.
    fn read_messages(self, id: String, offset: usize) {
        self.error.set(None);
        self.busy.set(offset > 0);
        ipc::call_with(MESSAGES, &messages_payload(&id, offset), move |outcome| {
            let open = self.open.try_get_untracked().flatten();
            if open.is_none_or(|open| open.id != id) {
                return;
            }
            self.busy.set(false);
            match read::<MessagePage>(outcome) {
                Ok(page) => {
                    self.older.set(page.has_more);
                    self.messages.update(|messages| match messages {
                        View::Ready(items) if offset > 0 => {
                            items.splice(0..0, page.items);
                        }
                        _ => *messages = View::Ready(page.items),
                    });
                }
                Err(failure) if offset > 0 => self.error.set(Some(failure.message)),
                Err(failure) => self.messages.set(View::Failed(failure.message)),
            }
        });
    }

    fn close(self) {
        self.open.set(None);
        self.confirming.set(None);
        self.error.set(None);
    }

    fn delete(self, id: String) {
        self.busy.set(true);
        self.error.set(None);
        ipc::call_with(
            DELETE,
            &json!({ "input": id }).to_string(),
            move |outcome| {
                let refused = ipc::reply(outcome).err();
                // One that is gone already leaves the list too.
                if refused
                    .as_ref()
                    .is_none_or(|failure| failure.code == "unknown-conversation")
                {
                    self.chat.forget(&id);
                    self.shared.suggestions_version.update(|n| *n += 1);
                    if self.list.is_disposed() {
                        return;
                    }
                    self.close();
                    self.busy.set(false);
                    self.note.set(Some("Conversa apagada."));
                    self.list.update(|list| {
                        if let View::Ready(items) = list {
                            items.retain(|item| item.id != id);
                        }
                    });
                } else if let Some(failure) = refused
                    && !self.list.is_disposed()
                {
                    self.busy.set(false);
                    self.confirming.set(None);
                    self.error.set(Some(failure.message));
                }
            },
        );
    }
}

/// The area: the list, or the conversation that is open.
pub fn panel(shared: Shared, chat: ChatState) -> impl IntoView {
    let state = State {
        shared,
        chat,
        list: RwSignal::new(View::Loading),
        cursor: RwSignal::new(None),
        open: RwSignal::new(None),
        messages: RwSignal::new(View::Loading),
        older: RwSignal::new(false),
        busy: RwSignal::new(false),
        error: RwSignal::new(None),
        confirming: RwSignal::new(None),
        note: RwSignal::new(None),
    };
    Effect::new(move |_| {
        let current = shared.current.get();
        state.close();
        state.note.set(None);
        state.cursor.set(None);
        if let Some(workspace) = current {
            state.load(workspace, None);
        }
    });
    view! {
        <div class="sugg" data-testid="conversations">
            {move || state.note.get().map(|words| view! { <p class="note note--ok" role="status">{words}</p> })}
            {move || match state.open.get() {
                Some(conversation) => conversation_view(state, conversation).into_any(),
                None => list_view(state).into_any(),
            }}
            {move || state.error.get().map(|message| view! { <p class="note note--error" role="alert">{message}</p> })}
        </div>
    }
}

fn list_view(state: State) -> impl IntoView {
    view! {
        <div>
            <h1 class="h1">"Conversas"</h1>
            <p class="lead">"As respostas que você salvou neste projeto. Elas ficam só neste computador."</p>
        </div>
        {move || {
            let Some(workspace) = state.shared.current.get() else {
                return library_panel::no_project().into_any();
            };
            match state.list.get() {
                View::Loading => view! { <p class="note" role="status">"Carregando conversas…"</p> }.into_any(),
                View::Failed(message) => {
                    library_panel::failed(message, move || state.load(workspace.clone(), None)).into_any()
                }
                View::Ready(items) if items.is_empty() => view! {
                    <div class="empty" data-testid="conversations-empty">
                        <h2 class="empty__title">"Nenhuma conversa salva"</h2>
                        <p class="empty__lead">"Use Salvar sob uma resposta para guardá-la aqui."</p>
                    </div>
                }
                .into_any(),
                View::Ready(items) => view! {
                    <div class="list">{items.into_iter().map(|item| row(state, item)).collect_view()}</div>
                    {move || state.cursor.get().map(|cursor| {
                        let workspace = workspace.clone();
                        view! {
                            <button
                                class="btn"
                                type="button"
                                disabled=move || state.busy.get()
                                on:click=move |_| state.load(workspace.clone(), Some(cursor.clone()))
                            >
                                "Carregar mais"
                            </button>
                        }
                    })}
                }
                .into_any(),
            }
        }}
    }
}

fn row(state: State, conversation: Conversation) -> impl IntoView {
    let opened = conversation.clone();
    view! {
        <div class="item" data-testid="conversation">
            <div class="item__txt">
                <div class="item__name">{conversation.title.clone()}</div>
                <div class="item__desc">{date_words(&conversation.updated_at)}</div>
            </div>
            <div class="item__control">
                <button
                    class="btn btn--sm"
                    type="button"
                    aria-label=format!("Abrir {}", conversation.title)
                    on:click=move |_| state.open(opened.clone())
                >
                    "Abrir"
                </button>
                {delete_button(state, &conversation)}
            </div>
            {delete_confirmation(state, conversation.id.clone())}
        </div>
    }
}

fn delete_button(state: State, conversation: &Conversation) -> impl IntoView + use<> {
    let id = conversation.id.clone();
    view! {
        <button
            class="btn btn--sm btn--ghost"
            type="button"
            id=format!("delete-{id}")
            aria-label=format!("Apagar {}", conversation.title)
            disabled=move || state.busy.get()
            on:click=move |_| state.confirming.set(Some(id.clone()))
        >
            "Apagar"
        </button>
    }
}

fn delete_confirmation(state: State, id: String) -> impl IntoView {
    let id = StoredValue::new(id);
    move || {
        let button = format!("delete-{}", id.get_value());
        state
            .confirming
            .with(|open| open.as_deref() == Some(id.get_value().as_str()))
            .then(|| {
                confirmation(
                    button,
                    DELETE_WORDS,
                    "Apagar conversa",
                    state.busy.into(),
                    move || state.delete(id.get_value()),
                    move || {
                        state.confirming.set(None);
                        dom::focus(&format!("delete-{}", id.get_value()));
                    },
                )
            })
    }
}

fn conversation_view(state: State, conversation: Conversation) -> impl IntoView {
    let id = conversation.id.clone();
    let continued = conversation.clone();
    view! {
        <div class="sugg__head">
            <div class="sugg__head-txt">
                <h1 class="h1">{conversation.title.clone()}</h1>
                <p class="lead">{format!("Atualizada em {}", date_words(&conversation.updated_at))}</p>
            </div>
            <div class="sugg__head-actions">
                <button class="btn btn--sm btn--ghost" type="button" on:click=move |_| state.close()>"Voltar"</button>
                <button
                    class="btn btn--sm btn--primary"
                    type="button"
                    data-testid="conversation-continue"
                    on:click=move |_| state.chat.resume(&continued)
                >
                    "Continuar"
                </button>
                {delete_button(state, &conversation)}
            </div>
        </div>
        {delete_confirmation(state, conversation.id.clone())}
        {move || {
            let id = id.clone();
            match state.messages.get() {
                View::Loading => view! { <p class="note" role="status">"Carregando mensagens…"</p> }.into_any(),
                View::Failed(message) => {
                    library_panel::failed(message, move || {
                        state.messages.set(View::Loading);
                        state.read_messages(id.clone(), 0);
                    }).into_any()
                }
                View::Ready(items) if items.is_empty() => view! {
                    <p class="note">"Esta conversa não tem mensagens. O Lume a criou para guardar sugestões."</p>
                }
                .into_any(),
                View::Ready(items) => {
                    let count = items.len();
                    view! {
                        {move || state.older.get().then(|| {
                            let id = id.clone();
                            view! {
                                <button class="btn" type="button" disabled=move || state.busy.get() on:click=move |_| state.read_messages(id.clone(), count)>
                                    "Carregar mensagens anteriores"
                                </button>
                            }
                        })}
                        <section class="thread" aria-label="Mensagens salvas">
                            {items.into_iter().map(message_view).collect_view()}
                        </section>
                    }
                    .into_any()
                }
            }
        }}
    }
}

fn message_view(message: Message) -> impl IntoView {
    if message.role == Role::User {
        return view! { <div class="msg-user">{message.content}</div> }.into_any();
    }
    let saved = saved_of(&message);
    let extract = message
        .content
        .to_ascii_lowercase()
        .contains(MEMORY_BLOCK)
        .then(|| extract_button(message.conversation_id.clone(), message.content.clone()));
    view! {
        {saved.question.map(|question| view! { <div class="msg-user">{question}</div> })}
        <div class="msg-ai" data-testid="saved-message">
            {saved.agents.into_iter().map(answer_view).collect_view()}
            <p class="note">{format!("Salva em {}", date_words(&message.created_at))}</p>
            {extract}
        </div>
    }
    .into_any()
}

/// One saved answer, drawn as a live one: the agent's head, then the text as Markdown without the machine's blocks.
fn answer_view(agent: SavedAgent) -> impl IntoView {
    let mode = agents_panel::static_mode(&agent.mode);
    let text = lume_core::proposal_block::shown_answer(
        &lume_core::suggestion_analysis::without_findings(&agent.answer),
    );
    view! {
        {(!agent.name.is_empty()).then(|| view! {
            <div class="msg-ai__head agent-head">
                {mode.map(|mode| view! { <span class="agent-icon agent-icon--sm" aria-hidden="true">{agents_panel::icon(mode)}</span> })}
                <span class="agent-head__name">{agent.name}</span>
                <span class="agent-head__model mono">{agent.model}</span>
            </div>
        })}
        <div class="msg-ai__body chat-answer md" data-testid="saved-answer">
            {markdown::parse(&text).into_iter().map(markdown::view).collect_view()}
        </div>
    }
}

/// Keeps the memories an answer proposes, as candidates. The shell reads the block; nothing is sent to a provider.
fn extract_button(conversation: String, content: String) -> impl IntoView {
    let busy = RwSignal::new(false);
    let result = RwSignal::new(None::<Result<String, String>>);
    let done = move || result.with(|result| matches!(result, Some(Ok(_))));
    let extract = move |_| {
        busy.set(true);
        let payload = json!({ "input": { "conversationId": conversation, "content": content } });
        ipc::call_with(EXTRACT, &payload.to_string(), move |outcome| {
            let _ = busy.try_set(false);
            let _ = result.try_set(Some(
                read::<BrainMemoryExtraction>(outcome)
                    .map_err(|failure| failure.message)
                    .and_then(|reply| match reply.warning {
                        Some(warning) => Err(warning),
                        None => Ok(extracted_words(reply.memories.len())),
                    }),
            ));
        });
    };
    view! {
        <div class="actions actions--start">
            <button class="btn btn--sm" type="button" data-testid="extract-memories" disabled=move || busy.get() || done() on:click=extract>
                "Guardar memórias desta resposta"
            </button>
        </div>
        {move || result.get().map(|result| match result {
            Ok(words) => view! { <p class="note note--ok" role="status">{words}</p> }.into_any(),
            Err(words) => view! { <p class="note note--error" role="alert">{words}</p> }.into_any(),
        })}
    }
}

fn extracted_words(count: usize) -> String {
    match count {
        0 => "Nenhuma memória válida neste bloco.".to_string(),
        1 => "1 memória espera sua aprovação em Memória.".to_string(),
        n => format!("{n} memórias esperam sua aprovação em Memória."),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn message(metadata: Option<&str>) -> Message {
        Message {
            id: "m".to_string(),
            conversation_id: "c".to_string(),
            role: Role::Assistant,
            content: "texto".to_string(),
            metadata: metadata.map(str::to_string),
            created_at: "2026-12-28T00:00:00.000Z".to_string(),
        }
    }

    #[test]
    fn a_saved_question_and_each_answer_come_back_apart() {
        let saved = saved_of(&message(Some(
            r#"{"question":"Q","agents":[{"mode":"review","name":"Revisão","model":"a/m","answer":"um"},{"answer":"dois"}]}"#,
        )));
        assert_eq!(saved.question.as_deref(), Some("Q"));
        assert_eq!(saved.agents.len(), 2);
        assert_eq!(saved.agents[1].answer, "dois");
    }

    #[test]
    fn a_message_without_readable_metadata_is_one_answer() {
        for metadata in [
            None,
            Some("{"),
            Some("[]"),
            Some(r#"{"agents":7}"#),
            Some("{}"),
        ] {
            let saved = saved_of(&message(metadata));
            assert_eq!(saved.agents.len(), 1, "{metadata:?}");
            assert_eq!(saved.agents[0].answer, "texto");
        }
    }

    #[test]
    fn the_first_page_has_no_cursor() {
        let read = |cursor| -> serde_json::Value {
            serde_json::from_str(&list_payload("/w", cursor)).expect("the payload is JSON")
        };
        assert_eq!(
            read(None),
            json!({ "input": { "workspace": "/w", "limit": 30 } })
        );
        let cursor = ConversationCursor {
            updated_at: "t".to_string(),
            id: "i".to_string(),
        };
        assert_eq!(
            read(Some(&cursor))["input"]["cursor"],
            json!({ "updatedAt": "t", "id": "i" })
        );
    }
}
