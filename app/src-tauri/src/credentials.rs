//! One saved login per provider, kept in the system keychain
use keyring::{Entry, Error};

fn entry(provider: &str) -> Result<Entry, String> {
    Entry::new("com.shanespangenberg.emailtidy", provider).map_err(|e| e.to_string())
}

pub fn save(provider: &str, email: &str, password: &str) -> Result<(), String> {
    entry(provider)?
        .set_password(&format!("{email}\n{password}"))
        .map_err(|e| e.to_string())
}

/// Returns (email, password), or None if nothing is saved
pub fn load(provider: &str) -> Result<Option<(String, String)>, String> {
    match entry(provider)?.get_password() {
        Ok(secret) => Ok(secret
            .split_once('\n')
            .map(|(email, password)| (email.to_string(), password.to_string()))),
        Err(Error::NoEntry) => Ok(None),
        Err(e) => Err(e.to_string()),
    }
}

pub fn forget(provider: &str) -> Result<(), String> {
    match entry(provider)?.delete_credential() {
        Ok(()) | Err(Error::NoEntry) => Ok(()),
        Err(e) => Err(e.to_string()),
    }
}
