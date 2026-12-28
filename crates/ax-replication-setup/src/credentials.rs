//! Local replication secrets are stored in the OS credential store, never JSON.
use ax_utils::credential_store;
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::path::Path;

#[derive(Clone, Serialize, Deserialize)]
pub struct Credentials {
    pub token: String,
    pub control: String,
}

fn entry(root: &Path, node_id: &str) -> Result<credential_store::Entry, String> {
    let root = root
        .canonicalize()
        .map_err(|_| "Cannot resolve replication project")?;
    let id = hex::encode(Sha256::digest(
        format!("{}:{node_id}", root.display()).as_bytes(),
    ));
    credential_store::entry("io.wenneker.ax.replication", &id)
        .map_err(|_| "OS credential store unavailable".into())
}

/// Whether the OS credential store can be used at all, without storing
/// anything: reading an entry that does not exist must say "no entry".
pub fn usable(root: &Path) -> Result<(), String> {
    usable_entry(&entry(root, "availability-check")?)
}

fn usable_entry(entry: &credential_store::Entry) -> Result<(), String> {
    match entry.get_password() {
        Ok(_) | Err(credential_store::Error::NoEntry) => Ok(()),
        Err(_) => Err(
            "The OS credential store on this machine cannot be used, so replication cannot be set up here"
                .into(),
        ),
    }
}

pub fn load(root: &Path, node_id: &str) -> Result<Credentials, String> {
    let text = entry(root, node_id)?.get_password().map_err(|_| {
        "Replication credential unavailable; unlock the OS credential store or reconnect"
    })?;
    serde_json::from_str(&text).map_err(|_| "Stored replication credentials are invalid".into())
}

pub fn save(root: &Path, node_id: &str, credentials: &Credentials) -> Result<(), String> {
    write(&entry(root, node_id)?, credentials)
}

/// Return the actual prior keychain value for rollback if settings cannot commit.
pub fn replace(
    root: &Path,
    node_id: &str,
    credentials: &Credentials,
) -> Result<Option<Credentials>, String> {
    replace_entry(&entry(root, node_id)?, credentials)
}

fn replace_entry(
    entry: &credential_store::Entry,
    credentials: &Credentials,
) -> Result<Option<Credentials>, String> {
    let previous = match entry.get_password() {
        // A value that does not parse (older format, truncated) cannot be
        // restored on rollback, so it is simply overwritten.
        Ok(text) => match serde_json::from_str(&text) {
            Ok(previous) => Some(previous),
            Err(_) => {
                tracing::warn!("discarding unreadable stored replication credentials");
                None
            }
        },
        Err(credential_store::Error::NoEntry) => None,
        Err(_) => {
            return Err(
                "Cannot read replication credential store; unlock it before reconnecting".into(),
            )
        }
    };
    write(entry, credentials)?;
    Ok(previous)
}

fn write(entry: &credential_store::Entry, credentials: &Credentials) -> Result<(), String> {
    let text =
        serde_json::to_string(credentials).map_err(|_| "Cannot encode replication credentials")?;
    entry.set_password(&text).map_err(|_| "Cannot save replication credentials in the OS credential store; no plaintext fallback is used".into())
}

pub fn remove(root: &Path, node_id: &str) -> Result<(), String> {
    match entry(root, node_id)?.delete_credential() {
        Ok(()) | Err(credential_store::Error::NoEntry) => Ok(()),
        Err(_) => Err("Cannot remove replication credential from the OS credential store".into()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use credential_store::Entry;

    fn mock_entry() -> Entry {
        Entry::new_with_credential(std::sync::Arc::new(credential_store::mock::Cred {
            specifiers: ("service".into(), "user".into()),
            inner: Default::default(),
        }))
    }

    #[test]
    fn credentials_use_secure_storage_without_plaintext_fallback() {
        let entry = mock_entry();
        let mock: &credential_store::mock::Cred = entry.as_any().downcast_ref().unwrap();
        let credentials = Credentials {
            token: "replication-secret".into(),
            control: "local-control-secret".into(),
        };
        mock.set_error(credential_store::Error::Invalid(
            "store".into(),
            "locked".into(),
        ));
        assert!(write(&entry, &credentials)
            .unwrap_err()
            .contains("no plaintext fallback"));
        assert!(matches!(
            entry.get_password(),
            Err(credential_store::Error::NoEntry)
        ));
        write(&entry, &credentials).unwrap();
        let saved: Credentials = serde_json::from_str(&entry.get_password().unwrap()).unwrap();
        assert_eq!(saved.token, credentials.token);
        entry.delete_credential().unwrap();
        assert!(matches!(
            entry.get_password(),
            Err(credential_store::Error::NoEntry)
        ));
    }
    #[test]
    fn a_store_that_cannot_be_read_is_reported_before_anything_is_stored() {
        let entry = mock_entry();
        // Nothing stored yet: usable.
        assert_eq!(usable_entry(&entry), Ok(()));
        let mock: &credential_store::mock::Cred = entry.as_any().downcast_ref().unwrap();
        mock.set_error(credential_store::Error::NoStorageAccess("locked".into()));
        assert!(usable_entry(&entry).unwrap_err().contains("cannot be used"));
        entry.set_password("x").unwrap();
        assert_eq!(usable_entry(&entry), Ok(()));
    }

    #[test]
    fn replace_overwrites_a_stored_value_that_does_not_parse() {
        let entry = mock_entry();
        entry.set_password("{\"token\":\"trunc").unwrap();
        let credentials = Credentials {
            token: "replication-secret".into(),
            control: "local-control-secret".into(),
        };
        let previous = replace_entry(&entry, &credentials).unwrap();
        assert!(
            previous.is_none(),
            "an unreadable value has nothing to roll back to"
        );
        let saved: Credentials = serde_json::from_str(&entry.get_password().unwrap()).unwrap();
        assert_eq!(saved.token, credentials.token);
        let again = replace_entry(&entry, &credentials).unwrap().unwrap();
        assert_eq!(again.control, credentials.control);
    }
}
