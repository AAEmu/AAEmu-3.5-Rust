//! Bounded PROXY protocol prelude for client-first TCP listeners.

use std::io;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr};
use std::time::Duration;

use bytes::BytesMut;
use serde::Deserialize;
use tokio::io::{AsyncRead, AsyncReadExt};
use tokio::time::Instant;

const V1_SIGNATURE: &[u8] = b"PROXY ";
const V2_SIGNATURE: &[u8] = b"\r\n\r\n\0\r\nQUIT\n";
const MAX_V1: usize = 107;
const MAX_V2_PAYLOAD: usize = 512;
const MAX_HEADER_TIME: Duration = Duration::from_secs(10);

/// Presence of this section enables PROXY protocol on the listener.
#[derive(Clone, Debug, Deserialize)]
pub struct ProxyProtocol {
    #[serde(rename = "trustedproxies")]
    trusted: Vec<TrustedAddress>,
}

/// Address and any bytes read while distinguishing a direct client's first frame from a header.
pub struct ClientPeer {
    pub addr: SocketAddr,
    pub prefix: BytesMut,
    pub accepted_at: Instant,
}

impl ClientPeer {
    pub fn direct(addr: SocketAddr, accepted_at: Instant) -> Self {
        Self {
            addr,
            prefix: BytesMut::new(),
            accepted_at,
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(try_from = "String")]
struct TrustedAddress {
    ip: IpAddr,
    prefix: u32,
}

impl TryFrom<String> for TrustedAddress {
    type Error = &'static str;

    fn try_from(value: String) -> Result<Self, Self::Error> {
        let (address, prefix) = match value.split_once('/') {
            Some((address, prefix)) => (
                address,
                Some(prefix.parse().map_err(|_| "invalid proxy CIDR prefix")?),
            ),
            None => (value.as_str(), None),
        };
        let ip: IpAddr = address.parse().map_err(|_| "invalid trusted proxy IP")?;
        let bits = if ip.is_ipv4() { 32 } else { 128 };
        let prefix = prefix.unwrap_or(bits);
        if prefix > bits {
            return Err("proxy CIDR prefix exceeds address width");
        }
        // Accept mapped IPv4 hosts and IPv4-mapped CIDRs in canonical form.
        let canonical = ip.to_canonical();
        if canonical != ip && prefix >= 96 {
            return Ok(Self {
                ip: canonical,
                prefix: prefix - 96,
            });
        }
        Ok(Self { ip, prefix })
    }
}

impl TrustedAddress {
    fn contains(&self, ip: IpAddr) -> bool {
        match (self.ip, ip.to_canonical()) {
            (IpAddr::V4(net), IpAddr::V4(ip)) => {
                self.prefix == 0 || (u32::from(net) ^ u32::from(ip)).leading_zeros() >= self.prefix
            }
            (IpAddr::V6(net), IpAddr::V6(ip)) => {
                self.prefix == 0
                    || (u128::from(net) ^ u128::from(ip)).leading_zeros() >= self.prefix
            }
            _ => false,
        }
    }
}

impl ProxyProtocol {
    /// Whether this socket peer must supply a PROXY header.
    pub fn trusts(&self, ip: IpAddr) -> bool {
        self.trusted.iter().any(|net| net.contains(ip))
    }

    /// Reads only the prelude (or enough to identify a direct connection). The protocol's
    /// own pre-auth timer still starts at acceptance. A LOCAL header produces no session.
    pub async fn resolve(
        &self,
        stream: &mut (impl AsyncRead + Unpin),
        peer: ClientPeer,
        pre_auth_timeout: Option<Duration>,
    ) -> io::Result<Option<ClientPeer>> {
        let trusted = self.trusts(peer.addr.ip());
        let window = pre_auth_timeout.map_or(MAX_HEADER_TIME, |t| t.min(MAX_HEADER_TIME));
        tokio::time::timeout_at(
            peer.accepted_at + window,
            read_prelude(stream, peer, trusted),
        )
        .await
        .map_err(|_| io::Error::new(io::ErrorKind::TimedOut, "PROXY prelude timed out"))?
    }
}

fn invalid_header() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "invalid PROXY header")
}

async fn read_prelude(
    stream: &mut (impl AsyncRead + Unpin),
    mut peer: ClientPeer,
    trusted: bool,
) -> io::Result<Option<ClientPeer>> {
    let mut signature = [0; 12];
    for index in 0..signature.len() {
        signature[index] = stream.read_u8().await?;
        let prefix = &signature[..=index];
        if prefix == V1_SIGNATURE || prefix == V2_SIGNATURE {
            if !trusted {
                return Err(io::Error::new(
                    io::ErrorKind::PermissionDenied,
                    "untrusted PROXY peer",
                ));
            }
            let source = if prefix == V1_SIGNATURE {
                read_v1(stream).await?
            } else {
                read_v2(stream).await?
            };
            return Ok(source.map(|addr| ClientPeer { addr, ..peer }));
        }
        if !V1_SIGNATURE.starts_with(prefix) && !V2_SIGNATURE.starts_with(prefix) {
            if trusted {
                return Err(invalid_header());
            }
            peer.prefix.extend_from_slice(prefix);
            return Ok(Some(peer));
        }
    }
    Err(invalid_header())
}

