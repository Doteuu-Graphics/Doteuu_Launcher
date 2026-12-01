//! Signed-in Microsoft accounts (L1-4). Guide: docs/guides/MICROSOFT_LOGIN_SETUP.md §5.2.
//!
//! `accounts.json` keeps what the screen shows (name, UUID) — nothing secret. The Microsoft refresh
//! token lives only in the OS credential store (Windows Credential Manager, macOS Keychain, Secret
//! Service on Linux). Access tokens stay in memory. A test data folder (`DL_DATA_DIR`) uses its own
//! credential service name so development runs never touch the player's real sign-in.

use std::{
    collections::HashMap,
    path::{Path, PathBuf},
    sync::Mutex,
};

use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};

use crate::{
    CoreResult, DataDirs,
    auth::{self, AuthError, AuthResult, McSession},
    io_err,
};

/// Where refresh tokens are kept
pub trait SecretStore: Send + Sync {
    fn get(&self, key: &str) -> Result<Option<String>, String>;
    fn set(&self, key: &str, value: &str) -> Result<(), String>;
    fn delete(&self, key: &str) -> Result<(), String>;
}

/// The OS credential store
pub struct OsSecrets {
    service: String,
}

impl OsSecrets {
    /// The real data folder uses "Dot Launcher"; a test folder gets its own name.
    pub fn new(test_folder: Option<&Path>) -> Self {
        let service = match test_folder {
            None => crate::brand::DATA_NAME.to_owned(),
            Some(dir) => {
                let hash = Sha256::digest(dir.to_string_lossy().as_bytes());
                format!("{} (test {})", crate::brand::DATA_NAME, hex::encode(&hash[..4]))
            }
        };
        Self { service }
    }

    fn entry(&self, key: &str) -> Result<keyring::Entry, String> {
        keyring::Entry::new(&self.service, key).map_err(|e| e.to_string())
    }
}

impl SecretStore for OsSecrets {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        match self.entry(key)?.get_password() {
            Ok(v) => Ok(Some(v)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.to_string()),
        }
    }

    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        self.entry(key)?.set_password(value).map_err(|e| e.to_string())
    }

    fn delete(&self, key: &str) -> Result<(), String> {
        match self.entry(key)?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.to_string()),
        }
    }
}

/// In-memory secrets for tests
#[derive(Default)]
pub struct MemorySecrets(Mutex<HashMap<String, String>>);

impl SecretStore for MemorySecrets {
    fn get(&self, key: &str) -> Result<Option<String>, String> {
        Ok(self.0.lock().expect("secrets").get(key).cloned())
    }
    fn set(&self, key: &str, value: &str) -> Result<(), String> {
        self.0.lock().expect("secrets").insert(key.to_owned(), value.to_owned());
        Ok(())
    }
    fn delete(&self, key: &str) -> Result<(), String> {
        self.0.lock().expect("secrets").remove(key);
        Ok(())
    }
}

