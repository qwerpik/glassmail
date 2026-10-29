//! Calls into the Tauri backend (`src-tauri/src/lib.rs`) and the data it returns.

use std::collections::HashMap;

use serde::{Deserialize, Serialize, de::DeserializeOwned};
use wasm_bindgen::prelude::*;

#[wasm_bindgen]
extern "C" {
    #[wasm_bindgen(js_namespace = ["window", "__TAURI__", "core"], catch)]
    async fn invoke(cmd: &str, args: JsValue) -> Result<JsValue, JsValue>;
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
