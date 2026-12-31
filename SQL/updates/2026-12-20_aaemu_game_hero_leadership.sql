-- AAEmu: replay-safe
-- Per-character Hero leadership/reputation state (runtime fields on Character).

CREATE TABLE IF NOT EXISTS `hero_leadership` (
  `character_id` int unsigned NOT NULL,
  `leadership_point` int NOT NULL DEFAULT '0',
  `last_season_leadership` int NOT NULL DEFAULT '0',
  `reputation` int NOT NULL DEFAULT '0',
  `daily_leadership_point` int unsigned NOT NULL DEFAULT '0',
  `last_daily_leadership_point_time` datetime DEFAULT NULL,
  normalized_at datetime NOT NULL DEFAULT CURRENT_TIMESTAMP,
  PRIMARY KEY (`character_id`) USING BTREE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COMMENT='Hero leadership and reputation per character';
