//! The conversation of the review mode: the questions and the answers of this window, the composer under them, and the save
//! of an answer into a conversation of its project, which the person asks for. The logic is in `chat.rs`; this module draws
//! it and calls the shell's commands.
//!
//! The question goes to the current project, which the sidebar chooses. A question is sent alone: the shell receives the
//! question and the project's files, not the earlier turns on screen. The state of each turn is its own signal, so the
//! stream of one answer updates only that answer.

use leptos::prelude::*;
use leptos::web_sys::KeyboardEvent;
use lume_core::contracts::Conversation;
use lume_core::limits::agents::MAXIMUM_AGENTS_PER_QUESTION;
use lume_core::limits::provider_chat::MAXIMUM_QUESTION_CHARACTERS;

use crate::agents_panel;
use crate::chat::{self, CreatedConversation, Phase, Session};
use crate::context_picker;
use crate::dom;
use crate::ipc;
use crate::local_panel;
use crate::markdown;
use crate::model_picker;
use crate::provider::{self, ConsentStatus, ProviderView};
use crate::sidebar::{self, Shared};
use crate::workspaces::WorkspacesView;

/// One agent's answer to a question: the agent, the answer's state, and the note of its copy button. Each answer is its own
/// signal, so the stream of one agent redraws only its card.
#[derive(Clone)]
pub struct Card {
    pub mode: &'static str,
    pub session: RwSignal<Session>,
    pub copy_note: RwSignal<Option<&'static str>>,
}

/// One question of the window and its answers, one card per agent. The turn keeps the question as it was sent, and the
/// card shown when the answers are in tabs.
#[derive(Clone)]
pub struct Turn {
    pub id: u64,
    pub question: String,
    pub cards: Vec<Card>,
    pub tab: RwSignal<usize>,
}

impl Turn {
    fn busy(&self) -> bool {
        self.cards
            .iter()
            .any(|card| card.session.with(Session::busy))
    }

    /// Whether the answers can be saved: none is still arriving, and at least one is complete and not saved yet.
    fn can_save(&self) -> bool {
        !self.busy()
            && self
                .cards
                .iter()
                .any(|card| card.session.with(Session::can_save))
    }

    fn saved(&self) -> bool {
        self.cards
            .iter()
            .any(|card| card.session.with(Session::saved))
    }
}

/// The chat's state. Every field is a signal, so the value is copied into each closure.
#[derive(Clone, Copy)]
pub struct ChatState {
    shared: Shared,
    /// The mode the question is asked in: `review`, `build` or `docs`. The app keeps it on the mode it shows.
    mode: RwSignal<&'static str>,
    /// The agents that answer the next question, in the order of the modes. The mode's agent alone by default.
    agents: RwSignal<Vec<&'static str>>,
    question: RwSignal<String>,
    turns: RwSignal<Vec<Turn>>,
    next_id: RwSignal<u64>,
    /// The conversation of the last save, with the project it belongs to. A save for that project reuses it.
    conversation: RwSignal<Option<(String, String)>>,
    save_busy: RwSignal<bool>,
    save_error: RwSignal<Option<String>>,
    /// The owner of the window. The signals of each question belong to it, not to the button that sent the question: that
    /// button is drawn again when the answer starts, and a signal that belonged to it would be dropped with it.
    owner: StoredValue<Option<Owner>, LocalStorage>,
    /// The consent of the current project, as the shell last said it, with the project it is about.
    consent: RwSignal<Option<(String, ProviderView<ConsentStatus>)>>,
    /// The project whose question waits for the permission card. The card shows only for the current project.
    awaiting: RwSignal<Option<String>>,
    consent_busy: RwSignal<bool>,
    consent_error: RwSignal<Option<String>>,
    /// The plan of the current project's context, with whether it is the person's choice. The consent card shows its
    /// numbers; the context line writes it.
    plan: RwSignal<Option<(context_picker::Plan, bool)>>,
    /// The title of the saved conversation that is being continued. `conversation` holds which one it is.
    resumed: RwSignal<Option<String>>,
}

