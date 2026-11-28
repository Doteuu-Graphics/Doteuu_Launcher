//! Fabric loader for servers whose client manifest asks for it (L3).
//!
//! The launch profile comes from Fabric's official meta service; its libraries come from Fabric's
//! Maven with their SHA-1 and size (the loader jar itself is checked with the `.sha1` file next to
//! it). The profile is merged into the vanilla version JSON: Fabric's libraries first (they win
//! over the same artifact in vanilla), Fabric's main class, vanilla's arguments plus Fabric's.

use serde_json::{Value, json};

use crate::game::{self, GameError, GameResult};

const META: &str = "https://meta.fabricmc.net/v2/versions/loader";
const MAVEN: &str = "https://maven.fabricmc.net/";

fn unexpected(what: &str) -> GameError {
    GameError::Unexpected(what.to_owned())
}

fn safe_version(v: &str) -> bool {
    !v.is_empty() && v.len() <= 64 && v.bytes().all(|b| b.is_ascii_alphanumeric() || b".-_+".contains(&b))
}

/// The newest stable loader for a game version
pub fn latest_stable(list: &Value) -> Option<String> {
    list.as_array()?
        .iter()
        .find(|e| e["loader"]["stable"].as_bool() == Some(true))
        .and_then(|e| e["loader"]["version"].as_str())
        .map(str::to_owned)
}

/// Maven coordinate `group:artifact:version[:classifier]` → relative path
pub fn maven_path(name: &str) -> Option<String> {
    let parts: Vec<&str> = name.split(':').collect();
    if !(3..=4).contains(&parts.len()) || parts.iter().any(|p| p.is_empty() || p.contains(['/', '\\']) || *p == "..") {
        return None;
    }
    let (group, artifact, version) = (parts[0], parts[1], parts[2]);
    let file = match parts.get(3) {
        Some(c) => format!("{artifact}-{version}-{c}.jar"),
        None => format!("{artifact}-{version}.jar"),
    };
    Some(format!("{}/{artifact}/{version}/{file}", group.replace('.', "/")))
}

/// `group:artifact[:classifier]` — the identity used to drop duplicates
fn library_key(name: &str) -> String {
    let p: Vec<&str> = name.split(':').collect();
    match p.len() {
        4 => format!("{}:{}:{}", p[0], p[1], p[3]),
        n if n >= 2 => format!("{}:{}", p[0], p[1]),
        _ => name.to_owned(),
    }
}

/// Fabric's launch profile for a game version (network). `loader` = `None` picks the latest stable.
pub fn profile(game_version: &str, loader: Option<&str>) -> GameResult<Value> {
    if !safe_version(game_version) || loader.is_some_and(|l| !safe_version(l)) {
        return Err(unexpected("version"));
    }
    let loader = match loader {
        Some(l) => l.to_owned(),
        None => latest_stable(&game::fetch_json(&format!("{META}/{game_version}"))?)
            .ok_or_else(|| GameError::UnknownVersion(format!("Fabric for {game_version}")))?,
    };
    let p = game::fetch_json(&format!("{META}/{game_version}/{loader}/profile/json"))?;
    if p["inheritsFrom"].as_str() != Some(game_version) {
        return Err(unexpected("Fabric profile"));
    }
    Ok(p)
}

/// Fabric's libraries in Mojang's artifact form (path, url, sha1, size)
pub fn libraries(profile: &Value) -> GameResult<Vec<Value>> {
    let mut out = Vec::new();
    for lib in profile["libraries"].as_array().ok_or_else(|| unexpected("Fabric libraries"))? {
        let name = lib["name"].as_str().ok_or_else(|| unexpected("Fabric library"))?;
        let base = lib["url"].as_str().unwrap_or(MAVEN);
        if base != MAVEN {
            return Err(GameError::Unexpected(format!("Fabric library from another host: {base}")));
        }
        let path = maven_path(name).ok_or_else(|| unexpected("Fabric library name"))?;
        let url = format!("{MAVEN}{path}");
        let (sha1, size) = match (lib["sha1"].as_str(), lib["size"].as_u64()) {
            (Some(h), Some(s)) => (h.to_owned(), s),
            // The loader jar has no hash in the profile: use the checksum file next to it
            _ => {
                let sha1 = game::fetch_text(&format!("{url}.sha1"))?.trim().to_ascii_lowercase();
                let size = game::content_length(&url)?;
                (sha1, size)
            }
        };
        if sha1.len() != 40 || !sha1.bytes().all(|b| b.is_ascii_hexdigit()) {
            return Err(unexpected("Fabric library checksum"));
        }
        out.push(json!({
            "name": name,
            "downloads": { "artifact": { "path": path, "url": url, "sha1": sha1, "size": size } }
        }));
    }
    Ok(out)
}

