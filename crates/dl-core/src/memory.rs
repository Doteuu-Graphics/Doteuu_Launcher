//! How much memory the game gets (`-Xmx`): what the server asks for (MANIFEST_V1 §6.7, C-10),
//! what this PC can spare, and what the player chose in Settings. All amounts are MiB.

use std::sync::OnceLock;

/// Used when neither the server nor the player says anything
pub const DEFAULT_MB: u32 = 4096;
const SMALLEST_MB: u32 = 1024;
pub const LARGEST_MB: u32 = 65_536;
/// Amounts offered in Settings, as far as the PC has them
const CHOICES: [u32; 7] = [2048, 4096, 6144, 8192, 10_240, 12_288, 16_384];
/// Pretend the PC has this much (development and tests)
const PC_ENV: &str = "DL_PC_MEMORY_MB";

/// What a server's client manifest asks for
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Wanted {
    pub minimum: Option<u32>,
    pub recommended: Option<u32>,
}

/// The game would get less than the server asks for
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Shortage {
    /// It may not start, or stop often
    BelowMinimum,
    /// It runs, perhaps not smoothly
    BelowRecommended,
}

/// `memory` of a client manifest; `None` = absent, `Err` = against the spec
pub fn parse(doc: &serde_json::Value) -> Result<Option<Wanted>, String> {
    let Some(m) = doc.get("memory") else { return Ok(None) };
    let read = |key: &str| match m.get(key) {
        None => Ok(None),
        Some(v) => v
            .as_u64()
            .and_then(|mb| u32::try_from(mb).ok())
            .filter(|mb| (SMALLEST_MB..=LARGEST_MB).contains(mb))
            .map(Some)
            .ok_or_else(|| format!("memory.{key} is not {SMALLEST_MB}-{LARGEST_MB}")),
    };
    let wanted = Wanted { minimum: read("minimumMb")?, recommended: read("recommendedMb")? };
    match (wanted.minimum, wanted.recommended) {
        (None, None) => Err("memory names no amount".into()),
        (Some(min), Some(rec)) if min > rec => Err("memory: minimumMb is above recommendedMb".into()),
        _ => Ok(Some(wanted)),
    }
}

/// This PC's memory in whole GB, as sold: the system keeps a little for itself (a 16 GB PC
/// tells 15.7), so it is rounded up. `None` when the system does not tell.
pub fn pc_gb() -> Option<u32> {
    static PC: OnceLock<Option<u32>> = OnceLock::new();
    *PC.get_or_init(|| {
        let mb = std::env::var(PC_ENV).ok().and_then(|v| v.trim().parse().ok()).or_else(physical_mb)?;
        u32::try_from(mb.div_ceil(1024)).ok().filter(|gb| *gb > 0)
    })
}

/// The most the game may take without starving the rest of the PC: half of it, or all but 6 GB
/// on larger ones. The publisher shows the same rule to administrators (`SettingsTab.svelte`).
pub fn safe_mb(pc_gb: Option<u32>) -> u32 {
    let Some(gb) = pc_gb else { return LARGEST_MB };
    (gb * 1024 / 2).max(gb.saturating_sub(6) * 1024).clamp(SMALLEST_MB, LARGEST_MB)
}

/// What the game gets: the player's own choice as it is, otherwise what the server asks for as
/// far as the PC can spare it
pub fn for_game(chosen: Option<u32>, wanted: Option<Wanted>, pc_gb: Option<u32>) -> u32 {
    if let Some(mb) = chosen {
        return mb.clamp(SMALLEST_MB, LARGEST_MB);
    }
    let wanted = wanted.unwrap_or_default();
    wanted
        .recommended
        .unwrap_or_else(|| wanted.minimum.unwrap_or(0).max(DEFAULT_MB))
        .min(safe_mb(pc_gb))
}

pub fn shortage(mb: u32, wanted: Option<Wanted>) -> Option<Shortage> {
    let wanted = wanted?;
    if wanted.minimum.is_some_and(|min| mb < min) {
        Some(Shortage::BelowMinimum)
    } else {
        wanted.recommended.is_some_and(|rec| mb < rec).then_some(Shortage::BelowRecommended)
    }
}

/// Amounts to offer in Settings: what fits this PC, and the one chosen now
pub fn choices(pc_gb: Option<u32>, chosen: Option<u32>) -> Vec<u32> {
    let most = pc_gb.map_or(LARGEST_MB, |gb| (gb.saturating_sub(2) * 1024).max(2048));
    let mut out: Vec<u32> = CHOICES.into_iter().filter(|mb| *mb <= most).chain(chosen).collect();
    out.sort_unstable();
    out.dedup();
    out
}

