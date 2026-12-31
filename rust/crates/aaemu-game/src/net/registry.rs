//! Packet registry: port of `GameProtocolHandler._packets` / `GameNetwork.RegisterPacket`,
//! keyed by `(level, opcode)`.

use std::collections::HashMap;
use std::time::Duration;

use aaemu_commons::PacketStream;
use futures::future::BoxFuture;

use crate::error::Result;
use crate::net::connection::GameConnection;
use crate::net::packet::{LEVEL_ENCRYPTED, LEVEL_PLAIN};
use crate::opcodes::cs;
use crate::server::GameServer;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum LimitPolicy {
    Always,
    Interaction,
    InteractionAudit,
}

/// Minimum interval between sustained sends, initial burst allowance, and enforcement policy.
fn opcode_limit(level: u8, opcode: u16) -> Option<(Duration, u32, LimitPolicy)> {
    // 3.5 C->S packets are level 5; level 1 still carries the lobby packets. Proxy frames
    // (level 2) are not rate-limited here.
    if level != LEVEL_PLAIN && level != LEVEL_ENCRYPTED {
        return None;
    }
    let (interval_ms, burst) = match opcode {
        cs::CSDeleteCharacterPacket => (2000, 3),
        cs::CSCreateCharacterPacket => (2000, 2),
        cs::CSAddFriendPacket | cs::CSDeleteFriendPacket => (500, 5),
        cs::CSActiveWeaponChangedPacket => (250, 8),
        cs::CSBroadcastVisualOptionPacket => (500, 4),
        cs::CSChangeAppellationPacket => (1000, 3),
        cs::CSIdleStatusPacket => (500, 4),
        cs::CSChangeHouseNamePacket => (5000, 2),
        cs::CSAuctionSearchPacket => (500, 4),
        cs::CSSendMailPacket => (1000, 3),
        cs::CSICSMoneyRequestPacket => (1000, 3),
        cs::CSICSBuyGoodPacket | cs::CSPremiumServiceBuyPacket => (1000, 2),
        cs::CSUpgradeExpertLimitPacket => (1000, 3),
        cs::CSSaveUIDataPacket => (250, 16),
        _ => return interaction_opcode_limit(opcode),
    };
    Some((
        Duration::from_millis(interval_ms),
        burst,
        LimitPolicy::Always,
    ))
}

/// Interaction requests use menu actions, dialog replies or placement clicks. The area
/// invitation has a verified 30 s client cooldown; other rates are provisional.
fn interaction_opcode_limit(opcode: u16) -> Option<(Duration, u32, LimitPolicy)> {
    let (interval_ms, burst) = match opcode {
        cs::CSInviteToTeamPacket
        | cs::CSCanStartTradePacket
        | cs::CSChallengeDuelPacket
        | cs::CSInviteToExpeditionPacket
        | cs::CSFamilyInviteMemberPacket
        | cs::CSFactionImmigrationInvitePacket
        | cs::CSReportCrimePacket => (1000, 6),
        cs::CSReplyToJoinTeamPacket
        | cs::CSStartTradePacket
        | cs::CSCannotStartTradePacket
        | cs::CSStartDuelPacket
        | cs::CSReplyExpeditionInvitationPacket
        | cs::CSFamilyReplyInvitationPacket
        | cs::CSFactionImmigrationInviteReplyPacket
        | cs::CSJoinTrialAudiencePacket
        | cs::CSLeaveTrialAudiencePacket
        | cs::CSRequestJuryWaitingNumberPacket
        | cs::CSNaviOpenBountyPacket
        | cs::CSSendBountyUpdatePacket => (500, 6),
        cs::CSFactionImmigrateToOriginPacket
        | cs::CSFactionKickToOriginPacket
        | cs::CSFactionDeclareHostilePacket
        | cs::CSDominionUpdateNationalTaxRatePacket
        | cs::CSUpdateDominionTaxRatePacket
        | cs::CSCreateExpeditionPacket
        | cs::CSRenameExpeditionPacket
        | cs::CSChangeExpeditionRolePolicyPacket
        | cs::CSChangeExpeditionMemberRolePacket
        | cs::CSChangeExpeditionOwnerPacket
        | cs::CSDismissExpeditionPacket
        | cs::CSLeaveExpeditionPacket
        | cs::CSKickFromExpeditionPacket
        | cs::CSFamilyLeavePacket
        | cs::CSFamilyKickPacket
        | cs::CSFamilyChangeTitlePacket
        | cs::CSFamilyChangeOwnerPacket
        | cs::CSConvertToRaidTeamPacket
        | cs::CSReplyImprisonOrTrialPacket
        | cs::CSSkipFinalStatementPacket
        | cs::CSReplyInviteJuryPacket
        | cs::CSJurySummonedPacket
        | cs::CSJuryEndTestimonyPacket
        | cs::CSCancelTrialPacket
        | cs::CSJuryVerdictPacket
        | cs::CSRequestSetBountyMoneyPacket
        | cs::CSCreateShipyardPacket
        | cs::CSChangeMateNamePacket
        | cs::CSChangeSlaveNamePacket
        | cs::CSFactionIssuanceOfMobilizationOrderPacket
        | cs::CSFactionMobilizationOrderPacket => (1000, 4),
        cs::CSSpawnSlavePacket
        | cs::CSDespawnSlavePacket
        | cs::CSCreateDoodadPacket
        | cs::CSRemoveMatePacket => (500, 8),
        cs::CSInviteAreaToTeamPacket => {
            return Some((Duration::from_secs(1), 5, LimitPolicy::Interaction));
        }
        _ => return None,
    };
    Some((
        Duration::from_millis(interval_ms),
        burst,
        LimitPolicy::InteractionAudit,
    ))
}

