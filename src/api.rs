//! Calls into the Tauri backend (`src-tauri/src/lib.rs`) and the data it returns.

use std::collections::HashMap;

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use wasm_bindgen::{JsCast, prelude::*};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], catch)]
    async fn invoke(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "event"], js_name = listen)]
    async fn tauri_listen(event: &str, handler: &js_sys::Function) -> JsValue;
}

#[derive(Clone, PartialEq, Deserialize)]
pub struct Folder {
    pub name: String,
    pub total: usize,
    pub unread: usize,
}

#[derive(Clone, PartialEq, Deserialize)]
pub struct Summary {
    pub id: String,
    pub from: String,
    pub subject: Option<String>,
    pub snippet: String,
    pub date: String,
    pub unread: bool,
    pub flagged: bool,
}

#[derive(Clone, PartialEq, Deserialize)]
pub struct Full {
    pub id: String,
    pub subject: Option<String>,
    pub from_name: String,
    pub from_addr: String,
    pub to: String,
    pub date: String,
    pub html: Option<String>,
    /// The HTML asks for pictures from the internet (blocked until allowed).
    pub remote_images: bool,
    pub text: Option<String>,
    pub attachments: Vec<Attachment>,
}

#[derive(Clone, PartialEq, Deserialize)]
pub struct Attachment {
    pub name: String,
    pub size: usize,
}

/// The desktop's look (see `src-tauri/src/desktop.rs`); every part optional.
#[derive(Clone, PartialEq, Deserialize)]
pub struct Desktop {
    pub rounding: Option<u32>,
    pub gap: Option<u32>,
    pub font: Option<String>,
    /// Token name (`ink_muted`) to CSS colour, plus `mode`: "dark" or "light".
    pub palette: Option<HashMap<String, String>>,
    pub wallpaper: Option<String>,
}

#[derive(Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Desktop,
    Light,
    Dark,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Security {
    Tls,
    Starttls,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Account {
    pub address: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub security: Security,
    pub username: String,
    pub keep_days: u32,
    pub check_minutes: u32,
}

#[derive(Clone, PartialEq, Deserialize)]
pub struct SetupState {
    pub configured: bool,
    pub error: Option<String>,
    pub detected: Detected,
    pub theme: Theme,
}

#[derive(Clone, PartialEq, Deserialize)]
pub struct Detected {
    pub accounts: Vec<FoundAccount>,
    pub stores: Vec<FoundStore>,
}

#[derive(Clone, PartialEq, Deserialize)]
pub struct FoundAccount {
    pub app: String,
    pub source: String,
    pub account: Account,
    pub has_password: bool,
    pub enabled: bool,
}

#[derive(Clone, PartialEq, Deserialize)]
pub struct FoundStore {
    pub id: String,
    pub app: String,
    pub label: String,
    pub messages: usize,
}

#[derive(Clone, PartialEq, Deserialize)]
pub struct Imported {
    pub added: usize,
    pub skipped: usize,
}

#[derive(Clone, PartialEq, Deserialize)]
#[serde(tag = "state", rename_all = "lowercase")]
pub enum MailStatus {
    Checking,
    Done { at: String, new: usize },
    Error { message: String },
}

#[derive(Serialize)]
pub struct SetupRequest {
    pub account: Option<Account>,
    pub password: Option<String>,
    pub evolution: Option<String>,
    pub maildir: Option<String>,
    pub import: Vec<String>,
    pub stop_evolution: bool,
    pub theme: Theme,
}

#[derive(Serialize)]
struct NoArgs {}

#[derive(Serialize)]
struct FolderArgs<'a> {
    folder: &'a str,
}

#[derive(Serialize)]
struct MessageArgs<'a> {
    folder: &'a str,
    id: &'a str,
}

#[derive(Serialize)]
struct FlagArgs<'a> {
    folder: &'a str,
    id: &'a str,
    add: &'a str,
    remove: &'a str,
}

#[derive(Serialize)]
struct TestArgs<'a> {
    account: &'a Account,
    password: Option<&'a str>,
    evolution: Option<&'a str>,
}

#[derive(Serialize)]
struct FinishArgs<'a> {
    request: &'a SetupRequest,
}

async fn call<T: DeserializeOwned>(cmd: &str, args: impl Serialize) -> Result<T, String> {
    let args = serde_wasm_bindgen::to_value(&args).map_err(|e| e.to_string())?;
    let value = invoke(cmd, args)
        .await
        .map_err(|e| e.as_string().unwrap_or_else(|| format!("{cmd} failed")))?;
    serde_wasm_bindgen::from_value(value).map_err(|e| e.to_string())
}

pub async fn list_folders() -> Result<Vec<Folder>, String> {
    call("list_folders", NoArgs {}).await
}

pub async fn list_messages(folder: String) -> Result<Vec<Summary>, String> {
    call("list_messages", FolderArgs { folder: &folder }).await
}

pub async fn get_message(folder: String, id: String) -> Result<Full, String> {
    call("get_message", MessageArgs { folder: &folder, id: &id }).await
}

/// `add` / `remove`: Maildir flag letters, `S` (seen) and `F` (flagged).
pub async fn set_flags(folder: String, id: String, add: &str, remove: &str) -> Result<(), String> {
    call("set_flags", FlagArgs { folder: &folder, id: &id, add, remove }).await
}

pub async fn desktop() -> Result<Desktop, String> {
    call("desktop", NoArgs {}).await
}

pub async fn setup_state() -> Result<SetupState, String> {
    call("setup_state", NoArgs {}).await
}

/// Logs in once without fetching. `evolution`: use the password Evolution saved.
pub async fn test_account(account: Account, password: Option<String>, evolution: Option<String>) -> Result<String, String> {
    call("test_account", TestArgs { account: &account, password: password.as_deref(), evolution: evolution.as_deref() }).await
}

pub async fn finish_setup(request: SetupRequest) -> Result<Imported, String> {
    call("finish_setup", FinishArgs { request: &request }).await
}

pub async fn check_mail() {
    let _: Result<(), String> = call("check_mail", NoArgs {}).await;
}

pub async fn mail_status() -> Option<MailStatus> {
    call("mail_status", NoArgs {}).await.ok().flatten()
}

/// Calls `f` with every status the background mail check publishes.
pub fn on_mail_status(f: impl Fn(MailStatus) + 'static) {
    let handler = Closure::<dyn Fn(JsValue)>::new(move |event: JsValue| {
        let payload = js_sys::Reflect::get(&event, &"payload".into()).unwrap_or(JsValue::NULL);
        if let Ok(status) = serde_wasm_bindgen::from_value(payload) {
            f(status);
        }
    });
    let function = handler.as_ref().unchecked_ref::<js_sys::Function>().clone();
    // Lives as long as the window: the listener is never removed.
    handler.forget();
    wasm_bindgen_futures::spawn_local(async move {
        tauri_listen("mail-status", &function).await;
    });
}
