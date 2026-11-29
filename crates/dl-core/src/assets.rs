//! Files referenced by the distribution (banners, logos, later mods): downloaded
//! once, checked against their size and hashes, and kept in a cache keyed by hash.

use std::path::PathBuf;

use sha2::{Digest, Sha256, Sha512};

use crate::{
    DataDirs,
    distribution::{Image, LoadError, Location, Reference, fetch_limited},
};

/// Largest linked (not hash-pinned) image (MANIFEST_V1 §7.8)
pub const MAX_LINK_IMAGE_BYTES: u64 = 8 * 1024 * 1024;

/// An image's bytes: pinned ones verified and cached by hash; linked ones fetched again each
/// time with the last good copy kept for offline use
pub fn fetch_image(dirs: &DataDirs, image: &Image) -> Result<Vec<u8>, LoadError> {
    match image {
        Image::Pinned(r) => fetch_verified(dirs, r, MAX_IMAGE_BYTES),
        Image::Link(location) => {
            let path = link_cache_path(dirs, location);
            match fetch_limited(location, MAX_LINK_IMAGE_BYTES) {
                Ok(bytes) => {
                    if let Some(parent) = path.parent()
                        && std::fs::create_dir_all(parent).is_ok()
                    {
                        let _ = std::fs::write(&path, &bytes);
                    }
                    Ok(bytes)
                }
                Err(e) => std::fs::read(&path).map_err(|_| e),
            }
        }
    }
}

/// The copy of an image kept from an earlier run, without touching the network, so the
/// launcher can show it at once and swap in the fresh one when `fetch_image` returns.
pub fn cached_image(dirs: &DataDirs, image: &Image) -> Option<Vec<u8>> {
    match image {
        Image::Pinned(r) => {
            let bytes = std::fs::read(cache_path(dirs, cache_key(r)?)).ok()?;
            matches(r, &bytes).then_some(bytes)
        }
        Image::Link(location) => std::fs::read(link_cache_path(dirs, location)).ok(),
    }
}

fn link_cache_path(dirs: &DataDirs, location: &Location) -> PathBuf {
    let key = hex::encode(Sha256::digest(location.to_string().as_bytes()));
    dirs.root().join("cache").join("links").join(&key[..2]).join(&key)
}

/// Largest single asset the launcher will fetch for display (banners, logos).
pub const MAX_IMAGE_BYTES: u64 = 16 * 1024 * 1024;

/// The cache key of a reference: its SHA-256, else its SHA-512.
pub fn cache_key(reference: &Reference) -> Option<&str> {
    reference.sha256.as_deref().or(reference.sha512.as_deref())
}

fn cache_path(dirs: &DataDirs, key: &str) -> PathBuf {
    dirs.root().join("cache").join("objects").join(&key[..2]).join(key)
}

/// True when `bytes` has the reference's size and every hash it lists.
pub fn matches(reference: &Reference, bytes: &[u8]) -> bool {
    if bytes.len() as u64 != reference.size {
        return false;
    }
    if let Some(want) = &reference.sha256
        && hex::encode(Sha256::digest(bytes)) != *want
    {
        return false;
    }
    if let Some(want) = &reference.sha512
        && hex::encode(Sha512::digest(bytes)) != *want
    {
        return false;
    }
    reference.sha256.is_some() || reference.sha512.is_some()
}

