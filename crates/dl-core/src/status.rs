//! Asks a server whether it is online, how many players are on and what its MOTD is,
//! without logging in.
//!
//! - Java: Server List Ping over TCP (handshake with next state 1, then a status request;
//!   the reply is a JSON document).
//! - Bedrock: RakNet "unconnected ping" over UDP; the pong carries a `;`-separated string
//!   (`MCPE;motd;protocol;version;online;max;server id;motd 2;game mode;…`).
//!
//! Both are what the game's own server list does. Every call has a short timeout and the
//! launcher only calls it when the player looks at a server (no idle polling).

use std::{
    io::{Read, Write},
    net::{SocketAddr, TcpStream, ToSocketAddrs, UdpSocket},
    time::{Duration, Instant, SystemTime, UNIX_EPOCH},
};

use crate::{distribution::Edition, maintenance::Maintenance};

pub const TIMEOUT: Duration = Duration::from_secs(3);
const MAX_STATUS_JSON: usize = 256 * 1024;
const RAKNET_MAGIC: [u8; 16] = [
    0x00, 0xff, 0xff, 0x00, 0xfe, 0xfe, 0xfe, 0xfe, 0xfd, 0xfd, 0xfd, 0xfd, 0x12, 0x34, 0x56, 0x78,
];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Status {
    pub online_players: Option<u32>,
    pub max_players: Option<u32>,
    /// MOTD lines with formatting codes (`§x`) removed.
    pub motd: Vec<String>,
    pub version: Option<String>,
    pub latency_ms: u32,
    /// Running or announced maintenance (Java servers with the Dot Maintenance mod or engine)
    pub maintenance: Option<Maintenance>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum StatusError {
    #[error("could not find the server address {0}")]
    Resolve(String),
    #[error("no answer from the server ({0})")]
    NoAnswer(String),
    #[error("the server answered in an unexpected way: {0}")]
    Protocol(String),
}

fn resolve(host: &str, port: u16) -> Result<SocketAddr, StatusError> {
    let host = host.trim_start_matches('[').trim_end_matches(']');
    (host, port)
        .to_socket_addrs()
        .map_err(|e| StatusError::Resolve(format!("{host}: {e}")))?
        .next()
        .ok_or_else(|| StatusError::Resolve(host.into()))
}

/// Queries a server. Blocking; run it off the UI thread.
pub fn query(edition: Edition, host: &str, port: u16) -> Result<Status, StatusError> {
    let addr = resolve(host, port)?;
    match edition {
        Edition::Java => java(addr, host, port),
        Edition::Bedrock => bedrock(addr),
    }
}

/// This PC's clock in Unix seconds
pub fn unix_now() -> i64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs() as i64)
}

/// Removes Minecraft formatting codes (`§` followed by one character).
pub fn strip_formatting(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut chars = text.chars();
    while let Some(c) = chars.next() {
        if c == '§' {
            chars.next();
        } else {
            out.push(c);
        }
    }
    out
}

// ------------------------------------------------------------------ Java

fn write_varint(buf: &mut Vec<u8>, value: i32) {
    let mut v = value as u32;
    loop {
        if v & !0x7f == 0 {
            buf.push(v as u8);
            return;
        }
        buf.push((v & 0x7f) as u8 | 0x80);
        v >>= 7;
    }
}

fn read_varint(stream: &mut impl Read) -> Result<i32, StatusError> {
    let mut value = 0u32;
    for i in 0..5 {
        let mut byte = [0u8];
        stream
            .read_exact(&mut byte)
            .map_err(|e| StatusError::NoAnswer(e.to_string()))?;
        value |= ((byte[0] & 0x7f) as u32) << (7 * i);
        if byte[0] & 0x80 == 0 {
            return Ok(value as i32);
        }
    }
    Err(StatusError::Protocol("VarInt is too long".into()))
}

fn framed(payload: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(payload.len() + 5);
    write_varint(&mut out, payload.len() as i32);
    out.extend_from_slice(payload);
    out
}

