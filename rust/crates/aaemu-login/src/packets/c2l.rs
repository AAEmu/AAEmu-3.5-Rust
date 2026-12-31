//! Client -> login server packets (`AAEmu.Login.Core.Packets.C2L`).
//!
//! All reads use the lenient C# `PacketStream` semantics (see [`crate::lenient`]).

use aaemu_commons::PacketStream;

use super::PacketError;
use crate::lenient::LenientRead;
use crate::models::{AccountId, GameServerId};

/// `CLOffsets` - opcodes of the 3.5 client `skills/x2game` (verified from the packet class
/// constructors: `CARequestAuth` 1, `CARequestWebAuth` 2, `CARequestAuthTencent` 3,
/// `CARequestAuthGameOn` 4, `CARequestAuthTrion` 5, `CARequestAuthMailRu` 6,
/// `CARequestReconnect` 15, `CARequestAuthPlaywith` 16).
pub mod opcodes {
    pub const CA_REQUEST_AUTH: u16 = 0x001;
    /// `CARequestWebAuthPacket` (0x002).
    pub const CA_REQUEST_WEB_AUTH: u16 = 0x002;
    pub const CA_REQUEST_AUTH_TENCENT: u16 = 0x003;
    pub const CA_REQUEST_AUTH_GAME_ON: u16 = 0x004;
    pub const CA_REQUEST_AUTH_TRION: u16 = 0x005;
    pub const CA_REQUEST_AUTH_MAIL_RU: u16 = 0x006;
    pub const CA_CHALLENGE_RESPONSE: u16 = 0x007;
    pub const CA_CHALLENGE_RESPONSE2: u16 = 0x008;
    pub const CA_OTP_NUMBER: u16 = 0x009;
    pub const CA_PC_CERT_NUMBER: u16 = 0x00b;
    pub const CA_LIST_WORLD: u16 = 0x00c;
    pub const CA_ENTER_WORLD: u16 = 0x00d;
    pub const CA_CANCEL_ENTER_WORLD: u16 = 0x00e;
    pub const CA_REQUEST_RECONNECT: u16 = 0x00f;
    /// `CARequestAuthPlaywithPacket` (0x010).
    pub const CA_REQUEST_AUTH_PLAYWITH: u16 = 0x010;
}

/// `CARequestAuthPacket`: request authentication (starts the Korea challenge flow).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaRequestAuth {
    pub p_from: u32,
    pub p_to: u32,
    pub svc: u8,
    pub dev: bool,
    pub account: String,
    pub mac: Vec<u8>,
    pub mac2: Vec<u8>,
    pub cpu: u64,
}

impl CaRequestAuth {
    pub fn read(s: &mut PacketStream) -> Result<Self, PacketError> {
        Ok(Self {
            p_from: s.l_u32(),
            p_to: s.l_u32(),
            svc: s.l_u8(),
            dev: s.l_bool(),
            account: s.l_string(),
            mac: s.l_bytes_sized()?,
            mac2: s.l_bytes_sized()?,
            cpu: s.l_u64(),
        })
    }
}

/// `CARequestWebAuthPacket` (0x002): same 3.5 body as [`CaRequestAuth`] (`pFrom`, `pTo`, `svc`,
/// `dev`, `auth`, `mac`, `mac2`, `cpu`). C# 3.5 registers this body under
/// `CARequestAuthTencentPacket` and starts the Korea auth flow.
pub type CaRequestWebAuth = CaRequestAuth;

/// `CARequestAuthTencentPacket` (0x003): 3.5 layout `{u32 pFrom, u32 pTo, bool dev, u32 qqno,
/// u16 len, bytes sig, bytes key, bytes mac, u8 worldId, str netbarSig}`; all three byte arrays
/// are length-prefixed. C# 3.5 names this body `CARequestAuthGameOnPacket` and ignores it.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaRequestAuthTencent {
    pub p_from: u32,
    pub p_to: u32,
    pub dev: bool,
    pub qqno: u32,
    pub len: u16,
    pub sig: Vec<u8>,
    pub key: Vec<u8>,
    pub mac: Vec<u8>,
    pub world_id: u8,
    pub netbar_sig: String,
}

