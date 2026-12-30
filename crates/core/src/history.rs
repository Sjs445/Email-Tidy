use crate::scan::Sender;
use std::{collections::HashMap, fs, io, path::PathBuf};

/// Senders get this long to act before new mail counts against them
const GRACE_SECS: i64 = 2 * 24 * 60 * 60;

#[derive(Debug, PartialEq, Eq)]
pub enum Status {
    New,
    Unsubscribed,
    StillSending,
}

impl Status {
    pub fn as_str(&self) -> &'static str {
        match self {
            Status::New => "new",
            Status::Unsubscribed => "unsubscribed",
            Status::StillSending => "still-sending",
        }
    }
}

/// Address -> when we asked to unsubscribe (unix seconds)
pub struct History {
    path: PathBuf,
    entries: HashMap<String, i64>,
}

impl History {
    pub fn load(path: PathBuf) -> io::Result<Self> {
        let entries = match fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(e) if e.kind() == io::ErrorKind::NotFound => HashMap::new(),
            Err(e) => return Err(e),
        };
        Ok(Self { path, entries })
    }

    pub fn record(&mut self, address: &str, at: i64) -> io::Result<()> {
        self.entries.insert(address.to_string(), at);
        if let Some(dir) = self.path.parent() {
            fs::create_dir_all(dir)?;
        }
        // write then rename, so a crash can't leave half a file
        let tmp = self.path.with_extension("tmp");
        fs::write(&tmp, serde_json::to_vec(&self.entries)?)?;
        fs::rename(tmp, &self.path)
    }

    pub fn status(&self, sender: &Sender) -> Status {
        match self.entries.get(&sender.address) {
            None => Status::New,
            Some(&at) if sender.last_listed.is_some_and(|d| d > at + GRACE_SECS) => {
                Status::StillSending
            }
            Some(_) => Status::Unsubscribed,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::collect;

    #[test]
    fn saves_and_flags_senders_that_keep_mailing() {
        let path = std::env::temp_dir()
            .join(format!("email-tidy-{}", std::process::id()))
            .join("history.json");
        let raw: &[u8] = b"From: a@example.com\r\nList-Unsubscribe: <https://example.com/u>\r\n";
        let sender = &collect([(raw, 1_000_000)])[0];

        let mut history = History::load(path.clone()).unwrap();
        assert_eq!(history.status(sender), Status::New);

        history.record("a@example.com", 999_000).unwrap();
        let history = History::load(path.clone()).unwrap();
        assert_eq!(history.status(sender), Status::Unsubscribed);

        let mut history = history;
        history.record("a@example.com", 1).unwrap();
        assert_eq!(history.status(sender), Status::StillSending);

        fs::remove_dir_all(path.parent().unwrap()).unwrap();
    }
}
