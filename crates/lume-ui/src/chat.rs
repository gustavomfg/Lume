//! The provider chat of the review panel: the shell's switch, the request, the frames of an answer, and the state of one
//! question. The chat is read-only, and the shell decides whether it is on: the interface shows what the shell reports and
//! never calls a provider itself. The logic is here, apart from the view, so that it is tested natively.
//!
//! A question has one run. A frame of an older run, or one that arrives after a cancel, is ignored, so a late event cannot
//! change the answer of a newer question.

use lume_core::limits::agents::MAXIMUM_AGENTS_PER_QUESTION;
use lume_core::limits::provider_chat::MAXIMUM_QUESTION_CHARACTERS;
use serde::Deserialize;
use serde_json::json;

/// The shell's command that reports the switch.
pub const STATUS: &str = "provider_chat_status";
/// The command that turns the chat on or off, from Ajustes or from the line over the composer.
pub const SET_ENABLED: &str = "provider_chat_set_enabled";

/// The payload of [`SET_ENABLED`].
pub fn switch_payload(enabled: bool) -> String {
    format!(r#"{{"input":{{"enabled":{enabled}}}}}"#)
}
/// The shell's command that starts a question. Its answer comes on the channel it is given.
pub const SEND: &str = "provider_chat_send";
/// The shell's command that stops the running question.
pub const CANCEL: &str = "provider_chat_cancel";
/// The shell's commands that keep an answer in a conversation, which the person asks for.
pub const CONVERSATION_CREATE: &str = "conversations_create";
pub const SAVE_ASSISTANT: &str = "ai_save_assistant";

/// The switch as the shell reports it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ChatStatus {
    pub enabled: bool,
    /// Whether the findings of an answer are saved in Sugestões. On when the shell does not say.
    #[serde(default = "on")]
    pub findings: bool,
}

fn on() -> bool {
    true
}

/// The command that turns the saving of findings on or off, from Ajustes.
pub const SET_FINDINGS: &str = "provider_chat_set_findings";

/// One event of an answer, as the shell sends it on the channel.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum Frame {
    /// The agent that answers and the model it uses, sent once before the first delta, so the answer can name them.
    Agent {
        name: String,
        model: String,
    },
    Delta {
        text: String,
    },
    /// The changes the answer proposed, recorded by the shell as pending, the blocks it refused, and the notice of the
    /// mode's rule when it refused one.
    Proposed {
        changes: Vec<ProposedChange>,
        refused: usize,
        #[serde(default)]
        notice: Option<String>,
    },
    /// What became of the findings of the answer, sent after a complete answer whatever happened to them.
    Findings(FindingsOutcome),
    Done,
    Failed {
        code: String,
    },
}

/// A change an answer proposed: the change in Construir, and its file.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
#[serde(deny_unknown_fields, rename_all = "camelCase")]
pub struct ProposedChange {
    pub id: String,
    pub path: String,
}

/// What became of the findings of an answer, as the shell reports them. The status and the counts are the shell's; the
/// words under the answer are the interface's, chosen by the status.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct FindingsOutcome {
    pub status: FindingsStatus,
    pub saved: usize,
    pub discarded: usize,
}

impl FindingsOutcome {
    /// Whether findings were stored in Sugestões, so the list there must be read again.
    pub fn saved_any(&self) -> bool {
        self.status == FindingsStatus::Saved && self.saved > 0
    }
}

/// The status of the findings of an answer, as the shell names it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum FindingsStatus {
    Off,
    Absent,
    Invalid,
    Empty,
    Discarded,
    Saved,
    Failed,
}

