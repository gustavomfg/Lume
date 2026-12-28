//! Ajustes › Dados: the backup file, the import with its preview, and the local copies; and the screen that the window shows
//! instead of the application when the database is damaged.
//!
//! The shell opens the file dialogs and keeps the content of a preview. This module holds the names, the counts and the
//! identifier it was given, and nothing else. After an import or a restore the page is loaded again, so no view keeps
//! data that was replaced.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use leptos::prelude::*;
use lume_core::data_backup::{
    BackupCounts, BackupExport, BackupPreview, DatabaseCopy, DatabaseCopyKind, RecoveryStatus,
};
use serde::de::DeserializeOwned;
use serde_json::json;

use crate::browser_guard;
use crate::dom;
use crate::ipc::{self, Failure, Outcome};
use crate::provider::{self, ProviderView};

const EXPORT: &str = "data_export";
const IMPORT_OPEN: &str = "data_import_open";
const IMPORT_CONFIRM: &str = "data_import_confirm";
const IMPORT_CANCEL: &str = "data_import_cancel";
const COPIES_LIST: &str = "data_copies_list";
const COPY_CREATE: &str = "data_copy_create";
pub const RECOVERY_STATUS: &str = "recovery_status";
const RECOVERY_RESTORE: &str = "recovery_restore";

/// What a backup does not carry, said before the export.
const NOT_INCLUDED: &str = "Não entram: a chave do provedor e o cofre, as permissões de envio, a escolha de arquivos do contexto, as alterações propostas e os arquivos dos projetos.";
/// Said beside the export, since the file is plain text.
const PLAIN_TEXT: &str =
    "O arquivo não é cifrado e contém suas conversas: guarde-o em um lugar seguro.";
/// What an import does, said before it is confirmed.
const IMPORT_WORDS: &str = "Importar substitui os projetos, as conversas e os ajustes atuais. Uma cópia local do estado atual é feita antes. Depois, cada projeto fica sem autorização até você escolher a pasta dele de novo, e as permissões de envio precisam ser dadas outra vez. A chave do provedor salva neste computador continua.";

/// The notices kept over the reload of the page.
const NOTICE_IMPORTED: &str = "imported";
const NOTICE_RESTORED: &str = "restored";

/// The reply of a call checked against its contract.
fn checked<T: DeserializeOwned>(outcome: Outcome) -> Result<T, Failure> {
    let text = ipc::reply(outcome)?;
    serde_json::from_str(&text).map_err(|_| ipc::invalid_response())
}

/// Whether the shell started with a damaged database. Any other answer opens the application, which shows its own errors.
pub fn recovery_needed(outcome: Outcome) -> bool {
    checked::<RecoveryStatus>(outcome).is_ok_and(|status| status.needed)
}

fn text_payload(text: &str) -> String {
    json!({ "input": text }).to_string()
}

/// A size in the largest unit that fits, with one decimal: "640 B", "1,5 KiB", "12,0 MiB".
fn size_words(bytes: u64) -> String {
    const KIB: u64 = 1024;
    const MIB: u64 = 1024 * KIB;
    let (unit, name) = match bytes {
        0..KIB => return format!("{bytes} B"),
        KIB..MIB => (KIB, "KiB"),
        _ => (MIB, "MiB"),
    };
    let tenths = bytes.saturating_mul(10) / unit;
    format!("{},{} {name}", tenths / 10, tenths % 10)
}

/// The counts of a backup in one line.
fn counts_words(counts: &BackupCounts) -> String {
    let part = |count: u64, one: &str, many: &str| {
        format!("{count} {}", if count == 1 { one } else { many })
    };
    [
        part(counts.projects, "projeto", "projetos"),
        part(counts.conversations, "conversa", "conversas"),
        part(counts.messages, "mensagem", "mensagens"),
        part(counts.artifacts, "artefato", "artefatos"),
        part(counts.memories, "memória", "memórias"),
        part(counts.suggestions, "sugestão", "sugestões"),
        part(counts.settings, "ajuste", "ajustes"),
    ]
    .join(", ")
}

