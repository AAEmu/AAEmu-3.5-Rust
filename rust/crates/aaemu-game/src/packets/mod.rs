//! Packet definitions. One sub-module per C# packet namespace:
//! `c2g` (`Core/Packets/C2G`), `g2c` (`Core/Packets/G2C`), `proxy` (`Core/Packets/Proxy`).
//! Internal login-server packets live in [`crate::login`].

pub mod c2g;
pub mod c2g_misc;
pub mod c2g_world;
pub mod g2c;
pub mod g2c_misc;
pub mod proxy;
pub mod world;
pub mod world_objects;

/// Implements [`crate::net::packet::PacketDef`] for a packet struct.
macro_rules! packet_def {
    ($ty:ident, level = $level:expr, opcode = $op:expr) => {
        impl $crate::net::packet::PacketDef for $ty {
            const OPCODE: u16 = $op;
            const LEVEL: u8 = $level;
            const NAME: &'static str = stringify!($ty);
        }
    };
}
pub(crate) use packet_def;

/// A level-1 packet whose body was encoded up front (packets whose C# `Write` reads live game
/// objects are built by the object's owner while it holds the object's lock).
macro_rules! raw_body_packet {
    ($ty:ident, $op:expr) => {
        #[derive(Debug, Clone, PartialEq, Eq)]
        pub struct $ty {
            pub body: Vec<u8>,
        }
        $crate::packets::packet_def!(
            $ty,
            level = $crate::net::packet::LEVEL_ENCRYPTED,
            opcode = $op
        );
        impl aaemu_commons::Marshal for $ty {
            fn write(&self, s: &mut aaemu_commons::PacketStream) {
                s.write_raw(&self.body);
            }
        }
    };
}
pub(crate) use raw_body_packet;

use crate::net::registry::PacketRegistry;

/// `GameNetwork()` registrations: one `register` call per module that owns C->S packets (this
/// is the central list; a phase-3 subsystem registers through `systems::register_packets`).
/// Every other C# registration is logged as "not ported yet" by the dispatcher (see
/// `opcodes::cs::NAMES`).
pub fn build_registry() -> PacketRegistry {
    let mut r = PacketRegistry::new();
    c2g::register(&mut r); // X2EnterWorld, leave world, character list
    c2g_world::register(&mut r); // character lifecycle, world entry, movement, chat
    c2g_misc::register(&mut r); // log-only packets, CSTurretState (vehicles)
    proxy::register(&mut r); // level-2 proxy packets
    crate::systems::register_packets(&mut r);
    for (level, opcode, old, new) in r.duplicates() {
        tracing::warn!("Packet 0x{opcode:03x}({level}) registered twice: {old} replaced by {new}");
    }
    r
}

#[cfg(test)]
mod tests {
    /// Cover the target client's complete non-reserved inbound table independently
    /// of the historical C# registration fixture. Behavior still needs feature flows.
    #[test]
    #[ignore = "legacy 1.2 coverage target: the 3.5 C2S table has unported subsystem handlers (M1-M5)"]
    fn every_supported_1_2_inbound_opcode_has_a_handler() {
        let registry = super::build_registry();
        let supported: Vec<_> = crate::opcodes::cs::NAMES
            .iter()
            // `CSICSBuyAAPointPacket` (0x137) is a known 1.2 client opcode, but AA points
            // are not supported (owner decision 2026-11-06), so no handler is registered.
            // `CSCreate/Change/Clear/CheckSecondPasswordPacket` (0x126..=0x129) are known
            // 1.2 client opcodes, but the second password is not supported (owner decision
            // 2026-11-06), so no handler is registered.
            .filter(|(opcode, _)| {
                *opcode != 0xfff
                    && *opcode != crate::opcodes::cs::CSICSBuyAAPointPacket
                    && !matches!(*opcode, 0x126..=0x129)
            })
            .collect();
        // 252 with the owner-approved native 1.2 CS 0x13d (system-dungeon channel pick).
        assert_eq!(supported.len(), 252);
        for (opcode, name) in supported {
            assert!(
                registry
                    .iter()
                    .any(|((_, registered), _)| registered == *opcode),
                "missing handler for {name} (0x{opcode:03x})"
            );
        }
    }

    #[test]
    fn no_duplicate_registrations() {
        let r = super::build_registry();
        assert!(r.duplicates().is_empty(), "{:?}", r.duplicates());
        let mut systems = crate::net::registry::PacketRegistry::new();
        crate::systems::register_packets(&mut systems);
        // 8 `c2g`, 11 `c2g_world`, 9 `c2g_misc`, 22 proxy plus every subsystem registration
        // (0xFFF placeholders are dropped like the C# `RegisterPacket`).
        assert_eq!(r.len(), 8 + 11 + 9 + 22 + systems.len());
    }

