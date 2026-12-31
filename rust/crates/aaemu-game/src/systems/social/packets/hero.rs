//! 3.5 hero-election packets (`SCHero*` and the C→S hero requests), verified against
//! `x2game` vtable slot 2 (`sub_3C418B10`..`sub_3C419060`, `sub_3C2F1390`/`sub_3C2F13B0`).

use super::{cs_packet, sc_packet};

/// `HeroCandidateEntry` (`sub_3C824CD0`): eight `u32` fields followed by an `i32` reputation.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeroCandidateEntry {
    pub type1: u32,
    pub type2: u32,
    pub type3: u32,
    pub type4: u32,
    pub ranking: u32,
    pub score: u32,
    pub accum_point: u32,
    pub vote_count: u32,
    pub reputation: i32,
}

/// `HeroInfo` (`sub_3C48A450`): seven `u32` fields followed by a `u8` type.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeroInfo {
    pub type1: u32,
    pub type2: u32,
    pub type3: u32,
    pub type4: u32,
    pub ranking: u32,
    pub score: u32,
    pub accum_point: u32,
    pub state_type: u8,
}

/// `HeroEventEntry` (`sub_3C2C5440`): `u8 eventState, u32 type, u8 state`.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeroEventEntry {
    pub event_state: u8,
    pub type_: u32,
    pub state: u8,
}

/// `HeroMobilizationOrder` (`sub_3C48A530`): four `u32` fields.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HeroMobilizationOrder {
    pub type1: u32,
    pub type2: u32,
    pub today_count: u32,
    pub total_count: u32,
}

sc_packet!(
    /// `SCHeroCandidateListPacket(type, candidates)` (`sub_3C418B10`: `u32 type`, `u32 count`
    /// capped at 20, then `count × HeroCandidateEntry`).
    SCHeroCandidateListPacket { type_: u32, candidates: Vec<HeroCandidateEntry> } |self, s| {
        let count = self.candidates.len().min(20);
        s.write_u32(self.type_).write_u32(count as u32);
        for c in self.candidates.iter().take(20) {
            s.write_u32(c.type1)
                .write_u32(c.type2)
                .write_u32(c.type3)
                .write_u32(c.type4)
                .write_u32(c.ranking)
                .write_u32(c.score)
                .write_u32(c.accum_point)
                .write_u32(c.vote_count)
                .write_i32(c.reputation);
        }
    }
);

sc_packet!(
    /// `SCHeroCandidateNotificationPacket(candidate)` (`sub_3C418C00`: `u8 candidate`).
    SCHeroCandidateNotificationPacket { candidate: u8 } |self, s| {
        s.write_u8(self.candidate);
    }
);

sc_packet!(
    /// `SCHeroElectionMailPacket(type)` (`sub_3C086CC0`: `u32 type`).
    SCHeroElectionMailPacket { type_: u32 } |self, s| {
        s.write_u32(self.type_);
    }
);

sc_packet!(
    /// `SCHeroEventStatePacket(clearAll, events)` (`sub_3C418C20`: `bool clearAll`,
    /// `u32 count`, then `count × HeroEventEntry`).
    SCHeroEventStatePacket { clear_all: bool, events: Vec<HeroEventEntry> } |self, s| {
        s.write_bool(self.clear_all)
            .write_u32(self.events.len() as u32);
        for e in &self.events {
            s.write_u8(e.event_state)
                .write_u32(e.type_)
                .write_u8(e.state);
        }
    }
);

sc_packet!(
    /// `SCHeroInfoDeletedPacket(type)` (`sub_3C086CC0`: `u32 type`).
    SCHeroInfoDeletedPacket { type_: u32 } |self, s| {
        s.write_u32(self.type_);
    }
);

sc_packet!(
    /// `SCHeroInfoUpdatedPacket(info)` (`sub_3C418CB0` → `sub_3C48A450`: one `HeroInfo`).
    SCHeroInfoUpdatedPacket { info: HeroInfo } |self, s| {
        let i = &self.info;
        s.write_u32(i.type1)
            .write_u32(i.type2)
            .write_u32(i.type3)
            .write_u32(i.type4)
            .write_u32(i.ranking)
            .write_u32(i.score)
            .write_u32(i.accum_point)
            .write_u8(i.state_type);
    }
);

