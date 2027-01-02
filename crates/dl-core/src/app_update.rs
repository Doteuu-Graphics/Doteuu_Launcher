//! The launcher's own updates, from GitHub releases (shared rules in `dot-update`, Doteuu_Core).
//!
//! - Which repository: `DL_UPDATE_REPO` at build time (`owner/name`), else the package's
//!   `repository` in Cargo.toml. A fork that builds from its own repository — public or
//!   private — updates from it.
//! - A private repository needs a token that can read it: `DL_UPDATE_TOKEN` at build time, or
//!   one pasted in the update window (OS credential store, never shown again).
//! - Install (release build on Windows): download, check SHA-256 (GitHub's digest or
//!   SHA256SUMS.txt), hand over to the helper, then the launcher closes; the helper installs
//!   silently or unpacks the portable copy and starts the new launcher.

use std::{io::Read, time::Duration};

pub use dot_update::{Package, Release};
use dot_update::{Source, Version};

use crate::{
    accounts::SecretStore,
    distribution::Location,
    notices::{Block, Doc, parse_markdown},
};

/// Play waits for a check, so it gives up soon
const CHECK_TIMEOUT: Duration = Duration::from_secs(8);
const TOKEN_KEY: &str = "update-github-token";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");

fn build_repo() -> Option<String> {
    dot_update::repo_for_build(option_env!("DL_UPDATE_REPO"), env!("CARGO_PKG_REPOSITORY"))
}

fn build_token() -> Option<String> {
    option_env!("DL_UPDATE_TOKEN").map(str::trim).filter(|t| !t.is_empty()).map(str::to_owned)
}

fn user_agent() -> String {
    format!("DotLauncher/{VERSION} (+https://doteuu.com)")
}

fn agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .https_only(true)
        .http_status_as_error(false)
        .max_redirects(5)
        .timeout_global(Some(Duration::from_secs(1800)))
        .build()
        .into()
}

/// `owner/name` this build looks at
pub fn repo() -> Option<String> {
    build_repo()
}

pub fn releases_page() -> Option<String> {
    build_repo().map(|r| format!("https://github.com/{r}/releases"))
}

/// The release notes to show under the version: read like a notice, without a first heading
/// that only repeats the version.
pub fn notes(release: &Release) -> Doc {
    let base = url::Url::parse(&release.page_url).map_or_else(|_| Location::File(Default::default()), Location::Remote);
    let mut doc = parse_markdown(&release.notes, &base);
    if let Some(Block::Heading { spans, .. }) = doc.blocks.first() {
        let title: String = spans.iter().map(|s| s.text.as_str()).collect();
        if title.trim().trim_start_matches('v') == release.version {
            doc.blocks.remove(0);
        }
    }
    doc
}

pub fn has_build_token() -> bool {
    build_token().is_some()
}

pub fn token_set(secrets: &dyn SecretStore) -> bool {
    secrets.get(TOKEN_KEY).ok().flatten().is_some()
}

/// Save (`Some`) or remove (empty) the token for a private repository
pub fn set_token(secrets: &dyn SecretStore, token: &str) -> Result<(), String> {
    let token = token.trim();
    if token.is_empty() {
        return secrets.delete(TOKEN_KEY);
    }
    if token.len() > 400 || !token.bytes().all(|b| b.is_ascii_graphic()) {
        return Err("토큰 형식이 아닙니다.".into());
    }
    secrets.set(TOKEN_KEY, token)
}

/// How this copy would be replaced
pub fn package() -> Package {
    std::env::current_exe().map(|e| dot_update::package_for(&e)).unwrap_or(Package::Manual)
}

fn source(secrets: &dyn SecretStore) -> Option<Source> {
    let token = secrets.get(TOKEN_KEY).ok().flatten().or_else(build_token);
    Source::new(&build_repo()?, token)
}

/// The newest release above this version (blocking). `Err` is a sentence for the player.
pub fn check(secrets: &dyn SecretStore, prerelease: bool) -> Result<Option<Release>, String> {
    let source = source(secrets).ok_or("이 빌드에는 업데이트를 확인할 저장소가 정해져 있지 않습니다.")?;
    let mut req = agent().get(&source.releases_url()).config().timeout_global(Some(CHECK_TIMEOUT)).build();
    for (k, v) in source.headers(&user_agent()) {
        req = req.header(k, v);
    }
    let mut resp = req.call().map_err(|_| "GitHub에 연결하지 못했습니다. 인터넷 연결을 확인해 주세요.".to_owned())?;
    if !resp.status().is_success() {
        let problem = dot_update::problem_for(resp.status().as_u16());
        return Err(dot_update::problem_text(problem, source.token.is_some()).to_owned());
    }
    let body = resp.body_mut().read_to_string().map_err(|_| "GitHub 응답을 읽지 못했습니다.".to_owned())?;
    let releases = dot_update::parse_releases(&body).map_err(|_| "GitHub 응답을 읽지 못했습니다.".to_owned())?;
    let current = Version::parse(VERSION).unwrap_or(Version { major: 0, minor: 0, patch: 0, pre: Vec::new() });
    Ok(dot_update::newest(&releases, &current, prerelease).cloned())
}

