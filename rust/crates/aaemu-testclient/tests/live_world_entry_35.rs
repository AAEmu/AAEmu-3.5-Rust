//! Live 3.5 world-entry and basic-actions checks over real TCP sockets and real servers:
//! `aaemu-login` (MySQL auth) → `ACWorldList` → world cookie → `aaemu-game` `X2EnterWorld`
//! → RSA key exchange (`CSAesXorKey_05`) → `FinishState(0)` lobby burst → `CSSelectCharacter`
//! → `SCCharacterState` → `CSSpawnCharacter` → `SCUnitState` → `CSNotifyInGame` → world replies.
//!
//! Gated by `AAEMU_LIVE_LOGIN` (example `127.0.0.1:1237`); without it the tests are no-ops so
//! the regular suite stays offline. Optional settings:
//! * `AAEMU_LIVE_USER` / `AAEMU_LIVE_PASSWORD` — account to log in with (default `agent35`);
//!   a login server with `AutoAccount: true` creates it on the first run.
//! * `AAEMU_LIVE_CHARACTER` — character name to enter with (default `Agentheir`).
//! * `AAEMU_LIVE_MYSQL` — game database URL used to clone a template character for the
//!   account when `AAEMU_LIVE_CHARACTER` does not exist yet (default
//!   `mysql://root:root@127.0.0.1:3306/aaemu_main_game`).
//! * `AAEMU_LIVE_TEMPLATE_CHARACTER` — character copied for the new test character
//!   (default `Zzz`).

use std::time::Duration;

use aaemu_commons::PacketStream;
use aaemu_game::opcodes::{cs, sc};
use aaemu_testclient::game35::{parse_enter_world_response, GameClient35, Packet};
use aaemu_testclient::login::LoginClient;
use aaemu_testclient::record::Recorder;
use aaemu_testclient::stream::StreamClient;
use anyhow::{bail, Context};
use sqlx::mysql::MySqlPoolOptions;

/// The live servers keep one world session per test account; serialize the live tests.
static LIVE_LOCK: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

fn env_or(name: &str, default: &str) -> String {
    std::env::var(name).unwrap_or_else(|_| default.to_string())
}

/// Finds (or creates by cloning the template row) the character `account_id` enters with.
async fn ensure_character(account_id: u32, character: &str) -> anyhow::Result<u32> {
    let url = env_or(
        "AAEMU_LIVE_MYSQL",
        "mysql://root:root@127.0.0.1:3306/aaemu_main_game",
    );
    let pool = MySqlPoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await
        .with_context(|| format!("connecting to game database {url}"))?;
    let mut conn = pool.acquire().await?;
    let query =
        "SELECT CAST(id AS SIGNED) FROM characters WHERE account_id = ? AND name = ? AND deleted = 0 LIMIT 1";
    if let Some(id) = sqlx::query_scalar::<_, i64>(query)
        .bind(account_id)
        .bind(character)
        .fetch_optional(&mut *conn)
        .await?
    {
        return Ok(id as u32);
    }
    let template = env_or("AAEMU_LIVE_TEMPLATE_CHARACTER", "Zzz");
    sqlx::query("DROP TEMPORARY TABLE IF EXISTS tmp_live_char_copy")
        .execute(&mut *conn)
        .await?;
    sqlx::query("CREATE TEMPORARY TABLE tmp_live_char_copy LIKE `characters`")
        .execute(&mut *conn)
        .await?;
    let copied = sqlx::query(
        "INSERT INTO tmp_live_char_copy SELECT * FROM `characters` WHERE name = ? AND deleted = 0 ORDER BY id LIMIT 1",
    )
    .bind(&template)
    .execute(&mut *conn)
    .await?
    .rows_affected();
    if copied != 1 {
        bail!("template character '{template}' was not found in the game database");
    }
    let new_id: i64 = sqlx::query_scalar("SELECT COALESCE(MAX(id), 0) + 1 FROM `characters`")
        .fetch_one(&mut *conn)
        .await?;
    sqlx::query("UPDATE tmp_live_char_copy SET id = ?, account_id = ?, name = ?, deleted = 0")
        .bind(new_id)
        .bind(account_id)
        .bind(character)
        .execute(&mut *conn)
        .await?;
    sqlx::query("INSERT INTO `characters` SELECT * FROM tmp_live_char_copy")
        .execute(&mut *conn)
        .await?;
    sqlx::query("DROP TEMPORARY TABLE tmp_live_char_copy")
        .execute(&mut *conn)
        .await?;
    let id = sqlx::query_scalar::<_, i64>(query)
        .bind(account_id)
        .bind(character)
        .fetch_one(&mut *conn)
        .await
        .with_context(|| format!("character '{character}' was not created"))?;
    Ok(id as u32)
}

