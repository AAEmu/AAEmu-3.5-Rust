//! Port of `Models/Game/Char/CharacterMails` (`character.Mails`): mailbox listing, reading,
//! player-to-player sending, taking attachments, deleting and returning mails. The unread
//! counters are the character's `unread_mail` (`Mails.UnreadMailCount`).

use crate::data::items::ITEM_COINS;
use crate::models::char_data::CountUnreadMail;
use crate::models::container::{expire_item, slot_type};
use crate::models::item_task::{task_type, ItemFxList};
use crate::world::PlayerRef;

use super::error_message;
use super::inventory::{self, Inv, ItemTxn};
use super::mail::{
    self, mail_result, mail_status, mail_type, MailBoxListKind, MailboxListEntry, MailboxListQueue,
    ACTABILITY_COMMERCE, MAX_MAIL_ATTACHMENTS, NORMAL_MAIL_DELAY_SECS,
};
use super::mail_kinds::MailPlayerToPlayer;
use super::mail_packets::{
    ItemIdAndLocation, SCAttachmentTakenPacket, SCCountTotalMailPacket, SCMailBodyPacket,
    SCMailDeletedPacket, SCMailListEndPacket, SCMailListPacket, SCMailSentPacket,
    SCMailStatusUpdatedPacket,
};

/// `SendUnreadMailCount()`.
pub fn send_unread_mail_count(fx: &mut ItemFxList, player: &PlayerRef) {
    let count = player.data().unread_mail;
    fx.send(player.character_id, SCCountTotalMailPacket { count });
}

/// `CharacterMails` mailbox-list classification for one mail. `None` = neither sender nor
/// receiver is this character (skipped by `OpenMailbox`).
pub(crate) fn mailbox_list_entry(
    self_id: u32,
    sender_id: u32,
    receiver_id: u32,
    mail_type: u8,
) -> Option<(bool, MailBoxListKind)> {
    let kind = if sender_id == self_id {
        MailBoxListKind::Outbox
    } else if matches!(mail_type, mail_type::CHARGED | mail_type::PROMOTION) {
        MailBoxListKind::Commercial
    } else if matches!(mail_type, mail_type::MIA_RECV | mail_type::MIA_SEND) {
        MailBoxListKind::Mia
    } else {
        MailBoxListKind::Inbox
    };
    if sender_id == self_id && receiver_id == self_id {
        Some((false, MailBoxListKind::Inbox))
    } else if sender_id == self_id {
        Some((true, kind))
    } else if receiver_id == self_id {
        Some((false, kind))
    } else {
        None
    }
}

fn send_next_mail_list(
    fx: &mut ItemFxList,
    char_id: u32,
    unread: CountUnreadMail,
    queue: &mut MailboxListQueue,
) {
    if let Some(entry) = queue.entries.pop_front() {
        queue.end_kind = entry.kind;
        if entry.kind == MailBoxListKind::Commercial {
            // 3.5 `b646736`: the Commercial tab needs the cached body before its header.
            fx.send(
                char_id,
                SCMailBodyPacket {
                    is_prepare: true,
                    is_sent: entry.is_sent,
                    body: entry.body,
                    is_open_date_modified: true,
                    count: unread,
                },
            );
        }
        fx.send(
            char_id,
            SCMailListPacket {
                is_sent: entry.is_sent,
                mails: vec![entry.header],
                list_kind: entry.kind,
            },
        );
    } else {
        fx.send(
            char_id,
            SCMailListEndPacket {
                list_kind: queue.end_kind,
                unread,
            },
        );
    }
}

