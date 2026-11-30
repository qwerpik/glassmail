//! Passwords in the system keyring (Secret Service: GNOME Keyring, KWallet,
//! KeePassXC…), never in a file.

use std::collections::HashMap;

use secret_service::{EncryptionType, blocking::SecretService};

fn attributes(address: &str) -> HashMap<&str, &str> {
    HashMap::from([("application", "glassmail"), ("account", address)])
}

pub fn store(address: &str, password: &str) -> Result<(), String> {
    let ss = SecretService::connect(EncryptionType::Dh).map_err(keyring_error)?;
    let collection = ss.get_default_collection().map_err(keyring_error)?;
    collection.ensure_unlocked().map_err(keyring_error)?;
    collection
        .create_item(&format!("glassmail: {address}"), attributes(address), password.as_bytes(), true, "text/plain")
        .map_err(keyring_error)?;
    Ok(())
}

pub fn password(address: &str) -> Result<String, String> {
    find(attributes(address))?.ok_or_else(|| format!("No password for {address} in the keyring"))
}

/// The password Evolution saved for one of its accounts (`e-source-uid`).
pub fn evolution_password(source_uid: &str) -> Result<String, String> {
    find(HashMap::from([("e-source-uid", source_uid)]))?
        .ok_or_else(|| "Evolution has no saved password for this account".to_string())
}

fn find(attributes: HashMap<&str, &str>) -> Result<Option<String>, String> {
    let ss = SecretService::connect(EncryptionType::Dh).map_err(keyring_error)?;
    let found = ss.search_items(attributes).map_err(keyring_error)?;
    if let Some(item) = found.unlocked.first() {
        return item.get_secret().map(|s| Some(String::from_utf8_lossy(&s).into_owned())).map_err(keyring_error);
    }
    if let Some(item) = found.locked.first() {
        item.unlock().map_err(keyring_error)?;
        return item.get_secret().map(|s| Some(String::from_utf8_lossy(&s).into_owned())).map_err(keyring_error);
    }
    Ok(None)
}

fn keyring_error(e: secret_service::Error) -> String {
    format!("The keyring isn't available: {e}")
}
