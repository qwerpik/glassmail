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

use jni::{
    EnvUnowned, JavaVM, jni_sig, jni_str,
    objects::{Global, JClass, JObject, JObjectArray, JString, JValue},
    sys::jboolean,
};

use crate::{FileInfo, SavedAttachment, config, fetch, safe_name, secrets, send::MAX_ATTACHMENTS};

static PLATFORM: OnceLock<PluginHandle<Wry>> = OnceLock::new();
static WORKER_CONTEXT: OnceLock<WorkerContext> = OnceLock::new();
static PICKS: AtomicU64 = AtomicU64::new(0);

struct WorkerContext {
    vm: JavaVM,
    app_context: Global<JObject<'static>>,
    credential_store: Global<JClass<'static>>,
}

pub fn plugin() -> TauriPlugin<Wry> {
    Builder::new("origami-android")
        .setup(|_, api| {
            let handle = api.register_android_plugin("io.github.qwerpik.origami", "PlatformPlugin")?;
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
    if let Some(platform) = PLATFORM.get() {
        #[derive(Deserialize)]
        struct Password {
            password: String,
        }

        return platform
            .run_mobile_plugin::<Password>("readPassword", serde_json::json!({"address": address}))
            .map(|response| response.password)
            .map_err(|e| e.to_string());
    }
    read_password_jni(address)
}

pub fn sync_background_check() {
    let Ok(cfg) = config::get() else { return };
    let enabled = cfg.reading.background_check && !cfg.accounts.is_empty();
    let interval = cfg
        .accounts
        .iter()
        .map(|a| a.check_minutes)
        .min()
        .unwrap_or(15)
        .max(15);
    let _ = platform().run_mobile_plugin::<()>(
        "scheduleBackgroundCheck",
        serde_json::json!({"enabled": enabled, "intervalMinutes": interval}),
    );
}

pub fn set_system_bars(top: &str, bottom: &str, dark_icons: bool) {
    let Some(platform) = PLATFORM.get() else { return };
    let _ = platform.run_mobile_plugin::<()>(
        "setSystemBars",
        serde_json::json!({
            "top": top,
            "bottom": bottom,
            "darkIcons": dark_icons,
        }),
    );
}

fn read_password_jni(address: &str) -> Result<String, String> {
    let ctx = WORKER_CONTEXT
        .get()
        .ok_or_else(|| "Android worker context not initialized".to_string())?;
    ctx.vm
        .attach_current_thread_for_scope(|env| -> Result<String, jni::errors::Error> {
            let addr = JString::from_str(env, address)?;
            let value = match env.call_static_method(
                &ctx.credential_store,
                jni_str!("readPassword"),
                jni_sig!((android.content.Context, java.lang.String) -> java.lang.String),
                &[JValue::Object(&ctx.app_context), JValue::Object(&addr)],
            ) {
                Ok(v) => v,
                Err(err) => {
                    if env.exception_check() {
                        env.exception_clear();
                    }
                    return Err(err);
                }
            };
            let result = value.l()?;
            let text = env.cast_local::<JString>(result)?;
            text.try_to_string(env)
        })
        .map_err(|e| format!("Couldn't read the password from Android Keystore: {e}"))
}

fn init_worker_context<'a>(
    env: &mut jni::Env<'_>,
    context: &JObject<'_>,
) -> Result<&'a WorkerContext, jni::errors::Error> {
    if let Some(existing) = WORKER_CONTEXT.get() {
        return Ok(existing);
    }
    let vm = env.get_java_vm()?;
    let app_ctx = env
        .call_method(
            context,
            jni_str!("getApplicationContext"),
            jni_sig!(() -> android.content.Context),
            &[],
        )?
        .l()?;
    let app_ref = if app_ctx.is_null() { context } else { &app_ctx };
    let app_context = env.new_global_ref(app_ref)?;
    let cred_class = env.find_class(jni_str!("io/github/qwerpik/origami/CredentialStore"))?;
    let credential_store = env.new_global_ref(cred_class)?;
    let _ = WORKER_CONTEXT.set(WorkerContext {
        vm,
        app_context,
        credential_store,
    });
    Ok(WORKER_CONTEXT.get().expect("worker context initialized"))
}

fn background_check() -> (bool, Vec<String>) {
    let Ok(cfg) = config::get() else {
        return (false, Vec::new());
    };
    let polish = cfg.look.language.polish();
    let offline =
        crate::config::env("MAILDIR").is_some() || crate::config::env("OFFLINE").is_some();
    if offline || !cfg.reading.background_check || cfg.accounts.is_empty() {
        return (polish, Vec::new());
    }
    let Some(_guard) = fetch::try_lock_check() else {
        return (polish, Vec::new());
    };
    let mut new = Vec::new();
    for account in &cfg.accounts {
        if let Ok(report) = secrets::password(&account.address).and_then(|p| fetch::check(account, &p)) {
            new.extend(report.new);
        }
    }
    (polish, new)
}

#[unsafe(no_mangle)]
pub extern "system" fn Java_io_github_qwerpik_origami_MailCheckBridge_checkMail<'caller>(
    mut unowned_env: EnvUnowned<'caller>,
    _class: JClass<'caller>,
    context: JObject<'caller>,
    config_dir: JString<'caller>,
    data_dir: JString<'caller>,
    cache_dir: JString<'caller>,
    system_polish: jboolean,
) -> JObjectArray<'caller, JString<'caller>> {
    unowned_env
        .with_env(|env| -> Result<JObjectArray<'caller, JString<'caller>>, jni::errors::Error> {
            let ctx = init_worker_context(env, &context)?;
            let app_local = env.new_local_ref(&ctx.app_context)?;
            crate::tls::init_android_with_env(env, app_local)?;

            let config_path = config_dir.try_to_string(env)?;
            let data_path = data_dir.try_to_string(env)?;
            let cache_path = cache_dir.try_to_string(env)?;
            config::init_dirs_from_paths(config_path.into(), data_path.into(), cache_path.into());
            config::set_webview_language_if_unset(system_polish);

            let (polish, new) = background_check();
            let empty = JString::from_str(env, "")?;
            let out = JObjectArray::<JString>::new(env, 1 + new.len(), &empty)?;
            let lang = JString::from_str(env, if polish { "pl" } else { "en" })?;
            out.set_element(env, 0, &lang)?;
            for (idx, item) in new.iter().enumerate() {
                let s = JString::from_str(env, item)?;
                out.set_element(env, idx + 1, &s)?;
            }
            Ok(out)
        })
        .resolve::<jni::errors::ThrowRuntimeExAndDefault>()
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
