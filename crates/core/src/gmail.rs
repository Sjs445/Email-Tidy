//! Gmail over its REST API, reading only message headers
use crate::{
    mailbox::{Folder, MailError, Mailbox},
    scan::{self, Sender},
};
use serde_json::{json, Value};
use std::{
    thread,
    time::{Duration, Instant},
};

const API: &str = "https://gmail.googleapis.com/gmail/v1/users/me";
const HEADERS: [&str; 5] = [
    "From",
    "Subject",
    "List-Unsubscribe",
    "List-Unsubscribe-Post",
    "Authentication-Results",
];

/// Google allows 6,000 quota units per user per minute and a message costs 20,
/// so: a short burst, then stay under 300 messages a minute
const BURST: usize = 200;
const PER_SECOND: f64 = 4.5;

fn pace(fetched: usize) -> Duration {
    Duration::from_secs_f64(fetched.saturating_sub(BURST) as f64 / PER_SECOND)
}

fn is_rate_limit(code: u16, body: &str) -> bool {
    code == 429
        || code >= 500
        || ["ateLimitExceeded", "RATE_LIMIT_EXCEEDED", "Quota exceeded"]
            .iter()
            .any(|reason| body.contains(reason))
}

/// Braces mean "either" in Gmail search
const QUICK_QUERY: &str = "in:inbox {unsubscribe category:promotions}";

pub struct GmailMailbox {
    pub access_token: String,
    /// Only fetch messages likely to be from mailing lists
    pub quick: bool,
}

/// Retries when Google asks us to slow down
fn send(request: ureq::Request, body: Option<&Value>) -> Result<String, MailError> {
    let mut wait = Duration::from_millis(500);
    for attempt in 0.. {
        let result = match body {
            Some(body) => request
                .clone()
                .set("Content-Type", "application/json")
                .send_string(&body.to_string()),
            None => request.clone().call(),
        };
        match result {
            Ok(response) => return Ok(response.into_string()?),
            Err(ureq::Error::Status(code, response)) => {
                let text = response.into_string().unwrap_or_default();
                // enough attempts to outlast the one-minute quota window
                if !is_rate_limit(code, &text) || attempt >= 10 {
                    let detail = serde_json::from_str::<Value>(&text)
                        .ok()
                        .and_then(|v| v["error"]["message"].as_str().map(str::to_owned))
                        .unwrap_or_default();
                    return Err(format!("Gmail error {code}. {detail}").into());
                }
            }
            Err(e) => return Err(e.into()),
        }
        thread::sleep(wait);
        wait = (wait * 2).min(Duration::from_secs(20));
    }
    unreachable!()
}

impl GmailMailbox {
    fn get(&self, request: ureq::Request) -> Result<Value, MailError> {
        let auth = format!("Bearer {}", self.access_token);
        Ok(serde_json::from_str(&send(request.set("Authorization", &auth), None)?)?)
    }

    pub fn email(&self) -> Result<String, MailError> {
        let profile = self.get(ureq::get(&format!("{API}/profile")))?;
        Ok(profile["emailAddress"].as_str().ok_or("No Gmail address")?.to_string())
    }

    /// Message ids matching a search, newest first
    fn ids(&self, query: &str, limit: u32) -> Result<Vec<String>, MailError> {
        let mut ids = Vec::new();
        let mut page: Option<String> = None;
        while ids.len() < limit as usize {
            let size = (limit as usize - ids.len()).min(500);
            let mut request = ureq::get(&format!("{API}/messages"))
                .query("q", query)
                .query("maxResults", &size.to_string());
            if let Some(token) = &page {
                request = request.query("pageToken", token);
            }
            let body = self.get(request)?;
            for message in body["messages"].as_array().into_iter().flatten() {
                ids.extend(message["id"].as_str().map(str::to_owned));
            }
            page = body["nextPageToken"].as_str().map(str::to_owned);
            if page.is_none() {
                break;
            }
        }
        Ok(ids)
    }

    fn headers(&self, id: &str) -> Result<(Vec<u8>, i64), MailError> {
        let mut request = ureq::get(&format!("{API}/messages/{id}")).query("format", "metadata");
        for name in HEADERS {
            request = request.query("metadataHeaders", name);
        }
        Ok(to_raw(&self.get(request)?))
    }

