//! Android: unlocking locked notes with a fingerprint (gen/android/.../
//! Biometric.kt keeps the lock password encrypted with a key only a
//! fingerprint check opens). Other systems don't have it.

use serde::{Deserialize, Serialize};
use tauri::AppHandle;

/// Whether fingerprint unlock can be used and is on.
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct BiometricStatus {
    /// A fingerprint (or other strong biometric) is set up on this phone.
    pub available: bool,
    pub enabled: bool,
}

/// The password after a fingerprint check (none: the person chose to type it).
#[derive(Debug, Default, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct BiometricPassword {
    pub password: Option<String>,
}

#[cfg(target_os = "android")]
async fn ask<T: serde::de::DeserializeOwned>(
    app: &AppHandle,
    command: &str,
    args: serde_json::Value,
) -> Result<T, String> {
    use tauri::Manager;
    app.state::<crate::mobile::NotterMobile<tauri::Wry>>()
        .0
        .run_mobile_plugin_async::<T>(command, args)
        .await
        .map_err(|e| e.to_string())
}

#[tauri::command]
pub async fn biometric_status(app: AppHandle) -> Result<BiometricStatus, String> {
    #[cfg(target_os = "android")]
    return ask(&app, "biometricStatus", serde_json::json!({})).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(BiometricStatus::default())
    }
}

/// Turns it on for `password` (the app checked it first), after a fingerprint check.
#[tauri::command]
pub async fn biometric_enable(app: AppHandle, password: String) -> Result<(), String> {
    #[cfg(target_os = "android")]
    return ask::<serde_json::Value>(
        &app,
        "biometricEnable",
        serde_json::json!({ "password": password }),
    )
    .await
    .map(|_| ());
    #[cfg(not(target_os = "android"))]
    {
        let _ = (app, password);
        Err("Fingerprint unlock is only on phones.".into())
    }
}

#[tauri::command]
pub async fn biometric_unlock(app: AppHandle) -> Result<BiometricPassword, String> {
    #[cfg(target_os = "android")]
    return ask(&app, "biometricUnlock", serde_json::json!({})).await;
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(BiometricPassword::default())
    }
}

#[tauri::command]
pub async fn biometric_disable(app: AppHandle) -> Result<(), String> {
    #[cfg(target_os = "android")]
    return ask::<serde_json::Value>(&app, "biometricDisable", serde_json::json!({}))
        .await
        .map(|_| ());
    #[cfg(not(target_os = "android"))]
    {
        let _ = app;
        Ok(())
    }
}