impl ChatState {
    /// The agents of the next question, which the context line follows.
    pub fn agents_signal(self) -> RwSignal<Vec<&'static str>> {
        self.agents
    }

    /// The plan of the context, which the context line writes.
    pub fn plan_signal(self) -> RwSignal<Option<(context_picker::Plan, bool)>> {
        self.plan
    }

    pub fn new(shared: Shared) -> Self {
        Self {
            shared,
            mode: RwSignal::new("review"),
            agents: RwSignal::new(vec!["review"]),
            question: RwSignal::new(String::new()),
            turns: RwSignal::new(Vec::new()),
            next_id: RwSignal::new(0),
            conversation: RwSignal::new(None),
            save_busy: RwSignal::new(false),
            save_error: RwSignal::new(None),
            owner: StoredValue::new_local(Owner::current()),
            consent: RwSignal::new(None),
            awaiting: RwSignal::new(None),
            consent_busy: RwSignal::new(false),
            consent_error: RwSignal::new(None),
            plan: RwSignal::new(None),
            resumed: RwSignal::new(None),
        }
    }

    /// Makes a signal that lives as long as the window.
    fn in_window<T>(self, make: impl FnOnce() -> T) -> T {
        // The owner is copied out before it is used, so the arena is not borrowed while the signal is made.
        match self.owner.get_value() {
            Some(owner) => owner.with(make),
            None => make(),
        }
    }

    /// Reads the switch. Until the shell answers, nothing is sent.
    pub fn read_status(self) {
        let chat = self.shared.chat;
        ipc::call(chat::STATUS, move |outcome| {
            chat.set(provider::settle(outcome));
        });
    }

    /// Whether the permission card is asked for. A question that turned local meanwhile needs no permission.
    fn asks_permission(self) -> bool {
        self.awaiting.with(Option::is_some) && local_panel::leaves_the_machine(self.shared)
    }

    fn enabled(self) -> bool {
        self.chat_gate() == Gate::Ready
    }

    /// The chat switch, as the shell last said it.
    fn chat_gate(self) -> Gate {
        self.shared.chat.with(|view| match view {
            ProviderView::Ready(status) if status.enabled => Gate::Ready,
            ProviderView::Ready(_) => Gate::Missing,
            ProviderView::Loading => Gate::Loading,
            ProviderView::Failed(_) => Gate::Failed,
        })
    }

    /// The default model of the current project, as the shell last said it.
    fn model_gate(self) -> Gate {
        self.shared.bindings.with(|bindings| match bindings {
            Some(ProviderView::Ready(Some(bindings))) if bindings.default_binding.is_some() => {
                Gate::Ready
            }
            Some(ProviderView::Ready(_)) => Gate::Missing,
            Some(ProviderView::Failed(_)) => Gate::Failed,
            Some(ProviderView::Loading) | None => Gate::Loading,
        })
    }

    /// Whether the last question is still running.
    fn busy(self) -> bool {
        self.turns
            .with(|turns| turns.last().is_some_and(Turn::busy))
    }

    /// Whether the composer may send: the chat is on, a project with a model is chosen, the key is saved, the question has
    /// text, and no answer is running.
    fn can_send(self) -> bool {
        self.enabled()
            && self
                .shared
                .current
                .get()
                .is_some_and(|path| self.may_send(&path))
            && chat::question_is_sendable(&self.question.get())
            && !self.busy()
    }

    /// The local provider of the project's model: ready when it is on, or when the model is not a local one. When the agents
    /// asked have another provider that answers, the project's one does not hold the question back.
    fn local_gate(self) -> Gate {
        if local_panel::is_planned(self.shared) {
            return Gate::Ready;
        }
        let preset = self
            .shared
            .bindings
            .with(|bindings| local_panel::project_route(bindings).and_then(|route| route.preset()));
        match preset.map(|preset| self.shared.local.enabled(preset)) {
            None | Some(Some(true)) => Gate::Ready,
            Some(Some(false)) => Gate::Missing,
            Some(None) => self.shared.local.providers.with(|view| match view {
                ProviderView::Failed(_) => Gate::Failed,
                _ => Gate::Loading,
            }),
        }
    }

    /// The OpenRouter key, as the shell last said it. The chat sends only when a key is configured.
    /// A question that only local models answer needs none.
    fn key_gate(self) -> Gate {
        if !local_panel::leaves_the_machine(self.shared) {
            return Gate::Ready;
        }
        self.shared.key.with(|key| match key {
            ProviderView::Ready(status) if status.configured => Gate::Ready,
            ProviderView::Ready(_) => Gate::Missing,
            ProviderView::Loading => Gate::Loading,
            ProviderView::Failed(_) => Gate::Failed,
        })
    }

    /// Reads the permission of the current project when the project changes, and again when Ajustes close, so a permission
    /// given there is seen here.
    pub fn watch_consent(self) {
        let shared = self.shared;
        Effect::new(move |_| {
            let path = shared.current.get();
            let _ = shared.settings_open.get();
            self.awaiting.set(None);
            let Some(path) = path else {
                self.consent.set(None);
                return;
            };
            self.consent
                .set(Some((path.clone(), ProviderView::Loading)));
            let asked = path.clone();
            ipc::call_with(
                provider::CONSENT_STATUS,
                &provider::consent_payload(&path),
                move |outcome| {
                    if shared.current.get_untracked().as_deref() == Some(asked.as_str()) {
                        self.consent.set(Some((asked, provider::settle(outcome))));
                    }
                },
            );
        });
    }

    /// The permission of a project, as the shell last said it. A project whose reply has not come, or whose reply is for
    /// another project, is loading.
    /// Nothing of the project leaves this machine for a local model, so no permission is needed.
    fn permission_of(self, path: &str) -> Gate {
        if !local_panel::leaves_the_machine(self.shared) {
            return Gate::Ready;
        }
        self.consent.with(|consent| match consent {
            Some((known, ProviderView::Ready(status))) if known.as_str() == path => {
                if status.granted {
                    Gate::Ready
                } else {
                    Gate::Missing
                }
            }
            Some((known, ProviderView::Failed(_))) if known.as_str() == path => Gate::Failed,
            _ => Gate::Loading,
        })
    }

    /// Whether a question may be sent to this project now: the key is configured, and the project's permission is known,
    /// granted or not, so that a missing one can be asked for.
    fn may_send(self, path: &str) -> bool {
        self.key_gate() == Gate::Ready
            && self.model_gate() == Gate::Ready
            && self.local_gate() == Gate::Ready
            && matches!(self.permission_of(path), Gate::Ready | Gate::Missing)
    }

    /// Turns the chat on, from the line over the composer. The shell's reply is what the window then holds.
    fn turn_on(self) {
        let chat = self.shared.chat;
        ipc::call_with(
            chat::SET_ENABLED,
            &chat::switch_payload(true),
            move |outcome| {
                chat.set(provider::settle(outcome));
            },
        );
    }

    /// Gives the permission of a project, as the card asks. The shell's reply is what the chat then holds.
    fn grant(self, path: String) {
        self.consent_busy.set(true);
        self.consent_error.set(None);
        let asked = path.clone();
        ipc::call_with(
            provider::CONSENT_GRANT,
            &provider::consent_payload(&path),
            move |outcome| {
                self.consent_busy.set(false);
                match provider::settle::<ConsentStatus>(outcome) {
                    ProviderView::Ready(status) => {
                        if self.shared.current.get_untracked().as_deref() == Some(asked.as_str()) {
                            self.consent.set(Some((asked, ProviderView::Ready(status))));
                        }
                    }
                    ProviderView::Failed(failure) => self.consent_error.set(Some(failure.message)),
                    ProviderView::Loading => {}
                }
            },
        );
    }

    /// Sends the question about the current project. The turn is on screen before the call, so the first event has a place
    /// to go. A refusal of the shell is shown in that turn only.
    fn ask(self) {
        let Some(workspace) = self.shared.current.get_untracked() else {
            return;
        };
        let question = self.question.get_untracked();
        if !self.enabled() || !chat::question_is_sendable(&question) || self.busy() {
            return;
        }
        if [self.key_gate(), self.model_gate(), self.local_gate()] != [Gate::Ready; 3] {
            return;
        }
        match self.permission_of(&workspace) {
            Gate::Ready => {}
            Gate::Missing => {
                // Nothing is sent: the question stays in the composer, and the card asks for the permission.
                self.awaiting.set(Some(workspace));
                return;
            }
            Gate::Loading | Gate::Failed => return,
        }
        self.awaiting.set(None);
        let question = question.trim().to_string();
        let agents = self.agents.get_untracked();
        // One card per agent, each with its own run, on screen before the call, so the first event has a place to go.
        let mut cards = Vec::with_capacity(agents.len());
        let mut routes = Vec::with_capacity(agents.len());
        for mode in agents.iter().copied() {
            let session = self.in_window(|| RwSignal::new(Session::default()));
            let copy_note = self.in_window(|| RwSignal::new(None));
            let mut run = 0;
            session.update(|session| run = session.start(&workspace));
            cards.push(Card {
                mode,
                session,
                copy_note,
            });
            routes.push((mode, session, run));
        }
        let tab = self.in_window(|| RwSignal::new(0));
        let id = self.next_id.get_untracked();
        self.next_id.set(id + 1);
        self.turns.update(|turns| {
            turns.push(Turn {
                id,
                question: question.clone(),
                cards,
                tab,
            })
        });
        self.question.set(String::new());
        self.save_error.set(None);

        self.send(&workspace, &question, self.mode.get_untracked(), routes);
    }

    /// Sends a question for the agents of `routes`, each with the card and the run its events go to.
    fn send(
        self,
        workspace: &str,
        question: &str,
        mode: &'static str,
        routes: Vec<(&'static str, RwSignal<Session>, u64)>,
    ) {
        let shared = self.shared;
        let agents: Vec<&str> = routes.iter().map(|(agent, _, _)| *agent).collect();
        let refusals = routes.clone();
        let Some(channel) = ipc::channel(move |text: String| {
            // Each event names its agent, and goes to that agent's card only.
            let Some((agent, frame)) = chat::parse_agent_frame(&text) else {
                return;
            };
            if matches!(frame, chat::Frame::Proposed { .. }) {
                shared.changes_version.update(|n| *n += 1);
            }
            if let chat::Frame::Findings(outcome) = &frame
                && outcome.saved_any()
            {
                shared.suggestions_version.update(|n| *n += 1);
            }
            if let Some((_, session, run)) = routes.iter().find(|(mode, _, _)| *mode == agent) {
                let run = *run;
                session.update(|session| session.frame(run, frame));
            }
        }) else {
            for (_, session, run) in &refusals {
                let run = *run;
                session.update(|session| {
                    session.refused(run, "O Lume não conseguiu abrir a resposta.".to_string())
                });
            }
            return;
        };
        let payload = chat::send_payload(workspace, question, mode, &agents, &channel);
        ipc::call_with(chat::SEND, &payload, move |outcome| {
            // A refusal of the shell comes before any call: every card of the question shows it.
            if let Err(failure) = ipc::reply(outcome) {
                for (_, session, run) in &refusals {
                    let run = *run;
                    let message = failure.message.clone();
                    session.update(|session| session.refused(run, message));
                }
            }
        });
    }

    /// Asks one agent again, in its own card, after its answer ended incomplete. Only that agent is called; the other
    /// answers of the question stay as they are.
    fn retry(self, question: String, card: Card) {
        let workspace = card
            .session
            .with_untracked(|session| session.workspace().to_string());
        if !card.session.with_untracked(Session::incomplete)
            || self.busy()
            || !self.enabled()
            || self.key_gate() != Gate::Ready
            || self.permission_of(&workspace) != Gate::Ready
        {
            return;
        }
        let mut run = 0;
        card.session
            .update(|session| run = session.start(&workspace));
        self.send(
            &workspace,
            &question,
            card.mode,
            vec![(card.mode, card.session, run)],
        );
    }

    /// Stops the answer that is running. What arrived stays on screen, and nothing more is shown after the stop.
    fn cancel(self) {
        self.turns.with_untracked(|turns| {
            if let Some(turn) = turns.last() {
                for card in &turn.cards {
                    if card.session.with_untracked(Session::busy) {
                        card.session.update(|session| session.cancel());
                    }
                }
            }
        });
        ipc::call(chat::CANCEL, |_| {});
    }

    /// Starts a new conversation: the turns on screen are cleared, and the next save creates a conversation of its own. A
    /// question still running is stopped first, so nothing arrives into the new conversation.
    /// Keeps the mode the next question is asked in, as the window shows it: `review`, `build` or `docs`.
    /// The agents go back to the mode's agent alone.
    pub fn set_mode(self, mode: &'static str) {
        self.mode.set(mode);
        self.agents.set(vec![mode]);
    }

    pub fn new_conversation(self) {
        if self.busy() {
            self.cancel();
        }
        self.turns.set(Vec::new());
        self.conversation.set(None);
        self.resumed.set(None);
        self.question.set(String::new());
        self.save_error.set(None);
    }

    /// Continues a saved conversation: the chat opens empty, and the next save goes into that conversation. The model does
    /// not receive the earlier messages, as it does not receive the earlier turns of a live conversation.
    pub fn resume(self, conversation: &Conversation) {
        self.new_conversation();
        self.conversation.set(Some((
            conversation.workspace.clone(),
            conversation.id.clone(),
        )));
        self.resumed.set(Some(conversation.title.clone()));
        self.shared.chat_requests.update(|count| *count += 1);
    }

    /// Forgets a conversation that was deleted, so the next save creates one.
    pub fn forget(self, id: &str) {
        let current = self
            .conversation
            .with_untracked(|known| known.as_ref().is_some_and(|(_, known)| known == id));
        if current {
            self.conversation.set(None);
            self.resumed.set(None);
        }
    }

    /// Keeps the answers of one question in a conversation of its project: one message, with each agent's answer apart in its
    /// metadata. The conversation is created the first time, and reused after.
    fn save(self, turn: Turn) {
        if !turn.can_save() || self.save_busy.get_untracked() {
            return;
        }
        let mut answers = Vec::new();
        let mut marks = Vec::new();
        let mut workspace = String::new();
        for card in &turn.cards {
            card.session.with_untracked(|session| {
                if !session.can_save() {
                    return;
                }
                workspace = session.workspace().to_string();
                let (name, model) = session.agent().cloned().unwrap_or_else(|| {
                    (
                        agents_panel::name_of(card.mode).to_string(),
                        self.model_label(),
                    )
                });
                answers.push(chat::SavedAnswer {
                    mode: card.mode.to_string(),
                    name,
                    model,
                    // Saved as the screen shows it: the findings block went to Sugestões.
                    answer: lume_core::suggestion_analysis::without_findings(session.answer()),
                });
                marks.push((card.session, session.run()));
            });
        }
        if answers.is_empty() {
            return;
        }
        let (content, metadata) = chat::saved_message(&turn.question, &answers);
        self.save_busy.set(true);
        self.save_error.set(None);
        let known = self
            .conversation
            .get_untracked()
            .filter(|(known, _)| *known == workspace)
            .map(|(_, id)| id);
        match known {
            Some(id) => self.write_answer(marks, id, content, metadata),
            None => ipc::call_with(
                chat::CONVERSATION_CREATE,
                &chat::conversation_payload(&workspace),
                move |outcome| match ipc::reply(outcome) {
                    Ok(text) => match serde_json::from_str::<CreatedConversation>(&text) {
                        Ok(created) => {
                            self.conversation.set(Some((workspace, created.id.clone())));
                            self.resumed.set(None);
                            self.write_answer(marks, created.id, content, metadata);
                        }
                        Err(_) => self.fail_save(ipc::invalid_response().message),
                    },
                    Err(failure) => self.fail_save(failure.message),
                },
            ),
        }
    }

    fn write_answer(
        self,
        marks: Vec<(RwSignal<Session>, u64)>,
        conversation: String,
        content: String,
        metadata: serde_json::Value,
    ) {
        ipc::call_with(
            chat::SAVE_ASSISTANT,
            &chat::save_payload(&conversation, &content, &metadata),
            move |outcome| {
                self.save_busy.set(false);
                match ipc::reply(outcome) {
                    Ok(_) => {
                        for (session, run) in &marks {
                            let run = *run;
                            session.update(|session| session.mark_saved(run));
                        }
                    }
                    Err(failure) => {
                        // A conversation that was removed is created again on the next save.
                        if failure.code == "unknown-conversation" {
                            self.conversation.set(None);
                            self.resumed.set(None);
                        }
                        self.save_error.set(Some(failure.message));
                    }
                }
            },
        );
    }

    fn fail_save(self, message: String) {
        self.save_busy.set(false);
        self.save_error.set(Some(message));
    }

    /// The model of the current project, as the shell saved it, or the words for its absence.
    fn model_label(self) -> String {
        self.shared.bindings.with(|bindings| match bindings {
            Some(ProviderView::Ready(Some(bindings))) => bindings
                .default_binding
                .as_ref()
                .map(|model| model.label())
                .unwrap_or_else(|| "Sem modelo".to_string()),
            _ => "Sem modelo".to_string(),
        })
    }
}