fn kind_words(kind: DatabaseCopyKind) -> &'static str {
    match kind {
        DatabaseCopyKind::Recovery => "Cópia local",
        DatabaseCopyKind::Upgrade => "Cópia feita antes de uma atualização",
        DatabaseCopyKind::Interrupted => "Cópia de uma restauração interrompida",
    }
}

fn notice_words(notice: &str) -> Option<&'static str> {
    match notice {
        NOTICE_IMPORTED => Some(
            "Backup importado. Para usar um projeto, escolha a pasta dele de novo em Adicionar projeto.",
        ),
        NOTICE_RESTORED => Some(
            "Cópia restaurada. Os arquivos danificados foram guardados. Para usar um projeto, escolha a pasta dele de novo em Adicionar projeto.",
        ),
        _ => None,
    }
}

/// Loads the page again, so every view reads the new data, and leaves the notice for the new page.
fn reload_with(notice: &str) {
    dom::store_notice(notice);
    dom::reload();
}

/// The notice that an import or a restore left before the page was loaded again. It is shown once.
pub fn notice() -> impl IntoView {
    let words = RwSignal::new(dom::take_notice().as_deref().and_then(notice_words));
    move || {
        words.get().map(|words_shown| {
            view! {
                <div class="card error-card" role="status" data-testid="data-notice">
                    <p>{words_shown}</p>
                    <button class="btn btn--ghost" type="button" on:click=move |_| words.set(None)>"Fechar"</button>
                </div>
            }
        })
    }
}

/// What the group is doing. One operation runs at a time.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Busy {
    Export,
    Open,
    Import,
    Copy,
}

impl Busy {
    fn words(self) -> &'static str {
        match self {
            Self::Export => "Exportando…",
            Self::Open => "Lendo e verificando o backup…",
            Self::Import => "Importando…",
            Self::Copy => "Criando a cópia…",
        }
    }
}

/// The state of the group.
#[derive(Clone, Copy)]
struct DataState {
    busy: RwSignal<Option<Busy>>,
    error: RwSignal<Option<String>>,
    exported: RwSignal<Option<BackupExport>>,
    preview: RwSignal<Option<BackupPreview>>,
    copies: RwSignal<ProviderView<Vec<DatabaseCopy>>>,
}

impl DataState {
    fn start(self, busy: Busy) {
        self.busy.set(Some(busy));
        self.error.set(None);
        self.exported.set(None);
    }

    /// Ends the operation. A failure is shown, and gives no value.
    fn settle<T: DeserializeOwned>(self, outcome: Outcome) -> Option<T> {
        self.busy.set(None);
        match checked(outcome) {
            Ok(value) => Some(value),
            Err(failure) => {
                self.error.set(Some(failure.message));
                None
            }
        }
    }

    fn export(self) {
        self.start(Busy::Export);
        ipc::call(EXPORT, move |outcome| {
            if let Some(exported) = self.settle::<Option<BackupExport>>(outcome) {
                self.exported.set(exported);
            }
        });
    }

    fn open_backup(self, closed: Arc<AtomicBool>) {
        self.start(Busy::Open);
        self.preview.set(None);
        ipc::call(IMPORT_OPEN, move |outcome| {
            // Ajustes was closed while the file was read: nobody will confirm it.
            if closed.load(Ordering::Relaxed) {
                discard();
                return;
            }
            if let Some(preview) = self.settle::<Option<BackupPreview>>(outcome) {
                let shown = preview.is_some();
                self.preview.set(preview);
                if shown {
                    dom::next_frame(|| dom::focus(CANCEL_ID));
                }
            }
        });
    }

    fn cancel(self) {
        self.preview.set(None);
        discard();
        dom::next_frame(|| dom::focus(OPEN_ID));
    }

    fn confirm(self, id: &str) {
        self.start(Busy::Import);
        ipc::call_with(IMPORT_CONFIRM, &text_payload(id), move |outcome| {
            // The page is loaded again even when Ajustes was closed meanwhile.
            match checked::<BackupCounts>(outcome) {
                Ok(_) => reload_with(NOTICE_IMPORTED),
                Err(failure) => {
                    self.busy.set(None);
                    self.preview.set(None);
                    self.error.set(Some(failure.message));
                }
            }
        });
    }

