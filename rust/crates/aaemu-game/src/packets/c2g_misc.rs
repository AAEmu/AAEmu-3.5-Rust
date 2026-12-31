//! C->G packets of `Core/Packets/C2G` whose C# `Read` only logs: the log-only packets the 1.2 C#
//! defines but never registers (opcode 0xfff, commented out in `GameNetwork`):
//! `CSResetQuestContextPacket`, `CSAcceptCheatQuestContextPacket`,
//! `CSSearchListPacket`, `CSChangeExpeditionSponsorPacket`, `CSChangeSlaveTargetPacket`,
//! `CSSetTeamOfficerPacket`.
//!
//! `CSTurretStatePacket` is decoded here but handled by the vehicles subsystem: the 1.2 client's
//! aim producers (`39425490` / `39425580`) send the controlled unit's slave object id with the
//! model-frame pitch and yaw, and the client's posture reader (`397bda20` -> `397b1df0`) turns a
//! type-8 posture into the same model aim (`390bdec0`).

use aaemu_commons::PacketStream;
use futures::future::BoxFuture;

use crate::error::Result;
use crate::net::connection::GameConnection;
use crate::net::packet::LEVEL_ENCRYPTED;
use crate::net::registry::{ClientPacket, PacketRegistry};
use crate::opcodes::cs;
use crate::server::GameServer;
use crate::systems::services::character_packets::SCCheckRaceCongestionResponsePacket;

/// Declares a C->S packet whose `Read` decodes the listed fields and only logs them.
macro_rules! log_only_packet {
    ($(#[$m:meta])* $ty:ident, $level:ident, $fmt:literal { $($field:ident : $fty:ty => $r:ident),* $(,)? }) => {
        $(#[$m])*
        #[derive(Debug, Clone, PartialEq)]
        pub struct $ty {
            $(pub $field: $fty,)*
        }
        impl ClientPacket for $ty {
            const NAME: &'static str = stringify!($ty);

            #[allow(unused_variables)]
            fn read(s: &mut PacketStream) -> Result<Self> {
                Ok(Self { $($field: s.$r()?,)* })
            }

            fn handle<'a>(
                self,
                _server: &'a GameServer,
                _conn: &'a mut GameConnection,
            ) -> BoxFuture<'a, Result<()>> {
                tracing::$level!($fmt, $(self.$field),*);
                Box::pin(async { Ok(()) })
            }
        }
    };
}

/// `CSTurretStatePacket` (0x036): `bc unitId, f32 pitch, f32 yaw` (1.2 client writer
/// `397c7640`). The unit is the slave the client controls, and the aim is in that model's frame.
#[derive(Debug, Clone, PartialEq)]
pub struct CSTurretStatePacket {
    pub unit_id: u32,
    pub pitch: f32,
    pub yaw: f32,
}

impl ClientPacket for CSTurretStatePacket {
    const NAME: &'static str = "CSTurretStatePacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            unit_id: s.read_bc()?,
            pitch: s.read_f32()?,
            yaw: s.read_f32()?,
        })
    }

    fn handle<'a>(
        self,
        server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        tracing::debug!(
            "TurretState, UnitId: {}, Pitch: {}, Yaw: {}",
            self.unit_id,
            self.pitch,
            self.yaw
        );
        if let Some(p) = conn.active_char.clone() {
            crate::systems::vehicles::slaves::set_turret_state(
                server,
                &p,
                self.unit_id,
                self.pitch,
                self.yaw,
            );
        }
        Box::pin(async { Ok(()) })
    }
}

log_only_packet!(
    /// `CSResetQuestContextPacket` (not registered in 1.2).
    CSResetQuestContextPacket, debug, "ResetQuestContext, Id: {}" { quest_id: u32 => read_u32 }
);

log_only_packet!(
    /// `CSAcceptCheatQuestContextPacket` (not registered in 1.2).
    CSAcceptCheatQuestContextPacket, debug, "AcceptCheatQuestContext, Id: {}" {
        quest_id: u32 => read_u32,
    }
);

log_only_packet!(
    /// `CSSearchListPacket` (not registered in 1.2).
    CSSearchListPacket, debug, "SearchList, ZoneType: {}, OnlineType: {}" {
        zone_type: u8 => read_u8,
        online_type: u8 => read_u8,
    }
);

log_only_packet!(
    /// `CSChangeExpeditionSponsorPacket` (not registered in 1.2).
    CSChangeExpeditionSponsorPacket, debug, "ChangeExpeditionSponsor, Id: {}, Id2: {}" {
        unk_id: u32 => read_u32,
        unk2_id: u32 => read_u32,
    }
);

