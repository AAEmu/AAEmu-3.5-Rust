-- AAEmu: replay-safe
-- Learned crafts persisted by the Rust server (`Character.learned_crafts`): crafts taught by
-- recipe items or `TrainCraftEffect`, loaded on login and saved with the character.
-- `learned_at` is refreshed on every save of a newly learned craft (UTC).

CREATE TABLE IF NOT EXISTS `character_crafts` (
  `character_id` int unsigned NOT NULL COMMENT 'Character who learned the craft',
  `craft_id`    int unsigned NOT NULL COMMENT 'Craft template id (`crafts.id`)',
  `learned_at`  datetime NOT NULL DEFAULT CURRENT_TIMESTAMP COMMENT 'When the craft was last recorded as learned',
  PRIMARY KEY (`character_id`, `craft_id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COMMENT='Craft recipes learned by each character';
