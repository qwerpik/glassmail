//! Calls into the Tauri backend (`src-tauri/src/lib.rs`) and the data it returns.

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
    pub text: Option<String>,
    pub attachments: Vec<Attachment>,
}

#[derive(Clone, PartialEq, Deserialize)]
pub struct Attachment {
    pub name: String,
    pub size: usize,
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

pub async fn close_window() {
    let _: Result<(), String> = call("close_window", NoArgs {}).await;
}
