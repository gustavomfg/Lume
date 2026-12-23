-- Lume schema, version 1.
--
-- Every ordinary table is STRICT, so a value of the wrong type is refused instead of stored. Closed sets of values are CHECKs.
-- Dates are UTC text in the ISO 8601 form, which sorts by time. A column that ends in `_json` holds a JSON document.
-- Never edit this file after a release: a change of the schema is a new file, listed in `migrations/mod.rs`.

-- Application settings. Keys that start with `maintenance.` belong to the runtime.

CREATE TABLE settings (
  key TEXT PRIMARY KEY NOT NULL,
  value TEXT NOT NULL
) STRICT, WITHOUT ROWID;

-- Projects. Conversations, artifacts, suggestions and the free-form memory name a project by its path without a
-- foreign key on purpose: removing a project from the list keeps its history.

CREATE TABLE workspaces (
  path TEXT PRIMARY KEY NOT NULL,
  name TEXT NOT NULL,
  favorite INTEGER NOT NULL DEFAULT 0 CHECK(favorite IN (0,1)),
  authorized INTEGER NOT NULL DEFAULT 1 CHECK(authorized IN (0,1)),
  created_at TEXT NOT NULL,
  last_opened_at TEXT NOT NULL
) STRICT;
CREATE INDEX idx_workspaces_recent ON workspaces(favorite DESC, last_opened_at DESC, path);

CREATE TABLE workspace_memory (
  workspace TEXT PRIMARY KEY NOT NULL,
  content TEXT NOT NULL,
  updated_at TEXT NOT NULL
) STRICT;

-- Conversations and what they produce.

CREATE TABLE conversations (
  id TEXT PRIMARY KEY NOT NULL,
  title TEXT NOT NULL,
  workspace TEXT NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
) STRICT;
CREATE INDEX idx_conversations_updated ON conversations(updated_at DESC, id DESC);

CREATE TABLE messages (
  id TEXT PRIMARY KEY NOT NULL,
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  role TEXT NOT NULL CHECK(role IN ('user','assistant','system')),
  content TEXT NOT NULL,
  metadata TEXT,
  created_at TEXT NOT NULL
) STRICT;
CREATE INDEX idx_messages_conversation ON messages(conversation_id, created_at);

CREATE TABLE artifacts (
  id TEXT PRIMARY KEY NOT NULL,
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  workspace TEXT NOT NULL,
  type TEXT NOT NULL,
  title TEXT NOT NULL,
  file_path TEXT,
  content TEXT,
  metadata TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
) STRICT;
CREATE INDEX idx_artifacts_conversation ON artifacts(conversation_id, updated_at);
CREATE INDEX idx_artifacts_file ON artifacts(conversation_id, file_path, updated_at DESC);

CREATE TABLE suggestions (
  id TEXT PRIMARY KEY NOT NULL,
  workspace_id TEXT NOT NULL,
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  title TEXT NOT NULL,
  description TEXT NOT NULL,
  reasoning TEXT NOT NULL,
  category TEXT NOT NULL CHECK(category IN ('architecture','security','performance','bug','cleanup','testing','documentation','dependency','accessibility')),
  severity TEXT NOT NULL CHECK(severity IN ('info','low','medium','high','critical')),
  affected_files TEXT NOT NULL,
  proposed_changes TEXT NOT NULL,
  expected_benefits TEXT NOT NULL DEFAULT '[]',
  complexity TEXT NOT NULL DEFAULT 'medium' CHECK(complexity IN ('low','medium','high')),
  risk TEXT NOT NULL DEFAULT 'medium' CHECK(risk IN ('low','medium','high')),
  evidence TEXT NOT NULL DEFAULT '[]',
  confidence INTEGER NOT NULL DEFAULT 60 CHECK(confidence BETWEEN 0 AND 100),
  source TEXT NOT NULL DEFAULT 'Análise do agente',
  responsible TEXT NOT NULL DEFAULT 'Agente de revisão',
  status TEXT NOT NULL CHECK(status IN ('new','in-analysis','accepted','rejected','resolved','deferred','invalid')),
  result TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
) STRICT;
CREATE INDEX idx_suggestions_conversation ON suggestions(conversation_id, updated_at);
CREATE INDEX idx_suggestions_workspace ON suggestions(workspace_id, updated_at DESC);

CREATE TABLE suggestion_decisions (
  id TEXT PRIMARY KEY NOT NULL,
  suggestion_id TEXT NOT NULL REFERENCES suggestions(id) ON DELETE CASCADE,
  status TEXT NOT NULL CHECK(status IN ('new','in-analysis','accepted','rejected','resolved','deferred','invalid')),
  result TEXT,
  created_at TEXT NOT NULL
) STRICT;
CREATE INDEX idx_suggestion_decisions_suggestion ON suggestion_decisions(suggestion_id, created_at);