impl CaRequestAuthTencent {
    pub fn read(s: &mut PacketStream) -> Result<Self, PacketError> {
        Ok(Self {
            p_from: s.l_u32(),
            p_to: s.l_u32(),
            dev: s.l_bool(),
            qqno: s.l_u32(),
            len: s.l_u16(),
            sig: s.l_bytes_sized()?,
            key: s.l_bytes_sized()?,
            mac: s.l_bytes_sized()?,
            world_id: s.l_u8(),
            netbar_sig: s.l_string(),
        })
    }
}

/// `CARequestAuthGameOnPacket` (0x004): 3.5 layout `{u32 pFrom, u32 pTo, bool dev, bytes mac,
/// str param, str si}`; C# 3.5 calls it `CARequestAuthPacket_0x004` and parses the XML ticket
/// from `param` to log in with the SHA-256 password hash.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct CaRequestAuthGameOn {
    pub p_from: u32,
    pub p_to: u32,
    pub dev: bool,
    pub mac: Vec<u8>,
    pub param: String,
    pub signature: String,
    pub username: Option<String>,
    /// Hex-encoded SHA-256 of the password.
    pub password: Option<String>,
}

impl std::fmt::Debug for CaRequestAuthGameOn {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CaRequestAuthGameOn")
            .finish_non_exhaustive()
    }
}

impl CaRequestAuthGameOn {
    pub fn read(s: &mut PacketStream) -> Result<Self, PacketError> {
        let mut p = Self {
            p_from: s.l_u32(),
            p_to: s.l_u32(),
            dev: s.l_bool(),
            mac: s.l_bytes_sized()?,
            param: s.l_string(),
            signature: s.l_string(),
            username: None,
            password: None,
        };
        let (u, pw) = super::parse_auth_ticket(&p.param)?;
        match (u, pw) {
            (Some(u), Some(pw)) if !u.trim().is_empty() && !pw.trim().is_empty() => {
                p.username = Some(u);
                p.password = Some(pw);
            }
            _ => tracing::debug!("RequestAuth_004: username or password is empty or whitespace"),
        }
        Ok(p)
    }
}

/// `CARequestAuthPlaywithPacket` (0x010): 3.5 layout `{u32 pFrom, u32 pTo, bool dev, bytes mac,
/// u8 worldId, str id, str otp}`. Its `Debug` redacts the OTP.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct CaRequestAuthPlaywith {
    pub p_from: u32,
    pub p_to: u32,
    pub dev: bool,
    pub mac: Vec<u8>,
    pub world_id: u8,
    pub id: String,
    pub otp: String,
}

impl std::fmt::Debug for CaRequestAuthPlaywith {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CaRequestAuthPlaywith")
            .field("p_from", &self.p_from)
            .field("p_to", &self.p_to)
            .field("dev", &self.dev)
            .field("mac", &self.mac)
            .field("world_id", &self.world_id)
            .field("id", &self.id)
            .field("otp", &"<redacted>")
            .finish()
    }
}

impl CaRequestAuthPlaywith {
    pub fn read(s: &mut PacketStream) -> Result<Self, PacketError> {
        Ok(Self {
            p_from: s.l_u32(),
            p_to: s.l_u32(),
            dev: s.l_bool(),
            mac: s.l_bytes_sized()?,
            world_id: s.l_u8(),
            id: s.l_string(),
            otp: s.l_string(),
        })
    }
}

/// `CARequestAuthTrionPacket`: Trion ticket login (an XML ticket with username/password).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct CaRequestAuthTrion {
    pub p_from: u32,
    pub p_to: u32,
    pub dev: bool,
    pub mac: Vec<u8>,
    pub ticket: String,
    pub signature: String,
    pub is_last: bool,
    pub username: Option<String>,
    /// Hex-encoded SHA-256 of the password.
    pub password: Option<String>,
}

impl std::fmt::Debug for CaRequestAuthTrion {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CaRequestAuthTrion").finish_non_exhaustive()
    }
}

impl CaRequestAuthTrion {
    pub fn read(s: &mut PacketStream) -> Result<Self, PacketError> {
        let mut p = Self {
            p_from: s.l_u32(),
            p_to: s.l_u32(),
            dev: s.l_bool(),
            mac: s.l_bytes_sized()?,
            ticket: s.l_string(),
            signature: s.l_string(),
            is_last: s.l_bool(),
            username: None,
            password: None,
        };
        let (username, password) = super::parse_auth_ticket(&p.ticket)?;
        match (username, password) {
            (Some(u), Some(pw)) if !u.trim().is_empty() && !pw.trim().is_empty() => {
                p.username = Some(u);
                p.password = Some(pw);
            }
            _ => tracing::debug!("RequestAuthTrion: username or password is empty or whitespace"),
        }
        Ok(p)
    }
}