    fn read_copies(self) {
        self.copies.set(ProviderView::Loading);
        ipc::call(COPIES_LIST, move |outcome| {
            self.copies.set(provider::settle(outcome));
        });
    }

    fn create_copy(self) {
        self.start(Busy::Copy);
        ipc::call(COPY_CREATE, move |outcome| {
            if let Some(copies) = self.settle(outcome) {
                self.copies.set(ProviderView::Ready(copies));
            }
        });
    }
}

const OPEN_ID: &str = "data-import-open";
const CANCEL_ID: &str = "data-import-cancel";

/// Tells the shell to drop the backup it holds.
fn discard() {
    ipc::call(IMPORT_CANCEL, |_| {});
}

/// The group Dados of Ajustes.
pub fn data_group() -> impl IntoView {
    let state = DataState {
        busy: RwSignal::new(None),
        error: RwSignal::new(None),
        exported: RwSignal::new(None),
        preview: RwSignal::new(None),
        copies: RwSignal::new(ProviderView::Loading),
    };
    state.read_copies();
    // Leaving Ajustes drops a preview, unless its import has started.
    let closed = Arc::new(AtomicBool::new(false));
    {
        let closed = Arc::clone(&closed);
        on_cleanup(move || {
            closed.store(true, Ordering::Relaxed);
            let waiting = state.preview.try_get_untracked().flatten().is_some();
            let importing = state.busy.try_get_untracked().flatten() == Some(Busy::Import);
            if waiting && !importing {
                discard();
            }
        });
    }
    let idle = move || state.busy.get().is_none();
    view! {
        <div class="group" data-testid="data">
            <div class="group__title">"Dados"</div>
            <div class="list">
                <div class="item">
                    <div class="item__txt">
                        <div class="item__name">"Exportar backup"</div>
                        <div class="item__desc">"Grava projetos, conversas, artefatos, memórias, sugestões e ajustes em um arquivo JSON. " {PLAIN_TEXT}</div>
                        <div class="item__desc" data-testid="data-not-included">{NOT_INCLUDED}</div>
                    </div>
                    <button
                        class="btn"
                        type="button"
                        data-testid="data-export"
                        disabled=move || !idle()
                        on:click=move |_| state.export()
                    >
                        "Exportar"
                    </button>
                </div>
                {move || state.exported.get().map(|exported| view! {
                    <div class="item item--stack" role="status" data-testid="data-exported">
                        <p class="note note--ok">{format!("Backup gravado em {} ({}).", exported.file_name, size_words(exported.bytes))}</p>
                        <p class="note">{counts_words(&exported.counts)}</p>
                    </div>
                })}
                <div class="item">
                    <div class="item__txt">
                        <div class="item__name">"Importar backup"</div>
                        <div class="item__desc">"Mostra o que o arquivo contém antes de gravar qualquer coisa."</div>
                    </div>
                    <button
                        id=OPEN_ID
                        class="btn"
                        type="button"
                        data-testid="data-import-open"
                        disabled=move || !idle()
                        on:click=move |_| state.open_backup(Arc::clone(&closed))
                    >
                        "Escolher arquivo"
                    </button>
                </div>
                {move || state.preview.get().map(|preview| preview_view(state, preview))}
                <div class="item">
                    <div class="item__txt">
                        <div class="item__name">"Cópias locais"</div>
                        <div class="item__desc">"Ficam na pasta de dados do Lume, só neste computador. As 5 mais recentes são mantidas. Se o banco de dados for danificado, o Lume oferece estas cópias ao abrir."</div>
                    </div>
                    <button
                        class="btn"
                        type="button"
                        data-testid="data-copy-create"
                        disabled=move || !idle()
                        on:click=move |_| state.create_copy()
                    >
                        "Criar cópia agora"
                    </button>
                </div>
                {move || copies_view(state.copies.get(), move || state.read_copies(), |_| ().into_any())}
            </div>
            {move || state.busy.get().map(|busy| view! {
                <p class="note" role="status" data-testid="data-busy">{busy.words()}</p>
            })}
            {move || state.error.get().map(|message| view! {
                <p class="note" role="alert" data-testid="data-error">{message}</p>
            })}
        </div>
    }
}

