//! The server list the administrator publishes: `distribution.json` (Doteuu Core
//! MANIFEST_V1 §7). The launcher shows only these servers (decision D-L5).
//!
//! Where the file comes from (decision D-L13, replaces D-L5's "never the player"):
//! 1. `DL_DISTRIBUTION` environment variable (development and tests; https URL or local file),
//! 2. `launcher.json` next to the executable: `{ "distribution": "https://…" }` (administrator),
//! 3. `DL_DISTRIBUTION_URL` set when the launcher was built (administrator's own build),
//! 4. the address the player typed in Settings — only when none of the above is set, so the
//!    official launcher works with any server without rebuilding.
//!
//! The last document that loaded fine is cached so the list still shows offline.
//!
//! Note: these types live here until a second product reads the same file; then
//! they move to Core's `dot-manifest` crate (Core rule: no premature sharing).

use std::{
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use serde::{Deserialize, Serialize};
use url::Url;

use crate::DataDirs;

pub const DISTRIBUTION_ENV: &str = "DL_DISTRIBUTION";
pub const LAUNCHER_CONFIG_FILE: &str = "launcher.json";
/// Readers may refuse manifests larger than this (MANIFEST_V1 §2.1).
pub const MAX_DOCUMENT_BYTES: u64 = 16 * 1024 * 1024;
const SUPPORTED_SCHEMA_VERSION: u64 = 1;

/// Where the distribution document lives.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Location {
    Remote(Url),
    File(PathBuf),
}

impl std::fmt::Display for Location {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Location::Remote(url) => write!(f, "{url}"),
            Location::File(path) => write!(f, "{}", path.display()),
        }
    }
}

/// Who chose the location.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Origin {
    Environment,
    LauncherConfig,
    BuiltIn,
    /// Typed by the player in Settings
    Player,
}