log_only_packet!(
    /// `CSChangeSlaveTargetPacket` (not registered in 1.2).
    CSChangeSlaveTargetPacket, debug, "ChangeSlaveTarget, Target: {}, Slave: {}" {
        target_id: u32 => read_bc,
        slave_id: u32 => read_bc,
    }
);

log_only_packet!(
    /// `CSSetTeamOfficerPacket` (not registered in 1.2).
    CSSetTeamOfficerPacket, warn, "SetTeamOfficer, TeamId: {}, MemberId: {}, Promote: {}" {
        team_id: u32 => read_u32,
        member_id: u32 => read_u32,
        promote: bool => read_bool,
    }
);

// ---- 3.5 client notifications whose C# `Read` only consumes / logs the payload ----

/// Declares a 3.5 C->S notification that preserves its raw payload and does nothing else
/// (the C# `Read` does `stream.ReadBytes(stream.LeftBytes)`, `PacketLogLevel.Off`).
macro_rules! raw_payload_packet {
    ($(#[$m:meta])* $ty:ident, $op:ident) => {
        $(#[$m])*
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct $ty {
            pub payload: Vec<u8>,
        }
        impl ClientPacket for $ty {
            const NAME: &'static str = stringify!($ty);

            fn read(s: &mut PacketStream) -> Result<Self> {
                Ok(Self {
                    payload: s.read_bytes(s.remaining())?,
                })
            }

            fn handle<'a>(
                self,
                _server: &'a GameServer,
                _conn: &'a mut GameConnection,
            ) -> BoxFuture<'a, Result<()>> {
                Box::pin(async { Ok(()) })
            }
        }
    };
}

raw_payload_packet!(
    /// `CSBroadcastOpenEquipInfoPacket` (0x0F8): the client sends a fixed zeroed payload; the
    /// C# reads and keeps it without acting on it.
    CSBroadcastOpenEquipInfoPacket,
    CSBroadcastOpenEquipInfoPacket
);

raw_payload_packet!(
    /// `CSRequestGameEventInfoPacket` (0x151): payload unknown; preserved so the session stays
    /// in sync (its C# `Read` only stores the bytes).
    CSRequestGameEventInfoPacket,
    CSRequestGameEventInfoPacket
);

raw_payload_packet!(
    /// `CSStoppedCinema` (0x196): raw payload preserved until the structure is known.
    CSStoppedCinema,
    CSStoppedCinema
);

log_only_packet!(
    /// `CSReportSpamPacket` (0x154): reports a mail id as spam; the C# only logs the id.
    CSReportSpamPacket, debug, "ReportSpam, mailId: {}" { mail_id: i64 => read_i64 }
);

/// `CSCharacterConnectionRestrictPacket` (0x170): `u32 characterId`. The official 3.5 capture
/// (character-select flow `CSRestrictCheck -> 0x15D -> CSCharacterConnectionRestrict -> 0x2A4 ->
/// CSSelectCharacter`) answers it with `SCCheckRaceCongestionResponse`; without that reply the
/// GUI client stalls with `can't load client driven connect info` and never sends
/// `CSSelectCharacter`. The old C# logged it at trace level and also sent the same response.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct CSCharacterConnectionRestrictPacket {
    pub character_id: u32,
}

impl ClientPacket for CSCharacterConnectionRestrictPacket {
    const NAME: &'static str = "CSCharacterConnectionRestrictPacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        Ok(Self {
            character_id: s.read_u32()?,
        })
    }

    fn handle<'a>(
        self,
        _server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        tracing::trace!(
            "Character connection restriction check acknowledged for {}",
            self.character_id
        );
        conn.send(&SCCheckRaceCongestionResponsePacket);
        Box::pin(async { Ok(()) })
    }
}

log_only_packet!(
    /// `CSGetRankerInformationPacket` (0x081): the client asks for one character's ranking
    /// details (`worldId u32, charID u32`); the 3.5 C# only logs the two ids.
    CSGetRankerInformationPacket, debug, "GetRankerInformation, WorldId: {}, CharacterId: {}" {
        world_id: u32 => read_u32,
        character_id: u32 => read_u32,
    }
);

/// `CSCheckDemoModePacket` (0x1A5, empty body): the client's demo-mode notification; the C#
/// only acknowledges it with a debug log naming the active character.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSCheckDemoModePacket;

impl ClientPacket for CSCheckDemoModePacket {
    const NAME: &'static str = "CSCheckDemoModePacket";

    fn read(_s: &mut PacketStream) -> Result<Self> {
        Ok(Self)
    }