CREATE TABLE approval_audit (
  id TEXT PRIMARY KEY NOT NULL,
  approval_key TEXT NOT NULL,
  decision TEXT NOT NULL CHECK(decision IN ('accepted','declined')),
  command TEXT,
  risk TEXT,
  created_at TEXT NOT NULL
) STRICT;

-- Memories, with their audit history and full-text index.

CREATE TABLE brain_memories (
  id TEXT PRIMARY KEY NOT NULL,
  workspace_id TEXT NOT NULL REFERENCES workspaces(path) ON DELETE CASCADE,
  conversation_id TEXT REFERENCES conversations(id) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK(kind IN ('fact','decision','preference','constraint','learning')),
  scope TEXT NOT NULL CHECK(scope IN ('workspace','conversation')),
  status TEXT NOT NULL CHECK(status IN ('candidate','active','outdated','archived')),
  content TEXT NOT NULL,
  confidence INTEGER NOT NULL CHECK(confidence BETWEEN 0 AND 100),
  source_type TEXT NOT NULL CHECK(source_type IN ('manual','message','agent')),
  source_id TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  last_confirmed_at TEXT,
  last_used_at TEXT,
  use_count INTEGER NOT NULL DEFAULT 0,
  CHECK((scope = 'workspace' AND conversation_id IS NULL) OR (scope = 'conversation' AND conversation_id IS NOT NULL))
) STRICT;
CREATE INDEX idx_brain_memories_workspace ON brain_memories(workspace_id, status, updated_at DESC);
CREATE INDEX idx_brain_memories_conversation ON brain_memories(conversation_id, status, updated_at DESC);

CREATE VIRTUAL TABLE brain_memories_fts USING fts5(content, content='brain_memories', content_rowid='rowid', tokenize='unicode61 remove_diacritics 2');
CREATE TRIGGER brain_memories_ai AFTER INSERT ON brain_memories BEGIN
  INSERT INTO brain_memories_fts(rowid, content) VALUES (new.rowid, new.content);
END;
CREATE TRIGGER brain_memories_ad AFTER DELETE ON brain_memories BEGIN
  INSERT INTO brain_memories_fts(brain_memories_fts, rowid, content) VALUES ('delete', old.rowid, old.content);
END;
CREATE TRIGGER brain_memories_au AFTER UPDATE OF content ON brain_memories BEGIN
  INSERT INTO brain_memories_fts(brain_memories_fts, rowid, content) VALUES ('delete', old.rowid, old.content);
  INSERT INTO brain_memories_fts(rowid, content) VALUES (new.rowid, new.content);
END;

CREATE TABLE brain_memory_history (
  id TEXT PRIMARY KEY NOT NULL,
  memory_id TEXT NOT NULL REFERENCES brain_memories(id) ON DELETE CASCADE,
  action TEXT NOT NULL CHECK(action IN ('created','edited','approved','disapproved','marked-outdated','archived','restored')),
  from_status TEXT CHECK(from_status IS NULL OR from_status IN ('candidate','active','outdated','archived')),
  to_status TEXT NOT NULL CHECK(to_status IN ('candidate','active','outdated','archived')),
  summary TEXT NOT NULL CHECK(length(summary) BETWEEN 1 AND 500),
  created_at TEXT NOT NULL
) STRICT;
CREATE INDEX idx_brain_memory_history_memory ON brain_memory_history(memory_id, created_at DESC);

-- Providers and models. Credentials are never here: `credential_ref` names an entry of the encrypted vault.

CREATE TABLE provider_configs (
  id TEXT PRIMARY KEY NOT NULL,
  provider_type TEXT NOT NULL,
  display_name TEXT NOT NULL CHECK(length(display_name) BETWEEN 1 AND 500),
  source TEXT NOT NULL CHECK(source IN ('local','remote')),
  base_url TEXT NOT NULL CHECK(length(base_url) BETWEEN 1 AND 2048),
  enabled INTEGER NOT NULL CHECK(enabled IN (0,1)),
  requires_authentication INTEGER NOT NULL CHECK(requires_authentication IN (0,1)),
  credential_ref TEXT UNIQUE,
  timeout_ms INTEGER NOT NULL CHECK(timeout_ms BETWEEN 1000 AND 120000),
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  CHECK(credential_ref IS NULL OR length(credential_ref) = 36)
) STRICT;
CREATE INDEX idx_provider_configs_enabled ON provider_configs(enabled DESC, updated_at DESC);

CREATE TABLE model_catalog (
  provider_id TEXT NOT NULL CHECK(length(provider_id) BETWEEN 1 AND 512),
  model_id TEXT NOT NULL CHECK(length(model_id) BETWEEN 1 AND 512),
  descriptor TEXT NOT NULL CHECK(length(descriptor) BETWEEN 2 AND 100000),
  updated_at TEXT NOT NULL,
  PRIMARY KEY(provider_id, model_id)
) STRICT, WITHOUT ROWID;