/// The conversation: the switch, then each question and its answer, in order.
pub fn thread(state: ChatState) -> impl IntoView {
    // The conversation follows its end while the person is at it: a new question and the permission card scroll it into
    // view, and an answer that grows keeps it there. A person who scrolled up to read is left where they are, also when
    // the answer ends.
    let height = StoredValue::new(0.0_f64);
    Effect::new(move |previous: Option<usize>| {
        let count = state.turns.with(Vec::len);
        let _ = state.turns.with(|turns| {
            turns.last().map(|turn| {
                turn.cards
                    .iter()
                    .map(|card| card.session.with(|session| session.answer().len()))
                    .sum::<usize>()
            })
        });
        let awaiting = state.asks_permission();
        let force = previous != Some(count) || awaiting;
        // The blocks of the answer are drawn by their own effects, after this one: the heights are read in the next frame.
        dom::next_frame(move || {
            if let Some(previous) = height.try_get_value() {
                let _ = height.try_set_value(dom::follow_end(".main", previous, force));
            }
        });
        count
    });
    view! {
        <section class="thread" aria-label="Conversa" data-testid="chat">
            {move || resumed_view(state)}
            {move || empty_state(state)}
            <For
                each=move || state.turns.get()
                key=|turn| turn.id
                children=move |turn| turn_view(state, turn)
            />
            {consent_card(state)}
            {move || {
                state
                    .save_error
                    .get()
                    .map(|message| {
                        view! {
                            <p class="note" role="alert" data-testid="chat-save-error">{message}</p>
                        }
                    })
            }}
        </section>
    }
}