/// The line under an answer that says what became of its findings. Every status has words, so nothing is silent. The words
/// carry the counts only, never the text of the model.
pub fn findings_words(outcome: &FindingsOutcome) -> String {
    let plural = |count: usize, one: &str, many: &str| {
        if count == 1 {
            format!("1 {one}")
        } else {
            format!("{count} {many}")
        }
    };
    let refused = |count: usize| {
        format!(
            "{}, por limite ou repetição.",
            plural(count, "achado rejeitado", "achados rejeitados")
        )
    };
    match outcome.status {
        FindingsStatus::Off => {
            "Achados não salvos: o salvamento está desligado em Ajustes.".to_string()
        }
        FindingsStatus::Absent => {
            "O modelo não devolveu achados estruturados. Nada foi enviado para Sugestões."
                .to_string()
        }
        FindingsStatus::Invalid => {
            "Achados rejeitados: o bloco não lê como achados válidos. Nada foi enviado para Sugestões."
                .to_string()
        }
        FindingsStatus::Empty => "O bloco veio vazio: nenhum achado para Sugestões.".to_string(),
        FindingsStatus::Discarded => format!(
            "{} Nada foi enviado para Sugestões.",
            refused(outcome.discarded)
        ),
        FindingsStatus::Saved => {
            let saved = plural(
                outcome.saved,
                "achado enviado para Sugestões.",
                "achados enviados para Sugestões.",
            );
            if outcome.discarded == 0 {
                saved
            } else {
                format!("{saved} {}", refused(outcome.discarded))
            }
        }
        FindingsStatus::Failed => {
            "Não foi possível enviar os achados para Sugestões. Nada foi salvo.".to_string()
        }
    }
}

/// Reads one event without its agent. The channel always names the agent ([`parse_agent_frame`]); the tests read the
/// kinds of events with this.
#[cfg(test)]
pub fn parse_frame(text: &str) -> Option<Frame> {
    serde_json::from_str(text).ok()
}

/// One event of a question, with the agent whose answer it belongs to.
#[derive(Deserialize)]
struct AgentFrame {
    agent: String,
    #[serde(flatten)]
    frame: Frame,
}

/// Reads one event of a question with its agent: `review`, `build` or `docs`. An event without an agent, or of a kind
/// that is not known, is ignored.
pub fn parse_agent_frame(text: &str) -> Option<(String, Frame)> {
    let tagged: AgentFrame = serde_json::from_str(text).ok()?;
    Some((tagged.agent, tagged.frame))
}

/// The argument of a question: the project, the text, the mode it is asked in, the agents that answer it, and the
/// channel, which the shell's command takes as `onEvent`. Each agent is `review`, `build` or `docs`; the shell answers with
/// each one apart, under the rule of its own mode.
pub fn send_payload(
    workspace: &str,
    question: &str,
    mode: &str,
    agents: &[&str],
    channel: &str,
) -> String {
    json!({
        "input": { "workspace": workspace, "question": question, "mode": mode, "agents": agents },
        "onEvent": channel
    })
    .to_string()
}

/// The agents after a click on the chip of `agent`, in the order of `order`. A chip that is on turns off, unless it is
/// the last one on: a question always has an agent. A chip that is off turns on, unless the limit is reached.
pub fn toggle_agent(
    selected: &[&'static str],
    agent: &'static str,
    order: &[&'static str],
) -> Vec<&'static str> {
    let on = selected.contains(&agent);
    if on && selected.len() == 1 {
        return selected.to_vec();
    }
    if !on && selected.len() >= MAXIMUM_AGENTS_PER_QUESTION {
        return selected.to_vec();
    }
    order
        .iter()
        .copied()
        .filter(|mode| {
            if *mode == agent {
                !on
            } else {
                selected.contains(mode)
            }
        })
        .collect()
}

/// The note beside the chips when more than one agent answers: each agent is one call, so the cost multiplies.
pub fn cost_words(agents: usize) -> Option<String> {
    (agents >= 2).then(|| format!("{agents} agentes · o custo multiplica"))
}

/// How the answers of one question are laid out: one answer alone, two side by side, three in tabs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Layout {
    Single,
    Pair,
    Tabs,
}

pub fn layout_of(agents: usize) -> Layout {
    match agents {
        0 | 1 => Layout::Single,
        2 => Layout::Pair,
        _ => Layout::Tabs,
    }
}

/// The state of one agent's answer, in one word, for its card and its tab.
pub fn card_state(phase: &Phase) -> &'static str {
    match phase {
        Phase::Asking | Phase::Answering => "escrevendo",
        Phase::Done => "pronto",
        Phase::Failed(_) => "erro",
        Phase::Cancelled => "parado",
        Phase::Idle => "",
    }
}

/// One agent's answer as it is saved: its mode, its name, its model, and its text.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SavedAnswer {
    pub mode: String,
    pub name: String,
    pub model: String,
    pub answer: String,
}