sc_packet!(
    /// `SCHeroListPacket(infos)` (`sub_3C418CC0`: `u32 count` capped at 100, then
    /// `count × HeroInfo`).
    SCHeroListPacket { infos: Vec<HeroInfo> } |self, s| {
        let count = self.infos.len().min(100);
        s.write_u32(count as u32);
        for i in self.infos.iter().take(100) {
            s.write_u32(i.type1)
                .write_u32(i.type2)
                .write_u32(i.type3)
                .write_u32(i.type4)
                .write_u32(i.ranking)
                .write_u32(i.score)
                .write_u32(i.accum_point)
                .write_u8(i.state_type);
        }
    }
);

sc_packet!(
    /// `SCHeroMobilizationOrderUpdatedPacket(action, order)` (`sub_3C418DA0`: `u8 action`,
    /// then `HeroMobilizationOrder`).
    SCHeroMobilizationOrderUpdatedPacket { action: u8, order: HeroMobilizationOrder }
    |self, s| {
        s.write_u8(self.action)
            .write_u32(self.order.type1)
            .write_u32(self.order.type2)
            .write_u32(self.order.today_count)
            .write_u32(self.order.total_count);
    }
);

sc_packet!(
    /// `SCHeroScoreUpdatedPacket(score)` (`sub_3C418F90`: `u32 score`).
    SCHeroScoreUpdatedPacket { score: u32 } |self, s| {
        s.write_u32(self.score);
    }
);

sc_packet!(
    /// `SCHeroSeasonInfoPacket(type, leadership, score)` (`sub_3C418FB0`: three `u32`).
    SCHeroSeasonInfoPacket { type_: u32, leadership: u32, score: u32 } |self, s| {
        s.write_u32(self.type_)
            .write_u32(self.leadership)
            .write_u32(self.score);
    }
);

sc_packet!(
    /// `SCHeroSeasonOffPacket(type, score)` (`sub_3C419010`: two `u32`).
    SCHeroSeasonOffPacket { type_: u32, score: u32 } |self, s| {
        s.write_u32(self.type_).write_u32(self.score);
    }
);

sc_packet!(
    /// `SCHeroVotingPacket(type, voteInfo)` (`sub_3C419060`: `u32 type, u8 voteInfo`).
    SCHeroVotingPacket { type_: u32, vote_info: u8 } |self, s| {
        s.write_u32(self.type_).write_u8(self.vote_info);
    }
);

// C->S hero requests (not registered yet: hero-election behavior is not ported).