/// One question and its answers: the question on the right, then one card per agent. One answer is drawn alone, two side
/// by side, three in tabs. The save keeps every complete answer of the question.
fn turn_view(state: ChatState, turn: Turn) -> impl IntoView {
    let layout = chat::layout_of(turn.cards.len());
    let question = turn.question.clone();
    let answers = match layout {
        chat::Layout::Single => {
            let card = turn.cards[0].clone();
            card_view(
                state,
                question.clone(),
                card,
                Some(save_button(state, turn.clone())),
            )
            .into_any()
        }
        chat::Layout::Pair => view! {
            <div class="agent-cards agent-cards--pair">
                {turn
                    .cards
                    .iter()
                    .cloned()
                    .map(|card| {
                        let name = agents_panel::name_of(card.mode);
                        view! {
                            <section class="agent-card" aria-label=name>
                                {card_view(state, question.clone(), card, None)}
                            </section>
                        }
                    })
                    .collect_view()}
            </div>
        }
        .into_any(),
        chat::Layout::Tabs => tabs_view(state, turn.clone()).into_any(),
    };
    let several = layout != chat::Layout::Single;
    let saved_turn = turn.clone();
    view! {
        <div class="msg-user">{question}</div>
        <div class="msg-ai">
            {answers}
            {several.then(|| view! { <div class="msg-tools">{save_button(state, turn.clone())}</div> })}
            {move || {
                saved_turn
                    .saved()
                    .then(|| {
                        view! {
                            <p class="note" role="status" data-testid="chat-saved">
                                "Resposta salva na conversa do projeto."
                            </p>
                        }
                    })
            }}
        </div>
    }
}

/// The button that keeps the answers of a question in a conversation.
fn save_button(state: ChatState, turn: Turn) -> AnyView {
    let label = if turn.cards.len() > 1 {
        "Salvar respostas"
    } else {
        "Salvar"
    };
    let check = turn.clone();
    view! {
        <button
            class="tool"
            type="button"
            data-testid="chat-save"
            prop:disabled=move || !check.can_save() || state.save_busy.get()
            on:click=move |_| state.save(turn.clone())
        >
            {bookmark_icon()}
            {label}
        </button>
    }
    .into_any()
}

/// Three answers in tabs: one tab per agent, with its state, and the panel of the chosen one. Every panel stays drawn, so
/// an answer that arrives in a hidden tab is there when its tab is chosen. The arrow keys move between the tabs.
fn tabs_view(state: ChatState, turn: Turn) -> impl IntoView {
    let turn_question = turn.question.clone();
    let tab = turn.tab;
    let id = turn.id;
    let count = turn.cards.len();
    let tab_id = move |index: usize| format!("turn-{id}-tab-{index}");
    let panel_id = move |index: usize| format!("turn-{id}-panel-{index}");
    let go = move |index: usize| {
        tab.set(index);
        dom::focus(&tab_id(index));
    };
    let tabs = turn
        .cards
        .iter()
        .enumerate()
        .map(|(index, card)| {
            let session = card.session;
            let mode = card.mode;
            view! {
                <button
                    class="agent-tab"
                    type="button"
                    role="tab"
                    id=tab_id(index)
                    aria-controls=panel_id(index)
                    aria-selected=move || (tab.get() == index).to_string()
                    tabindex=move || if tab.get() == index { "0" } else { "-1" }
                    data-testid="agent-tab"
                    on:click=move |_| tab.set(index)
                    on:keydown=move |event: KeyboardEvent| match event.key().as_str() {
                        "ArrowRight" => {
                            event.prevent_default();
                            go((index + 1) % count);
                        }
                        "ArrowLeft" => {
                            event.prevent_default();
                            go((index + count - 1) % count);
                        }
                        _ => {}
                    }
                >
                    <span class="agent-icon agent-icon--sm" aria-hidden="true">{agents_panel::icon(mode)}</span>
                    <span class="agent-tab__name">{agents_panel::name_of(mode)}</span>
                    <span
                        class=move || session.with(|session| match session.phase() {
                            Phase::Failed(_) => "agent-tab__state is-bad",
                            Phase::Done => "agent-tab__state is-ok",
                            _ => "agent-tab__state",
                        })
                    >
                        {move || session.with(|session| chat::card_state(session.phase()))}
                    </span>
                </button>
            }
        })
        .collect_view();
    let panels = turn
        .cards
        .into_iter()
        .enumerate()
        .map(|(index, card)| {
            view! {
                <div
                    class=move || if tab.get() == index { "agent-panel" } else { "agent-panel is-off" }
                    role="tabpanel"
                    id=panel_id(index)
                    aria-labelledby=tab_id(index)
                    data-testid="agent-panel"
                >
                    {card_view(state, turn_question.clone(), card, None)}
                </div>
            }
        })
        .collect_view();
    view! {
        <div class="agent-tabs" role="tablist" aria-label="Respostas dos agentes">{tabs}</div>
        {panels}
    }
}

