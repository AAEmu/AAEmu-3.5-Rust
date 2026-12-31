//! Port of `AAEmu.Game.Models.Game.Units.UnitCustomModelParams` (+ `FaceModel`, `FixedDecalAsset`).

use aaemu_commons::{Marshal, PacketStream, Unmarshal};

/// `UnitCustomModelType`. Stored as the raw byte so unknown values round-trip like the C# enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Default)]
pub struct UnitCustomModelType(pub u8);

impl UnitCustomModelType {
    pub const NONE: Self = Self(0);
    pub const HAIR: Self = Self(1);
    pub const SKIN: Self = Self(2);
    pub const FACE: Self = Self(3);
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct FixedDecalAsset {
    pub asset_id: u32,
    pub asset_weight: f32,
}

impl Marshal for FixedDecalAsset {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.asset_id).write_f32(self.asset_weight);
    }
}

impl Unmarshal for FixedDecalAsset {
    fn read(s: &mut PacketStream) -> aaemu_commons::packet_stream::Result<Self> {
        Ok(Self {
            asset_id: s.read_u32()?,
            asset_weight: s.read_f32()?,
        })
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct FaceModel {
    pub movable_decal_asset_id: u32,
    pub movable_decal_weight: f32,
    pub movable_decal_scale: f32,
    pub movable_decal_rotate: f32,
    pub movable_decal_move_x: i16,
    pub movable_decal_move_y: i16,
    /// 6 fixed decal slots since 3.0.3.0 (4 in 1.2); ids go in two pisc groups of 4 and 2.
    pub fixed_decal_asset: [FixedDecalAsset; 6],
    pub diffuse_map_id: u32,
    pub normal_map_id: u32,
    pub eyelash_map_id: u32,
    pub normal_map_weight: f32,
    pub lip_color: u32,
    pub left_pupil_color: u32,
    pub right_pupil_color: u32,
    pub eyebrow_color: u32,
    pub deco_color: u32,
    pub modifier: Vec<u8>,
}

impl Default for FaceModel {
    fn default() -> Self {
        Self {
            movable_decal_asset_id: 0,
            movable_decal_weight: 0.0,
            movable_decal_scale: 0.0,
            movable_decal_rotate: 0.0,
            movable_decal_move_x: 0,
            movable_decal_move_y: 0,
            fixed_decal_asset: [FixedDecalAsset::default(); 6],
            diffuse_map_id: 0,
            normal_map_id: 0,
            eyelash_map_id: 0,
            normal_map_weight: 0.0,
            lip_color: 0,
            left_pupil_color: 0,
            right_pupil_color: 0,
            eyebrow_color: 0,
            deco_color: 0,
            modifier: vec![0; 128],
        }
    }
}

impl Marshal for FaceModel {
    fn write(&self, s: &mut PacketStream) {
        s.write_u32(self.movable_decal_asset_id)
            .write_f32(self.movable_decal_weight)
            .write_f32(self.movable_decal_scale)
            .write_f32(self.movable_decal_rotate)
            .write_i16(self.movable_decal_move_x)
            .write_i16(self.movable_decal_move_y);
        s.write_pisc(&[
            i64::from(self.fixed_decal_asset[0].asset_id),
            i64::from(self.fixed_decal_asset[1].asset_id),
            i64::from(self.fixed_decal_asset[2].asset_id),
            i64::from(self.fixed_decal_asset[3].asset_id),
        ]);
        s.write_pisc(&[
            i64::from(self.fixed_decal_asset[4].asset_id),
            i64::from(self.fixed_decal_asset[5].asset_id),
        ]);
        s.write_pisc(&[
            i64::from(self.diffuse_map_id),
            i64::from(self.normal_map_id),
            i64::from(self.eyelash_map_id),
        ]);
        for a in &self.fixed_decal_asset {
            s.write_f32(a.asset_weight);
        }
        s.write_f32(self.normal_map_weight)
            .write_u32(self.lip_color)
            .write_u32(self.left_pupil_color)
            .write_u32(self.right_pupil_color)
            .write_u32(self.eyebrow_color)
            .write_u32(self.deco_color)
            .write_bytes_sized(&self.modifier);
    }
}

impl Unmarshal for FaceModel {
    fn read(s: &mut PacketStream) -> aaemu_commons::packet_stream::Result<Self> {
        let movable_decal_asset_id = s.read_u32()?;
        let movable_decal_weight = s.read_f32()?;
        let movable_decal_scale = s.read_f32()?;
        let movable_decal_rotate = s.read_f32()?;
        let movable_decal_move_x = s.read_i16()?;
        let movable_decal_move_y = s.read_i16()?;
        let ids4 = s.read_pisc(4)?;
        let ids2 = s.read_pisc(2)?;
        let maps = s.read_pisc(3)?;
        let mut fixed_decal_asset = [FixedDecalAsset::default(); 6];
        for i in 0..4 {
            fixed_decal_asset[i].asset_id = ids4[i] as u32;
        }
        for i in 0..2 {
            fixed_decal_asset[4 + i].asset_id = ids2[i] as u32;
        }
        for a in &mut fixed_decal_asset {
            a.asset_weight = s.read_f32()?;
        }
        Ok(Self {
            movable_decal_asset_id,
            movable_decal_weight,
            movable_decal_scale,
            movable_decal_rotate,
            movable_decal_move_x,
            movable_decal_move_y,
            fixed_decal_asset,
            diffuse_map_id: maps[0] as u32,
            normal_map_id: maps[1] as u32,
            eyelash_map_id: maps[2] as u32,
            normal_map_weight: s.read_f32()?,
            lip_color: s.read_u32()?,
            left_pupil_color: s.read_u32()?,
            right_pupil_color: s.read_u32()?,
            eyebrow_color: s.read_u32()?,
            deco_color: s.read_u32()?,
            modifier: s.read_bytes_sized()?,
        })
    }
}

/// `UnitCustomModelParams` (3.5 wire layout, `CustomModel_0600`): the appearance blob stored in
/// `characters.unit_model_params` and written into `CharacterList` / `CharacterState` / unit
/// state. The `kind` byte (`Ext`) gates the blocks: hair (6 fields), skin (4 fields), face.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UnitCustomModelParams {
    pub kind: UnitCustomModelType,
    pub hair_color_id: u32,
    pub horn_color_id: u32,
    pub default_hair_color: u32,
    pub two_tone_hair: u32,
    pub two_tone_first_width: f32,
    pub two_tone_second_width: f32,
    pub skin_color_id: u32,
    pub model_id: u32,
    pub body_normal_map_id: u32,
    pub body_normal_map_weight: f32,
    /// Present when `kind >= Face` (created by `SetType`, like the C# constructor).
    pub face: Option<FaceModel>,
}

impl UnitCustomModelParams {
    /// `SetType`: (re)creates the face block when the new kind reaches `Face`.
    pub fn set_kind(&mut self, kind: UnitCustomModelType) {
        self.kind = kind;
        if self.kind >= UnitCustomModelType::FACE {
            self.face = Some(FaceModel::default());
        }
    }

