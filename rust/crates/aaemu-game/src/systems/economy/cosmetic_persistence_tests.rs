//! Portal cosmetics-ucc `c3-cross-system-persistence-check`: cosmetic fields of an `Item`
//! (`image_item_template_id`, `dye_item_id`, `ucc_id`, `ITEM_FLAG_SKINIZED`,
//! `ITEM_FLAG_HAS_UCC`) must survive stack placement, container transfers, DB row roundtrip,
//! packet serialization, trade display, housing placement and chat detail links.

use aaemu_commons::{Marshal, PacketStream};

use crate::data::items::{ItemData, ItemTemplate, TemplateKind};
use crate::models::container::{slot_type, ContainerKind, ItemContainer};
use crate::models::item::{
    Item, ItemClass, ItemRow, ITEM_FLAG_HAS_UCC, ITEM_FLAG_SECURE, ITEM_FLAG_SKINIZED,
};
use crate::models::item_task::ItemFxList;

const TEMPLATE: u32 = 1;
const IMAGE: u32 = 7001;
const DYE: u32 = 29_401;
const UCC: u64 = 42;

fn data() -> ItemData {
    let mut d = ItemData::default();
    d.templates
        .insert(TEMPLATE, ItemTemplate::plain(TEMPLATE, 100));
    d
}

fn item(id: u64, count: i32) -> Item {
    let row = ItemRow {
        type_name: "EquipItem".into(),
        id,
        template_id: TEMPLATE,
        count,
        details: vec![0; 38],
        flags: ITEM_FLAG_SKINIZED | ITEM_FLAG_HAS_UCC,
        ucc: UCC as u32,
        ..ItemRow::default()
    };
    let mut i = Item::from_row(row, None, 0);
    i.details.image_item_template_id = IMAGE;
    i.details.dye_item_id = DYE;
    i
}

fn assert_cosmetics(i: &Item) {
    assert_eq!(i.details.image_item_template_id, IMAGE);
    assert_eq!(i.details.dye_item_id, DYE);
    assert_eq!(i.ucc_id, UCC);
    assert_eq!(
        i.flags & (ITEM_FLAG_SKINIZED | ITEM_FLAG_HAS_UCC),
        ITEM_FLAG_SKINIZED | ITEM_FLAG_HAS_UCC
    );
}

#[test]
fn stack_merge_refuses_mismatched_or_cosmetic_items() {
    let d = data();
    let mut bag = ItemContainer::new(ContainerKind::Item, 7, slot_type::INVENTORY, 100);
    bag.set_container_size(8);
    let mut dyed = item(1, 2);
    dyed.ucc_id = 0;
    dyed.flags = ITEM_FLAG_SKINIZED;
    assert!(bag.add_new_item(dyed, 0, &d).is_ok());

    // Identical dyed/skinized (non-UCC) stacks may merge.
    let mut same = item(2, 3);
    same.ucc_id = 0;
    same.flags = ITEM_FLAG_SKINIZED;
    assert_eq!(
        bag.place(&same, 0, &d),
        Some((0, true)),
        "identical cosmetic stacks merge"
    );
    // Plain item must not merge into a cosmetic stack (would drop or duplicate visuals).
    let mut plain = item(3, 1);
    plain.details.image_item_template_id = 0;
    plain.details.dye_item_id = 0;
    plain.ucc_id = 0;
    plain.flags = 0;
    assert_eq!(bag.place(&plain, 0, &d).map(|(_, s)| s), Some(false));

    // Differing dye / image / UCC / secure / timers never merge.
    let mut diff = item(4, 1);
    diff.details.dye_item_id = DYE + 1;
    assert_eq!(bag.place(&diff, 0, &d).map(|(_, s)| s), Some(false));
    diff = item(5, 1);
    diff.details.image_item_template_id = IMAGE + 1;
    assert_eq!(bag.place(&diff, 0, &d).map(|(_, s)| s), Some(false));
    diff = item(6, 1);
    diff.ucc_id = UCC + 1;
    assert_eq!(bag.place(&diff, 0, &d).map(|(_, s)| s), Some(false));
    diff = item(7, 1);
    diff.ucc_id = 0; // even two identical UCC-bearing items never stack (C# IsStackCompatible)
    assert_eq!(bag.place(&diff, 0, &d).map(|(_, s)| s), Some(false));
    diff = item(8, 1);
    diff.flags = ITEM_FLAG_SECURE;
    assert_eq!(bag.place(&diff, 0, &d).map(|(_, s)| s), Some(false));
    diff = item(9, 1);
    diff.unsecure_time = 1;
    assert_eq!(bag.place(&diff, 0, &d).map(|(_, s)| s), Some(false));
    diff = item(10, 1);
    diff.unpack_time = 1;
    assert_eq!(bag.place(&diff, 0, &d).map(|(_, s)| s), Some(false));
    diff = item(11, 1);
    diff.expiration_time = 1;
    assert_eq!(bag.place(&diff, 0, &d).map(|(_, s)| s), Some(false));
    diff = item(12, 1);
    diff.expiration_online_minutes_left = 1.0;
    assert_eq!(bag.place(&diff, 0, &d).map(|(_, s)| s), Some(false));
}