/// One agent's answer: its head (the agent, its seal, its state and its model), its text, what it proposed, what became of
/// its findings, and the tool that copies it. `save` is the save button, drawn with the copy when the answer is alone.
fn card_view(
    state: ChatState,
    question: String,
    card: Card,
    save: Option<AnyView>,
) -> impl IntoView {
    let retry_card = card.clone();
    let session = card.session;
    let copy_note = card.copy_note;
    let mode = card.mode;
    let phase = move || session.with(|session| session.phase().clone());
    let answer = move || session.with(|session| session.answer().to_string());
    // The agent that answers and its model, as the shell named them; before the shell names them, the mode's agent and
    // the project's model.
    let agent_name = move || {
        session
            .with(|session| session.agent().map(|(name, _)| name.clone()))
            .unwrap_or_else(|| agents_panel::name_of(mode).to_string())
    };
    let agent_model = move || {
        session
            .with(|session| session.agent().map(|(_, model)| model.clone()))
            .unwrap_or_else(|| state.model_label())
    };
    // The answer as Markdown blocks, each keyed by its position and content, so a streaming answer redraws only the
    // block that grows. A proposal block is shown as its one line, as before.
    let blocks = Memo::new(move |_| {
        session.with(|session| {
            markdown::keyed(&lume_core::proposal_block::shown_answer(
                &lume_core::suggestion_analysis::without_findings(session.answer()),
            ))
        })
    });
    // Only whether there is text decides that the answer area exists, so a new piece does not draw it again.
    let has_text = Memo::new(move |_| !blocks.with(Vec::is_empty));
    let copy = move |_| {
        let text = session.with_untracked(|session| session.answer().to_string());
        dom::copy_text(&text, move |copied| {
            copy_note.set(Some(if copied {
                "Copiado."
            } else {
                "Não foi possível copiar."
            }));
        });
    };
    view! {
        <div class="msg-ai__head agent-head" data-testid="answer-agent" data-agent=mode>
            <span class="agent-icon agent-icon--sm" aria-hidden="true">{agents_panel::icon(mode)}</span>
            <span class="agent-head__name">{agent_name}</span>
            {agents_panel::seal(mode)}
            <span
                class=move || session.with(|session| match session.phase() {
                    Phase::Failed(_) => "agent-head__state is-bad",
                    _ => "agent-head__state",
                })
                data-testid="agent-state"
            >
                {move || session.with(|session| chat::card_state(session.phase()))}
            </span>
            <span class="agent-head__model mono">{agent_model}</span>
        </div>
        {move || {
            has_text.get().then(|| {
                view! {
                    <div
                        class=move || {
                            if matches!(phase(), Phase::Answering) {
                                "msg-ai__body chat-answer md is-streaming"
                            } else {
                                "msg-ai__body chat-answer md"
                            }
                        }
                        data-testid="chat-answer"
                    >
                        <For
                            each=move || blocks.get()
                            key=|(key, _)| *key
                            children=|(_, node)| markdown::view(node)
                        />
                    </div>
                }
            })
        }}
        {move || match phase() {
            Phase::Failed(message) => view! {
                <p class="note" role="alert" data-testid="chat-error">{message}</p>
            }
            .into_any(),
            _ => ().into_any(),
        }}
        {move || {
            session.with(Session::incomplete).then(|| {
                let question = question.clone();
                let card = retry_card.clone();
                view! {
                    <div class="actions actions--start">
                        <button
                            class="btn btn--sm"
                            type="button"
                            data-testid="agent-retry"
                            prop:disabled=move || state.busy()
                            on:click=move |_| state.retry(question.clone(), card.clone())
                        >
                            "Tentar de novo"
                        </button>
                    </div>
                }
            })
        }}
        {move || {
            session.with(|session| session.proposals().cloned()).map(|(changes, refused, notice)| {
                proposals_view(state.shared, changes, refused, notice)
            })
        }}
        {move || {
            session.with(|session| session.findings().copied()).map(|outcome| {
                let words = chat::findings_words(&outcome);
                let open = outcome.saved_any().then(|| {
                    view! {
                        <button
                            class="findings-line"
                            type="button"
                            data-testid="chat-findings"
                            on:click=move |_| state.shared.suggestions_requests.update(|n| *n += 1)
                        >
                            "Abrir Sugestões"
                        </button>
                    }
                });
                view! {
                    <p class="note" role="status" data-testid="chat-findings-status">{words}</p>
                    {open}
                }
            })
        }}
        <p class="note" role="status" data-testid="chat-status">
            {move || chat::phase_words(&phase())}
        </p>
        <div class="msg-tools">
            <button
                class="tool"
                type="button"
                prop:disabled=move || answer().is_empty()
                on:click=copy
            >
                {copy_icon()}
                "Copiar"
            </button>
            {save}
            {move || copy_note.get().map(|words| view! { <span class="note" role="status">{words}</span> })}
        </div>
    }
}

/// What an answer proposed: the files of its changes, waiting in Construir, and how many blocks were not taken.
fn proposals_view(
    shared: Shared,
    changes: Vec<chat::ProposedChange>,
    refused: usize,
    notice: Option<String>,
) -> impl IntoView {
    let count = changes.len();
    // Markdown files wait in Documentar and the others in Construir; each place present gets its button.
    let docs = changes
        .iter()
        .any(|change| lume_core::file_change::is_markdown(&change.path));
    let code = changes
        .iter()
        .any(|change| !lume_core::file_change::is_markdown(&change.path));
    let title = match count {
        0 => "Nenhuma alteração proposta foi aceita.".to_string(),
        1 => "1 alteração proposta, esperando a sua aprovação.".to_string(),
        many => format!("{many} alterações propostas, esperando a sua aprovação."),
    };
    view! {
        <section class="card proposals" data-testid="chat-proposals">
            <p class="proposals__title">{title}</p>
            {(count > 0).then(|| {
                view! {
                    <ul class="proposals__files">
                        {changes
                            .into_iter()
                            .map(|change| view! { <li class="mono">{change.path}</li> })
                            .collect_view()}
                    </ul>
                }
            })}
            {notice.map(|text| view! { <p class="note" data-testid="chat-proposals-notice">{text}</p> })}
            {(refused > 0).then(|| {
                view! {
                    <p class="note" data-testid="chat-proposals-refused">
                        {if refused == 1 {
                            "1 bloco não foi aceito: caminho, nome ou tamanho não permitido.".to_string()
                        } else {
                            format!("{refused} blocos não foram aceitos: caminho, nome ou tamanho não permitido.")
                        }}
                    </p>
                }
            })}
            {(count > 0).then(|| {
                view! {
                    <div class="actions actions--start">
                        {code.then(|| view! {
                            <button
                                class="btn btn--primary btn--sm"
                                type="button"
                                data-testid="open-build"
                                on:click=move |_| shared.build_requests.update(|n| *n += 1)
                            >
                                "Revisar em Construir"
                            </button>
                        })}
                        {docs.then(|| view! {
                            <button
                                class=if code { "btn btn--sm" } else { "btn btn--primary btn--sm" }
                                type="button"
                                data-testid="open-docs"
                                on:click=move |_| shared.docs_requests.update(|n| *n += 1)
                            >
                                "Revisar em Documentar"
                            </button>
                        })}
                    </div>
                }
            })}
        </section>
    }
}

