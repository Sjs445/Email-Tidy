use crate::{provider::ImapProvider, scan};
use std::error::Error;

pub type MailError = Box<dyn Error>;

/// What the app needs from any account, however it connects
pub trait Mailbox {
    fn scan(
        &mut self,
        limit: u32,
        on_progress: &mut dyn FnMut(u32, u32),
    ) -> Result<Vec<scan::Sender>, MailError>;

    fn move_to_spam(&mut self, address: &str) -> Result<usize, MailError>;
}

pub struct ImapMailbox {
    pub provider: &'static ImapProvider,
    pub email: String,
    pub password: String,
}

impl Mailbox for ImapMailbox {
    fn scan(
        &mut self,
        limit: u32,
        on_progress: &mut dyn FnMut(u32, u32),
    ) -> Result<Vec<scan::Sender>, MailError> {
        scan::scan_imap(self.provider, &self.email, &self.password, "INBOX", limit, on_progress)
    }

    fn move_to_spam(&mut self, address: &str) -> Result<usize, MailError> {
        scan::move_to_spam(self.provider, &self.email, &self.password, address)
    }
}