/// An account shown in the launcher (not secret)
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct AccountInfo {
    /// Minecraft profile UUID (no dashes)
    pub uuid: String,
    pub name: String,
    #[serde(default)]
    pub xuid: Option<String>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct AccountList {
    pub accounts: Vec<AccountInfo>,
    /// UUID of the account used to play
    pub active: Option<String>,
}

impl AccountList {
    pub fn active_account(&self) -> Option<&AccountInfo> {
        let active = self.active.as_deref()?;
        self.accounts.iter().find(|a| a.uuid == active)
    }
}

/// Problems with the account store, separate from sign-in errors
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AccountError {
    #[error(transparent)]
    Auth(#[from] AuthError),
    /// The OS credential store refused (locked keychain, no Secret Service on Linux, …)
    #[error("credential store: {0}")]
    Secrets(String),
    #[error("{0}")]
    File(String),
    /// No saved sign-in for this account (sign in again)
    #[error("no saved sign-in")]
    SignedOut,
}

pub type AccountResult<T> = Result<T, AccountError>;

pub struct AccountStore {
    path: PathBuf,
    secrets: Box<dyn SecretStore>,
}

fn secret_key(uuid: &str) -> String {
    format!("msa-refresh:{uuid}")
}

impl AccountStore {
    pub fn new(dirs: &DataDirs, secrets: Box<dyn SecretStore>) -> Self {
        Self { path: dirs.root().join("accounts.json"), secrets }
    }

    /// The account list (empty when the file is missing or unreadable)
    pub fn load(&self) -> AccountList {
        std::fs::read(&self.path)
            .ok()
            .and_then(|b| serde_json::from_slice(&b).ok())
            .unwrap_or_default()
    }

    fn save(&self, list: &AccountList) -> CoreResult<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(io_err("create folder", parent))?;
        }
        let tmp = self.path.with_extension("json.tmp");
        std::fs::write(&tmp, serde_json::to_vec_pretty(list)?).map_err(io_err("write", &tmp))?;
        std::fs::rename(&tmp, &self.path).map_err(io_err("replace", &self.path))
    }

    fn file_err(e: crate::CoreError) -> AccountError {
        AccountError::File(e.to_string())
    }

    /// After a successful sign-in: remember the account, keep its refresh token, make it active.
    pub fn remember(&self, session: &McSession, refresh_token: &str) -> AccountResult<AccountList> {
        self.secrets
            .set(&secret_key(&session.profile.id), refresh_token)
            .map_err(AccountError::Secrets)?;
        let mut list = self.load();
        let info = AccountInfo {
            uuid: session.profile.id.clone(),
            name: session.profile.name.clone(),
            xuid: session.xuid.clone(),
        };
        match list.accounts.iter_mut().find(|a| a.uuid == info.uuid) {
            Some(existing) => *existing = info,
            None => list.accounts.push(info),
        }
        list.active = Some(session.profile.id.clone());
        self.save(&list).map_err(Self::file_err)?;
        Ok(list)
    }

    pub fn set_active(&self, uuid: &str) -> AccountResult<AccountList> {
        let mut list = self.load();
        if list.accounts.iter().any(|a| a.uuid == uuid) {
            list.active = Some(uuid.to_owned());
            self.save(&list).map_err(Self::file_err)?;
        }
        Ok(list)
    }

    /// Signs out: forgets the account and deletes its refresh token
    pub fn remove(&self, uuid: &str) -> AccountResult<AccountList> {
        self.secrets.delete(&secret_key(uuid)).map_err(AccountError::Secrets)?;
        let mut list = self.load();
        list.accounts.retain(|a| a.uuid != uuid);
        if list.active.as_deref() == Some(uuid) {
            list.active = list.accounts.first().map(|a| a.uuid.clone());
        }
        self.save(&list).map_err(Self::file_err)?;
        Ok(list)
    }

    /// A fresh Minecraft session for a saved account (before launching the game).
    /// Stores the rotated refresh token. A revoked sign-in removes the saved token.
    pub fn resume(&self, client_id: &str, uuid: &str) -> AccountResult<McSession> {
        let key = secret_key(uuid);
        let refresh = self.secrets.get(&key).map_err(AccountError::Secrets)?.ok_or(AccountError::SignedOut)?;
        let tokens = match auth::refresh(client_id, &refresh) {
            Ok(t) => t,
            Err(AuthError::Rejected(code)) if code == "invalid_grant" => {
                let _ = self.secrets.delete(&key);
                return Err(AccountError::SignedOut);
            }
            Err(e) => return Err(e.into()),
        };
        self.secrets.set(&key, &tokens.refresh_token).map_err(AccountError::Secrets)?;
        let session = auth::minecraft_login(&tokens.access_token)?;
        if session.profile.id != uuid {
            return Err(AccountError::Auth(AuthError::Unexpected("Minecraft profile")));
        }
        self.remember(&session, &tokens.refresh_token)?;
        Ok(session)
    }

    /// Full sign-in flow result → stored account
    pub fn finish_sign_in(&self, tokens: &auth::MsTokens) -> AccountResult<McSession> {
        let session = auth::minecraft_login(&tokens.access_token)?;
        self.remember(&session, &tokens.refresh_token)?;
        Ok(session)
    }
}