/// `OpenMailbox(startIdx = 1)` (3.5.0.3: one header per packet, continued by
/// `CSListMailContinuePacket`).
pub fn open_mailbox(txn: &mut ItemTxn<'_>, player: &PlayerRef, start_idx: u32) {
    let self_id = player.character_id;
    let ids = mail::get_current_mail_list(txn, self_id);
    let server = txn.server;
    let mails = &server.systems.economy.mail;
    let mut entries: Vec<(i64, MailboxListEntry)> = Vec::new();
    for id in ids {
        let Some(m) = mails.get_mail_by_id(id) else {
            continue;
        };
        let Some((is_sent, kind)) = mailbox_list_entry(
            self_id,
            m.header.sender_id,
            m.header.receiver_id,
            m.mail_type,
        ) else {
            continue;
        };
        entries.push((
            id,
            MailboxListEntry {
                header: m.header_wire(),
                body: m.body_wire(server),
                is_sent,
                kind,
            },
        ));
    }
    entries.sort_by_key(|(id, _)| *id);
    let skip = (u64::from(start_idx).saturating_sub(1)).min(entries.len() as u64) as usize;
    let end_kind = entries
        .get(skip)
        .map_or(MailBoxListKind::Inbox, |(_, entry)| entry.kind);
    let queued = entries.into_iter().skip(skip).map(|(_, entry)| entry);
    let unread = player.data().unread_mail;
    let mut lists = txn.server.systems.economy.mail.mailbox_lists();
    let queue = lists.entry(self_id).or_default();
    queue.entries = queued.collect();
    queue.end_kind = end_kind;
    send_next_mail_list(&mut txn.env.fx, self_id, unread, queue);
}

/// `ContinueMailbox()`: drain one queued mailbox-list header or send the terminator.
pub fn continue_mailbox(txn: &mut ItemTxn<'_>, player: &PlayerRef) {
    let char_id = player.character_id;
    let unread = player.data().unread_mail;
    let mut lists = txn.server.systems.economy.mail.mailbox_lists();
    let queue = lists.entry(char_id).or_default();
    send_next_mail_list(&mut txn.env.fx, char_id, unread, queue);
}

/// `ReadMail(isSent, id)`.
pub fn read_mail(txn: &mut ItemTxn<'_>, player: &PlayerRef, is_sent: bool, id: i64) {
    let server = txn.server;
    let mails = &server.systems.economy.mail;
    let Some(m) = mails.get_mail_by_id(id) else {
        return;
    };
    let owner = if is_sent {
        m.header.sender_id
    } else {
        m.header.receiver_id
    };
    if owner != player.character_id {
        return;
    }
    let time = mail::now();
    if mail::expire_mail_at(txn, id, time) {
        return;
    }
    let mut st = mails.state();
    let Some(m) = st.all.get_mut(id) else { return };
    if !is_sent && (!m.is_delivered || m.body.recv_date > time) {
        return;
    }
    if !is_sent && m.mark_received_read(&mut txn.env.fx, time) {
        player.data().unread_mail.mark_read(m.mail_type);
    }
    let count = player.data().unread_mail;
    let body = m.body_wire(server);
    let status = m.header.status;
    drop(st);
    let cid = player.character_id;
    txn.env.fx.send(
        cid,
        SCMailBodyPacket {
            is_prepare: false,
            is_sent,
            body,
            is_open_date_modified: true,
            count,
        },
    );
    txn.env.fx.send(
        cid,
        SCMailStatusUpdatedPacket {
            is_sent,
            mail_id: id,
            status,
        },
    );
    send_unread_mail_count(&mut txn.env.fx, player);
}

fn sanitize_player_letter(value: &str) -> String {
    value
        .chars()
        .map(|ch| {
            if ch.len_utf8() == 4 || (ch.is_control() && ch != '\n') {
                '?'
            } else {
                ch
            }
        })
        .collect()
}

