//! Port of `Core/Managers/World/StreamManager` (+ the stream-server state that hangs off it).
//!
//! * Ticket map: `AddToken` (from `EnterWorldManager.Login`), `RemoveToken` (game disconnect) and
//!   `Login` (stream `CTJoinPacket`). Deviation: the join token is a random per-connection ticket
//!   (`X2EnterWorldResponsePacket.token`), not the sequential game connection id, so a stream
//!   peer cannot guess or break another player's session.
//! * `RequestCell` / `ContinueCell` (doodad streaming) live in [`crate::stream::cells`], because
//!   they need the per-connection request table.
//! * The stream connection table, the [`UccManager`] and the [`StreamWorld`] hook are owned here
//!   so `GameServer` (which only constructs `StreamManager::default()`) carries all stream state.

use std::collections::HashMap;
use std::sync::{Arc, Mutex, RwLock};

use crate::managers::enter_world::EnterWorldThrottle;
use crate::stream::connection::{StreamConnectionHandle, StreamConnectionTable};
use crate::stream::s2c::TCJoinResponsePacket;
use crate::stream::ucc::UccManager;
use crate::stream::world::{NullStreamWorld, StreamWorld};

/// Result of [`StreamManager::login`] (`TCJoinResponsePacket` value).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinResult {
    /// Response `0`; `game_connection_id` is the game connection the ticket belongs to.
    Accepted { game_connection_id: u32 },
    /// Response `1`.
    Rejected,
}

impl JoinResult {
    pub fn response(self) -> u8 {
        match self {
            JoinResult::Accepted { .. } => 0,
            JoinResult::Rejected => 1,
        }
    }
}

/// What a stream join ticket stands for.
#[derive(Debug)]
struct Ticket {
    account_id: u32,
    connection_id: u32,
    joined: Option<StreamConnectionHandle>,
}

/// The live join tickets: ticket -> owner, and game connection id -> ticket.
#[derive(Debug, Default)]
struct Tickets {
    by_ticket: HashMap<u32, Ticket>,
    by_connection: HashMap<u32, u32>,
}

pub struct StreamManager {
    /// Join tickets handed out in `X2EnterWorldResponsePacket`.
    tickets: Mutex<Tickets>,
    /// `StreamConnectionTable`.
    pub connections: StreamConnectionTable,
    pub(crate) join_throttle: EnterWorldThrottle,
    /// `UccManager`.
    pub ucc: UccManager,
    /// World / character / item lookups the stream packets need (see [`StreamWorld`]).
    world: RwLock<Arc<dyn StreamWorld>>,
}

impl Default for StreamManager {
    fn default() -> Self {
        Self {
            tickets: Mutex::new(Tickets::default()),
            connections: StreamConnectionTable::default(),
            join_throttle: EnterWorldThrottle::default(),
            ucc: UccManager::default(),
            world: RwLock::new(Arc::new(NullStreamWorld)),
        }
    }
}

impl std::fmt::Debug for StreamManager {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamManager")
            .field("tickets", &self.tickets().by_ticket.len())
            .field("connections", &self.connections.len())
            .finish_non_exhaustive()
    }
}