/// Type-erased handler: reads the packet body and runs its behaviour (`Read` + `Execute`).
pub type HandlerFn =
    for<'a> fn(&'a GameServer, &'a mut GameConnection, PacketStream) -> BoxFuture<'a, Result<()>>;

/// A C->S packet: `Read` is [`ClientPacket::read`], the side effects are [`ClientPacket::handle`].
pub trait ClientPacket: Sized + Send + 'static {
    const NAME: &'static str;

    fn read(stream: &mut PacketStream) -> Result<Self>;

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>>;
}

fn dispatch<'a, P: ClientPacket>(
    server: &'a GameServer,
    conn: &'a mut GameConnection,
    mut stream: PacketStream,
) -> BoxFuture<'a, Result<()>> {
    match P::read(&mut stream) {
        Ok(packet) => {
            tracing::debug!("GamePacket: C->S {} conn={}", P::NAME, conn.id);
            packet.handle(server, conn)
        }
        Err(e) => {
            if conn.note_bad_packet() && conn.account_id() != 0 {
                tracing::error!("GamePacket: C->S {} failed to read: {e}", P::NAME);
            } else {
                tracing::debug!("GamePacket: C->S {} failed to read: {e}", P::NAME);
            }
            Box::pin(async move { Err(e) })
        }
    }
}

#[derive(Clone, Copy)]
pub struct Registration {
    pub name: &'static str,
    pub handler: HandlerFn,
    limit: Option<(Duration, u32, LimitPolicy)>,
}

impl Registration {
    pub(crate) fn allows(
        self,
        conn: &mut GameConnection,
        opcode: u16,
        enforce_interactions: impl FnOnce() -> bool,
    ) -> bool {
        let Some((interval, burst, policy)) = self.limit else {
            return true;
        };
        if conn.opcode_allows(opcode, interval, burst) {
            return true;
        }
        if policy != LimitPolicy::Always {
            if conn.account_access_level > 0
                || conn
                    .active_char
                    .as_ref()
                    .is_some_and(|p| p.data().access_level > 0)
            {
                return true;
            }
            if policy == LimitPolicy::InteractionAudit && !enforce_interactions() {
                tracing::debug!(target: "sus", conn = conn.id, packet = self.name, "Interaction packet rate exceeded");
                return true;
            }
        }
        tracing::debug!(conn = conn.id, packet = self.name, "Packet rate exceeded");
        false
    }
}

impl std::fmt::Debug for Registration {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.name)
    }
}

#[derive(Debug, Default)]
pub struct PacketRegistry {
    packets: HashMap<(u8, u16), Registration>,
    /// (level, opcode, replaced name, new name) of every registration that replaced another.
    duplicates: Vec<(u8, u16, &'static str, &'static str)>,
}

