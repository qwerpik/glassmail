use std::{
    fs,
    io::{self, Read, Write},
    path::{Path, PathBuf},
    sync::{
        OnceLock,
        atomic::{AtomicU64, Ordering},
    },
    time::{SystemTime, UNIX_EPOCH},
};

use base64::{Engine as _, engine::general_purpose::STANDARD};
use lettre::transport::smtp::client::Certificate;
use serde::Deserialize;
use tauri::{
    AppHandle, Wry,
    plugin::{Builder, PluginHandle, TauriPlugin},
};
use tauri_plugin_dialog::DialogExt;
use tauri_plugin_fs::{FilePath, FsExt, OpenOptions};

use crate::{FileInfo, SavedAttachment, config, safe_name, send::MAX_ATTACHMENTS};

static PLATFORM: OnceLock<PluginHandle<Wry>> = OnceLock::new();
static PICKS: AtomicU64 = AtomicU64::new(0);

pub fn plugin() -> TauriPlugin<Wry> {
    Builder::new("glassmail-android")
        .setup(|_, api| {
            let handle = api.register_android_plugin("io.github.qwerpik.glassmail", "PlatformPlugin")?;
            let _ = PLATFORM.set(handle);
            Ok(())
        })
        .build()
}

fn platform() -> &'static PluginHandle<Wry> {
    PLATFORM.get().expect("Android platform plugin initialized")
}

pub fn store(address: &str, password: &str) -> Result<(), String> {
    platform()
        .run_mobile_plugin(
            "storePassword",
            serde_json::json!({"address": address, "password": password}),
        )
        .map_err(|e| e.to_string())
}

pub fn password(address: &str) -> Result<String, String> {
    #[derive(Deserialize)]
    struct Password {
        password: String,
    }

    platform()
        .run_mobile_plugin::<Password>("readPassword", serde_json::json!({"address": address}))
        .map(|response| response.password)
        .map_err(|e| e.to_string())
}

pub fn trust_roots() -> Vec<Certificate> {
    #[derive(Deserialize)]
    struct TrustRoots {
        roots: Vec<String>,
    }

    platform()
        .run_mobile_plugin::<TrustRoots>("trustRoots", ())
        .map(|response| {
            response
                .roots
                .into_iter()
                .filter_map(|root| Certificate::from_der(STANDARD.decode(root).ok()?).ok())
                .collect()
        })
        .unwrap_or_default()
}

pub fn open_attachment(path: &Path) -> Result<(), String> {
    platform()
        .run_mobile_plugin("openAttachment", serde_json::json!({"path": path}))
        .map_err(|e| e.to_string())
}

fn document_name(path: &FilePath) -> Option<String> {
    #[derive(Deserialize)]
    struct Document {
        name: Option<String>,
    }

    match path {
        FilePath::Path(path) => path
            .file_name()
            .map(|name| name.to_string_lossy().into_owned()),
        FilePath::Url(uri) => platform()
            .run_mobile_plugin::<Document>("documentName", serde_json::json!({"uri": uri.as_str()}))
            .ok()
            .and_then(|document| document.name),
    }
}

pub fn save_attachment(
    app: &AppHandle,
    name: &str,
    bytes: &[u8],
) -> Result<Option<SavedAttachment>, String> {
    save_document(app, name, bytes, "Save attachment", "Attachment")
}

pub fn save_document(
    app: &AppHandle,
    name: &str,
    bytes: &[u8],
    title: &str,
    file_type: &str,
) -> Result<Option<SavedAttachment>, String> {
    let mime = mime_guess::from_path(name)
        .first_or_octet_stream()
        .to_string();
    let Some(path) = app
        .dialog()
        .file()
        .set_title(title)
        .set_file_name(name)
        .add_filter(file_type, &[mime.as_str()])
        .blocking_save_file()
    else {
        return Ok(None);
    };
    let mut options = OpenOptions::new();
    options.write(true).truncate(true);
    let mut file = app
        .fs()
        .open(path.clone(), options)
        .map_err(|e| format!("Couldn't open the destination: {e}"))?;
    file.write_all(bytes)
        .map_err(|e| format!("Couldn't save {name}: {e}"))?;
    Ok(Some(SavedAttachment {
        name: document_name(&path).unwrap_or_else(|| name.into()),
        download_path: None,
    }))
}

/// Copy picked documents into the private store so drafts can reuse them after
/// Android revokes the picker grants. Each file keeps its original basename.
pub fn stage_attachments(app: &AppHandle, picked: Vec<FilePath>) -> Result<Vec<FileInfo>, String> {
    if picked.is_empty() {
        return Ok(Vec::new());
    }
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_nanos();
    let n = PICKS.fetch_add(1, Ordering::Relaxed);
    let batch = config::data_dir()
        .join("compose")
        .join(format!("{stamp}-{n}"));
    let result = copy_documents(app, picked, &batch);
    if result.is_err() {
        let _ = fs::remove_dir_all(&batch);
    }
    result
}

fn copy_documents(
    app: &AppHandle,
    picked: Vec<FilePath>,
    batch: &Path,
) -> Result<Vec<FileInfo>, String> {
    let mut options = OpenOptions::new();
    options.read(true);
    let mut left = MAX_ATTACHMENTS;
    let mut files = Vec::new();
    for (index, document) in picked.into_iter().enumerate() {
        let name = safe_name(&document_name(&document).unwrap_or_else(|| "attachment".into()));
        let mut source = app
            .fs()
            .open(document, options.clone())
            .map_err(|e| format!("Couldn't read {name}: {e}"))?
            .take(left + 1);
        let dir = batch.join(index.to_string());
        let path: PathBuf = dir.join(&name);
        fs::create_dir_all(dir).map_err(|e| e.to_string())?;
        let mut target = fs::File::create(&path).map_err(|e| e.to_string())?;
        let size =
            io::copy(&mut source, &mut target).map_err(|e| format!("Couldn't copy {name}: {e}"))?;
        left = left
            .checked_sub(size)
            .ok_or("Selected attachments exceed 18 MB")?;
        files.push(FileInfo {
            name,
            size,
            path: path.to_string_lossy().into_owned(),
        });
    }
    Ok(files)
}
