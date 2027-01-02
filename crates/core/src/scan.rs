use crate::{classify, mailbox::Folder, provider::ImapProvider, Action};
use std::{collections::HashMap, error::Error};

/// How many recent subjects are kept for each sender
const SUBJECTS: usize = 10;

#[derive(Debug, Clone, serde::Serialize)]
pub struct Subject {
    /// Unix seconds
    pub date: i64,
    pub text: String,
}

#[derive(Debug)]
pub struct Sender {
    /// Newest first, held in memory only
    pub subjects: Vec<Subject>,
    pub address: String,
    pub from: String,
    pub action: Action,
    pub dkim_pass: bool,
    /// Newest message carrying an unsubscribe header (unix seconds)
    pub last_listed: Option<i64>,
    /// Messages from this address in the scanned range
    pub count: u32,
}

impl Sender {
    /// The unsubscribe web page, for the user to confirm on
    pub fn page_url(&self) -> Option<&str> {
        match &self.action {
            Action::OneClick(url) | Action::OpenPage(url) => Some(url),
            _ => None,
        }
    }

    pub fn one_click_url(&self) -> Option<&str> {
        match &self.action {
            Action::OneClick(url) if self.dkim_pass => Some(url),
            _ => None,
        }
    }

    fn rank(&self) -> (bool, bool) {
        (self.action != Action::Unsupported, self.dkim_pass)
    }
}

fn header<'a>(headers: &'a str, name: &str) -> Option<&'a str> {
    headers.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

/// Reads only the topmost matching header, since a sender can add lower ones
fn dkim_passed(headers: &str, server: Option<&str>) -> bool {
    headers
        .lines()
        .filter_map(|line| line.split_once(':'))
        .filter(|(key, _)| key.eq_ignore_ascii_case("Authentication-Results"))
        .map(|(_, value)| value.trim())
        .find(|value| {
            server.is_none_or(|server| {
                value.split(';').next().is_some_and(|id| id.trim().eq_ignore_ascii_case(server))
            })
        })
        .is_some_and(|value| value.contains("dkim=pass"))
}

fn parse((raw, date): (&[u8], i64), dkim_server: Option<&str>) -> Sender {
    let headers = String::from_utf8_lossy(raw)
        .replace("\r\n ", " ")
        .replace("\r\n\t", " ");
    let from = header(&headers, "From").unwrap_or("unknown").to_string();
    let address = from
        .rsplit_once('<')
        .and_then(|(_, rest)| rest.split_once('>'))
        .map_or(from.as_str(), |(address, _)| address)
        .trim()
        .to_ascii_lowercase();

    let action = classify(
        header(&headers, "List-Unsubscribe"),
        header(&headers, "List-Unsubscribe-Post"),
    );

    let subject = header(&headers, "Subject").unwrap_or("(no subject)");

    Sender {
        subjects: vec![Subject { date, text: subject.chars().take(300).collect() }],
        address,
        last_listed: (action != Action::Unsupported).then_some(date),
        action,
        dkim_pass: dkim_passed(&headers, dkim_server),
        from,
        count: 1,
    }
}

/// One entry per address. Pass (headers, received time), oldest first.
pub fn collect<'a>(messages: impl IntoIterator<Item = (&'a [u8], i64)>) -> Vec<Sender> {
    collect_from(messages, None)
}

pub(crate) fn collect_from<'a>(
    messages: impl IntoIterator<Item = (&'a [u8], i64)>,
    dkim_server: Option<&str>,
) -> Vec<Sender> {
    let mut senders: HashMap<String, Sender> = HashMap::new();
    for mut sender in messages.into_iter().map(|m| parse(m, dkim_server)) {
        match senders.get_mut(&sender.address) {
            None => {
                senders.insert(sender.address.clone(), sender);
            }
            Some(old) => {
                let newest = old.last_listed.max(sender.last_listed);
                let count = old.count + 1;
                // messages arrive oldest first, so the newest goes in front
                let mut subjects = std::mem::take(&mut old.subjects);
                subjects.splice(0..0, sender.subjects.iter().cloned());
                subjects.truncate(SUBJECTS);
                if sender.rank() >= old.rank() {
                    sender.last_listed = newest;
                    *old = sender;
                } else {
                    old.last_listed = newest;
                }
                old.count = count;
                old.subjects = subjects;
            }
        }
    }
    let mut senders: Vec<_> = senders.into_values().collect();
    senders.sort_by(|a, b| a.address.cmp(&b.address));
    senders
}

struct XOauth(String);

impl imap::Authenticator for XOauth {
    type Response = String;
    fn process(&self, _challenge: &[u8]) -> String {
        self.0.clone()
    }
}

type Session = imap::Session<native_tls::TlsStream<std::net::TcpStream>>;

fn connect(provider: &ImapProvider, email: &str, password: &str) -> Result<Session, Box<dyn Error>> {
    let tls = native_tls::TlsConnector::new()?;
    let client = imap::connect((provider.host.as_ref(), 993), provider.host.as_ref(), &tls)?;
    if provider.xoauth {
        let auth = XOauth(format!("user={email}\x01auth=Bearer {password}\x01\x01"));
        return Ok(client.authenticate("XOAUTH2", &auth).map_err(|e| e.0)?);
    }
    match client.login(email, password) {
        Ok(session) => Ok(session),
        Err((error, client)) => match email.split_once('@') {
            Some((user, _)) if provider.short_login => {
                Ok(client.login(user, password).map_err(|e| e.0)?)
            }
            _ => Err(error.into()),
        },
    }
}

