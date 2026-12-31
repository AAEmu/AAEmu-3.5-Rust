-- Retail drop parameters for iron vein loot pack 6359 (loots.id 65423)
UPDATE loots
SET drop_rate = 10000000, min_amount = 2, max_amount = 4
WHERE id = 65423;

-- Server-only deterministic subscription loot packs (group 0, always_drop = true)
INSERT OR REPLACE INTO loot_packs (id, name, war_drop, extra_gain_act_group_id) VALUES
(9000995, 'Wrapped Lanayu', 'f', 0),
(9000009, 'Daru Subscription Box', 'f', 0),
(9000840, 'Adventurer''s Quickstart Bundle', 'f', 0);

INSERT OR REPLACE INTO loots (id, `group`, item_id, drop_rate, min_amount, max_amount, loot_pack_id, grade_id, always_drop, msg_to_world) VALUES
(900099501, 0, 9002433, 10000000, 1, 1, 9000995, 0, 't', 'f'),
(900099502, 0, 55338, 10000000, 1, 1, 9000995, 0, 't', 'f'),
(900099503, 0, 55339, 10000000, 1, 1, 9000995, 0, 't', 'f'),
(900099504, 0, 55340, 10000000, 1, 1, 9000995, 0, 't', 'f'),
(900000901, 0, 9000009, 10000000, 1, 1, 9000009, 0, 't', 'f'),
(900000902, 0, 31893, 10000000, 1, 1, 9000009, 0, 't', 'f'),
(900084001, 0, 8000025, 10000000, 14, 14, 9000840, 0, 't', 'f'),
(900084002, 0, 39559, 10000000, 2, 2, 9000840, 0, 't', 'f'),
(900084003, 0, 9000009, 10000000, 1, 1, 9000840, 0, 't', 'f');
