use email_tidy_core::{classify, Action};
use std::{collections::HashMap, env, error::Error};

fn header<'a>(headers: &'a str, name: &str) -> Option<&'a str> {
    headers.lines().find_map(|line| {
        let (key, value) = line.split_once(':')?;
        key.eq_ignore_ascii_case(name).then(|| value.trim())
    })
}

fn main() -> Result<(), Box<dyn Error>> {
    let email = env::var("YAHOO_EMAIL")?;
    let password = env::var("YAHOO_APP_PASSWORD")?;
    let host = "imap.mail.yahoo.com";

    let tls = native_tls::TlsConnector::new()?;
    let client = imap::connect((host, 993), host, &tls)?;
    let mut session = client.login(email, password).map_err(|e| e.0)?;

    // examine opens the inbox read-only
    let total = session.examine("INBOX")?.exists;
    if total == 0 {
        println!("Inbox is empty");
        return Ok(());
    }
    let range = format!("{}:{total}", total.saturating_sub(499).max(1));
    let messages = session.fetch(range, "BODY.PEEK[HEADER]")?;

    let target = env::args().nth(1);
    let mut chosen = None;

    // one entry per sender; the newest message wins
    let mut senders = HashMap::new();
    for message in messages.iter() {
        let raw = String::from_utf8_lossy(message.header().unwrap_or_default());
        let headers = raw.replace("\r\n ", " ").replace("\r\n\t", " ");
        let action = classify(
            header(&headers, "List-Unsubscribe"),
            header(&headers, "List-Unsubscribe-Post"),
        );
        let kind = match &action {
            Action::OneClick(_) => "one-click",
            Action::Mailto(_) => "mailto",
            Action::OpenPage(_) => "open page",
            Action::Unsupported => "unsupported",
        };
        let from = header(&headers, "From").unwrap_or("unknown").to_string();
        if let (Some(t), Action::OneClick(url)) = (&target, &action) {
    let dkim = header(&headers, "Authentication-Results")
        .is_some_and(|v| v.contains("dkim=pass"));
    if dkim && from.contains(&format!("<{t}>")) {
        chosen = Some(url.clone());
    }
}
        if kind == "unsupported" {
        // never overwrite a usable result with a missing header
        senders.entry(from).or_insert(kind);
        } else {
        senders.insert(from, kind);
        }
    }
    session.logout()?;
    if let Some(url) = chosen {
    println!("Status: {}", email_tidy_core::send::one_click(&url)?);
}

    for (from, kind) in &senders {
    if *kind == "one-click" {
        println!("{from}");
      }
    }
    let mut counts = HashMap::new();
    for kind in senders.values() {
        *counts.entry(kind).or_insert(0) += 1;
    }
    println!("{} senders: {counts:?}", senders.len());
    Ok(())
}