pub fn scan_imap(
    provider: &ImapProvider,
    email: &str,
    password: &str,
    mailbox: &str,
    limit: u32,
    mut on_progress: impl FnMut(u32, u32),
) -> Result<Vec<Sender>, Box<dyn Error>> {
    let mut session = connect(provider, email, password)?;

    let total = session.examine(mailbox)?.exists;
    if total == 0 {
        session.logout()?;
        return Ok(Vec::new());
    }
    let first = total.saturating_sub(limit.saturating_sub(1)).max(1);
    // fetch in batches, oldest first, so progress can be reported
    let wanted = total - first + 1;
    let mut headers: Vec<(Vec<u8>, i64)> = Vec::new();
    let mut start = first;
    while start <= total {
        let end = start.saturating_add(249).min(total);
        let range = format!("{start}:{end}");
        let messages = session.fetch(range, "(INTERNALDATE BODY.PEEK[HEADER])")?;
        headers.extend(messages.iter().filter_map(|m| {
            let date = m.internal_date().map_or(0, |d| d.timestamp());
            Some((m.header()?.to_vec(), date))
        }));
        on_progress(end - first + 1, wanted);
        start = end + 1;
    }
    let senders = collect_from(
        headers.iter().map(|(raw, date)| (raw.as_slice(), *date)),
        provider.dkim_server.as_deref(),
    );
    session.logout()?;
    Ok(senders)
}

/// Moves every inbox message from exactly `address` to spam or trash.
/// Returns how many were moved. Nothing is sent to the sender.
pub fn move_all(
    provider: &ImapProvider,
    email: &str,
    password: &str,
    address: &str,
    to: Folder,
) -> Result<usize, Box<dyn Error>> {
    // the address comes from a mail header, so keep it from altering the command
    if !address.is_ascii() || address.contains(['"', '\\', '\r', '\n']) {
        return Err("Can't search for that address".into());
    }
    let mut session = connect(provider, email, password)?;

    // prefer whatever folder the server itself flags for this purpose
    let (flag, fallback) = match to {
        Folder::Spam => ("\\Junk", provider.spam_folder),
        Folder::Trash => ("\\Trash", provider.trash_folder),
    };
    let folder = session
        .list(Some(""), Some("*"))?
        .iter()
        .find(|name| {
            name.attributes().iter().any(|a| {
                matches!(a, imap::types::NameAttribute::Custom(c) if c.eq_ignore_ascii_case(flag))
            })
        })
        .map_or_else(|| fallback.to_string(), |name| name.name().to_string());

    session.select("INBOX")?;
    let mut found: Vec<u32> = session
        .uid_search(format!("FROM \"{address}\""))?
        .into_iter()
        .collect();
    found.sort_unstable();

    let mut moved = 0;
    for batch in found.chunks(200) {
        // IMAP's FROM search matches substrings, so check each sender exactly
        let messages = session.uid_fetch(uid_set(batch), "BODY.PEEK[HEADER]")?;
        let exact: Vec<u32> = messages
            .iter()
            .filter(|m| m.header().is_some_and(|h| parse((h, 0), None).address == address))
            .filter_map(|m| m.uid)
            .collect();
        if !exact.is_empty() {
            session.uid_mv(uid_set(&exact), &folder)?;
            moved += exact.len();
        }
    }
    session.logout()?;
    Ok(moved)
}

fn uid_set(uids: &[u32]) -> String {
    uids.iter().map(u32::to_string).collect::<Vec<_>>().join(",")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_icloud_dkim_from_the_right_header() {
        let server = Some("dkim-verifier.icloud.com");
        let real = "Authentication-Results: bimi.icloud.com; bimi=none\n\
            Authentication-Results: dkim-verifier.icloud.com; dkim=pass header.d=a.com\n";
        assert!(dkim_passed(real, server));

        // a line added by the sender sits below Apple's and must not win
        let forged = "Authentication-Results: dkim-verifier.icloud.com; dkim=none\n\
            Authentication-Results: dkim-verifier.icloud.com; dkim=pass\n";
        assert!(!dkim_passed(forged, server));
    }

    #[test]
    fn plain_mail_does_not_hide_a_newsletter() {
        let news: &[u8] = b"From: News <N@example.com>\r\n\
            List-Unsubscribe: <https://example.com/u>\r\n\
            List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n\
            Authentication-Results: mx; dkim=pass\r\n";
        let receipt: &[u8] = b"From: n@example.com\r\n";

        let senders = collect([(news, 100), (receipt, 200)]);

        assert_eq!(senders.len(), 1);
        assert_eq!(senders[0].count, 2);
        // the receipt is newer, so its subject comes first
        assert_eq!(senders[0].subjects.len(), 2);
        assert_eq!(senders[0].subjects[0].date, 200);
        assert_eq!(senders[0].one_click_url(), Some("https://example.com/u"));
        // a later receipt must not count as more list mail
        assert_eq!(senders[0].last_listed, Some(100));
    }
}