/// `CARequestAuthMailRuPacket`: Mail.Ru login (the token is used as a SHA-256 password hash).
#[derive(Clone, Default, PartialEq, Eq)]
pub struct CaRequestAuthMailRu {
    pub p_from: u32,
    pub p_to: u32,
    pub dev: bool,
    pub mac: Vec<u8>,
    /// The Mail.Ru user id.
    pub id: String,
    /// The authentication token provided by Mail.Ru.
    pub token: Vec<u8>,
}

impl std::fmt::Debug for CaRequestAuthMailRu {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CaRequestAuthMailRu")
            .finish_non_exhaustive()
    }
}

impl CaRequestAuthMailRu {
    pub fn read(s: &mut PacketStream) -> Result<Self, PacketError> {
        Ok(Self {
            p_from: s.l_u32(),
            p_to: s.l_u32(),
            dev: s.l_bool(),
            mac: s.l_bytes_sized()?,
            id: s.l_string(),
            token: s.l_bytes_sized()?,
        })
    }
}

/// `CAChallengeResponsePacket`: response to the V1 Korea challenge (V1 is never issued).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaChallengeResponse {
    /// 4 AES-encrypted challenge uint32 values.
    pub ch: [u32; 4],
    /// 32 raw bytes containing the AES-encrypted plaintext password (V1 only).
    pub pw: Vec<u8>,
}

impl CaChallengeResponse {
    pub fn read(s: &mut PacketStream) -> Self {
        let mut ch = [0u32; 4];
        for v in &mut ch {
            *v = s.l_u32();
        }
        Self {
            ch,
            pw: s.l_bytes(32),
        }
    }
}

/// `CAChallengeResponse2Packet`: response to the V2 Korea challenge.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaChallengeResponse2 {
    /// 8 AES-encrypted challenge uint32 values.
    pub ch: [u32; 8],
}

impl CaChallengeResponse2 {
    pub fn read(s: &mut PacketStream) -> Self {
        let mut ch = [0u32; 8];
        for v in &mut ch {
            *v = s.l_u32();
        }
        Self { ch }
    }
}

/// `CAOtpNumberPacket`: OTP second factor. Its `Debug` redacts the code.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct CaOtpNumber {
    pub otp_number: String,
}

impl std::fmt::Debug for CaOtpNumber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CaOtpNumber")
            .field("otp_number", &"<redacted>")
            .finish()
    }
}

impl CaOtpNumber {
    pub fn read(s: &mut PacketStream) -> Self {
        Self {
            otp_number: s.l_string(),
        } // TODO but on old client length const 8
    }
}

/// `CAPcCertNumberPacket`. Its `Debug` redacts the PIN.
#[derive(Clone, Default, PartialEq, Eq)]
pub struct CaPcCertNumber {
    pub cert_number: String,
}

impl std::fmt::Debug for CaPcCertNumber {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("CaPcCertNumber")
            .field("cert_number", &"<redacted>")
            .finish()
    }
}

impl CaPcCertNumber {
    pub fn read(s: &mut PacketStream) -> Self {
        // Nexon Simple Authentication Number? https://easyprotect.nexon.com/
        Self {
            cert_number: s.l_string(),
        } // TODO but on old client length const 8
    }
}

/// `CAListWorldPacket`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaListWorld {
    pub flag: u64,
}

impl CaListWorld {
    pub fn read(s: &mut PacketStream) -> Self {
        Self { flag: s.l_u64() }
    }
}

/// `CAEnterWorldPacket`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaEnterWorld {
    pub flag: u64,
    pub gs_id: GameServerId,
}

impl CaEnterWorld {
    pub fn read(s: &mut PacketStream) -> Self {
        Self {
            flag: s.l_u64(),
            gs_id: GameServerId(s.l_u8()),
        }
    }
}

/// `CACancelEnterWorldPacket`.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaCancelEnterWorld {
    pub world_id: u8,
}

impl CaCancelEnterWorld {
    pub fn read(s: &mut PacketStream) -> Self {
        Self { world_id: s.l_u8() } // diw -> world id
    }
}

