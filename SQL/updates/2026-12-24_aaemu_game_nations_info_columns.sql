-- AAEmu: replay-safe
-- `2026-12-09_aaemu_game_nations.sql` only uses CREATE TABLE IF NOT EXISTS. Databases that
-- already had the 1.2 `nations` table therefore never received the 3.5 `title`/`content`
-- columns while the migration was journaled as installed, and NationManager fails at startup
-- with `Unknown column 'n.title' in 'field list'`. Add each column only when missing.

SET @nations_title_ddl = IF(
  EXISTS (
    SELECT 1 FROM information_schema.COLUMNS
    WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'nations' AND COLUMN_NAME = 'title'
  ),
  'DO 0',
  'ALTER TABLE `nations` ADD COLUMN `title` varchar(1024) NOT NULL DEFAULT '''' AFTER `name`'
);
PREPARE nations_title_update FROM @nations_title_ddl;
EXECUTE nations_title_update;
DEALLOCATE PREPARE nations_title_update;

SET @nations_content_ddl = IF(
  EXISTS (
    SELECT 1 FROM information_schema.COLUMNS
    WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'nations' AND COLUMN_NAME = 'content'
  ),
  'DO 0',
  'ALTER TABLE `nations` ADD COLUMN `content` varchar(1024) NOT NULL DEFAULT '''' AFTER `title`'
);
PREPARE nations_content_update FROM @nations_content_ddl;
EXECUTE nations_content_update;
DEALLOCATE PREPARE nations_content_update;
