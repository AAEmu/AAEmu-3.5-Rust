//! `ChatCommandGameData` / `Models/Game/Chat/ChatCommandDefinition`: authored `chat_commands`
//! rows from `compact.sqlite3`, keyed by `chat_type_id` (e.g. BigMegaphone 15 with item
//! `9002102`, SmallMegaphone 16).

use std::collections::HashMap;

use rusqlite::Connection;

use super::sqlite::for_each_row;

/// One `chat_commands` row.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ChatCommandDefinition {
    pub id: u32,
    pub chat_type_id: i16,
    pub enable: bool,
    pub menu_order: i32,
    pub notify_chat_delay: i32,
    pub spend_item_count: i32,
    pub spend_item_id: u32,
}

/// `ChatCommandGameData._byChatType`.
#[derive(Debug, Default)]
pub struct ChatCommands {
    by_type: HashMap<i16, ChatCommandDefinition>,
}

impl ChatCommands {
    /// `ChatCommandGameData.GetByChatType`.
    pub fn by_chat_type(&self, chat_type_id: i16) -> Option<&ChatCommandDefinition> {
        self.by_type.get(&chat_type_id)
    }

    /// Inserts/replaces a definition (tests and overrides).
    pub fn insert(&mut self, def: ChatCommandDefinition) {
        self.by_type.insert(def.chat_type_id, def);
    }

    /// Loads all `chat_commands` rows. A database without the table yields an empty table.
    pub fn load(conn: &Connection) -> rusqlite::Result<Self> {
        let present: i32 = conn.query_row(
            "SELECT COUNT(*) FROM sqlite_master WHERE type='table' AND name='chat_commands'",
            [],
            |r| r.get(0),
        )?;
        let mut out = Self::default();
        if present == 0 {
            return Ok(out);
        }
        for_each_row(conn, "SELECT * FROM chat_commands", [], |r| {
            let def = ChatCommandDefinition {
                id: r.u32_or("id", 0)?,
                chat_type_id: r.i32_or("chat_type_id", 0)? as i16,
                enable: r.bool_str_or("enable", true)?,
                menu_order: r.i32_or("menu_order", 0)?,
                notify_chat_delay: r.i32_or("notify_chat_delay", 0)?,
                spend_item_count: r.i32_or("spend_item_count", 0)?,
                spend_item_id: r.u32_or("spend_item_id", 0)?,
            };
            out.insert(def);
            Ok(())
        })?;
        Ok(out)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn loads_chat_commands_and_tolerates_a_missing_table() {
        let conn = Connection::open_in_memory().unwrap();
        assert!(ChatCommands::load(&conn)
            .unwrap()
            .by_chat_type(15)
            .is_none());
        conn.execute_batch(
            "CREATE TABLE chat_commands (id INTEGER, chat_type_id INTEGER, enable INTEGER, \
             menu_order INTEGER, notify_chat_delay INTEGER, spend_item_count INTEGER, \
             spend_item_id INTEGER); \
             INSERT INTO chat_commands VALUES (1, 15, 1, 7, 0, 1, 9002102); \
             INSERT INTO chat_commands VALUES (2, 16, 0, 8, 0, 0, 0);",
        )
        .unwrap();
        let data = ChatCommands::load(&conn).unwrap();
        assert_eq!(
            data.by_chat_type(15),
            Some(&ChatCommandDefinition {
                id: 1,
                chat_type_id: 15,
                enable: true,
                menu_order: 7,
                notify_chat_delay: 0,
                spend_item_count: 1,
                spend_item_id: 9002102,
            })
        );
        assert!(!data.by_chat_type(16).unwrap().enable);
        assert!(data.by_chat_type(0).is_none());
    }
}