/// The content and the metadata of a saved question. The content is the text of the answers, each under its agent's name
/// when there is more than one, so the conversation reads well as text. The metadata keeps each answer apart, with its
/// agent and model, so that each can be drawn again in its own card, and the question, which names the conversation.
pub fn saved_message(question: &str, answers: &[SavedAnswer]) -> (String, serde_json::Value) {
    let content = match answers {
        [one] => one.answer.clone(),
        many => many
            .iter()
            .map(|answer| format!("## {}\n\n{}", answer.name, answer.answer))
            .collect::<Vec<_>>()
            .join("\n\n"),
    };
    let agents: Vec<serde_json::Value> = answers
        .iter()
        .map(|answer| {
            json!({ "mode": answer.mode, "name": answer.name, "model": answer.model, "answer": answer.answer })
        })
        .collect();
    (content, json!({ "question": question, "agents": agents }))
}

/// The argument that creates a conversation in a project.
pub fn conversation_payload(workspace: &str) -> String {
    json!({ "input": workspace }).to_string()
}

/// The argument that keeps the answers of a question in a conversation, with the metadata that keeps each agent's answer.
pub fn save_payload(conversation_id: &str, content: &str, metadata: &serde_json::Value) -> String {
    json!({ "input": { "conversationId": conversation_id, "content": content, "metadata": metadata } })
        .to_string()
}

/// The part of a created conversation that the save needs.
#[derive(Debug, Clone, PartialEq, Eq, Deserialize)]
pub struct CreatedConversation {
    pub id: String,
}

/// Whether a question can be sent: it has text, and no more than the shell accepts.
pub fn question_is_sendable(question: &str) -> bool {
    let trimmed = question.trim();
    !trimmed.is_empty() && trimmed.chars().count() <= MAXIMUM_QUESTION_CHARACTERS
}

/// The words for the switch.
pub fn switch_words(enabled: bool) -> &'static str {
    if enabled {
        "Ligado. Vão os arquivos escolhidos e a lista de nomes do projeto."
    } else {
        "Desligado. Nada é enviado a nenhum modelo."
    }
}

/// The line that says where the answer stands. A failure has its own words, so this line is empty for it.
pub fn phase_words(phase: &Phase) -> &'static str {
    match phase {
        Phase::Idle | Phase::Failed(_) => "",
        Phase::Asking => "Enviando a pergunta…",
        Phase::Answering => "Respondendo…",
        Phase::Done => "Resposta completa. Você pode salvá-la na conversa.",
        Phase::Cancelled => "Cancelado. A resposta parcial não é salva.",
    }
}

/// The words of an answer the provider cut or took too long to finish. Nothing of it is recorded, and it can be asked again.
pub const INCOMPLETE_WORDS: &str =
    "Resposta incompleta. O provedor demorou ou cortou. Nada foi salvo.";

/// Whether a failure leaves the answer incomplete: the provider took too long, cut the stream, or cut a proposed change.
pub fn is_incomplete(code: &str) -> bool {
    matches!(code, "timeout" | "stream-truncated" | "answer-incomplete")
}

/// The words for a failure that ends an answer. The shell sends a code, never the key or the provider's text, so the
/// words are chosen by the code. A code the interface does not know gets the general words.
pub fn stream_failure_words(code: &str) -> &'static str {
    match code {
        "provider-unauthorized" => {
            "O OpenRouter recusou a chave. Confira a chave em Ajustes. Nada foi salvo."
        }
        "provider-rate-limited" => {
            "O OpenRouter limitou as chamadas. Tente de novo em instantes. Nada foi salvo."
        }
        "provider-unavailable" | "transport" => {
            "Não foi possível falar com o OpenRouter. Verifique a conexão. Nada foi salvo."
        }
        "timeout" | "stream-truncated" | "answer-incomplete" => INCOMPLETE_WORDS,
        "stream-malformed" => {
            "A resposta veio num formato que o Lume não reconhece. Nada foi salvo."
        }
        "response-too-large" => "A resposta passou do limite e foi interrompida. Nada foi salvo.",
        "provider-error" | "provider-rejected" => {
            "O OpenRouter não conseguiu responder. Nada foi salvo."
        }
        "local-unreachable" => {
            "O servidor local não respondeu. Veja se o programa está aberto neste computador. Nada foi salvo."
        }
        "local-refused" => {
            "O servidor local recusou a pergunta. Confira se o modelo está instalado e se o contexto cabe nele. Nada foi salvo."
        }
        "local-provider-off" => {
            "O provedor local deste agente está desligado em Ajustes. Nada foi salvo."
        }
        _ => "A resposta foi interrompida por um erro do provedor. Nada foi salvo.",
    }
}