CREATE TABLE workspace_model_bindings (
  workspace_id TEXT PRIMARY KEY NOT NULL REFERENCES workspaces(path) ON DELETE CASCADE,
  bindings TEXT NOT NULL CHECK(length(bindings) BETWEEN 2 AND 50000),
  updated_at TEXT NOT NULL
) STRICT;

-- Structural index of a project. Derived data: it can be rebuilt from the files.

CREATE TABLE project_index_runs (
  id TEXT PRIMARY KEY NOT NULL,
  workspace TEXT NOT NULL REFERENCES workspaces(path) ON DELETE CASCADE,
  index_version INTEGER NOT NULL CHECK(index_version >= 1),
  kind TEXT NOT NULL CHECK(kind IN ('initial','incremental','reconcile','retry','manual')),
  status TEXT NOT NULL CHECK(status IN ('queued','running','completed','cancelled','failed')),
  phase TEXT NOT NULL CHECK(phase IN ('discovering','hashing','parsing','persisting','completed','cancelled')),
  total_files INTEGER NOT NULL DEFAULT 0 CHECK(total_files >= 0),
  processed_files INTEGER NOT NULL DEFAULT 0 CHECK(processed_files >= 0),
  failed_files INTEGER NOT NULL DEFAULT 0 CHECK(failed_files >= 0),
  unsupported_files INTEGER NOT NULL DEFAULT 0 CHECK(unsupported_files >= 0),
  pending_files INTEGER NOT NULL DEFAULT 0 CHECK(pending_files >= 0),
  started_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  completed_at TEXT,
  error TEXT
) STRICT;
CREATE INDEX idx_project_index_runs_workspace ON project_index_runs(workspace, updated_at DESC);

CREATE TABLE project_index_files (
  workspace TEXT NOT NULL REFERENCES workspaces(path) ON DELETE CASCADE,
  relative_path TEXT NOT NULL,
  classification TEXT NOT NULL CHECK(classification IN ('source','configuration','documentation','lockfile','asset','unknown')),
  language TEXT NOT NULL,
  extension TEXT NOT NULL,
  size INTEGER NOT NULL CHECK(size >= 0),
  mtime_ms REAL NOT NULL CHECK(mtime_ms >= 0),
  ctime_ms REAL NOT NULL CHECK(ctime_ms >= 0),
  mode INTEGER NOT NULL CHECK(mode >= 0),
  observed_hash TEXT CHECK(observed_hash IS NULL OR length(observed_hash) = 64),
  analyzed_hash TEXT CHECK(analyzed_hash IS NULL OR length(analyzed_hash) = 64),
  state TEXT NOT NULL CHECK(state IN ('discovered','pending','processing','indexed','unsupported','failed','deleted','excluded')),
  excluded INTEGER NOT NULL DEFAULT 0 CHECK(excluded IN (0,1)),
  exclusion_reason TEXT,
  parser_id TEXT,
  parser_version TEXT,
  error TEXT,
  discovered_at TEXT NOT NULL,
  analyzed_at TEXT,
  PRIMARY KEY(workspace, relative_path)
) STRICT;
CREATE INDEX idx_project_index_files_state ON project_index_files(workspace, state, relative_path);
CREATE INDEX idx_project_index_files_language ON project_index_files(workspace, language, relative_path);

CREATE TABLE project_index_symbols (
  id TEXT PRIMARY KEY NOT NULL,
  workspace TEXT NOT NULL,
  relative_path TEXT NOT NULL,
  analyzed_hash TEXT NOT NULL CHECK(length(analyzed_hash) = 64),
  kind TEXT NOT NULL,
  name TEXT NOT NULL,
  qualified_name TEXT,
  scope TEXT,
  signature TEXT,
  start_line INTEGER NOT NULL CHECK(start_line >= 1),
  start_column INTEGER NOT NULL CHECK(start_column >= 1),
  end_line INTEGER NOT NULL CHECK(end_line >= start_line),
  end_column INTEGER NOT NULL CHECK(end_column >= 1),
  exported INTEGER NOT NULL DEFAULT 0 CHECK(exported IN (0,1)),
  parser_id TEXT NOT NULL,
  parser_version TEXT NOT NULL,
  FOREIGN KEY (workspace, relative_path) REFERENCES project_index_files(workspace, relative_path) ON DELETE CASCADE
) STRICT;
CREATE INDEX idx_project_index_symbols_file ON project_index_symbols(workspace, relative_path, start_line);
CREATE INDEX idx_project_index_symbols_name ON project_index_symbols(workspace, name);