/// The vanilla version JSON with Fabric merged in
pub fn merge(vanilla: &Value, profile: &Value, fabric_libraries: Vec<Value>) -> GameResult<Value> {
    let main = profile["mainClass"].as_str().ok_or_else(|| unexpected("Fabric main class"))?;
    let mut merged = vanilla.clone();
    let keys: std::collections::HashSet<String> =
        fabric_libraries.iter().filter_map(|l| l["name"].as_str()).map(library_key).collect();
    let mut libs = fabric_libraries;
    for lib in vanilla["libraries"].as_array().ok_or_else(|| unexpected("libraries"))? {
        if !lib["name"].as_str().is_some_and(|n| keys.contains(&library_key(n))) {
            libs.push(lib.clone());
        }
    }
    merged["libraries"] = Value::Array(libs);
    merged["mainClass"] = Value::String(main.to_owned());
    for kind in ["jvm", "game"] {
        let mut list = vanilla["arguments"][kind].as_array().cloned().unwrap_or_default();
        list.extend(profile["arguments"][kind].as_array().cloned().unwrap_or_default());
        merged["arguments"][kind] = Value::Array(list);
    }
    merged["dotLoader"] = json!({ "fabric": profile["id"] });
    Ok(merged)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn maven_paths() {
        assert_eq!(maven_path("net.fabricmc:fabric-loader:0.20.1").unwrap(), "net/fabricmc/fabric-loader/0.20.1/fabric-loader-0.20.1.jar");
        assert_eq!(maven_path("a.b:c:1:natives").unwrap(), "a/b/c/1/c-1-natives.jar");
        assert!(maven_path("a:../x:1").is_none());
        assert!(maven_path("only:two").is_none());
    }

    #[test]
    fn picks_stable_loader() {
        let list = json!([{"loader":{"version":"0.21.0-beta","stable":false}},{"loader":{"version":"0.20.1","stable":true}}]);
        assert_eq!(latest_stable(&list).as_deref(), Some("0.20.1"));
    }

    #[test]
    fn merges_into_vanilla() {
        let vanilla = json!({
            "id": "26.3", "mainClass": "net.minecraft.client.main.Main",
            "libraries": [{"name": "org.ow2.asm:asm:9.6"}, {"name": "com.mojang:brigadier:1"}],
            "arguments": {"jvm": ["-cp", "${classpath}"], "game": ["--username", "${auth_player_name}"]}
        });
        let profile = json!({"id": "fabric-loader-0.20.1-26.3", "mainClass": "net.fabricmc.loader.impl.launch.knot.KnotClient",
            "arguments": {"jvm": ["-DFabricMcEmu= net.minecraft.client.main.Main "], "game": []}});
        let fabric = vec![json!({"name": "org.ow2.asm:asm:9.10.1"}), json!({"name": "net.fabricmc:fabric-loader:0.20.1"})];
        let m = merge(&vanilla, &profile, fabric).unwrap();
        let names: Vec<&str> = m["libraries"].as_array().unwrap().iter().filter_map(|l| l["name"].as_str()).collect();
        assert_eq!(names, ["org.ow2.asm:asm:9.10.1", "net.fabricmc:fabric-loader:0.20.1", "com.mojang:brigadier:1"]);
        assert_eq!(m["mainClass"], "net.fabricmc.loader.impl.launch.knot.KnotClient");
        assert_eq!(m["arguments"]["jvm"].as_array().unwrap().len(), 3);
        assert_eq!(m["id"], "26.3");
    }
}