/// What the answer is doing.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub enum Phase {
    #[default]
    Idle,
    /// The question is sent, and nothing has arrived yet.
    Asking,
    /// The answer is arriving.
    Answering,
    /// The answer is complete.
    Done,
    /// The person stopped the answer. What arrived stays on screen, and is not saved.
    Cancelled,
    /// The answer ended with a failure, or the shell refused the question. The words are for the person.
    Failed(String),
}

/// One question and its answer. The run number tells the current question apart from older ones.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct Session {
    run: u64,
    phase: Phase,
    workspace: String,
    answer: String,
    saved: bool,
    /// The changes the answer proposed, the blocks refused and the notice of the mode's rule, once the shell has recorded them.
    proposals: Option<(Vec<ProposedChange>, usize, Option<String>)>,
    /// What became of the findings of the answer, once the shell has said.
    findings: Option<FindingsOutcome>,
    /// The agent that answers and its model, as the shell named them for this question.
    agent: Option<(String, String)>,
    /// Whether the answer ended incomplete, so it can be asked again.
    incomplete: bool,
}

impl Session {
    /// Starts a question about `workspace`. The answer of the last question is cleared, and the new run is the only one
    /// whose events are taken.
    pub fn start(&mut self, workspace: &str) -> u64 {
        self.run += 1;
        self.phase = Phase::Asking;
        self.workspace = workspace.to_string();
        self.answer.clear();
        self.proposals = None;
        self.findings = None;
        self.agent = None;
        self.incomplete = false;
        self.saved = false;
        self.run
    }

    /// Applies one event of the run. An event of another run, or after the answer has ended, is ignored.
    pub fn frame(&mut self, run: u64, frame: Frame) {
        if !self.accepts(run) {
            return;
        }
        match frame {
            Frame::Agent { name, model } => self.agent = Some((name, model)),
            Frame::Delta { text } => {
                self.answer.push_str(&text);
                self.phase = Phase::Answering;
            }
            Frame::Proposed {
                changes,
                refused,
                notice,
            } => self.proposals = Some((changes, refused, notice)),
            Frame::Findings(outcome) => self.findings = Some(outcome),
            Frame::Done => self.phase = Phase::Done,
            Frame::Failed { code } => {
                self.incomplete = is_incomplete(&code);
                self.phase = Phase::Failed(stream_failure_words(&code).to_string());
            }
        }
    }

    /// Records that the shell refused the question of the run.
    pub fn refused(&mut self, run: u64, message: String) {
        if self.run == run {
            self.phase = Phase::Failed(message);
        }
    }

    /// Stops the answer that is running. The text so far stays, and is not saved.
    pub fn cancel(&mut self) {
        if self.busy() {
            self.phase = Phase::Cancelled;
        }
    }

    /// Records that the answer of the run was saved in a conversation.
    pub fn mark_saved(&mut self, run: u64) {
        if self.run == run && self.phase == Phase::Done {
            self.saved = true;
        }
    }

    fn accepts(&self, run: u64) -> bool {
        self.run == run && self.busy()
    }

    pub fn busy(&self) -> bool {
        matches!(self.phase, Phase::Asking | Phase::Answering)
    }

    /// Whether the answer can be saved: it is complete, it has text, and it is not saved yet.
    pub fn can_save(&self) -> bool {
        self.phase == Phase::Done && !self.saved && !self.answer.trim().is_empty()
    }

    pub fn phase(&self) -> &Phase {
        &self.phase
    }

    pub fn answer(&self) -> &str {
        &self.answer
    }

    /// The changes the answer proposed, and how many blocks were refused.
    pub fn proposals(&self) -> Option<&(Vec<ProposedChange>, usize, Option<String>)> {
        self.proposals.as_ref()
    }

    /// What became of the findings of the answer, or `None` while the shell has not said.
    pub fn findings(&self) -> Option<&FindingsOutcome> {
        self.findings.as_ref()
    }