    fn handle<'a>(
        self,
        _server: &'a GameServer,
        conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        if let Some(p) = conn.active_char.as_ref() {
            let data = p.data();
            tracing::debug!("CheckDemoMode from {} ({})", data.unit.name, data.id);
        } else {
            tracing::debug!("CheckDemoMode from <no character>");
        }
        Box::pin(async { Ok(()) })
    }
}

/// `CSSecurityReportPacket` (0x0FB) payload variants; fields depend on the leading `srType`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SecurityReport {
    /// `srType` 1: `u32`, `u64`, string message.
    Message { value: u32, id: u64, text: String },
    /// `srType` 2 (and any other type): single `u32` for type 2, nothing otherwise.
    Value(u32),
    /// `srType` 3: `u16` value.
    Short(u16),
    /// `srType` 0 or an unknown type.
    Other(u8),
}

/// `CSSecurityReportPacket` (0x0FB): the client reports a security event; the C# reads the
/// variant and only logs it (info level). The message string is logged escaped.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CSSecurityReportPacket {
    pub kind: u8,
    pub report: SecurityReport,
}

impl ClientPacket for CSSecurityReportPacket {
    const NAME: &'static str = "CSSecurityReportPacket";

    fn read(s: &mut PacketStream) -> Result<Self> {
        let kind = s.read_u8()?;
        let report = match kind {
            1 => {
                let value = s.read_u32()?;
                let id = s.read_u64()?;
                let text = s.read_string()?;
                SecurityReport::Message { value, id, text }
            }
            2 => SecurityReport::Value(s.read_u32()?),
            3 => SecurityReport::Short(s.read_u16()?),
            other => SecurityReport::Other(other),
        };
        Ok(Self { kind, report })
    }

    fn handle<'a>(
        self,
        _server: &'a GameServer,
        _conn: &'a mut GameConnection,
    ) -> BoxFuture<'a, Result<()>> {
        match &self.report {
            SecurityReport::Message { text, .. } => {
                tracing::info!("CSSecurityReportPacket, Msg: {:?}", text);
            }
            SecurityReport::Value(value) => {
                tracing::info!("CSSecurityReportPacket, value2: {value}");
            }
            SecurityReport::Short(value) => {
                tracing::info!("CSSecurityReportPacket, Msg: {value}");
            }
            SecurityReport::Other(_) => tracing::info!("CSSecurityReportPacket"),
        }
        Box::pin(async { Ok(()) })
    }
}

/// Registers the packets of this module that the 3.5 `GameNetwork` registers. The native 1.2
/// national tax opcode (0x013) lives in `systems::social::packets::misc`.
pub fn register(r: &mut PacketRegistry) {
    r.register::<CSTurretStatePacket>(LEVEL_ENCRYPTED, cs::CSTurretStatePacket);
    r.register::<CSBroadcastOpenEquipInfoPacket>(
        LEVEL_ENCRYPTED,
        cs::CSBroadcastOpenEquipInfoPacket,
    );
    r.register::<CSRequestGameEventInfoPacket>(LEVEL_ENCRYPTED, cs::CSRequestGameEventInfoPacket);
    r.register::<CSStoppedCinema>(LEVEL_ENCRYPTED, cs::CSStoppedCinema);
    r.register::<CSReportSpamPacket>(LEVEL_ENCRYPTED, cs::CSReportSpamPacket);
    r.register::<CSCharacterConnectionRestrictPacket>(
        LEVEL_ENCRYPTED,
        cs::CSCharacterConnectionRestrictPacket,
    );
    r.register::<CSGetRankerInformationPacket>(LEVEL_ENCRYPTED, cs::CSGetRankerInformationPacket);
    r.register::<CSCheckDemoModePacket>(LEVEL_ENCRYPTED, cs::CSCheckDemoModePacket);
    r.register::<CSSecurityReportPacket>(LEVEL_ENCRYPTED, cs::CSSecurityReportPacket);
}

#[cfg(test)]
mod tests {
    use super::*;

    fn stream(f: impl FnOnce(&mut PacketStream)) -> PacketStream {
        let mut s = PacketStream::new();
        f(&mut s);
        PacketStream::from_bytes(s.into_bytes())
    }

