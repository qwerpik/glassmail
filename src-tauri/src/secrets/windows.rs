use keyring::{Entry, Error};

pub fn store(address: &str, password: &str) -> Result<(), String> {
    entry(address)?
        .set_password(password)
        .map_err(keyring_error)
}

pub fn password(address: &str) -> Result<String, String> {
    entry(address)?.get_password().map_err(|error| match error {
        Error::NoEntry => format!("No password for {address} in the keyring"),
        error => keyring_error(error),
    })
}

fn entry(address: &str) -> Result<Entry, String> {
    Entry::new("glassmail", address).map_err(keyring_error)
}

fn keyring_error(error: Error) -> String {
    format!("Windows Credential Manager isn't available: {error}")
}
