use crate::{provider::ImapProvider, scan};
use std::error::Error;

pub type MailError = Box<dyn Error>;

/// Where a sender's mail can be moved. Both are recoverable.
#[derive(Clone, Copy)]
pub enum Folder {
    Spam,
    Trash,
}

/// What the app needs from any account, however it connects
pub trait Mailbox {
    fn scan(
        &mut self,
        limit: u32,
        on_progress: &mut dyn FnMut(u32, u32),
    ) -> Result<Vec<scan::Sender>, MailError>;

    /// Moves all inbox mail from exactly this address
    fn move_all(&mut self, address: &str, to: Folder) -> Result<usize, MailError>;
}

pub struct ImapMailbox {
    pub provider: ImapProvider,
    pub email: String,
    pub password: String,
}

impl Mailbox for ImapMailbox {
    fn scan(
        &mut self,
        limit: u32,
        on_progress: &mut dyn FnMut(u32, u32),
    ) -> Result<Vec<scan::Sender>, MailError> {
        scan::scan_imap(&self.provider, &self.email, &self.password, "INBOX", limit, on_progress)
    }

    fn move_all(&mut self, address: &str, to: Folder) -> Result<usize, MailError> {
        scan::move_all(&self.provider, &self.email, &self.password, address, to)
    }
}
