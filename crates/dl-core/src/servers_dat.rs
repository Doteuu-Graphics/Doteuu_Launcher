//! In-game server list (`servers.dat`, Core C-4, MANIFEST_V1 §6.5).
//!
//! The file is uncompressed big-endian NBT: a root compound with a `servers` list of compounds
//! (`name`, `ip`, optional `icon`, `acceptTextures`, …). The launcher never overwrites it: the
//! manifest's servers go first, the player's own entries stay as they are, and only entries the
//! launcher added before are renamed or removed (their addresses are kept in `.dot/server-list.json`).

use std::{
    collections::HashSet,
    io,
    path::Path,
};

/// One server the manifest wants in the multiplayer list
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ServerEntry {
    pub name: String,
    /// `host` or `host:port`
    pub address: String,
    /// `Some(true)` accept the server resource pack, `Some(false)` refuse, `None` let the game ask
    pub resource_pack: Option<bool>,
}

// ---------- NBT ----------

#[derive(Debug, Clone, PartialEq)]
pub enum Tag {
    Byte(i8),
    Short(i16),
    Int(i32),
    Long(i64),
    Float(f32),
    Double(f64),
    ByteArray(Vec<u8>),
    String(String),
    /// element type, elements
    List(u8, Vec<Tag>),
    Compound(Vec<(String, Tag)>),
    IntArray(Vec<i32>),
    LongArray(Vec<i64>),
}

impl Tag {
    fn id(&self) -> u8 {
        match self {
            Tag::Byte(_) => 1,
            Tag::Short(_) => 2,
            Tag::Int(_) => 3,
            Tag::Long(_) => 4,
            Tag::Float(_) => 5,
            Tag::Double(_) => 6,
            Tag::ByteArray(_) => 7,
            Tag::String(_) => 8,
            Tag::List(..) => 9,
            Tag::Compound(_) => 10,
            Tag::IntArray(_) => 11,
            Tag::LongArray(_) => 12,
        }
    }
}

fn bad(what: &str) -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, format!("servers.dat: {what}"))
}

struct Reader<'a> {
    data: &'a [u8],
    at: usize,
    depth: usize,
}

impl Reader<'_> {
    fn take(&mut self, n: usize) -> io::Result<&[u8]> {
        let end = self.at.checked_add(n).filter(|e| *e <= self.data.len()).ok_or_else(|| bad("truncated"))?;
        let s = &self.data[self.at..end];
        self.at = end;
        Ok(s)
    }
    fn u8(&mut self) -> io::Result<u8> {
        Ok(self.take(1)?[0])
    }
    fn i16(&mut self) -> io::Result<i16> {
        Ok(i16::from_be_bytes(self.take(2)?.try_into().unwrap_or([0; 2])))
    }
    fn i32(&mut self) -> io::Result<i32> {
        Ok(i32::from_be_bytes(self.take(4)?.try_into().unwrap_or([0; 4])))
    }
    fn i64(&mut self) -> io::Result<i64> {
        Ok(i64::from_be_bytes(self.take(8)?.try_into().unwrap_or([0; 8])))
    }
    fn len(&mut self) -> io::Result<usize> {
        let n = self.i32()?;
        usize::try_from(n).ok().filter(|n| *n <= self.data.len()).ok_or_else(|| bad("bad length"))
    }
    fn string(&mut self) -> io::Result<String> {
        let n = self.i16()? as u16 as usize;
        Ok(decode_mutf8(self.take(n)?))
    }
    fn payload(&mut self, id: u8) -> io::Result<Tag> {
        Ok(match id {
            1 => Tag::Byte(self.u8()? as i8),
            2 => Tag::Short(self.i16()?),
            3 => Tag::Int(self.i32()?),
            4 => Tag::Long(self.i64()?),
            5 => Tag::Float(f32::from_bits(self.i32()? as u32)),
            6 => Tag::Double(f64::from_bits(self.i64()? as u64)),
            7 => {
                let n = self.len()?;
                Tag::ByteArray(self.take(n)?.to_vec())
            }
            8 => Tag::String(self.string()?),
            9 => {
                self.depth += 1;
                if self.depth > 64 {
                    return Err(bad("too deep"));
                }
                let element = self.u8()?;
                let n = self.len()?;
                let mut items = Vec::with_capacity(n.min(4096));
                for _ in 0..n {
                    items.push(self.payload(element)?);
                }
                self.depth -= 1;
                Tag::List(element, items)
            }
            10 => {
                self.depth += 1;
                if self.depth > 64 {
                    return Err(bad("too deep"));
                }
                let mut fields = Vec::new();
                loop {
                    let id = self.u8()?;
                    if id == 0 {
                        break;
                    }
                    let name = self.string()?;
                    fields.push((name, self.payload(id)?));
                }
                self.depth -= 1;
                Tag::Compound(fields)
            }
            11 => {
                let n = self.len()?;
                Tag::IntArray((0..n).map(|_| self.i32()).collect::<io::Result<_>>()?)
            }
            12 => {
                let n = self.len()?;
                Tag::LongArray((0..n).map(|_| self.i64()).collect::<io::Result<_>>()?)
            }
            _ => return Err(bad("unknown tag")),
        })
    }
}