/// The id of the model pill, which takes the focus back when the picker closes.
const PILL_ID: &str = "composer-model-pill";

/// The composer under the conversation: the question box, the model, and the button that sends or stops the answer.
pub fn composer(state: ChatState) -> impl IntoView {
    let busy = Memo::new(move |_| state.busy());
    // The model picker over the composer. It opens from the pill when a project is chosen, and gives the focus back to
    // the pill when it closes.
    let picking = RwSignal::new(false);
    let close_picker = move || {
        picking.set(false);
        dom::focus(PILL_ID);
    };
    view! {
        <div class="composer-wrap">
            {move || {
                picking.get().then(|| {
                    view! {
                        <div class="popover-backdrop" aria-hidden="true" on:click=move |_| close_picker()></div>
                        <div class="popover" role="dialog" aria-label="Escolher o modelo" data-testid="composer-picker">
                            {model_picker::picker(state.shared, "composer-models", move |_| close_picker())}
                        </div>
                    }
                })
            }}
            {move || need_view(state)}
            <div class="composer">
                <div class="agent-chips" role="group" aria-label="Agentes da pergunta">
                    {agents_panel::MODES
                        .iter()
                        .copied()
                        .map(|mode| {
                            let on = move || state.agents.with(|agents| agents.contains(&mode));
                            view! {
                                <button
                                    class=move || if on() { "agent-chip is-on" } else { "agent-chip" }
                                    type="button"
                                    data-testid="agent-chip"
                                    data-agent=mode
                                    aria-pressed=move || on().to_string()
                                    title=move || {
                                        let count = state.agents.with(Vec::len);
                                        if on() && count == 1 {
                                            "Pelo menos um agente responde"
                                        } else if on() {
                                            "Desligar este agente"
                                        } else if count >= MAXIMUM_AGENTS_PER_QUESTION {
                                            "No máximo 3 agentes por pergunta"
                                        } else {
                                            "Ligar este agente"
                                        }
                                    }
                                    on:click=move |_| {
                                        state
                                            .agents
                                            .update(|agents| *agents = chat::toggle_agent(agents, mode, &agents_panel::MODES));
                                    }
                                >
                                    <span class="agent-icon agent-icon--sm" aria-hidden="true">{agents_panel::icon(mode)}</span>
                                    <span class="agent-chip__name">{agents_panel::name_of(mode)}</span>
                                    {agents_panel::seal(mode)}
                                </button>
                            }
                        })
                        .collect_view()}
                    <span class="agent-chips__cost" role="status" data-testid="agent-cost">
                        {move || chat::cost_words(state.agents.with(Vec::len)).unwrap_or_default()}
                    </span>
                    <button
                        class="icon-btn agent-chips__edit"
                        type="button"
                        data-testid="agent-edit"
                        aria-label="Editar o agente em Ajustes"
                        title="Editar o agente em Ajustes"
                        on:click=move |_| {
                            let first = state.agents.with_untracked(|agents| agents.first().copied());
                            state.shared.agent_edit.set(first);
                            state.shared.open_settings();
                        }
                    >
                        {sidebar::gear_icon()}
                    </button>
                </div>
                <label for="chat-question" class="sr-only">"Pergunte sobre o projeto"</label>
                <div class="grow" data-value=move || state.question.get()>
                <textarea
                    id="chat-question"
                    rows="1"
                    maxlength=MAXIMUM_QUESTION_CHARACTERS
                    placeholder=move || match sidebar::current_name(state.shared) {
                        Some(name) => format!("Pergunte sobre {name}…"),
                        None => "Adicione um projeto para perguntar".to_string(),
                    }
                    prop:value=move || state.question.get()
                    prop:disabled=move || state.shared.current.with(Option::is_none)
                    on:input=move |event| state.question.set(event_target_value(&event))
                    on:keydown=move |event: KeyboardEvent| {
                        if event.key() == "Enter" && !event.shift_key() && !event.is_composing() {
                            event.prevent_default();
                            if state.busy() {
                                return;
                            }
                            state.ask();
                        }
                    }
                ></textarea>
                </div>
                <div class="composer__bar">
                    <button
                        class="pill"
                        id=PILL_ID
                        type="button"
                        data-testid="composer-model"
                        aria-haspopup="dialog"
                        aria-expanded=move || picking.get().to_string()
                        on:click=move |_| {
                            if state.shared.current.with_untracked(Option::is_some) {
                                picking.update(|open| *open = !*open);
                            } else {
                                state.shared.open_settings();
                            }
                        }
                    >
                        <span
                            class=move || {
                                if [state.model_gate(), state.key_gate(), state.local_gate()] == [Gate::Ready; 3] {
                                    "dot"
                                } else {
                                    "dot dot--off"
                                }
                            }
                            aria-hidden="true"
                        ></span>
                        <span class="pill__name mono">{move || state.model_label()}</span>
                    </button>
                    <span class="composer__hint">"Enter envia · Shift+Enter quebra linha"</span>
                    {move || {
                        if busy.get() {
                            view! {
                                <button
                                    class="send send--stop"
                                    type="button"
                                    aria-label="Parar"
                                    data-testid="chat-cancel"
                                    on:click=move |_| state.cancel()
                                >
                                    {stop_icon()}
                                </button>
                            }
                            .into_any()
                        } else {
                            view! {
                                <button
                                    class="send"
                                    type="button"
                                    aria-label="Enviar"
                                    data-testid="chat-send"
                                    prop:disabled=move || !state.can_send()
                                    on:click=move |_| state.ask()
                                >
                                    {send_icon()}
                                </button>
                            }
                            .into_any()
                        }
                    }}
                </div>
            </div>
        </div>
    }
}

fn copy_icon() -> impl IntoView {
    view! {
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <rect x="9" y="9" width="12" height="12" rx="2" />
            <path d="M5 15H4a1 1 0 0 1-1-1V4a1 1 0 0 1 1-1h10a1 1 0 0 1 1 1v1" />
        </svg>
    }
}

fn bookmark_icon() -> impl IntoView {
    view! {
        <svg width="14" height="14" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M6 3h12v18l-6-4-6 4z" />
        </svg>
    }
}

fn send_icon() -> impl IntoView {
    view! {
        <svg width="16" height="16" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2.4" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M12 19V5M5 12l7-7 7 7" />
        </svg>
    }
}

fn stop_icon() -> impl IntoView {
    view! {
        <svg width="12" height="12" viewBox="0 0 24 24" aria-hidden="true">
            <rect x="4" y="4" width="16" height="16" rx="3" fill="currentColor" />
        </svg>
    }
}