    /// Same contract as `creation_modifier_allowed` from the 1.2 port: appearance data received
    /// from the client must not carry an unbounded modifier blob.
    pub fn creation_modifier_allowed(&self) -> bool {
        self.face
            .as_ref()
            .is_none_or(|face| face.modifier.len() <= 1024)
    }
}

impl Marshal for UnitCustomModelParams {
    fn write(&self, s: &mut PacketStream) {
        s.write_u8(self.kind.0);
        if self.kind < UnitCustomModelType::HAIR {
            return;
        }
        s.write_u32(self.hair_color_id)
            .write_u32(self.horn_color_id)
            .write_u32(self.default_hair_color)
            .write_u32(self.two_tone_hair)
            .write_f32(self.two_tone_first_width)
            .write_f32(self.two_tone_second_width);
        if self.kind < UnitCustomModelType::SKIN {
            return;
        }
        s.write_u32(self.skin_color_id)
            .write_u32(self.model_id)
            .write_u32(self.body_normal_map_id)
            .write_f32(self.body_normal_map_weight);
        if self.kind < UnitCustomModelType::FACE {
            return;
        }
        // The C# would throw on a null Face here; SetType always creates it.
        self.face.clone().unwrap_or_default().write(s);
    }
}

impl Unmarshal for UnitCustomModelParams {
    fn read(s: &mut PacketStream) -> aaemu_commons::packet_stream::Result<Self> {
        let kind = UnitCustomModelType(s.read_u8()?);
        let mut p = Self {
            kind,
            ..Self::default()
        };
        if kind <= UnitCustomModelType::NONE {
            return Ok(p);
        }
        p.hair_color_id = s.read_u32()?;
        p.horn_color_id = s.read_u32()?;
        p.default_hair_color = s.read_u32()?;
        p.two_tone_hair = s.read_u32()?;
        p.two_tone_first_width = s.read_f32()?;
        p.two_tone_second_width = s.read_f32()?;
        if kind <= UnitCustomModelType::HAIR {
            return Ok(p);
        }
        p.skin_color_id = s.read_u32()?;
        p.model_id = s.read_u32()?;
        p.body_normal_map_id = s.read_u32()?;
        p.body_normal_map_weight = s.read_f32()?;
        if kind <= UnitCustomModelType::SKIN {
            return Ok(p);
        }
        p.face = Some(s.read()?);
        Ok(p)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn official_35_model_params_roundtrip_is_byte_exact() {
        // 253 bytes cut from the official 2026-02-14 3.5 capture, SCCharacterState (0x17E):
        // Ext 3, hair block, skin block, FaceModel with 6 fixed decals (pisc 4+2) and 3 maps,
        // 6 decal weights + normal map weight, colours, 128-byte modifier blob.
        let hex = concat!(
            "030000000000000000000000FFE100E1FF9A99993E9A99993E1000000000000000000000000000",
            "803F000000000000803F0000803F000000000000000044008401CE190100000000001900000080",
            "3FB81E053F0000803F0000803F0000803F0000803F0000803FFF6A6FFF250037FF963E03FF2011",
            "02FF0000000080000000E8EA00120000010000000000DA0000000000000000FE51D500D2000000",
            "CF0014000000000000CE10110000010001000000FF000000002F000000001D09175C000000D8E8",
            "00001FC59CFFD8F6F7000000000000000000000000000000000000000000000000000000000000",
            "00000000000000000000000000000000000000"
        );
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap())
            .collect();
        assert_eq!(bytes.len(), 253);
        let p: UnitCustomModelParams = PacketStream::from_bytes(bytes.clone()).read().unwrap();
        assert_eq!(p.kind, UnitCustomModelType::FACE);
        assert_eq!(p.hair_color_id, 0);
        assert_eq!(p.default_hair_color, 0xff00_0000);
        assert_eq!(p.two_tone_hair, 0xffe1_00e1);
        assert_eq!(p.skin_color_id, 16);
        assert_eq!(p.body_normal_map_weight, 1.0);
        let face = p.face.as_ref().unwrap();
        assert_eq!(face.fixed_decal_asset[1].asset_id, 388);
        assert_eq!(face.fixed_decal_asset[2].asset_id, 206);
        assert_eq!(face.fixed_decal_asset[3].asset_id, 281);
        assert_eq!(face.normal_map_id, 25);
        assert_eq!(face.fixed_decal_asset[1].asset_weight, 0.52);
        assert_eq!(face.lip_color, 0xff6f_6aff);
        assert_eq!(face.modifier.len(), 128);
        let mut out = PacketStream::new();
        p.write(&mut out);
        assert_eq!(out.as_bytes(), &bytes[..]);
    }

