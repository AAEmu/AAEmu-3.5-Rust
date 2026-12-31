-- Remove 10.0 client NPCs accidentally mixed into 3.5 world-boss spawners
-- (Leviathan / TD 77 and Kraken / TD 65), leaving only the retail 3.5 bosses.
DELETE FROM npc_spawner_npcs
 WHERE npc_spawner_id = 24665 AND member_id = 21896 AND member_type = 'Npc';

DELETE FROM npc_spawner_npcs
 WHERE npc_spawner_id = 24426 AND member_id = 21733 AND member_type = 'Npc';

UPDATE npc_spawner_npcs
 SET weight = 100.0
 WHERE (npc_spawner_id = 24665 AND member_id = 14915 AND member_type = 'Npc')
    OR (npc_spawner_id = 24426 AND member_id = 7607 AND member_type = 'Npc');
