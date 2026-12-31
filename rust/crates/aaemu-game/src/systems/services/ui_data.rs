//! `Models/Game/Char/CharacterUiData` + `Models/Game/Quests/QuestTrackerUiData`:
//! r208022 UI option encoding (`#203`), malformed payload rejection (`#194`), and
//! serve-time quest tracker checkbox synthesis (`#35`).

use std::collections::{BTreeSet, HashMap};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use crate::server::GameServer;

/// `ui_data` slot under which the 1.2 client stores quest-log / tracker state.
pub const QUEST_TRACKER_UI_DATA_TYPE: u16 = 5;

/// Coalesced background persistence queue for `CSSaveUIDataPacket` (`#27`, port of
/// `UiDataSaveManager`): deduplicates rapid saves per `(owner, key)` and flushes bounded
/// batches every ~1 s without blocking the packet handler or slowing unit tests.
#[derive(Debug, Default)]
pub struct UiDataSaveQueue {
    pending: Arc<Mutex<HashMap<(u32, u16), String>>>,
    worker_started: AtomicBool,
}

impl UiDataSaveQueue {
    /// Queues `(owner, key, value)` for coalesced persistence (`#27`).
    pub fn enqueue(&self, server: &GameServer, owner: u32, key: u16, value: String) {
        let Some(srv) = server.self_arc() else {
            return;
        };
        let Ok(rt) = tokio::runtime::Handle::try_current() else {
            return;
        };
        {
            let mut map = self
                .pending
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if map.len() >= 4096 && !map.contains_key(&(owner, key)) {
                return;
            }
            map.insert((owner, key), value);
        }
        if !self.worker_started.swap(true, Ordering::AcqRel) {
            let pending = self.pending.clone();
            let weak = Arc::downgrade(&srv);
            rt.spawn(async move {
                let mut iv = tokio::time::interval(Duration::from_secs(1));
                iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
                loop {
                    iv.tick().await;
                    let Some(server) = weak.upgrade() else {
                        return;
                    };
                    let batch: Vec<((u32, u16), String)> = {
                        let mut map = pending
                            .lock()
                            .unwrap_or_else(std::sync::PoisonError::into_inner);
                        if map.is_empty() {
                            continue;
                        }
                        let keys: Vec<(u32, u16)> = map.keys().take(128).copied().collect();
                        keys.into_iter()
                            .filter_map(|k| map.remove(&k).map(|v| (k, v)))
                            .collect()
                    };
                    for ((owner, key), value) in batch {
                        if let Err(err) = sqlx::query(
                            "REPLACE INTO options (`key`, `value`, `owner`) VALUES (?, ?, ?)",
                        )
                        .bind(key)
                        .bind(&value)
                        .bind(owner)
                        .execute(&server.db)
                        .await
                        {
                            tracing::debug!(
                                owner,
                                key,
                                "UiDataSaveQueue failed to persist option: {err}"
                            );
                        }
                    }
                }
            });
        }
    }
}

/// Native r208022 `SaveToBuffer` client payload capacity (bytes).
pub const MAX_CLIENT_UI_DATA_BYTES: usize = 8191;

/// Sentinel placed in `CSSaveUIDataPacket::data` when wire decoding fails (`#194`),
/// so the handler logs and skips the malformed save without disconnecting the client.
/// Cannot collide with valid payloads because [`try_decode`] rejects any embedded NUL
/// and option-5 binary-header encoding uses `"\0"` followed by a byte `>= 0x80`.
pub const INVALID_PAYLOAD_MARKER: &str = "\0\0";

const SECTION_NAME: &str = "quest_context_state_values";
const LIST_NAME: &str = "checkBoxStates";
const LINE_BREAK: &str = "\r\n";

/// `Character.SendWorldOptions` (C# 3.5): UI bounds, chat tabs and UI state. The 3.5 client
/// requests GameOption and KeyBinding separately via `CSRequestUIDataPacket`.
pub const WORLD_ENTRY_UI_DATA_TYPES: [u16; 3] = [3, 4, 5];

/// C# 3.5 `CSSaveUIDataPacket.Read`: UTF-8 bytes with trailing NULs stripped
/// (`Encoding.UTF8.GetString(bytes).TrimEnd('\0')`).
pub fn try_decode(key: u16, bytes: &[u8]) -> Option<String> {
    let bytes = {
        let mut end = bytes.len();
        while end > 0 && bytes[end - 1] == 0 {
            end -= 1;
        }
        &bytes[..end]
    };
    if bytes.contains(&0) {
        return None;
    }
    if key == QUEST_TRACKER_UI_DATA_TYPE
        && bytes.len() >= 5
        && bytes[0] == b'"'
        && bytes[1] >= 0x80
        && &bytes[2..5] == b"\"\r\n"
    {
        let tail = std::str::from_utf8(&bytes[2..]).ok()?;
        let mut out = String::with_capacity(tail.len() + 3);
        out.push('\0');
        out.push(char::from(bytes[1]));
        out.push_str(tail);
        return Some(out);
    }
    std::str::from_utf8(bytes).ok().map(str::to_owned)
}

