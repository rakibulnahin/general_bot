// ============================================================================
// FILE SUMMARY: Per-Chat Context Token Budget Packer & Split Public/Local
// Post-Turn Memory Updater (§6.2.6, §6.8-A, §6.8-B).
// CONNECTIONS:
//   - Called by: src-tauri/src/orchestrator/engine.rs before and after each turn.
//   - Connects to: crates/storage/src/repo/chats_repo.rs and
//     crates/lane-local/src/loopback_llm.rs.
// ============================================================================

use crate::error::AppError;
use crate::state::AppState;
use lane_local::loopback_llm::LaneLMessage;
use privacy_types::{PublicContext, UserQuery};
use storage::repo::chats_repo::{
    get_chat_detail, insert_chat_memory, load_local_lane_memory_bundle,
    load_public_only_summary_and_turns, update_split_summaries,
};
use storage::LocalText;

const RECENT_WINDOW_MAX_CHARS: usize = 7_200; // ~1,800 tokens (§6.8-A)

pub fn build_public_context_for_turn(
    state: &AppState,
    chat_id: &str,
    user_query: UserQuery,
) -> Result<(bool, PublicContext), AppError> {
    // build_public_context_for_turn() packs ONLY untainted user/web history when chat.lane_taint == 'clean'
    // Called from: run_chat_turn() in backend/src-tauri/src/orchestrator/engine.rs
    // Connects to: storage::repo::chats_repo::load_public_only_summary_and_turns()
    let (is_clean, sum_pub, turns) = load_public_only_summary_and_turns(&state.pools, chat_id, 6)?;
    let ctx = PublicContext::new(user_query).with_public_history(is_clean, sum_pub, turns)?;
    Ok((is_clean, ctx))
}

pub fn pack_local_lane_context(
    state: &AppState,
    chat_id: &str,
    current_prompt: &str,
) -> Result<LocalText, AppError> {
    // pack_local_lane_context() packs rolling summaries, top facts, older FTS recall, and recent window within token budget
    // Called from: run_chat_turn() in backend/src-tauri/src/orchestrator/engine.rs
    // Connects to: storage::repo::chats_repo::{load_local_lane_memory_bundle,get_chat_detail}
    let (summaries, facts, recalled_older) =
        load_local_lane_memory_bundle(&state.pools, chat_id, current_prompt)?;
    let detail = get_chat_detail(&state.pools, chat_id)?;

    let mut block = String::with_capacity(9_000);
    let sum_str = summaries.expose_within_local_lane().trim();
    if !sum_str.is_empty() {
        block.push_str("=== Chat Summaries ===\n");
        block.push_str(&sum_str.chars().take(1_400).collect::<String>());
        block.push('\n');
    }

    if !facts.is_empty() {
        block.push_str("=== Remembered Chat Facts ===\n");
        for f in facts.iter().take(10) {
            block.push_str(&format!("- ({}) {}\n", f.origin, f.fact));
        }
    }

    if !recalled_older.is_empty() {
        block.push_str("=== Relevant Earlier Messages ===\n");
        for r in recalled_older.iter().take(3) {
            let excerpt: String = r.expose_within_local_lane().chars().take(450).collect();
            block.push_str(&format!("- {excerpt}\n"));
        }
    }

    let complete_msgs: Vec<_> = detail
        .messages
        .iter()
        .filter(|m| m.status == "complete" && !m.scrubbed)
        .rev()
        .take(8)
        .collect();

    if !complete_msgs.is_empty() {
        block.push_str("=== Recent Conversation ===\n");
        let mut recent_buf = String::new();
        for m in complete_msgs.into_iter().rev() {
            let line = format!("{}: {}\n", m.role, m.content);
            if recent_buf.len() + line.len() <= RECENT_WINDOW_MAX_CHARS {
                recent_buf.push_str(&line);
            }
        }
        block.push_str(&recent_buf);
    }

    Ok(LocalText::from_local_source(block))
}