/// `CARequestReconnectPacket`: in 3.5 `AccountId` is read as `u64` (the server keeps the `u32`
/// database id, so upper bytes must be zero).
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct CaRequestReconnect {
    pub p_from: u32,
    pub p_to: u32,
    pub account_id: AccountId,
    pub gs_id: GameServerId,
    pub cookie: u32,
    pub mac: Vec<u8>,
}

impl CaRequestReconnect {
    pub fn read(s: &mut PacketStream) -> Result<Self, PacketError> {
        let p_from = s.l_u32();
        let p_to = s.l_u32();
        let account_id = AccountId(s.l_u64() as u32);
        let gs_id = GameServerId(s.l_u8());
        let cookie = s.l_u32();
        let mac_len = s.l_u16();
        let mac = s.l_bytes(usize::from(mac_len));
        Ok(Self {
            p_from,
            p_to,
            account_id,
            gs_id,
            cookie,
            mac,
        })
    }
}

/// A decoded C2L packet (every packet registered in `PacketHandlers.ServiceCollectionExtensions`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum C2lPacket {
    RequestAuth(CaRequestAuth),
    RequestWebAuth(CaRequestWebAuth),
    RequestAuthTencent(CaRequestAuthTencent),
    RequestAuthGameOn(CaRequestAuthGameOn),
    RequestAuthTrion(CaRequestAuthTrion),
    RequestAuthMailRu(CaRequestAuthMailRu),
    RequestAuthPlaywith(CaRequestAuthPlaywith),
    ChallengeResponse(CaChallengeResponse),
    ChallengeResponse2(CaChallengeResponse2),
    OtpNumber(CaOtpNumber),
    ListWorld(CaListWorld),
    EnterWorld(CaEnterWorld),
    PcCertNumber(CaPcCertNumber),
    CancelEnterWorld(CaCancelEnterWorld),
    RequestReconnect(CaRequestReconnect),
}

impl C2lPacket {
    /// Decodes the body for `opcode`; `Ok(None)` for an unknown opcode.
    pub fn decode(opcode: u16, s: &mut PacketStream) -> Result<Option<Self>, PacketError> {
        use opcodes::*;
        Ok(Some(match opcode {
            CA_REQUEST_AUTH => Self::RequestAuth(CaRequestAuth::read(s)?),
            CA_REQUEST_WEB_AUTH => Self::RequestWebAuth(CaRequestWebAuth::read(s)?),
            CA_REQUEST_AUTH_TENCENT => Self::RequestAuthTencent(CaRequestAuthTencent::read(s)?),
            CA_REQUEST_AUTH_GAME_ON => Self::RequestAuthGameOn(CaRequestAuthGameOn::read(s)?),
            CA_REQUEST_AUTH_TRION => Self::RequestAuthTrion(CaRequestAuthTrion::read(s)?),
            CA_REQUEST_AUTH_MAIL_RU => Self::RequestAuthMailRu(CaRequestAuthMailRu::read(s)?),
            CA_REQUEST_AUTH_PLAYWITH => Self::RequestAuthPlaywith(CaRequestAuthPlaywith::read(s)?),
            CA_CHALLENGE_RESPONSE => Self::ChallengeResponse(CaChallengeResponse::read(s)),
            CA_CHALLENGE_RESPONSE2 => Self::ChallengeResponse2(CaChallengeResponse2::read(s)),
            CA_OTP_NUMBER => Self::OtpNumber(CaOtpNumber::read(s)),
            CA_LIST_WORLD => Self::ListWorld(CaListWorld::read(s)),
            CA_ENTER_WORLD => Self::EnterWorld(CaEnterWorld::read(s)),
            CA_PC_CERT_NUMBER => Self::PcCertNumber(CaPcCertNumber::read(s)),
            CA_CANCEL_ENTER_WORLD => Self::CancelEnterWorld(CaCancelEnterWorld::read(s)),
            CA_REQUEST_RECONNECT => Self::RequestReconnect(CaRequestReconnect::read(s)?),
            _ => return Ok(None),
        }))
    }