    /// Fetches a few messages at a time, keeping their order
    fn fetch(&self, ids: &[String]) -> Result<Vec<(Vec<u8>, i64)>, MailError> {
        thread::scope(|scope| {
            let workers: Vec<_> = ids
                .chunks(ids.len().div_ceil(8).max(1))
                .map(|part| {
                    scope.spawn(move || {
                        part.iter()
                            .map(|id| self.headers(id).map_err(|e| e.to_string()))
                            .collect::<Result<Vec<_>, _>>()
                    })
                })
                .collect();
            let mut all = Vec::new();
            for worker in workers {
                all.extend(worker.join().map_err(|_| "Scan failed")??);
            }
            Ok(all)
        })
    }
}

/// Turns the API's JSON into the header text the parser already reads
fn to_raw(message: &Value) -> (Vec<u8>, i64) {
    let mut raw = String::new();
    for header in message["payload"]["headers"].as_array().into_iter().flatten() {
        if let (Some(name), Some(value)) = (header["name"].as_str(), header["value"].as_str()) {
            let value = value.replace(['\r', '\n'], " ");
            raw.push_str(&format!("{name}: {value}\r\n"));
        }
    }
    let millis: i64 = message["internalDate"]
        .as_str()
        .and_then(|d| d.parse().ok())
        .unwrap_or(0);
    (raw.into_bytes(), millis / 1000)
}

impl Mailbox for GmailMailbox {
    fn scan(
        &mut self,
        limit: u32,
        on_progress: &mut dyn FnMut(u32, u32),
    ) -> Result<Vec<Sender>, MailError> {
        let query = if self.quick { QUICK_QUERY } else { "in:inbox" };
        let mut ids = self.ids(query, limit)?;
        ids.reverse(); // oldest first
        let mut headers = Vec::with_capacity(ids.len());
        let started = Instant::now();
        for batch in ids.chunks(40) {
            thread::sleep(pace(headers.len() + batch.len()).saturating_sub(started.elapsed()));
            headers.extend(self.fetch(batch)?);
            on_progress(headers.len() as u32, ids.len() as u32);
        }
        Ok(scan::collect_from(
            headers.iter().map(|(raw, date)| (raw.as_slice(), *date)),
            Some("mx.google.com"),
        ))
    }

    fn move_all(&mut self, address: &str, to: Folder) -> Result<usize, MailError> {
        if address.contains(|c: char| c.is_whitespace() || "\"(){}".contains(c)) {
            return Err("Can't search for that address".into());
        }
        let ids = self.ids(&format!("in:inbox from:{address}"), u32::MAX)?;
        // Gmail's search is loose, so check each sender exactly
        let mut exact = Vec::new();
        for batch in ids.chunks(40) {
            for (id, (raw, date)) in batch.iter().zip(self.fetch(batch)?) {
                let sender = scan::collect([(raw.as_slice(), date)]);
                if sender.first().is_some_and(|s| s.address == address) {
                    exact.push(id.clone());
                }
            }
        }
        let label = match to {
            Folder::Spam => "SPAM",
            Folder::Trash => "TRASH",
        };
        let auth = format!("Bearer {}", self.access_token);
        for batch in exact.chunks(1000) {
            let request = ureq::post(&format!("{API}/messages/batchModify"))
                .set("Authorization", &auth);
            let body = json!({ "ids": batch, "addLabelIds": [label], "removeLabelIds": ["INBOX"] });
            send(request, Some(&body))?;
        }
        Ok(exact.len())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn paces_after_the_burst() {
        assert_eq!(pace(BURST), Duration::ZERO);
        assert!(pace(500) > Duration::from_secs(60));
        assert!(is_rate_limit(403, "userRateLimitExceeded"));
        assert!(!is_rate_limit(403, "insufficientPermissions"));
    }

    #[test]
    fn api_headers_feed_the_shared_parser() {
        let message = json!({ "internalDate": "5000", "payload": { "headers": [
            { "name": "From", "value": "News <n@example.com>" },
            { "name": "List-Unsubscribe", "value": "<https://example.com/u>" },
            { "name": "List-Unsubscribe-Post", "value": "List-Unsubscribe=One-Click" },
            { "name": "Authentication-Results", "value": "mx.google.com; dkim=pass" },
        ]}});
        let (raw, date) = to_raw(&message);
        let senders = scan::collect_from([(raw.as_slice(), date)], Some("mx.google.com"));
        assert_eq!(senders[0].one_click_url(), Some("https://example.com/u"));
        assert_eq!(senders[0].last_listed, Some(5));
    }
}
