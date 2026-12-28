//! The error a command returns to the interface. It carries a code and a message the interface can show,
//! and nothing else: the causes stay in the main process, so no path, query or stack reaches the page.

use serde::ser::SerializeStruct;
use serde::{Serialize, Serializer};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CommandError {
    /// The arguments do not match the contract of the command.
    InvalidInput,
    /// The local database or the diagnostic file could not be used.
    Persistence,
    /// Something the shell did not expect, such as a worker that failed to finish.
    Internal,
    /// The request names a project that is not saved.
    UnknownWorkspace,
    /// The request names a conversation that does not exist.
    UnknownConversation,
    /// The request names a brain memory that does not exist in the project.
    UnknownMemory,
    /// The request moves a memory to a status its lifecycle does not allow. The message does not name the two
    /// statuses.
    InvalidTransition,
    /// The operating system offers no secure credential store, so a key cannot be saved. Nothing is written.
    SecureStorageUnavailable,
    /// The credential vault refused or failed a read or a write. The cause stays in the main process.
    CredentialStore,
    /// The vault holds secrets its master key can no longer open: the key is gone, usually with a removed keyring.
    /// Only a reset of the vault leads out.
    VaultUnrecoverable,
    /// The local master key file or its folder is open to other users, belongs to another user, or is a symbolic link.
    /// The key is not used.
    VaultInsecure,
    /// The request names a suggestion that does not belong to the conversation.
    UnknownSuggestion,
    /// The person writes a suggestion that is open already in the project, with the same title and category.
    SuggestionExists,
    /// The request moves a suggestion to a status its lifecycle does not allow. Unlike the memory message, this one
    /// names the area, but not the two statuses.
    InvalidSuggestionTransition,
    /// The provider chat is switched off in this version. Nothing is read or sent.
    ChatDisabled,
    /// The project has no consent for the provider. Nothing is read or sent.
    ConsentRequired,
    /// The project has no default OpenRouter model. Nothing is read or sent.
    ModelNotSet,
    /// No OpenRouter key is saved. Nothing is read or sent.
    KeyNotConfigured,
    /// A question is already running. The new one is not started.
    ChatBusy,
    /// The path of a change is outside the project, a symbolic link, or a sensitive name. Nothing is written.
    PathNotAllowed,
    /// The file of a change is not a regular text file, is too large, or cannot be read as text. Nothing is written.
    FileNotEditable,
    /// The file changed after the change was proposed, or after it was applied. Nothing is written.
    ChangeConflict,
    /// The request names a change that is not in the journal.
    UnknownChange,
    /// The change is not in a status that allows the request. Nothing is written.
    InvalidChangeTransition,
    /// The journal already holds the most changes that may be open. Nothing is proposed.
    TooManyOpenChanges,
    /// The file of a change could not be written or removed. The journal is set back, so nothing is recorded as done.
    ChangeWrite,
    /// The folder chosen as a project cannot be one: the message says why (a broad or system folder, not a folder,
    /// missing, or not readable). Nothing is saved.
    WorkspaceRefused(&'static str),
    /// The folder chosen as a project is already saved. Nothing is saved again.
    WorkspaceExists,
    /// The model list could not be reached: the network, the policy, a timeout or an error status.
    ModelsNetwork,
    /// The model list reply is not a list, or was cut before its end.
    ModelsInvalid,
    /// The model list reply is over its byte cap or holds too many entries.
    ModelsTooLarge,
    /// The read of the model list was cancelled.
    ModelsCancelled,
    /// A read of the model list is already running.
    ModelsBusy,
    SuggestionNotAccepted,
    SuggestionWithoutFiles,
    /// The model belongs to a local provider that is turned off. Nothing is read or sent.
    LocalProviderOff,
    /// The local server did not answer: it is not running, or it took too long.
    LocalUnreachable,
    /// The local server answered something that is not a model list, or a list over its caps.
    LocalInvalid,
    /// The chosen file is not a backup, or one of its rows would not be accepted. Nothing is written.
    BackupInvalid,
    /// The backup was written for another version of the schema. Nothing is written.
    BackupVersion,
    /// The backup file is over the limit, or the data would not fit in one. Nothing is written.
    BackupTooLarge,
    /// The chosen file could not be read or written.
    BackupFile,
    /// The chosen file is inside the data folder of the application. Nothing is written.
    BackupDestination,
    /// The confirmation names a preview that is no longer held. Nothing is written.
    BackupPreviewGone,
    /// The database is damaged, and only the recovery commands run.
    DatabaseDamaged,
    /// The request names a local copy that the shell does not list. Nothing is restored.
    UnknownCopy,
    /// The copy could not be put in the place of the damaged database, or could not be opened after it.
    RestoreFailed,
    /// The database is open, so there is nothing to recover.
    RecoveryNotNeeded,
    /// A project is already being indexed. The new run is not started.
    IndexBusy,
    /// The request names an insight that is not open in the project.
    UnknownInsight,
    /// A check of a project is already running. The new one is not started.
    ValidationBusy,
    /// The manifests of the project do not offer the check. Nothing runs.
    CheckUnavailable,
    /// The program of the check was not found outside the project. Nothing runs.
    CheckProgramMissing,
    /// This system does not let the shell end a whole process tree. Nothing runs.
    ValidationUnsupported,
}

impl CommandError {
    pub fn code(self) -> &'static str {
        match self {
            Self::InvalidInput => "invalid-input",
            Self::Persistence => "persistence",
            Self::Internal => "internal",
            Self::UnknownWorkspace => "unknown-workspace",
            Self::UnknownConversation => "unknown-conversation",
            Self::UnknownMemory => "unknown-memory",
            Self::InvalidTransition => "invalid-transition",
            Self::SecureStorageUnavailable => "secure-storage-unavailable",
            Self::CredentialStore => "credential-store",
            Self::VaultUnrecoverable => "vault-unrecoverable",
            Self::VaultInsecure => "vault-insecure",
            Self::UnknownSuggestion => "unknown-suggestion",
            Self::SuggestionExists => "suggestion-exists",
            Self::InvalidSuggestionTransition => "invalid-suggestion-transition",
            Self::ChatDisabled => "chat-disabled",
            Self::ConsentRequired => "consent-required",
            Self::ModelNotSet => "model-not-set",
            Self::KeyNotConfigured => "key-not-configured",
            Self::ChatBusy => "chat-busy",
            Self::PathNotAllowed => "path-not-allowed",
            Self::FileNotEditable => "file-not-editable",
            Self::ChangeConflict => "change-conflict",
            Self::UnknownChange => "unknown-change",
            Self::InvalidChangeTransition => "invalid-change-transition",
            Self::TooManyOpenChanges => "too-many-open-changes",
            Self::ChangeWrite => "change-write",
            Self::WorkspaceRefused(_) => "workspace-refused",
            Self::WorkspaceExists => "workspace-exists",
            Self::ModelsNetwork => "models-network",
            Self::ModelsInvalid => "models-invalid",
            Self::ModelsTooLarge => "models-too-large",
            Self::ModelsCancelled => "models-cancelled",
            Self::ModelsBusy => "models-busy",
            Self::SuggestionNotAccepted => "suggestion-not-accepted",
            Self::SuggestionWithoutFiles => "suggestion-without-files",
            Self::LocalProviderOff => "local-provider-off",
            Self::LocalUnreachable => "local-unreachable",
            Self::LocalInvalid => "local-invalid",
            Self::BackupInvalid => "backup-invalid",
            Self::BackupVersion => "backup-version",
            Self::BackupTooLarge => "backup-too-large",
            Self::BackupFile => "backup-file",
            Self::BackupDestination => "backup-destination",
            Self::BackupPreviewGone => "backup-preview-gone",
            Self::DatabaseDamaged => "database-damaged",
            Self::UnknownCopy => "unknown-copy",
            Self::RestoreFailed => "restore-failed",
            Self::RecoveryNotNeeded => "recovery-not-needed",
            Self::IndexBusy => "index-busy",
            Self::UnknownInsight => "unknown-insight",
            Self::ValidationBusy => "validation-busy",
            Self::CheckUnavailable => "check-unavailable",
            Self::CheckProgramMissing => "check-program-missing",
            Self::ValidationUnsupported => "validation-unsupported",
        }
    }

    pub fn message(self) -> &'static str {
        match self {
            Self::InvalidInput => "Entrada inválida.",
            Self::Persistence => "Não foi possível acessar os dados locais.",
            Self::Internal => "Falha interna do Lume.",
            Self::UnknownWorkspace => "Pasta do projeto não encontrada.",
            Self::UnknownConversation => "Conversa não encontrada.",
            Self::UnknownMemory => "Memória não encontrada.",
            Self::InvalidTransition => "Transição de memória inválida.",
            Self::SecureStorageUnavailable => {
                "O sistema operacional não oferece armazenamento seguro de credenciais. Nada foi salvo."
            }
            Self::CredentialStore => {
                "Não foi possível acessar o armazenamento seguro de credenciais. Cadastre a chave novamente."
            }
            Self::VaultUnrecoverable => {
                "Não consigo abrir as chaves guardadas, provavelmente o chaveiro anterior foi removido. Redefina o cofre em Ajustes e cadastre a chave de novo."
            }
            Self::VaultInsecure => {
                "O arquivo da chave do cofre está aberto a outros usuários ou não pertence a você, então não foi usado. Deixe a pasta com permissão 0700 e o arquivo com 0600, ou redefina o cofre."
            }
            Self::UnknownSuggestion => "Sugestão não pertence a esta conversa.",
            Self::SuggestionExists => {
                "Já existe uma sugestão aberta com este título e esta categoria."
            }
            Self::InvalidSuggestionTransition => "Transição de sugestão inválida.",
            Self::ChatDisabled => {
                "O chat com o provedor está desligado nesta versão. Nada foi enviado."
            }
            Self::ConsentRequired => {
                "Este projeto ainda não tem consentimento para o OpenRouter. Nada foi enviado."
            }
            Self::ModelNotSet => {
                "Escolha um modelo padrão para este projeto antes de perguntar. Nada foi enviado."
            }
            Self::KeyNotConfigured => {
                "Salve uma chave do OpenRouter antes de perguntar. Nada foi enviado."
            }
            Self::ChatBusy => "Já existe uma pergunta em andamento.",
            Self::PathNotAllowed => {
                "Este caminho não pode ser alterado pelo Lume. Nada foi escrito."
            }
            Self::FileNotEditable => {
                "Este arquivo não pode ser alterado pelo Lume: não é texto, é grande demais ou não é um arquivo comum. Nada foi escrito."
            }
            Self::ChangeConflict => "O arquivo mudou desde a proposta. Nada foi escrito.",
            Self::UnknownChange => "Alteração não encontrada.",
            Self::InvalidChangeTransition => {
                "Esta alteração não pode receber essa ação agora. Nada foi escrito."
            }
            Self::TooManyOpenChanges => {
                "Há alterações demais em aberto. Aprove, rejeite ou desfaça uma antes de propor outra."
            }
            Self::ChangeWrite => {
                "Não foi possível escrever o arquivo do projeto. Nada foi alterado."
            }
            Self::WorkspaceRefused(message) => message,
            Self::WorkspaceExists => "Este projeto já está na lista.",
            Self::ModelsNetwork => "Não foi possível buscar a lista de modelos do OpenRouter.",
            Self::ModelsInvalid => "O OpenRouter respondeu com uma lista de modelos inválida.",
            Self::ModelsTooLarge => "A lista de modelos do OpenRouter é grande demais.",
            Self::ModelsCancelled => "A busca da lista de modelos foi cancelada.",
            Self::ModelsBusy => "A lista de modelos já está sendo buscada.",
            Self::SuggestionNotAccepted => {
                "Aceite a sugestão antes de gerar a alteração. Nada foi enviado."
            }
            Self::SuggestionWithoutFiles => {
                "A sugestão não indica arquivos do projeto que possam ser alterados. Nada foi enviado."
            }
            Self::LocalProviderOff => {
                "O provedor local deste modelo está desligado em Ajustes. Nada foi enviado."
            }
            Self::LocalUnreachable => {
                "O servidor local não respondeu. Abra o programa neste computador e teste de novo."
            }
            Self::LocalInvalid => "O servidor local respondeu algo que não é uma lista de modelos.",
            Self::BackupInvalid => {
                "Este arquivo não é um backup válido do Lume. Nada foi alterado."
            }
            Self::BackupVersion => {
                "Este backup foi feito por uma versão diferente do Lume, que esta não lê. Nada foi alterado."
            }
            Self::BackupTooLarge => "O backup passa do limite de 64 MiB. Nada foi alterado.",
            Self::BackupFile => "Não foi possível ler ou gravar o arquivo escolhido.",
            Self::BackupDestination => {
                "Escolha uma pasta fora da pasta de dados do Lume. Nada foi gravado."
            }
            Self::BackupPreviewGone => {
                "Esta prévia não vale mais. Escolha o arquivo de novo. Nada foi alterado."
            }
            Self::DatabaseDamaged => {
                "O banco de dados está danificado. Restaure uma cópia para continuar."
            }
            Self::UnknownCopy => "Cópia não encontrada. Nada foi alterado.",
            Self::RestoreFailed => {
                "Não foi possível restaurar esta cópia. Os arquivos danificados foram preservados."
            }
            Self::RecoveryNotNeeded => "O banco de dados está aberto. Não há o que recuperar.",
            Self::IndexBusy => "Já existe uma indexação em andamento.",
            Self::UnknownInsight => "Este ponto não está mais aberto.",
            Self::ValidationBusy => "Já existe uma verificação em andamento.",
            Self::CheckUnavailable => {
                "O projeto não oferece mais esta verificação. Nada foi executado."
            }
            Self::CheckProgramMissing => {
                "O programa desta verificação não foi encontrado fora da pasta do projeto. Nada foi executado."
            }
            Self::ValidationUnsupported => {
                "O Lume ainda não executa verificações neste sistema. Nada foi executado."
            }
        }
    }
}

impl Serialize for CommandError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        let mut state = serializer.serialize_struct("CommandError", 2)?;
        state.serialize_field("code", self.code())?;
        state.serialize_field("message", self.message())?;
        state.end()
    }
}
