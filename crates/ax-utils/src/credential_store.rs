//! Entries in the OS credential store: the macOS login keychain, the Windows
//! Credential Manager, or the Secret Service on Linux and BSD.
//!
//! The names of the entries are those keyring 3 used, so what an older ax
//! saved is still found.

pub use keyring_core::{mock, set_default_store, Entry, Error, Result};

/// The entry for `service` and `user`. A store set with [`set_default_store`]
/// (tests) takes the place of the OS store.
pub fn entry(service: &str, user: &str) -> Result<Entry> {
    match keyring_core::get_default_store() {
        Some(store) => store.build(service, user, None),
        None => os_entry(service, user),
    }
}

#[cfg(target_os = "macos")]
fn os_entry(service: &str, user: &str) -> Result<Entry> {
    use keyring_core::api::CredentialStoreApi;
    apple_native_keyring_store::keychain::Store::new()?.build(service, user, None)
}

#[cfg(target_os = "windows")]
fn os_entry(service: &str, user: &str) -> Result<Entry> {
    use keyring_core::api::CredentialStoreApi;
    windows_native_keyring_store::Store::new()?.build(service, user, None)
}

#[cfg(all(unix, not(target_os = "macos")))]
fn os_entry(service: &str, user: &str) -> Result<Entry> {
    Ok(Entry::new_with_credential(std::sync::Arc::new(
        secret_service::PerCall::new(service, user),
    )))
}

#[cfg(all(unix, not(target_os = "macos")))]
mod secret_service {
    use super::{Entry, Result};
    use keyring_core::api::{Credential, CredentialApi, CredentialStoreApi};
    use std::sync::Arc;

    /// Connects to the Secret Service for each call. The store itself keeps
    /// one connection and session for as long as it lives, which in a server
    /// would stop working for good when the service restarts.
    #[derive(Debug)]
    pub(super) struct PerCall {
        service: String,
        user: String,
    }

    impl PerCall {
        pub(super) fn new(service: &str, user: &str) -> Self {
            Self {
                service: service.to_owned(),
                user: user.to_owned(),
            }
        }

        fn connect(&self) -> Result<Entry> {
            zbus_secret_service_keyring_store::Store::new()?.build(&self.service, &self.user, None)
        }
    }

    impl CredentialApi for PerCall {
        // The store marks a password as text, which `set_secret` does not.
        fn set_password(&self, password: &str) -> Result<()> {
            self.connect()?.set_password(password)
        }
        fn set_secret(&self, secret: &[u8]) -> Result<()> {
            self.connect()?.set_secret(secret)
        }
        fn get_secret(&self) -> Result<Vec<u8>> {
            self.connect()?.get_secret()
        }
        fn delete_credential(&self) -> Result<()> {
            self.connect()?.delete_credential()
        }
        fn get_credential(&self) -> Result<Option<Arc<Credential>>> {
            self.connect()?.get_credential().map(|_| None)
        }
        fn get_specifiers(&self) -> Option<(String, String)> {
            Some((self.service.clone(), self.user.clone()))
        }
        fn as_any(&self) -> &dyn std::any::Any {
            self
        }
        fn debug_fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
            std::fmt::Debug::fmt(self, f)
        }
    }
}

#[cfg(all(test, unix, not(target_os = "macos")))]
mod tests {
    use super::*;

    /// Needs a Secret Service with an unlocked default collection:
    /// `dbus-run-session -- sh -c 'printf x | gnome-keyring-daemon --unlock
    /// --components=secrets && cargo test -p ax-utils --features
    /// credential-store -- --ignored secret_service'`.
    #[test]
    #[ignore = "needs a running Secret Service"]
    fn secret_service_round_trip_and_an_entry_of_keyring_3() {
        let ours = entry("io.wenneker.ax.test", "round-trip").unwrap();
        assert!(matches!(ours.get_password(), Err(Error::NoEntry)));
        ours.set_password("one").unwrap();
        ours.set_password("two").unwrap();
        assert_eq!(ours.get_password().unwrap(), "two");
        ours.delete_credential().unwrap();
        assert!(matches!(ours.get_password(), Err(Error::NoEntry)));

        // keyring 3 added a target and an application to the attributes.
        let store = std::process::Command::new("sh")
            .args(["-c", "printf old | secret-tool store --label=old service io.wenneker.ax.test username v3 target default application rust-keyring"])
            .status()
            .unwrap();
        assert!(store.success());
        let old = entry("io.wenneker.ax.test", "v3").unwrap();
        assert_eq!(old.get_password().unwrap(), "old");
        old.set_password("new").unwrap();
        assert_eq!(old.get_password().unwrap(), "new");
        old.delete_credential().unwrap();
        assert!(matches!(old.get_password(), Err(Error::NoEntry)));
    }
}
