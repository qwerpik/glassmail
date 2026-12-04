use keyring::{Entry, Error};

pub fn store(address: &str, password: &str) -> Result<(), String> {
    entry(address)?
        .set_password(password)
        .map_err(keyring_error)
}

/// The password under the app's name, else under its old name (then kept under the new one).
pub fn password(address: &str) -> Result<String, String> {
    match entry(address)?.get_password() {
        Ok(found) => Ok(found),
        Err(Error::NoEntry) => {
            let old = Entry::new(crate::config::OLD_NAME, address).map_err(keyring_error)?;
            let found = old.get_password().map_err(|error| match error {
                Error::NoEntry => format!("No password for {address} in the keyring"),
                error => keyring_error(error),
            })?;
            let _ = store(address, &found);
            Ok(found)
        }
        Err(error) => Err(keyring_error(error)),
    }
}

fn entry(address: &str) -> Result<Entry, String> {
    Entry::new(crate::config::NAME, address).map_err(keyring_error)
}

fn keyring_error(error: Error) -> String {
    format!("Windows Credential Manager isn't available: {error}")
}