/// Converts a stored UI data value back to the exact wire bytes expected by the
/// r208022 client (`#203`).
pub fn to_client_bytes(key: u16, value: &str) -> Vec<u8> {
    if key == QUEST_TRACKER_UI_DATA_TYPE {
        let mut chars = value.chars();
        if chars.next() == Some('\0') {
            if let Some(marker) = chars.next() {
                if ('\u{0080}'..='\u{00ff}').contains(&marker) {
                    let rest = chars.as_str();
                    if rest.starts_with("\"\r\n") {
                        let mut bytes = Vec::with_capacity(2 + rest.len());
                        bytes.push(b'"');
                        bytes.push(marker as u8);
                        bytes.extend_from_slice(rest.as_bytes());
                        return bytes;
                    }
                }
            }
        }
    }
    value.as_bytes().to_vec()
}

/// Synthesizes `<quest_id> true` entries in `quest_context_state_values -> checkBoxStates`
/// for any active quest missing an explicit entry (`#35`). Existing entries (`true` or
/// `false`) are left untouched; unknown document shapes are returned unchanged.
pub fn ensure_active_quests_checked(ui_data: &str, active_quest_ids: &[u32]) -> String {
    if ui_data.is_empty() || active_quest_ids.is_empty() {
        return ui_data.to_string();
    }
    let mut missing: BTreeSet<u32> = active_quest_ids.iter().copied().collect();
    if missing.is_empty() {
        return ui_data.to_string();
    }
    let mut lines: Vec<String> = ui_data.split(LINE_BREAK).map(str::to_owned).collect();
    let Some(section_index) = lines.iter().position(|l| l.trim() == SECTION_NAME) else {
        return ui_data.to_string();
    };
    let section_indent = indent_of(&lines[section_index]);
    let section_end = find_section_end(&lines, section_index, section_indent);

    for i in (section_index + 1)..section_end {
        let trimmed = lines[i].trim();
        if trimmed == LIST_NAME {
            return insert_into_indented_list(ui_data, &mut lines, i, section_end, &mut missing);
        }
        if trimmed.starts_with("checkBoxStates (") || trimmed.starts_with("checkBoxStates(") {
            return if trimmed.ends_with(')') {
                insert_into_inline_list(ui_data, &mut lines, i, &mut missing)
            } else {
                ui_data.to_string()
            };
        }
    }

    append_new_inline_list(
        &mut lines,
        section_index,
        section_end,
        section_indent,
        &missing,
    )
}

/// Applies serve-time quest tracker synthesis for option 5 (`#35`) while enforcing
/// the r208022 client's 8191-byte payload cap (`#203`).
pub fn prepare_response_ui_data(key: u16, stored: String, active_quest_ids: &[u32]) -> String {
    if key != QUEST_TRACKER_UI_DATA_TYPE || active_quest_ids.is_empty() {
        return stored;
    }
    let updated = ensure_active_quests_checked(&stored, active_quest_ids);
    if to_client_bytes(key, &updated).len() <= MAX_CLIENT_UI_DATA_BYTES {
        updated
    } else {
        stored
    }
}

fn indent_of(line: &str) -> usize {
    line.bytes()
        .take_while(|&b| b == b' ' || b == b'\t')
        .count()
}

fn find_section_end(lines: &[String], section_index: usize, section_indent: usize) -> usize {
    for (i, line) in lines.iter().enumerate().skip(section_index + 1) {
        if line.trim().is_empty() || indent_of(line) <= section_indent {
            return i;
        }
    }
    lines.len()
}

fn try_consume_entry(entry: &str, missing: &mut BTreeSet<u32>) -> bool {
    let mut parts = entry.split_whitespace();
    let Some(first) = parts.next() else {
        return false;
    };
    if parts.next().is_none() {
        return false;
    }
    let Ok(id) = first.parse::<u32>() else {
        return false;
    };
    missing.remove(&id);
    true
}

fn insert_into_indented_list(
    original: &str,
    lines: &mut Vec<String>,
    list_index: usize,
    section_end: usize,
    missing: &mut BTreeSet<u32>,
) -> String {
    let list_indent = indent_of(&lines[list_index]);
    let mut last_entry_index = list_index;
    let mut entry_leading: Option<String> = None;

    for (i, line) in lines
        .iter()
        .enumerate()
        .take(section_end)
        .skip(list_index + 1)
    {
        if line.trim().is_empty() || indent_of(line) <= list_indent {
            break;
        }
        last_entry_index = i;
        if entry_leading.is_none() {
            entry_leading = Some(line[..indent_of(line)].to_string());
        }
        try_consume_entry(line.trim(), missing);
    }

    if missing.is_empty() {
        return original.to_string();
    }

    let leading =
        entry_leading.unwrap_or_else(|| format!("{}    ", &lines[list_index][..list_indent]));
    let additions: Vec<String> = missing
        .iter()
        .map(|id| format!("{leading}{id} true"))
        .collect();
    let insert_at = last_entry_index + 1;
    lines.splice(insert_at..insert_at, additions);
    lines.join(LINE_BREAK)
}