/// What the chat knows of a precondition of a send: ready, missing, still being read, or not readable.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Gate {
    Ready,
    Missing,
    Loading,
    Failed,
}

/// The permission card, in the conversation. It appears when a question is sent to a project without the permission. The
/// question stays in the composer, and nothing is sent until the person allows the project here.
pub fn consent_card(state: ChatState) -> impl IntoView {
    move || {
        let (Some(path), Some(asked)) = (state.shared.current.get(), state.awaiting.get()) else {
            return ().into_any();
        };
        if path != asked || !state.asks_permission() {
            return ().into_any();
        }
        let granted = state.permission_of(&path) == Gate::Ready;
        let busy = state.consent_busy.get();
        let error = state.consent_error.get();
        let heading = match sidebar::current_name(state.shared) {
            Some(name) => format!("Enviar arquivos de {name} ao OpenRouter?"),
            None => "Enviar arquivos do projeto ao OpenRouter?".to_string(),
        };
        let allow_path = path.clone();
        view! {
            <section class="card consent" data-testid="consent-card" aria-labelledby="consent-title">
                <div class="consent__icon" aria-hidden="true">{shield_icon()}</div>
                <div>
                    <h3 id="consent-title">{heading}</h3>
                    {if granted {
                        view! {
                            <p class="body" role="status" data-testid="consent-granted">
                                "Permissão concedida neste projeto. Envie a pergunta quando quiser."
                            </p>
                        }
                        .into_any()
                    } else {
                        view! {
                            <p class="body">"Para responder a esta pergunta, o Lume envia ao OpenRouter (openrouter.ai), com o modelo escolhido:"</p>
                            <ul data-testid="consent-scope">
                                <li>"Sua pergunta. As respostas anteriores desta janela não são enviadas."</li>
                                <li>{files_line(state.plan.get())}</li>
                                <li>"A lista de nomes e tamanhos dos arquivos do projeto, até 2.000, sem conteúdo e sem os arquivos sensíveis ou ignorados."</li>
                                <li>{state.plan.get().map_or_else(
                                    || "Arquivos sensíveis, ignorados pelo .gitignore, de dependência, gerados e binários ficam de fora.".to_string(),
                                    |(plan, _)| context_picker::exclusion_words(&plan.exclusions),
                                )}</li>
                                <li>"Na análise de Sugestões, os títulos, o status e o motivo das sugestões anteriores do projeto."</li>
                            </ul>
                            <div class="actions">
                                <button
                                    class="btn btn--primary"
                                    type="button"
                                    data-testid="consent-allow"
                                    prop:disabled=busy
                                    on:click=move |_| state.grant(allow_path.clone())
                                >
                                    "Permitir neste projeto"
                                </button>
                                <button
                                    class="btn btn--ghost"
                                    type="button"
                                    data-testid="consent-later"
                                    prop:disabled=busy
                                    on:click=move |_| state.awaiting.set(None)
                                >
                                    "Agora não"
                                </button>
                            </div>
                        }
                        .into_any()
                    }}
                    {error.map(|message| {
                        view! { <p class="note" role="alert" data-testid="consent-error">{message}</p> }
                    })}
                </div>
            </section>
        }
        .into_any()
    }
}

/// The consent's line about the files: the real count and size of the plan, or the rule while the plan is read.
fn files_line(plan: Option<(context_picker::Plan, bool)>) -> String {
    match plan {
        Some((plan, custom)) => {
            let count = plan.included.len();
            format!(
                "O texto de {count} {} do projeto, cerca de {} mil tokens ({} KiB), {}, até 60% do contexto do modelo e no máximo 2 MiB por pedido.",
                if count == 1 { "arquivo" } else { "arquivos" },
                context_picker::thousands(plan.tokens),
                plan.bytes.div_ceil(1024),
                if custom { "escolhidos por você" } else { "escolhidos automaticamente em todas as pastas" },
            )
        }
        None => "O texto dos arquivos do projeto que couberem, escolhidos automaticamente em todas as pastas, até 60% do contexto do modelo e no máximo 2 MiB por pedido.".to_string(),
    }
}

/// What the chat still needs before it can send, first missing first, with the action that resolves it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Need {
    Project,
    ChatOff,
    LocalOff,
    Key,
    Model,
    Permission,
    Checking,
    Unreadable,
}

fn need_of(state: ChatState) -> Option<Need> {
    let path = state.shared.current.get()?;
    let gates = [
        (state.chat_gate(), Need::ChatOff),
        (state.local_gate(), Need::LocalOff),
        (state.key_gate(), Need::Key),
        (state.model_gate(), Need::Model),
        (state.permission_of(&path), Need::Permission),
    ];
    for (gate, need) in gates {
        match gate {
            Gate::Ready => {}
            Gate::Missing => return Some(need),
            Gate::Loading => return Some(Need::Checking),
            Gate::Failed => return Some(Need::Unreadable),
        }
    }
    None
}

/// The button of the line over the composer: its label and what it does.
type NeedAction = Option<(&'static str, Box<dyn Fn() + 'static>)>;

/// The line over the composer: what is missing, and a button that resolves it. Nothing is shown when the chat can send.
fn need_view(state: ChatState) -> AnyView {
    let need = if state.shared.current.with(Option::is_none) {
        Some(Need::Project)
    } else {
        need_of(state)
    };
    let Some(need) = need else {
        return ().into_any();
    };
    // Before the first question, the empty conversation already asks for a project or a key, with its own button.
    if matches!(need, Need::Project | Need::Key) && state.turns.with(Vec::is_empty) {
        return ().into_any();
    }
    let shared = state.shared;
    let (words, action): (&str, NeedAction) = match need {
        Need::Project => (
            "Adicione um projeto para perguntar.",
            Some(("Adicionar projeto", Box::new(move || shared.add_project()))),
        ),
        Need::ChatOff => (
            "O chat está desligado. Nada é enviado.",
            Some(("Ligar", Box::new(move || state.turn_on()))),
        ),
        Need::LocalOff => (
            "O provedor local deste modelo está desligado.",
            Some(("Abrir Ajustes", Box::new(move || shared.open_settings()))),
        ),
        Need::Key => (
            "Falta a chave do OpenRouter.",
            Some(("Adicionar chave", Box::new(move || shared.open_settings()))),
        ),
        Need::Model => (
            "Falta o modelo deste projeto.",
            Some(("Escolher modelo", Box::new(move || shared.open_settings()))),
        ),
        Need::Permission => (
            "Este projeto ainda não pode enviar arquivos.",
            Some((
                "Ver permissão",
                Box::new(move || state.awaiting.set(state.shared.current.get_untracked())),
            )),
        ),
        Need::Checking => ("Verificando…", None),
        Need::Unreadable => (
            "Não foi possível ler o estado do chat.",
            Some(("Abrir Ajustes", Box::new(move || shared.open_settings()))),
        ),
    };
    view! {
        <div class="need" role="status" data-testid="chat-need">
            <span class="need__text">{words}</span>
            {action.map(|(label, run)| {
                view! {
                    <button class="btn btn--sm" type="button" data-testid="chat-need-action" on:click=move |_| run()>
                        {label}
                    </button>
                }
            })}
        </div>
    }
    .into_any()
}

