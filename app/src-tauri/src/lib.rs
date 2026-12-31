mod credentials;

use email_tidy_core::{
    history::History,
    mailbox::{ImapMailbox, Mailbox},
    provider::{self, ImapProvider},
    scan, send,
};
use std::{
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{async_runtime::spawn_blocking, AppHandle, Emitter, Manager, State};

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
    spawn_blocking(move || credentials::forget(&provider))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn scan(
    provider: String,
    email: String,
    password: String,
    limit: u32,
    app: AppHandle,
    scanned: State<'_, Scanned>,
) -> Result<Vec<Row>, String> {
    let progress = app.clone();
    let provider = find_provider(&provider)?;
    let account = email.clone();
    let senders = spawn_blocking(move || {
        // an empty password means "use the saved one"
        let typed = !password.is_empty();
        let password = if typed {
            password
        } else {
            match credentials::load(provider.id)? {
                Some((saved, password)) if saved == email => password,
                _ => return Err("Enter your app password".to_string()),
            }
        };
        let mut mailbox = ImapMailbox { provider, email, password };
        let senders = mailbox
            .scan(limit, &mut |done, total| {
                // a missed progress update is harmless
                let _ = progress.emit("scan-progress", (done, total));
            })
            .map_err(|e| e.to_string())?;
        // only save a login that worked
        if typed {
            credentials::save(provider.id, &mailbox.email, &mailbox.password)
                .map_err(|e| format!("Couldn't save to keychain: {e}"))?;
        }
        Ok(senders)
    })
    .await
    .map_err(|e| e.to_string())??;

    let history = load_history(&app, provider.id, &account)?;
    let rows = senders
        .iter()
        .filter(|s| s.one_click_url().is_some())
        .map(|s| Row {
            address: s.address.clone(),
            from: s.from.clone(),
            status: history.status(s).as_str(),
            count: s.count,
            last: s.last_listed.unwrap_or(0),
        })
        .collect();
    *scanned.0.lock().unwrap() = Account {
        provider: provider.id.to_string(),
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
    // only addresses from the last scan can be acted on
    let (provider, email) = {
        let account = scanned.0.lock().unwrap();
        if !account.senders.iter().any(|s| s.address == address) {
            return Err("Scan again first".into());
        }
        (find_provider(&account.provider)?, account.email.clone())
    };
    spawn_blocking(move || {
        let password = match credentials::load(provider.id)? {
            Some((saved, password)) if saved == email => password,
            _ => return Err("Sign in again".to_string()),
        };
        let mut mailbox = ImapMailbox { provider, email, password };
        mailbox.move_to_spam(&address).map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(Scanned::default())
        .invoke_handler(tauri::generate_handler![providers, forget_login, scan, unsubscribe, report_spam])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
