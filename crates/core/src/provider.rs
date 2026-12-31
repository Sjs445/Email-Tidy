/// Everything that differs between IMAP providers
#[derive(Debug, serde::Serialize)]
pub struct ImapProvider {
    pub id: &'static str,
    pub name: &'static str,
    pub host: &'static str,
    /// Used when the server doesn't flag which folder is spam
    pub spam_folder: &'static str,
    pub password_url: &'static str,
    pub password_step: &'static str,
    /// Set when the server writes one Authentication-Results header per check:
    /// the name on the one that holds the DKIM result
    pub dkim_server: Option<&'static str>,
    /// Retry sign-in with only the part before the @
    pub short_login: bool,
}

pub const IMAP_PROVIDERS: &[ImapProvider] = &[
    ImapProvider {
        id: "yahoo",
        name: "Yahoo",
        host: "imap.mail.yahoo.com",
        spam_folder: "Bulk",
        password_url: "https://login.yahoo.com/account/security",
        password_step: "Under External connections, choose Create app password.",
        dkim_server: None,
        short_login: false,
    },
    ImapProvider {
        id: "icloud",
        name: "iCloud",
        host: "imap.mail.me.com",
        spam_folder: "Junk",
        password_url: "https://account.apple.com",
        password_step: "Under Sign-In and Security, choose App-Specific Passwords.",
        dkim_server: Some("dkim-verifier.icloud.com"),
        short_login: true,
    },
];

pub fn find(id: &str) -> Option<&'static ImapProvider> {
    IMAP_PROVIDERS.iter().find(|p| p.id == id)
}