/// `SendMailToPlayer(mailType, receiverName, title, text, attachments, money0, money1, money2,
/// extra, itemSlots)`.
#[allow(clippy::too_many_arguments)]
pub fn send_mail_to_player(
    txn: &mut ItemTxn<'_>,
    player: &PlayerRef,
    mail_type: u8,
    receiver_name: &str,
    title: &str,
    text: &str,
    attachments: u8,
    money0: i32,
    money1: i32,
    money2: i32,
    extra: i64,
    item_slots: &[(u8, u8)],
) -> u8 {
    let server = txn.server;
    // Level gate the client is told about (`SCLevelRestrictionConfigPacket.mail = 10`).
    if player.data().unit.level < mail::MAIL_MIN_SEND_LEVEL {
        return mail_result::LEVEL_TOO_LOW;
    }
    if money0 < 0 || money1 != 0 || money2 != 0 {
        return mail_result::INVALID_LETTER_FORMAT;
    }
    if item_slots.len() > MAX_MAIL_ATTACHMENTS {
        return mail_result::INCORRECT_ITEM_INFORMATION;
    }
    if !matches!(
        mail_type,
        mail_type::NORMAL | mail_type::EXPRESS | mail_type::REGISTERED
    ) {
        return mail_result::INVALID_LETTER_FORMAT;
    }
    if title.encode_utf16().count() > 128 {
        tracing::debug!("SendMail refused an oversized subject");
        return mail_result::SUBJECT_LENGTH_LIMITED;
    }
    if text.encode_utf16().count() > 4096 {
        tracing::debug!("SendMail refused an oversized body");
        return mail_result::TEXT_LENGTH_LIMITED;
    }
    if receiver_name.trim().is_empty() {
        return mail_result::UNABLE_TO_FIND_RECIPIENT;
    }
    let receiver_id = server.names.get_character_id(receiver_name);
    if receiver_id == 0 {
        return mail_result::UNABLE_TO_FIND_RECIPIENT;
    }

    // Player sends are serialized by the ItemTxn operation lock. Check before taking
    // fees or attachments. System-generated mail does not pass through this function.
    const MAX_PLAYER_MAILS: usize = 500;
    let full = server
        .systems
        .economy
        .mail
        .state()
        .all
        .iter()
        .filter(|(_, mail)| {
            mail.header.receiver_id == receiver_id
                && mail.header.sender_id != 0
                && mail.is_normal_mail()
        })
        .take(MAX_PLAYER_MAILS)
        .count()
        == MAX_PLAYER_MAILS;
    if full {
        tracing::debug!(receiver_id, "Player mail limit reached");
        return mail_result::MAIL_ERROR_OCCURRED;
    }

    let inv = Inv::of(player);
    let mut seen = std::collections::HashSet::new();
    for &(st, slot) in item_slots {
        if st == slot_type::NONE {
            continue;
        }
        let Some(item) = inv.item_at(st, slot) else {
            return mail_result::INVALID_SLOT;
        };
        if st != slot_type::INVENTORY || item.count <= 0 || !seen.insert(item.id) {
            return mail_result::INVALID_SLOT;
        }
        if item.flags & crate::models::item::ITEM_FLAG_SOUL_BOUND != 0 {
            return mail_result::BOUND_ITEM;
        }
        if super::item_security::is_locked(&item) {
            return mail_result::ITEM_LOCKED;
        }
    }

    let title = sanitize_player_letter(title);
    let text = sanitize_player_letter(text);
    // `MAIL_REPETITION`: three identical mails in a row are allowed, the fourth is not. The
    // key is (receiver, title, body); empty-body item-only mails have no text to compare and
    // are never refused. Recorded only after the mail is stored below, so failed validations
    // do not consume a try.
    if server.systems.economy.mail.would_repeat_send(
        player.character_id,
        receiver_id,
        &title,
        &text,
    ) {
        return mail_result::SENT_SAME_MAIL_TOO_MANY_TIMES;
    }

    let mut mail = MailPlayerToPlayer::new(server, player, receiver_name);
    let now = mail::now();
    mail.mail.mail_type = mail_type;
    mail.mail.title = title.to_string();
    mail.mail.header.attachments = attachments;
    mail.mail.header.extra = extra;
    mail.mail.body.text = text.to_string();
    mail.mail.body.send_date = now;
    mail.mail.body.recv_date = now;

    mail.mail.attach_money(money0, money1, money2);

    // First verify source items, and add them to the attachments of body
    if !mail.prepare_attachment_items(item_slots) {
        return mail_result::INVALID_SLOT;
    }

    // With attachments in place, we can calculate the send fee
    let mail_fee = mail.get_mail_fee();
    let Some(total_cost) = mail_fee.checked_add(money0) else {
        return mail_result::INSUFFICIENT_COINS;
    };
    if i64::from(total_cost) > player.data().money {
        return mail_result::INSUFFICIENT_COINS;
    }

    if !mail.finalize_attachments(txn) {
        return mail_result::INVALID_SLOT; // Should never fail at this point
    }

    // Add delay if not a normal snail mail
    if mail_type == mail_type::NORMAL {
        mail.mail.body.recv_date = mail::now() + NORMAL_MAIL_DELAY_SECS;
    }

    // Send it
    let Some(id) = mail::send_mail(txn, mail.mail) else {
        return mail_result::MAIL_ERROR_OCCURRED;
    };
    server
        .systems
        .economy
        .mail
        .record_send(player.character_id, receiver_id, &title, &text);
    let Some(header) = server
        .systems
        .economy
        .mail
        .get_mail_by_id(id)
        .map(|m| m.header_wire())
    else {
        return mail_result::MAIL_ERROR_OCCURRED;
    };
    txn.env.fx.send(
        player.character_id,
        SCMailSentPacket {
            mail: header,
            count: player.data().unread_mail,
            items: item_slots.to_vec(),
        },
    );
    // Take the fee
    inventory::subtract_money(
        &mut txn.out(),
        player,
        slot_type::INVENTORY,
        total_cost,
        task_type::DEPOSIT_MONEY,
    );
    mail_result::SUCCESS
}

