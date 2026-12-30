mod credentials;

use email_tidy_core::{history::History, scan, send};
use std::{
    sync::Mutex,
    time::{SystemTime, UNIX_EPOCH},
};
use tauri::{async_runtime::spawn_blocking, AppHandle, Emitter, Manager, State};

#[derive(Default)]
struct Scanned(Mutex<Vec<scan::Sender>>);

#[derive(serde::Serialize)]
struct Row {
    address: String,
    from: String,
    status: &'static str,
    count: u32,
    last: i64,
}

fn load_history(app: &AppHandle) -> Result<History, String> {
    let dir = app.path().app_data_dir().map_err(|e| e.to_string())?;
    History::load(dir.join("history.json")).map_err(|e| e.to_string())
}

/// The saved address only; the password never goes back to the web view
#[tauri::command]
async fn saved_email() -> Result<Option<String>, String> {
    spawn_blocking(|| Ok(credentials::load()?.map(|(email, _)| email)))
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn forget_login() -> Result<(), String> {
    spawn_blocking(credentials::forget)
        .await
        .map_err(|e| e.to_string())?
}

#[tauri::command]
async fn scan(
    email: String,
    password: String,
    limit: u32,
    app: AppHandle,
    scanned: State<'_, Scanned>,
) -> Result<Vec<Row>, String> {
    let progress = app.clone();
    let senders = spawn_blocking(move || {
        // an empty password means "use the saved one"
        let typed = !password.is_empty();
        let password = if typed {
            password
        } else {
            match credentials::load()? {
                Some((saved, password)) if saved == email => password,
                _ => return Err("Enter your app password".to_string()),
            }
        };
        let senders = scan::scan_imap("imap.mail.yahoo.com", &email, &password, "INBOX", limit, |done, total| {
            // a missed progress update is harmless
            let _ = progress.emit("scan-progress", (done, total));
        })
            .map_err(|e| e.to_string())?;
        // only save a login that worked
        if typed {
            credentials::save(&email, &password)
                .map_err(|e| format!("Couldn't save to keychain: {e}"))?;
        }
        Ok(senders)
    })
    .await
    .map_err(|e| e.to_string())??;

    let history = load_history(&app)?;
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
    *scanned.0.lock().unwrap() = senders;
    Ok(rows)
}

#[tauri::command]
async fn unsubscribe(
    address: String,
    app: AppHandle,
    scanned: State<'_, Scanned>,
) -> Result<u16, String> {
    let url = scanned
        .0
        .lock()
        .unwrap()
        .iter()
        .find(|s| s.address == address)
        .and_then(|s| s.one_click_url().map(str::to_owned))
        .ok_or("No one-click link for that sender")?;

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
        load_history(&app)?
            .record(&address, now)
            .map_err(|e| format!("Sent, but not saved: {e}"))?;
    }
    Ok(code)
}

#[tauri::command]
async fn report_spam(address: String, scanned: State<'_, Scanned>) -> Result<usize, String> {
    // only addresses from the last scan can be acted on
    if !scanned.0.lock().unwrap().iter().any(|s| s.address == address) {
        return Err("Scan again first".into());
    }
    spawn_blocking(move || {
        let (email, password) = credentials::load()?.ok_or("Sign in again")?;
        scan::move_to_spam("imap.mail.yahoo.com", &email, &password, &address)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(Scanned::default())
        .invoke_handler(tauri::generate_handler![saved_email, forget_login, scan, unsubscribe, report_spam])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
