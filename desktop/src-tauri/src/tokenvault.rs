//! The Google sign-in and Explain keys in the system's secret store: Windows Credential Manager,
//! or on Linux the Secret Service (GNOME Keyring, KWallet, KeePassXC). The core's
//! `VaultTokenStore` keeps the tokens there and moves the old `google-tokens.json` in (deleting it
//! once the store has them). A Linux computer without a Secret Service keeps the file, and the
//! Library Storage dialog says so (`drivesync::Status::tokens_in_file`).

use lunta_core::drive::{SecretRead, SecretVault};
use std::sync::Mutex;

/// The entry's service and account in the secret store ("Lunta" / "Google Drive" in the store's UI).
#[cfg(any(windows, target_os = "linux"))]
const SERVICE: &str = "com.cmlangseth.lunta.desktop";
#[cfg(any(windows, target_os = "linux"))]
const ACCOUNT: &str = "google-drive";

#[cfg_attr(not(any(windows, target_os = "linux")), allow(dead_code))]
pub struct KeyringVault {
    account: String,
    /// A read the store refused (a locked keyring whose unlock was cancelled): not asked again,
    /// prompting at every status check, until a sign-in writes the tokens or Lunta starts again.
    refused: Mutex<Option<String>>,
}

impl KeyringVault {
    /// One account per Explain service. API keys never fall back to a file.
    pub fn explanation(service: &str) -> KeyringVault {
        KeyringVault { account: format!("explain-{service}"), refused: Mutex::new(None) }
    }

    /// The secret store, if this computer has one Lunta can use; None: keep the tokens in the file.
    pub fn open() -> Option<KeyringVault> {
        #[cfg(any(windows, target_os = "linux"))]
        {
            use keyring::Error;
            let vault = KeyringVault { account: ACCOUNT.into(), refused: Mutex::new(None) };
            match vault.entry().and_then(|e| e.get_secret()) {
                Ok(_) | Err(Error::NoEntry) => Some(vault),
                // no Secret Service on the session bus (a minimal Linux desktop): the file
                Err(Error::PlatformFailure(_)) => None,
                // there but locked, and its unlock was cancelled: still the store (not the file);
                // not asked again until a sign-in
                Err(e @ Error::NoStorageAccess(_)) => Some(KeyringVault { refused: Mutex::new(Some(e.to_string())), ..vault }),
                // there, but what it holds is odd (it is replaced at the next save)
                Err(_) => Some(vault),
            }
        }
        #[cfg(not(any(windows, target_os = "linux")))]
        {
            None   // the desktop app isn't shipped for macOS (the Mac app keeps its own); a dev build uses the file
        }
    }

    #[cfg(any(windows, target_os = "linux"))]
    fn entry(&self) -> keyring::Result<keyring::Entry> {
        keyring::Entry::new(SERVICE, &self.account)
    }
}

#[cfg(any(windows, target_os = "linux"))]
impl SecretVault for KeyringVault {
    fn read(&self) -> SecretRead {
        if let Some(e) = self.refused.lock().unwrap().clone() {
            return SecretRead { value: None, error: Some(e) };
        }
        match self.entry().and_then(|e| e.get_secret()) {
            Ok(b) => match String::from_utf8(b) {
                Ok(s) => SecretRead { value: Some(s), error: None },
                Err(_) => SecretRead { value: None, error: None },   // not ours to read: no sign-in
            },
            Err(keyring::Error::NoEntry) => SecretRead { value: None, error: None },
            Err(e) => {
                *self.refused.lock().unwrap() = Some(e.to_string());
                SecretRead { value: None, error: Some(e.to_string()) }
            }
        }
    }

    fn write(&self, value: String) -> Option<String> {
        // bytes rather than a password: Credential Manager keeps those as UTF-8, not UTF-16 (its
        // limit is 2560 bytes; the tokens are under 1 KB)
        let r = self.entry().and_then(|e| e.set_secret(value.as_bytes())).err().map(|e| e.to_string());
        if r.is_none() {
            *self.refused.lock().unwrap() = None;
        }
        r
    }

    fn delete(&self) -> Option<String> {
        match self.entry().and_then(|e| e.delete_credential()) {
            Ok(()) | Err(keyring::Error::NoEntry) => None,
            Err(e) => Some(e.to_string()),
        }
    }
}

#[cfg(not(any(windows, target_os = "linux")))]
impl SecretVault for KeyringVault {
    fn read(&self) -> SecretRead {
        SecretRead { value: None, error: Some("no secret store on this system".into()) }
    }
    fn write(&self, _value: String) -> Option<String> {
        Some("no secret store on this system".into())
    }
    fn delete(&self) -> Option<String> {
        None
    }
}