CREATE TABLE project_index_imports (
  id TEXT NOT NULL,
  workspace TEXT NOT NULL,
  source_path TEXT NOT NULL,
  source_hash TEXT NOT NULL CHECK(length(source_hash) = 64),
  specifier TEXT NOT NULL,
  target_path TEXT,
  target_hash TEXT CHECK(target_hash IS NULL OR length(target_hash) = 64),
  kind TEXT NOT NULL,
  imported_names TEXT NOT NULL,
  start_line INTEGER NOT NULL CHECK(start_line >= 1),
  start_column INTEGER NOT NULL CHECK(start_column >= 1),
  end_line INTEGER NOT NULL CHECK(end_line >= start_line),
  end_column INTEGER NOT NULL CHECK(end_column >= 1),
  resolution TEXT NOT NULL CHECK(resolution IN ('local','external','unresolved')),
  PRIMARY KEY(workspace,id),
  FOREIGN KEY (workspace, source_path) REFERENCES project_index_files(workspace, relative_path) ON DELETE CASCADE
) STRICT;
CREATE INDEX idx_project_index_imports_source ON project_index_imports(workspace, source_path, start_line);
CREATE INDEX idx_project_index_imports_target ON project_index_imports(workspace, target_path);

CREATE TABLE project_index_exports (
  id TEXT NOT NULL,
  workspace TEXT NOT NULL,
  source_path TEXT NOT NULL,
  source_hash TEXT NOT NULL CHECK(length(source_hash) = 64),
  name TEXT NOT NULL,
  kind TEXT NOT NULL,
  target_path TEXT,
  target_hash TEXT CHECK(target_hash IS NULL OR length(target_hash) = 64),
  start_line INTEGER NOT NULL CHECK(start_line >= 1),
  start_column INTEGER NOT NULL CHECK(start_column >= 1),
  end_line INTEGER NOT NULL CHECK(end_line >= start_line),
  end_column INTEGER NOT NULL CHECK(end_column >= 1),
  PRIMARY KEY(workspace,id),
  FOREIGN KEY (workspace, source_path) REFERENCES project_index_files(workspace, relative_path) ON DELETE CASCADE
) STRICT;
CREATE INDEX idx_project_index_exports_source ON project_index_exports(workspace, source_path, start_line);

CREATE TABLE project_stack_evidence (
  id TEXT PRIMARY KEY NOT NULL,
  workspace TEXT NOT NULL REFERENCES workspaces(path) ON DELETE CASCADE,
  category TEXT NOT NULL,
  value TEXT NOT NULL,
  confidence INTEGER NOT NULL CHECK(confidence BETWEEN 0 AND 100),
  source_path TEXT NOT NULL,
  source_hash TEXT NOT NULL CHECK(length(source_hash) = 64),
  source_line INTEGER,
  reason TEXT NOT NULL,
  detected_at TEXT NOT NULL,
  UNIQUE(workspace, category, value, source_path, source_hash, reason)
) STRICT;
CREATE INDEX idx_project_stack_evidence_workspace ON project_stack_evidence(workspace, category, value);

CREATE TABLE project_index_exclusions (
  workspace TEXT NOT NULL REFERENCES workspaces(path) ON DELETE CASCADE,
  relative_path TEXT NOT NULL,
  reason TEXT NOT NULL,
  detected_at TEXT NOT NULL,
  PRIMARY KEY(workspace, relative_path)
) STRICT, WITHOUT ROWID;

-- Semantic index of a project. Derived data.

CREATE TABLE semantic_index_runs (
  id TEXT PRIMARY KEY NOT NULL,
  workspace TEXT NOT NULL REFERENCES workspaces(path) ON DELETE CASCADE,
  index_version INTEGER NOT NULL CHECK(index_version >= 1),
  kind TEXT NOT NULL CHECK(kind IN ('initial','incremental','rebuild','retry')),
  status TEXT NOT NULL CHECK(status IN ('queued','running','completed','cancelled','failed')),
  total_files INTEGER NOT NULL DEFAULT 0 CHECK(total_files >= 0),
  processed_files INTEGER NOT NULL DEFAULT 0 CHECK(processed_files >= 0),
  indexed_units INTEGER NOT NULL DEFAULT 0 CHECK(indexed_units >= 0),
  lexical_only_units INTEGER NOT NULL DEFAULT 0 CHECK(lexical_only_units >= 0),
  failed_files INTEGER NOT NULL DEFAULT 0 CHECK(failed_files >= 0),
  excluded_files INTEGER NOT NULL DEFAULT 0 CHECK(excluded_files >= 0),
  started_at TEXT NOT NULL,
  completed_at TEXT,
  updated_at TEXT NOT NULL,
  error TEXT
) STRICT;
CREATE INDEX idx_semantic_index_runs_workspace ON semantic_index_runs(workspace, updated_at DESC);

