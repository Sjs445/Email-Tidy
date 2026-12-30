//! The Yahoo login, kept in the system keychain
use keyring::{Entry, Error};

fn entry() -> Result<Entry, String> {
    Entry::new("com.shanespangenberg.emailtidy", "yahoo").map_err(|e| e.to_string())
}

pub fn save(email: &str, password: &str) -> Result<(), String> {
    entry()?
        .set_password(&format!("{email}\n{password}"))
        .map_err(|e| e.to_string())
}

/// Returns (email, password), or None if nothing is saved
pub fn load() -> Result<Option<(String, String)>, String> {
    match entry()?.get_password() {
        Ok(secret) => Ok(secret
            .split_once('\n')
            .map(|(email, password)| (email.to_string(), password.to_string()))),
        Err(Error::NoEntry) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

pub fn forget() -> Result<(), String> {
    match entry()?.delete_credential() {
        Ok(()) | Err(Error::NoEntry) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}