/// Returns the verified bytes of a reference, from the cache or from its locations in order.
pub fn fetch_verified(dirs: &DataDirs, reference: &Reference, limit: u64) -> Result<Vec<u8>, LoadError> {
    if reference.size > limit {
        return Err(LoadError::TooLarge);
    }
    let key = cache_key(reference).ok_or_else(|| LoadError::Download("no hash to check".into()))?;
    let path = cache_path(dirs, key);
    if let Ok(bytes) = std::fs::read(&path) {
        if matches(reference, &bytes) {
            return Ok(bytes);
        }
        let _ = std::fs::remove_file(&path);
    }
    let mut last_error = None;
    for location in std::iter::once(&reference.location).chain(&reference.mirrors) {
        match fetch_limited(location, reference.size) {
            Ok(bytes) if matches(reference, &bytes) => {
                if let Some(parent) = path.parent()
                    && std::fs::create_dir_all(parent).is_ok()
                {
                    let tmp = path.with_extension("tmp");
                    if std::fs::write(&tmp, &bytes).is_ok() {
                        let _ = std::fs::rename(&tmp, &path);
                    }
                }
                return Ok(bytes);
            }
            Ok(_) => {
                last_error = Some(LoadError::Download(format!(
                    "{} did not match its size or hash",
                    describe(location)
                )))
            }
            Err(e) => last_error = Some(e),
        }
    }
    Err(last_error.unwrap_or_else(|| LoadError::Download("no location to try".into())))
}

fn describe(location: &Location) -> String {
    location.to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn reference_for(path: PathBuf, bytes: &[u8]) -> Reference {
        Reference {
            location: Location::File(path),
            mirrors: vec![],
            size: bytes.len() as u64,
            sha256: Some(hex::encode(Sha256::digest(bytes))),
            sha512: None,
        }
    }

    #[test]
    fn verified_fetch_caches_and_rejects_tampering() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = DataDirs::at(dir.path().join("data"));
        let file = dir.path().join("banner.png");
        std::fs::write(&file, b"image bytes").unwrap();
        let good = reference_for(file.clone(), b"image bytes");
        assert_eq!(fetch_verified(&dirs, &good, MAX_IMAGE_BYTES).unwrap(), b"image bytes");
        // Served from the cache after the original is gone.
        std::fs::remove_file(&file).unwrap();
        assert_eq!(fetch_verified(&dirs, &good, MAX_IMAGE_BYTES).unwrap(), b"image bytes");
        // A file that does not match its hash is refused.
        let tampered = dir.path().join("other.png");
        std::fs::write(&tampered, b"evil bytes!").unwrap();
        let mut bad = reference_for(tampered, b"image bytez");
        bad.size = 11;
        assert!(fetch_verified(&dirs, &bad, MAX_IMAGE_BYTES).is_err());
    }

    #[test]
    fn cached_image_reads_the_last_copy_only() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = DataDirs::at(dir.path().join("data"));
        let pinned_file = dir.path().join("icon.png");
        let link_file = dir.path().join("banner.png");
        std::fs::write(&pinned_file, b"icon").unwrap();
        std::fs::write(&link_file, b"banner v1").unwrap();
        let pinned = Image::Pinned(reference_for(pinned_file.clone(), b"icon"));
        let link = Image::Link(Location::File(link_file.clone()));
        // nothing kept yet
        assert!(cached_image(&dirs, &pinned).is_none());
        assert!(cached_image(&dirs, &link).is_none());
        fetch_image(&dirs, &pinned).unwrap();
        fetch_image(&dirs, &link).unwrap();
        // the originals change or go away: the kept copies are still there
        std::fs::remove_file(&pinned_file).unwrap();
        std::fs::write(&link_file, b"banner v2").unwrap();
        assert_eq!(cached_image(&dirs, &pinned).unwrap(), b"icon");
        assert_eq!(cached_image(&dirs, &link).unwrap(), b"banner v1");
        // the next fetch brings the new link image and keeps it
        assert_eq!(fetch_image(&dirs, &link).unwrap(), b"banner v2");
        assert_eq!(cached_image(&dirs, &link).unwrap(), b"banner v2");
    }

    #[test]
    fn mirrors_are_tried_in_order() {
        let dir = tempfile::tempdir().unwrap();
        let dirs = DataDirs::at(dir.path().join("data"));
        let mirror = dir.path().join("mirror.png");
        std::fs::write(&mirror, b"pixels").unwrap();
        let mut reference = reference_for(dir.path().join("missing.png"), b"pixels");
        reference.mirrors.push(Location::File(mirror));
        assert_eq!(fetch_verified(&dirs, &reference, MAX_IMAGE_BYTES).unwrap(), b"pixels");
    }
}