    /// The C# class name, for logging.
    pub fn name(&self) -> &'static str {
        match self {
            Self::RequestAuth(_) => "CARequestAuthPacket",
            Self::RequestWebAuth(_) => "CARequestWebAuthPacket",
            Self::RequestAuthTencent(_) => "CARequestAuthTencentPacket",
            Self::RequestAuthGameOn(_) => "CARequestAuthGameOnPacket",
            Self::RequestAuthTrion(_) => "CARequestAuthTrionPacket",
            Self::RequestAuthMailRu(_) => "CARequestAuthMailRuPacket",
            Self::RequestAuthPlaywith(_) => "CARequestAuthPlaywithPacket",
            Self::ChallengeResponse(_) => "CAChallengeResponsePacket",
            Self::ChallengeResponse2(_) => "CAChallengeResponse2Packet",
            Self::OtpNumber(_) => "CAOtpNumberPacket",
            Self::ListWorld(_) => "CAListWorldPacket",
            Self::EnterWorld(_) => "CAEnterWorldPacket",
            Self::PcCertNumber(_) => "CAPcCertNumberPacket",
            Self::CancelEnterWorld(_) => "CACancelEnterWorldPacket",
            Self::RequestReconnect(_) => "CARequestReconnectPacket",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn body(build: impl FnOnce(&mut PacketStream)) -> PacketStream {
        let mut s = PacketStream::new();
        build(&mut s);
        PacketStream::from_bytes(s.into_bytes())
    }

    #[test]
    fn request_auth() {
        let mut s = body(|s| {
            s.write_u32(1)
                .write_u32(2)
                .write_u8(3)
                .write_bool(true)
                .write_str("user");
            s.write_bytes_sized(&[1, 2])
                .write_bytes_sized(&[])
                .write_u64(99);
        });
        let p = CaRequestAuth::read(&mut s).unwrap();
        assert_eq!(p.account, "user");
        assert_eq!(p.mac, vec![1, 2]);
        assert_eq!(p.cpu, 99);
        assert!(p.dev);
    }

    #[test]
    fn trion_ticket_of_the_launcher() {
        // Byte-for-byte what the AAEmu launchers (public C# one and `aaemu-launcher`) put in
        // the ticket, including the malformed `encoding="UTF - 8"` and `version = "1.2"`.
        let ticket = "<?xml version=\"1.0\" encoding=\"UTF - 8\" standalone=\"yes\"?>\
                      <authTicket version = \"1.2\"><storeToken>1</storeToken>\
                      <username>bob</username><password>abc123</password></authTicket>";
        let mut s = body(|s| {
            s.write_u32(0)
                .write_u32(0)
                .write_bool(false)
                .write_bytes_sized(&[0; 6]);
            s.write_str(ticket).write_str("dGVzdA==").write_bool(true);
        });
        let p = CaRequestAuthTrion::read(&mut s).unwrap();
        assert_eq!(p.username.as_deref(), Some("bob"));
        assert_eq!(p.password.as_deref(), Some("abc123"));
    }

    #[test]
    fn trion_ticket() {
        let ticket = "<ticket><username>bob</username><password>ABCDEF</password></ticket>";
        let mut s = body(|s| {
            s.write_u32(0)
                .write_u32(0)
                .write_bool(false)
                .write_bytes_sized(&[0; 6]);
            s.write_str(ticket).write_str("sig").write_bool(true);
        });
        let p = CaRequestAuthTrion::read(&mut s).unwrap();
        assert_eq!(p.username.as_deref(), Some("bob"));
        assert_eq!(p.password.as_deref(), Some("ABCDEF"));

        let mut s = body(|s| {
            s.write_u32(0)
                .write_u32(0)
                .write_bool(false)
                .write_bytes_sized(&[]);
            s.write_str("<ticket><username> </username></ticket>")
                .write_str("")
                .write_bool(true);
        });
        let p = CaRequestAuthTrion::read(&mut s).unwrap();
        assert_eq!(p.username, None);

        let mut s = body(|s| {
            s.write_u32(0)
                .write_u32(0)
                .write_bool(false)
                .write_bytes_sized(&[]);
            s.write_str("<broken").write_str("").write_bool(true);
        });
        assert!(CaRequestAuthTrion::read(&mut s).is_err());
    }

    #[test]
    fn fixed_layouts() {
        let mut s = body(|s| {
            s.write_u64(0x1122).write_u8(3);
        });
        assert_eq!(
            CaEnterWorld::read(&mut s),
            CaEnterWorld {
                flag: 0x1122,
                gs_id: GameServerId(3)
            }
        );

        let mut s = body(|s| {
            s.write_u32(1)
                .write_u32(2)
                .write_u64(42)
                .write_u8(1)
                .write_u32(0xC0FFEE)
                .write_u16(2)
                .write_raw(&[9, 8]);
        });
        let p = CaRequestReconnect::read(&mut s).unwrap();
        assert_eq!(
            (p.account_id, p.gs_id, p.cookie, p.mac),
            (AccountId(42), GameServerId(1), 0xC0FFEE, vec![9, 8])
        );

        let mut s = body(|s| {
            for i in 0..8 {
                s.write_u32(i);
            }
        });
        assert_eq!(
            CaChallengeResponse2::read(&mut s).ch,
            [0, 1, 2, 3, 4, 5, 6, 7]
        );

        // Truncated: lenient reads give zeros, like the C# client code path.
        let mut s = PacketStream::from_bytes(vec![1, 0, 0, 0]);
        assert_eq!(
            CaChallengeResponse2::read(&mut s).ch,
            [1, 0, 0, 0, 0, 0, 0, 0]
        );
    }

    #[test]
    fn opcodes_match_csharp_3_5() {
        // `AAEmu.Login.Core.Packets.C2L.CLOffsets` (3.5.3.0 r350000 AAClassic).
        use opcodes::*;
        let table = [
            (CA_REQUEST_AUTH, 0x001),
            (CA_REQUEST_WEB_AUTH, 0x002),
            (CA_REQUEST_AUTH_TENCENT, 0x003),
            (CA_REQUEST_AUTH_GAME_ON, 0x004),
            (CA_REQUEST_AUTH_TRION, 0x005),
            (CA_REQUEST_AUTH_MAIL_RU, 0x006),
            (CA_CHALLENGE_RESPONSE, 0x007),
            (CA_CHALLENGE_RESPONSE2, 0x008),
            (CA_OTP_NUMBER, 0x009),
            (CA_PC_CERT_NUMBER, 0x00b),
            (CA_LIST_WORLD, 0x00c),
            (CA_ENTER_WORLD, 0x00d),
            (CA_CANCEL_ENTER_WORLD, 0x00e),
            (CA_REQUEST_RECONNECT, 0x00f),
            (CA_REQUEST_AUTH_PLAYWITH, 0x010),
        ];
        for (op, expected) in table {
            assert_eq!(op, expected);
        }
        // 0x00a is unassigned in the 3.5 client.
        let mut s = PacketStream::new();
        assert_eq!(C2lPacket::decode(0x00a, &mut s).unwrap(), None);
    }

    #[test]
    fn registered_packets_decode() {
        let mut s = body(|s| {
            s.write_str("123456");
        });
        assert_eq!(
            C2lPacket::decode(opcodes::CA_OTP_NUMBER, &mut s).unwrap(),
            Some(C2lPacket::OtpNumber(CaOtpNumber {
                otp_number: "123456".into()
            }))
        );
        let mut s = body(|s| {
            s.write_u64(7);
        });
        assert_eq!(
            C2lPacket::decode(opcodes::CA_LIST_WORLD, &mut s).unwrap(),
            Some(C2lPacket::ListWorld(CaListWorld { flag: 7 }))
        );
        let mut s = body(|s| {
            s.write_u64(0).write_u8(2);
        });
        assert_eq!(
            C2lPacket::decode(opcodes::CA_ENTER_WORLD, &mut s).unwrap(),
            Some(C2lPacket::EnterWorld(CaEnterWorld {
                flag: 0,
                gs_id: GameServerId(2)
            }))
        );
        // 0x002 `CARequestWebAuthPacket` (x2game `sub_3C039C20`): same body as
        // `CARequestAuthPacket`; `auth` is length-prefixed, mac/mac2 are length-prefixed 8-byte
        // values in the client.
        let mut s = body(|s| {
            s.write_u32(10)
                .write_u32(8)
                .write_u8(3)
                .write_bool(true)
                .write_str("webuser");
            s.write_bytes_sized(&[1; 8])
                .write_bytes_sized(&[2; 8])
                .write_u64(0x0102_0304_0506_0708);
        });
        assert_eq!(
            C2lPacket::decode(opcodes::CA_REQUEST_WEB_AUTH, &mut s).unwrap(),
            Some(C2lPacket::RequestWebAuth(CaRequestAuth {
                p_from: 10,
                p_to: 8,
                svc: 3,
                dev: true,
                account: "webuser".into(),
                mac: vec![1; 8],
                mac2: vec![2; 8],
                cpu: 0x0102_0304_0506_0708,
            }))
        );

        // 0x003 `CARequestAuthTencentPacket` (x2game): qqno/sig/key/mac body, all byte arrays
        // are length-prefixed (C# 3.5 names this body `CARequestAuthGameOnPacket` and ignores it).
        let mut s = body(|s| {
            s.write_u32(10)
                .write_u32(8)
                .write_bool(true)
                .write_u32(12345)
                .write_u16(3);
            s.write_bytes_sized(&[0xAB; 3])
                .write_bytes_sized(&[0xCD; 2])
                .write_bytes_sized(&[0xEF; 1])
                .write_u8(7)
                .write_str("netbar");
        });
        match C2lPacket::decode(opcodes::CA_REQUEST_AUTH_TENCENT, &mut s).unwrap() {
            Some(C2lPacket::RequestAuthTencent(p)) => {
                assert_eq!((p.p_from, p.p_to, p.dev), (10, 8, true));
                assert_eq!((p.qqno, p.len), (12345, 3));
                assert_eq!(p.sig, vec![0xAB; 3]);
                assert_eq!(p.key, vec![0xCD; 2]);
                assert_eq!(p.mac, vec![0xEF; 1]);
                assert_eq!((p.world_id, p.netbar_sig.as_str()), (7, "netbar"));
            }
            other => panic!("unexpected {other:?}"),
        }

        // 0x004 `CARequestAuthGameOnPacket` (x2game): XML `param`/`signature` body.
        let ticket = "<ticket><username>bob</username><password>abc123</password></ticket>";
        let mut s = body(|s| {
            s.write_u32(1)
                .write_u32(2)
                .write_bool(false)
                .write_bytes_sized(&[9, 8]);
            s.write_str(ticket).write_str("sig");
        });
        match C2lPacket::decode(opcodes::CA_REQUEST_AUTH_GAME_ON, &mut s).unwrap() {
            Some(C2lPacket::RequestAuthGameOn(p)) => {
                assert_eq!((p.p_from, p.p_to, p.dev), (1, 2, false));
                assert_eq!(p.mac, vec![9, 8]);
                assert_eq!(p.param, ticket);
                assert_eq!(p.signature, "sig");
                assert_eq!(p.username.as_deref(), Some("bob"));
                assert_eq!(p.password.as_deref(), Some("abc123"));
            }
            other => panic!("unexpected {other:?}"),
        }

        // 0x010 `CARequestAuthPlaywithPacket` (x2game `sub_3C0396E0`): mac is a length-prefixed
        // 8-byte value, `id` is length-prefixed, and `otp` is sent as a fixed 16-byte buffer
        // (trailing NULs). It is redacted in Debug.
        let mut s = body(|s| {
            s.write_u32(10)
                .write_u32(8)
                .write_bool(true)
                .write_bytes_sized(&[4; 8]);
            s.write_u8(6)
                .write_str("playuser")
                .write_bytes_sized(b"123456\0\0\0\0\0\0\0\0\0\0");
        });
        match C2lPacket::decode(opcodes::CA_REQUEST_AUTH_PLAYWITH, &mut s).unwrap() {
            Some(C2lPacket::RequestAuthPlaywith(p)) => {
                assert_eq!((p.p_from, p.p_to, p.dev), (10, 8, true));
                assert_eq!(p.mac, vec![4; 8]);
                assert_eq!(
                    (p.world_id, p.id.as_str(), p.otp.as_str()),
                    (6, "playuser", "123456")
                );
                let dbg = format!("{p:?}");
                assert!(dbg.contains("<redacted>") && !dbg.contains("123456"));
            }
            other => panic!("unexpected {other:?}"),
        }
    }

    #[test]
    fn otp_and_cert_debug_redact_secrets() {
        let otp = format!(
            "{:?}",
            CaOtpNumber {
                otp_number: "12345678".into()
            }
        );
        assert!(otp.contains("<redacted>") && !otp.contains("12345678"));
        let cert = format!(
            "{:?}",
            CaPcCertNumber {
                cert_number: "87654321".into()
            }
        );
        assert!(cert.contains("<redacted>") && !cert.contains("87654321"));
    }

    #[test]
    fn unknown_opcode() {
        let mut s = PacketStream::new();
        assert_eq!(C2lPacket::decode(0x0FF, &mut s).unwrap(), None);
    }
}
