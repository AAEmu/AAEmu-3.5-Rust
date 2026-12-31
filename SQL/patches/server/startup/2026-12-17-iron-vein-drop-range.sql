-- Restore the authored iron vein drop range (2..4 ore instead of 23..27).
UPDATE loots
SET min_amount = 2, max_amount = 4
WHERE id = 65423 AND item_id = 8022 AND loot_pack_id = 6359;