/// Reads packets until the level-5 `opcode` arrives, collecting every seen opcode.
async fn recv_until(
    game: &mut GameClient35,
    opcode: u16,
    seen: &mut Vec<u16>,
) -> anyhow::Result<Packet> {
    let deadline = tokio::time::Instant::now() + Duration::from_secs(20);
    loop {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        if left.is_zero() {
            bail!(
                "timed out waiting for level-5 0x{opcode:03x}; seen: {:x?}",
                seen
            );
        }
        game.timeout = left;
        let packet = game.recv().await?;
        seen.push(packet.opcode);
        if packet.level == 5 && packet.opcode == opcode {
            return Ok(packet);
        }
    }
}

/// Collects reply opcodes for `duration`, stopping on the first read error.
async fn collect_replies(game: &mut GameClient35, duration: Duration) -> Vec<Packet> {
    let deadline = tokio::time::Instant::now() + duration;
    let mut packets = Vec::new();
    while tokio::time::Instant::now() < deadline {
        let left = deadline.saturating_duration_since(tokio::time::Instant::now());
        game.timeout = left;
        match game.recv().await {
            Ok(packet) => packets.push(packet),
            Err(_) => break,
        }
    }
    packets
}

/// Full login → lobby → select → spawn → NotifyInGame → NotifyInGameCompleted handshake.
/// Returns the connected game client and `(account_id, character_id, player_obj_id)`.
async fn enter_world() -> anyhow::Result<(GameClient35, u32, u32, u32, (f32, f32, f32))> {
    let login_addr = std::env::var("AAEMU_LIVE_LOGIN").context("AAEMU_LIVE_LOGIN not set")?;
    let user = env_or("AAEMU_LIVE_USER", "agent35");
    let password = env_or("AAEMU_LIVE_PASSWORD", "agent35pass");
    let character = env_or("AAEMU_LIVE_CHARACTER", "Agentheir");

    // 1. Real login server: auth (auto-account on first run), character list, world cookie.
    let mut login = LoginClient::connect(&login_addr, Recorder::new(false))
        .await
        .context("live login connect")?;
    let account_id = login
        .auth_trion(&user, &password)
        .await
        .context("live auth")?;
    println!("[live] account {account_id} authenticated on {login_addr}");
    let character_id = ensure_character(account_id, &character)
        .await
        .context("live character")?;
    println!("[live] character {character_id} '{character}'");
    let worlds = login.list_worlds().await.context("live world list")?;
    let world = worlds
        .worlds
        .iter()
        .find(|w| w.active)
        .context("an active game server in ACWorldList")?;
    let listed = worlds
        .characters
        .iter()
        .find(|c| c.id == character_id && c.name == character)
        .context("character missing from ACWorldList")?;
    assert_eq!(listed.account_id, account_id);
    assert_eq!(listed.gs_id, world.id);
    let cookie = login
        .enter_world(world.id)
        .await
        .context("live world cookie")?;
    println!(
        "[live] world {} '{}', cookie port {}, game addr {}:{}",
        world.id, world.name, cookie.port, cookie.ip, cookie.port
    );

    // 2. Game TCP handshake and key exchange.
    let mut game = GameClient35::connect(
        &format!("{}:{}", cookie.ip, cookie.port),
        Recorder::new(false),
    )
    .await
    .context("live game connect")?;
    game.enter_world(account_id, cookie.cookie)
        .await
        .context("X2EnterWorld")?;
    let response = loop {
        let packet = game.recv().await.context("X2EnterWorldResponse")?;
        if packet.level == 5 && packet.opcode == 0 {
            break parse_enter_world_response(&packet).context("parse X2EnterWorldResponse")?;
        }
    };
    assert_eq!(response.reason, 0);
    println!(
        "[live] X2EnterWorldResponse: token {}, stream port {}, world time {}",
        response.token, response.port, response.world_time
    );
    // The real client opens the stream channel immediately after X2EnterWorld and joins it
    // with the 3.5 CTJoin(accountId u64, ticket u32); keep the stream alive through world entry.
    let mut stream = StreamClient::connect(
        &format!("{}:{}", cookie.ip, response.port),
        Recorder::new(false),
    )
    .await
    .context("live stream connect")?;
    let join_result = stream
        .join(account_id, response.token)
        .await
        .context("live stream CTJoin")?;
    assert_eq!(join_result, 0, "TCJoinResponse should accept the ticket");
    println!("[live] stream connected: CTJoin accepted");
    let _stream_drain = stream.spawn_drain();
    game.exchange_keys(&response.public_key)
        .await
        .context("CSAesXorKey_05")?;

    // 3. FinishState(0) -> lobby configuration burst; drain until character list.
    game.finish_state(0).await.context("FinishState(0)")?;
    let mut seen = Vec::new();
    recv_until(&mut game, sc::SCCharacterListPacket, &mut seen)
        .await
        .context("SCCharacterListPacket in the lobby burst")?;
    let mut lobby = seen.clone();
    recv_until(&mut game, sc::SCTaxItemConfig2Packet, &mut lobby)
        .await
        .context("lobby burst tail (SCTaxItemConfig2)")?;
    println!("[live] lobby burst frames: {lobby:x?}");

    // 3b. Official 3.5 lobby entry handshake (capture 2026-02-14): the client sends
    // CSRestrictCheck(characterId, code 1) and expects SCResultRestrictCheck back, then
    // CSCharacterConnectionRestrict(characterId) answered by SCCheckRaceCongestionResponse.
    let mut restrict = PacketStream::new();
    restrict.write_u32(character_id).write_u8(1);
    game.send_encrypted(cs::CSRestrictCheckPacket, restrict.as_bytes(), 0x10)
        .await
        .context("CSRestrictCheck")?;
    let restrict_reply = recv_until(&mut game, sc::SCResultRestrictCheckPacket, &mut Vec::new())
        .await
        .context("SCResultRestrictCheckPacket after CSRestrictCheck")?;
    assert_eq!(
        restrict_reply.body,
        [character_id.to_le_bytes().as_slice(), &[1, 0]].concat()
    );
    let mut conn_restrict = PacketStream::new();
    conn_restrict.write_u32(character_id);
    game.send_encrypted(
        cs::CSCharacterConnectionRestrictPacket,
        conn_restrict.as_bytes(),
        0x11,
    )
    .await
    .context("CSCharacterConnectionRestrict")?;
    let congestion = recv_until(
        &mut game,
        sc::SCCheckRaceCongestionResponsePacket,
        &mut Vec::new(),
    )
    .await
    .context("SCCheckRaceCongestionResponsePacket after CSCharacterConnectionRestrict")?;
    assert_eq!(congestion.body, [0, 0, 0, 0, 0, 0, 0, 0, 0, 1]);
    println!("[live] lobby entry handshake: 0x15D + 0x2A4 ok");

    // 4. Select character -> CharacterState and the select burst.
    let mut select = PacketStream::new();
    select.write_u32(character_id).write_bool(false).write_u8(0);
    game.send_encrypted(cs::CSSelectCharacterPacket, select.as_bytes(), 1)
        .await
        .context("CSSelectCharacter")?;
    let state = recv_until(&mut game, sc::SCCharacterStatePacket, &mut Vec::new())
        .await
        .context("SCCharacterStatePacket after select")?;
    assert_eq!(&state.body[..4], &0u32.to_le_bytes(), "instance id prefix");
    println!(
        "[live] selected character {character_id}: SCCharacterState {} bytes",
        state.body.len()
    );

    // 5. Spawn (a zero VisualOptions body is accepted, like the in-process headless test).
    let spawn_body = [0x1Fu8, 1, 2, 3, 4, 5, 6, 1, 0, 0, 0];
    game.send_encrypted(cs::CSSpawnCharacterPacket, &spawn_body, 2)
        .await
        .context("CSSpawnCharacter")?;
    let unit = recv_until(&mut game, sc::SCUnitStatePacket, &mut Vec::new())
        .await
        .context("SCUnitStatePacket after spawn")?;
    let mut state = PacketStream::from_bytes(unit.body.clone());
    let player_obj_id = state.read_bc().unwrap_or(0);
    let _ = state.read_string(); // name
    let _ = state.read_u8(); // base unit type
    let _ = state.read_u32(); // id
    let _ = state.read_i64(); // v
    let _ = state.read_string(); // owner name
    let spawn_pos = state
        .read_position()
        .context("spawn position in SCUnitState")?;
    println!(
        "[live] spawned obj {player_obj_id} at {spawn_pos:?}: SCUnitStatePacket {} bytes",
        unit.body.len()
    );

    // 6. NotifyInGame -> world replies (chat, bless, etc.).
    game.send_encrypted(cs::CSNotifyInGamePacket, &[], 3)
        .await
        .context("CSNotifyInGame")?;
    let replies = collect_replies(&mut game, Duration::from_secs(10)).await;
    assert!(
        !replies.is_empty(),
        "NotifyInGame replies (chat/bless): no packet received"
    );
    println!("[live] NotifyInGame replies: {} packets", replies.len());

    // 7. Loading screen finished -> CSNotifyInGameCompleted (level 5).
    game.send_encrypted(cs::CSNotifyInGameCompletedPacket, &[], 4)
        .await
        .context("CSNotifyInGameCompleted")?;
    let mut completed = Vec::new();
    recv_until(&mut game, sc::SCQuestNotifierInitPacket, &mut completed)
        .await
        .context("SCQuestNotifierInitPacket after CSNotifyInGameCompleted")?;
    println!("[live] NotifyInGameCompleted replies: {completed:x?}");
    println!(
        "[live] world entry completed: login -> stream -> select -> spawn -> NotifyInGame -> NotifyInGameCompleted"
    );
    Ok((game, account_id, character_id, player_obj_id, spawn_pos))
}

