//! Calls into the Tauri backend (`src-tauri/src/lib.rs`) and the data it returns.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use wasm_bindgen::{JsCast, prelude::*};

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], catch)]
    async fn invoke(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;

    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], js_name = Channel)]
    type TauriChannel;

    #[wasm_bindgen(constructor, js_namespace = ["window", "__TAURI__", "core"], js_class = "Channel")]
    fn new(callback: &js_sys::Function) -> TauriChannel;

    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "event"], js_name = listen)]
    async fn tauri_listen(event: &str, handler: &js_sys::Function) -> JsValue;
}

/// One account's folders (account empty: a Maildir without an account).
#[derive(Clone, PartialEq, Deserialize)]
pub struct Mailbox {
    pub account: String,
    pub folders: Vec<Folder>,
    pub error: Option<String>,
}

#[derive(Clone, PartialEq, Deserialize)]
pub struct Folder {
    pub name: String,
    pub total: usize,
    pub unread: usize,
}

#[derive(Clone, PartialEq, Deserialize)]
pub struct Summary {
    /// The account it belongs to, so the unified Inbox acts in the right one.
    #[serde(default)]
    pub account: String,
    pub id: String,
    pub folder: String,
    pub from: String,
    pub subject: Option<String>,
    pub snippet: String,
    pub date: String,
    pub timestamp: i64,
    pub unread: bool,
    pub flagged: bool,
    pub attachment: bool,
    /// Messages with the same thread are one conversation.
    pub thread: String,
}

#[derive(Clone, PartialEq, Deserialize)]
pub struct Full {
    pub id: String,
    pub subject: Option<String>,
    pub from_name: String,
    pub from_addr: String,
    pub to: String,
    pub cc: String,
    pub date: String,
    pub html: Option<String>,
    /// The HTML asks for pictures from the internet (blocked until allowed).
    pub remote_images: bool,
    pub text: Option<String>,
    pub attachments: Vec<Attachment>,
    #[serde(default)]
    pub seal: Seal,
}

/// What reading found out about encryption and signatures (OpenPGP).
#[derive(Clone, PartialEq, Default, Deserialize)]
pub struct Seal {
    pub encrypted: bool,
    /// `valid`, `invalid`, `unknown`, or empty when not signed.
    pub signature: String,
    /// Encrypted to a key that isn't here.
    pub locked: bool,
}

/// An OpenPGP key as Settings shows it.
#[derive(Clone, PartialEq, Deserialize)]
pub struct KeyInfo {
    pub address: String,
    pub fingerprint: String,
    /// `own`, `autocrypt` or `file`.
    pub source: String,
}

#[derive(Clone, PartialEq, Deserialize)]
pub struct Attachment {
    pub index: usize,
    pub name: String,
    pub size: usize,
}

/// The desktop's look (see `src-tauri/src/desktop.rs`): Material colour roles
/// seeded by the theme's accent, for both modes, and the theme's own mode.
#[derive(Clone, PartialEq, Deserialize)]
pub struct Desktop {
    /// "dark" or "light" when the theme says.
    pub mode: Option<String>,
    /// Whether the colours come from the desktop theme.
    /// Role (`on_primary_container`) to CSS colour.
    pub light: HashMap<String, String>,
    pub dark: HashMap<String, String>,
}

#[derive(Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Theme {
    #[default]
    Desktop,
    Light,
    Dark,
}

#[derive(Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    #[default]
    Pop3,
    Imap,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Security {
    Tls,
    Starttls,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Account {
    #[serde(default)]
    pub id: Option<String>,
    #[serde(default)]
    pub protocol: Protocol,
    pub address: String,
    pub name: String,
    pub host: String,
    pub port: u16,
    pub security: Security,
    pub username: String,
    pub keep_days: u32,
    #[serde(default = "sync_by_default")]
    pub sync_to_server: bool,
    pub check_minutes: u32,
    /// Its mail folder in Origami's data; set by the backend for new accounts.
    #[serde(default)]
    pub store: String,
    #[serde(default)]
    pub smtp: Smtp,
    #[serde(default)]
    pub auto_encrypt: Option<bool>,
}

fn sync_by_default() -> bool {
    true
}

/// Sending shares the incoming password and can override its user name.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Smtp {
    pub host: String,
    pub port: u16,
    pub security: Security,
    #[serde(default)]
    pub username: String,
}

