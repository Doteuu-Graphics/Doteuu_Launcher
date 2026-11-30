//! The signed-in player's Minecraft skin: show it (face on the account chip, 3D preview) and change it.
//!
//! - Showing needs no sign-in: the public profile on `sessionserver.mojang.com` names the texture
//!   (`textures.minecraft.net`), which is cached under `<data>/skins/<uuid>.png` so the face shows
//!   right away on the next start and offline.
//! - Changing the skin or the arm model uses the player's Minecraft access token with the official
//!   `api.minecraftservices.com/minecraft/profile/skins` endpoints, only when the player asks.

use std::{
    path::{Path, PathBuf},
    time::Duration,
};

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::paths::DataDirs;

const SESSION_PROFILE: &str = "https://sessionserver.mojang.com/session/minecraft/profile/";
const PROFILE_SKINS: &str = "https://api.minecraftservices.com/minecraft/profile/skins";
const ACTIVE_SKIN: &str = "https://api.minecraftservices.com/minecraft/profile/skins/active";
const TEXTURE_HOST: &str = "textures.minecraft.net";
/// Skin files are a few kilobytes; anything far bigger is not a skin.
const MAX_SKIN_BYTES: usize = 1024 * 1024;

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum SkinError {
    #[error("network: {0}")]
    Network(String),
    #[error("Minecraft answered HTTP {0}")]
    Rejected(u16),
    /// Too many changes in a short time
    #[error("too many requests")]
    TooMany,
    #[error("unexpected answer")]
    Unexpected,
    /// Not a 64×64 (or old 64×32) PNG
    #[error("not a skin image")]
    NotASkin,
    #[error("file: {0}")]
    File(String),
}

pub type SkinResult<T> = Result<T, SkinError>;

/// Where the skin texture lives and which arm model it uses
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct SkinInfo {
    /// `https://textures.minecraft.net/texture/…`; none for the default skin
    pub url: Option<String>,
    /// Thin (3 px) arms ("slim", Alex model) instead of 4 px ("classic", Steve model)
    pub slim: bool,
}

/// A skin ready to draw
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Skin {
    pub info: SkinInfo,
    /// PNG bytes (64×64 or 64×32)
    pub png: Vec<u8>,
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .max_redirects(0)
        .timeout_global(Some(Duration::from_secs(20)))
        .http_status_as_error(false)
        .user_agent(crate::brand::USER_AGENT)
        .build()
        .into()
}

fn net(e: impl std::fmt::Display) -> SkinError {
    SkinError::Network(e.to_string())
}

fn read_json(mut response: ureq::http::Response<ureq::Body>) -> SkinResult<(u16, Value)> {
    let status = response.status().as_u16();
    let text = response.body_mut().with_config().limit(1024 * 1024).read_to_string().map_err(net)?;
    if text.trim().is_empty() {
        return Ok((status, Value::Null));
    }
    serde_json::from_str(&text).map(|v| (status, v)).map_err(|_| SkinError::Unexpected)
}

fn check(status: u16) -> SkinResult<()> {
    match status {
        200..=299 => Ok(()),
        429 => Err(SkinError::TooMany),
        s => Err(SkinError::Rejected(s)),
    }
}

/// Standard base64 (with or without padding) → bytes
fn base64_decode(text: &str) -> Option<Vec<u8>> {
    fn value(c: u8) -> Option<u32> {
        Some(match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' | b'-' => 62,
            b'/' | b'_' => 63,
            _ => return None,
        } as u32)
    }
    let clean: Vec<u8> = text.bytes().filter(|c| !c.is_ascii_whitespace() && *c != b'=').collect();
    let mut out = Vec::with_capacity(clean.len() * 3 / 4);
    for chunk in clean.chunks(4) {
        if chunk.len() == 1 {
            return None;
        }
        let mut n = 0u32;
        for (i, c) in chunk.iter().enumerate() {
            n |= value(*c)? << (18 - 6 * i);
        }
        out.push((n >> 16) as u8);
        if chunk.len() > 2 {
            out.push((n >> 8) as u8);
        }
        if chunk.len() > 3 {
            out.push(n as u8);
        }
    }
    Some(out)
}

/// Only Mojang's texture server, always over https
fn texture_url(url: &str) -> Option<String> {
    let parsed = url::Url::parse(url).ok()?;
    if parsed.host_str() != Some(TEXTURE_HOST) || !matches!(parsed.scheme(), "http" | "https") {
        return None;
    }
    Some(format!("https://{TEXTURE_HOST}{}", parsed.path()))
}

