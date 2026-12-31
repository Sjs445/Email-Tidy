//! Google sign-in for installed apps: browser, loopback redirect and PKCE
use crate::mailbox::MailError;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader, ErrorKind, Write},
    net::TcpListener,
    thread,
    time::{Duration, Instant},
};

const SCOPE: &str = "https://www.googleapis.com/auth/gmail.modify";
const TOKEN_URL: &str = "https://oauth2.googleapis.com/token";

#[derive(Clone, Copy)]
pub struct Client {
    pub id: &'static str,
    pub secret: &'static str,
}

#[derive(serde::Deserialize)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub scope: String,
}

fn random() -> Result<String, MailError> {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).map_err(|e| e.to_string())?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn token_request(form: &[(&str, &str)]) -> Result<Tokens, MailError> {
    let body = ureq::post(TOKEN_URL).send_form(form)?.into_string()?;
    Ok(serde_json::from_str(&body)?)
}

/// Opens the consent page and waits up to three minutes for Google to redirect back
pub fn sign_in(
    client: Client,
    open: impl FnOnce(&str) -> Result<(), MailError>,
) -> Result<Tokens, MailError> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let redirect = format!("http://127.0.0.1:{}", listener.local_addr()?.port());
    let (state, verifier) = (random()?, random()?);

    let url = ureq::get("https://accounts.google.com/o/oauth2/v2/auth")
        .query("client_id", client.id)
        .query("redirect_uri", &redirect)
        .query("response_type", "code")
        .query("scope", SCOPE)
        .query("state", &state)
        .query("code_challenge", &challenge(&verifier))
        .query("code_challenge_method", "S256")
        .query("access_type", "offline")
        .query("prompt", "consent")
        .request_url()?;
    open(url.as_url().as_str())?;

    let code = wait_for_code(&listener, &state)?;
    let tokens = token_request(&[
        ("client_id", client.id),
        ("client_secret", client.secret),
        ("code", &code),
        ("code_verifier", &verifier),
        ("redirect_uri", &redirect),
        ("grant_type", "authorization_code"),
    ])?;
    // the consent screen lets people untick permissions
    if !tokens.scope.split(' ').any(|s| s == SCOPE) {
        return Err("Gmail access wasn't granted".into());
    }
    Ok(tokens)
}

fn wait_for_code(listener: &TcpListener, state: &str) -> Result<String, MailError> {
    let deadline = Instant::now() + Duration::from_secs(180);
    while Instant::now() < deadline {
        let mut stream = match listener.accept() {
            Ok((stream, _)) => stream,
            Err(e) if e.kind() == ErrorKind::WouldBlock => {
                thread::sleep(Duration::from_millis(200));
                continue;
            }
            Err(e) => return Err(e.into()),
        };
        stream.set_nonblocking(false)?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut line = String::new();
        if BufReader::new(&stream).read_line(&mut line).is_err() {
            continue;
        }
        let result = parse_redirect(&line, state);
        let message = match &result {
            Some(Ok(_)) => "Signed in. You can close this tab.",
            Some(Err(_)) => "Sign-in was cancelled.",
            None => "Waiting for sign-in.",
        };
        let _ = write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nConnection: close\r\n\r\n{message}"
        );
        if let Some(result) = result {
            return result;
        }
    }
    Err("Sign-in timed out".into())
}

/// None for requests that aren't our redirect
fn parse_redirect(line: &str, state: &str) -> Option<Result<String, MailError>> {
    let path = line.split_whitespace().nth(1)?;
    let url = ureq::get(&format!("http://127.0.0.1{path}")).request_url().ok()?;
    let get = |name: &str| {
        url.as_url()
            .query_pairs()
            .find(|(key, _)| key == name)
            .map(|(_, value)| value.into_owned())
    };
    if get("state")? != state {
        return None;
    }
    Some(get("code").ok_or_else(|| "Sign-in was cancelled".into()))
}

pub fn access_token(client: Client, refresh_token: &str) -> Result<String, MailError> {
    let tokens = token_request(&[
        ("client_id", client.id),
        ("client_secret", client.secret),
        ("refresh_token", refresh_token),
        ("grant_type", "refresh_token"),
    ])
    .map_err(|_| "Google sign-in expired. Sign in again.")?;
    Ok(tokens.access_token)
}

/// Best effort: ends the app's access when the user signs out
pub fn revoke(refresh_token: &str) {
    let _ = ureq::post("https://oauth2.googleapis.com/revoke")
        .send_form(&[("token", refresh_token)]);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pkce_matches_the_rfc_example() {
        assert_eq!(
            challenge("dBjftJeZ4CVP-mB92K27uhbUJU1p1r_wW1gFWFOEjXk"),
            "E9Melhoa2OwvFrEMTJguCHaoeK1t8URWbuGJSstw-cM"
        );
    }

    #[test]
    fn only_accepts_a_redirect_with_our_state() {
        assert!(parse_redirect("GET /?state=bad&code=x HTTP/1.1", "good").is_none());
        let code = parse_redirect("GET /?state=good&code=4%2Fabc HTTP/1.1", "good");
        assert_eq!(code.unwrap().unwrap(), "4/abc");
    }
}
