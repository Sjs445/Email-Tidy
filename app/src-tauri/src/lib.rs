use email_tidy_core::{scan, send};
use std::sync::Mutex;
use tauri::{async_runtime::spawn_blocking, State};

#[derive(Default)]
struct Scanned(Mutex<Vec<scan::Sender>>);

#[derive(serde::Serialize)]
struct Row {
    address: String,
    from: String,
}

#[tauri::command]
async fn scan(
    email: String,
    password: String,
    scanned: State<'_, Scanned>,
) -> Result<Vec<Row>, String> {
    let senders = spawn_blocking(move || {
        scan::scan_imap("imap.mail.yahoo.com", &email, &password, "INBOX", 500)
            .map_err(|e| e.to_string())
    })
    .await
    .map_err(|e| e.to_string())??;

    let rows = senders
        .iter()
        .filter(|s| s.one_click_url().is_some())
        .map(|s| Row { address: s.address.clone(), from: s.from.clone() })
        .collect();
    *scanned.0.lock().unwrap() = senders;
    Ok(rows)
}

#[tauri::command]
async fn unsubscribe(address: String, scanned: State<'_, Scanned>) -> Result<u16, String> {
    let url = scanned
        .0
        .lock()
        .unwrap()
        .iter()
        .find(|s| s.address == address)
        .and_then(|s| s.one_click_url().map(str::to_owned))
        .ok_or("No one-click link for that sender")?;

    spawn_blocking(move || send::one_click(&url).map_err(|e| e.to_string()))
        .await
        .map_err(|e| e.to_string())?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .manage(Scanned::default())
        .invoke_handler(tauri::generate_handler![scan, unsubscribe])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