cs_packet!(
    /// `CSHeroAbstainPacket` (`sub_3C2F1390`: `u32 type`).
    CSHeroAbstainPacket { type_: u32 }
    read |s| { Ok(Self { type_: s.read_u32()? }) }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSHeroCandidateListPacket` (`nullsub_1`: empty body).
    CSHeroCandidateListPacket {}
    read |_s| { Ok(Self {}) }
    handle |self, server, conn| { Ok(()) }
);

cs_packet!(
    /// `CSHeroVotingPacket` (`sub_3C2F13B0`: `u32 type, u32 type`).
    CSHeroVotingPacket { type1: u32, type2: u32 }
    read |s| { Ok(Self { type1: s.read_u32()?, type2: s.read_u32()? }) }
    handle |self, server, conn| { Ok(()) }
);

#[cfg(test)]
mod tests {
    use super::*;
    use crate::net::registry::ClientPacket;
    use crate::systems::social::packets::body;
    use aaemu_commons::PacketStream;

    #[test]
    fn hero_sc_bodies_match_x2game_serializers() {
        let c = HeroCandidateEntry {
            type1: 1,
            type2: 2,
            type3: 3,
            type4: 4,
            ranking: 5,
            score: 6,
            accum_point: 7,
            vote_count: 8,
            reputation: -9,
        };
        let mut want = 10u32.to_le_bytes().to_vec();
        want.extend_from_slice(&2u32.to_le_bytes());
        for v in [1u32, 2, 3, 4, 5, 6, 7, 8] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        want.extend_from_slice(&(-9i32).to_le_bytes());
        for v in [1u32, 2, 3, 4, 5, 6, 7, 8] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        want.extend_from_slice(&(-9i32).to_le_bytes());
        assert_eq!(
            body(&SCHeroCandidateListPacket {
                type_: 10,
                candidates: vec![c, c],
            }),
            want
        );
        let mut capped = body(&SCHeroCandidateListPacket {
            type_: 1,
            candidates: vec![c; 21],
        });
        assert_eq!(&capped[4..8], &20u32.to_le_bytes());
        assert_eq!(capped.len(), 8 + 20 * 36);
        capped.truncate(8);

        assert_eq!(
            body(&SCHeroCandidateNotificationPacket { candidate: 7 }),
            vec![7]
        );
        assert_eq!(
            body(&SCHeroElectionMailPacket { type_: 9 }),
            9u32.to_le_bytes()
        );
        assert_eq!(
            body(&SCHeroInfoDeletedPacket { type_: 9 }),
            9u32.to_le_bytes()
        );

        assert_eq!(
            body(&SCHeroEventStatePacket {
                clear_all: true,
                events: vec![
                    HeroEventEntry {
                        event_state: 3,
                        type_: 2,
                        state: 6,
                    },
                    HeroEventEntry {
                        event_state: 5,
                        type_: 0x1234,
                        state: 0,
                    },
                ],
            }),
            {
                let mut x = vec![1u8];
                x.extend_from_slice(&2u32.to_le_bytes());
                x.extend_from_slice(&[3, 2, 0, 0, 0, 6]);
                x.extend_from_slice(&[5, 0x34, 0x12, 0, 0, 0]);
                x
            }
        );

        let info = HeroInfo {
            type1: 1,
            type2: 2,
            type3: 3,
            type4: 4,
            ranking: 5,
            score: 6,
            accum_point: 7,
            state_type: 8,
        };
        let mut want = Vec::new();
        for v in [1u32, 2, 3, 4, 5, 6, 7] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        want.push(8);
        assert_eq!(body(&SCHeroInfoUpdatedPacket { info }), want);
        let mut list = 2u32.to_le_bytes().to_vec();
        list.extend_from_slice(&want);
        list.extend_from_slice(&want);
        assert_eq!(
            body(&SCHeroListPacket {
                infos: vec![info, info]
            }),
            list
        );
        assert_eq!(
            &body(&SCHeroListPacket {
                infos: vec![info; 101]
            })[..4],
            &100u32.to_le_bytes()
        );

        let order = HeroMobilizationOrder {
            type1: 1,
            type2: 2,
            today_count: 3,
            total_count: 4,
        };
        let mut want = vec![9];
        for v in [1u32, 2, 3, 4] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(
            body(&SCHeroMobilizationOrderUpdatedPacket { action: 9, order }),
            want
        );
        assert_eq!(
            body(&SCHeroScoreUpdatedPacket { score: 0x01020304 }),
            0x01020304u32.to_le_bytes()
        );
        let mut want = Vec::new();
        for v in [1u32, 2, 3] {
            want.extend_from_slice(&v.to_le_bytes());
        }
        assert_eq!(
            body(&SCHeroSeasonInfoPacket {
                type_: 1,
                leadership: 2,
                score: 3
            }),
            want
        );
        assert_eq!(body(&SCHeroSeasonOffPacket { type_: 1, score: 2 }), {
            let mut x = 1u32.to_le_bytes().to_vec();
            x.extend_from_slice(&2u32.to_le_bytes());
            x
        });
        assert_eq!(
            body(&SCHeroVotingPacket {
                type_: 1,
                vote_info: 2
            }),
            vec![1, 0, 0, 0, 2]
        );
    }

    #[test]
    fn cs_hero_bodies_decode() {
        fn decode<T: ClientPacket>(bytes: Vec<u8>) -> T {
            let mut s = PacketStream::from_bytes(bytes);
            T::read(&mut s).unwrap()
        }
        assert_eq!(
            decode::<CSHeroAbstainPacket>(9u32.to_le_bytes().to_vec()).type_,
            9
        );
        assert_eq!(
            decode::<CSHeroCandidateListPacket>(Vec::new()),
            CSHeroCandidateListPacket {}
        );
        let mut b = 5u32.to_le_bytes().to_vec();
        b.extend_from_slice(&6u32.to_le_bytes());
        assert_eq!(
            decode::<CSHeroVotingPacket>(b),
            CSHeroVotingPacket { type1: 5, type2: 6 }
        );
    }
}