CREATE TABLE semantic_units (
  id TEXT PRIMARY KEY NOT NULL,
  workspace TEXT NOT NULL,
  relative_path TEXT NOT NULL,
  kind TEXT NOT NULL CHECK(kind IN ('symbol','markdown-section','configuration','text')),
  language TEXT,
  symbol_id TEXT,
  symbol_name TEXT,
  start_line INTEGER NOT NULL CHECK(start_line >= 1),
  start_column INTEGER NOT NULL CHECK(start_column >= 1),
  end_line INTEGER NOT NULL CHECK(end_line >= start_line),
  end_column INTEGER NOT NULL CHECK(end_column >= 1),
  start_offset INTEGER CHECK(start_offset IS NULL OR start_offset >= 0),
  end_offset INTEGER CHECK(end_offset IS NULL OR end_offset >= 0),
  source_hash TEXT NOT NULL CHECK(length(source_hash) = 64),
  chunk_hash TEXT NOT NULL CHECK(length(chunk_hash) = 64),
  normalized_text TEXT NOT NULL CHECK(length(normalized_text) BETWEEN 1 AND 100000),
  chunk_strategy_version TEXT NOT NULL CHECK(length(chunk_strategy_version) BETWEEN 1 AND 100),
  embedding_provider_id TEXT,
  embedding_model_id TEXT,
  embedding_model_version TEXT,
  embedding_dimensions INTEGER CHECK(embedding_dimensions IS NULL OR embedding_dimensions > 0),
  embedding BLOB,
  status TEXT NOT NULL CHECK(status IN ('pending','processing','lexical-only','indexed','stale','failed','incompatible','excluded')),
  error TEXT,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  indexed_at TEXT,
  FOREIGN KEY (workspace, relative_path) REFERENCES project_index_files(workspace, relative_path) ON DELETE CASCADE,
  CHECK((embedding IS NULL AND embedding_dimensions IS NULL) OR (embedding IS NOT NULL AND embedding_dimensions IS NOT NULL)),
  CHECK((embedding_provider_id IS NULL AND embedding_model_id IS NULL AND embedding_model_version IS NULL) OR (embedding_provider_id IS NOT NULL AND embedding_model_id IS NOT NULL))
) STRICT;
CREATE INDEX idx_semantic_units_workspace_path ON semantic_units(workspace, relative_path, start_line);
CREATE INDEX idx_semantic_units_workspace_status ON semantic_units(workspace, status, updated_at DESC);
CREATE INDEX idx_semantic_units_workspace_language ON semantic_units(workspace, language, relative_path);
CREATE INDEX idx_semantic_units_chunk ON semantic_units(workspace, source_hash, chunk_hash, chunk_strategy_version);

CREATE VIRTUAL TABLE semantic_units_fts USING fts5(normalized_text, content='semantic_units', content_rowid='rowid', tokenize='unicode61 remove_diacritics 2');
CREATE TRIGGER semantic_units_ai AFTER INSERT ON semantic_units BEGIN
  INSERT INTO semantic_units_fts(rowid, normalized_text) VALUES (new.rowid, new.normalized_text);
END;
CREATE TRIGGER semantic_units_ad AFTER DELETE ON semantic_units BEGIN
  INSERT INTO semantic_units_fts(semantic_units_fts, rowid, normalized_text) VALUES ('delete', old.rowid, old.normalized_text);
END;
CREATE TRIGGER semantic_units_au AFTER UPDATE OF normalized_text ON semantic_units BEGIN
  INSERT INTO semantic_units_fts(semantic_units_fts, rowid, normalized_text) VALUES ('delete', old.rowid, old.normalized_text);
  INSERT INTO semantic_units_fts(rowid, normalized_text) VALUES (new.rowid, new.normalized_text);
END;

-- Executions, their checkpoints and the changes they made.

CREATE TABLE executions (
  id TEXT PRIMARY KEY NOT NULL,
  workspace TEXT NOT NULL REFERENCES workspaces(path) ON DELETE CASCADE,
  conversation_id TEXT NOT NULL REFERENCES conversations(id) ON DELETE CASCADE,
  prompt TEXT NOT NULL,
  mode TEXT NOT NULL CHECK(mode IN ('build','review','docs')),
  status TEXT NOT NULL CHECK(status IN ('created','planning','running','awaiting-review','validating','completed','failed','cancelled')),
  decision TEXT NOT NULL CHECK(decision IN ('pending','accepted','partially-accepted','rejected','reverted','conflicted')),
  retry_of TEXT REFERENCES executions(id) ON DELETE SET NULL,
  started_at TEXT NOT NULL,
  finished_at TEXT,
  error TEXT
) STRICT;
CREATE INDEX idx_executions_workspace_started ON executions(workspace, started_at DESC);
CREATE INDEX idx_executions_conversation_started ON executions(conversation_id, started_at DESC);
CREATE INDEX idx_executions_retry ON executions(retry_of);

