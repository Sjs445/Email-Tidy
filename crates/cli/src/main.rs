use email_tidy_core::{scan::scan_imap, send::one_click};
use std::{env, error::Error};

fn main() -> Result<(), Box<dyn Error>> {
    let email = env::var("YAHOO_EMAIL")?;
    let password = env::var("YAHOO_APP_PASSWORD")?;
    let target = env::args().nth(1).map(|t| t.to_ascii_lowercase());
    let yahoo = email_tidy_core::provider::find("yahoo").ok_or("Unknown provider")?;
    let senders = scan_imap(yahoo, &email, &password, "INBOX", 500, |_, _| {})?;

    if let Some(target) = target {
        match senders
            .iter()
            .find(|s| s.address == target)
            .and_then(|s| s.one_click_url())
        {
            Some(url) => println!("Status: {}", one_click(url)?),
            None => println!("No verified one-click unsubscribe for {target}"),
        }
        return Ok(());
    }

    let ready: Vec<_> = senders.iter().filter(|s| s.one_click_url().is_some()).collect();
    for sender in &ready {
        println!("{}", sender.from);
    }
    println!("{} senders, {} with one-click", senders.len(), ready.len());
    Ok(())
}
