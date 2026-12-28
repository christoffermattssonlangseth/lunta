//! Google tokens kept in the platform's secret store instead of a plain file: Windows Credential
//! Manager or the Linux Secret Service (desktop app, `desktop/src-tauri/src/drivesync.rs`), an
//! Android Keystore key (the Android app's `TokenVault`). The platform gives a `SecretVault` that
//! keeps one string; `VaultTokenStore` keeps the tokens in it as JSON.
//!
//! Earlier versions kept the tokens in `google-tokens.json` (`FileTokenStore`, mode 0600 in the
//! app's own folder). That file is moved into the vault the first time the tokens are read, and is
//! deleted only once the vault gives back exactly what was put in; if the vault refuses, the file
//! stays and is used, so nobody is signed out by the move. A file that is there is always the
//! newer copy (only older versions write it, this one deletes it), so it wins over the vault.

use super::auth::{FileTokenStore, TokenStore, Tokens};
use crate::model::{CoreError, Result};
use std::path::PathBuf;
use std::sync::Arc;

/// What a `SecretVault` read gave: the value (None: nothing kept), or why it couldn't read.
#[derive(uniffi::Record, Clone, Debug, PartialEq, Eq)]
pub struct SecretRead {
    pub value: Option<String>,
    pub error: Option<String>,
}

/// A platform secret store that keeps one string for Lunta (Android: encrypted with a Keystore
/// key). The methods don't throw: `set` and `delete` return an error message, or None when done.
#[uniffi::export(with_foreign)]
pub trait SecretVault: Send + Sync {
    fn read(&self) -> SecretRead;
    fn write(&self, value: String) -> Option<String>;
    fn delete(&self) -> Option<String>;
}

/// Tokens in a `SecretVault`, moved there from the old token file (`legacy`).
pub struct VaultTokenStore {
    vault: Arc<dyn SecretVault>,
    legacy: FileTokenStore,
}

fn vault_err(what: &str, e: String) -> CoreError {
    CoreError::Io(format!("couldn't {what} the Google sign-in in the system's secret store: {e}"))
}

impl VaultTokenStore {
    pub fn new(vault: Arc<dyn SecretVault>, legacy_file: impl Into<PathBuf>) -> VaultTokenStore {
        VaultTokenStore { vault, legacy: FileTokenStore::new(legacy_file) }
    }

    /// Puts [t] into the vault and reads it back; true only if it came back the same.
    fn keep_verified(&self, t: &Tokens) -> bool {
        let json = serde_json::to_string(t).unwrap();
        if self.vault.write(json.clone()).is_some() {
            return false;
        }
        self.vault.read() == SecretRead { value: Some(json), error: None }
    }

    /// Whether the old token file is still there (the move didn't happen yet or the vault refused it).
    pub fn legacy_file_left(&self) -> bool {
        self.legacy.path.exists()
    }
}

impl TokenStore for VaultTokenStore {
    fn load(&self) -> Result<Option<Tokens>> {
        // the old file first: only older versions write it, so it is the newer copy
        if let Some(t) = self.legacy.load().ok().flatten() {
            if self.keep_verified(&t) {
                self.legacy.clear()?;
            }
            return Ok(Some(t));
        }
        let r = self.vault.read();
        if let Some(e) = r.error {
            return Err(vault_err("read", e));
        }
        // something unreadable in the vault is no sign-in (signing in again replaces it)
        Ok(r.value.and_then(|s| serde_json::from_str(&s).ok()))
    }

    fn save(&self, tokens: &Tokens) -> Result<()> {
        if let Some(e) = self.vault.write(serde_json::to_string(tokens).unwrap()) {
            return Err(vault_err("save", e));
        }
        // an old file left by a move the vault refused earlier would win over these at the next load
        self.legacy.clear()
    }