CREATE TABLE checkpoints (
  id TEXT PRIMARY KEY NOT NULL,
  execution_id TEXT NOT NULL REFERENCES executions(id) ON DELETE CASCADE,
  workspace TEXT NOT NULL REFERENCES workspaces(path) ON DELETE CASCADE,
  phase TEXT NOT NULL CHECK(phase IN ('before','after')),
  status TEXT NOT NULL CHECK(status IN ('capturing','ready','failed')),
  captured_at TEXT NOT NULL,
  root_path TEXT NOT NULL,
  error TEXT
) STRICT;
CREATE INDEX idx_checkpoints_execution_phase ON checkpoints(execution_id, phase, captured_at DESC);
CREATE INDEX idx_checkpoints_workspace ON checkpoints(workspace);

CREATE TABLE checkpoint_files (
  id TEXT PRIMARY KEY NOT NULL,
  checkpoint_id TEXT NOT NULL REFERENCES checkpoints(id) ON DELETE CASCADE,
  relative_path TEXT NOT NULL,
  exists_flag INTEGER NOT NULL CHECK(exists_flag IN (0,1)),
  kind TEXT NOT NULL CHECK(kind IN ('file','directory','symlink','missing')),
  size INTEGER,
  mode INTEGER,
  hash TEXT,
  content_path TEXT,
  UNIQUE(checkpoint_id, relative_path)
) STRICT;

CREATE TABLE change_sets (
  id TEXT PRIMARY KEY NOT NULL,
  execution_id TEXT NOT NULL REFERENCES executions(id) ON DELETE CASCADE,
  before_checkpoint_id TEXT NOT NULL REFERENCES checkpoints(id) ON DELETE RESTRICT,
  after_checkpoint_id TEXT NOT NULL REFERENCES checkpoints(id) ON DELETE RESTRICT,
  status TEXT NOT NULL CHECK(status IN ('pending','accepted','partially-accepted','rejected','conflicted')),
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
) STRICT;
CREATE INDEX idx_change_sets_execution_updated ON change_sets(execution_id, updated_at DESC);
CREATE INDEX idx_change_sets_before ON change_sets(before_checkpoint_id);
CREATE INDEX idx_change_sets_after ON change_sets(after_checkpoint_id);

CREATE TABLE changes (
  id TEXT PRIMARY KEY NOT NULL,
  change_set_id TEXT NOT NULL REFERENCES change_sets(id) ON DELETE CASCADE,
  execution_id TEXT NOT NULL REFERENCES executions(id) ON DELETE CASCADE,
  checkpoint_id TEXT REFERENCES checkpoints(id) ON DELETE SET NULL,
  relative_path TEXT NOT NULL,
  original_path TEXT,
  operation TEXT NOT NULL CHECK(operation IN ('create','modify','delete','rename')),
  origin TEXT NOT NULL CHECK(origin IN ('agent-file-change','agent-command','validation','documents','manual')),
  before_hash TEXT,
  after_hash TEXT,
  before_size INTEGER,
  after_size INTEGER,
  policy TEXT NOT NULL DEFAULT 'allowed' CHECK(policy IN ('allowed','requires-approval','blocked')),
  policy_reason TEXT,
  status TEXT NOT NULL CHECK(status IN ('pending','accepted','rejected','edited','conflicted')),
  validation_status TEXT NOT NULL CHECK(validation_status IN ('unknown','pending','passed','failed','blocked')),
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
) STRICT;
CREATE INDEX idx_changes_change_set_path ON changes(change_set_id, relative_path);
CREATE INDEX idx_changes_execution_updated ON changes(execution_id, updated_at DESC);
CREATE INDEX idx_changes_checkpoint ON changes(checkpoint_id);

CREATE TABLE change_hunks (
  id TEXT PRIMARY KEY NOT NULL,
  change_id TEXT NOT NULL REFERENCES changes(id) ON DELETE CASCADE,
  sequence INTEGER NOT NULL CHECK(sequence >= 1),
  base_hash TEXT NOT NULL CHECK(length(base_hash) = 64),
  original_patch TEXT NOT NULL,
  final_patch TEXT NOT NULL,
  status TEXT NOT NULL CHECK(status IN ('pending','accepted','rejected','edited','conflicted')),
  start_line INTEGER NOT NULL CHECK(start_line >= 1),
  end_line INTEGER NOT NULL CHECK(end_line >= start_line),
  decision_at TEXT,
  UNIQUE(change_id, sequence)
) STRICT;