fn shield_icon() -> impl IntoView {
    view! {
        <svg width="18" height="18" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="2" stroke-linecap="round" stroke-linejoin="round" aria-hidden="true">
            <path d="M12 2 4 5v6c0 5 3.4 9.4 8 11 4.6-1.6 8-6 8-11V5z" />
        </svg>
    }
}

/// The line over a continued conversation: where the answers go, and that the earlier ones are not sent. It is shown only for
/// the conversation's own project, as the save uses it only there.
fn resumed_view(state: ChatState) -> Option<impl IntoView> {
    let current = state.shared.current.get()?;
    let (workspace, _) = state.conversation.get()?;
    let title = state.resumed.get()?;
    (workspace == current).then(|| {
        view! {
            <p class="note" role="status" data-testid="chat-resumed">
                {format!("Continuando “{title}”. As respostas que você salvar entram nesta conversa. O modelo não recebe as mensagens anteriores.")}
            </p>
        }
    })
}

/// What the conversation shows before its first question: the step that is missing first, or the project's own start.
fn empty_state(state: ChatState) -> AnyView {
    // The permission card takes the place of the start, so the card is in view with the composer under it.
    if state.turns.with(|turns| !turns.is_empty()) || state.asks_permission() {
        return ().into_any();
    }
    if state.shared.current.with(Option::is_none) {
        // Until the list has arrived, the window does not know yet whether a project exists.
        return match state.shared.projects.get() {
            WorkspacesView::Loading => view! {
                <section class="empty" data-testid="empty-loading">
                    <p class="empty__lead" role="status">"Carregando projetos…"</p>
                </section>
            }
            .into_any(),
            WorkspacesView::Failed(_) => view! {
                <section class="empty" data-testid="empty-projects-error">
                    <p class="empty__lead" role="status">"A lista de projetos não pôde ser lida. Tente de novo na barra lateral."</p>
                </section>
            }
            .into_any(),
            WorkspacesView::Ready(_) => no_project_view(state.shared).into_any(),
        };
    }
    match state.key_gate() {
        Gate::Missing => no_key_view(state.shared).into_any(),
        _ => suggestions_view(state).into_any(),
    }
}

/// The first question of a project, with the four suggestions. A suggestion fills the composer, and sends nothing.
/// The first question of a project in each mode: what the mode is for, what it may do, and four starting points.
fn start_of(
    mode: &str,
) -> (
    &'static str,
    &'static str,
    [(&'static str, &'static str); 4],
) {
    match mode {
        "build" => (
            "construir",
            "Cada alteração proposta espera a sua aprovação. Nada é executado.",
            [
                ("Corrigir um erro", "Descreva o que falha"),
                ("Adicionar um teste", "Para uma função existente"),
                ("Refatorar um trecho", "Sem mudar o comportamento"),
                ("Planejar uma mudança", "Quais arquivos ela tocaria"),
            ],
        ),
        "docs" => (
            "documentar",
            "Só arquivos Markdown. Cada alteração proposta espera a sua aprovação.",
            [
                ("Atualizar o README", "Com o estado atual do projeto"),
                ("Documentar um módulo", "O que faz e como usar"),
                ("Guia de contribuição", "Os passos para começar"),
                ("Notas da versão", "A partir das mudanças recentes"),
            ],
        ),
        _ => (
            "entender",
            "Somente leitura. Nada é executado nem alterado.",
            [
                ("Resumo do projeto", "O que é e como está organizado"),
                (
                    "Onde está a lógica principal?",
                    "Encontrar arquivos e funções",
                ),
                ("Riscos de segurança", "Pontos para revisar primeiro"),
                ("O que mudou recentemente", "Pelos arquivos escolhidos"),
            ],
        ),
    }
}

fn suggestions_view(state: ChatState) -> impl IntoView {
    let mode = state.mode.get();
    let (verb, lead, suggestions) = start_of(mode);
    let title = match sidebar::current_name(state.shared) {
        Some(name) => format!("O que você quer {verb} em {name}?"),
        None => format!("O que você quer {verb} neste projeto?"),
    };
    view! {
        <section class="empty" data-testid="empty-project">
            <div class="empty__icon" aria-hidden="true">{agents_panel::icon(mode)}</div>
            <h1 class="empty__title">{title}</h1>
            <p class="empty__lead">{lead}</p>
            <div class="suggest">
                {suggestions
                    .iter()
                    .map(|(text, note)| {
                        let text = *text;
                        view! {
                            <button type="button" on:click=move |_| state.question.set(text.to_string())>
                                {text}
                                <small>{*note}</small>
                            </button>
                        }
                    })
                    .collect_view()}
            </div>
        </section>
    }
}

/// The step before any question: a key is needed, and Ajustes is where it is added.
fn no_key_view(shared: Shared) -> impl IntoView {
    view! {
        <section class="empty" data-testid="empty-no-key">
            <div class="empty__icon" aria-hidden="true">{key_icon()}</div>
            <h1 class="empty__title">"Conecte um modelo para começar"</h1>
            <p class="empty__lead">"Cole a sua chave do OpenRouter. Ela fica no cofre do sistema e nunca volta para a tela. Para usar um modelo deste computador, ligue o Ollama ou o LM Studio em Ajustes."</p>
            <div class="actions">
                <button class="btn btn--primary" type="button" on:click=move |_| shared.open_settings()>
                    "Adicionar chave"
                </button>
            </div>
        </section>
    }
}

/// The step before any conversation: a project has to be added, with the system folder picker.
fn no_project_view(shared: Shared) -> impl IntoView {
    view! {
        <section class="empty" data-testid="empty-no-project">
            <div class="empty__icon" aria-hidden="true">{folder_icon()}</div>
            <h1 class="empty__title">"Adicione um projeto para começar"</h1>
            <p class="empty__lead">"Escolha a pasta de um projeto. O Lume só lê os arquivos; nada é alterado."</p>
            <div class="actions">
                <button
                    class="btn btn--primary"
                    type="button"
                    prop:disabled=move || shared.adding.get()
                    on:click=move |_| shared.add_project()
                >
                    "Adicionar projeto"
                </button>
            </div>
        </section>
    }
}

fn key_icon() -> impl IntoView {
    view! {
        <svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
            <circle cx="7.5" cy="15.5" r="4.5" />
            <path d="m10.7 12.3 9.3-9.3M17 6l3 3M14 9l3 3" />
        </svg>
    }
}

fn folder_icon() -> impl IntoView {
    view! {
        <svg width="24" height="24" viewBox="0 0 24 24" fill="none" stroke="currentColor" stroke-width="1.8" stroke-linecap="round" stroke-linejoin="round">
            <path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z" />
        </svg>
    }
}