fn java(addr: SocketAddr, host: &str, port: u16) -> Result<Status, StatusError> {
    let started = Instant::now();
    let mut stream = TcpStream::connect_timeout(&addr, TIMEOUT).map_err(|e| StatusError::NoAnswer(e.to_string()))?;
    let _ = stream.set_read_timeout(Some(TIMEOUT));
    let _ = stream.set_write_timeout(Some(TIMEOUT));

    let mut handshake = vec![0x00];
    write_varint(&mut handshake, -1); // protocol version: "any", servers answer with their own
    write_varint(&mut handshake, host.len() as i32);
    handshake.extend_from_slice(host.as_bytes());
    handshake.extend_from_slice(&port.to_be_bytes());
    write_varint(&mut handshake, 1); // next state: status
    let mut out = framed(&handshake);
    out.extend_from_slice(&framed(&[0x00])); // status request
    stream
        .write_all(&out)
        .map_err(|e| StatusError::NoAnswer(e.to_string()))?;

    let _length = read_varint(&mut stream)?;
    let id = read_varint(&mut stream)?;
    if id != 0 {
        return Err(StatusError::Protocol(format!("packet id {id}")));
    }
    let len = read_varint(&mut stream)?;
    if len < 0 || len as usize > MAX_STATUS_JSON {
        return Err(StatusError::Protocol(format!("status length {len}")));
    }
    let mut json = vec![0u8; len as usize];
    stream
        .read_exact(&mut json)
        .map_err(|e| StatusError::NoAnswer(e.to_string()))?;
    let latency_ms = started.elapsed().as_millis() as u32;
    parse_java_status(&json, latency_ms)
}

/// Flattens a chat component (`"text"` plus `"extra"` children) or a plain string.
fn chat_text(value: &serde_json::Value, out: &mut String) {
    match value {
        serde_json::Value::String(s) => out.push_str(s),
        serde_json::Value::Array(items) => items.iter().for_each(|v| chat_text(v, out)),
        serde_json::Value::Object(map) => {
            if let Some(text) = map.get("text") {
                chat_text(text, out);
            }
            if let Some(extra) = map.get("extra") {
                chat_text(extra, out);
            }
        }
        _ => {}
    }
}

pub fn parse_java_status(json: &[u8], latency_ms: u32) -> Result<Status, StatusError> {
    let value: serde_json::Value =
        serde_json::from_slice(json).map_err(|e| StatusError::Protocol(format!("status JSON: {e}")))?;
    let players = value.get("players");
    let number = |key: &str| {
        players
            .and_then(|p| p.get(key))
            .and_then(|v| v.as_u64())
            .map(|n| n as u32)
    };
    let mut motd = String::new();
    if let Some(description) = value.get("description") {
        chat_text(description, &mut motd);
    }
    Ok(Status {
        online_players: number("online"),
        max_players: number("max"),
        motd: strip_formatting(&motd)
            .lines()
            .map(|l| l.trim().to_owned())
            .filter(|l| !l.is_empty())
            .collect(),
        version: value
            .get("version")
            .and_then(|v| v.get("name"))
            .and_then(|v| v.as_str())
            .map(strip_formatting),
        latency_ms,
        maintenance: value.get("dotMaintenance").and_then(|m| Maintenance::parse(m, unix_now())),
    })
}

// ------------------------------------------------------------------ Bedrock

fn bedrock(addr: SocketAddr) -> Result<Status, StatusError> {
    let bind: SocketAddr = if addr.is_ipv6() {
        "[::]:0".parse().unwrap()
    } else {
        "0.0.0.0:0".parse().unwrap()
    };
    let socket = UdpSocket::bind(bind).map_err(|e| StatusError::NoAnswer(e.to_string()))?;
    let _ = socket.set_read_timeout(Some(TIMEOUT));
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_millis() as i64)
        .unwrap_or(0);
    let mut ping = vec![0x01];
    ping.extend_from_slice(&now.to_be_bytes());
    ping.extend_from_slice(&RAKNET_MAGIC);
    ping.extend_from_slice(&0x444f_5445_5555_4c41i64.to_be_bytes()); // client guid ("DOTEUULA")
    let started = Instant::now();
    socket
        .send_to(&ping, addr)
        .map_err(|e| StatusError::NoAnswer(e.to_string()))?;
    let mut buf = [0u8; 2048];
    loop {
        let (n, from) = socket
            .recv_from(&mut buf)
            .map_err(|e| StatusError::NoAnswer(e.to_string()))?;
        if from.ip() != addr.ip() {
            continue;
        }
        return parse_bedrock_pong(&buf[..n], started.elapsed().as_millis() as u32);
    }
}