impl PacketRegistry {
    pub fn new() -> Self {
        Self::default()
    }

    /// `RegisterPacket(type, level, typeof(P))`. A later registration replaces an earlier one
    /// (C# `_packets[level][type] = classType`).
    pub fn register<P: ClientPacket>(&mut self, level: u8, opcode: u16) -> &mut Self {
        // `GameNetwork.RegisterPacket`: 0xFFF is the placeholder for packets without an
        // assigned client opcode, so the C# never registers it.
        if opcode == 0xfff {
            return self;
        }
        let old = self.packets.insert(
            (level, opcode),
            Registration {
                name: P::NAME,
                handler: dispatch::<P>,
                limit: opcode_limit(level, opcode),
            },
        );
        if let Some(old) = old {
            self.duplicates.push((level, opcode, old.name, P::NAME));
        }
        self
    }

    /// Registrations that replaced an earlier one (two modules claiming the same opcode is a
    /// porting mistake; `packets::tests::no_duplicate_registrations` guards against it).
    pub fn duplicates(&self) -> &[(u8, u16, &'static str, &'static str)] {
        &self.duplicates
    }

    pub fn get(&self, level: u8, opcode: u16) -> Option<Registration> {
        self.packets.get(&(level, opcode)).copied()
    }

    pub fn len(&self) -> usize {
        self.packets.len()
    }