    #[test]
    fn reads_match_csharp() {
        let mut s = stream(|s| {
            s.write_bc(0x010203).write_f32(1.5).write_f32(-2.0);
        });
        assert_eq!(
            CSTurretStatePacket::read(&mut s).unwrap(),
            CSTurretStatePacket {
                unit_id: 0x010203,
                pitch: 1.5,
                yaw: -2.0
            }
        );
        let mut s = stream(|s| {
            s.write_u32(77);
        });
        assert_eq!(
            CSResetQuestContextPacket::read(&mut s).unwrap().quest_id,
            77
        );
        let mut s = stream(|s| {
            s.write_u32(78);
        });
        assert_eq!(
            CSAcceptCheatQuestContextPacket::read(&mut s)
                .unwrap()
                .quest_id,
            78
        );
        let mut s = stream(|s| {
            s.write_u8(1).write_u8(2);
        });
        assert_eq!(
            CSSearchListPacket::read(&mut s).unwrap(),
            CSSearchListPacket {
                zone_type: 1,
                online_type: 2
            }
        );
        let mut s = stream(|s| {
            s.write_bc(5).write_bc(6);
        });
        assert_eq!(
            CSChangeSlaveTargetPacket::read(&mut s).unwrap(),
            CSChangeSlaveTargetPacket {
                target_id: 5,
                slave_id: 6
            }
        );
        let mut s = stream(|s| {
            s.write_u32(1).write_u32(2).write_bool(true);
        });
        assert_eq!(
            CSSetTeamOfficerPacket::read(&mut s).unwrap(),
            CSSetTeamOfficerPacket {
                team_id: 1,
                member_id: 2,
                promote: true
            }
        );
        let mut s = stream(|s| {
            s.write_u32(7).write_u32(8);
        });
        assert_eq!(
            CSChangeExpeditionSponsorPacket::read(&mut s).unwrap(),
            CSChangeExpeditionSponsorPacket {
                unk_id: 7,
                unk2_id: 8
            }
        );
    }

    #[test]
    fn reads_357_client_notifications() {
        // Raw-payload packets keep every remaining byte (including an empty body).
        let mut s = stream(|s| {
            s.write_raw(&[1, 2, 3, 4]);
        });
        assert_eq!(
            CSBroadcastOpenEquipInfoPacket::read(&mut s)
                .unwrap()
                .payload,
            vec![1, 2, 3, 4]
        );
        let mut s = stream(|s| {
            s.write_raw(&[9, 8]);
        });
        assert_eq!(
            CSRequestGameEventInfoPacket::read(&mut s).unwrap().payload,
            vec![9, 8]
        );
        assert_eq!(
            CSStoppedCinema::read(&mut stream(|_| {})).unwrap().payload,
            Vec::<u8>::new()
        );

        let mut s = stream(|s| {
            s.write_i64(-1234567890123);
        });
        assert_eq!(
            CSReportSpamPacket::read(&mut s).unwrap(),
            CSReportSpamPacket {
                mail_id: -1234567890123
            }
        );
        let mut s = stream(|s| {
            s.write_u32(4242);
        });
        assert_eq!(
            CSCharacterConnectionRestrictPacket::read(&mut s).unwrap(),
            CSCharacterConnectionRestrictPacket { character_id: 4242 }
        );
        assert!(CSCheckDemoModePacket::read(&mut s).is_ok());
        let mut s = stream(|s| {
            s.write_u32(7).write_u32(4242);
        });
        assert_eq!(
            CSGetRankerInformationPacket::read(&mut s).unwrap(),
            CSGetRankerInformationPacket {
                world_id: 7,
                character_id: 4242
            }
        );
        let mut s = stream(|s| {
            s.write_u32(7);
        });
        assert!(CSGetRankerInformationPacket::read(&mut s).is_err());

        // CSSecurityReportPacket variants.
        let mut s = stream(|s| {
            s.write_u8(1).write_u32(7).write_u64(9).write_str("msg");
        });
        assert_eq!(
            CSSecurityReportPacket::read(&mut s).unwrap(),
            CSSecurityReportPacket {
                kind: 1,
                report: SecurityReport::Message {
                    value: 7,
                    id: 9,
                    text: "msg".into(),
                }
            }
        );
        let mut s = stream(|s| {
            s.write_u8(2).write_u32(55);
        });
        assert_eq!(
            CSSecurityReportPacket::read(&mut s).unwrap().report,
            SecurityReport::Value(55)
        );
        let mut s = stream(|s| {
            s.write_u8(3).write_u16(66);
        });
        assert_eq!(
            CSSecurityReportPacket::read(&mut s).unwrap().report,
            SecurityReport::Short(66)
        );
        let mut s = stream(|s| {
            s.write_u8(0);
        });
        assert_eq!(
            CSSecurityReportPacket::read(&mut s).unwrap(),
            CSSecurityReportPacket {
                kind: 0,
                report: SecurityReport::Other(0)
            }
        );
        // Truncated bodies are rejected.
        let mut s = stream(|s| {
            s.write_u8(1).write_u32(7);
        });
        assert!(CSSecurityReportPacket::read(&mut s).is_err());
        let mut s = stream(|s| {
            s.write_u8(2).write_u16(7);
        });
        assert!(CSSecurityReportPacket::read(&mut s).is_err());
    }
}