pub fn spawn_post_turn_memory_maintenance(
    pools: storage::StoragePools,
    loopback: std::sync::Arc<lane_local::loopback_llm::LoopbackLlmClient>,
    local_ai_active: bool,
    chat_id: String,
    local_model: String,
    user_prompt: String,
    user_msg_id: String,
) {
    // spawn_post_turn_memory_maintenance() asynchronously updates split summaries & user-stated facts (§6.8-B)
    // Called from: run_chat_turn() in backend/src-tauri/src/orchestrator/engine.rs
    // Connects to: storage::repo::chats_repo::{insert_chat_memory,update_split_summaries}
    tokio::spawn(async move {
        extract_heuristic_user_fact(&pools, &chat_id, &user_prompt, &user_msg_id);
        if !local_ai_active {
            return;
        }

        let Ok(detail) = get_chat_detail(&pools, &chat_id) else {
            return;
        };
        if detail.messages.len() < 6 || local_model.trim().is_empty() {
            return;
        }
        if !loopback.probe_health().await {
            return;
        }

        let last_seq = detail.messages.last().map(|m| m.seq).unwrap_or(0);
        let pub_msgs: Vec<String> = detail
            .messages
            .iter()
            .filter(|m| {
                m.status == "complete"
                    && !m.scrubbed
                    && (m.origin_tag == "user_prompt" || m.origin_tag == "web_result")
            })
            .rev()
            .take(8)
            .map(|m| format!("{}: {}", m.role, m.content))
            .collect();

        if !pub_msgs.is_empty() {
            let prompt_pub = format!(
                "Summarize these public conversation turns in 2 concise sentences:\n{}",
                pub_msgs.join("\n")
            );
            if let Ok(res) = loopback
                .chat_completion(
                    &local_model,
                    &[LaneLMessage {
                        role: "user".to_string(),
                        content: LocalText::from_local_source(prompt_pub),
                    }],
                    &[],
                    |_| {},
                )
                .await
            {
                let _ = update_split_summaries(
                    &pools,
                    &chat_id,
                    Some((res.text.trim(), last_seq)),
                    None,
                );
            }
        }

        let all_msgs: Vec<String> = detail
            .messages
            .iter()
            .filter(|m| m.status == "complete" && !m.scrubbed)
            .rev()
            .take(8)
            .map(|m| format!("{}: {}", m.role, m.content))
            .collect();

        if !all_msgs.is_empty() {
            let prompt_loc = format!(
                "Summarize these local+web conversation turns in 3 concise sentences:\n{}",
                all_msgs.join("\n")
            );
            if let Ok(res) = loopback
                .chat_completion(
                    &local_model,
                    &[LaneLMessage {
                        role: "user".to_string(),
                        content: LocalText::from_local_source(prompt_loc),
                    }],
                    &[],
                    |_| {},
                )
                .await
            {
                let _ = update_split_summaries(
                    &pools,
                    &chat_id,
                    None,
                    Some((res.text.trim(), last_seq)),
                );
            }
        }
    });
}

fn extract_heuristic_user_fact(
    pools: &storage::StoragePools,
    chat_id: &str,
    user_prompt: &str,
    user_msg_id: &str,
) {
    // extract_heuristic_user_fact() captures explicit user statements ("my project is...", "remember that...")
    // Called from: spawn_post_turn_memory_maintenance() in backend/src-tauri/src/orchestrator/memory.rs
    // Connects to: storage::repo::chats_repo::insert_chat_memory() (origin = 'user')
    let lower = user_prompt.to_lowercase();
    let triggers = ["remember that ", "my project is ", "i prefer ", "i am working on "];
    if triggers.iter().any(|t| lower.contains(t)) && user_prompt.len() <= 240 {
        let _ = insert_chat_memory(
            pools,
            chat_id,
            user_prompt,
            "user",
            Some(user_msg_id),
            None,
        );
    }
}
