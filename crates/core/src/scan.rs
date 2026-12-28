use crate::{classify, Action};
use std::{collections::HashMap, error::Error};

#[derive(Debug)]
pub struct Sender {
    pub address: String,
    pub from: String,
    pub action: Action,
    pub dkim_pass: bool,
}

impl Sender {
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

fn parse(raw: &[u8]) -> Sender {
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

    Sender {
        address,
        action: classify(
            header(&headers, "List-Unsubscribe"),
            header(&headers, "List-Unsubscribe-Post"),
        ),
        dkim_pass: header(&headers, "Authentication-Results")
            .is_some_and(|v| v.contains("dkim=pass")),
        from,
    }
}

/// One entry per address. Pass messages oldest first.
pub fn collect<'a>(messages: impl IntoIterator<Item = &'a [u8]>) -> Vec<Sender> {
    let mut senders: HashMap<String, Sender> = HashMap::new();
    for sender in messages.into_iter().map(parse) {
        if senders
            .get(&sender.address)
            .is_none_or(|old| sender.rank() >= old.rank())
        {
            senders.insert(sender.address.clone(), sender);
        }
    }
    let mut senders: Vec<_> = senders.into_values().collect();
    senders.sort_by(|a, b| a.address.cmp(&b.address));
    senders
}

pub fn scan_imap(
    host: &str,
    email: &str,
    password: &str,
    mailbox: &str,
    limit: u32,
) -> Result<Vec<Sender>, Box<dyn Error>> {
    let tls = native_tls::TlsConnector::new()?;
    let client = imap::connect((host, 993), host, &tls)?;
    let mut session = client.login(email, password).map_err(|e| e.0)?;

    let total = session.examine(mailbox)?.exists;
    if total == 0 {
        session.logout()?;
        return Ok(Vec::new());
    }
    let first = total.saturating_sub(limit.saturating_sub(1)).max(1);
    let messages = session.fetch(format!("{first}:{total}"), "BODY.PEEK[HEADER]")?;
    let senders = collect(messages.iter().filter_map(|m| m.header()));
    session.logout()?;
    Ok(senders)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn plain_mail_does_not_hide_a_newsletter() {
        let news: &[u8] = b"From: News <N@example.com>\r\n\
            List-Unsubscribe: <https://example.com/u>\r\n\
            List-Unsubscribe-Post: List-Unsubscribe=One-Click\r\n\
            Authentication-Results: mx; dkim=pass\r\n";
        let receipt: &[u8] = b"From: n@example.com\r\n";

        let senders = collect([news, receipt]);

        assert_eq!(senders.len(), 1);
        assert_eq!(senders[0].one_click_url(), Some("https://example.com/u"));
    }
}
