use rusqlite::{params, Connection};
use serde_json::json;
use std::fs;
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, RwLock};

use crate::citations::validate_citations_slice;
use crate::crypto::{now_iso8601, uuid_v4};
use crate::error::{ApiError, ApiResult};
use crate::models::{Guide, GuideSeed};

pub const SCHEMA_SQL: &str = include_str!("schema.sql");

pub struct Db {
    conn: Mutex<Connection>,
    guides_cache: RwLock<Option<Arc<Vec<Guide>>>>,
}

impl Db {
    pub fn open(path: &Path) -> ApiResult<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                fs::create_dir_all(parent)
                    .map_err(|_| ApiError::internal("Failed to create data directory"))?;
            }
        }
        let conn = Connection::open(path)?;
        configure_connection(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            guides_cache: RwLock::new(None),
        })
    }

    pub fn open_in_memory() -> ApiResult<Self> {
        let conn = Connection::open_in_memory()?;
        configure_connection(&conn)?;
        Ok(Self {
            conn: Mutex::new(conn),
            guides_cache: RwLock::new(None),
        })
    }

    pub fn lock(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn cached_guides(&self) -> Option<Arc<Vec<Guide>>> {
        self.guides_cache
            .read()
            .unwrap_or_else(|e| e.into_inner())
            .clone()
    }

    pub fn set_cached_guides(&self, guides: Arc<Vec<Guide>>) {
        let mut guard = self.guides_cache.write().unwrap_or_else(|e| e.into_inner());
        *guard = Some(guides);
    }

    pub fn invalidate_guides_cache(&self) {
        let mut guard = self.guides_cache.write().unwrap_or_else(|e| e.into_inner());
        *guard = None;
    }

    pub fn migrate(&self) -> ApiResult<()> {
        let conn = self.lock();
        conn.execute_batch(SCHEMA_SQL)?;
        // Migrate any legacy community-guest sentinel in-place (preserving FK references).
        let now = now_iso8601();
        conn.execute(
            "UPDATE users
             SET email = 'community-guest@japanhandbook.local',
                 password_hash = '!disabled-non-login!',
                 role = 'member',
                 updated_at = ?1
             WHERE lower(email) = 'community-guest@japanpass.local'
               AND NOT EXISTS (
                   SELECT 1 FROM users WHERE lower(email) = 'community-guest@japanhandbook.local'
               )",
            params![now],
        )?;
        // Pre-seed the disabled community guest sentinel so nobody can race-register it.
        conn.execute(
            "INSERT OR IGNORE INTO users (id, email, display_name, password_hash, role, created_at, updated_at)
             VALUES (?1, 'community-guest@japanhandbook.local', 'Community Visitor', '!disabled-non-login!', 'member', ?2, ?3)",
            params![uuid_v4(), now, now],
        )?;
        conn.execute(
            "UPDATE users SET password_hash = '!disabled-non-login!', role = 'member', updated_at = ?1
             WHERE lower(email) IN ('community-guest@japanhandbook.local', 'community-guest@japanpass.local')",
            params![now],
        )?;
        conn.execute(
            "DELETE FROM sessions WHERE user_id IN (SELECT id FROM users WHERE lower(email) IN ('community-guest@japanhandbook.local', 'community-guest@japanpass.local'))",
            [],
        )?;
        conn.execute(
            "DELETE FROM api_keys WHERE user_id IN (SELECT id FROM users WHERE lower(email) IN ('community-guest@japanhandbook.local', 'community-guest@japanpass.local'))",
            [],
        )?;
        let mut has_prop_req_id = false;
        {
            let mut stmt = conn.prepare("PRAGMA table_info(change_proposals)")?;
            let rows = stmt.query_map([], |r| r.get::<_, String>(1))?;
            for col in rows {
                if col? == "request_id" {
                    has_prop_req_id = true;
                }
            }
        }
        if !has_prop_req_id {
            conn.execute(
                "ALTER TABLE change_proposals ADD COLUMN request_id TEXT",
                [],
            )?;
        }
        Ok(())
    }

    /// Incrementally seeds any guide in `seeds` whose slug is not yet present in `guides`,
    /// and refreshes unmodified bundled seed rows (`current_revision = 1` with `proposal_id IS NULL`)
    /// when seed metadata or content changes. Never overwrites community-created or merged guides.
    pub fn seed_guides(&self, seeds: &[GuideSeed]) -> ApiResult<usize> {
        let mut conn = self.lock();
        let tx = conn.transaction_with_behavior(rusqlite::TransactionBehavior::Immediate)?;
        let now = now_iso8601();
        let mut inserted = 0usize;

        struct ExistingSeedRow {
            revision: i64,
            has_community_rev1: bool,
            title: String,
            summary: String,
            category: String,
            region: String,
            scope_json: String,
            topics_json: String,
            japanese_terms_json: String,
            sections_json: String,
            citations_json: String,
            last_verified_at: String,
        }

        for seed in seeds {
            let existing: Option<ExistingSeedRow> = tx
                .query_row(
                    "SELECT g.current_revision,
                            EXISTS(
                                SELECT 1 FROM guide_revisions gr
                                WHERE gr.guide_slug = g.slug
                                  AND gr.revision = 1
                                  AND gr.proposal_id IS NOT NULL
                            ),
                            g.title, g.summary, g.category, g.region,
                            g.scope_json, g.topics_json, g.japanese_terms_json,
                            g.sections_json, g.citations_json, g.last_verified_at
                     FROM guides g WHERE g.slug = ?1",
                    params![seed.slug],
                    |row| {
                        Ok(ExistingSeedRow {
                            revision: row.get(0)?,
                            has_community_rev1: row.get::<_, i64>(1)? != 0,
                            title: row.get(2)?,
                            summary: row.get(3)?,
                            category: row.get(4)?,
                            region: row.get(5)?,
                            scope_json: row.get(6)?,
                            topics_json: row.get(7)?,
                            japanese_terms_json: row.get(8)?,
                            sections_json: row.get(9)?,
                            citations_json: row.get(10)?,
                            last_verified_at: row.get(11)?,
                        })
                    },
                )
                .ok();

            let normalized_citations = validate_citations_slice(&seed.citations)?;
            let scope_json = serde_json::to_string(&seed.scope)
                .map_err(|_| ApiError::internal("Failed to serialize scope"))?;
            let topics_json = serde_json::to_string(&seed.topics)
                .map_err(|_| ApiError::internal("Failed to serialize topics"))?;
            let terms_json = serde_json::to_string(&seed.japanese_terms)
                .map_err(|_| ApiError::internal("Failed to serialize japanese_terms"))?;
            let sections_json = serde_json::to_string(&seed.sections)
                .map_err(|_| ApiError::internal("Failed to serialize sections"))?;
            let citations_json = serde_json::to_string(&normalized_citations)
                .map_err(|_| ApiError::internal("Failed to serialize citations"))?;

            let snapshot = json!({
                "slug": seed.slug,
                "title": seed.title,
                "summary": seed.summary,
                "category": seed.category,
                "region": seed.region,
                "scope": seed.scope,
                "topics": seed.topics,
                "japanese_terms": seed.japanese_terms,
                "sections": seed.sections,
                "citations": normalized_citations,
                "last_verified_at": seed.last_verified_at,
                "revision": 1,
            });

            if let Some(old) = existing {
                // Refresh unmodified bundled seed rows (revision 1, proposal_id IS NULL) whenever
                // bundled metadata or content improves, while never overwriting community-created
                // guides or merged community PR revisions (rev > 1).
                let seed_changed = old.title != seed.title
                    || old.summary != seed.summary
                    || old.category != seed.category
                    || old.region != seed.region
                    || old.scope_json != scope_json
                    || old.topics_json != topics_json
                    || old.japanese_terms_json != terms_json
                    || old.sections_json != sections_json
                    || old.citations_json != citations_json
                    || old.last_verified_at != seed.last_verified_at;
                if old.revision == 1 && !old.has_community_rev1 && seed_changed {
                    tx.execute(
                        "UPDATE guides
                         SET title = ?2, summary = ?3, category = ?4, region = ?5,
                             scope_json = ?6, topics_json = ?7, japanese_terms_json = ?8,
                             sections_json = ?9, citations_json = ?10,
                             last_verified_at = ?11, updated_at = ?12
                         WHERE slug = ?1 AND current_revision = 1
                           AND NOT EXISTS (
                               SELECT 1 FROM guide_revisions
                               WHERE guide_slug = ?1 AND revision = 1 AND proposal_id IS NOT NULL
                           )",
                        params![
                            seed.slug,
                            seed.title,
                            seed.summary,
                            seed.category,
                            seed.region,
                            scope_json,
                            topics_json,
                            terms_json,
                            sections_json,
                            citations_json,
                            seed.last_verified_at,
                            now
                        ],
                    )?;
                    tx.execute(
                        "UPDATE guide_revisions
                         SET snapshot_json = ?2
                         WHERE guide_slug = ?1 AND revision = 1 AND proposal_id IS NULL",
                        params![seed.slug, snapshot.to_string()],
                    )?;
                }
                continue;
            }

            tx.execute(
                "INSERT INTO guides (
                    slug, title, summary, category, region, scope_json, topics_json,
                    japanese_terms_json, sections_json, citations_json,
                    last_verified_at, current_revision, created_at, updated_at
                 ) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 1, ?12, ?13)",
                params![
                    seed.slug,
                    seed.title,
                    seed.summary,
                    seed.category,
                    seed.region,
                    scope_json,
                    topics_json,
                    terms_json,
                    sections_json,
                    citations_json,
                    seed.last_verified_at,
                    now,
                    now
                ],
            )?;

            tx.execute(
                "INSERT INTO guide_revisions (
                    id, guide_slug, revision, proposal_id, snapshot_json, merged_by_user_id, created_at
                 ) VALUES (?1, ?2, 1, NULL, ?3, NULL, ?4)",
                params![uuid_v4(), seed.slug, snapshot.to_string(), now],
            )?;

            inserted += 1;
        }

        tx.commit()?;
        drop(conn);
        self.invalidate_guides_cache();
        Ok(inserted)
    }
}