/// What the chosen file holds, with the confirmation. The focus starts on "Cancelar".
fn preview_view(state: DataState, preview: BackupPreview) -> impl IntoView {
    let busy = move || state.busy.get().is_some();
    let id = preview.id.clone();
    view! {
        <div class="item item--stack" role="group" aria-label="Confirmar a importação" data-testid="data-preview">
            <div>
                <div class="item__name">{preview.file_name.clone()}</div>
                <div class="item__desc">
                    {format!("Exportado em {}, {}.", dom::local_date(&preview.exported_at), size_words(preview.bytes))}
                </div>
                <div class="item__desc" data-testid="data-preview-counts">{counts_words(&preview.counts)}</div>
            </div>
            <p class="note note--warn">{IMPORT_WORDS}</p>
            <div class="actions actions--start">
                <button
                    class="btn btn--primary"
                    type="button"
                    data-testid="data-import-confirm"
                    disabled=busy
                    on:click=move |_| state.confirm(&id)
                >
                    "Substituir e importar"
                </button>
                <button id=CANCEL_ID class="btn btn--ghost" type="button" disabled=busy on:click=move |_| state.cancel()>
                    "Cancelar"
                </button>
            </div>
        </div>
    }
}

/// The local copies, with their loading, empty and error states. `action` draws the control of each copy.
fn copies_view(
    copies: ProviderView<Vec<DatabaseCopy>>,
    retry: impl Fn() + 'static,
    action: impl Fn(&DatabaseCopy) -> AnyView,
) -> AnyView {
    match copies {
        ProviderView::Loading => view! {
            <div class="item"><p class="note" role="status">"Verificando as cópias…"</p></div>
        }
        .into_any(),
        ProviderView::Failed(failure) => view! {
            <div class="item error-card" role="alert" data-testid="data-copies-error">
                <div>
                    <strong>"Não foi possível listar as cópias."</strong>
                    <p>{failure.message}</p>
                </div>
                <button class="btn" type="button" on:click=move |_| retry()>"Tentar novamente"</button>
            </div>
        }
        .into_any(),
        ProviderView::Ready(copies) if copies.is_empty() => view! {
            <div class="item"><p class="note" data-testid="data-copies-empty">"Nenhuma cópia local."</p></div>
        }
        .into_any(),
        ProviderView::Ready(copies) => copies
            .iter()
            .map(|copy| {
                view! {
                    <div class="item" data-testid="data-copy">
                        <div class="item__txt">
                            <div class="item__name">{dom::local_date(&copy.modified_at)}</div>
                            <div class="item__desc">{format!("{}, {}", kind_words(copy.kind), size_words(copy.bytes))}</div>
                        </div>
                        {action(copy)}
                    </div>
                }
            })
            .collect_view()
            .into_any(),
    }
}

