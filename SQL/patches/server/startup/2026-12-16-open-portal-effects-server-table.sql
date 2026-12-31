CREATE TABLE IF NOT EXISTS open_portal_effects (
    id INTEGER NOT NULL PRIMARY KEY,
    distance REAL NOT NULL DEFAULT 3.0,
    enter_portal_npc_id INTEGER NOT NULL DEFAULT 0,
    exit_portal_npc_id INTEGER NOT NULL DEFAULT 0,
    faction_permission BOOLEAN NOT NULL DEFAULT 0
);

REPLACE INTO open_portal_effects (id, distance, enter_portal_npc_id, exit_portal_npc_id, faction_permission) VALUES
(1, 3.0, 3891, 6629, 0),
(10, 3.0, 21448, 21449, 0),
(11, 3.0, 21450, 21451, 0),
(12, 3.0, 21452, 21453, 0),
(13, 3.0, 21698, 21699, 0),
(15, 3.0, 22023, 22024, 0),
(18, 3.0, 22042, 22066, 1),
(19, 3.0, 22136, 22137, 0),
(20, 3.0, 22163, 22164, 0),
(21, 3.0, 0, 0, 0),
(22, 3.0, 0, 0, 0),
(9000001, 3.0, 9000063, 9000064, 0),
(9000002, 3.0, 9000127, 9000128, 0),
(9000003, 3.0, 22184, 22185, 0),
(9000004, 3.0, 9000170, 9000171, 0);