/// Shorthand used by the app: a store on the OS credential store for these data folders
pub fn os_store(dirs: &DataDirs) -> AccountStore {
    AccountStore::new(dirs, Box::new(os_secrets(dirs)))
}

/// The OS credential store for these data folders (a test folder gets its own name)
pub fn os_secrets(dirs: &DataDirs) -> OsSecrets {
    let test_folder = std::env::var_os(crate::paths::DATA_DIR_ENV).map(|_| dirs.root().to_owned());
    OsSecrets::new(test_folder.as_deref())
}

/// For screens: the sign-in result type
pub type SignIn = AuthResult<McSession>;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::auth::Profile;

    fn session(id: &str, name: &str) -> McSession {
        McSession {
            access_token: "secret-access".into(),
            expires_at: 0,
            profile: Profile { id: id.into(), name: name.into() },
            xuid: Some("2535400000000001".into()),
        }
    }

    #[test]
    fn remembers_switches_and_signs_out() {
        let dir = tempfile::tempdir().unwrap();
        let store = AccountStore::new(&DataDirs::at(dir.path()), Box::<MemorySecrets>::default());
        assert!(store.load().accounts.is_empty());

        store.remember(&session("aaa", "Alex"), "refresh-1").unwrap();
        let list = store.remember(&session("bbb", "Steve"), "refresh-2").unwrap();
        assert_eq!(list.accounts.len(), 2);
        assert_eq!(list.active_account().unwrap().name, "Steve");
        // Same account again updates the name instead of adding a row
        let list = store.remember(&session("aaa", "Alex2"), "refresh-3").unwrap();
        assert_eq!(list.accounts.len(), 2);
        assert_eq!(list.active.as_deref(), Some("aaa"));

        // The file holds no tokens
        let text = std::fs::read_to_string(dir.path().join("accounts.json")).unwrap();
        assert!(!text.contains("refresh") && !text.contains("secret-access"));
        assert_eq!(store.secrets.get("msa-refresh:aaa").unwrap().as_deref(), Some("refresh-3"));

        assert_eq!(store.set_active("bbb").unwrap().active.as_deref(), Some("bbb"));
        let list = store.remove("bbb").unwrap();
        assert_eq!(list.active.as_deref(), Some("aaa"));
        assert_eq!(store.secrets.get("msa-refresh:bbb").unwrap(), None);
    }

    #[test]
    fn resume_without_saved_token_asks_to_sign_in() {
        let dir = tempfile::tempdir().unwrap();
        let store = AccountStore::new(&DataDirs::at(dir.path()), Box::<MemorySecrets>::default());
        assert_eq!(
            store.resume("00000000-0000-4000-8000-000000000001", "nobody").unwrap_err(),
            AccountError::SignedOut
        );
    }

    /// Real OS credential store round trip under a test-only service name (run by hand:
    /// `cargo test -p dl-core os_credential_store -- --ignored`)
    #[test]
    #[ignore]
    fn os_credential_store_round_trip() {
        let store = OsSecrets::new(Some(Path::new("dl-core-test-only")));
        store.set("probe", "value-1").unwrap();
        assert_eq!(store.get("probe").unwrap().as_deref(), Some("value-1"));
        store.delete("probe").unwrap();
        assert_eq!(store.get("probe").unwrap(), None);
        store.delete("probe").unwrap();
    }

    #[test]
    fn test_folders_get_their_own_credential_service() {
        assert_eq!(OsSecrets::new(None).service, "Dot Launcher");
        let a = OsSecrets::new(Some(Path::new("/tmp/a"))).service;
        assert!(a.starts_with("Dot Launcher (test "));
        assert_ne!(a, OsSecrets::new(Some(Path::new("/tmp/b"))).service);
    }
}
