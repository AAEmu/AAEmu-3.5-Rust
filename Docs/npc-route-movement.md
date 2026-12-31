# NPC route movement — implementation notes

Реализация плана [`npc-route-movement-plan.md`](npc-route-movement-plan.md) в
`rust/crates/aaemu-game/src/systems/ai`. Эталон поведения — 3.5-сервер
(`AiPathHandler`, `FollowPathBehavior`, `AiTickSlicePolicy`, `RouteSimulationPolicy`,
`NpcSpawner.ScheduleCompletedScenarioPathDespawn`) и пакетный контракт 3.5-клиента.

## Решения

- **Действия маршрута.** `AiPathPointAction` содержит `SpeedScale` (6) и `Despawn` (7).
  `SpeedScale` резолвит скорость стойки модели по порогам `0.4 / 1.0 / 1.4`
  (`slow/walk/run/sprint`), ограничивает `MaxSpeed` и выставляет `AiPathActorFlags`
  (`<1.0 -> 5`, иначе `4`; нечисловое/`<=0 -> 3`). `Despawn` очищает очередь/цель/loop
  и планирует немедленный despawn через спавнер (`completedScenarioPath: true`).
  `ReturnToCommandSet` останавливает движение (через `FollowPath.Exit`), уходит в
  `RunCommandSet` и не проваливается в `Idle`.
- **Загрузка.** Приоритет: `npc_paths`/`npc_path_points` (опциональный
  `Connections:NpcSpawnMySqlProvider`, иначе основная БД) → `Data/Path/<name>.path`
  (включая `@zone` варианты) → `editor/npc.xml` (`Rec._Speed`/`Rec._PathType`).
  DB-путь вставляет псевдо-точки `SpeedScale` + `ActorFlags` и прибавляет якорь
  (`anchor_x/y/z`, иначе позиция спавнера) к `None`-точкам. `offset_*` используется
  как координаты, если три колонки есть, иначе `world_*`. Отсутствующие таблицы/колонки
  дают пустой DB-набор и файловый fallback.
- **Скорость и флаги.** `npc::resolve_route_speed` вызывает
  `real_movement_speed` (единственное применение `MoveSpeedMul`), для патруля при
  `<=0/NaN` откатывается на `AiPathSpeed` → `BaseMoveSpeed` → `1.0`. Шаг движения
  получает фактическую `pace_mps`; `step_animation` и `vel` пакета считаются от неё.
  Авторские/`SpeedScale`-флаги не выводятся из pace; динамические командные маршруты
  без авторских флагов используют `real_movement_flags(pace)`. Флаг `3` при реальном
  движении заменяется на `5` (walk).
- **Анимация.** `FollowPath.Enter` отправляет `SCUnitModelPostureChangedPacket(...false)`,
  `Exit` в Full-режиме — `...true` (в Virtual пакеты позы не отправляются). Поля
  `DeltaMovement`/`flags` не менялись (retail-значения `95/127`, `NONE/MOVING|IN_COMBAT`).
- **Fixed-step.** 100 мс на шаг, максимум 5 шагов/тик, backlog ограничен 500 мс.
  Пакет движения публикуется только на последнем шаге тика; шаг считается явными
  секундами (`step_ms / 1000.0`), без `delta_ms % 1000`. Ошибка большого lag не
  телепортирует NPC.
- **Достижение и застой.** Допуск точки `max(0.5, Template.Scale)` (нечисловой/`<=0`
  scale → 1.0). Перед закрытием точки проверяется слой пола (различные уровни при
  наличии геометрии не закрываются). Near-stuck: `CannotMove` в пределах 2× допуска
  продвигает точку сразу, в пределах 3× — после 3 тиков. Таймаут 5 с оставлен как
  страховка.
- **Мотор маршрута.** `move_patrol_towards` (authored_route) не проверяет
  `CanMove`/руты/снар/скилл-контроллер, но сохраняет `dead`, `displaced` и проверку
  конечности координат. Земля: пол при достижимой опорной поверхности, иначе
  интерполяция авторского Z; полёт: авторский 3D-Z, Red Dragon дополнительно держит
  клиренс ≥3 м над terrain. Точка закрывается по XY для наземных и по 3D для летающих.
  Бой/агрессия (`in_battle + aggro`, `check_aggression`) прерывают маршрут; близость
  игрока/alert/HP маршрут не останавливают.
- **Завершение.** Конечный авторский маршрут (`is_authored_path`, `!looping`, нет
  незавершённых данных) вызывает `schedule_completed_scenario_path_despawn`; это
  срабатывает только для `save_indun` NPC в живой несистемной dungeon-инстанции
  (иначе `go_to_idle`). `Despawn` в open world удаляет NPC немедленно, но сохраняет
  обычный respawn; в save_indun dungeon — подавляет respawn и замораживает placement.
- **Virtual-режим.** `RouteSimulationPolicy`: `enter=320 м`, `exit=384 м` с гистерезисом;
  `force_full` — `instance_library`, бой/aggro, не-путевая постоянная работа AI.
  `AdvanceVirtualPath` двигает позицию/yaw/idle/регион без `SCUnitMovements` и без позы,
  обрабатывает `SpeedScale/ActorFlags/EnableLoop/DisableLoop/ReturnToCommandSet/Despawn`
  и ограничен `max_points` (кламп 4096). Virtual→Full сбрасывает fixed-step аккумулятор
  и пересинхронизирует позу.
- **Пакеты.** `SCUnitMovementsPacket` чанкуется по 350 записей
  (`send_movement_packets`); тест `351 -> 350+1`, `701 -> 350+350+1`. `vel` кодируется
  `short * 60/32767` (включая отрицательные компоненты), `velZ` остаётся 0 для
  наземных шагов. Глобальный множитель `0.96` не вводился.

## Тесты

- `path_handler`: действия/парсинг, псевдо-точки DB, `SpeedScale`/`ActorFlags`,
  допуск, near-stuck, fixed-step, слои, Virtual-продвижение и действия, `Despawn`.
- `behaviors::paths`: fixed-step политика 450/1500 мс, гистерезис 320/384, слои.
- `ai::flow_tests`: скорость/`MoveSpeedMul` (шаг и `vel` пакета), `actorFlags 3 -> 5`,
  walk/run байтовые поля, posture enter/exit, fixed-step 450/1500,
  root/бой/возврат к маршруту, Virtual без movement-пакетов и возврат в Full,
  DB-маршрут с приоритетом/якорем, `Despawn` без idle, чанкование 350.
- `spawn_tests`: немедленный despawn (с respawn) и completedScenarioPath в
  save_indun dungeon (без respawn, freeze).
- `npc::packets`: `SCUnitModelPostureChangedPacket` с `activate=false/true`.