/// Root compound of an uncompressed NBT file
pub fn read_nbt(data: &[u8]) -> io::Result<Vec<(String, Tag)>> {
    let mut r = Reader { data, at: 0, depth: 0 };
    if r.u8()? != 10 {
        return Err(bad("root is not a compound"));
    }
    r.string()?;
    match r.payload(10)? {
        Tag::Compound(fields) => Ok(fields),
        _ => Err(bad("root is not a compound")),
    }
}

fn write_string(out: &mut Vec<u8>, s: &str) {
    let bytes = encode_mutf8(s);
    let n = bytes.len().min(u16::MAX as usize);
    out.extend_from_slice(&(n as u16).to_be_bytes());
    out.extend_from_slice(&bytes[..n]);
}

fn write_payload(out: &mut Vec<u8>, tag: &Tag) {
    match tag {
        Tag::Byte(v) => out.push(*v as u8),
        Tag::Short(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Int(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Long(v) => out.extend_from_slice(&v.to_be_bytes()),
        Tag::Float(v) => out.extend_from_slice(&v.to_bits().to_be_bytes()),
        Tag::Double(v) => out.extend_from_slice(&v.to_bits().to_be_bytes()),
        Tag::ByteArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            out.extend_from_slice(v);
        }
        Tag::String(s) => write_string(out, s),
        Tag::List(element, items) => {
            out.push(if items.is_empty() { *element } else { items[0].id() });
            out.extend_from_slice(&(items.len() as i32).to_be_bytes());
            for item in items {
                write_payload(out, item);
            }
        }
        Tag::Compound(fields) => {
            for (name, value) in fields {
                out.push(value.id());
                write_string(out, name);
                write_payload(out, value);
            }
            out.push(0);
        }
        Tag::IntArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            v.iter().for_each(|x| out.extend_from_slice(&x.to_be_bytes()));
        }
        Tag::LongArray(v) => {
            out.extend_from_slice(&(v.len() as i32).to_be_bytes());
            v.iter().for_each(|x| out.extend_from_slice(&x.to_be_bytes()));
        }
    }
}

pub fn write_nbt(root: &[(String, Tag)]) -> Vec<u8> {
    let mut out = vec![10, 0, 0];
    write_payload(&mut out, &Tag::Compound(root.to_vec()));
    out
}

/// Java's modified UTF-8 → text (NUL as C0 80, characters beyond U+FFFF as two 3-byte surrogates)
fn decode_mutf8(b: &[u8]) -> String {
    let mut units: Vec<u16> = Vec::with_capacity(b.len());
    let mut i = 0;
    while i < b.len() {
        let c = b[i];
        if c < 0x80 {
            units.push(u16::from(c));
            i += 1;
        } else if c & 0xE0 == 0xC0 && i + 1 < b.len() {
            units.push((u16::from(c & 0x1F) << 6) | u16::from(b[i + 1] & 0x3F));
            i += 2;
        } else if c & 0xF0 == 0xE0 && i + 2 < b.len() {
            units.push((u16::from(c & 0x0F) << 12) | (u16::from(b[i + 1] & 0x3F) << 6) | u16::from(b[i + 2] & 0x3F));
            i += 3;
        } else {
            units.push(0xFFFD);
            i += 1;
        }
    }
    String::from_utf16_lossy(&units)
}