impl Default for Smtp {
    fn default() -> Self {
        Smtp { host: String::new(), port: 465, security: Security::Tls, username: String::new() }
    }
}

/// Everything in config.toml (see `src-tauri/src/config.rs`); no passwords.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default)]
    pub accounts: Vec<Account>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub maildir: Option<String>,
    pub look: Look,
    pub reading: Reading,
    pub pictures: Pictures,
    #[serde(default)]
    pub writing: Writing,
    #[serde(default)]
    pub keys: BTreeMap<String, String>,
}

#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Writing {
    #[serde(default)]
    pub signature: String,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Look {
    pub theme: Theme,
    pub dark_mail: bool,
    #[serde(default)]
    pub language: Language,
    #[serde(default)]
    pub advanced: bool,
}

/// The interface's language; `Auto` follows the system.
#[derive(Clone, Copy, PartialEq, Default, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Language {
    #[default]
    Auto,
    En,
    Pl,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Reading {
    pub mark_read: MarkRead,
    #[serde(default = "yes")]
    pub conversations: bool,
    #[serde(default = "yes")]
    pub background_check: bool,
}

fn yes() -> bool {
    true
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum MarkRead {
    Open,
    Delay,
    Never,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Pictures {
    pub policy: PicturePolicy,
    pub trusted: Vec<String>,
}

#[derive(Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum PicturePolicy {
    Ask,
    Always,
    Never,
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

/// A message being written (see `src-tauri/src/send.rs`).
#[derive(Clone, PartialEq, Default, Serialize, Deserialize)]
pub struct Draft {
    pub account: String,
    pub to: String,
    pub cc: String,
    pub bcc: String,
    pub subject: String,
    pub body: String,
    pub in_reply_to: Option<String>,
    pub references: Vec<String>,
    pub attachments: Vec<String>,
    /// Its copy in Drafts.
    pub saved: Option<SavedDraft>,
    pub origin: Option<Origin>,
    /// Send it encrypted (OpenPGP).
    #[serde(default)]
    pub encrypt: bool,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct SavedDraft {
    pub account: Option<String>,
    pub id: String,
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct Origin {
    #[serde(default)]
    pub account: Option<String>,
    pub folder: String,
    pub id: String,
    pub flag: String,
}

#[derive(Deserialize)]
pub struct SendOutcome {
    pub warnings: Vec<String>,
}

#[derive(Clone, PartialEq, Deserialize)]
pub struct FileInfo {
    pub path: String,
    pub name: String,
    pub size: u64,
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
    account: &'a str,
    folder: &'a str,
}

#[derive(Serialize)]
struct MessageArgs<'a> {
    account: &'a str,
    folder: &'a str,
    id: &'a str,
}

#[derive(Serialize)]
struct SearchArgs<'a> {
    account: &'a str,
    folder: &'a str,
    query: &'a str,
}

#[derive(Serialize)]
struct FlagArgs<'a> {
    account: &'a str,
    folder: &'a str,
    id: &'a str,
    add: &'a str,
    remove: &'a str,
}

#[derive(Serialize)]
struct AnswerArgs<'a> {
    account: &'a str,
    folder: &'a str,
    id: &'a str,
    mode: &'a str,
}

#[derive(Serialize)]
struct AccountArgs<'a> {
    account: &'a str,
}

#[derive(Serialize)]
struct DraftIdArgs<'a> {
    account: &'a str,
    id: &'a str,
}

#[derive(Serialize)]
struct DraftArgs<'a> {
    draft: &'a Draft,
}

#[derive(Serialize)]
struct PathsArgs<'a> {
    paths: &'a [String],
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

#[derive(Serialize)]
struct SaveArgs<'a> {
    settings: &'a Settings,
    passwords: &'a HashMap<String, String>,
}

