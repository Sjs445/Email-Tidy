mod credentials;

use email_tidy_core::{
    gmail::GmailMailbox,
    oauth,
    history::History,
    mailbox::{Folder, ImapMailbox, Mailbox},
    provider::{self, ImapProvider},
    scan, send,
};
use std::{
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{async_runtime::spawn_blocking, AppHandle, Emitter, Manager, State};
use tauri_plugin_opener::OpenerExt;

/// Read at build time so the values stay out of the repo
fn oauth_client(provider: &str) -> Result<oauth::Client, String> {
    let client = if cfg!(target_os = "ios") {
        if provider != "gmail" {
            return Err("This sign-in isn't available on iPhone yet".into());
        }
        option_env!("GOOGLE_IOS_CLIENT_ID").map(oauth::Client::google_ios)
    } else if provider == "gmail" {
        option_env!("GOOGLE_CLIENT_ID")
            .zip(option_env!("GOOGLE_CLIENT_SECRET"))
            .map(|(id, secret)| oauth::Client::google(id, secret))
    } else {
        option_env!("MICROSOFT_CLIENT_ID").map(oauth::Client::microsoft)
    };
    client.ok_or_else(|| "This build has no client configured for this sign-in".into())
}

/// Builds the right kind of mailbox for a saved login
fn open_mailbox(
    provider: &str,
    email: String,
    secret: String,
    quick: bool,
) -> Result<Box<dyn Mailbox>, String> {
    let imap = |provider, password| -> Result<Box<dyn Mailbox>, String> {
        Ok(Box::new(ImapMailbox { provider, email: email.clone(), password }))
    };
    match provider {
        "gmail" => {
            let tokens = oauth::refresh(oauth_client(provider)?, &secret)
                .map_err(|e| e.to_string())?;
            Ok(Box::new(GmailMailbox { access_token: tokens.access_token, quick }))
        }
        "outlook" => {
            let tokens = oauth::refresh(oauth_client(provider)?, &secret)
                .map_err(|e| e.to_string())?;
            // Microsoft hands out a new refresh token each time
            if let Some(refresh) = &tokens.refresh_token {
                credentials::save(provider, &email, refresh)?;
            }
            imap(provider::outlook(), tokens.access_token)
        }
        "other" => {
            let (host, dkim) = credentials::load("other-server")?.ok_or("Enter your server")?;
            imap(provider::custom(host, dkim), secret)
        }
        _ => imap(find_provider(provider)?.clone(), secret),
    }
}

/// Signs in through the browser and returns the address
#[tauri::command]
async fn oauth_sign_in(provider: String, app: AppHandle) -> Result<String, String> {
    spawn_blocking(move || {
        let tokens = oauth::sign_in(oauth_client(&provider)?, |url| {
            Ok(app.opener().open_url(url, None::<&str>)?)
        })
        .map_err(|e| e.to_string())?;
        let refresh = tokens.refresh_token.clone().ok_or("Sign-in wasn't kept")?;
        let email = if provider == "gmail" {
            let mailbox = GmailMailbox { access_token: tokens.access_token, quick: false };
            mailbox.email().map_err(|e| e.to_string())?
        } else {
            tokens.email().ok_or("Couldn't read your address")?
        };
        credentials::save(&provider, &email, &refresh)?;
        Ok(email)
    })
    .await
    .map_err(|e| e.to_string())?
}

#[derive(Default)]
struct PendingSignIn(Mutex<Option<oauth::Pending>>);

#[derive(serde::Serialize)]
struct IosSignIn {
    url: String,
    scheme: String,
}

/// iPhone, step one: what to show in Apple's sign-in sheet
#[tauri::command]
fn ios_sign_in_start(pending: State<'_, PendingSignIn>) -> Result<IosSignIn, String> {
    let client = oauth_client("gmail")?;
    let scheme = client.ios_scheme();
    let started = oauth::begin(client, format!("{scheme}:/oauth2redirect"))
        .map_err(|e| e.to_string())?;
    let url = started.url.clone();
    *pending.0.lock().unwrap() = Some(started);
    Ok(IosSignIn { url, scheme })
}

/// iPhone, step two: trade the redirect for tokens
#[tauri::command]
async fn ios_sign_in_finish(
    callback_url: String,
    pending: State<'_, PendingSignIn>,
) -> Result<String, String> {
    let started = pending.0.lock().unwrap().take().ok_or("Start sign-in again")?;
    spawn_blocking(move || {
        let tokens = oauth::finish(oauth_client("gmail")?, &started, &callback_url)
            .map_err(|e| e.to_string())?;
        let refresh = tokens.refresh_token.ok_or("Sign-in wasn't kept")?;
        let mailbox = GmailMailbox { access_token: tokens.access_token, quick: false };
        let email = mailbox.email().map_err(|e| e.to_string())?;
        credentials::save("gmail", &email, &refresh)?;
        Ok(email)
    })
    .await
    .map_err(|e| e.to_string())?
}

/// For accounts that aren't in the provider list
#[tauri::command]
async fn saved_email(provider: String) -> Result<Option<String>, String> {
    spawn_blocking(move || Ok(credentials::load(&provider)?.map(|(email, _)| email)))
        .await
        .map_err(|e| e.to_string())?
}

/// Opens the sender's unsubscribe page in the browser
#[tauri::command]
fn open_page(address: String, app: AppHandle, scanned: State<'_, Scanned>) -> Result<(), String> {
    let url = scanned
        .0
        .lock()
        .unwrap()
        .senders
        .iter()
        .find(|s| s.address == address)
        .and_then(|s| s.page_url().map(str::to_owned))
        .ok_or("No page for that sender")?;
    if !url.starts_with("https://") {
        return Err("That page isn't secure, so it wasn't opened".into());
    }
    app.opener().open_url(url, None::<&str>).map_err(|e| e.to_string())
}

/// The last scan and the account it came from
#[derive(Default)]
struct Scanned(Mutex<Account>);

#[derive(Default)]
struct Account {
    provider: String,
    email: String,
    senders: Vec<scan::Sender>,
}

#[derive(serde::Serialize)]
struct Row {
    address: String,
    from: String,
    status: &'static str,
    count: u32,
    last: i64,
    one_click: bool,
    subjects: Vec<scan::Subject>,
}

/// Each account has its own history file
fn load_history(app: &AppHandle, provider: &str, email: &str) -> Result<History, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    let safe: String = email
        .to_ascii_lowercase()
        .chars()
        .map(|c| if c.is_ascii_alphanumeric() || "@.-_".contains(c) { c } else { '_' })
        .collect();
    let path = dir.join(format!("history-{provider}-{safe}.json"));
    // history from before accounts were split belongs to the Yahoo login
    let old = dir.join("history.json");
    if provider == "yahoo" && !path.exists() && old.exists() {
        std::fs::rename(old, &path).map_err(|e| e.to_string())?;
    }
    History::load(path).map_err(|e| e.to_string())
}

