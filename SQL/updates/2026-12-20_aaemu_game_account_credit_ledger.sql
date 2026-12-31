-- AAEmu: replay-safe
-- Append-only ledger for account Credits/Loyalty adjustments.

CREATE TABLE IF NOT EXISTS `account_credit_ledger` (
  `id` bigint unsigned NOT NULL AUTO_INCREMENT,
  `account_id` bigint unsigned NOT NULL,
  `currency` varchar(16) NOT NULL,
  `delta` int NOT NULL,
  `balance_after` int NOT NULL,
  `reason` varchar(64) NOT NULL DEFAULT '',
  `reference` varchar(128) DEFAULT NULL,
  `created_at` datetime NOT NULL DEFAULT CURRENT_TIMESTAMP,
  PRIMARY KEY (`id`),
  KEY `idx_ledger_account_id` (`account_id`,`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COMMENT='Account Credits and Loyalty ledger';
