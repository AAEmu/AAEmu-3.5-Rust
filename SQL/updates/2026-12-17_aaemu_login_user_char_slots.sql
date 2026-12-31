-- AAEmu: replay-safe
-- Additional character slots unlocked by slot scrolls (0..2 on top of the base 2 slots).
SET @users_char_slots_ddl = IF(
  EXISTS (
    SELECT 1 FROM information_schema.COLUMNS
    WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'users' AND COLUMN_NAME = 'char_slots'
  ),
  'DO 0',
  'ALTER TABLE `users` ADD COLUMN `char_slots` TINYINT UNSIGNED NOT NULL DEFAULT 0 COMMENT ''Additional unlocked character slots (0..2)'''
);
PREPARE users_char_slots_update FROM @users_char_slots_ddl;
EXECUTE users_char_slots_update;
DEALLOCATE PREPARE users_char_slots_update;