fn encode_mutf8(s: &str) -> Vec<u8> {
    let mut out = Vec::with_capacity(s.len());
    for u in s.encode_utf16() {
        match u {
            0x0001..=0x007F => out.push(u as u8),
            0x0000 | 0x0080..=0x07FF => {
                out.push(0xC0 | (u >> 6) as u8);
                out.push(0x80 | (u & 0x3F) as u8);
            }
            _ => {
                out.push(0xE0 | (u >> 12) as u8);
                out.push(0x80 | ((u >> 6) & 0x3F) as u8);
                out.push(0x80 | (u & 0x3F) as u8);
            }
        }
    }
    out
}

// ---------- merge ----------

const STATE_FILE: &str = "server-list.json";

fn ip_of(fields: &[(String, Tag)]) -> Option<String> {
    fields.iter().find_map(|(k, v)| match (k.as_str(), v) {
        ("ip", Tag::String(s)) => Some(s.trim().to_lowercase()),
        _ => None,
    })
}

fn set(fields: &mut Vec<(String, Tag)>, key: &str, value: Option<Tag>) {
    let pos = fields.iter().position(|(k, _)| k == key);
    match (pos, value) {
        (Some(i), Some(v)) => fields[i].1 = v,
        (None, Some(v)) => fields.push((key.to_owned(), v)),
        (Some(i), None) => {
            fields.remove(i);
        }
        (None, None) => {}
    }
}

/// The new list: manifest servers first (keeping their other values), then the player's entries,
/// without the ones the launcher added before that the manifest no longer has.
pub fn merged(existing: Vec<Tag>, wanted: &[ServerEntry], added_before: &HashSet<String>) -> Vec<Tag> {
    let mut rest: Vec<Vec<(String, Tag)>> = existing
        .into_iter()
        .filter_map(|t| match t {
            Tag::Compound(f) => Some(f),
            _ => None,
        })
        .collect();
    let mut out = Vec::new();
    for w in wanted {
        let key = w.address.trim().to_lowercase();
        let mut fields = match rest.iter().position(|f| ip_of(f).as_deref() == Some(key.as_str())) {
            Some(i) => rest.remove(i),
            None => vec![("ip".to_owned(), Tag::String(w.address.trim().to_owned()))],
        };
        set(&mut fields, "name", Some(Tag::String(w.name.clone())));
        set(&mut fields, "acceptTextures", w.resource_pack.map(|on| Tag::Byte(i8::from(on))));
        out.push(Tag::Compound(fields));
    }
    let wanted_keys: HashSet<String> = wanted.iter().map(|w| w.address.trim().to_lowercase()).collect();
    out.extend(
        rest.into_iter()
            .filter(|f| ip_of(f).is_none_or(|ip| wanted_keys.contains(&ip) || !added_before.contains(&ip)))
            .map(Tag::Compound),
    );
    out
}