    /// Every Rust registration must match the C# 3.5 `GameNetwork()` table on `(level, opcode)`
    /// and packet class name; Rust-only handlers are limited to documented deviations. The C#
    /// table is checked in (`tests/fixtures/csharp_game_network_registry_35.tsv`) and generated
    /// by `tools/opcode_coverage/gen_registry_fixture.py` from `GameNetwork.cs` + `CSOffsets.cs`.
    #[test]
    fn registry_matches_csharp_game_network_35() {
        let fixture = include_str!("../../tests/fixtures/csharp_game_network_registry_35.tsv");
        let r = super::build_registry();
        let mut expected = std::collections::HashMap::new();
        for line in fixture.lines() {
            if line.starts_with('#') || line.trim().is_empty() {
                continue;
            }
            let mut cols = line.split('\t');
            let level: u8 = cols.next().unwrap().parse().unwrap();
            let opcode =
                u16::from_str_radix(cols.next().unwrap().trim_start_matches("0x"), 16).unwrap();
            let name = cols.next().unwrap().to_string();
            expected.insert((level, opcode), name);
        }
        assert_eq!(expected.len(), 291, "C# 3.5 GameNetwork registrations");
        // Native 3.5-client C->S packets the C# 3.5 `GameNetwork()` does not register (verified
        // against `skills/x2game`; see `tools/opcode_coverage/gen_opcodes.py` overrides/aliases):
        //   * `CSListSpecialtyGoodsPacket` / `CSRequestSecondPasswordKeyTablesPacket`: C#
        //     `CSOffsets` leaves them `0xfff`, but the 3.5 client sends `0x19c` / `0x118`.
        //   * `CSRankSnapshotPacket`: `CSOffsets` has `0x18c`, `GameNetwork` only has a stale
        //     `// 0x130` comment (the client sends `0x18c`, see `ranking_packets`).
        //   * `CSChangeAutoUseAaPointPacket` (0x021), `CSRequestSetBountyPacket` (0x0ee),
        //     `CSUpdateBountyPacket` (0x18d): present in 3.5 `CSOffsets` (the legacy 1.2
        //     names are Rust aliases) but missing from `GameNetwork()`.
        //   * `CSSetCraftingPayPacket`: C# 3.5 packet class and `CSOffsets` 0x034 exist;
        //     `GameNetwork()` forgot the `RegisterPacket` call.
        //   * `CSFactionIssuanceOfMobilizationOrderPacket` (0x148) and
        //     `CSFactionMobilizationOrderPacket` (0x19b): `CSOffsets` and the native client
        //     have both (x2game ctors `sub_3C2FBD40` / `sub_3C2FDA40`), but C# 3.5
        //     `GameNetwork()` never registers them (portal Heroes h3-re-mobilization-packets).
        const NOT_IN_CSHARP_35: &[(u8, u16, &str)] = &[
            (5, 0x021, "CSChangeAutoUseAAPointPacket"),
            (5, 0x034, "CSSetCraftingPayPacket"),
            (5, 0x0ee, "CSRequestSetBountyMoneyPacket"),
            (5, 0x118, "CSRequestSecondPasswordKeyTablesPacket"),
            (5, 0x148, "CSFactionIssuanceOfMobilizationOrderPacket"),
            (5, 0x19b, "CSFactionMobilizationOrderPacket"),
            (5, 0x18c, "CSRankSnapshotPacket"),
            (5, 0x18d, "CSSendBountyUpdatePacket"),
            (5, 0x19c, "CSListSpecialtyGoodsPacket"),
        ];
        let mut problems = Vec::new();
        let mut matched = 0usize;
        for ((level, opcode), reg) in r.iter() {
            match expected.get(&(level, opcode)) {
                Some(name) => {
                    fn base(n: &str) -> &str {
                        let n = n.strip_suffix("ClientPacket").unwrap_or(n);
                        n.strip_suffix("Packet").unwrap_or(n)
                    }
                    if base(reg.name) == base(name) {
                        matched += 1;
                    } else {
                        problems.push(format!(
                            "0x{opcode:03x}({level}) name mismatch: rust {} vs C# {}",
                            reg.name, name
                        ));
                    }
                }
                None if NOT_IN_CSHARP_35.contains(&(level, opcode, reg.name)) => {
                    matched += 1;
                }
                None => problems.push(format!(
                    "0x{opcode:03x}({level}) {} not registered in C# 3.5",
                    reg.name
                )),
            }
        }
        problems.sort();
        // 291 C# registrations; the handlers not yet ported are tracked by M6.3.
        assert!(matched >= 266, "only {matched} registrations matched");
        assert!(
            problems.is_empty(),
            "{matched} matched, problems: {problems:#?}"
        );
        // Coverage ratchet: a C# 3.5 registration without a Rust handler must be listed in
        // the baseline; the list may only shrink as handlers are ported.
        let baseline: std::collections::HashSet<&str> =
            include_str!("../../../../tools/opcode_coverage/cs_unported_35.tsv")
                .lines()
                .filter(|l| !l.starts_with('#') && !l.trim().is_empty())
                .collect();
        let mut regressions = Vec::new();
        for ((level, opcode), name) in &expected {
            if r.get(*level, *opcode).is_some() {
                continue;
            }
            let entry = format!("{level}\t0x{opcode:03x}\t{name}");
            if !baseline.contains(entry.as_str()) {
                regressions.push(entry);
            }
        }
        regressions.sort();
        assert!(
            regressions.is_empty(),
            "C# 3.5 registrations without a Rust handler and not in cs_unported_35.tsv: {regressions:#?}"
        );
    }
}
