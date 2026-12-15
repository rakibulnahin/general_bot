// ============================================================================
// FILE SUMMARY: User feedback (`👍` / `👎`) repository updating smoothed Bayesian
// retrieval weights in `source_scores` (§6.6 of architecture.md).
// CONNECTIONS:
//   - Called by: src-tauri/src/commands/feedback.rs and
//     crates/lane-local/src/hybrid_ranker.rs.
//   - Connects to: app.db tables `message_feedback`, `message_sources`, and `source_scores`.
// ============================================================================

use crate::{StorageError, StoragePools};
use chrono::Utc;
use rusqlite::{params, OptionalExtension};
use std::collections::HashMap;
use uuid::Uuid;

pub fn compute_bayesian_weight(upvotes: i64, downvotes: i64) -> f64 {
    // compute_bayesian_weight() applies clamp(1.0 + 0.4 * (up - down) / (up + down + 3), 0.4, 1.8)
    // Called from: submit_message_feedback() in feedback_repo.rs
    // Connects to: source_scores.weight column read by crates/lane-local/src/hybrid_ranker.rs
    let diff = (upvotes - downvotes) as f64;
    let denom = (upvotes + downvotes + 3) as f64;
    (1.0 + 0.4 * (diff / denom)).clamp(0.4, 1.8)
}

pub fn submit_message_feedback(
    pools: &StoragePools,
    chat_id: &str,
    message_id: &str,
    rating: i32,
    reason_tag: Option<&str>,
    comment: Option<&str>,
) -> Result<(), StorageError> {
    // submit_message_feedback() records message rating and updates source_scores for every cited source
    // Called from: src-tauri/src/commands/feedback.rs
    // Connects to: app.db tables `message_feedback`, `message_sources`, and `source_scores`
    let normalized_rating = if rating >= 0 { 1 } else { -1 };
    let mut conn = pools.app.get()?;
    let tx = conn.transaction()?;
    let now = Utc::now().timestamp();

    tx.execute(
        "INSERT INTO message_feedback (id, chat_id, message_id, rating, reason_tag, comment, created_at)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7)
         ON CONFLICT(message_id) DO UPDATE SET
            rating = excluded.rating,
            reason_tag = excluded.reason_tag,
            comment = excluded.comment,
            created_at = excluded.created_at",
        params![
            Uuid::new_v4().to_string(),
            chat_id,
            message_id,
            normalized_rating,
            reason_tag,
            comment,
            now
        ],
    )?;

    let cited_sources: Vec<(String, Option<String>, String)> = {
        let mut stmt = tx.prepare(
            "SELECT source_type, path_key, location FROM message_sources WHERE message_id = ?1",
        )?;
        let rows = stmt.query_map(params![message_id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?;
        rows.collect::<Result<Vec<_>, _>>()?
    };

    for (src_type, path_key, location) in cited_sources {
        let key = if src_type == "local_file" {
            path_key.unwrap_or(location)
        } else {
            extract_domain_key(&location)
        };

        let existing: Option<(i64, i64)> = tx
            .query_row(
                "SELECT upvotes, downvotes FROM source_scores WHERE source_key = ?1",
                params![key],
                |r| Ok((r.get(0)?, r.get(1)?)),
            )
            .optional()?;

        let (mut up, mut down) = existing.unwrap_or((0, 0));
        if normalized_rating > 0 {
            up += 1;
        } else {
            down += 1;
        }
        let weight = compute_bayesian_weight(up, down);

        tx.execute(
            "INSERT INTO source_scores (source_key, source_type, upvotes, downvotes, weight, updated_at)
             VALUES (?1, ?2, ?3, ?4, ?5, ?6)
             ON CONFLICT(source_key) DO UPDATE SET
                upvotes = excluded.upvotes,
                downvotes = excluded.downvotes,
                weight = excluded.weight,
                updated_at = excluded.updated_at",
            params![key, src_type, up, down, weight, now],
        )?;
    }

    tx.commit()?;
    Ok(())
}

fn extract_domain_key(url_or_loc: &str) -> String {
    // extract_domain_key() normalizes an https:// URL down to its lowercase hostname for source_scores
    // Called from: submit_message_feedback() in feedback_repo.rs
    // Connects to: source_scores.source_key in app.db
    url_or_loc
        .split("://")
        .nth(1)
        .unwrap_or(url_or_loc)
        .split('/')
        .next()
        .unwrap_or(url_or_loc)
        .to_lowercase()
}

pub fn load_source_weights(
    pools: &StoragePools,
    keys: &[String],
) -> Result<HashMap<String, f64>, StorageError> {
    // load_source_weights() looks up adaptive feedback weights for candidate path_keys during hybrid RRF ranking
    // Called from: crates/lane-local/src/hybrid_ranker.rs
    // Connects to: app.db table `source_scores`
    let mut out = HashMap::new();
    if keys.is_empty() {
        return Ok(out);
    }
    let conn = pools.app.get()?;
    let mut stmt = conn.prepare("SELECT weight FROM source_scores WHERE source_key = ?1")?;
    for k in keys {
        if let Some(w) = stmt.query_row(params![k], |r| r.get::<_, f64>(0)).optional()? {
            out.insert(k.clone(), w);
        }
    }
    Ok(out)
}