#[derive(Serialize)]
struct AddressArgs<'a> {
    address: &'a str,
}

#[derive(Serialize)]
struct MoveArgs<'a> {
    account: &'a str,
    folder: &'a str,
    ids: &'a [String],
    to: &'a str,
}

#[derive(Serialize)]
struct AttachmentArgs<'a> {
    account: &'a str,
    folder: &'a str,
    id: &'a str,
    index: usize,
}

#[derive(Serialize)]
struct UrlArgs<'a> {
    url: &'a str,
}

#[derive(Serialize)]
struct PathArgs<'a> {
    path: &'a str,
}

async fn call<T: DeserializeOwned>(cmd: &str, args: impl Serialize) -> Result<T, String> {
    let args = serde_wasm_bindgen::to_value(&args).map_err(|e| e.to_string())?;
    let value = invoke(cmd, args)
        .await
        .map_err(|e| e.as_string().unwrap_or_else(|| format!("{cmd} failed")))?;
    serde_wasm_bindgen::from_value(value).map_err(|e| e.to_string())
}

pub async fn list_folders() -> Result<Vec<Mailbox>, String> {
    call("list_folders", NoArgs {}).await
}

pub async fn list_messages(account: String, folder: String) -> Result<Vec<Summary>, String> {
    call("list_messages", FolderArgs { account: &account, folder: &folder }).await
}

/// Full-text search in one folder (see `src-tauri/src/index.rs`), best first.
pub async fn search(account: String, folder: String, query: String) -> Result<Vec<Summary>, String> {
    call("search", SearchArgs { account: &account, folder: &folder, query: &query }).await
}

/// The conversation of a message, oldest first, from all the account's folders.
pub async fn conversation(account: String, folder: String, id: String) -> Result<Vec<Summary>, String> {
    call("conversation", MessageArgs { account: &account, folder: &folder, id: &id }).await
}

pub async fn get_message(account: String, folder: String, id: String) -> Result<Full, String> {
    call("get_message", MessageArgs { account: &account, folder: &folder, id: &id }).await
}

/// `add` / `remove`: Maildir flag letters, `S` (seen) and `F` (flagged).
pub async fn set_flags(account: String, folder: String, id: String, add: &str, remove: &str) -> Result<(), String> {
    call("set_flags", FlagArgs { account: &account, folder: &folder, id: &id, add, remove }).await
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

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SetupProgress {
    Looking,
    Checking,
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SignInProvider {
    Google,
    Microsoft,
    Yahoo,
    Apple,
}

#[derive(Clone, Copy, PartialEq, Deserialize)]
#[serde(tag = "reason", content = "provider", rename_all = "snake_case")]
pub enum SetupFailure {
    Address,
    Password,
    Server,
    Proton,
    SignIn(SignInProvider),
}

pub async fn discover_account(
    address: &str,
    name: &str,
    password: &str,
    progress: impl Fn(SetupProgress) + 'static,
) -> Result<Account, SetupFailure> {
    #[derive(Serialize)]
    struct Args<'a> {
        address: &'a str,
        name: &'a str,
        password: &'a str,
    }
    let callback = Closure::<dyn Fn(JsValue)>::new(move |value| {
        if let Ok(state) = serde_wasm_bindgen::from_value(value) {
            progress(state);
        }
    });
    let channel = TauriChannel::new(callback.as_ref().unchecked_ref());
    let args = serde_wasm_bindgen::to_value(&Args { address, name, password }).map_err(|_| SetupFailure::Server)?;
    js_sys::Reflect::set(&args, &"progress".into(), &channel).map_err(|_| SetupFailure::Server)?;
    setup_call("discover_account", args).await
}

pub async fn check_account_password(account: &Account, password: &str) -> Result<(), SetupFailure> {
    #[derive(Serialize)]
    struct Args<'a> {
        account: &'a Account,
        password: &'a str,
    }
    let args = serde_wasm_bindgen::to_value(&Args { account, password }).map_err(|_| SetupFailure::Server)?;
    setup_call("check_account_password", args).await
}