    fn clear(&self) -> Result<()> {
        self.legacy.clear()?;
        match self.vault.delete() {
            Some(e) => Err(vault_err("remove", e)),
            None => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;

    #[derive(Default)]
    struct Vault {
        value: Mutex<Option<String>>,
        refuse_writes: AtomicBool,
        refuse_reads: AtomicBool,
        /// Keeps something other than what was written (a store that mangles it).
        garble: AtomicBool,
    }

    impl SecretVault for Vault {
        fn read(&self) -> SecretRead {
            if self.refuse_reads.load(Ordering::SeqCst) {
                return SecretRead { value: None, error: Some("locked".into()) };
            }
            SecretRead { value: self.value.lock().unwrap().clone(), error: None }
        }
        fn write(&self, value: String) -> Option<String> {
            if self.refuse_writes.load(Ordering::SeqCst) {
                return Some("no secret store".into());
            }
            let v = if self.garble.load(Ordering::SeqCst) { value[..value.len() / 2].to_string() } else { value };
            *self.value.lock().unwrap() = Some(v);
            None
        }
        fn delete(&self) -> Option<String> {
            *self.value.lock().unwrap() = None;
            None
        }
    }

    fn tokens(a: &str) -> Tokens {
        Tokens { access_token: a.into(), refresh_token: Some(format!("refresh-{a}")), expires_at_ms: 5, scope: None }
    }

    fn setup() -> (tempfile::TempDir, Arc<Vault>, VaultTokenStore, FileTokenStore) {
        let d = tempfile::tempdir().unwrap();
        let path = d.path().join("google-tokens.json");
        let vault = Arc::new(Vault::default());
        let store = VaultTokenStore::new(vault.clone(), &path);
        (d, vault, store, FileTokenStore::new(path))
    }

    #[test]
    fn the_old_file_moves_into_the_vault_and_is_then_deleted() {
        let (_d, vault, store, file) = setup();
        file.save(&tokens("old")).unwrap();
        assert_eq!(store.load().unwrap(), Some(tokens("old")));
        assert!(!file.path.exists(), "the file is deleted once the vault has the tokens");
        assert_eq!(serde_json::from_str::<Tokens>(vault.value.lock().unwrap().as_deref().unwrap()).unwrap(), tokens("old"));
        assert_eq!(store.load().unwrap(), Some(tokens("old")));
    }

    #[test]
    fn the_old_file_stays_when_the_vault_refuses_it() {
        let (_d, vault, store, file) = setup();
        file.save(&tokens("old")).unwrap();
        vault.refuse_writes.store(true, Ordering::SeqCst);
        assert_eq!(store.load().unwrap(), Some(tokens("old")), "still signed in");
        assert!(file.path.exists() && store.legacy_file_left());
        // the vault works again: moved next time
        vault.refuse_writes.store(false, Ordering::SeqCst);
        assert_eq!(store.load().unwrap(), Some(tokens("old")));
        assert!(!file.path.exists());
    }

    #[test]
    fn the_old_file_stays_when_the_vault_gives_back_something_else() {
        let (_d, vault, store, file) = setup();
        file.save(&tokens("old")).unwrap();
        vault.garble.store(true, Ordering::SeqCst);
        assert_eq!(store.load().unwrap(), Some(tokens("old")));
        assert!(file.path.exists());
    }

    #[test]
    fn the_old_file_stays_when_the_vault_cant_be_read_back() {
        let (_d, vault, store, file) = setup();
        file.save(&tokens("old")).unwrap();
        vault.refuse_reads.store(true, Ordering::SeqCst);
        assert_eq!(store.load().unwrap(), Some(tokens("old")));
        assert!(file.path.exists());
    }

    #[test]
    fn a_file_from_an_older_version_wins_over_the_vault() {
        let (_d, vault, store, file) = setup();
        store.save(&tokens("vault")).unwrap();
        file.save(&tokens("downgraded")).unwrap();
        assert_eq!(store.load().unwrap(), Some(tokens("downgraded")));
        assert!(!file.path.exists());
        assert!(vault.value.lock().unwrap().as_deref().unwrap().contains("downgraded"));
    }

    #[test]
    fn saving_goes_to_the_vault_only() {
        let (_d, vault, store, file) = setup();
        store.save(&tokens("new")).unwrap();
        assert!(!file.path.exists(), "no plain file is written");
        assert_eq!(store.load().unwrap(), Some(tokens("new")));
        vault.refuse_writes.store(true, Ordering::SeqCst);
        let e = store.save(&tokens("newer")).unwrap_err().to_string();
        assert!(e.contains("secret store"), "{e}");
        assert!(!file.path.exists(), "no fallback to a file when the vault refuses");
    }

    #[test]
    fn signing_out_clears_both() {
        let (_d, vault, store, file) = setup();
        store.save(&tokens("a")).unwrap();
        file.save(&tokens("b")).unwrap();
        store.clear().unwrap();
        assert!(!file.path.exists());
        assert!(vault.value.lock().unwrap().is_none());
        assert_eq!(store.load().unwrap(), None);
    }

    #[test]
    fn a_vault_that_cant_be_read_is_an_error_not_a_sign_out() {
        let (_d, vault, store, _file) = setup();
        store.save(&tokens("a")).unwrap();
        vault.refuse_reads.store(true, Ordering::SeqCst);
        assert!(store.load().is_err());
    }
}