/// `8GB`, `6.5GB`
pub fn text(mb: u32) -> String {
    let tenths = (f64::from(mb) / 102.4).round() as u32;
    if tenths.is_multiple_of(10) { format!("{}GB", tenths / 10) } else { format!("{}.{}GB", tenths / 10, tenths % 10) }
}

#[cfg(windows)]
fn physical_mb() -> Option<u64> {
    use windows_sys::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    // SAFETY: MEMORYSTATUSEX is plain integers, so all zeros is a valid value.
    let mut status: MEMORYSTATUSEX = unsafe { std::mem::zeroed() };
    status.dwLength = size_of::<MEMORYSTATUSEX>() as u32;
    // SAFETY: the pointer is to a live local value whose length field is set.
    (unsafe { GlobalMemoryStatusEx(&mut status) } != 0).then_some(status.ullTotalPhys / 1_048_576)
}

#[cfg(unix)]
fn physical_mb() -> Option<u64> {
    // SAFETY: sysconf only reads system values.
    let (pages, size) = unsafe { (libc::sysconf(libc::_SC_PHYS_PAGES), libc::sysconf(libc::_SC_PAGESIZE)) };
    Some(u64::try_from(pages).ok()? * u64::try_from(size).ok()? / 1_048_576)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn wanted(minimum: u32, recommended: u32) -> Option<Wanted> {
        Some(Wanted { minimum: Some(minimum), recommended: Some(recommended) })
    }

    #[test]
    fn automatic_follows_the_server_as_far_as_the_pc_can() {
        let pack = wanted(6144, 8192);
        assert_eq!(for_game(None, pack, Some(16)), 8192);
        assert_eq!(for_game(None, pack, Some(64)), 8192);
        // not enough for what is recommended, then not even for the minimum
        assert_eq!(for_game(None, pack, Some(12)), 6144);
        assert_eq!(for_game(None, pack, Some(8)), 4096);
        assert_eq!(shortage(6144, pack), Some(Shortage::BelowRecommended));
        assert_eq!(shortage(4096, pack), Some(Shortage::BelowMinimum));
        assert_eq!(shortage(8192, pack), None);
        // a server that says nothing, or only a minimum
        assert_eq!(for_game(None, None, Some(16)), DEFAULT_MB);
        assert_eq!(for_game(None, None, Some(4)), 2048);
        assert_eq!(for_game(None, Some(Wanted { minimum: Some(2048), recommended: None }), Some(16)), DEFAULT_MB);
        assert_eq!(for_game(None, Some(Wanted { minimum: Some(8192), recommended: None }), Some(16)), 8192);
        assert_eq!(shortage(2048, None), None);
        // the system does not tell: trust the server
        assert_eq!(for_game(None, pack, None), 8192);
    }

    #[test]
    fn the_players_choice_stays() {
        assert_eq!(for_game(Some(4096), wanted(6144, 8192), Some(64)), 4096);
        assert_eq!(for_game(Some(12_288), wanted(6144, 8192), Some(16)), 12_288);
    }

    #[test]
    fn offers_what_fits_the_pc() {
        assert_eq!(choices(Some(8), None), [2048, 4096, 6144]);
        assert_eq!(choices(Some(16), Some(3072)), [2048, 3072, 4096, 6144, 8192, 10_240, 12_288]);
        assert_eq!(choices(Some(2), None), [2048]);
        assert_eq!((text(8192), text(6656), text(1024)), ("8GB".into(), "6.5GB".into(), "1GB".into()));
    }

    #[test]
    fn reads_the_manifest_field() {
        assert_eq!(parse(&json!({})), Ok(None));
        assert_eq!(parse(&json!({ "memory": { "minimumMb": 6144, "recommendedMb": 8192 } })), Ok(wanted(6144, 8192)));
        assert!(parse(&json!({ "memory": { "recommendedMb": 8192 } })).unwrap().unwrap().minimum.is_none());
        for bad in [json!({}), json!({ "recommendedMb": 8 }), json!({ "minimumMb": "8192" }), json!({ "minimumMb": 8192, "recommendedMb": 4096 })] {
            assert!(parse(&json!({ "memory": bad })).is_err(), "{bad}");
        }
    }

    #[test]
    fn this_pc_tells_its_memory() {
        assert!(physical_mb().is_some_and(|mb| mb > 512));
    }
}