    #[test]
    fn kind_gates_the_optional_blocks() {
        let hair = UnitCustomModelParams {
            kind: UnitCustomModelType::HAIR,
            hair_color_id: 7,
            ..Default::default()
        };
        let mut s = PacketStream::new();
        hair.write(&mut s);
        assert_eq!(s.len(), 1 + 24);
        let mut back = PacketStream::from_bytes(s.into_bytes());
        assert_eq!(back.read::<UnitCustomModelParams>().unwrap(), hair);

        let mut p = UnitCustomModelParams::default();
        p.set_kind(UnitCustomModelType::FACE);
        p.face.as_mut().unwrap().lip_color = 0x11223344;
        p.face.as_mut().unwrap().movable_decal_move_x = -3;
        let mut s = PacketStream::new();
        p.write(&mut s);
        assert_eq!(
            s.len(),
            1 + 24 + 16 + 16 + 4 + 5 + 3 + 4 + 6 * 4 + 4 + 20 + 2 + 128
        );
        let mut back = PacketStream::from_bytes(s.into_bytes());
        let got: UnitCustomModelParams = back.read().unwrap();
        assert_eq!(got, p);
    }

    #[test]
    fn creation_modifier_is_bounded_without_changing_the_stored_format() {
        let mut params = UnitCustomModelParams::default();
        params.set_kind(UnitCustomModelType::FACE);
        assert!(params.creation_modifier_allowed());
        params.face.as_mut().unwrap().modifier.resize(1024, 0);
        assert!(params.creation_modifier_allowed());
        params.face.as_mut().unwrap().modifier.push(0);
        assert!(!params.creation_modifier_allowed());
    }
}
