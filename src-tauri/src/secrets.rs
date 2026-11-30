//! Account password storage, backed by the platform credential store.

#[cfg(target_os = "linux")]
mod linux;
#[cfg(target_os = "linux")]
pub use linux::{evolution_password, password, store};

#[cfg(windows)]
mod windows;
#[cfg(windows)]
pub use windows::{password, store};

#[cfg(target_os = "android")]
pub use crate::android::{password, store};

#[cfg(not(target_os = "linux"))]
pub fn evolution_password(_: &str) -> Result<String, String> {
    Err("Evolution import is only available on Linux".into())
}

#[cfg(not(any(target_os = "linux", windows, target_os = "android")))]
pub fn store(_: &str, _: &str) -> Result<(), String> {
    Err("The system credential store is unavailable on this platform".into())
}

#[cfg(not(any(target_os = "linux", windows, target_os = "android")))]
pub fn password(_: &str) -> Result<String, String> {
    Err("The system credential store is unavailable on this platform".into())
}