pub fn parse_bedrock_pong(packet: &[u8], latency_ms: u32) -> Result<Status, StatusError> {
    if packet.len() < 35 || packet[0] != 0x1c || packet[17..33] != RAKNET_MAGIC {
        return Err(StatusError::Protocol("not a RakNet unconnected pong".into()));
    }
    let len = u16::from_be_bytes([packet[33], packet[34]]) as usize;
    let text = packet
        .get(35..35 + len)
        .ok_or_else(|| StatusError::Protocol("short pong".into()))?;
    let text = String::from_utf8_lossy(text);
    let fields: Vec<&str> = text.split(';').collect();
    let field = |i: usize| fields.get(i).map(|s| s.trim()).filter(|s| !s.is_empty());
    let motd = [field(1), field(7)]
        .into_iter()
        .flatten()
        .map(strip_formatting)
        .filter(|l| !l.trim().is_empty())
        .collect();
    Ok(Status {
        online_players: field(4).and_then(|v| v.parse().ok()),
        max_players: field(5).and_then(|v| v.parse().ok()),
        motd,
        version: field(3).map(str::to_owned),
        latency_ms,
        maintenance: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;

    #[test]
    fn java_ping_against_a_fake_server() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let server = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            // handshake + status request
            let len = read_varint(&mut socket).unwrap();
            let mut skip = vec![0u8; len as usize];
            socket.read_exact(&mut skip).unwrap();
            let len = read_varint(&mut socket).unwrap();
            let mut skip = vec![0u8; len as usize];
            socket.read_exact(&mut skip).unwrap();
            let json = r#"{"version":{"name":"1.21.1","protocol":767},"players":{"max":50,"online":12},
                "description":{"text":"§a도트 야생","extra":[{"text":"\n§7주말 이벤트 중"}]},
                "dotMaintenance":{"schemaVersion":1,"state":"active","kind":"emergency","now":"2027-01-02T05:10:00Z","endsAt":null}}"#;
            let mut payload = vec![0x00];
            write_varint(&mut payload, json.len() as i32);
            payload.extend_from_slice(json.as_bytes());
            socket.write_all(&framed(&payload)).unwrap();
        });
        let status = query(Edition::Java, "127.0.0.1", port).unwrap();
        server.join().unwrap();
        assert_eq!(status.online_players, Some(12));
        assert_eq!(status.max_players, Some(50));
        assert_eq!(status.motd, vec!["도트 야생".to_string(), "주말 이벤트 중".to_string()]);
        assert_eq!(status.version.as_deref(), Some("1.21.1"));
        assert!(status.maintenance.is_some_and(|m| m.emergency && m.is_active(unix_now())));
    }

    #[test]
    fn bedrock_ping_against_a_fake_server() {
        let server = UdpSocket::bind("127.0.0.1:0").unwrap();
        let port = server.local_addr().unwrap().port();
        let handle = std::thread::spawn(move || {
            let mut buf = [0u8; 2048];
            let (n, from) = server.recv_from(&mut buf).unwrap();
            assert_eq!(buf[0], 0x01);
            assert_eq!(&buf[9..25], &RAKNET_MAGIC);
            assert_eq!(n, 33);
            let text = "MCPE;§b도트 마을;800;1.26.66;4;30;123456;리소스팩 자동 적용;Survival;1;19133;19134;";
            let mut pong = vec![0x1c];
            pong.extend_from_slice(&buf[1..9]);
            pong.extend_from_slice(&7i64.to_be_bytes());
            pong.extend_from_slice(&RAKNET_MAGIC);
            pong.extend_from_slice(&(text.len() as u16).to_be_bytes());
            pong.extend_from_slice(text.as_bytes());
            server.send_to(&pong, from).unwrap();
        });
        let status = query(Edition::Bedrock, "127.0.0.1", port).unwrap();
        handle.join().unwrap();
        assert_eq!(status.online_players, Some(4));
        assert_eq!(status.max_players, Some(30));
        assert_eq!(
            status.motd,
            vec!["도트 마을".to_string(), "리소스팩 자동 적용".to_string()]
        );
        assert_eq!(status.version.as_deref(), Some("1.26.66"));
    }

    #[test]
    fn closed_port_is_reported_offline() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        drop(listener);
        assert!(matches!(
            query(Edition::Java, "127.0.0.1", port),
            Err(StatusError::NoAnswer(_))
        ));
    }
}
