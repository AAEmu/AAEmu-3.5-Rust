-- AAEmu: replay-safe
-- TodayAssignment per-character state: permanent category unlock, current quest and daily counters.

CREATE TABLE IF NOT EXISTS `character_today_assignments` (
  `character_id` int unsigned NOT NULL,
  `step_id` int unsigned NOT NULL,
  `unlocked` tinyint(1) NOT NULL DEFAULT '0',
  `active_group_id` int unsigned NOT NULL DEFAULT '0',
  `active_quest_id` int unsigned NOT NULL DEFAULT '0',
  `status` tinyint unsigned NOT NULL DEFAULT '0',
  `completed_today` int NOT NULL DEFAULT '0',
  `day_key` date DEFAULT NULL,
  PRIMARY KEY (`character_id`,`step_id`) USING BTREE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COMMENT='TodayAssignment per-character state';

CREATE TABLE IF NOT EXISTS `character_today_goal_rewards` (
  `character_id` int unsigned NOT NULL,
  `goal_item_id` int unsigned NOT NULL,
  `claimed_at` datetime NOT NULL DEFAULT CURRENT_TIMESTAMP,
  PRIMARY KEY (`character_id`,`goal_item_id`) USING BTREE
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COMMENT='Claimed TodayAssignment goal chests';
