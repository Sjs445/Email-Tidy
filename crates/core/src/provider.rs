/// Everything that differs between IMAP providers
use std::borrow::Cow;

#[derive(Debug, Clone, serde::Serialize)]
pub struct ImapProvider {
    pub id: &'static str,
    pub name: &'static str,
    pub host: Cow<'static, str>,
    /// Used when the server doesn't flag which folder is spam
    pub spam_folder: &'static str,
    pub trash_folder: &'static str,
    pub password_url: &'static str,
    pub password_step: &'static str,
    /// Set when the server writes one Authentication-Results header per check:
    /// the name on the one that holds the DKIM result
    pub dkim_server: Option<Cow<'static, str>>,
    /// Retry sign-in with only the part before the @
    pub short_login: bool,
    /// Sign in with an OAuth access token instead of a password
    pub xoauth: bool,
}

pub const IMAP_PROVIDERS: &[ImapProvider] = &[
    ImapProvider {
        id: "yahoo",
        name: "Yahoo",
        host: Cow::Borrowed("imap.mail.yahoo.com"),
        spam_folder: "Bulk",
        trash_folder: "Trash",
        password_url: "https://login.yahoo.com/account/security",
        password_step: "Under External connections, choose Create app password.",
        dkim_server: None,
        short_login: false,
        xoauth: false,
    },
    ImapProvider {
        id: "icloud",
        name: "iCloud",
        host: Cow::Borrowed("imap.mail.me.com"),
        spam_folder: "Junk",
        trash_folder: "Deleted Messages",
        password_url: "https://account.apple.com",
        password_step: "Under Sign-In and Security, choose App-Specific Passwords.",
        dkim_server: Some(Cow::Borrowed("dkim-verifier.icloud.com")),
        short_login: true,
        xoauth: false,
    },
];

pub fn find(id: &str) -> Option<&'static ImapProvider> {
    IMAP_PROVIDERS.iter().find(|p| p.id == id)
}

/// Personal Outlook and Microsoft 365, over IMAP with OAuth
pub fn outlook() -> ImapProvider {
    ImapProvider {
        id: "outlook",
        name: "Outlook",
        host: Cow::Borrowed("outlook.office365.com"),
        spam_folder: "Junk",
        trash_folder: "Deleted",
        password_url: "",
        password_step: "",
        dkim_server: None,
        short_login: false,
        xoauth: true,
    }
}

/// A server the user typed in. Without the name their server signs results
/// with, a sender could forge one, so nothing is trusted for one-click.
pub fn custom(host: String, dkim_server: String) -> ImapProvider {
    let trusted = if dkim_server.is_empty() { "-".to_string() } else { dkim_server };
    ImapProvider {
        id: "other",
        name: "Other",
        host: Cow::Owned(host),
        spam_folder: "Junk",
        trash_folder: "Trash",
        password_url: "",
        password_step: "",
        dkim_server: Some(Cow::Owned(trusted)),
        short_login: false,
        xoauth: false,
    }
}