/// `GameException("GetAttachmentFailedAddToBag")`: an attachment could not be moved to the bag
/// after the free space check.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GetAttachmentFailedAddToBag;

/// `GetAttached(mailId, takeMoney, takeItems, takeAllSelected, specifiedItemId)`. `Err` where the
/// C# throws `GameException("GetAttachmentFailedAddToBag")` (the packet handler stops there).
pub fn get_attached(
    txn: &mut ItemTxn<'_>,
    player: &PlayerRef,
    mail_id: i64,
    mut take_money: bool,
    take_items: bool,
    take_all_selected: bool,
    specified_item_id: u64,
) -> Result<bool, GetAttachmentFailedAddToBag> {
    let server = txn.server;
    let mails = &server.systems.economy.mail;
    let mut res = true;
    let Some(this_mail) = mails.get_mail_by_id(mail_id) else {
        return Ok(res);
    };
    let cid = player.character_id;
    if this_mail.header.receiver_id != cid {
        return Ok(false);
    }
    if mail::expire_mail_at(txn, mail_id, mail::now()) {
        return Ok(false);
    }
    if !this_mail.is_delivered || this_mail.body.recv_date > mail::now() {
        return Ok(false);
    }
    let mut took_money = false;
    let mut item_move_failed = false;
    if this_mail.mail_type == mail_type::AUC_OFF_SUCCESS
        && this_mail.body.copper_coins > 0
        && take_money
        && !inventory::try_spend_labor(&mut txn.out(), server, player, 1, ACTABILITY_COMMERCE)
    {
        inventory::send_error_message_to(
            &mut txn.out(),
            player,
            error_message::NOT_ENOUGH_LABOR_POWER,
        );
        take_money = false;
    }
    if this_mail.body.copper_coins > 0
        && take_money
        && inventory::change_money_at(
            &mut txn.out(),
            player,
            slot_type::INVENTORY,
            this_mail.body.copper_coins,
            task_type::DEPOSIT_MONEY,
        )
    {
        mails.with_mail_mut(mail_id, |m| {
            m.body.copper_coins = 0;
            m.is_dirty = true;
            m.header.attachments = m.header.attachments.saturating_sub(1);
        });
        took_money = true;
    }

    let mut item_slot_list = Vec::new();
    // Check if items need to be taken, and add them to a list
    if take_items {
        let inv = Inv::of(player);
        let bag = inv.bag();
        let data = &server.game_data.items;
        let mut to_remove = Vec::new();
        for item_id in &this_mail.body.attachments {
            // if not our specified item, skip this slot
            if specified_item_id > 0 && *item_id != specified_item_id {
                continue;
            }
            // Sanity-check
            if to_remove.contains(item_id) {
                continue;
            }
            let Some((escrow, mut attachment)) =
                server.items.escrowed_item(cid, slot_type::MAIL, *item_id)
            else {
                tracing::warn!(mail_id, item_id, "Discarding stale mail attachment");
                to_remove.push(*item_id);
                continue;
            };
            // An auction delivery whose item expired before it was taken must not enter the
            // bag. The settlement guard refunds a lot that expired before settlement; this
            // covers a delivery persisted before that guard or an item that expired while the
            // mail waited. The price is not stored on the delivery mail, so no refund here.
            if this_mail.mail_type == mail_type::AUC_BID_WIN
                && crate::systems::economy::item_timers::expired_at(&attachment, mail::now())
            {
                tracing::warn!(
                    "GetAttached: auction item {item_id} of mail {mail_id} expired; deleting it instead of delivering"
                );
                // The same notification an expired bag item gets from the item timers.
                txn.env
                    .fx
                    .push(expire_item(&mut attachment).with_owner(player.character_id));
                escrow
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner)
                    .remove_item(attachment.id);
                server.items.release_id(attachment.id, &server.ids.item);
                to_remove.push(*item_id);
                continue;
            }
            let money = player.data().money;
            let max_count = data
                .template(attachment.template_id)
                .map_or(0, |t| t.max_count);
            // Free Space Check: `move_item_from` moves the attachment into either a single
            // matching stack with enough headroom or a free slot, so `space_left_for_item`
            // spread across multiple partial stacks without a free slot cannot accept it.
            let (stack_slot, fits) = {
                let b = bag
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                let stack_slot = if max_count <= 1 {
                    None
                } else if attachment.template_id == ITEM_COINS {
                    (attachment.count <= max_count - attachment.count).then_some(attachment.slot)
                } else {
                    b.items
                        .iter()
                        .find(|i| {
                            i.template_id == attachment.template_id
                                && i.grade == attachment.grade
                                && attachment.count <= max_count - i.count
                        })
                        .map(|i| i.slot)
                };
                let fits = (stack_slot.is_some() || b.free_slot_count() > 0)
                    && b.space_left_for_item(&attachment, data, money) >= attachment.count;
                (stack_slot, fits)
            };
            if fits {
                let location = ItemIdAndLocation {
                    id: attachment.id,
                    slot_type: attachment.slot_type,
                    slot: attachment.slot as u8,
                };
                // Move item to player inventory
                let moved = {
                    let (mut bag, escrow) = inventory::lock_pair(&bag, &escrow);
                    escrow.is_some_and(|mut escrow| {
                        bag.move_item_from(
                            &mut escrow,
                            task_type::MAIL,
                            attachment.id,
                            stack_slot.unwrap_or(-1),
                            data,
                            &mut txn.env.fx,
                        )
                    })
                };
                if moved {
                    item_slot_list.push(location);
                    to_remove.push(attachment.id);
                } else {
                    // Should technically never fail because of previous free slot check
                    tracing::error!("GetAttachmentFailedAddToBag");
                    item_move_failed = true;
                    break;
                }
            } else {
                // Bag Full
                inventory::send_error_message_to(&mut txn.out(), player, error_message::BAG_FULL);
                res = false;
            }
        }
        // Removed those marked to be taken
        mails.with_mail_mut(mail_id, |m| {
            if !to_remove.is_empty() {
                m.body.attachments.retain(|id| !to_remove.contains(id));
                m.header.attachments = m.get_total_attachment_count();
                m.is_dirty = true;
            }
        });
    }

    // Send attachments taken packets (if needed)
    if took_money {
        txn.env.fx.send(
            cid,
            SCAttachmentTakenPacket {
                mail_id,
                money: true,
                aa_point: false,
                take_sequentially: take_all_selected,
                items: Vec::new(),
            },
        );
        mails.with_mail_mut(mail_id, |m| m.is_dirty = true);
    }
    // Items: one packet per item (ZeromusXYZ: fixes partial deliveries)
    for slot in &item_slot_list {
        txn.env.fx.send(
            cid,
            SCAttachmentTakenPacket {
                mail_id,
                money: take_money,
                aa_point: false,
                take_sequentially: take_all_selected,
                items: vec![*slot],
            },
        );
        mails.with_mail_mut(mail_id, |m| m.is_dirty = true);
    }

    // Mark mail as read in case we took at least one item from it, and refresh `open_date` when
    // the final attachment/money is claimed from an already-read letter (`#323`) so the 5-day
    // empty-letter retention window starts at claim time rather than expiring immediately.
    let now = mail::now();
    let claimed = took_money || !item_slot_list.is_empty();
    let mark_read = mails
        .with_mail_mut(mail_id, |m| {
            if !claimed {
                return None;
            }
            if m.mark_received_read(&mut txn.env.fx, now) {
                Some(m.mail_type)
            } else {
                if !m.has_unclaimed_attachments() && now > m.open_date {
                    m.open_date = now;
                    m.is_dirty = true;
                }
                None
            }
        })
        .flatten();
    if let Some(mt) = mark_read {
        player.data().unread_mail.mark_read(mt);
        txn.env.fx.send(
            cid,
            SCMailStatusUpdatedPacket {
                is_sent: false,
                mail_id,
                status: mail_status::READ,
            },
        );
        send_unread_mail_count(&mut txn.env.fx, player);
    }
    if item_move_failed {
        Err(GetAttachmentFailedAddToBag)
    } else {
        Ok(res)
    }
}