fn find_provider(id: &str) -> Result<&'static ImapProvider, String> {
    provider::find(id).ok_or_else(|| "Unknown provider".to_string())
}

#[derive(serde::Serialize)]
struct ProviderRow {
    #[serde(flatten)]
    provider: &'static ImapProvider,
    /// The saved address only; the password never goes back to the web view
    saved: Option<String>,
}

#[tauri::command]
async fn providers() -> Result<Vec<ProviderRow>, String> {
    spawn_blocking(|| {
        provider::IMAP_PROVIDERS
            .iter()
            .map(|provider| {
                let saved = credentials::load(provider.id)?.map(|(email, _)| email);
                Ok(ProviderRow { provider, saved })
            })
            .collect()
    })
    .await
    .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn forget_login(provider: String) -> Result<(), String> {
    spawn_blocking(move || {
        if provider == "gmail" {
            if let Some((_, refresh)) = credentials::load("gmail")? {
                oauth::revoke(&refresh);
            }
        }
        credentials::forget(&provider)
    })
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn scan(
    provider: String,
    email: String,
    password: String,
    limit: u32,
    quick: bool,
    server: String,
    dkim_server: String,
    app: AppHandle,
    scanned: State<'_, Scanned>,
) -> Result<Vec<Row>, String> {
    let progress = app.clone();
    let id = provider.clone();
    let account = email.clone();
    let senders = spawn_blocking(move || {
        if id == "other" && !server.trim().is_empty() {
            credentials::save("other-server", server.trim(), dkim_server.trim())?;
        }
        // an empty password means "use the saved one"
        let typed = !password.is_empty();
        let secret = if typed {
            password
        } else {
            match credentials::load(&id)? {
                Some((saved, secret)) if saved == email => secret,
                _ => return Err("Sign in again".to_string()),
            }
        };
        let mut mailbox = open_mailbox(&id, email.clone(), secret.clone(), quick)?;
        let senders = mailbox
            .scan(limit, &mut |done, total| {
                // a missed progress update is harmless
                let _ = progress.emit("scan-progress", (done, total));
            })
            .map_err(|e| e.to_string())?;
        // only save a login that worked
        if typed {
            credentials::save(&id, &email, &secret)
                .map_err(|e| format!("Couldn't save to keychain: {e}"))?;
        }
        Ok(senders)
    })
    .await
    .map_err(|e| e.to_string())??;

    let history = load_history(&app, &provider, &account)?;
    let rows = senders
        .iter()
        .filter(|s| {
            s.one_click_url().is_some() || (provider == "other" && s.page_url().is_some())
        })
        .map(|s| Row {
            address: s.address.clone(),
            from: s.from.clone(),
            status: history.status(s).as_str(),
            count: s.count,
            last: s.last_listed.unwrap_or(0),
            one_click: s.one_click_url().is_some(),
            subjects: s.subjects.clone(),
        })
        .collect();
    *scanned.0.lock().unwrap() = Account {
        provider,
        email: account,
        senders,
    };
    Ok(rows)
}

#[tauri::command]
async fn unsubscribe(
    address: String,
    app: AppHandle,
    scanned: State<'_, Scanned>,
) -> Result<u16, String> {
    let (provider, email, url) = {
        let account = scanned.0.lock().unwrap();
        let url = account
            .senders
            .iter()
            .find(|s| s.address == address)
            .and_then(|s| s.one_click_url().map(str::to_owned))
            .ok_or("No one-click link for that sender")?;
        (account.provider.clone(), account.email.clone(), url)
    };

    let code = spawn_blocking(move || send::one_click(&url).map_err(|e| send::describe(&e).to_string()))
        .await
        .map_err(|e| e.to_string())??;

    if (200..300).contains(&code) {
        // the lock keeps two quick taps from overwriting each other's entry
        let _guard = scanned.0.lock().unwrap();
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_secs() as i64;
        load_history(&app, &provider, &email)?
            .record(&address, now)
            .map_err(|e| format!("Sent, but not saved: {e}"))?;
    }
    Ok(code)
}

#[tauri::command]
async fn report_spam(address: String, scanned: State<'_, Scanned>) -> Result<usize, String> {
    move_mail(address, Folder::Spam, &scanned).await
}

#[tauri::command]
async fn delete_mail(address: String, scanned: State<'_, Scanned>) -> Result<usize, String> {
    move_mail(address, Folder::Trash, &scanned).await
}

async fn move_mail(address: String, to: Folder, scanned: &Scanned) -> Result<usize, String> {
    // only addresses from the last scan can be acted on
    let (provider, email) = {
        let account = scanned.0.lock().unwrap();
        if !account.senders.iter().any(|s| s.address == address) {
            return Err("Scan again first".into());
        }
        (account.provider.clone(), account.email.clone())
    };
    spawn_blocking(move || {
        let secret = match credentials::load(&provider)? {
            Some((saved, secret)) if saved == email => secret,
            _ => return Err("Sign in again".to_string()),
        };
        let mut mailbox = open_mailbox(&provider, email, secret, false)?;
        mailbox.move_all(&address, to).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(Scanned::default())
        .manage(PendingSignIn::default())
        .plugin(tauri_plugin_web_auth::init())
        .invoke_handler(tauri::generate_handler![providers, saved_email, oauth_sign_in, ios_sign_in_start, ios_sign_in_finish, open_page, forget_login, scan, unsubscribe, report_spam, delete_mail])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
