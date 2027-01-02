//! Google and Microsoft sign-in for installed apps: browser, loopback redirect and PKCE
use crate::mailbox::MailError;
use base64::{engine::general_purpose::URL_SAFE_NO_PAD, Engine};
use sha2::{Digest, Sha256};
use std::{
    io::{BufRead, BufReader, ErrorKind, Write},
    net::TcpListener,
    thread,
    time::{Duration, Instant},
};

#[derive(Clone, Copy)]
pub struct Client {
    pub id: &'static str,
    /// Google requires one even for desktop apps; Microsoft must not get one
    pub secret: Option<&'static str>,
    auth_url: &'static str,
    token_url: &'static str,
    redirect_host: &'static str,
    /// The permission that must be granted
    required: &'static str,
    extra_scopes: &'static str,
    prompt: &'static str,
}

impl Client {
    pub fn google(id: &'static str, secret: &'static str) -> Self {
        Client {
            id,
            secret: Some(secret),
            auth_url: "https://accounts.google.com/o/oauth2/v2/auth",
            token_url: "https://oauth2.googleapis.com/token",
            redirect_host: "127.0.0.1",
            required: "https://www.googleapis.com/auth/gmail.modify",
            extra_scopes: "",
            prompt: "consent",
        }
    }

    /// Google's iOS clients have no secret and redirect to a custom scheme
    pub fn google_ios(id: &'static str) -> Self {
        Client { secret: None, ..Client::google(id, "") }
    }

    /// The scheme an iOS client redirects to: its ID with the parts reversed
    pub fn ios_scheme(&self) -> String {
        self.id.split('.').rev().collect::<Vec<_>>().join(".")
    }

    pub fn microsoft(id: &'static str) -> Self {
        Client {
            id,
            secret: None,
            auth_url: "https://login.microsoftonline.com/common/oauth2/v2.0/authorize",
            token_url: "https://login.microsoftonline.com/common/oauth2/v2.0/token",
            redirect_host: "localhost",
            required: "https://outlook.office.com/IMAP.AccessAsUser.All",
            extra_scopes: " offline_access openid email",
            prompt: "select_account",
        }
    }
}

#[derive(serde::Deserialize)]
pub struct Tokens {
    pub access_token: String,
    pub refresh_token: Option<String>,
    #[serde(default)]
    pub scope: String,
    pub id_token: Option<String>,
}

impl Tokens {
    /// The address named in Microsoft's ID token. Only used as the IMAP user
    /// name, and it came straight from the token endpoint over TLS.
    pub fn email(&self) -> Option<String> {
        let payload = self.id_token.as_deref()?.split('.').nth(1)?;
        let claims: serde_json::Value =
            serde_json::from_slice(&URL_SAFE_NO_PAD.decode(payload).ok()?).ok()?;
        ["email", "preferred_username"]
            .iter()
            .find_map(|key| claims[*key].as_str().map(str::to_owned))
    }
}

fn random() -> Result<String, MailError> {
    let mut bytes = [0u8; 32];
    getrandom::getrandom(&mut bytes).map_err(|e| e.to_string())?;
    Ok(URL_SAFE_NO_PAD.encode(bytes))
}

fn challenge(verifier: &str) -> String {
    URL_SAFE_NO_PAD.encode(Sha256::digest(verifier.as_bytes()))
}

fn token_request(client: Client, form: &[(&str, &str)]) -> Result<Tokens, MailError> {
    let mut form = form.to_vec();
    form.push(("client_id", client.id));
    if let Some(secret) = client.secret {
        form.push(("client_secret", secret));
    }
    let body = ureq::post(client.token_url).send_form(&form)?.into_string()?;
    Ok(serde_json::from_str(&body)?)
}

/// A sign-in that is waiting for the browser to come back
pub struct Pending {
    pub url: String,
    redirect: String,
    state: String,
    verifier: String,
}

/// Builds the consent page address
pub fn begin(client: Client, redirect: String) -> Result<Pending, MailError> {
    let (state, verifier) = (random()?, random()?);
    let url = ureq::get(client.auth_url)
        .query("client_id", client.id)
        .query("redirect_uri", &redirect)
        .query("response_type", "code")
        .query("scope", &format!("{}{}", client.required, client.extra_scopes))
        .query("state", &state)
        .query("code_challenge", &challenge(&verifier))
        .query("code_challenge_method", "S256")
        .query("access_type", "offline")
        .query("prompt", client.prompt)
        .request_url()?;
    let url = url.as_url().as_str().to_string();
    Ok(Pending { url, redirect, state, verifier })
}

fn exchange(client: Client, pending: &Pending, code: &str) -> Result<Tokens, MailError> {
    let tokens = token_request(
        client,
        &[
            ("code", code),
            ("code_verifier", &pending.verifier),
            ("redirect_uri", &pending.redirect),
            ("grant_type", "authorization_code"),
        ],
    )?;
    // the consent screen lets people untick permissions
    if !tokens.scope.split(' ').any(|s| s == client.required) {
        return Err("Mail access wasn't granted".into());
    }
    Ok(tokens)
}

/// Finishes a sign-in from the address the browser was redirected to
pub fn finish(client: Client, pending: &Pending, callback: &str) -> Result<Tokens, MailError> {
    let code = code_from_callback(callback, &pending.state)?;
    exchange(client, pending, &code)
}

fn code_from_callback(callback: &str, state: &str) -> Result<String, MailError> {
    let query = callback.split_once('?').map_or("", |(_, q)| q);
    let query = query.split('#').next().unwrap_or_default();
    parse_redirect(&format!("GET /?{query} "), state)
        .unwrap_or_else(|| Err("Sign-in response didn't match".into()))
}

/// Desktop: opens the consent page and waits up to three minutes for the redirect
pub fn sign_in(
    client: Client,
    open: impl FnOnce(&str) -> Result<(), MailError>,
) -> Result<Tokens, MailError> {
    let listener = TcpListener::bind("127.0.0.1:0")?;
    listener.set_nonblocking(true)?;
    let port = listener.local_addr()?.port();
    let pending = begin(client, format!("http://{}:{port}", client.redirect_host))?;
    open(&pending.url)?;

    let code = wait_for_code(&listener, &pending.state)?;
    exchange(client, &pending, &code)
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

pub fn refresh(client: Client, refresh_token: &str) -> Result<Tokens, MailError> {
    token_request(
        client,
        &[("refresh_token", refresh_token), ("grant_type", "refresh_token")],
    )
    .map_err(|_| "Sign-in expired. Sign in again.".into())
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
    fn reads_the_ios_callback() {
        let client = Client::google_ios("123-abc.apps.googleusercontent.com");
        assert_eq!(client.ios_scheme(), "com.googleusercontent.apps.123-abc");
        assert!(client.secret.is_none());
        let callback = "com.googleusercontent.apps.123-abc:/oauth2redirect?state=s&code=c";
        assert_eq!(code_from_callback(callback, "s").unwrap(), "c");
        assert!(code_from_callback(callback, "other").is_err());
    }

    #[test]
    fn only_accepts_a_redirect_with_our_state() {
        assert!(parse_redirect("GET /?state=bad&code=x HTTP/1.1", "good").is_none());
        let code = parse_redirect("GET /?state=good&code=4%2Fabc HTTP/1.1", "good");
        assert_eq!(code.unwrap().unwrap(), "4/abc");
    }
}