    /// The agent of this question and its model, once the shell has named them.
    pub fn agent(&self) -> Option<&(String, String)> {
        self.agent.as_ref()
    }

    pub fn workspace(&self) -> &str {
        &self.workspace
    }

    pub fn run(&self) -> u64 {
        self.run
    }

    pub fn saved(&self) -> bool {
        self.saved
    }

    /// Whether the answer ended incomplete and can be asked again.
    pub fn incomplete(&self) -> bool {
        self.incomplete && matches!(self.phase, Phase::Failed(_))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_agent_frame_names_the_agent_and_its_model_for_one_question_only() {
        let frame = parse_frame(r#"{"kind":"agent","name":"Revisão","model":"vendor/m"}"#)
            .expect("the agent frame parses");
        let mut session = Session::default();
        let run = session.start("/projeto");
        session.frame(run, frame);
        assert_eq!(
            session.agent(),
            Some(&("Revisão".to_string(), "vendor/m".to_string()))
        );
        session.start("/projeto");
        assert_eq!(session.agent(), None, "a new question names no agent yet");
    }

    fn delta(text: &str) -> Frame {
        Frame::Delta {
            text: text.to_string(),
        }
    }

    #[test]
    fn the_send_argument_names_the_project_the_question_and_the_channel() {
        let value: serde_json::Value = serde_json::from_str(&send_payload(
            "/projetos/app",
            "o que mudou?",
            "build",
            &["build", "docs"],
            "__CHANNEL__:7",
        ))
        .unwrap();
        assert_eq!(value["input"]["workspace"], "/projetos/app");
        assert_eq!(value["input"]["question"], "o que mudou?");
        assert_eq!(value["input"]["mode"], "build");
        assert_eq!(
            value["input"]["agents"],
            serde_json::json!(["build", "docs"])
        );
        assert_eq!(value["onEvent"], "__CHANNEL__:7");
        assert!(
            value.get("key").is_none(),
            "no key is ever sent by the interface"
        );
    }

    #[test]
    fn the_save_arguments_name_the_conversation_and_the_content() {
        let created: serde_json::Value =
            serde_json::from_str(&conversation_payload("/projetos/app")).unwrap();
        assert_eq!(created["input"], "/projetos/app");
        let saved: serde_json::Value = serde_json::from_str(&save_payload(
            "conv-1",
            "resposta",
            &serde_json::json!({"agents": []}),
        ))
        .unwrap();
        assert_eq!(saved["input"]["conversationId"], "conv-1");
        assert_eq!(saved["input"]["content"], "resposta");
        assert_eq!(saved["input"]["metadata"]["agents"], serde_json::json!([]));
    }

    #[test]
    fn a_frame_is_read_only_when_it_is_a_known_kind() {
        assert_eq!(
            parse_frame(r#"{"kind":"delta","text":"oi"}"#),
            Some(delta("oi"))
        );
        assert_eq!(parse_frame(r#"{"kind":"done"}"#), Some(Frame::Done));
        assert_eq!(
            parse_frame(r#"{"kind":"failed","code":"timeout"}"#),
            Some(Frame::Failed {
                code: "timeout".to_string()
            })
        );
        assert_eq!(parse_frame(r#"{"kind":"command","text":"rm"}"#), None);
        assert_eq!(parse_frame("não é json"), None);
    }

    fn outcome(status: FindingsStatus, saved: usize, discarded: usize) -> FindingsOutcome {
        FindingsOutcome {
            status,
            saved,
            discarded,
        }
    }

    #[test]
    fn the_findings_frame_carries_the_status_and_the_counts() {
        assert_eq!(
            parse_frame(r#"{"kind":"findings","status":"saved","saved":2,"discarded":1}"#),
            Some(Frame::Findings(outcome(FindingsStatus::Saved, 2, 1)))
        );
        assert_eq!(
            parse_frame(r#"{"kind":"findings","status":"absent","saved":0,"discarded":0}"#),
            Some(Frame::Findings(outcome(FindingsStatus::Absent, 0, 0)))
        );
    }

    #[test]
    fn every_findings_status_says_what_happened() {
        assert_eq!(
            findings_words(&outcome(FindingsStatus::Saved, 1, 0)),
            "1 achado enviado para Sugestões."
        );
        assert_eq!(
            findings_words(&outcome(FindingsStatus::Saved, 2, 1)),
            "2 achados enviados para Sugestões. 1 achado rejeitado, por limite ou repetição."
        );
        assert_eq!(
            findings_words(&outcome(FindingsStatus::Discarded, 0, 3)),
            "3 achados rejeitados, por limite ou repetição. Nada foi enviado para Sugestões."
        );
        assert!(
            findings_words(&outcome(FindingsStatus::Absent, 0, 0))
                .contains("não devolveu achados estruturados")
        );
        assert!(
            findings_words(&outcome(FindingsStatus::Invalid, 0, 0))
                .contains("não lê como achados válidos")
        );
        assert!(
            findings_words(&outcome(FindingsStatus::Off, 0, 0)).contains("desligado em Ajustes")
        );
        assert!(findings_words(&outcome(FindingsStatus::Empty, 0, 0)).contains("nenhum achado"));
        assert!(
            findings_words(&outcome(FindingsStatus::Failed, 0, 0)).contains("Não foi possível")
        );
    }

    #[test]
    fn only_saved_findings_ask_the_list_to_be_read_again() {
        assert!(outcome(FindingsStatus::Saved, 1, 0).saved_any());
        assert!(!outcome(FindingsStatus::Saved, 0, 0).saved_any());
        assert!(!outcome(FindingsStatus::Discarded, 0, 2).saved_any());
    }

    #[test]
    fn a_session_keeps_the_findings_of_its_run_only() {
        let mut session = Session::default();
        let first = session.start("/projeto");
        session.frame(first, delta("Texto."));
        session.frame(first, Frame::Findings(outcome(FindingsStatus::Saved, 1, 0)));
        assert_eq!(
            session.findings(),
            Some(&outcome(FindingsStatus::Saved, 1, 0))
        );
        session.frame(first, Frame::Done);
        session.start("/projeto");
        assert_eq!(session.findings(), None);
    }

    #[test]
    fn a_question_is_sent_only_with_text_and_within_the_limit() {
        assert!(!question_is_sendable(""));
        assert!(!question_is_sendable("   \n "));
        assert!(question_is_sendable(" pergunta "));
        assert!(question_is_sendable(
            &"x".repeat(MAXIMUM_QUESTION_CHARACTERS)
        ));
        assert!(!question_is_sendable(
            &"x".repeat(MAXIMUM_QUESTION_CHARACTERS + 1)
        ));
    }

    #[test]
    fn the_switch_words_say_what_is_sent_when_it_is_off() {
        assert!(switch_words(false).contains("Desligado"));
        assert!(switch_words(false).contains("Nada é enviado"));
        assert!(switch_words(true).contains("Ligado"));
    }

    #[test]
    fn every_known_failure_code_has_its_own_words_and_an_unknown_one_has_the_general_words() {
        let codes = [
            "provider-unauthorized",
            "provider-rate-limited",
            "provider-unavailable",
            "transport",
            "timeout",
            "stream-truncated",
            "answer-incomplete",
            "stream-malformed",
            "response-too-large",
            "provider-error",
            "provider-rejected",
        ];
        let general = stream_failure_words("nao-existe");
        for code in codes {
            assert_ne!(
                stream_failure_words(code),
                general,
                "{code} has its own words"
            );
            assert!(
                stream_failure_words(code).contains("Nada foi salvo"),
                "{code} says nothing was saved"
            );
        }
    }

    #[test]
    fn an_answer_collects_its_deltas_in_order_until_done_and_then_can_be_saved() {
        let mut session = Session::default();
        let run = session.start("/projetos/app");
        assert_eq!(*session.phase(), Phase::Asking);
        session.frame(run, delta("ol"));
        session.frame(run, delta("á"));
        assert_eq!(*session.phase(), Phase::Answering);
        assert_eq!(session.answer(), "olá");
        assert!(
            !session.can_save(),
            "an answer that is still arriving is not saved"
        );
        session.frame(run, Frame::Done);
        assert_eq!(*session.phase(), Phase::Done);
        assert!(session.can_save());
        session.mark_saved(run);
        assert!(!session.can_save(), "an answer is saved once");
        assert!(session.saved());
    }

    #[test]
    fn a_late_event_of_an_older_question_cannot_change_the_newer_answer() {
        let mut session = Session::default();
        let first = session.start("/projetos/app");
        session.frame(first, delta("antiga"));
        session.frame(first, Frame::Done);
        let second = session.start("/projetos/app");
        session.frame(first, delta(" atrasada"));
        session.frame(first, Frame::Done);
        assert_eq!(session.answer(), "");
        assert_eq!(
            *session.phase(),
            Phase::Asking,
            "the older run cannot finish the newer one"
        );
        session.frame(second, delta("nova"));
        assert_eq!(session.answer(), "nova");
    }

    #[test]
    fn a_cancel_keeps_the_text_so_far_and_ignores_what_comes_after_it() {
        let mut session = Session::default();
        let run = session.start("/projetos/app");
        session.frame(run, delta("parcial"));
        session.cancel();
        assert_eq!(*session.phase(), Phase::Cancelled);
        assert_eq!(session.answer(), "parcial");
        session.frame(run, delta(" depois"));
        session.frame(run, Frame::Done);
        assert_eq!(
            session.answer(),
            "parcial",
            "nothing is added after the cancel"
        );
        assert!(!session.can_save(), "a cancelled answer is not saved");
        assert!(!session.busy());
    }

    #[test]
    fn a_cancel_with_nothing_running_changes_nothing() {
        let mut session = Session::default();
        session.cancel();
        assert_eq!(*session.phase(), Phase::Idle);
        let run = session.start("/projetos/app");
        session.frame(run, Frame::Done);
        session.cancel();
        assert_eq!(*session.phase(), Phase::Done);
    }

    #[test]
    fn a_failed_answer_keeps_its_text_but_cannot_be_saved() {
        let mut session = Session::default();
        let run = session.start("/projetos/app");
        session.frame(run, delta("parcial"));
        session.frame(
            run,
            Frame::Failed {
                code: "stream-truncated".to_string(),
            },
        );
        assert_eq!(
            *session.phase(),
            Phase::Failed(stream_failure_words("stream-truncated").to_string())
        );
        assert_eq!(session.answer(), "parcial");
        assert!(!session.can_save());
    }

    #[test]
    fn a_refusal_of_the_shell_is_shown_for_the_run_it_refused() {
        let mut session = Session::default();
        let run = session.start("/projetos/app");
        session.refused(run, "Este projeto ainda não tem consentimento.".to_string());
        assert_eq!(
            *session.phase(),
            Phase::Failed("Este projeto ainda não tem consentimento.".to_string())
        );
        session.refused(run + 1, "outra".to_string());
        assert_eq!(
            *session.phase(),
            Phase::Failed("Este projeto ainda não tem consentimento.".to_string()),
            "a refusal of another run is ignored"
        );
    }

    #[test]
    fn the_phase_line_is_empty_for_a_failure_and_says_what_is_saved_for_a_cancel() {
        assert_eq!(phase_words(&Phase::Failed("x".to_string())), "");
        assert_eq!(phase_words(&Phase::Idle), "");
        assert!(phase_words(&Phase::Cancelled).contains("não é salva"));
        assert!(phase_words(&Phase::Done).contains("salvá-la"));
    }

    #[test]
    fn an_empty_answer_is_not_saved_even_when_it_is_complete() {
        let mut session = Session::default();
        let run = session.start("/projetos/app");
        session.frame(run, Frame::Done);
        assert!(!session.can_save());
    }

    #[test]
    fn the_save_keeps_the_project_the_answer_came_from() {
        let mut session = Session::default();
        session.start("/projetos/app");
        assert_eq!(session.workspace(), "/projetos/app");
    }

    const ORDER: [&str; 3] = ["review", "build", "docs"];

    #[test]
    fn a_chip_turns_its_agent_on_or_off_but_one_stays_on_and_three_is_the_most() {
        assert_eq!(
            toggle_agent(&["build"], "review", &ORDER),
            ["review", "build"]
        );
        assert_eq!(
            toggle_agent(&["review", "build"], "docs", &ORDER),
            ["review", "build", "docs"]
        );
        assert_eq!(
            toggle_agent(&["review", "build"], "review", &ORDER),
            ["build"]
        );
        assert_eq!(
            toggle_agent(&["build"], "build", &ORDER),
            ["build"],
            "the last agent on stays on"
        );
        let four = ["review", "build", "docs", "review"];
        assert_eq!(
            toggle_agent(&four[..3], "review", &["review", "build", "docs", "extra"]).len(),
            2,
            "turning one off is always allowed"
        );
        assert_eq!(
            toggle_agent(
                &["review", "build", "docs"],
                "extra",
                &["review", "build", "docs", "extra"]
            ),
            ["review", "build", "docs"],
            "a fourth agent is never turned on"
        );
    }

    #[test]
    fn the_cost_note_and_the_layout_follow_the_number_of_agents() {
        assert_eq!(cost_words(1), None);
        assert_eq!(
            cost_words(2).as_deref(),
            Some("2 agentes · o custo multiplica")
        );
        assert_eq!(
            cost_words(3).as_deref(),
            Some("3 agentes · o custo multiplica")
        );
        assert_eq!(layout_of(1), Layout::Single);
        assert_eq!(layout_of(2), Layout::Pair);
        assert_eq!(layout_of(3), Layout::Tabs);
    }

    #[test]
    fn each_event_goes_to_its_agent_and_a_failure_ends_only_that_answer() {
        let mut review = Session::default();
        let mut build = Session::default();
        let first = review.start("/p");
        let second = build.start("/p");
        for text in [
            r#"{"agent":"review","kind":"delta","text":"ok"}"#,
            r#"{"agent":"build","kind":"failed","code":"provider-unauthorized"}"#,
            r#"{"agent":"review","kind":"done"}"#,
        ] {
            let (agent, frame) = parse_agent_frame(text).expect("the frame names its agent");
            match agent.as_str() {
                "review" => review.frame(first, frame),
                _ => build.frame(second, frame),
            }
        }
        assert_eq!(review.phase(), &Phase::Done);
        assert_eq!(review.answer(), "ok");
        assert!(matches!(build.phase(), Phase::Failed(_)));
        assert_eq!(card_state(review.phase()), "pronto");
        assert_eq!(card_state(build.phase()), "erro");
        assert_eq!(
            parse_agent_frame(r#"{"kind":"done"}"#),
            None,
            "an event without its agent is ignored"
        );
    }

    #[test]
    fn a_saved_question_keeps_each_agents_answer_apart() {
        let answers = [
            SavedAnswer {
                mode: "review".to_string(),
                name: "Revisão".to_string(),
                model: "a/m".to_string(),
                answer: "achado".to_string(),
            },
            SavedAnswer {
                mode: "docs".to_string(),
                name: "Documentação".to_string(),
                model: "b/m".to_string(),
                answer: "texto".to_string(),
            },
        ];
        let (content, metadata) = saved_message("Onde?", &answers);
        assert_eq!(metadata["question"], "Onde?");
        assert_eq!(content, "## Revisão\n\nachado\n\n## Documentação\n\ntexto");
        assert_eq!(metadata["agents"][1]["mode"], "docs");
        assert_eq!(metadata["agents"][1]["model"], "b/m");
        assert_eq!(metadata["agents"][1]["answer"], "texto");
        let (alone, _) = saved_message("Onde?", &answers[..1]);
        assert_eq!(alone, "achado", "one answer is saved as it is shown");
    }

    #[test]
    fn a_cut_or_slow_answer_is_incomplete_and_can_be_asked_again() {
        for code in ["timeout", "stream-truncated", "answer-incomplete"] {
            let mut session = Session::default();
            let run = session.start("/p");
            session.frame(run, delta("meio"));
            session.frame(
                run,
                Frame::Failed {
                    code: code.to_string(),
                },
            );
            assert_eq!(
                session.phase(),
                &Phase::Failed(INCOMPLETE_WORDS.to_string()),
                "{code}"
            );
            assert!(session.incomplete(), "{code}");
            assert!(!session.can_save(), "an incomplete answer is not saved");
            let again = session.start("/p");
            assert!(
                again > run && !session.incomplete() && session.answer().is_empty(),
                "asked again from the start"
            );
        }
        let mut refused = Session::default();
        let run = refused.start("/p");
        refused.frame(
            run,
            Frame::Failed {
                code: "provider-unauthorized".to_string(),
            },
        );
        assert!(
            !refused.incomplete(),
            "a refused key is not an incomplete answer"
        );
    }
}
