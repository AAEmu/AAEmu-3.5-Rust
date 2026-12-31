//! 3.5 form passives: `buff_passive_buffs` grants special-ability passives while a form buff
//! is active, hands them to another live form, and removes them with the last form.

use std::sync::Arc;

use crate::data::character_templates::CharacterTemplate;
use crate::data::skills::PassiveBuffTemplate;
use crate::data::GameData;
use crate::systems::skills::buffs::{add_buff_by_id, remove_buff};
use crate::systems::skills::data::BuffTemplate;
use crate::test_support::{
    spawn_player, test_character, test_experience, test_server_with, TestClient,
};
use crate::world::WorldObject;

const FORM_A: u32 = 61_001;
const FORM_B: u32 = 61_003;
const PASSIVE_BUFF: u32 = 61_002;
const PASSIVE_ID: u32 = 71_001;
const NON_SPECIAL_BUFF: u32 = 61_004;
const NON_SPECIAL_ID: u32 = 71_002;

fn data() -> GameData {
    let mut d = GameData::empty();
    d.experience = test_experience(55);
    d.characters.templates.insert(
        17,
        CharacterTemplate {
            race: 1,
            gender: 1,
            creatable: true,
            ..Default::default()
        },
    );
    for id in [FORM_A, FORM_B, PASSIVE_BUFF, NON_SPECIAL_BUFF] {
        d.systems.skills.add_buff(BuffTemplate {
            id,
            kind: 1,
            duration: 60_000,
            stack_rule: 1,
            ..Default::default()
        });
    }
    d.skills.passive_buffs.insert(
        PASSIVE_ID,
        PassiveBuffTemplate {
            id: PASSIVE_ID,
            ability_id: 11,
            level: 5,
            buff_id: PASSIVE_BUFF,
            ..Default::default()
        },
    );
    d.skills.passive_buffs.insert(
        NON_SPECIAL_ID,
        PassiveBuffTemplate {
            id: NON_SPECIAL_ID,
            ability_id: 1,
            level: 1,
            buff_id: NON_SPECIAL_BUFF,
            ..Default::default()
        },
    );
    d.skills
        .buff_passives
        .insert(FORM_A, vec![PASSIVE_ID, NON_SPECIAL_ID]);
    d.skills.buff_passives.insert(FORM_B, vec![PASSIVE_ID]);
    d
}

fn setup(
    exp: i32,
) -> (
    Arc<crate::GameServer>,
    TestClient,
    crate::world::PlayerRef,
    WorldObject,
) {
    let server = Arc::new(test_server_with(data()));
    server.set_self();
    crate::systems::skills::bind(&server);
    let mut client = TestClient::new(&server, 1, 1001);
    let mut ch = test_character(1, "Caster", 100.0, 100.0);
    ch.race = 1;
    if let Some(a) = ch.abilities.get_mut(11) {
        a.exp = exp;
    }
    let p = spawn_player(&server, &client, ch, 0x100);
    client.conn.active_char = Some(p.clone());
    client.drain_untagged();
    let obj = WorldObject::from(&p);
    (server, client, p, obj)
}

#[tokio::test]
async fn form_grants_only_special_passives_at_the_learned_level() {
    let (server, _client, p, obj) = setup(4_000); // level 4 < passive level 5
    add_buff_by_id(&server, &obj, FORM_A, &obj, 0);
    assert!(!p.data().unit.buffs.check_buff(PASSIVE_BUFF));
    assert!(!p.data().unit.buffs.check_buff(NON_SPECIAL_BUFF));
    remove_buff(&server, &obj, FORM_A);
    assert!(!p.data().unit.buffs.check_buff(PASSIVE_BUFF));

    if let Some(a) = p.data().abilities.get_mut(11) {
        a.exp = 5_000;
    }
    add_buff_by_id(&server, &obj, FORM_A, &obj, 0);
    let effects = p.data().unit.buffs.effects.clone();
    let grant = effects
        .iter()
        .find(|e| e.template.id == PASSIVE_BUFF)
        .expect("form passive granted at learned level 5");
    let form = effects
        .iter()
        .find(|e| e.template.id == FORM_A)
        .expect("source form");
    assert!(grant.passive);
    assert_eq!(grant.ab_level, 5);
    assert_eq!(grant.form_passive_id, PASSIVE_ID);
    assert_eq!(
        grant.form_passive_source,
        Some((form.index, form.instance_id))
    );
    assert!(
        !effects.iter().any(|e| e.template.id == NON_SPECIAL_BUFF),
        "non-special passive rows are skipped"
    );
}

#[tokio::test]
async fn ending_a_form_hands_the_passive_to_another_form_or_removes_it() {
    let (server, _client, p, obj) = setup(5_000);
    add_buff_by_id(&server, &obj, FORM_A, &obj, 0);
    add_buff_by_id(&server, &obj, FORM_B, &obj, 0);
    let (a_key, b_key) = {
        let effects = &p.data().unit.buffs.effects;
        let a = effects
            .iter()
            .find(|e| e.template.id == FORM_A)
            .expect("form A");
        let b = effects
            .iter()
            .find(|e| e.template.id == FORM_B)
            .expect("form B");
        ((a.index, a.instance_id), (b.index, b.instance_id))
    };
    let grant = p
        .data()
        .unit
        .buffs
        .effect_from_buff_id(PASSIVE_BUFF)
        .expect("passive before removals")
        .clone();
    assert_eq!(grant.form_passive_source, Some(a_key));

    remove_buff(&server, &obj, FORM_A);
    let grant = p
        .data()
        .unit
        .buffs
        .effect_from_buff_id(PASSIVE_BUFF)
        .expect("form B replaces the ended form")
        .clone();
    assert_eq!(grant.form_passive_source, Some(b_key));

    remove_buff(&server, &obj, FORM_B);
    assert!(!p.data().unit.buffs.check_buff(PASSIVE_BUFF));
    assert!(!p.data().unit.buffs.check_buff(FORM_B));
}