/// The `textures` property of a public profile
pub fn parse_public_profile(body: &Value) -> SkinResult<SkinInfo> {
    let encoded = body["properties"]
        .as_array()
        .and_then(|props| props.iter().find(|p| p["name"] == "textures"))
        .and_then(|p| p["value"].as_str())
        .ok_or(SkinError::Unexpected)?;
    let decoded = base64_decode(encoded).ok_or(SkinError::Unexpected)?;
    let textures: Value = serde_json::from_slice(&decoded).map_err(|_| SkinError::Unexpected)?;
    let skin = &textures["textures"]["SKIN"];
    Ok(SkinInfo {
        url: skin["url"].as_str().and_then(texture_url),
        slim: skin["metadata"]["model"].as_str() == Some("slim"),
    })
}

/// The active skin in a `minecraft/profile` answer (after a change)
pub fn parse_own_profile(body: &Value) -> SkinResult<SkinInfo> {
    let skins = body["skins"].as_array().ok_or(SkinError::Unexpected)?;
    let active = skins.iter().find(|s| s["state"] == "ACTIVE");
    Ok(SkinInfo {
        url: active.and_then(|s| s["url"].as_str()).and_then(texture_url),
        slim: active.is_some_and(|s| s["variant"].as_str().is_some_and(|v| v.eq_ignore_ascii_case("slim"))),
    })
}

/// A PNG of 64×64 (or the old 64×32 layout), checked from its header
pub fn check_skin_png(png: &[u8]) -> SkinResult<(u32, u32)> {
    const SIGNATURE: &[u8] = b"\x89PNG\r\n\x1a\n";
    if png.len() > MAX_SKIN_BYTES || png.len() < 24 || &png[..8] != SIGNATURE || &png[12..16] != b"IHDR" {
        return Err(SkinError::NotASkin);
    }
    let width = u32::from_be_bytes([png[16], png[17], png[18], png[19]]);
    let height = u32::from_be_bytes([png[20], png[21], png[22], png[23]]);
    if width != 64 || !(height == 64 || height == 32) {
        return Err(SkinError::NotASkin);
    }
    Ok((width, height))
}

fn cache_dir(dirs: &DataDirs) -> PathBuf {
    dirs.root().join("skins")
}

/// Profile UUIDs are 32 hex digits; anything else never becomes a file name
fn safe_uuid(uuid: &str) -> Option<&str> {
    (uuid.len() == 32 && uuid.bytes().all(|b| b.is_ascii_hexdigit())).then_some(uuid)
}

fn cache_files(dirs: &DataDirs, uuid: &str) -> Option<(PathBuf, PathBuf)> {
    let uuid = safe_uuid(uuid)?;
    let dir = cache_dir(dirs);
    Some((dir.join(format!("{uuid}.png")), dir.join(format!("{uuid}.json"))))
}

/// The skin saved last time (no network)
pub fn cached(dirs: &DataDirs, uuid: &str) -> Option<Skin> {
    let (png_file, info_file) = cache_files(dirs, uuid)?;
    let info: SkinInfo = serde_json::from_slice(&std::fs::read(info_file).ok()?).ok()?;
    let png = std::fs::read(png_file).ok()?;
    check_skin_png(&png).ok()?;
    Some(Skin { info, png })
}

fn write_atomic(path: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let tmp = path.with_extension("tmp");
    std::fs::write(&tmp, bytes)?;
    std::fs::rename(tmp, path)
}

fn save(dirs: &DataDirs, uuid: &str, skin: &Skin) -> SkinResult<()> {
    let (png_file, info_file) = cache_files(dirs, uuid).ok_or(SkinError::Unexpected)?;
    std::fs::create_dir_all(cache_dir(dirs)).map_err(|e| SkinError::File(e.to_string()))?;
    write_atomic(&png_file, &skin.png).map_err(|e| SkinError::File(e.to_string()))?;
    let info = serde_json::to_vec(&skin.info).map_err(|e| SkinError::File(e.to_string()))?;
    write_atomic(&info_file, &info).map_err(|e| SkinError::File(e.to_string()))
}

/// Forgets a signed-out account's skin
pub fn forget(dirs: &DataDirs, uuid: &str) {
    if let Some((png, info)) = cache_files(dirs, uuid) {
        let _ = std::fs::remove_file(png);
        let _ = std::fs::remove_file(info);
    }
}

fn download_texture(url: &str) -> SkinResult<Vec<u8>> {
    let mut response = agent().get(url).call().map_err(net)?;
    check(response.status().as_u16())?;
    let png = response.body_mut().with_config().limit(MAX_SKIN_BYTES as u64).read_to_vec().map_err(net)?;
    check_skin_png(&png)?;
    Ok(png)
}

