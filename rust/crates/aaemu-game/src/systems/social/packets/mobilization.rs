//! Hero faction-mobilization C->S packets, byte-verified against `skills/x2game`
//! (`analysis/x2game.i64`, imagebase `0x3C000000`):
//!
//! * `CSFactionIssuanceOfMobilizationOrderPacket` (`0x148`): ctor `sub_3C2FBD40`, vtable
//!   `0x3CB82158` slot 2 `sub_3C2F0D10` — `bc` (3-byte little-endian u32, field name
//!   `"bc"` at `0x3CB307B4`; `XlNetInputStream::+0x38` is the constant-1 no-op check,
//!   `+0x198` with `r9d = 3` reads the 3 bytes).
//! * `CSFactionMobilizationOrderPacket` (`0x19B`): ctor `sub_3C2FDA40`, vtable
//!   `0x3CB73638` slot 2 `sub_3C2FE230` — `u32 result` (`+0x98`), `u32 type` (`+0x78`),
//!   `u16 type` (`+0x80`).
//! * `SCFactionMobilizationOrderSuccessPacket` (`0x04D`) is already implemented in
//!   [`super::faction`] as an empty body (`nullsub_1`).

use super::{active_char, cs_packet};
use crate::net::packet::LEVEL_ENCRYPTED;
use crate::net::registry::PacketRegistry;
use crate::opcodes::cs;

cs_packet!(
    /// Hero's request to issue a mobilization order (`0x148`): the `bc` object id of the
    /// mobilization table / target.
    CSFactionIssuanceOfMobilizationOrderPacket { bc: u32 }
    read |s| { Ok(Self { bc: s.read_bc()? }) }
    handle |self, server, conn| {
        let hero = active_char!(conn);
        match crate::systems::social::mobilization::MobilizationManager::issue(
            &server.systems.social.mobilization,
            server,
            &hero,
            self.bc,
        ) {
            Ok(order) => tracing::debug!(
                bc = self.bc,
                mother = order.mother_faction,
                "issued Hero mobilization order"
            ),
            Err(e) => tracing::debug!(bc = self.bc, error = %e, "mobilization order refused"),
        }
        Ok(())
    }
);

cs_packet!(
    /// Player's answer to a mobilization order (`0x19B`): `result`, `type`, `type2`.
    CSFactionMobilizationOrderPacket {
        result: u32,
        type_: u32,
        type2: u16,
    }
    read |s| {
        Ok(Self {
            result: s.read_u32()?,
            type_: s.read_u32()?,
            type2: s.read_u16()?,
        })
    }
    handle |self, server, conn| {
        let player = active_char!(conn);
        match crate::systems::social::mobilization::MobilizationManager::accept(
            &server.systems.social.mobilization,
            server,
            &player,
            self.result,
        ) {
            Ok(order) => tracing::debug!(
                result = self.result,
                mother = order.mother_faction,
                accepted = order.accepted,
                "accepted Hero mobilization order"
            ),
            Err(e) => tracing::debug!(
                result = self.result,
                type_ = self.type_,
                type2 = self.type2,
                error = %e,
                "Hero mobilization order acceptance refused"
            ),
        }
        Ok(())
    }
);

pub fn register(reg: &mut PacketRegistry) {
    reg.register::<CSFactionIssuanceOfMobilizationOrderPacket>(
        LEVEL_ENCRYPTED,
        cs::CSFactionIssuanceOfMobilizationOrderPacket,
    )
    .register::<CSFactionMobilizationOrderPacket>(
        LEVEL_ENCRYPTED,
        cs::CSFactionMobilizationOrderPacket,
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::packet::LEVEL_ENCRYPTED;
    use crate::net::registry::ClientPacket;
    use aaemu_commons::PacketStream;

    #[test]
    fn mobilization_c2s_wire_matches_x2game() {
        let mut s = PacketStream::new();
        s.write_raw(&[0x34, 0x12, 0x78]);
        assert_eq!(
            CSFactionIssuanceOfMobilizationOrderPacket::read(&mut s).unwrap(),
            CSFactionIssuanceOfMobilizationOrderPacket { bc: 0x0078_1234 }
        );
        assert_eq!(s.remaining(), 0);

        let mut short = PacketStream::new();
        short.write_raw(&[0x34, 0x12]);
        assert!(CSFactionIssuanceOfMobilizationOrderPacket::read(&mut short).is_err());

        let mut s = PacketStream::new();
        s.write_u32(0x0102_0304)
            .write_u32(0x0506_0708)
            .write_u16(0x0A0B);
        assert_eq!(
            CSFactionMobilizationOrderPacket::read(&mut s).unwrap(),
            CSFactionMobilizationOrderPacket {
                result: 0x0102_0304,
                type_: 0x0506_0708,
                type2: 0x0A0B,
            }
        );
        assert_eq!(s.remaining(), 0);

        for len in 0..10 {
            let mut short = PacketStream::new();
            short.write_raw(&vec![0x11; len]);
            assert!(
                CSFactionMobilizationOrderPacket::read(&mut short).is_err(),
                "truncated {len}-byte body must be rejected"
            );
        }
    }

    #[test]
    fn mobilization_packets_are_registered_at_level_5() {
        let reg = crate::packets::build_registry();
        assert_eq!(
            reg.get(
                LEVEL_ENCRYPTED,
                cs::CSFactionIssuanceOfMobilizationOrderPacket
            )
            .unwrap()
            .name,
            "CSFactionIssuanceOfMobilizationOrderPacket"
        );
        assert_eq!(
            reg.get(LEVEL_ENCRYPTED, cs::CSFactionMobilizationOrderPacket)
                .unwrap()
                .name,
            "CSFactionMobilizationOrderPacket"
        );
        assert!(reg.duplicates().is_empty());
    }
}