impl Origin {
    /// Set by the administrator (or a developer): the player cannot change it in Settings
    pub fn is_fixed(self) -> bool {
        !matches!(self, Origin::Player)
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Source {
    pub location: Location,
    pub origin: Origin,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum SourceError {
    #[error("{origin:?}: the distribution address must start with https:// ({value})")]
    NotHttps { origin: Origin, value: String },
    #[error("{0} is not valid JSON or has no \"distribution\" field")]
    BadLauncherConfig(String),
}

/// Picks the distribution location. Inputs are passed in so tests do not touch
/// process-wide state; [`Source::from_environment`] supplies the real ones.
pub fn resolve_source(
    env_value: Option<&str>,
    launcher_config: Option<(&Path, &str)>,
    built_in: Option<&str>,
) -> Result<Option<Source>, SourceError> {
    if let Some(value) = env_value.map(str::trim).filter(|v| !v.is_empty()) {
        let location = if value.starts_with("https://") {
            Location::Remote(parse_https(value, Origin::Environment)?)
        } else if value.contains("://") {
            return Err(SourceError::NotHttps {
                origin: Origin::Environment,
                value: value.into(),
            });
        } else {
            Location::File(PathBuf::from(value))
        };
        return Ok(Some(Source {
            location,
            origin: Origin::Environment,
        }));
    }
    if let Some((path, text)) = launcher_config {
        #[derive(Deserialize)]
        struct LauncherConfig {
            distribution: String,
        }
        let config: LauncherConfig = serde_json::from_str(text.trim_start_matches('\u{feff}'))
            .map_err(|_| SourceError::BadLauncherConfig(path.display().to_string()))?;
        let url = parse_https(config.distribution.trim(), Origin::LauncherConfig)?;
        return Ok(Some(Source {
            location: Location::Remote(url),
            origin: Origin::LauncherConfig,
        }));
    }
    if let Some(value) = built_in.map(str::trim).filter(|v| !v.is_empty()) {
        let url = parse_https(value, Origin::BuiltIn)?;
        return Ok(Some(Source {
            location: Location::Remote(url),
            origin: Origin::BuiltIn,
        }));
    }
    Ok(None)
}

/// The address the player typed in Settings (https only)
pub fn player_source(value: &str) -> Result<Source, SourceError> {
    let url = parse_https(value.trim(), Origin::Player)?;
    Ok(Source { location: Location::Remote(url), origin: Origin::Player })
}

fn parse_https(value: &str, origin: Origin) -> Result<Url, SourceError> {
    Url::parse(value)
        .ok()
        .filter(|u| u.scheme() == "https" && u.host().is_some())
        .ok_or_else(|| SourceError::NotHttps {
            origin,
            value: value.into(),
        })
}

impl Source {
    /// Reads the environment variable, `launcher.json` beside the executable and the build-time value.
    pub fn from_environment() -> Result<Option<Source>, SourceError> {
        let env_value = std::env::var(DISTRIBUTION_ENV).ok();
        let config = std::env::current_exe()
            .ok()
            .and_then(|exe| exe.parent().map(|dir| dir.join(LAUNCHER_CONFIG_FILE)))
            .and_then(|path| std::fs::read_to_string(&path).ok().map(|text| (path, text)));
        resolve_source(
            env_value.as_deref(),
            config.as_ref().map(|(p, t)| (p.as_path(), t.as_str())),
            option_env!("DL_DISTRIBUTION_URL"),
        )
    }
}

// ---------------------------------------------------------------- document

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Edition {
    Java,
    Bedrock,
}

impl Edition {
    pub fn default_port(self) -> u16 {
        match self {
            Edition::Java => 25565,
            Edition::Bedrock => 19132,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Edition::Java => "Java",
            Edition::Bedrock => "Bedrock",
        }
    }
}

/// A file pointer with size and hashes (MANIFEST_V1 §7.3); `url` is already resolved.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Reference {
    pub location: Location,
    /// Extra places to try, in order, when `location` fails (MANIFEST_V1 §7.3).
    pub mirrors: Vec<Location>,
    pub size: u64,
    pub sha256: Option<String>,
    pub sha512: Option<String>,
}

/// Decoration image (MANIFEST_V1 §7.8, C-7): pinned by size and hash, or a plain link whose
/// content the administrator may change (re-fetched, last good copy kept)
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Image {
    Pinned(Reference),
    Link(Location),
}

/// Default seconds per background slide
pub const SLIDE_SECONDS: u64 = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Channel {
    pub id: String,
    pub name: String,
    /// Client manifest (what the launcher installs).
    pub manifest: Reference,
    /// Server manifest, used by Dot Server Engine (HOSTING H-005). The launcher ignores it.
    pub server_manifest: Option<Reference>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Server {
    pub id: String,
    pub name: String,
    pub description: Option<String>,
    pub edition: Edition,
    pub host: String,
    pub port: u16,
    /// Bedrock address of a Java server that Bedrock players can join too (C-1, §7.6)
    pub bedrock: Option<(String, u16)>,
    /// Bedrock game versions that can join through crossplay (`bedrock.versions` min and max,
    /// §7.6); `None` is open
    pub bedrock_versions: (Option<String>, Option<String>),
    pub icon: Option<Image>,
    /// Background slides for the home screen (`banner` first, then `banners`)
    pub banners: Vec<Image>,
    /// Seconds per slide (3–600)
    pub slide_seconds: u64,
    /// Where this server's notices index lives (`notices.json`, MANIFEST_V1 §8). Falls back
    /// to the distribution-wide one. Not hash-pinned: notices change without a new release.
    pub notices: Option<Location>,
    pub channels: Vec<Channel>,
    /// Index into `channels`.
    pub default_channel: usize,
}

/// Who can join a server, for the badge next to its name
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Players {
    JavaOnly,
    BedrockOnly,
    Both,
}

impl Players {
    pub fn label(self) -> &'static str {
        match self {
            Self::JavaOnly => "Java Only",
            Self::BedrockOnly => "Bedrock Only",
            Self::Both => "Java & Bedrock",
        }
    }
}

impl Server {
    pub fn players(&self) -> Players {
        match (self.edition, self.bedrock.is_some()) {
            (Edition::Bedrock, _) => Players::BedrockOnly,
            (Edition::Java, true) => Players::Both,
            (Edition::Java, false) => Players::JavaOnly,
        }
    }

    pub fn address(&self) -> String {
        if self.port == self.edition.default_port() {
            self.host.clone()
        } else {
            format!("{}:{}", self.host, self.port)
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Distribution {
    pub id: String,
    pub name: Option<String>,
    pub branding: Branding,
    pub servers: Vec<Server>,
    /// Servers left out because this launcher does not know their edition (MANIFEST_V1 §2.3).
    pub skipped: Vec<String>,
}

/// How the administrator dresses up the launcher (MANIFEST_V1 §7.4).
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Branding {
    pub name: Option<String>,
    pub logo: Option<Reference>,
    pub background: Option<Reference>,
    /// `#RRGGBB` as RGB.
    pub accent: Option<(u8, u8, u8)>,
}

#[derive(Debug, thiserror::Error, PartialEq, Eq)]
pub enum DocumentError {
    #[error("not valid JSON: {0}")]
    Json(String),
    #[error("this is not a dot. distribution file (format {0:?})")]
    WrongFormat(Option<String>),
    #[error("made for a newer launcher (schemaVersion {0}); please update the launcher")]
    NewerSchema(u64),
    #[error("{0}")]
    Invalid(String),
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawDistribution {
    format: Option<String>,
    schema_version: Option<u64>,
    id: Option<String>,
    name: Option<String>,
    branding: Option<RawBranding>,
    notices: Option<RawNotices>,
    servers: Option<Vec<RawServer>>,
}

#[derive(Deserialize)]
struct RawNotices {
    url: Option<String>,
}

fn notices_location(base: &Location, raw: Option<RawNotices>, what: &str) -> Result<Option<Location>, DocumentError> {
    match raw.and_then(|n| n.url) {
        None => Ok(None),
        Some(url) => resolve_reference_url(base, &url)
            .map(Some)
            .map_err(|e| invalid(format!("{what}: {e}"))),
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawBranding {
    name: Option<String>,
    logo: Option<RawReference>,
    background: Option<RawReference>,
    accent_color: Option<String>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawServer {
    id: Option<String>,
    name: Option<String>,
    description: Option<String>,
    edition: Option<String>,
    address: Option<RawAddress>,
    bedrock: Option<RawBedrock>,
    icon: Option<RawReference>,
    banner: Option<RawReference>,
    #[serde(default)]
    banners: Vec<RawReference>,
    slide_seconds: Option<u64>,
    notices: Option<RawNotices>,
    #[serde(default)]
    channels: Vec<RawChannel>,
    default_channel: Option<String>,
}

#[derive(Deserialize)]
struct RawBedrock {
    address: Option<RawAddress>,
    versions: Option<RawVersions>,
}

#[derive(Deserialize)]
struct RawVersions {
    min: Option<String>,
    max: Option<String>,
}

#[derive(Deserialize)]
struct RawAddress {
    host: Option<String>,
    port: Option<u32>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct RawChannel {
    id: Option<String>,
    name: Option<String>,
    manifest: Option<RawReference>,
    server_manifest: Option<RawReference>,
}

#[derive(Deserialize)]
struct RawReference {
    url: Option<String>,
    size: Option<u64>,
    #[serde(default)]
    hashes: RawHashes,
    #[serde(default)]
    sources: Vec<RawSource>,
}

#[derive(Deserialize)]
struct RawSource {
    url: Option<String>,
}

#[derive(Deserialize, Default)]
struct RawHashes {
    sha256: Option<String>,
    sha512: Option<String>,
}

fn invalid(msg: impl Into<String>) -> DocumentError {
    DocumentError::Invalid(msg.into())
}

fn valid_id(id: &str) -> bool {
    let bytes = id.as_bytes();
    !bytes.is_empty()
        && bytes.len() <= 64
        && (bytes[0].is_ascii_lowercase() || bytes[0].is_ascii_digit())
        && bytes
            .iter()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'.' | b'_' | b'-'))
}

fn hex_of_len(value: &Option<String>, len: usize) -> bool {
    value
        .as_ref()
        .is_none_or(|v| v.len() == len && v.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b)))
}

/// Resolves a reference URL against the document location (MANIFEST_V1 §2.8):
/// absolute `https:` or a relative path without `..` and not starting with `//`.
pub fn resolve_reference_url(base: &Location, value: &str) -> Result<Location, String> {
    if value.is_empty() || value.chars().any(char::is_whitespace) {
        return Err(format!("bad address {value:?}"));
    }
    if value.starts_with("https://") {
        return Url::parse(value)
            .ok()
            .filter(|u| u.host().is_some())
            .map(Location::Remote)
            .ok_or_else(|| format!("bad address {value:?}"));
    }
    let has_scheme = value.split_once(':').is_some_and(|(scheme, _)| {
        !scheme.is_empty()
            && !scheme.contains('/')
            && scheme.chars().all(|c| c.is_ascii_alphanumeric() || "+.-".contains(c))
    });
    if has_scheme || value.starts_with("//") || value.starts_with('/') || value.starts_with('\\') {
        return Err(format!("only https:// or relative addresses are allowed: {value:?}"));
    }
    let path_part = value.split(['?', '#']).next().unwrap_or_default();
    if path_part.split('/').any(|seg| seg == "..") {
        return Err(format!("relative address must not contain '..': {value:?}"));
    }
    match base {
        Location::Remote(url) => url
            .join(value)
            .map(Location::Remote)
            .map_err(|e| format!("{value:?}: {e}")),
        Location::File(path) => {
            let dir = path.parent().unwrap_or(Path::new("."));
            Ok(Location::File(dir.join(path_part)))
        }
    }
}

/// §7.8: size and hashes → pinned; url only → link
fn image(base: &Location, raw: RawReference, what: &str) -> Result<Image, DocumentError> {
    let has_hash = raw.hashes.sha256.is_some() || raw.hashes.sha512.is_some();
    match (raw.size.is_some(), has_hash) {
        (true, true) => reference(base, raw, what).map(Image::Pinned),
        (false, false) => {
            let url = raw.url.ok_or_else(|| invalid(format!("{what}: url is missing")))?;
            let location = resolve_reference_url(base, &url).map_err(|e| invalid(format!("{what}: {e}")))?;
            Ok(Image::Link(location))
        }
        _ => Err(invalid(format!("{what}: size and hashes go together"))),
    }
}

fn reference(base: &Location, raw: RawReference, what: &str) -> Result<Reference, DocumentError> {
    let url = raw.url.ok_or_else(|| invalid(format!("{what}: url is missing")))?;
    let size = raw.size.ok_or_else(|| invalid(format!("{what}: size is missing")))?;
    if raw.hashes.sha256.is_none() && raw.hashes.sha512.is_none() {
        return Err(invalid(format!("{what}: needs a sha256 or sha512 hash")));
    }
    if !hex_of_len(&raw.hashes.sha256, 64) || !hex_of_len(&raw.hashes.sha512, 128) {
        return Err(invalid(format!("{what}: hashes must be lowercase hex")));
    }
    let location = resolve_reference_url(base, &url).map_err(|e| invalid(format!("{what}: {e}")))?;
    let mut mirrors = Vec::new();
    for source in raw.sources {
        // Sources without a url are a future kind; skip them (MANIFEST_V1 §2.8).
        if let Some(url) = source.url {
            let mirror = resolve_reference_url(base, &url).map_err(|e| invalid(format!("{what}: {e}")))?;
            if mirror != location && !mirrors.contains(&mirror) {
                mirrors.push(mirror);
            }
        }
    }
    Ok(Reference {
        location,
        mirrors,
        size,
        sha256: raw.hashes.sha256,
        sha512: raw.hashes.sha512,
    })
}

/// Parses and checks a distribution document. `base` is where it came from, for relative addresses.
pub fn parse(bytes: &[u8], base: &Location) -> Result<Distribution, DocumentError> {
    let text = String::from_utf8_lossy(bytes);
    let raw: RawDistribution =
        serde_json::from_str(text.trim_start_matches('\u{feff}')).map_err(|e| DocumentError::Json(e.to_string()))?;
    if raw.format.as_deref() != Some("dot.distribution") {
        return Err(DocumentError::WrongFormat(raw.format));
    }
    match raw.schema_version {
        Some(SUPPORTED_SCHEMA_VERSION) => {}
        Some(v) if v > SUPPORTED_SCHEMA_VERSION => return Err(DocumentError::NewerSchema(v)),
        other => return Err(invalid(format!("unsupported schemaVersion {other:?}"))),
    }
    let id = raw
        .id
        .filter(|id| valid_id(id))
        .ok_or_else(|| invalid("id is missing or not a valid id"))?;
    let raw_servers = raw.servers.ok_or_else(|| invalid("servers is missing"))?;
    let shared_notices = notices_location(base, raw.notices, "notices")?;

    let mut servers: Vec<Server> = Vec::new();
    let mut skipped = Vec::new();
    for (i, s) in raw_servers.into_iter().enumerate() {
        let where_ = format!("servers[{i}]");
        let sid =
            s.id.filter(|v| valid_id(v))
                .ok_or_else(|| invalid(format!("{where_}: id is missing or invalid")))?;
        let name = s
            .name
            .filter(|v| !v.trim().is_empty())
            .ok_or_else(|| invalid(format!("{sid}: name is missing")))?;
        let edition = match s.edition.as_deref() {
            Some("java") => Edition::Java,
            Some("bedrock") => Edition::Bedrock,
            Some(_) => {
                skipped.push(name);
                continue;
            }
            None => return Err(invalid(format!("{sid}: edition is missing"))),
        };
        if servers.iter().any(|other| other.id == sid) {
            return Err(invalid(format!("server id {sid} is used twice")));
        }
        let address = s.address.ok_or_else(|| invalid(format!("{sid}: address is missing")))?;
        let host = address
            .host
            .filter(|h| !h.is_empty() && h.len() <= 253 && !h.contains([' ', '/', ':']) || h.starts_with('['))
            .ok_or_else(|| invalid(format!("{sid}: address.host is missing or contains a port")))?;
        let port = match address.port {
            None => edition.default_port(),
            Some(p @ 1..=65535) => p as u16,
            Some(p) => return Err(invalid(format!("{sid}: port {p} is out of range"))),
        };
        if s.channels.is_empty() {
            return Err(invalid(format!("{sid}: needs at least one channel")));
        }
        let mut channels: Vec<Channel> = Vec::new();
        for c in s.channels {
            let cid =
                c.id.filter(|v| valid_id(v))
                    .ok_or_else(|| invalid(format!("{sid}: a channel id is invalid")))?;
            if channels.iter().any(|other| other.id == cid) {
                return Err(invalid(format!("{sid}: channel {cid} is used twice")));
            }
            let manifest = reference(
                base,
                c.manifest
                    .ok_or_else(|| invalid(format!("{sid}/{cid}: manifest is missing")))?,
                &format!("{sid}/{cid}"),
            )?;
            let server_manifest = c
                .server_manifest
                .map(|r| reference(base, r, &format!("{sid}/{cid}/serverManifest")))
                .transpose()?;
            channels.push(Channel {
                name: c.name.unwrap_or_else(|| cid.clone()),
                id: cid,
                manifest,
                server_manifest,
            });
        }
        let default_channel = match s.default_channel {
            None => 0,
            Some(want) => channels
                .iter()
                .position(|c| c.id == want)
                .ok_or_else(|| invalid(format!("{sid}: defaultChannel {want} is not one of its channels")))?,
        };
        // images are decoration: a bad one is left out, the server stays (§7.8)
        let icon = s.icon.and_then(|r| image(base, r, &format!("{sid}/icon")).ok());
        let banners: Vec<Image> = s
            .banner
            .into_iter()
            .chain(s.banners)
            .take(21)
            .enumerate()
            .filter_map(|(i, r)| image(base, r, &format!("{sid}/banners[{i}]")).ok())
            .collect();
        let slide_seconds = s.slide_seconds.unwrap_or(SLIDE_SECONDS).clamp(3, 600);
        let notices = notices_location(base, s.notices, &format!("{sid}/notices"))?.or_else(|| shared_notices.clone());
        // crossplay is shown, not required: a bad bedrock entry only drops the Bedrock badge
        let crossplay = (edition == Edition::Java).then_some(s.bedrock).flatten();
        let bedrock_versions = crossplay
            .as_ref()
            .and_then(|b| b.versions.as_ref())
            .map(|v| {
                let keep = |s: &Option<String>| s.clone().filter(|s| crate::bedrock::version_key(s).is_some());
                (keep(&v.min), keep(&v.max))
            })
            .unwrap_or_default();
        let bedrock = crossplay
            .map(|b| {
                let a = b.address;
                let h = a.as_ref().and_then(|a| a.host.clone()).filter(|h| !h.is_empty() && !h.contains([' ', '/']));
                let p = a.and_then(|a| a.port).filter(|p| (1..=65535).contains(p)).map_or(19132, |p| p as u16);
                (h.unwrap_or_else(|| host.clone()), p)
            });
        servers.push(Server {
            id: sid,
            name,
            description: s.description.filter(|d| !d.trim().is_empty()),
            edition,
            host,
            port,
            bedrock,
            bedrock_versions,
            icon,
            banners,
            slide_seconds,
            notices,
            channels,
            default_channel,
        });
    }
    let branding = match raw.branding {
        None => Branding::default(),
        Some(b) => Branding {
            name: b.name.filter(|n| !n.trim().is_empty()),
            logo: b.logo.map(|r| reference(base, r, "branding/logo")).transpose()?,
            background: b
                .background
                .map(|r| reference(base, r, "branding/background"))
                .transpose()?,
            accent: match b.accent_color {
                None => None,
                Some(hex) => {
                    Some(parse_hex_color(&hex).ok_or_else(|| invalid("branding.accentColor must be #RRGGBB"))?)
                }
            },
        },
    };
    Ok(Distribution {
        id,
        name: raw.name,
        branding,
        servers,
        skipped,
    })
}

fn parse_hex_color(value: &str) -> Option<(u8, u8, u8)> {
    let hex = value
        .strip_prefix('#')
        .filter(|h| h.len() == 6 && h.bytes().all(|b| b.is_ascii_hexdigit()))?;
    let byte = |i: usize| u8::from_str_radix(&hex[i..i + 2], 16).ok();
    Some((byte(0)?, byte(2)?, byte(4)?))
}

// ---------------------------------------------------------------- fetch + cache

#[derive(Debug, thiserror::Error)]
pub enum LoadError {
    #[error("could not download the server list: {0}")]
    Download(String),
    #[error("could not read {path}: {message}")]
    Read { path: String, message: String },
    #[error("the file is larger than allowed")]
    TooLarge,
    #[error("the server list is not usable: {0}")]
    Document(#[from] DocumentError),
}

/// Downloads or reads the raw document.
pub fn fetch(location: &Location) -> Result<Vec<u8>, LoadError> {
    fetch_limited(location, MAX_DOCUMENT_BYTES)
}

/// Downloads or reads a file, refusing anything larger than `limit` bytes.
pub fn fetch_limited(location: &Location, limit: u64) -> Result<Vec<u8>, LoadError> {
    // the body gets time for its size (at least 96 KiB/s: several files share the line), so a
    // modpack of a few hundred MB also arrives on a slow one
    fetch_within(location, limit, Duration::from_secs(40 + limit / (96 * 1024)))
}

/// One for all downloads: files from the same host share their connections
static AGENT: std::sync::LazyLock<ureq::Agent> = std::sync::LazyLock::new(|| {
    // a silent server fails fast
    ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(5)
        .max_idle_connections_per_host(6)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(20)))
        .user_agent(crate::brand::USER_AGENT)
        .build()
        .into()
});

/// Like [`fetch_limited`], giving up after `within`.
fn fetch_within(location: &Location, limit: u64, within: Duration) -> Result<Vec<u8>, LoadError> {
    match location {
        Location::File(path) => {
            let meta = std::fs::metadata(path).map_err(|e| LoadError::Read {
                path: path.display().to_string(),
                message: e.to_string(),
            })?;
            if meta.len() > limit {
                return Err(LoadError::TooLarge);
            }
            std::fs::read(path).map_err(|e| LoadError::Read {
                path: path.display().to_string(),
                message: e.to_string(),
            })
        }
        Location::Remote(url) => {
            let mut response = AGENT
                .get(url.as_str())
                .config()
                .timeout_global(Some(within))
                .build()
                .call()
                .map_err(|e| LoadError::Download(e.to_string()))?;
            response
                .body_mut()
                .with_config()
                .limit(limit)
                .read_to_vec()
                .map_err(|e| LoadError::Download(e.to_string()))
        }
    }
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
struct CacheFile {
    source: String,
    fetched_at: u64,
    document: String,
}

/// Result of [`load`].
#[derive(Debug, Clone)]
pub struct Loaded {
    pub distribution: Distribution,
    /// Seconds since the Unix epoch when this copy was downloaded.
    pub fetched_at: u64,
    /// Present when the fresh copy failed and the cached one is shown instead.
    pub stale_because: Option<String>,
}

fn now_secs() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs())
        .unwrap_or(0)
}

/// How long Play waits for the newest list before it goes on with the one on screen
const PLAY_WAIT: Duration = Duration::from_secs(8);

/// The list as it is right now, for starting the game: no cached copy, and no long wait.
pub fn load_newest(dirs: &DataDirs, source: &Source) -> Result<Loaded, LoadError> {
    keep(dirs, source, fetch_within(&source.location, MAX_DOCUMENT_BYTES, PLAY_WAIT)?)
}

/// Reads a downloaded list and keeps it for the next start without internet.
fn keep(dirs: &DataDirs, source: &Source, bytes: Vec<u8>) -> Result<Loaded, LoadError> {
    let distribution = parse(&bytes, &source.location)?;
    let fetched_at = now_secs();
    let cache = CacheFile {
        source: source.location.to_string(),
        fetched_at,
        document: String::from_utf8_lossy(&bytes).into_owned(),
    };
    if let Ok(text) = serde_json::to_string(&cache) {
        let _ = dirs.ensure();
        let cache_path = dirs.distribution_cache_file();
        let tmp = cache_path.with_extension("json.tmp");
        if std::fs::write(&tmp, text).is_ok() {
            let _ = std::fs::rename(&tmp, &cache_path);
        }
    }
    Ok(Loaded { distribution, fetched_at, stale_because: None })
}

/// Loads the distribution, refreshing the cache, or falls back to the cached copy of the same source.
pub fn load(dirs: &DataDirs, source: &Source) -> Result<Loaded, LoadError> {
    match fetch(&source.location).and_then(|bytes| keep(dirs, source, bytes)) {
        Ok(loaded) => Ok(loaded),
        Err(error) => {
            let source_key = source.location.to_string();
            let cached = std::fs::read(dirs.distribution_cache_file())
                .ok()
                .and_then(|bytes| serde_json::from_slice::<CacheFile>(&bytes).ok())
                .filter(|c| c.source == source_key)
                .and_then(|c| {
                    parse(c.document.as_bytes(), &source.location)
                        .ok()
                        .map(|d| (d, c.fetched_at))
                });
            match cached {
                Some((distribution, fetched_at)) => Ok(Loaded {
                    distribution,
                    fetched_at,
                    stale_because: Some(error.to_string()),
                }),
                None => Err(error),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const EXAMPLE: &str = include_str!("../tests/fixtures/distribution.json");

    fn base() -> Location {
        Location::Remote(Url::parse("https://files.example.com/net/distribution.json").unwrap())
    }

    #[test]
    fn parses_the_core_example() {
        let d = parse(EXAMPLE.as_bytes(), &base()).unwrap();
        assert_eq!(d.id, "dot-network");
        assert_eq!(d.servers.len(), 1);
        let s = &d.servers[0];
        assert_eq!(s.edition, Edition::Java);
        assert_eq!(s.address(), "play.example.com");
        assert_eq!(s.channels.len(), 2);
        assert_eq!(s.channels[s.default_channel].id, "stable");
        assert_eq!(d.branding.accent, Some((0x4b, 0x7a, 0x35)));
        assert!(d.branding.logo.is_some());
        let Some(Image::Pinned(banner)) = s.banners.first() else { panic!("pinned banner") };
        assert_eq!(banner.mirrors.len(), 1);
        assert_eq!(s.slide_seconds, SLIDE_SECONDS);
        assert!(s.channels[0].server_manifest.is_some());
        assert_eq!(
            s.channels[0].manifest.location,
            Location::Remote(
                Url::parse("https://files.example.com/net/dot-survival/stable/client-manifest.json").unwrap()
            )
        );
    }

    fn with_server(edit: impl FnOnce(&mut serde_json::Value)) -> Vec<u8> {
        let mut v: serde_json::Value = serde_json::from_str(EXAMPLE).unwrap();
        edit(&mut v["servers"][0]);
        serde_json::to_vec(&v).unwrap()
    }

    #[test]
    fn slides_and_linked_images() {
        let bytes = with_server(|s| {
            s["icon"] = serde_json::json!({ "url": "https://images.example.com/icon.png" });
            s["banners"] = serde_json::json!([
                { "url": "https://images.example.com/a.jpg" },
                { "url": "https://images.example.com/b.jpg", "size": 10 },
                { "url": "http://images.example.com/c.jpg" },
                { "url": "slides/d.jpg" }
            ]);
            s["slideSeconds"] = 1.into();
        });
        let d = parse(&bytes, &base()).unwrap();
        let s = &d.servers[0];
        assert!(matches!(&s.icon, Some(Image::Link(_))));
        // banner (pinned) + a.jpg + d.jpg; the half-pinned and the http one are left out
        assert_eq!(s.banners.len(), 3);
        assert_eq!(
            s.banners[2],
            Image::Link(Location::Remote(Url::parse("https://files.example.com/net/slides/d.jpg").unwrap()))
        );
        assert_eq!(s.slide_seconds, 3);
    }

    #[test]
    fn players_badge_follows_crossplay() {
        let d = parse(&with_server(|_| {}), &base()).unwrap();
        assert_eq!(d.servers[0].players(), Players::JavaOnly);
        let d = parse(
            &with_server(|s| s["bedrock"] = serde_json::json!({ "address": { "host": "be.example.com", "port": 19133 } })),
            &base(),
        )
        .unwrap();
        assert_eq!(d.servers[0].players(), Players::Both);
        assert_eq!(d.servers[0].bedrock, Some(("be.example.com".into(), 19133)));
        assert_eq!(d.servers[0].bedrock_versions, (None, None));
        let d = parse(
            &with_server(|s| s["bedrock"] = serde_json::json!({ "versions": { "min": "26.40", "max": "x" } })),
            &base(),
        )
        .unwrap();
        assert_eq!(d.servers[0].bedrock_versions, (Some("26.40".into()), None));
        // no address: same host, Geyser's default port
        let d = parse(&with_server(|s| s["bedrock"] = serde_json::json!({})), &base()).unwrap();
        assert_eq!(d.servers[0].bedrock.as_ref().map(|b| b.1), Some(19132));
    }

    #[test]
    fn unknown_edition_is_skipped_not_fatal() {
        let bytes = with_server(|s| s["edition"] = "pocket-ultra".into());
        let d = parse(&bytes, &base()).unwrap();
        assert!(d.servers.is_empty());
        assert_eq!(d.skipped, vec!["도트 야생".to_string()]);
    }

    #[test]
    fn newer_schema_is_refused() {
        let mut v: serde_json::Value = serde_json::from_str(EXAMPLE).unwrap();
        v["schemaVersion"] = 2.into();
        assert_eq!(
            parse(&serde_json::to_vec(&v).unwrap(), &base()),
            Err(DocumentError::NewerSchema(2))
        );
    }

    #[test]
    fn bad_default_channel_and_unsafe_urls_are_refused() {
        assert!(parse(&with_server(|s| s["defaultChannel"] = "dev".into()), &base()).is_err());
        assert!(
            parse(
                &with_server(|s| s["channels"][0]["manifest"]["url"] = "http://x.example/a".into()),
                &base()
            )
            .is_err()
        );
        assert!(
            parse(
                &with_server(|s| s["channels"][0]["manifest"]["url"] = "../secret.json".into()),
                &base()
            )
            .is_err()
        );
        assert!(
            parse(
                &with_server(|s| s["address"]["host"] = "play.example.com:25565".into()),
                &base()
            )
            .is_err()
        );
    }

    #[test]
    fn relative_urls_resolve_next_to_a_local_file() {
        let base = Location::File(PathBuf::from("dist").join("distribution.json"));
        assert_eq!(
            resolve_reference_url(&base, "a/b.json").unwrap(),
            Location::File(PathBuf::from("dist").join("a/b.json"))
        );
    }

    #[test]
    fn player_address_only_when_nothing_is_fixed() {
        let typed = player_source(" https://example.github.io/dist/distribution.json ").unwrap();
        assert_eq!(typed.origin, Origin::Player);
        assert!(!Origin::Player.is_fixed());
        assert!(Origin::LauncherConfig.is_fixed() && Origin::BuiltIn.is_fixed());
        assert!(player_source("http://example.com/d.json").is_err());
        assert!(player_source("example.com/d.json").is_err());
        // resolve_source never returns the player's address: the app falls back to it only on Ok(None)
        assert_eq!(resolve_source(None, None, None).unwrap(), None);
    }

    #[test]
    fn source_order_env_then_launcher_json_then_built_in() {
        let cfg = (
            Path::new("launcher.json"),
            r#"{"distribution":"https://a.example/d.json"}"#,
        );
        let env = resolve_source(Some("C:/dev/d.json"), Some(cfg), Some("https://b.example/d.json"))
            .unwrap()
            .unwrap();
        assert_eq!(env.origin, Origin::Environment);
        assert!(matches!(env.location, Location::File(_)));
        let from_cfg = resolve_source(None, Some(cfg), Some("https://b.example/d.json"))
            .unwrap()
            .unwrap();
        assert_eq!(from_cfg.origin, Origin::LauncherConfig);
        let built_in = resolve_source(None, None, Some("https://b.example/d.json"))
            .unwrap()
            .unwrap();
        assert_eq!(built_in.origin, Origin::BuiltIn);
        assert_eq!(resolve_source(None, None, None).unwrap(), None);
        assert!(
            resolve_source(
                None,
                Some((Path::new("l.json"), r#"{"distribution":"http://a.example"}"#)),
                None
            )
            .is_err()
        );
    }

    #[test]
    fn cached_copy_is_used_when_the_source_breaks() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = DataDirs::at(dir.path().join("data"));
        let file = dir.path().join("distribution.json");
        std::fs::write(&file, EXAMPLE).unwrap();
        let source = Source {
            location: Location::File(file.clone()),
            origin: Origin::Environment,
        };
        let first = load(&dirs, &source).unwrap();
        assert!(first.stale_because.is_none());
        std::fs::remove_file(&file).unwrap();
        let second = load(&dirs, &source).unwrap();
        assert!(second.stale_because.is_some());
        assert_eq!(second.distribution, first.distribution);
        // A different source never reuses another source's cache.
        let other = Source {
            location: Location::File(dir.path().join("other.json")),
            origin: Origin::Environment,
        };
        assert!(load(&dirs, &other).is_err());
    }

    #[test]
    fn play_gets_the_list_as_it_is_now() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = DataDirs::at(dir.path().join("data"));
        let file = dir.path().join("distribution.json");
        std::fs::write(&file, EXAMPLE).unwrap();
        let source = Source { location: Location::File(file.clone()), origin: Origin::Environment };
        let first = load(&dirs, &source).unwrap();
        // published again while the launcher stays open
        std::fs::write(&file, with_server(|s| s["name"] = "New name".into())).unwrap();
        let now = load_newest(&dirs, &source).unwrap();
        assert_ne!(now.distribution, first.distribution);
        assert_eq!(now.distribution.servers[0].name, "New name");
        // without the source there is no answer, and the last good copy is still kept
        std::fs::remove_file(&file).unwrap();
        assert!(load_newest(&dirs, &source).is_err());
        assert_eq!(load(&dirs, &source).unwrap().distribution, now.distribution);
    }
}