#[tokio::test]
async fn cosmetic_fields_survive_packet_db_transfer_trade_and_housing_paths() {
    let d = data();
    let original = item(1, 1);
    assert_cosmetics(&original);

    // Wire serialization carries the details (image + dye) and UCC/flags.
    let mut s = PacketStream::new();
    original.write(&mut s);
    let wire = s.into_bytes();
    // 3.5 equip details encode image (slot 0) and dye (slot 2) in one PISC group; flags carry
    // HasUCC/Skinized. The entire DB detail blob is embedded verbatim in the `Item.Write` body.
    let blob = original.details_blob();
    assert!(wire.windows(blob.len()).any(|w| w == blob));
    let mut pisc = PacketStream::new();
    pisc.write_pisc(&[i64::from(IMAGE), 0, i64::from(DYE), 0]);
    assert!(blob.windows(pisc.len()).any(|w| w == pisc.as_bytes()));
    assert!(wire.contains(&(ITEM_FLAG_SKINIZED | ITEM_FLAG_HAS_UCC)));
    // The 128-byte `ItemUpdate` detail block carries the u32 image/dye pair.
    let mut detail = PacketStream::new();
    crate::models::item_task::ItemTask::update(&original).write(&mut detail);
    let detail_bytes = detail.into_bytes();
    assert!(detail_bytes.windows(4).any(|w| w == IMAGE.to_le_bytes()));
    assert!(detail_bytes.windows(4).any(|w| w == DYE.to_le_bytes()));

    // DB row roundtrip (`save_item` -> `ItemManager.LoadUserItems` -> `Item::from_row`).
    let row = ItemRow {
        type_name: "EquipItem".into(),
        id: original.id,
        template_id: original.template_id,
        slot: 0,
        count: 1,
        flags: original.flags,
        ucc: UCC as u32,
        details: original.details_blob(),
        ..ItemRow::default()
    };
    let loaded = Item::from_row(row, d.template(TEMPLATE), 0);
    assert_eq!(loaded.class, ItemClass::EquipItem);
    assert_cosmetics(&loaded);

    // Container transfers (bag -> bank -> trade container) move the same Item, no duplication.
    let mut bag = ItemContainer::new(ContainerKind::Item, 7, slot_type::INVENTORY, 100);
    let mut bank = ItemContainer::new(ContainerKind::Item, 7, slot_type::BANK, 100);
    let mut trade = ItemContainer::new(ContainerKind::Item, 7, slot_type::TRADE, 100);
    assert!(bag.add_new_item(loaded, 0, &d).is_ok());
    let mut fx = ItemFxList::default();
    assert!(bank.move_item_from(&mut bag, 9, 1, 0, &d, &mut fx));
    assert!(bag.get_item_by_id(1).is_none());
    assert_cosmetics(bank.get_item_by_id(1).unwrap());
    assert!(trade.move_item_from(&mut bank, 64, 1, 0, &d, &mut fx));
    assert!(bank.get_item_by_id(1).is_none());
    let moved = trade.get_item_by_id(1).unwrap().clone();
    assert_cosmetics(&moved);

    // Trade offer display (snapshot clone), housing coffer conversion and chat detail links.
    let shown = {
        let mut s = moved.clone();
        s.count = 1;
        s
    };
    assert_cosmetics(&shown);
    let server = crate::test_support::test_server();
    let coffer = std::sync::Arc::new(std::sync::Mutex::new(ItemContainer::new(
        ContainerKind::Coffer,
        7,
        slot_type::TRADE,
        777,
    )));
    {
        let mut c = coffer
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        c.set_container_size(4);
        assert!(c.add_new_item(moved.clone(), 0, &d).is_ok());
    }
    server.items.add_container(coffer);
    crate::systems::economy::bridges::install(&server);
    use crate::systems::housing::hooks::HousingEconomyHooks;
    let housing = server
        .systems
        .housing
        .hooks
        .get()
        .coffer_items(&server, 777);
    assert!(housing
        .iter()
        .any(|h| h.item_id == moved.id && h.ucc_id == UCC));
    let detail = crate::systems::economy::item_notify_packets::ItemDetail::for_item(&d, &moved);
    assert!(detail
        .body
        .windows(pisc.len())
        .any(|w| w == pisc.as_bytes()));

    // The glider chat-link branch reads `image_item_template_id` directly.
    let mut glider_data = d;
    glider_data.templates.insert(
        TEMPLATE,
        ItemTemplate {
            kind: TemplateKind::Backpack {
                backpack_type: crate::data::items::backpack_type::GLIDER,
            },
            ..ItemTemplate::plain(TEMPLATE, 1)
        },
    );
    let glider = Item {
        class: ItemClass::Backpack,
        ..item(2, 1)
    };
    let glider_detail =
        crate::systems::economy::item_notify_packets::ItemDetail::for_item(&glider_data, &glider);
    assert_eq!(glider_detail.body, IMAGE.to_le_bytes());
}