/// Fills the cache from what Minecraft says now. The texture is downloaded only when it changed.
/// `None` when the profile uses the default skin.
fn store(dirs: &DataDirs, uuid: &str, info: SkinInfo) -> SkinResult<Option<Skin>> {
    let Some(url) = info.url.clone() else {
        forget(dirs, uuid);
        return Ok(None);
    };
    let old = cached(dirs, uuid);
    let png = match old {
        Some(old) if old.info.url.as_deref() == Some(url.as_str()) => old.png,
        _ => download_texture(&url)?,
    };
    let skin = Skin { info, png };
    save(dirs, uuid, &skin)?;
    Ok(Some(skin))
}

/// The current skin from the public profile (no sign-in needed)
pub fn refresh(dirs: &DataDirs, uuid: &str) -> SkinResult<Option<Skin>> {
    let uuid = safe_uuid(uuid).ok_or(SkinError::Unexpected)?;
    let response = agent().get(&format!("{SESSION_PROFILE}{uuid}")).call().map_err(net)?;
    let (status, body) = read_json(response)?;
    check(status)?;
    store(dirs, uuid, parse_public_profile(&body)?)
}

fn multipart(boundary: &str, slim: bool, png: &[u8]) -> Vec<u8> {
    let variant = if slim { "slim" } else { "classic" };
    let mut body = Vec::with_capacity(png.len() + 512);
    body.extend_from_slice(
        format!("--{boundary}\r\nContent-Disposition: form-data; name=\"variant\"\r\n\r\n{variant}\r\n").as_bytes(),
    );
    body.extend_from_slice(
        format!(
            "--{boundary}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"skin.png\"\r\nContent-Type: image/png\r\n\r\n"
        )
        .as_bytes(),
    );
    body.extend_from_slice(png);
    body.extend_from_slice(format!("\r\n--{boundary}--\r\n").as_bytes());
    body
}

/// Uploads a new skin for the signed-in player. Returns what is now active.
pub fn upload(dirs: &DataDirs, uuid: &str, access_token: &str, png: &[u8], slim: bool) -> SkinResult<Option<Skin>> {
    check_skin_png(png)?;
    let mut random = [0u8; 12];
    getrandom::fill(&mut random).map_err(|_| SkinError::Unexpected)?;
    let boundary = format!("DotLauncher{}", hex::encode(random));
    let response = agent()
        .post(PROFILE_SKINS)
        .header("Authorization", &format!("Bearer {access_token}"))
        .header("Content-Type", &format!("multipart/form-data; boundary={boundary}"))
        .send(multipart(&boundary, slim, png))
        .map_err(net)?;
    let (status, body) = read_json(response)?;
    check(status)?;
    let info = parse_own_profile(&body)?;
    // The answer names the new texture; keep the uploaded bytes when it is the same image
    if let Some(url) = &info.url {
        let skin = Skin { info: info.clone(), png: download_texture(url).unwrap_or_else(|_| png.to_vec()) };
        save(dirs, uuid, &skin)?;
        return Ok(Some(skin));
    }
    store(dirs, uuid, info)
}

/// Switches the arm model of the current skin (same image)
pub fn set_model(dirs: &DataDirs, uuid: &str, access_token: &str, url: &str, slim: bool) -> SkinResult<Option<Skin>> {
    let url = texture_url(url).ok_or(SkinError::Unexpected)?;
    let response = agent()
        .post(PROFILE_SKINS)
        .header("Authorization", &format!("Bearer {access_token}"))
        .header("Content-Type", "application/json")
        .send(json!({ "variant": if slim { "slim" } else { "classic" }, "url": url }).to_string())
        .map_err(net)?;
    let (status, body) = read_json(response)?;
    check(status)?;
    store(dirs, uuid, parse_own_profile(&body)?)
}

