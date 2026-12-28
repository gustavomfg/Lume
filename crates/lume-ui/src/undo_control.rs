//! The undo of an applied change in Construir and Documentar. "Desfazer" runs the protected undo. When it did not undo the
//! change, the item says why and what happened to the file, and only an attempt that could not run offers "Desfazer sem
//! proteção". The files an undo moved aside are named with their place, since the shell never deletes them.

use leptos::prelude::*;
use lume_core::file_change::FileChange;
use lume_core::undo::{UndoAttempt, UndoMoved, UndoOutcome};

const UNDO: &str = "file_change_undo";
const UNDO_UNPROTECTED: &str = "file_change_undo_unprotected";

/// Why the last undo did not undo the change.
fn reason(outcome: UndoOutcome) -> &'static str {
    match outcome {
        UndoOutcome::WorkerMissing => {
            "O desfazer protegido não está disponível: o programa auxiliar do Lume não foi encontrado ou não iniciou."
        }
        UndoOutcome::Unsupported => {
            "O desfazer protegido não funciona com este arquivo, neste disco ou neste sistema."
        }
        UndoOutcome::Conflict => {
            "Não foi desfeita: o arquivo ou a pasta mudou enquanto o Lume desfazia."
        }
        UndoOutcome::Revoked => "Não foi desfeita: a pasta foi trocada ou o Lume estava fechando.",
        UndoOutcome::Unknown => {
            "Resultado desconhecido: o desfazer foi interrompido antes de confirmar."
        }
    }
}

/// What the last undo did to the file.
fn effect(moved: UndoMoved) -> &'static str {
    match moved {
        UndoMoved::No => "O arquivo do projeto não foi tocado.",
        UndoMoved::Possibly => {
            "O arquivo aprovado pode ter sido movido. Confira o projeto antes de tentar de novo."
        }
        UndoMoved::Yes => {
            "O arquivo aprovado foi movido e a versão anterior pode não ter sido gravada. Confira o projeto; para voltar atrás, devolva o arquivo guardado ao nome original."
        }
    }
}

fn attempt_text(attempt: UndoAttempt) -> String {
    format!("{} {}", reason(attempt.outcome), effect(attempt.moved))
}

/// The files that undos of this change moved aside, or may have moved.
pub fn retained_note(change: &FileChange) -> Option<AnyView> {
    if change.retained.is_empty() {
        return None;
    }
    let certain = change
        .undo
        .is_none_or(|attempt| attempt.moved == UndoMoved::Yes);
    let words = if certain {
        "O conteúdo que estava no arquivo ficou guardado no projeto. O Lume não apaga; apague quando não precisar mais:"
    } else {
        "O conteúdo que estava no arquivo pode ter ficado guardado no projeto. O Lume não apaga:"
    };
    Some(
        view! {
            <div class="item__desc" data-testid="undo-retained">
                {words}
                {change
                    .retained
                    .iter()
                    .map(|path| view! { <div class="mono">{path.clone()}</div> })
                    .collect_view()}
            </div>
        }
        .into_any(),
    )
}

/// One applied change with its undo.
pub fn applied_item(
    change: FileChange,
    busy: RwSignal<Option<String>>,
    decide: impl Fn(&'static str, String) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let id = change.id.clone();
    let working = move || busy.with(|busy| busy.as_deref() == Some(id.as_str()));
    let waiting = working.clone();
    let undo_id = change.id.clone();
    let plan = if change.base.is_some() {
        "Aplicada. Desfazer volta a versão anterior e guarda a atual em um arquivo .lume-rollback na mesma pasta."
    } else {
        "Aplicada. Este arquivo foi criado pela alteração: desfazer guarda ele em um arquivo .lume-rollback na mesma pasta."
    };
    let unprotected = change
        .allows_unprotected_undo()
        .then(|| unprotected(change.clone(), working.clone(), decide));
    view! {
        <div class="item" data-testid="applied-change">
            <div class="item__txt">
                <div class="item__name mono">{change.path.clone()}</div>
                <div class="item__desc">{plan}</div>
                {change.undo.map(|attempt| view! {
                    <p class="note" role="alert" data-testid="undo-attempt">{attempt_text(attempt)}</p>
                })}
                {retained_note(&change)}
            </div>
            <button
                class="btn"
                type="button"
                aria-label=format!("Desfazer a alteração em {}", change.path)
                disabled=working
                on:click=move |_| decide(UNDO, undo_id.clone())
            >
                {move || if waiting() { "Desfazendo…" } else { "Desfazer" }}
            </button>
            {unprotected}
        </div>
    }
}

/// The second choice, with what it does not protect.
fn unprotected(
    change: FileChange,
    working: impl Fn() -> bool + Send + Sync + 'static,
    decide: impl Fn(&'static str, String) + Copy + Send + Sync + 'static,
) -> impl IntoView {
    let id = change.id;
    let words = if change.base.is_some() {
        "Sem proteção, o Lume confere o arquivo e grava a versão anterior por cima. Uma edição feita no mesmo instante se perde, e nada fica guardado."
    } else {
        "Sem proteção, o Lume confere o arquivo e apaga. Uma edição feita no mesmo instante se perde, e nada fica guardado."
    };
    view! {
        <div class="confirm" data-testid="undo-unprotected">
            <p class="note note--warn">{words}</p>
            <div>
                <button
                    class="btn btn--danger"
                    type="button"
                    aria-label=format!("Desfazer sem proteção a alteração em {}", change.path)
                    disabled=working
                    on:click=move |_| decide(UNDO_UNPROTECTED, id.clone())
                >
                    "Desfazer sem proteção"
                </button>
            </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn no_attempt_reads_as_a_success() {
        for outcome in [
            UndoOutcome::WorkerMissing,
            UndoOutcome::Unsupported,
            UndoOutcome::Conflict,
            UndoOutcome::Revoked,
            UndoOutcome::Unknown,
        ] {
            let words = reason(outcome);
            assert!(
                words.contains("não") || words.contains("Não") || words.contains("desconhecido")
            );
        }
    }

    #[test]
    fn the_words_follow_what_happened_to_the_file() {
        let text = attempt_text(UndoAttempt::untouched(UndoOutcome::Unsupported));
        assert!(text.ends_with("O arquivo do projeto não foi tocado."));
        let moved = UndoAttempt {
            outcome: UndoOutcome::Unknown,
            moved: UndoMoved::Yes,
        };
        assert!(attempt_text(moved).contains("foi movido"));
    }
}
