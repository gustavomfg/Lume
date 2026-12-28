//! The form of a suggestion the person writes, in Sugestões. It stores the suggestion and sends nothing; the form says when
//! its text reaches the provider later.

use leptos::prelude::*;
use lume_core::limits::library::MANUAL_TITLE_CHARACTERS;
use lume_core::limits::suggestion_analysis::MAXIMUM_TEXT_CHARACTERS;
use serde_json::json;

use crate::dom;
use crate::ipc;
use crate::select::{self, Choice};
use crate::sidebar::Shared;

const CREATE: &str = "suggestions_create";

const CATEGORIES: [Choice; 9] = [
    Choice {
        value: "bug",
        label: "Defeito",
    },
    Choice {
        value: "security",
        label: "Segurança",
    },
    Choice {
        value: "performance",
        label: "Desempenho",
    },
    Choice {
        value: "architecture",
        label: "Arquitetura",
    },
    Choice {
        value: "cleanup",
        label: "Limpeza",
    },
    Choice {
        value: "testing",
        label: "Testes",
    },
    Choice {
        value: "documentation",
        label: "Documentação",
    },
    Choice {
        value: "dependency",
        label: "Dependência",
    },
    Choice {
        value: "accessibility",
        label: "Acessibilidade",
    },
];

const SEVERITIES: [Choice; 5] = [
    Choice {
        value: "critical",
        label: "Crítica",
    },
    Choice {
        value: "high",
        label: "Alta",
    },
    Choice {
        value: "medium",
        label: "Média",
    },
    Choice {
        value: "low",
        label: "Baixa",
    },
    Choice {
        value: "info",
        label: "Informativa",
    },
];

/// The files, one per line, without the empty lines.
fn files_of(text: &str) -> Vec<&str> {
    text.lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect()
}

/// The button that opens the form, and the form under it.
pub fn form(shared: Shared) -> impl IntoView {
    let open = RwSignal::new(false);
    let title = RwSignal::new(String::new());
    let description = RwSignal::new(String::new());
    let files = RwSignal::new(String::new());
    let category = RwSignal::new("bug");
    let severity = RwSignal::new("medium");
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let has_project = move || shared.current.with(Option::is_some);
    let ready = move || {
        !busy.get()
            && title.with(|text| !text.trim().is_empty())
            && description.with(|text| !text.trim().is_empty())
    };
    let save = move |_| {
        let Some(workspace) = shared.current.get_untracked() else {
            return;
        };
        busy.set(true);
        error.set(None);
        let payload = files.with_untracked(|files| {
            json!({ "input": {
                "workspace": workspace,
                "title": title.get_untracked(),
                "description": description.get_untracked(),
                "category": category.get_untracked(),
                "severity": severity.get_untracked(),
                "affectedFiles": files_of(files),
            }})
            .to_string()
        });
        ipc::call_with(CREATE, &payload, move |outcome| {
            let reply = ipc::reply(outcome);
            if reply.is_ok() {
                shared.suggestions_version.update(|n| *n += 1);
            }
            if open.is_disposed() {
                return;
            }
            busy.set(false);
            match reply {
                Ok(_) => {
                    open.set(false);
                    title.set(String::new());
                    description.set(String::new());
                    files.set(String::new());
                    dom::focus("sugg-write");
                }
                Err(failure) if failure.code == "invalid-input" => error.set(Some(
                    "A sugestão não foi salva. Confira os arquivos: use caminhos do projeto, como src/main.rs, um por linha.".to_string(),
                )),
                Err(failure) => error.set(Some(failure.message)),
            }
        });
    };
    view! {
        <div class="actions actions--start">
            <button
                class="btn btn--sm"
                type="button"
                id="sugg-write"
                aria-expanded=move || open.get().to_string()
                disabled=move || !has_project()
                on:click=move |_| {
                    open.update(|open| *open = !*open);
                    if open.get_untracked() {
                        dom::next_frame(|| dom::focus("sugg-title"));
                    }
                }
            >
                "Escrever sugestão"
            </button>
        </div>
        {move || (open.get() && has_project()).then(|| view! {
            <div class="form" data-testid="suggestion-form">
                <label class="pick__label" for="sugg-title">"Título"</label>
                <input
                    class="field form__wide"
                    id="sugg-title"
                    type="text"
                    maxlength=MANUAL_TITLE_CHARACTERS
                    prop:value=move || title.get()
                    on:input=move |event| title.set(event_target_value(&event))
                />
                <label class="pick__label" for="sugg-description">"Descrição"</label>
                <textarea
                    class="field agent-instruction"
                    id="sugg-description"
                    rows="3"
                    maxlength=MAXIMUM_TEXT_CHARACTERS
                    prop:value=move || description.get()
                    on:input=move |event| description.set(event_target_value(&event))
                ></textarea>
                <div class="actions actions--start">
                    <div class="pick">
                        <label class="pick__label" for="sugg-category">"Categoria:"</label>
                        {select::select("sugg-category", CATEGORIES.to_vec(), Signal::derive(move || category.get().to_string()), "", busy.into(), move |value| category.set(value))}
                    </div>
                    <div class="pick">
                        <label class="pick__label" for="sugg-severity">"Severidade:"</label>
                        {select::select("sugg-severity", SEVERITIES.to_vec(), Signal::derive(move || severity.get().to_string()), "", busy.into(), move |value| severity.set(value))}
                    </div>
                </div>
                <label class="pick__label" for="sugg-files">"Arquivos afetados, um por linha (opcional; Gerar alteração precisa de ao menos um)"</label>
                <textarea
                    class="field form__files mono"
                    id="sugg-files"
                    rows="2"
                    prop:value=move || files.get()
                    on:input=move |event| files.set(event_target_value(&event))
                ></textarea>
                <p class="note">
                    "Nada é enviado agora. O título e o status vão ao modelo na próxima análise; a sugestão inteira vai em Gerar alteração."
                </p>
                {move || error.get().map(|message| view! { <p class="note note--error" role="alert">{message}</p> })}
                <div class="actions actions--start">
                    <button class="btn btn--sm btn--primary" type="button" disabled=move || !ready() on:click=save>"Salvar sugestão"</button>
                    <button class="btn btn--sm btn--ghost" type="button" on:click=move |_| { open.set(false); dom::focus("sugg-write"); }>"Cancelar"</button>
                </div>
            </div>
        })}
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use lume_core::suggestions::{SuggestionCategory, SuggestionSeverity};

    #[test]
    fn every_choice_is_one_the_contract_reads() {
        for choice in CATEGORIES {
            let read = serde_json::from_value::<SuggestionCategory>(json!(choice.value));
            assert!(read.is_ok(), "{}", choice.value);
        }
        for choice in SEVERITIES {
            let read = serde_json::from_value::<SuggestionSeverity>(json!(choice.value));
            assert!(read.is_ok(), "{}", choice.value);
        }
    }

    #[test]
    fn the_files_are_the_lines_with_text() {
        assert_eq!(files_of(" src/a.rs \n\n b.md"), ["src/a.rs", "b.md"]);
    }
}