fn configure_connection(conn: &Connection) -> ApiResult<()> {
    conn.execute_batch(
        "PRAGMA journal_mode = WAL;
         PRAGMA synchronous = NORMAL;
         PRAGMA foreign_keys = ON;
         PRAGMA busy_timeout = 5000;",
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn migrate_upgrades_legacy_guest_sentinel_in_place() {
        let db = Db::open_in_memory().unwrap();
        {
            let conn = db.lock();
            conn.execute_batch(SCHEMA_SQL).unwrap();
            conn.execute(
                "INSERT INTO users (id, email, display_name, password_hash, role, created_at, updated_at)
                 VALUES ('legacy-guest-id', 'community-guest@japanpass.local', 'Community Visitor', 'stale', 'maintainer', '2026-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                [],
            )
            .unwrap();
            conn.execute(
                "INSERT INTO sessions (id, user_id, token_hash, expires_at, created_at)
                 VALUES ('s1', 'legacy-guest-id', 'hash1', '2099-01-01T00:00:00Z', '2026-01-01T00:00:00Z')",
                [],
            )
            .unwrap();
        }
        db.migrate().unwrap();

        let conn = db.lock();
        let (id, email, pw, role): (String, String, String, String) = conn
            .query_row(
                "SELECT id, email, password_hash, role FROM users WHERE id = 'legacy-guest-id'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(id, "legacy-guest-id");
        assert_eq!(email, "community-guest@japanhandbook.local");
        assert_eq!(pw, "!disabled-non-login!");
        assert_eq!(role, "member");
        let sess_count: i64 = conn
            .query_row(
                "SELECT COUNT(*) FROM sessions WHERE user_id = 'legacy-guest-id'",
                [],
                |r| r.get(0),
            )
            .unwrap();
        assert_eq!(sess_count, 0);
    }
}
