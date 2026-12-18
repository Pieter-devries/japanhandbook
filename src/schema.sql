CREATE TABLE IF NOT EXISTS users (
  id TEXT PRIMARY KEY,
  email TEXT NOT NULL UNIQUE COLLATE NOCASE,
  display_name TEXT,
  password_hash TEXT NOT NULL,
  role TEXT NOT NULL DEFAULT 'member' CHECK (role IN ('member', 'maintainer')),
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);

CREATE TABLE IF NOT EXISTS sessions (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  token_hash TEXT NOT NULL UNIQUE,
  expires_at TEXT NOT NULL,
  revoked_at TEXT,
  created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_sessions_user ON sessions(user_id);

CREATE TABLE IF NOT EXISTS api_keys (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  name TEXT NOT NULL,
  key_prefix TEXT NOT NULL,
  key_hash TEXT NOT NULL UNIQUE,
  scopes_json TEXT NOT NULL,
  last_used_at TEXT,
  revoked_at TEXT,
  created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_api_keys_user ON api_keys(user_id);

CREATE TABLE IF NOT EXISTS guides (
  slug TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  summary TEXT NOT NULL,
  category TEXT NOT NULL DEFAULT 'general',
  region TEXT NOT NULL,
  scope_json TEXT NOT NULL,
  topics_json TEXT NOT NULL,
  japanese_terms_json TEXT NOT NULL,
  sections_json TEXT NOT NULL,
  citations_json TEXT NOT NULL,
  last_verified_at TEXT NOT NULL,
  current_revision INTEGER NOT NULL DEFAULT 1,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_guides_region ON guides(region);
CREATE INDEX IF NOT EXISTS idx_guides_category ON guides(category);

CREATE TABLE IF NOT EXISTS guide_revisions (
  id TEXT PRIMARY KEY,
  guide_slug TEXT NOT NULL REFERENCES guides(slug) ON DELETE CASCADE,
  revision INTEGER NOT NULL,
  proposal_id TEXT,
  snapshot_json TEXT NOT NULL,
  merged_by_user_id TEXT REFERENCES users(id),
  created_at TEXT NOT NULL,
  UNIQUE (guide_slug, revision)
);

CREATE TABLE IF NOT EXISTS change_proposals (
  id TEXT PRIMARY KEY,
  proposal_type TEXT NOT NULL CHECK (proposal_type IN ('create_guide', 'update_guide')),
  target_slug TEXT NOT NULL,
  base_revision INTEGER,
  title TEXT NOT NULL,
  rationale TEXT NOT NULL,
  proposed_payload_json TEXT NOT NULL,
  citations_json TEXT NOT NULL,
  status TEXT NOT NULL DEFAULT 'pending_review' CHECK (status IN ('pending_review', 'changes_requested', 'merged', 'rejected')),
  author_user_id TEXT NOT NULL REFERENCES users(id),
  reviewer_user_id TEXT REFERENCES users(id),
  review_note TEXT,
  resulting_revision INTEGER,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  reviewed_at TEXT,
  request_id TEXT REFERENCES info_requests(id)
);
CREATE INDEX IF NOT EXISTS idx_proposals_status ON change_proposals(status);
CREATE INDEX IF NOT EXISTS idx_proposals_slug ON change_proposals(target_slug);

CREATE TABLE IF NOT EXISTS info_requests (
  id TEXT PRIMARY KEY,
  title TEXT NOT NULL,
  question TEXT NOT NULL,
  region TEXT NOT NULL DEFAULT 'kanto',
  prefecture TEXT,
  municipality TEXT,
  topic TEXT,
  target_slug TEXT,
  suggested_urls_json TEXT NOT NULL DEFAULT '[]',
  status TEXT NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'researching', 'proposal_linked', 'fulfilled', 'declined')),
  author_user_id TEXT NOT NULL REFERENCES users(id),
  linked_proposal_id TEXT REFERENCES change_proposals(id),
  maintainer_note TEXT,
  vote_count INTEGER NOT NULL DEFAULT 1,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL,
  fulfilled_at TEXT
);
CREATE INDEX IF NOT EXISTS idx_info_requests_status ON info_requests(status);
CREATE INDEX IF NOT EXISTS idx_info_requests_region ON info_requests(region);
CREATE INDEX IF NOT EXISTS idx_info_requests_votes ON info_requests(vote_count DESC, created_at DESC);
CREATE INDEX IF NOT EXISTS idx_info_requests_proposal ON info_requests(linked_proposal_id);

CREATE TABLE IF NOT EXISTS info_request_votes (
  request_id TEXT NOT NULL REFERENCES info_requests(id) ON DELETE CASCADE,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  created_at TEXT NOT NULL,
  PRIMARY KEY (request_id, user_id)
);

CREATE TABLE IF NOT EXISTS vault_items (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  item_kind TEXT NOT NULL CHECK (item_kind IN ('profile_note', 'preference', 'search_history', 'checklist')),
  alg TEXT NOT NULL CHECK (alg = 'AES-256-GCM'),
  kdf TEXT NOT NULL CHECK (kdf IN ('PBKDF2-SHA256', 'scrypt', 'Argon2id')),
  kdf_salt TEXT NOT NULL,
  kdf_params_json TEXT NOT NULL,
  iv TEXT NOT NULL,
  auth_tag TEXT NOT NULL,
  aad TEXT,
  key_version INTEGER NOT NULL DEFAULT 1,
  ciphertext TEXT NOT NULL,
  ciphertext_bytes INTEGER NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_vault_items_user ON vault_items(user_id);

CREATE TABLE IF NOT EXISTS vault_documents (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  doc_kind TEXT NOT NULL CHECK (doc_kind IN ('tax_slip', 'contract', 'banking', 'other')),
  alg TEXT NOT NULL CHECK (alg = 'AES-256-GCM'),
  kdf TEXT NOT NULL CHECK (kdf IN ('PBKDF2-SHA256', 'scrypt', 'Argon2id')),
  kdf_salt TEXT NOT NULL,
  kdf_params_json TEXT NOT NULL,
  iv TEXT NOT NULL,
  auth_tag TEXT NOT NULL,
  aad TEXT,
  key_version INTEGER NOT NULL DEFAULT 1,
  encrypted_meta_iv TEXT NOT NULL,
  encrypted_meta_auth_tag TEXT NOT NULL,
  encrypted_meta_ciphertext TEXT NOT NULL,
  blob_rel_path TEXT NOT NULL,
  blob_sha256 TEXT NOT NULL,
  blob_size_bytes INTEGER NOT NULL,
  created_at TEXT NOT NULL,
  updated_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_vault_docs_user ON vault_documents(user_id);

CREATE TABLE IF NOT EXISTS password_reset_tokens (
  id TEXT PRIMARY KEY,
  user_id TEXT NOT NULL REFERENCES users(id) ON DELETE CASCADE,
  token_hash TEXT NOT NULL UNIQUE,
  expires_at TEXT NOT NULL,
  used_at TEXT,
  created_at TEXT NOT NULL
);
CREATE INDEX IF NOT EXISTS idx_password_reset_tokens_user ON password_reset_tokens(user_id);
CREATE INDEX IF NOT EXISTS idx_password_reset_tokens_expires ON password_reset_tokens(expires_at);