CREATE TABLE change_decision_operations (
  id TEXT PRIMARY KEY NOT NULL,
  execution_id TEXT NOT NULL REFERENCES executions(id) ON DELETE CASCADE,
  change_id TEXT NOT NULL REFERENCES changes(id) ON DELETE CASCADE,
  decision TEXT NOT NULL CHECK(decision IN ('accepted','rejected')),
  status TEXT NOT NULL CHECK(status IN ('running','completed','conflicted','interrupted')),
  started_at TEXT NOT NULL,
  finished_at TEXT,
  error TEXT
) STRICT;
CREATE UNIQUE INDEX idx_change_decision_active ON change_decision_operations(change_id) WHERE status IN ('running','conflicted','interrupted');
CREATE INDEX idx_change_decision_operations_execution ON change_decision_operations(execution_id);
CREATE INDEX idx_change_decision_operations_change ON change_decision_operations(change_id);

-- Validation and the evidence of an execution.

CREATE TABLE validation_runs (
  id TEXT PRIMARY KEY NOT NULL,
  workspace TEXT NOT NULL REFERENCES workspaces(path) ON DELETE CASCADE,
  kind TEXT NOT NULL CHECK(kind IN ('typecheck','lint','test','build','smoke')),
  command TEXT NOT NULL,
  args_json TEXT NOT NULL,
  status TEXT NOT NULL CHECK(status IN ('queued','running','passed','failed','cancelled','blocked')),
  exit_code INTEGER,
  duration_ms INTEGER CHECK(duration_ms IS NULL OR duration_ms >= 0),
  output_summary TEXT NOT NULL,
  artifacts_json TEXT NOT NULL,
  started_at TEXT NOT NULL,
  completed_at TEXT,
  error TEXT,
  execution_id TEXT REFERENCES executions(id) ON DELETE SET NULL
) STRICT;
CREATE INDEX idx_validation_runs_workspace ON validation_runs(workspace, started_at DESC);
CREATE INDEX idx_validation_runs_execution ON validation_runs(execution_id, started_at DESC);

CREATE TABLE execution_commands (
  id TEXT PRIMARY KEY NOT NULL,
  execution_id TEXT NOT NULL REFERENCES executions(id) ON DELETE CASCADE,
  command TEXT NOT NULL,
  args_json TEXT NOT NULL,
  source TEXT NOT NULL CHECK(source IN ('agent','validation','system')),
  status TEXT NOT NULL CHECK(status IN ('running','passed','failed','cancelled')),
  exit_code INTEGER,
  duration_ms INTEGER CHECK(duration_ms IS NULL OR duration_ms >= 0),
  output_summary TEXT NOT NULL,
  started_at TEXT NOT NULL,
  finished_at TEXT
) STRICT;
CREATE INDEX idx_execution_commands_execution ON execution_commands(execution_id, started_at);

CREATE TABLE execution_errors (
  id TEXT PRIMARY KEY NOT NULL,
  execution_id TEXT NOT NULL REFERENCES executions(id) ON DELETE CASCADE,
  stage TEXT NOT NULL CHECK(stage IN ('planning','mutation','validation','decision','rollback','persistence')),
  message TEXT NOT NULL,
  path TEXT,
  created_at TEXT NOT NULL
) STRICT;
CREATE INDEX idx_execution_errors_execution ON execution_errors(execution_id, created_at);

CREATE TABLE execution_validation_links (
  id TEXT PRIMARY KEY NOT NULL,
  execution_id TEXT NOT NULL REFERENCES executions(id) ON DELETE CASCADE,
  change_id TEXT REFERENCES changes(id) ON DELETE CASCADE,
  validation_id TEXT NOT NULL REFERENCES validation_runs(id) ON DELETE CASCADE,
  phase TEXT NOT NULL CHECK(phase IN ('before','proposed','after-decision')),
  created_at TEXT NOT NULL
) STRICT;
CREATE INDEX idx_execution_validation_links_execution ON execution_validation_links(execution_id, created_at);
CREATE INDEX idx_execution_validation_links_change ON execution_validation_links(change_id, created_at);
CREATE INDEX idx_execution_validation_links_validation ON execution_validation_links(validation_id);

CREATE TABLE interrupted_operations (
  id TEXT PRIMARY KEY NOT NULL,
  workspace TEXT NOT NULL REFERENCES workspaces(path) ON DELETE CASCADE,
  execution_id TEXT REFERENCES executions(id) ON DELETE CASCADE,
  kind TEXT NOT NULL,
  source_id TEXT NOT NULL,
  original_status TEXT NOT NULL,
  detected_at TEXT NOT NULL,
  message TEXT NOT NULL
) STRICT;
CREATE INDEX idx_interrupted_operations_workspace ON interrupted_operations(workspace,detected_at);
CREATE INDEX idx_interrupted_operations_execution ON interrupted_operations(execution_id);

