-- AAEmu: replay-safe
-- Persisted premium subscription state on accounts and generic account-wide attributes
-- (kind 2 period buffs, e.g. Daru Blessing 30d/7d).

SET @premium_method_ddl = IF(
  EXISTS (
    SELECT 1 FROM information_schema.COLUMNS
    WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'accounts' AND COLUMN_NAME = 'premium_method'
  ),
  'DO 0',
  'ALTER TABLE `accounts` ADD COLUMN `premium_method` TINYINT NOT NULL DEFAULT 5 COMMENT ''PaymentMethodType: 1 premium, 3 demo, 5 none'''
);
PREPARE premium_method_update FROM @premium_method_ddl;
EXECUTE premium_method_update;
DEALLOCATE PREPARE premium_method_update;

SET @premium_location_ddl = IF(
  EXISTS (
    SELECT 1 FROM information_schema.COLUMNS
    WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'accounts' AND COLUMN_NAME = 'premium_location'
  ),
  'DO 0',
  'ALTER TABLE `accounts` ADD COLUMN `premium_location` INT NOT NULL DEFAULT 1'
);
PREPARE premium_location_update FROM @premium_location_ddl;
EXECUTE premium_location_update;
DEALLOCATE PREPARE premium_location_update;

SET @premium_start_ddl = IF(
  EXISTS (
    SELECT 1 FROM information_schema.COLUMNS
    WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'accounts' AND COLUMN_NAME = 'premium_start'
  ),
  'DO 0',
  'ALTER TABLE `accounts` ADD COLUMN `premium_start` DATETIME NULL'
);
PREPARE premium_start_update FROM @premium_start_ddl;
EXECUTE premium_start_update;
DEALLOCATE PREPARE premium_start_update;

SET @premium_end_ddl = IF(
  EXISTS (
    SELECT 1 FROM information_schema.COLUMNS
    WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'accounts' AND COLUMN_NAME = 'premium_end'
  ),
  'DO 0',
  'ALTER TABLE `accounts` ADD COLUMN `premium_end` DATETIME NULL'
);
PREPARE premium_end_update FROM @premium_end_ddl;
EXECUTE premium_end_update;
DEALLOCATE PREPARE premium_end_update;

-- Replay-safe upgrade of a legacy 1.2 table (account_id, kind_id, world_id, count, end_time):
-- keep the old rows under a backup name instead of letting CREATE TABLE IF NOT EXISTS leave
-- the incompatible schema in place.
SET @legacy_attributes_ddl = IF(
  EXISTS (
    SELECT 1 FROM information_schema.COLUMNS
    WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'account_attributes' AND COLUMN_NAME = 'kind_value'
  ),
  'DO 0',
  IF(
    EXISTS (
      SELECT 1 FROM information_schema.TABLES
      WHERE TABLE_SCHEMA = DATABASE() AND TABLE_NAME = 'account_attributes'
    ),
    'RENAME TABLE `account_attributes` TO `account_attributes_legacy_20261217`',
    'DO 0'
  )
);
PREPARE legacy_attributes_update FROM @legacy_attributes_ddl;
EXECUTE legacy_attributes_update;
DEALLOCATE PREPARE legacy_attributes_update;

CREATE TABLE IF NOT EXISTS `account_attributes` (
  `account_id`  INT UNSIGNED NOT NULL,
  `kind_id`     TINYINT UNSIGNED NOT NULL,
  `kind_value`  INT UNSIGNED NOT NULL,
  `granted_at`  DATETIME(6) NOT NULL,
  `expires_at`  DATETIME(6) NULL,
  PRIMARY KEY (`account_id`, `kind_id`, `kind_value`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COMMENT='Account-wide attributes (period buffs, etc.)';
