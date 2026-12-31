-- AAEmu: replay-safe
-- Family and guild progression state for the data-driven 3.5 systems.

CREATE TABLE IF NOT EXISTS `families` (
  `id` int NOT NULL,
  `name` varchar(32) NOT NULL DEFAULT '',
  `level` tinyint unsigned NOT NULL DEFAULT '1',
  `exp` int NOT NULL DEFAULT '0',
  `inc_member_count` tinyint unsigned NOT NULL DEFAULT '0',
  PRIMARY KEY (`id`) USING BTREE
) ENGINE=InnoDB DEFAULT CHARSET=utf8 COMMENT='Family progression';

-- MySQL 8.0 has no ADD COLUMN IF NOT EXISTS, so guard every column separately.
SET @family_expedition_level = IF(
  EXISTS (SELECT 1 FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'expeditions' AND COLUMN_NAME = 'level'),
  'DO 0',
  'ALTER TABLE `expeditions` ADD COLUMN `level` tinyint unsigned NOT NULL DEFAULT 1'
);
PREPARE family_expedition_level_update FROM @family_expedition_level;
EXECUTE family_expedition_level_update;
DEALLOCATE PREPARE family_expedition_level_update;

SET @family_expedition_total_exp = IF(
  EXISTS (SELECT 1 FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'expeditions' AND COLUMN_NAME = 'total_exp'),
  'DO 0',
  'ALTER TABLE `expeditions` ADD COLUMN `total_exp` int NOT NULL DEFAULT 0'
);
PREPARE family_expedition_total_exp_update FROM @family_expedition_total_exp;
EXECUTE family_expedition_total_exp_update;
DEALLOCATE PREPARE family_expedition_total_exp_update;

SET @family_expedition_daily_exp = IF(
  EXISTS (SELECT 1 FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'expeditions' AND COLUMN_NAME = 'daily_exp'),
  'DO 0',
  'ALTER TABLE `expeditions` ADD COLUMN `daily_exp` int NOT NULL DEFAULT 0'
);
PREPARE family_expedition_daily_exp_update FROM @family_expedition_daily_exp;
EXECUTE family_expedition_daily_exp_update;
DEALLOCATE PREPARE family_expedition_daily_exp_update;

SET @family_expedition_daily_exp_date = IF(
  EXISTS (SELECT 1 FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'expeditions' AND COLUMN_NAME = 'daily_exp_date'),
  'DO 0',
  'ALTER TABLE `expeditions` ADD COLUMN `daily_exp_date` date DEFAULT NULL'
);
PREPARE family_expedition_daily_exp_date_update FROM @family_expedition_daily_exp_date;
EXECUTE family_expedition_daily_exp_date_update;
DEALLOCATE PREPARE family_expedition_daily_exp_date_update;