async fn setup_call<T: DeserializeOwned>(command: &str, args: JsValue) -> Result<T, SetupFailure> {
    let reply = invoke(command, args).await
        .map_err(|e| serde_wasm_bindgen::from_value(e).unwrap_or(SetupFailure::Server))?;
    serde_wasm_bindgen::from_value(reply).map_err(|_| SetupFailure::Server)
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

pub async fn get_settings() -> Result<Settings, String> {
    call("get_settings", NoArgs {}).await
}

pub async fn set_webview_language(polish: bool) {
    #[derive(Serialize)]
    struct LanguageArgs {
        polish: bool,
    }
    let _: Result<(), _> = call("set_webview_language", LanguageArgs { polish }).await;
}

pub async fn set_system_bars(top: String, bottom: String, dark_icons: bool) {
    #[derive(Serialize)]
    #[serde(rename_all = "camelCase")]
    struct SystemBarArgs {
        top: String,
        bottom: String,
        dark_icons: bool,
    }
    let _: Result<(), _> = call("set_system_bars", SystemBarArgs { top, bottom, dark_icons }).await;
}

/// `passwords`: by address, only the ones typed (new accounts need one).
pub async fn save_settings(settings: Settings, passwords: HashMap<String, String>) -> Result<(), String> {
    call("save_settings", SaveArgs { settings: &settings, passwords: &passwords }).await
}

pub async fn trust_sender(address: String) -> Result<(), String> {
    call("trust_sender", AddressArgs { address: &address }).await
}

pub async fn move_messages(account: String, folder: String, ids: Vec<String>, to: String) -> Result<Vec<String>, String> {
    call("move_messages", MoveArgs { account: &account, folder: &folder, ids: &ids, to: &to }).await
}

pub async fn empty_folder(account: String, folder: String) -> Result<usize, String> {
    call("empty_folder", FolderArgs { account: &account, folder: &folder }).await
}

pub async fn open_link(url: String) -> Result<(), String> {
    call("open_link", UrlArgs { url: &url }).await
}

pub async fn open_attachment(account: String, folder: String, id: String, index: usize) -> Result<(), String> {
    call("open_attachment", AttachmentArgs { account: &account, folder: &folder, id: &id, index }).await
}

/// Saves to Downloads; returns where.
#[derive(Deserialize)]
pub struct SavedAttachment {
    pub name: String,
    pub download_path: Option<String>,
}

pub async fn save_attachment(account: String, folder: String, id: String, index: usize) -> Result<Option<SavedAttachment>, String> {
    call("save_attachment", AttachmentArgs { account: &account, folder: &folder, id: &id, index }).await
}

pub async fn new_draft(account: String) -> Result<Draft, String> {
    call("new_draft", AccountArgs { account: &account }).await
}

/// `mode`: `reply`, `all` or `forward`.
pub async fn answer(account: String, folder: String, id: String, mode: &str) -> Result<Draft, String> {
    call("answer", AnswerArgs { account: &account, folder: &folder, id: &id, mode }).await
}

pub async fn resume_draft(account: String, id: String) -> Result<Draft, String> {
    call("resume_draft", DraftIdArgs { account: &account, id: &id }).await
}

/// Keeps the draft in Drafts; returns the id of its new copy.
pub async fn save_draft(draft: Draft) -> Result<SavedDraft, String> {
    call("save_draft", DraftArgs { draft: &draft }).await
}

pub async fn discard_draft(account: String, id: String) -> Result<(), String> {
    call("discard_draft", DraftIdArgs { account: &account, id: &id }).await
}

pub async fn send_draft(draft: Draft) -> Result<SendOutcome, String> {
    call("send_draft", DraftArgs { draft: &draft }).await
}

pub async fn pick_files() -> Result<Vec<FileInfo>, String> {
    call("pick_files", NoArgs {}).await
}

pub async fn openpgp_own(account: &str) -> Result<Option<KeyInfo>, String> {
    call("openpgp_own", AccountArgs { account }).await
}

pub async fn openpgp_generate(account: &str) -> Result<KeyInfo, String> {
    call("openpgp_generate", AccountArgs { account }).await
}

pub async fn openpgp_import_secret(account: &str, path: &str, passphrase: &str) -> Result<KeyInfo, String> {
    #[derive(Serialize)]
    struct Args<'a> {
        account: &'a str,
        path: &'a str,
        passphrase: &'a str,
    }
    call("openpgp_import_secret", Args { account, path, passphrase }).await
}