/// Back to a default skin
pub fn reset(dirs: &DataDirs, uuid: &str, access_token: &str) -> SkinResult<Option<Skin>> {
    let response = agent()
        .delete(ACTIVE_SKIN)
        .header("Authorization", &format!("Bearer {access_token}"))
        .call()
        .map_err(net)?;
    let (status, body) = read_json(response)?;
    check(status)?;
    store(dirs, uuid, parse_own_profile(&body).unwrap_or_default())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn b64(bytes: &[u8]) -> String {
        const T: &[u8] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
        let mut out = String::new();
        for chunk in bytes.chunks(3) {
            let n = (u32::from(chunk[0]) << 16)
                | (u32::from(*chunk.get(1).unwrap_or(&0)) << 8)
                | u32::from(*chunk.get(2).unwrap_or(&0));
            for i in 0..4 {
                if i <= chunk.len() {
                    out.push(T[((n >> (18 - 6 * i)) & 63) as usize] as char);
                } else {
                    out.push('=');
                }
            }
        }
        out
    }

    fn png_header(w: u32, h: u32) -> Vec<u8> {
        let mut png = b"\x89PNG\r\n\x1a\n\x00\x00\x00\x0dIHDR".to_vec();
        png.extend_from_slice(&w.to_be_bytes());
        png.extend_from_slice(&h.to_be_bytes());
        png.extend_from_slice(&[8, 6, 0, 0, 0]);
        png
    }

    #[test]
    fn base64_round_trips() {
        for text in ["", "f", "fo", "foo", "foob", "fooba", "foobar", "{\"textures\":{}}"] {
            assert_eq!(base64_decode(&b64(text.as_bytes())).unwrap(), text.as_bytes());
        }
        assert!(base64_decode("A").is_none());
        assert!(base64_decode("A$==").is_none());
    }

    #[test]
    fn reads_the_public_textures_property() {
        let textures = r#"{"textures":{"SKIN":{"url":"http://textures.minecraft.net/texture/abc123","metadata":{"model":"slim"}}}}"#;
        let body = json!({ "id": "0123", "properties": [{ "name": "textures", "value": b64(textures.as_bytes()) }] });
        let info = parse_public_profile(&body).unwrap();
        assert_eq!(info.url.as_deref(), Some("https://textures.minecraft.net/texture/abc123"));
        assert!(info.slim);

        let plain = r#"{"textures":{"SKIN":{"url":"http://textures.minecraft.net/texture/def"}}}"#;
        let body = json!({ "properties": [{ "name": "textures", "value": b64(plain.as_bytes()) }] });
        assert!(!parse_public_profile(&body).unwrap().slim);

        // a texture from anywhere else is ignored
        let elsewhere = r#"{"textures":{"SKIN":{"url":"https://example.com/skin.png"}}}"#;
        let body = json!({ "properties": [{ "name": "textures", "value": b64(elsewhere.as_bytes()) }] });
        assert_eq!(parse_public_profile(&body).unwrap().url, None);
    }

    #[test]
    fn reads_the_active_skin_after_a_change() {
        let body = json!({ "skins": [
            { "state": "INACTIVE", "url": "http://textures.minecraft.net/texture/old", "variant": "CLASSIC" },
            { "state": "ACTIVE", "url": "http://textures.minecraft.net/texture/new", "variant": "SLIM" }
        ]});
        let info = parse_own_profile(&body).unwrap();
        assert_eq!(info.url.as_deref(), Some("https://textures.minecraft.net/texture/new"));
        assert!(info.slim);
    }

    #[test]
    fn only_skin_sized_pngs_pass() {
        assert_eq!(check_skin_png(&png_header(64, 64)).unwrap(), (64, 64));
        assert_eq!(check_skin_png(&png_header(64, 32)).unwrap(), (64, 32));
        assert!(check_skin_png(&png_header(128, 128)).is_err());
        assert!(check_skin_png(b"GIF89a not a png at all...").is_err());
    }

    #[test]
    fn cache_keeps_only_safe_names() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = DataDirs::at(dir.path());
        let uuid = "0123456789abcdef0123456789abcdef";
        let skin = Skin {
            info: SkinInfo { url: Some("https://textures.minecraft.net/texture/x".into()), slim: false },
            png: png_header(64, 64),
        };
        save(&dirs, uuid, &skin).unwrap();
        assert_eq!(cached(&dirs, uuid), Some(skin));
        assert!(cache_files(&dirs, "../../evil").is_none());
        forget(&dirs, uuid);
        assert_eq!(cached(&dirs, uuid), None);
    }

    #[test]
    fn multipart_has_both_fields() {
        let body = String::from_utf8_lossy(&multipart("B", true, b"PNGDATA")).into_owned();
        assert!(body.starts_with("--B\r\nContent-Disposition: form-data; name=\"variant\"\r\n\r\nslim\r\n"));
        assert!(body.contains("name=\"file\"; filename=\"skin.png\"\r\nContent-Type: image/png\r\n\r\nPNGDATA\r\n--B--\r\n"));
    }
}

#[cfg(test)]
mod live {
    /// Talks to Mojang with any public profile UUID (32 hex digits):
    /// `SKIN_UUID=<uuid> cargo test -p dl-core skins::live -- --ignored`
    #[test]
    #[ignore]
    fn reads_a_public_skin() {
        let Ok(uuid) = std::env::var("SKIN_UUID") else { return };
        let dir = tempfile::tempdir().unwrap();
        let dirs = crate::paths::DataDirs::at(dir.path());
        let skin = super::refresh(&dirs, &uuid).unwrap().expect("the profile has a skin");
        assert!(super::check_skin_png(&skin.png).is_ok());
        assert!(super::cached(&dirs, &uuid).is_some());
    }
}