CREATE TABLE workspace_evidence (
  id TEXT PRIMARY KEY NOT NULL,
  workspace TEXT NOT NULL REFERENCES workspaces(path) ON DELETE CASCADE,
  execution_id TEXT REFERENCES executions(id) ON DELETE CASCADE,
  kind TEXT NOT NULL,
  source_id TEXT NOT NULL,
  manifest_json TEXT NOT NULL CHECK(length(manifest_json) <= 12000000),
  stale_detected_at TEXT,
  stale_reason TEXT,
  verification_json TEXT,
  UNIQUE(kind,source_id)
) STRICT;
CREATE INDEX idx_workspace_evidence_execution ON workspace_evidence(workspace,execution_id);
CREATE INDEX idx_workspace_evidence_execution_id ON workspace_evidence(execution_id);

-- Engineering intelligence. Derived data.

CREATE TABLE engineering_signals (
  id TEXT PRIMARY KEY NOT NULL,
  workspace TEXT NOT NULL REFERENCES workspaces(path) ON DELETE CASCADE,
  fingerprint TEXT NOT NULL CHECK(length(fingerprint) = 64),
  category TEXT NOT NULL CHECK(category IN ('architecture','testing','security','documentation','dependencies','performance','developer-experience','release')),
  kind TEXT NOT NULL CHECK(length(kind) BETWEEN 1 AND 200),
  title TEXT NOT NULL CHECK(length(title) BETWEEN 1 AND 200),
  description TEXT NOT NULL CHECK(length(description) BETWEEN 1 AND 4000),
  severity TEXT NOT NULL CHECK(severity IN ('info','low','medium','high','critical')),
  confidence INTEGER NOT NULL CHECK(confidence BETWEEN 0 AND 100),
  evidence_json TEXT NOT NULL CHECK(length(evidence_json) BETWEEN 2 AND 500000),
  metric_json TEXT,
  source TEXT NOT NULL CHECK(source IN ('deterministic','correlation')),
  policy_version INTEGER NOT NULL CHECK(policy_version >= 1),
  detected_at TEXT NOT NULL,
  status TEXT NOT NULL CHECK(status IN ('active','resolved')),
  first_seen_at TEXT NOT NULL,
  last_seen_at TEXT NOT NULL,
  resolved_at TEXT,
  UNIQUE(workspace, fingerprint)
) STRICT;
CREATE INDEX idx_engineering_signals_workspace_status ON engineering_signals(workspace, status, last_seen_at DESC);
CREATE INDEX idx_engineering_signals_workspace_category ON engineering_signals(workspace, category, status, last_seen_at DESC);

CREATE TABLE engineering_health_snapshots (
  id TEXT PRIMARY KEY NOT NULL,
  workspace TEXT NOT NULL REFERENCES workspaces(path) ON DELETE CASCADE,
  policy_version INTEGER NOT NULL CHECK(policy_version >= 1),
  evaluated_at TEXT NOT NULL,
  previous_snapshot_id TEXT,
  sources_json TEXT NOT NULL CHECK(length(sources_json) BETWEEN 2 AND 100000),
  categories_json TEXT NOT NULL CHECK(length(categories_json) BETWEEN 2 AND 1000000),
  signal_fingerprints_json TEXT NOT NULL CHECK(length(signal_fingerprints_json) BETWEEN 2 AND 100000),
  state_fingerprint TEXT NOT NULL CHECK(length(state_fingerprint) = 64),
  signal_states_json TEXT NOT NULL DEFAULT '[]' CHECK(length(signal_states_json) BETWEEN 2 AND 100000),
  UNIQUE(workspace, state_fingerprint)
) STRICT;
CREATE INDEX idx_engineering_health_snapshots_workspace ON engineering_health_snapshots(workspace, evaluated_at DESC);

CREATE TABLE engineering_insights (
  id TEXT PRIMARY KEY NOT NULL,
  workspace TEXT NOT NULL REFERENCES workspaces(path) ON DELETE CASCADE,
  fingerprint TEXT NOT NULL CHECK(length(fingerprint) = 64),
  title TEXT NOT NULL CHECK(length(title) BETWEEN 1 AND 200),
  explanation TEXT NOT NULL CHECK(length(explanation) BETWEEN 1 AND 4000),
  related_signal_ids_json TEXT NOT NULL CHECK(length(related_signal_ids_json) BETWEEN 2 AND 100000),
  evidence_json TEXT NOT NULL CHECK(length(evidence_json) BETWEEN 2 AND 500000),
  suggested_action TEXT,
  confidence INTEGER NOT NULL CHECK(confidence BETWEEN 0 AND 100),
  status TEXT NOT NULL CHECK(status IN ('active','resolved')),
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  last_seen_at TEXT NOT NULL,
  UNIQUE(workspace, fingerprint)
) STRICT;
CREATE INDEX idx_engineering_insights_workspace_status ON engineering_insights(workspace, status, updated_at DESC);