/// Saves the account's public key to Downloads; returns the path.
pub async fn openpgp_export(account: &str, title: &str) -> Result<Option<String>, String> {
    #[derive(Serialize)]
    struct Args<'a> {
        account: &'a str,
        title: &'a str,
    }
    call("openpgp_export", Args { account, title }).await
}

pub async fn openpgp_remove(account: &str) -> Result<(), String> {
    call("openpgp_remove", AccountArgs { account }).await
}

pub async fn openpgp_people() -> Result<Vec<KeyInfo>, String> {
    call("openpgp_people", NoArgs {}).await
}

pub async fn openpgp_forget(address: &str) -> Result<(), String> {
    #[derive(Serialize)]
    struct Args<'a> {
        address: &'a str,
    }
    call("openpgp_forget", Args { address }).await
}

pub async fn openpgp_import_public(path: &str) -> Result<Vec<String>, String> {
    #[derive(Serialize)]
    struct Args<'a> {
        path: &'a str,
    }
    call("openpgp_import_public", Args { path }).await
}

/// None: the account has no key. Some(addresses without a key; empty = all set).
#[derive(Clone, Deserialize)]
pub struct EncryptionAvailability {
    pub missing: Vec<String>,
    pub automatic: bool,
}

pub async fn openpgp_missing(account: &str, recipients: Vec<String>) -> Result<Option<EncryptionAvailability>, String> {
    #[derive(Serialize)]
    struct Args<'a> {
        account: &'a str,
        recipients: Vec<String>,
    }
    call("openpgp_missing", Args { account, recipients }).await
}

pub async fn file_info(paths: Vec<String>) -> Vec<FileInfo> {
    call("file_info", PathsArgs { paths: &paths }).await.unwrap_or_default()
}

/// Someone to suggest while typing an address.
#[derive(Clone, PartialEq, Deserialize)]
pub struct Contact {
    pub name: String,
    pub address: String,
}

/// Everyone in the mail, people you've written to first.
pub async fn contacts() -> Vec<Contact> {
    call("contacts", NoArgs {}).await.unwrap_or_default()
}

pub async fn reveal(path: String) -> Result<(), String> {
    call("reveal", PathArgs { path: &path }).await
}

/// Calls `f` with every status the background mail check publishes.
pub fn on_mail_status(f: impl Fn(MailStatus) + 'static) {
    listen("mail-status", f);
}

/// Calls `f` when files in the mail folder change (new mail, another app, by hand).
pub fn on_mail_changed(f: impl Fn() + 'static) {
    listen("mail-changed", move |_: ()| f());
}

#[derive(Deserialize)]
struct Dropped {
    paths: Vec<String>,
}

/// Calls `f` with the paths of files dropped on the window.
pub fn on_files_dropped(f: impl Fn(Vec<String>) + 'static) {
    listen("tauri://drag-drop", move |d: Dropped| f(d.paths));
}

fn listen<T: DeserializeOwned>(event: &'static str, f: impl Fn(T) + 'static) {
    let handler = Closure::<dyn Fn(JsValue)>::new(move |e: JsValue| {
        let payload = js_sys::Reflect::get(&e, &"payload".into()).unwrap_or(JsValue::NULL);
        if let Ok(value) = serde_wasm_bindgen::from_value(payload) {
            f(value);
        }
    });
    let function = handler.as_ref().unchecked_ref::<js_sys::Function>().clone();
    // Lives as long as the window: the listener is never removed.
    handler.forget();
    wasm_bindgen_futures::spawn_local(async move {
        tauri_listen(event, &function).await;
    });
}