/// Merges the manifest's servers into `<game>/servers.dat`. `dot_dir` keeps what was added.
pub fn merge(game_dir: &Path, dot_dir: &Path, wanted: &[ServerEntry]) -> io::Result<()> {
    let path = game_dir.join("servers.dat");
    let state_path = dot_dir.join(STATE_FILE);
    let added_before: HashSet<String> = std::fs::read(&state_path)
        .ok()
        .and_then(|b| serde_json::from_slice(&b).ok())
        .unwrap_or_default();
    let mut root = match std::fs::read(&path) {
        Ok(bytes) => match read_nbt(&bytes) {
            Ok(root) => root,
            Err(_) => {
                // keep the broken file for the player, start a new list
                std::fs::create_dir_all(dot_dir)?;
                std::fs::copy(&path, dot_dir.join("servers.dat.unreadable"))?;
                Vec::new()
            }
        },
        Err(e) if e.kind() == io::ErrorKind::NotFound => Vec::new(),
        Err(e) => return Err(e),
    };
    let existing = match root.iter().position(|(k, _)| k == "servers") {
        Some(i) => match root.remove(i).1 {
            Tag::List(_, items) => items,
            _ => Vec::new(),
        },
        None => Vec::new(),
    };
    let before = existing.clone();
    let list = merged(existing, wanted, &added_before);
    let now: HashSet<String> = wanted.iter().map(|w| w.address.trim().to_lowercase()).collect();
    if list != before || !path.exists() {
        root.insert(0, ("servers".to_owned(), Tag::List(10, list)));
        let tmp = path.with_extension("dat.tmp");
        std::fs::write(&tmp, write_nbt(&root))?;
        std::fs::rename(&tmp, &path)?;
    }
    if now != added_before {
        std::fs::create_dir_all(dot_dir)?;
        let mut sorted: Vec<&String> = now.iter().collect();
        sorted.sort();
        std::fs::write(&state_path, serde_json::to_vec(&sorted).unwrap_or_default())?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn entry(name: &str, ip: &str) -> Tag {
        Tag::Compound(vec![
            ("ip".into(), Tag::String(ip.into())),
            ("name".into(), Tag::String(name.into())),
            ("icon".into(), Tag::String("iVBOR".into())),
        ])
    }

    fn names(list: &[Tag]) -> Vec<String> {
        list.iter()
            .filter_map(|t| match t {
                Tag::Compound(f) => f.iter().find(|(k, _)| k == "name").map(|(_, v)| match v {
                    Tag::String(s) => s.clone(),
                    _ => String::new(),
                }),
                _ => None,
            })
            .collect()
    }

    #[test]
    fn nbt_round_trips_with_korean_and_emoji() {
        let root = vec![
            ("servers".to_owned(), Tag::List(10, vec![entry("도트 서버 🎮", "play.example.com")])),
            ("other".to_owned(), Tag::IntArray(vec![1, -2])),
        ];
        let bytes = write_nbt(&root);
        assert_eq!(read_nbt(&bytes).unwrap(), root);
        // emoji is written as two 3-byte surrogates, not 4-byte UTF-8
        assert!(!encode_mutf8("🎮").iter().any(|b| *b >= 0xF0));
        assert_eq!(decode_mutf8(&encode_mutf8("\0a")), "\0a");
        assert!(read_nbt(&[10, 0, 0, 8]).is_err());
    }

    #[test]
    fn manifest_servers_go_first_and_players_entries_stay() {
        let existing = vec![entry("친구 서버", "friend.example.org"), entry("old name", "PLAY.example.com")];
        let wanted = vec![ServerEntry { name: "도트 네트워크".into(), address: "play.example.com".into(), resource_pack: Some(true) }];
        let list = merged(existing, &wanted, &HashSet::new());
        assert_eq!(names(&list), ["도트 네트워크", "친구 서버"]);
        // the existing entry kept its icon and gained the resource pack choice
        let Tag::Compound(first) = &list[0] else { panic!() };
        assert!(first.iter().any(|(k, _)| k == "icon"));
        assert!(first.iter().any(|(k, v)| k == "acceptTextures" && *v == Tag::Byte(1)));
    }

    #[test]
    fn entries_the_launcher_added_are_removed_when_dropped() {
        let existing = vec![entry("old network", "old.example.com"), entry("친구 서버", "friend.example.org")];
        let added: HashSet<String> = ["old.example.com".to_owned()].into();
        let list = merged(existing, &[], &added);
        assert_eq!(names(&list), ["친구 서버"]);
    }

    #[test]
    fn merge_writes_the_file_and_remembers_what_it_added() {
        let dir = tempfile::tempdir().unwrap();
        let (game, dot) = (dir.path(), dir.path().join(".dot"));
        let wanted = vec![ServerEntry { name: "도트".into(), address: "play.example.com:25566".into(), resource_pack: None }];
        merge(game, &dot, &wanted).unwrap();
        let root = read_nbt(&std::fs::read(game.join("servers.dat")).unwrap()).unwrap();
        let Tag::List(_, list) = &root[0].1 else { panic!() };
        assert_eq!(names(list), ["도트"]);
        // dropping it from the manifest removes it again
        merge(game, &dot, &[]).unwrap();
        let root = read_nbt(&std::fs::read(game.join("servers.dat")).unwrap()).unwrap();
        let Tag::List(_, list) = &root[0].1 else { panic!() };
        assert!(list.is_empty());
        // an unreadable file is kept aside
        std::fs::write(game.join("servers.dat"), b"junk").unwrap();
        merge(game, &dot, &wanted).unwrap();
        assert!(dot.join("servers.dat.unreadable").exists());
    }
}
