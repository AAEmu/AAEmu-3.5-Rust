-- AAEmu: replay-safe
-- ICS item currencies use currency=5 plus the authored item template id.

-- MySQL 8.0 has no ADD COLUMN IF NOT EXISTS, so guard the column explicitly.
SET @ics_skus_pay_item_type = IF(
  EXISTS (SELECT 1 FROM information_schema.COLUMNS WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'ics_skus' AND COLUMN_NAME = 'pay_item_type'),
  'DO 0',
  'ALTER TABLE `ics_skus` ADD COLUMN `pay_item_type` int unsigned NOT NULL DEFAULT 0 AFTER `bonus_item_count`'
);
PREPARE ics_skus_pay_item_type_update FROM @ics_skus_pay_item_type;
EXECUTE ics_skus_pay_item_type_update;
DEALLOCATE PREPARE ics_skus_pay_item_type_update;

UPDATE `ics_skus` SET `currency` = 4 WHERE `pay_item_type` > 0 AND `currency` <> 4;