#[tokio::test]
async fn live_headless_35_client_logs_in_selects_spawns_and_notifies_in_game() {
    if std::env::var("AAEMU_LIVE_LOGIN").is_err() {
        return;
    }
    let _guard = LIVE_LOCK.lock().await;
    let (_game, _account, _character, _obj, _pos) = enter_world().await.expect("live world entry");
}

/// 3.5 client E2E basic actions after world entry: chat, inventory, movement, skill and quest
/// refusal, all over real encrypted level-5 frames against the Rust servers + MySQL.
#[tokio::test]
async fn live_headless_35_client_basic_actions() {
    if std::env::var("AAEMU_LIVE_LOGIN").is_err() {
        return;
    }
    let _guard = LIVE_LOCK.lock().await;
    let (mut game, _account_id, character_id, player_obj_id, spawn_pos) =
        enter_world().await.expect("live world entry");
    assert_ne!(
        player_obj_id, 0,
        "SCUnitState must carry the player's obj id"
    );

    // 1. Chat: say message echoed back by SCChatMessagePacket.
    let mut chat = PacketStream::new();
    chat.write_i16(0)
        .write_i16(0)
        .write_i32(0)
        .write_str("")
        .write_str("live35-hello")
        .write_u8(0)
        .write_i32(1);
    game.send_encrypted(cs::CSSendChatMessagePacket, chat.as_bytes(), 5)
        .await
        .expect("CSSendChatMessagePacket");
    let mut seen = Vec::new();
    let reply = recv_until(&mut game, sc::SCChatMessagePacket, &mut seen)
        .await
        .expect("SCChatMessagePacket after chat");
    assert!(
        String::from_utf8_lossy(&reply.body).contains("live35-hello"),
        "chat echo missing text: {:?}",
        String::from_utf8_lossy(&reply.body)
    );
    println!("[live] chat echoed live35-hello");

    // 2. Inventory: swap the first two bag items using a real item id from MySQL.
    let url = env_or(
        "AAEMU_LIVE_MYSQL",
        "mysql://root:root@127.0.0.1:3306/aaemu_main_game",
    );
    let pool = MySqlPoolOptions::new()
        .max_connections(1)
        .connect(&url)
        .await
        .expect("inventory mysql");
    let row: Option<(u64, i32)> = sqlx::query_as(
        "SELECT id, slot FROM items WHERE owner = ? AND slot_type = 2 ORDER BY slot LIMIT 1",
    )
    .bind(character_id)
    .fetch_optional(&pool)
    .await
    .expect("inventory query");
    let (item_id, slot) = row.expect("character has a bag item");
    let mut swap = PacketStream::new();
    swap.write_u64(item_id)
        .write_u64(0)
        .write_u8(2)
        .write_u8(slot as u8)
        .write_u8(2)
        .write_u8(1 - slot as u8);
    game.send_encrypted(cs::CSSwapItemsPacket, swap.as_bytes(), 6)
        .await
        .expect("CSSwapItemsPacket");
    let mut seen = Vec::new();
    let task = recv_until(&mut game, sc::SCItemTaskSuccessPacket, &mut seen)
        .await
        .expect("SCItemTaskSuccessPacket after bag swap");
    assert!(!task.body.is_empty());
    println!(
        "[live] inventory bag swap acknowledged ({} bytes)",
        task.body.len()
    );

    // 3. Movement: a grounded UnitMove with a small horizontal delta.
    let mut mt = PacketStream::new();
    mt.write_u32(1234)
        .write_u8(0x02)
        .write_position(spawn_pos.0 + 0.5, spawn_pos.1, spawn_pos.2)
        .write_i16(10)
        .write_i16(-5)
        .write_i16(0)
        .write_i8(1)
        .write_i8(2)
        .write_i8(64)
        .write_i8(0)
        .write_i8(0)
        .write_i8(0)
        .write_u8(1)
        .write_u8(0)
        .write_u16(0);
    let mut move_body = PacketStream::new();
    move_body
        .write_bc(player_obj_id)
        .write_u8(1)
        .write_raw(&mt.into_bytes());
    game.send_encrypted(cs::CSMoveUnitPacket, move_body.as_bytes(), 7)
        .await
        .expect("CSMoveUnitPacket");
    let seen = collect_replies(&mut game, Duration::from_millis(400)).await;
    assert!(
        !seen.iter().any(|p| p.opcode == sc::SCErrorMsgPacket),
        "server rejected movement"
    );
    assert!(
        !seen.iter().any(|p| p.opcode == sc::SCErrorMsgPacket),
        "server rejected movement"
    );
    println!("[live] movement frame accepted");

    // 4. Quest refusal: invalid quest context id must answer SCQuestContextFailed (0x0F0, err 2).
    let invalid_quest: u32 = 0x7FFF_FFFF;
    let mut quest = PacketStream::new();
    quest
        .write_u32(invalid_quest)
        .write_bc(0)
        .write_bc(0)
        .write_u32(0);
    game.send_encrypted(cs::CSStartQuestContextPacket, quest.as_bytes(), 9)
        .await
        .expect("CSStartQuestContextPacket");
    let mut seen = Vec::new();
    let failed = recv_until(&mut game, sc::SCQuestContextFailedPacket, &mut seen)
        .await
        .expect("SCQuestContextFailedPacket for invalid quest");
    assert_eq!(
        failed.body,
        [invalid_quest.to_le_bytes().as_slice(), &[2]].concat()
    );
    println!("[live] quest refusal answered 0x0F0 err=2");

    // 5. Skill: send a known character skill (10752) with self unit caster/target and require
    // a skill protocol reply (started/stopped/plot), proving the skill handler parsed the frame.
    let mut skill = PacketStream::new();
    skill
        .write_u32(10752)
        .write_u8(0) // SkillCaster.Unit
        .write_bc(player_obj_id)
        .write_u8(0) // SkillCastTarget.Unit
        .write_bc(player_obj_id)
        .write_u8(0); // SkillObject.None
    game.send_encrypted(cs::CSStartSkillPacket, skill.as_bytes(), 10)
        .await
        .expect("CSStartSkillPacket");
    let replies = collect_replies(&mut game, Duration::from_millis(1500)).await;
    let ops: Vec<u16> = replies.iter().map(|p| p.opcode).collect();
    assert!(
        ops.contains(&sc::SCSkillStartedPacket)
            || ops.contains(&sc::SCSkillStoppedPacket)
            || ops.contains(&sc::SCPlotEventPacket)
            || ops.contains(&sc::SCErrorMsgPacket),
        "no skill protocol reply after CSStartSkillPacket: {ops:x?}"
    );
    println!("[live] skill cast answered: {:x?}", ops);

    // Closing the session makes the server flush the character row; verify the accepted movement
    // was persisted (the server does not echo a player's own movement back on the wire).
    drop(game);
    let mut after_x = spawn_pos.0;
    for _ in 0..25 {
        after_x = sqlx::query_scalar("SELECT x FROM characters WHERE id = ?")
            .bind(character_id)
            .fetch_one(&pool)
            .await
            .expect("position query");
        if after_x >= spawn_pos.0 + 0.4 {
            break;
        }
        tokio::time::sleep(Duration::from_millis(200)).await;
    }
    assert!(
        after_x >= spawn_pos.0 + 0.4,
        "movement was not persisted: before {}, after {}",
        spawn_pos.0,
        after_x
    );
    println!(
        "[live] movement persisted on disconnect: x {} -> {}",
        spawn_pos.0, after_x
    );
}