async fn read_v1(stream: &mut (impl AsyncRead + Unpin)) -> io::Result<Option<SocketAddr>> {
    let mut line = [0; MAX_V1 - V1_SIGNATURE.len()];
    for index in 0..line.len() {
        line[index] = stream.read_u8().await?;
        if line[index] == b'\n' {
            let body = line[..=index]
                .strip_suffix(b"\r\n")
                .ok_or_else(invalid_header)?;
            return parse_v1(body);
        }
    }
    Err(invalid_header())
}

fn parse_v1(line: &[u8]) -> io::Result<Option<SocketAddr>> {
    let text = std::str::from_utf8(line).map_err(|_| invalid_header())?;
    let mut fields = text.split(' ');
    let family = fields.next().ok_or_else(invalid_header)?;
    if family == "UNKNOWN" {
        // This command supplies no source address.
        return Ok(None);
    }
    let mut field = || fields.next().ok_or_else(invalid_header);
    let source: IpAddr = field()?.parse().map_err(|_| invalid_header())?;
    let destination: IpAddr = field()?.parse().map_err(|_| invalid_header())?;
    let source_port = parse_port(field()?)?;
    parse_port(field()?)?;
    if fields.next().is_some()
        || !matches!(
            (family, source, destination),
            ("TCP4", IpAddr::V4(_), IpAddr::V4(_)) | ("TCP6", IpAddr::V6(_), IpAddr::V6(_))
        )
    {
        return Err(invalid_header());
    }
    Ok(Some(SocketAddr::new(source, source_port)))
}

fn parse_port(port: &str) -> io::Result<u16> {
    if (port.len() > 1 && port.starts_with('0')) || !port.bytes().all(|b| b.is_ascii_digit()) {
        return Err(invalid_header());
    }
    port.parse().map_err(|_| invalid_header())
}