/// The file `release` offers for this copy, if any
pub fn asset_for(release: &Release) -> Option<&dot_update::Asset> {
    dot_update::pick(release, package())
}

/// Download, check and hand over to the helper (blocking). `progress(done, total)`.
/// On success the caller closes the launcher; the helper installs and starts it again.
pub fn download_and_install(
    secrets: &dyn SecretStore,
    release: &Release,
    mut progress: impl FnMut(u64, u64),
) -> Result<(), String> {
    let package = package();
    if package == Package::Manual {
        return Err("이 실행 방식은 릴리스 페이지에서 직접 받아 바꿔 주세요.".into());
    }
    let source = source(secrets).ok_or("이 빌드에는 저장소가 정해져 있지 않습니다.")?;
    let asset = dot_update::pick(release, package).ok_or("이 릴리스에는 이 설치 방식의 파일이 없습니다.")?;
    let ua = user_agent();
    let get = |a: &dot_update::Asset| -> Result<ureq::http::Response<ureq::Body>, String> {
        let (url, headers) = source.download(a, &ua);
        let mut req = agent().get(&url);
        for (k, v) in headers {
            req = req.header(k, v);
        }
        let resp = req.call().map_err(|e| format!("받지 못했습니다: {e}"))?;
        if !resp.status().is_success() {
            return Err(format!("받지 못했습니다 (HTTP {}).", resp.status()));
        }
        Ok(resp)
    };
    let sums = match (asset.digest.is_some(), dot_update::sums_asset(release)) {
        (false, Some(s)) => Some(get(s)?.body_mut().read_to_string().map_err(|e| e.to_string())?),
        _ => None,
    };
    let expected = dot_update::expected_sha256(asset, sums.as_deref()).ok_or("이 릴리스에는 이 파일의 해시가 없어 설치하지 않습니다.")?;

    let dir = dot_update::download_dir("launcher");
    std::fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
    let file = dir.join(dot_update::file_name(asset));
    let part = file.with_extension("part");
    {
        let mut resp = get(asset)?;
        let mut reader = resp.body_mut().with_config().limit(asset.size.saturating_add(1024)).reader();
        let mut out = std::fs::File::create(&part).map_err(|e| e.to_string())?;
        let mut buf = vec![0u8; 256 * 1024];
        let mut done = 0u64;
        progress(0, asset.size);
        loop {
            let n = reader.read(&mut buf).map_err(|e| format!("받다가 끊겼습니다: {e}"))?;
            if n == 0 {
                break;
            }
            std::io::Write::write_all(&mut out, &buf[..n]).map_err(|e| e.to_string())?;
            done += n as u64;
            progress(done, asset.size);
        }
    }
    let actual = dot_update::sha256_file(&part).map_err(|e| e.to_string())?;
    if actual != expected {
        let _ = std::fs::remove_file(&part);
        return Err("받은 파일이 릴리스의 해시와 달라 설치하지 않습니다.".into());
    }
    std::fs::rename(&part, &file).map_err(|e| e.to_string())?;
    let exe = std::env::current_exe().map_err(|e| e.to_string())?;
    dot_update::start_install(package, &file, &exe, &dir.join("update.log")).map_err(|e| format!("설치 도우미를 띄우지 못했습니다: {e}"))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn release(notes: &str) -> Release {
        Release {
            tag: "v1.4.2".into(),
            version: "1.4.2".into(),
            name: "Dot Launcher v1.4.2".into(),
            notes: notes.into(),
            published_at: "2027-01-02T00:00:00Z".into(),
            prerelease: false,
            page_url: "https://github.com/example/launcher/releases/tag/v1.4.2".into(),
            assets: vec![],
        }
    }

    #[test]
    fn release_notes_are_read_as_markdown_without_the_version_heading() {
        let doc = notes(&release("## 1.4.2\r\n\r\n- **첫째**: `설정`을 고쳤습니다.\r\n- 둘째\r\n\r\n### 알아 둘 것\r\n\r\n끝"));
        let Block::List { ordered: false, items } = &doc.blocks[0] else {
            panic!("{:?}", doc.blocks)
        };
        assert_eq!(items.len(), 2);
        assert!(items[0][0].bold && items[0][0].text == "첫째");
        assert!(matches!(&doc.blocks[1], Block::Heading { level: 3, .. }));
        let text = doc.plain_text();
        assert!(!text.contains('#') && !text.contains('*') && !text.contains('`'), "{text}");
        // another first heading says something new and stays
        assert!(matches!(&notes(&release("## 새 기능\n\n글")).blocks[0], Block::Heading { .. }));
    }
}