    /// Every `((level, opcode), registration)` pair (unordered).
    pub fn iter(&self) -> impl Iterator<Item = ((u8, u16), Registration)> + '_ {
        self.packets.iter().map(|(k, v)| (*k, *v))
    }

    pub fn is_empty(&self) -> bool {
        self.packets.is_empty()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::packet::encode_raw;
    use crate::test_support::{test_server, TestClient};

    #[test]
    fn interaction_opcodes_have_rates_at_the_registered_level() {
        let registry = crate::packets::build_registry();
        let expected: &[(u64, u32, &[u16])] = &[
            (
                1000,
                6,
                &[
                    cs::CSInviteToTeamPacket,
                    cs::CSCanStartTradePacket,
                    cs::CSChallengeDuelPacket,
                    cs::CSInviteToExpeditionPacket,
                    cs::CSFamilyInviteMemberPacket,
                    cs::CSFactionImmigrationInvitePacket,
                    cs::CSReportCrimePacket,
                ],
            ),
            (
                500,
                6,
                &[
                    cs::CSReplyToJoinTeamPacket,
                    cs::CSStartTradePacket,
                    cs::CSCannotStartTradePacket,
                    cs::CSStartDuelPacket,
                    cs::CSReplyExpeditionInvitationPacket,
                    cs::CSFamilyReplyInvitationPacket,
                    cs::CSFactionImmigrationInviteReplyPacket,
                    cs::CSJoinTrialAudiencePacket,
                    cs::CSLeaveTrialAudiencePacket,
                    cs::CSRequestJuryWaitingNumberPacket,
                    cs::CSNaviOpenBountyPacket,
                    cs::CSSendBountyUpdatePacket,
                ],
            ),
            (
                1000,
                4,
                &[
                    cs::CSFactionImmigrateToOriginPacket,
                    cs::CSFactionKickToOriginPacket,
                    cs::CSFactionDeclareHostilePacket,
                    cs::CSDominionUpdateNationalTaxRatePacket,
                    cs::CSUpdateDominionTaxRatePacket,
                    cs::CSCreateExpeditionPacket,
                    cs::CSRenameExpeditionPacket,
                    cs::CSChangeExpeditionRolePolicyPacket,
                    cs::CSChangeExpeditionMemberRolePacket,
                    cs::CSChangeExpeditionOwnerPacket,
                    cs::CSDismissExpeditionPacket,
                    cs::CSLeaveExpeditionPacket,
                    cs::CSKickFromExpeditionPacket,
                    cs::CSFamilyLeavePacket,
                    cs::CSFamilyKickPacket,
                    cs::CSFamilyChangeTitlePacket,
                    cs::CSFamilyChangeOwnerPacket,
                    cs::CSConvertToRaidTeamPacket,
                    cs::CSReplyImprisonOrTrialPacket,
                    cs::CSSkipFinalStatementPacket,
                    cs::CSReplyInviteJuryPacket,
                    cs::CSJurySummonedPacket,
                    cs::CSJuryEndTestimonyPacket,
                    cs::CSCancelTrialPacket,
                    cs::CSJuryVerdictPacket,
                    cs::CSRequestSetBountyMoneyPacket,
                    cs::CSCreateShipyardPacket,
                    cs::CSChangeMateNamePacket,
                    cs::CSChangeSlaveNamePacket,
                ],
            ),
            (
                500,
                8,
                &[
                    cs::CSSpawnSlavePacket,
                    cs::CSDespawnSlavePacket,
                    cs::CSCreateDoodadPacket,
                    cs::CSRemoveMatePacket,
                ],
            ),
            (1000, 5, &[cs::CSInviteAreaToTeamPacket]),
        ];
        for &(interval, burst, opcodes) in expected {
            for &opcode in opcodes {
                // 0xFFF placeholders are skipped at registration like C# `RegisterPacket`.
                if opcode == 0xfff {
                    continue;
                }
                let registered = registry.get(LEVEL_ENCRYPTED, opcode).unwrap_or_else(|| {
                    panic!("interaction opcode 0x{opcode:03x} is not registered at level 5")
                });
                let policy = if opcode == cs::CSInviteAreaToTeamPacket {
                    LimitPolicy::Interaction
                } else {
                    LimitPolicy::InteractionAudit
                };
                assert_eq!(
                    registered.limit,
                    Some((Duration::from_millis(interval), burst, policy)),
                    "{}",
                    registered.name
                );
            }
        }
    }

    #[tokio::test]
    async fn interaction_rate_drops_only_when_enabled_and_exempts_staff() {
        let server = test_server();
        let mut client = TestClient::new(&server, 1, 1);
        let opcode = cs::CSInviteToTeamPacket;
        let reg = server.registry.get(LEVEL_ENCRYPTED, opcode).unwrap();
        for _ in 0..6 {
            assert!(reg.allows(&mut client.conn, opcode, || true));
        }
        assert!(!reg.allows(&mut client.conn, opcode, || true));
        assert!(reg.allows(&mut client.conn, opcode, || false));
        client.conn.account_access_level = 100;
        assert!(reg.allows(&mut client.conn, opcode, || true));
        assert!(!client.conn.is_closing());
    }

    struct TestPacket(u8);

    impl ClientPacket for TestPacket {
        const NAME: &'static str = "TestRateLimitedPacket";

        fn read(stream: &mut PacketStream) -> Result<Self> {
            Ok(Self(stream.read_u8()?))
        }

        fn handle<'a>(
            self,
            _server: &'a GameServer,
            conn: &'a mut GameConnection,
        ) -> BoxFuture<'a, Result<()>> {
            Box::pin(async move {
                conn.payment.location = i32::from(self.0);
                Ok(())
            })
        }
    }

    #[tokio::test]
    async fn drops_over_limit_before_read_and_keeps_connection_open() {
        let mut server = test_server();
        let limited = cs::CSDeleteCharacterPacket;
        let other = cs::CSRefreshInCharacterListPacket;
        server.registry = PacketRegistry::new();
        server
            .registry
            .register::<TestPacket>(LEVEL_PLAIN, limited)
            .register::<TestPacket>(LEVEL_PLAIN, other);
        let mut client = TestClient::new(&server, 1, 1);
        for i in 1..=3 {
            let payload = encode_raw(LEVEL_PLAIN, limited, &[i]);
            server
                .handle_frame(&mut client.conn, &payload)
                .await
                .unwrap();
            assert_eq!(client.conn.payment.location, i32::from(i));
        }
        // The test parser requires a byte. A dropped packet must never reach it.
        let payload = encode_raw(LEVEL_PLAIN, limited, &[]);
        server
            .handle_frame(&mut client.conn, &payload)
            .await
            .unwrap();
        assert_eq!(client.conn.payment.location, 3);
        assert!(!client.conn.is_closing());
        let payload = encode_raw(LEVEL_PLAIN, other, &[4]);
        server
            .handle_frame(&mut client.conn, &payload)
            .await
            .unwrap();
        assert_eq!(client.conn.payment.location, 4);
    }
}