impl StreamManager {
    fn tickets(&self) -> std::sync::MutexGuard<'_, Tickets> {
        self.tickets
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
    }

    /// `AddToken(accountId, connectionId)`: issues the join ticket of a game connection, a random
    /// nonzero u32 that no live ticket uses (same source as `GameServer::new_reconnect_token`).
    /// C# uses `Dictionary.Add`, which throws when the same connection enters twice; `None` is
    /// returned in that case (nothing changes) so the caller can fail the packet like the C#
    /// exception does.
    pub fn add_token(&self, account_id: u32, connection_id: u32) -> Option<u32> {
        let mut tickets = self.tickets();
        if tickets.by_connection.contains_key(&connection_id) {
            return None;
        }
        let ticket = loop {
            let ticket = rand::random::<u32>();
            if ticket != 0 && !tickets.by_ticket.contains_key(&ticket) {
                break ticket;
            }
        };
        Self::insert(&mut tickets, ticket, account_id, connection_id);
        Some(ticket)
    }

    /// [`Self::add_token`] with a chosen ticket (tests).
    #[cfg(test)]
    pub fn add_token_with_ticket(&self, account_id: u32, connection_id: u32, ticket: u32) -> bool {
        let mut tickets = self.tickets();
        if tickets.by_connection.contains_key(&connection_id)
            || tickets.by_ticket.contains_key(&ticket)
        {
            return false;
        }
        Self::insert(&mut tickets, ticket, account_id, connection_id);
        true
    }

    fn insert(tickets: &mut Tickets, ticket: u32, account_id: u32, connection_id: u32) {
        tickets.by_ticket.insert(
            ticket,
            Ticket {
                account_id,
                connection_id,
                joined: None,
            },
        );
        tickets.by_connection.insert(connection_id, ticket);
    }

    /// Drops the ticket of a game connection (its disconnect).
    pub fn remove_token(&self, connection_id: u32) {
        let mut tickets = self.tickets();
        if let Some(ticket) = tickets.by_connection.remove(&connection_id) {
            if let Some(handle) = tickets.by_ticket.remove(&ticket).and_then(|t| t.joined) {
                handle.close();
            }
        }
    }

    /// `GameConnection.CloseStream(abort: true)` for `LeaveWorldTargetType.CharacterSelect`:
    /// tells the bound stream client `TCJoinResponsePacket(1)`, lets the writer flush it and then
    /// aborts the stream socket with a TCP RST. The join ticket stays valid, so the client can
    /// open a new stream and `CTJoin` with the same cookie on this game connection.
    pub fn close_stream(&self, connection_id: u32) {
        let handle = {
            let mut tickets = self.tickets();
            let Some(ticket) = tickets.by_connection.get(&connection_id).copied() else {
                return;
            };
            tickets
                .by_ticket
                .get_mut(&ticket)
                .and_then(|t| t.joined.take())
        };
        if let Some(handle) = handle {
            handle.send_and_abort(TCJoinResponsePacket { response: 1 });
        }
    }

    /// Releases the handle only if this disconnect still owns the ticket's stream.
    pub(crate) fn stream_disconnected(&self, ticket: u32, stream_id: u32) {
        if let Some(ticket) = self.tickets().by_ticket.get_mut(&ticket) {
            if ticket
                .joined
                .as_ref()
                .is_some_and(|handle| handle.id == stream_id)
            {
                ticket.joined = None;
            }
        }
    }

    /// The account a ticket was issued for.
    pub fn account_for(&self, ticket: u32) -> Option<u32> {
        self.tickets().by_ticket.get(&ticket).map(|t| t.account_id)
    }

    /// The ticket issued to a game connection.
    pub fn ticket_for(&self, connection_id: u32) -> Option<u32> {
        self.tickets().by_connection.get(&connection_id).copied()
    }

    /// `StreamManager.Login(connection, accountId, token)` minus the packet send.
    ///
    /// * known ticket, matching account -> accepted (the ticket is kept, so it can be reused);
    /// * known ticket, other account -> rejected. Deviation: the C# removed the token then; with
    ///   it any stream peer could break another player's session;
    /// * unknown ticket -> rejected.
    pub fn login(
        &self,
        account_id: u32,
        ticket: u32,
        handle: StreamConnectionHandle,
    ) -> JoinResult {
        let mut tickets = self.tickets();
        if handle.revoked.is_cancelled() {
            return JoinResult::Rejected;
        }
        let Some(owner) = tickets
            .by_ticket
            .get_mut(&ticket)
            .filter(|t| t.account_id == account_id)
        else {
            return JoinResult::Rejected;
        };
        let id = handle.id;
        if let Some(previous) = owner.joined.replace(handle) {
            if previous.id != id {
                previous.close();
            }
        }
        JoinResult::Accepted {
            game_connection_id: owner.connection_id,
        }
    }

    /// Current world hook.
    pub fn world(&self) -> Arc<dyn StreamWorld> {
        self.world
            .read()
            .unwrap_or_else(std::sync::PoisonError::into_inner)
            .clone()
    }

    /// Replaces the world hook (to be called once the world / character / item managers exist).
    pub fn set_world(&self, world: Arc<dyn StreamWorld>) {
        *self
            .world
            .write()
            .unwrap_or_else(std::sync::PoisonError::into_inner) = world;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn close_stream_sends_join_reject_and_keeps_the_ticket_reusable() {
        use crate::stream::connection::StreamCommand;
        use crate::stream::opcodes::tc;

        let m = StreamManager::default();
        let ticket = m.add_token(1000, 7).expect("ticket");
        let (old_out, _old_out_rx) = tokio::sync::mpsc::unbounded_channel();
        let (old_cmd, mut old_cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let (_old_conn, old_handle) = crate::stream::connection::StreamConnection::new(
            1,
            "127.0.0.1:1234".parse().unwrap(),
            old_out,
            old_cmd,
        );
        assert_eq!(
            m.login(1000, ticket, old_handle),
            JoinResult::Accepted {
                game_connection_id: 7
            }
        );

        m.close_stream(7);
        match old_cmd_rx.try_recv().expect("stream close command") {
            StreamCommand::SendAndAbort(packet) => {
                assert_eq!(packet.opcode(), tc::TC_JOIN_RESPONSE);
                assert_eq!(packet.name(), "TCJoinResponsePacket");
            }
            other => panic!("unexpected stream command: {other:?}"),
        }

        // The ticket still accepts the lobby's new stream on the same game connection.
        let (new_out, _new_out_rx) = tokio::sync::mpsc::unbounded_channel();
        let (new_cmd, _new_cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let (new_conn, new_handle) = crate::stream::connection::StreamConnection::new(
            2,
            "127.0.0.1:1234".parse().unwrap(),
            new_out,
            new_cmd,
        );
        assert_eq!(
            m.login(1000, ticket, new_handle),
            JoinResult::Accepted {
                game_connection_id: 7
            }
        );
        // The old stream's delayed disconnect cleanup must not unbind the new one.
        m.stream_disconnected(ticket, 1);
        assert!(!new_conn.is_closing());
        m.remove_token(7);
        assert!(new_conn.is_closing());
    }

    #[test]
    fn token_flow() {
        let m = StreamManager::default();
        let (out, _out_rx) = tokio::sync::mpsc::unbounded_channel();
        let (cmd, _cmd_rx) = tokio::sync::mpsc::unbounded_channel();
        let (_, handle) = crate::stream::connection::StreamConnection::new(
            1,
            "127.0.0.1:1234".parse().unwrap(),
            out,
            cmd,
        );
        let ticket = m.add_token(1000, 7).expect("first ticket");
        assert_ne!(ticket, 0);
        // A connection gets one ticket.
        assert_eq!(m.add_token(1001, 7), None);
        assert_eq!(m.ticket_for(7), Some(ticket));
        assert_eq!(m.account_for(ticket), Some(1000));
        assert_eq!(
            m.login(1000, ticket, handle.clone()),
            JoinResult::Accepted {
                game_connection_id: 7
            }
        );
        // The ticket survives a successful join.
        assert_eq!(m.login(1000, ticket, handle.clone()).response(), 0);
        // The game connection id is not a ticket.
        assert_eq!(m.login(1000, 7, handle.clone()), JoinResult::Rejected);
        // Wrong account: rejected, and the owner's ticket stays usable.
        assert_eq!(m.login(999, ticket, handle.clone()), JoinResult::Rejected);
        assert_eq!(m.account_for(ticket), Some(1000));
        assert_eq!(m.login(1000, ticket, handle.clone()).response(), 0);
        // Removed with the game connection.
        m.remove_token(7);
        assert_eq!(m.login(1000, ticket, handle.clone()), JoinResult::Rejected);
        assert_eq!(m.ticket_for(7), None);
        let other = m.add_token(5, 9).unwrap();
        assert_ne!(other, ticket);
        m.remove_token(9);
        assert_eq!(m.login(5, other, handle).response(), 1);
    }
}
