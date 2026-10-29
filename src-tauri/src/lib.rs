mod maildir;

#[tauri::command]
async fn list_folders() -> Result<Vec<maildir::Folder>, String> {
    blocking(maildir::folders).await
}

#[tauri::command]
async fn list_messages(folder: String) -> Result<Vec<maildir::Summary>, String> {
    blocking(move || maildir::list(&folder)).await
}

#[tauri::command]
async fn get_message(folder: String, id: String) -> Result<maildir::Full, String> {
    blocking(move || maildir::get(&folder, &id)).await
}

#[tauri::command]
fn close_window(window: tauri::Window) -> Result<(), String> {
    window.close().map_err(|e| e.to_string())
}

/// Parsing a whole folder is file IO + MIME work: keep it off the async runtime.
async fn blocking<T: Send + 'static>(f: impl FnOnce() -> Result<T, String> + Send + 'static) -> Result<T, String> {
    tauri::async_runtime::spawn_blocking(f).await.map_err(|e| e.to_string())?
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .invoke_handler(tauri::generate_handler![list_folders, list_messages, get_message, close_window])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