fn insert_into_inline_list(
    original: &str,
    lines: &mut [String],
    list_index: usize,
    missing: &mut BTreeSet<u32>,
) -> String {
    let line = &lines[list_index];
    let (Some(open), Some(close)) = (line.find('('), line.rfind(')')) else {
        return original.to_string();
    };
    if close < open {
        return original.to_string();
    }
    let mut entries: Vec<String> = line[(open + 1)..close]
        .split(',')
        .map(str::trim)
        .filter(|e| !e.is_empty())
        .map(str::to_owned)
        .collect();
    for entry in &entries {
        try_consume_entry(entry, missing);
    }
    if missing.is_empty() {
        return original.to_string();
    }
    for id in missing.iter() {
        entries.push(format!("{id} true"));
    }
    lines[list_index] = format!(
        "{} {} {}",
        &line[..=open],
        entries.join(", "),
        &line[close..]
    );
    lines.join(LINE_BREAK)
}

fn append_new_inline_list(
    lines: &mut Vec<String>,
    section_index: usize,
    section_end: usize,
    section_indent: usize,
    missing: &BTreeSet<u32>,
) -> String {
    let leading = if section_index + 1 < section_end {
        let first_child = &lines[section_index + 1];
        first_child[..indent_of(first_child)].to_string()
    } else {
        " ".repeat(section_indent + 4)
    };
    let entries: Vec<String> = missing.iter().map(|id| format!("{id} true")).collect();
    lines.insert(
        section_end,
        format!("{leading}{LIST_NAME} ( {} )", entries.join(", ")),
    );
    lines.join(LINE_BREAK)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn option_five_binary_header_round_trips() {
        let raw = b"\"\xc4\"\r\nquest_context_state_values\r\n";
        let decoded = try_decode(QUEST_TRACKER_UI_DATA_TYPE, raw).expect("valid option 5");
        assert!(decoded.starts_with("\0\u{00c4}\"\r\n"));
        assert_eq!(to_client_bytes(QUEST_TRACKER_UI_DATA_TYPE, &decoded), raw);
        // Same bytes under another slot must fail strict UTF-8 decoding.
        assert!(try_decode(1, raw).is_none());
        // Embedded NULs are always rejected.
        assert!(try_decode(QUEST_TRACKER_UI_DATA_TYPE, b"abc\0def").is_none());
    }

    #[test]
    fn real_35_ui_data_with_trailing_nul_round_trips() {
        // 3.5 client UI blobs are UTF-8 text padded with trailing NULs (C# 3.5 TrimEnd).
        let payload = "<data>quest_notifier_list ( 330 )</data>";
        let mut wire = payload.as_bytes().to_vec();
        wire.extend_from_slice(&[0, 0]);
        let decoded = try_decode(5, &wire).expect("trailing NULs are stripped");
        assert_eq!(decoded, payload);
        assert_eq!(to_client_bytes(5, &decoded), payload.as_bytes());
        // Non-ASCII UTF-8 text: keybindings/options may contain localized names.
        let utf8 = "настройки=значение";
        assert_eq!(try_decode(1, utf8.as_bytes()).as_deref(), Some(utf8));
        assert_eq!(try_decode(2, &[0, 0]), Some(String::new()));
    }

    #[test]
    fn quest_tracker_synthesizes_missing_active_quests_without_overwriting_unchecks() {
        let indented = "quest_context_state_values\r\n    checkBoxStates\r\n        10 false\r\n        20 true\r\nother_section\r\n";
        let updated = ensure_active_quests_checked(indented, &[10, 20, 30, 5]);
        assert!(updated.contains("        10 false\r\n"));
        assert!(updated.contains("        5 true\r\n        30 true\r\n"));

        let inline = "quest_context_state_values\r\n    checkBoxStates ( 10 false )\r\n";
        let updated_inline = ensure_active_quests_checked(inline, &[10, 42]);
        assert_eq!(
            updated_inline,
            "quest_context_state_values\r\n    checkBoxStates ( 10 false, 42 true )\r\n"
        );

        let missing_list = "quest_context_state_values\r\n    collapsed true\r\n";
        let appended = ensure_active_quests_checked(missing_list, &[7]);
        assert_eq!(
            appended,
            "quest_context_state_values\r\n    collapsed true\r\n    checkBoxStates ( 7 true )\r\n"
        );
    }
}