/// The window when the database is damaged. It takes the place of the application, whose commands the shell refuses. The
/// person chooses a copy and confirms it; nothing is restored before that.
#[component]
pub fn RecoveryScreen() -> impl IntoView {
    browser_guard::install();
    let theme = if dom::system_prefers_dark() {
        "dark"
    } else {
        "light"
    };
    dom::set_root_attribute("data-theme", theme);
    dom::set_glass(dom::stored_glass().unwrap_or(true));

    let copies = RwSignal::new(ProviderView::<Vec<DatabaseCopy>>::Loading);
    let chosen = RwSignal::new(None::<DatabaseCopy>);
    let busy = RwSignal::new(false);
    let error = RwSignal::new(None::<String>);
    let read = move || {
        copies.set(ProviderView::Loading);
        ipc::call(COPIES_LIST, move |outcome| {
            copies.set(provider::settle(outcome))
        });
    };
    read();
    let restore = move |name: &str| {
        busy.set(true);
        error.set(None);
        ipc::call_with(
            RECOVERY_RESTORE,
            &text_payload(name),
            move |outcome| match ipc::reply(outcome) {
                Ok(_) => reload_with(NOTICE_RESTORED),
                Err(failure) => {
                    busy.set(false);
                    chosen.set(None);
                    error.set(Some(failure.message));
                    read();
                }
            },
        );
    };
    let choose = move |copy: &DatabaseCopy| {
        let copy = copy.clone();
        let label = format!(
            "Restaurar a cópia de {}",
            dom::local_date(&copy.modified_at)
        );
        view! {
            <button
                class="btn"
                type="button"
                aria-label=label
                disabled=move || busy.get()
                on:click=move |_| {
                    chosen.set(Some(copy.clone()));
                    dom::next_frame(|| dom::focus("recovery-cancel"));
                }
            >
                "Restaurar"
            </button>
        }
        .into_any()
    };
    let none_left = move || {
        copies.with(|copies| matches!(copies, ProviderView::Ready(list) if list.is_empty()))
    };

    view! {
        <div class="app">
        <div class="content">
        <main class="main" id="main" data-testid="recovery">
            <div class="stack">
                <h1 class="h1">"O banco de dados está danificado"</h1>
                <p class="lead">
                    "O Lume não conseguiu abrir seus dados. Nada foi alterado. Escolha uma cópia local para continuar: os arquivos danificados são guardados em uma pasta à parte, e o que foi feito depois da cópia não volta."
                </p>
                <div class="group">
                    <div class="group__title">"Cópias verificadas"</div>
                    <div class="list">{move || copies_view(copies.get(), read, choose)}</div>
                </div>
                {move || none_left().then(|| view! {
                    <p class="body" data-testid="recovery-none">
                        "Não há cópia íntegra para restaurar. O arquivo danificado, lume.db, continua na pasta de dados do Lume. Feche o Lume e guarde esse arquivo antes de tentar qualquer reparo."
                    </p>
                })}
                {move || chosen.get().map(|copy| {
                    let name = copy.name.clone();
                    view! {
                        <div class="card item--stack" role="group" aria-label="Confirmar a restauração" data-testid="recovery-confirm">
                            <p class="body">{format!("Restaurar a cópia de {}?", dom::local_date(&copy.modified_at))}</p>
                            <p class="note">"Cada projeto fica sem autorização até você escolher a pasta dele de novo, e as permissões de envio precisam ser dadas outra vez."</p>
                            <div class="actions actions--start">
                                <button
                                    class="btn btn--primary"
                                    type="button"
                                    data-testid="recovery-restore"
                                    disabled=move || busy.get()
                                    on:click=move |_| restore(&name)
                                >
                                    "Restaurar esta cópia"
                                </button>
                                <button
                                    id="recovery-cancel"
                                    class="btn btn--ghost"
                                    type="button"
                                    disabled=move || busy.get()
                                    on:click=move |_| chosen.set(None)
                                >
                                    "Cancelar"
                                </button>
                            </div>
                        </div>
                    }
                })}
                {move || busy.get().then(|| view! { <p class="note" role="status">"Restaurando…"</p> })}
                {move || error.get().map(|message| view! {
                    <p class="note" role="alert" data-testid="recovery-error">{message}</p>
                })}
            </div>
        </main>
        </div>
        </div>
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_size_is_shown_in_the_largest_unit_that_fits() {
        assert_eq!(size_words(640), "640 B");
        assert_eq!(size_words(1536), "1,5 KiB");
        assert_eq!(size_words(12 * 1024 * 1024), "12,0 MiB");
    }

    #[test]
    fn the_counts_agree_in_number() {
        let counts = BackupCounts {
            projects: 1,
            conversations: 2,
            ..BackupCounts::default()
        };
        assert_eq!(
            counts_words(&counts),
            "1 projeto, 2 conversas, 0 mensagens, 0 artefatos, 0 memórias, 0 sugestões, 0 ajustes"
        );
    }

    #[test]
    fn only_a_damaged_database_replaces_the_application() {
        let resolved = |text: &str| Outcome::Resolved(text.to_string());
        assert!(recovery_needed(resolved(r#"{"needed":true}"#)));
        assert!(!recovery_needed(resolved(r#"{"needed":false}"#)));
        assert!(!recovery_needed(resolved("null")));
        assert!(!recovery_needed(Outcome::Unavailable));
        assert!(!recovery_needed(Outcome::Rejected(String::new())));
    }
}