async fn read_v2(stream: &mut (impl AsyncRead + Unpin)) -> io::Result<Option<SocketAddr>> {
    let mut fixed = [0; 4];
    stream.read_exact(&mut fixed).await?;
    let [command, family, hi, lo] = fixed;
    let len = usize::from(u16::from_be_bytes([hi, lo]));
    let address_len = match (command, family) {
        (0x20, _) => return Ok(None), // LOCAL closes the socket, so no payload is needed.
        (0x21, 0x11) => 4,
        (0x21, 0x21) => 16,
        _ => return Err(invalid_header()),
    };
    let address_block_len = 2 * address_len + 4;
    if !(address_block_len..=MAX_V2_PAYLOAD).contains(&len) {
        return Err(invalid_header());
    }
    let mut payload = [0; MAX_V2_PAYLOAD];
    stream.read_exact(&mut payload[..len]).await?;
    let mut tlvs = &payload[address_block_len..len];
    while !tlvs.is_empty() {
        let [_, hi, lo, rest @ ..] = tlvs else {
            return Err(invalid_header());
        };
        tlvs = rest
            .get(usize::from(u16::from_be_bytes([*hi, *lo]))..)
            .ok_or_else(invalid_header)?;
    }
    let ip = if address_len == 4 {
        IpAddr::from(Ipv4Addr::from(<[u8; 4]>::try_from(&payload[..4]).unwrap()))
    } else {
        IpAddr::from(Ipv6Addr::from(
            <[u8; 16]>::try_from(&payload[..16]).unwrap(),
        ))
    };
    let ports = &payload[2 * address_len..];
    Ok(Some(SocketAddr::new(
        ip,
        u16::from_be_bytes([ports[0], ports[1]]),
    )))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::AsyncWriteExt;

    fn config() -> ProxyProtocol {
        serde_json::from_str(r#"{"trustedproxies":["127.0.0.1","2001:db8::/32","192.0.2.0/24"]}"#)
            .unwrap()
    }

    async fn resolve(mut input: &[u8], peer: &str) -> io::Result<Option<ClientPeer>> {
        config()
            .resolve(
                &mut input,
                ClientPeer::direct(peer.parse().unwrap(), Instant::now()),
                None,
            )
            .await
    }

    fn v2(family: u8, address: &[u8], tlvs: &[u8]) -> Vec<u8> {
        let mut header = V2_SIGNATURE.to_vec();
        header.extend([0x21, family]);
        header.extend(((address.len() + tlvs.len()) as u16).to_be_bytes());
        header.extend(address);
        header.extend(tlvs);
        header
    }

    #[tokio::test]
    async fn tcp4_and_tcp6_v1_leave_the_first_client_frame_unread() {
        for (mut input, expected) in [
            (
                &b"PROXY TCP4 203.0.113.5 192.0.2.8 12345 1237\r\nframe"[..],
                "203.0.113.5:12345",
            ),
            (
                &b"PROXY TCP6 2001:db8::3 2001:db8::4 4321 1237\r\nframe"[..],
                "[2001:db8::3]:4321",
            ),
        ] {
            let peer = ClientPeer::direct("127.0.0.1:1234".parse().unwrap(), Instant::now());
            let resolved = config()
                .resolve(&mut input, peer, None)
                .await
                .unwrap()
                .unwrap();
            assert_eq!(resolved.addr, expected.parse().unwrap());
            assert!(resolved.prefix.is_empty());
            assert_eq!(input, b"frame");
        }
    }

    #[tokio::test]
    async fn tcp4_and_tcp6_v2_with_and_without_tlvs() {
        let ipv4 = [203, 0, 113, 5, 192, 0, 2, 8, 0x30, 0x39, 4, 213];
        let mut ipv6 = "2001:db8::3".parse::<Ipv6Addr>().unwrap().octets().to_vec();
        ipv6.extend(Ipv6Addr::LOCALHOST.octets());
        ipv6.extend([0x10, 0xe1, 4, 213]);
        for tlvs in [&[][..], &[0x01, 0, 2, b'h', b'2', 0x04, 0, 0][..]] {
            for (family, addr, expected) in [
                (0x11, ipv4.as_slice(), "203.0.113.5:12345"),
                (0x21, ipv6.as_slice(), "[2001:db8::3]:4321"),
            ] {
                let header = v2(family, addr, tlvs);
                let peer = resolve(&header, "[2001:db8::10]:1234")
                    .await
                    .unwrap()
                    .unwrap();
                assert_eq!(peer.addr, expected.parse().unwrap());
            }
        }
    }

    #[tokio::test]
    async fn rejects_malformed_and_oversized_headers() {
        for input in [
            b"PROXY TCP4 203.0.113.5 ::1 12345 1237\r\n".to_vec(),
            b"PROXY TCP4 203.0.113.5 192.0.2.8 12345 1237\n".to_vec(),
            [V1_SIGNATURE, &[b'X'; MAX_V1], b"\r\n"].concat(),
            v2(0x11, &[0; 10], &[]),
            v2(0x12, &[0; 12], &[]),
            v2(0x11, &[0; 12], &[0x01, 0, 2, b'h']),
            v2(0x11, &[0; MAX_V2_PAYLOAD + 1], &[]),
        ] {
            assert!(resolve(&input, "192.0.2.99:1234").await.is_err());
        }
    }

    #[tokio::test]
    async fn rejects_headers_from_untrusted_peers_and_preserves_direct_traffic() {
        let addr = "203.0.113.2:1234";
        for header in [V1_SIGNATURE, V2_SIGNATURE] {
            assert!(matches!(
                resolve(header, addr).await,
                Err(e) if e.kind() == io::ErrorKind::PermissionDenied
            ));
        }
        let direct = resolve(b"PRXframe", addr).await.unwrap().unwrap();
        assert_eq!(direct.addr, addr.parse().unwrap());
        assert_eq!(&direct.prefix[..], b"PRX");
    }

    #[tokio::test]
    async fn trusted_peers_must_send_a_header_within_the_deadline() {
        assert!(resolve(b"frame", "127.0.0.1:1234").await.is_err());
        let (_sender, mut receiver) = tokio::io::duplex(64);
        let peer = ClientPeer::direct("127.0.0.1:1234".parse().unwrap(), Instant::now());
        assert!(matches!(
            config().resolve(&mut receiver, peer, Some(Duration::from_millis(20))).await,
            Err(e) if e.kind() == io::ErrorKind::TimedOut
        ));
    }

    #[tokio::test]
    async fn local_command_closes_quietly() {
        let (mut sender, mut receiver) = tokio::io::duplex(64);
        sender
            .write_all(&[V2_SIGNATURE, &[0x20, 0, 0, 0]].concat())
            .await
            .unwrap();
        let peer = ClientPeer::direct("127.0.0.1:1234".parse().unwrap(), Instant::now());
        assert!(config()
            .resolve(&mut receiver, peer, None)
            .await
            .unwrap()
            .is_none());
    }

    #[test]
    fn trusted_addresses_validate_networks_and_canonicalize_mapped_ipv4() {
        let cfg = config();
        assert!(cfg.trusted[0].contains("::ffff:127.0.0.1".parse().unwrap()));
        assert!(!cfg.trusted[0].contains("127.0.0.2".parse().unwrap()));
        assert!(cfg.trusted[1].contains("2001:db8:1::1".parse().unwrap()));
        assert!(!cfg.trusted[1].contains("2001:db9::1".parse().unwrap()));
        assert!(cfg.trusted[2].contains("192.0.2.255".parse().unwrap()));
        assert!(!cfg.trusted[2].contains("192.0.3.1".parse().unwrap()));
        assert!(TrustedAddress::try_from("192.0.2.0/33".to_string()).is_err());
        assert!(TrustedAddress::try_from("2001:db8::/129".to_string()).is_err());
    }
}