/// `DeleteMail(id, isSent)`: only the receiver may delete received mail.
pub fn delete_mail(txn: &mut ItemTxn<'_>, player: &PlayerRef, id: i64, is_sent: bool) {
    if !is_sent
        && txn
            .server
            .systems
            .economy
            .mail
            .get_mail_by_id(id)
            .is_some_and(|m| m.header.receiver_id == player.character_id)
        && mail::expire_mail_at(txn, id, mail::now())
    {
        return;
    }
    let server = txn.server;
    let mails = &server.systems.economy.mail;
    let mut st = mails.state();
    let Some(m) = st.all.get(id) else { return };
    if is_sent
        || m.header.receiver_id != player.character_id
        || m.header.attachments > 0
        || !m.is_delivered
        || m.body.recv_date > mail::now()
    {
        return;
    }
    let modified = m.header.status != mail_status::READ;
    if modified {
        player.data().unread_mail.update_received(m.mail_type, -1);
    }
    let count = player.data().unread_mail;
    txn.env.fx.send(
        player.character_id,
        SCMailDeletedPacket {
            is_sent,
            mail_id: id,
            is_unread_mail_count_modified: modified,
            count,
        },
    );
    m.notify_sent_copy_removed(&mut txn.env.fx);
    mail::delete_mail_in(server, &mut st, id);
}

/// Return an unopened player mail without copying its attachments or charging postage again.
pub fn return_mail(txn: &mut ItemTxn<'_>, player: &PlayerRef, id: i64) {
    let server = txn.server;
    let Some(this_mail) = server.systems.economy.mail.get_mail_by_id(id) else {
        return;
    };
    if this_mail.header.receiver_id != player.character_id {
        return;
    }
    if mail::expire_mail_at(txn, id, mail::now()) {
        return;
    }
    if !this_mail.is_delivered || this_mail.body.recv_date > mail::now() {
        return;
    }
    mail::return_to_sender(txn, id);
}
