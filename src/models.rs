use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;

use crate::i18n::ReaderLang;

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct UserPublic {
    pub id: String,
    pub email: String,
    pub display_name: Option<String>,
    pub role: String,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AuthContext {
    pub user: UserPublic,
    pub method: String, // "session" | "api_key"
    pub session_id: Option<String>,
    pub api_key_id: Option<String>,
    pub scopes: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ApiKeyMeta {
    pub id: String,
    pub name: String,
    pub key_prefix: String,
    pub scopes: Vec<String>,
    pub last_used_at: Option<String>,
    pub revoked_at: Option<String>,
    pub created_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GuideScope {
    #[serde(default = "default_country")]
    pub country: String,
    #[serde(default)]
    pub regions: Vec<String>,
    #[serde(default)]
    pub prefectures: Vec<String>,
    #[serde(default)]
    pub municipalities: Vec<String>,
    #[serde(default)]
    pub resident_types: Vec<String>,
    #[serde(default)]
    pub life_stages: Vec<String>,
}

fn default_country() -> String {
    "JP".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq, Default)]
pub struct TermTranslation {
    #[serde(default)]
    pub meaning: String,
    #[serde(default)]
    pub counter_phrase: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct JapaneseTerm {
    pub kanji: String,
    #[serde(default)]
    pub reading: String,
    #[serde(default)]
    pub romaji: String,
    #[serde(default)]
    pub english: String,
    #[serde(default)]
    pub search_query: String,
    #[serde(default)]
    pub counter_phrase: String,
    #[serde(default)]
    pub counter_phrase_english: String,
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    pub translations: BTreeMap<String, TermTranslation>,
}

impl JapaneseTerm {
    /// Returns the localized term meaning for `lang`, falling back to `english`.
    pub fn meaning(&self, lang: ReaderLang) -> &str {
        if let Some(tr) = self.translations.get(lang.code()) {
            if !tr.meaning.trim().is_empty() {
                return tr.meaning.as_str();
            }
        }
        self.english.as_str()
    }

    /// Returns the localized counter-phrase meaning for `lang`, falling back to `counter_phrase_english`.
    pub fn counter_phrase_meaning(&self, lang: ReaderLang) -> &str {
        if let Some(tr) = self.translations.get(lang.code()) {
            if !tr.counter_phrase.trim().is_empty() {
                return tr.counter_phrase.as_str();
            }
        }
        self.counter_phrase_english.as_str()
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct WorkedExample {
    pub municipality: String,
    pub details: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GuideSections {
    pub national_framework: String,
    pub local_lookup_playbook: String,
    #[serde(default)]
    pub worked_examples: Vec<WorkedExample>,
    #[serde(default)]
    pub common_traps: Vec<String>,
    #[serde(default)]
    pub body_markdown: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Citation {
    pub url: String,
    pub title: String,
    #[serde(default)]
    pub authority_type: String,
    pub language: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct GuideSeed {
    pub slug: String,
    pub title: String,
    pub summary: String,
    #[serde(default = "default_category")]
    pub category: String,
    pub region: String,
    pub scope: GuideScope,
    pub topics: Vec<String>,
    #[serde(default)]
    pub japanese_terms: Vec<JapaneseTerm>,
    pub sections: GuideSections,
    pub citations: Vec<Citation>,
    pub last_verified_at: String,
}

fn default_category() -> String {
    "general".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct Guide {
    pub slug: String,
    pub title: String,
    pub summary: String,
    pub category: String,
    pub region: String,
    pub scope: GuideScope,
    pub topics: Vec<String>,
    pub japanese_terms: Vec<JapaneseTerm>,
    pub sections: GuideSections,
    pub citations: Vec<Citation>,
    pub last_verified_at: String,
    pub current_revision: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GuideRevisionItem {
    pub revision: i64,
    pub proposal_id: Option<String>,
    pub created_at: String,
    pub snapshot: Value,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Proposal {
    pub id: String,
    pub proposal_type: String,
    pub target_slug: String,
    pub base_revision: Option<i64>,
    pub title: String,
    pub rationale: String,
    pub guide: Value,
    pub citations: Vec<Citation>,
    pub status: String,
    pub author_user_id: String,
    pub reviewer_user_id: Option<String>,
    pub review_note: Option<String>,
    pub resulting_revision: Option<i64>,
    pub created_at: String,
    pub updated_at: String,
    pub reviewed_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct SuggestedUrl {
    pub url: String,
    pub is_authoritative_primary: bool,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InfoRequest {
    pub id: String,
    pub title: String,
    pub question: String,
    pub region: String,
    pub prefecture: Option<String>,
    pub municipality: Option<String>,
    pub topic: Option<String>,
    pub target_slug: Option<String>,
    pub suggested_urls: Vec<SuggestedUrl>,
    pub status: String,
    pub author_user_id: String,
    pub linked_proposal_id: Option<String>,
    pub maintainer_note: Option<String>,
    pub vote_count: i64,
    pub viewer_has_voted: bool,
    pub created_at: String,
    pub updated_at: String,
    pub fulfilled_at: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CryptoEnvelope {
    pub alg: String,
    pub kdf: String,
    pub kdf_salt: String,
    pub kdf_params: Value,
    pub iv: String,
    pub auth_tag: String,
    pub aad: Option<String>,
    pub key_version: i64,
    pub ciphertext: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultItem {
    pub id: String,
    pub item_kind: String,
    pub crypto_envelope: CryptoEnvelope,
    pub ciphertext_bytes: i64,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct EncryptedMeta {
    pub iv: String,
    pub auth_tag: String,
    pub ciphertext_b64: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultDocumentEnvelope {
    pub alg: String,
    pub kdf: String,
    pub kdf_salt: String,
    pub kdf_params: Value,
    pub iv: String,
    pub auth_tag: String,
    pub aad: Option<String>,
    pub key_version: i64,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct VaultDocument {
    pub id: String,
    pub doc_kind: String,
    pub crypto_envelope: VaultDocumentEnvelope,
    pub encrypted_meta: EncryptedMeta,
    pub blob_sha256: String,
    pub blob_size_bytes: i64,
    pub created_at: String,
    pub updated_at: String,
}
