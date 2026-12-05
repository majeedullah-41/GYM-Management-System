use base64::Engine;
use serde::Serialize;
use tauri::{AppHandle, Manager, State};

use crate::database::Database;
use crate::errors::AppError;
use crate::repositories::settings_repository::{
    self, AllSettings, BackupSettings, BillingSettings, GymSettings, MemberFormSettings,
    PaymentFormSettings, PrintSettings, ReceiptSettings, WhatsAppSettings,
};
use crate::services::auth_service::{self, AuthState};
use crate::services::backup_service::{self, BackupKind};

use super::db::{run_db, run_db_unauthenticated};

#[tauri::command]
pub async fn get_all_settings(state: State<'_, Database>) -> Result<AllSettings, AppError> {
    let conn = state.inner().clone_conn();
    run_db_unauthenticated(conn, |c| settings_repository::get_all_settings(c)).await
}

#[tauri::command]
pub async fn get_whatsapp_settings(
    state: State<'_, Database>,
) -> Result<WhatsAppSettings, AppError> {
    let conn = state.inner().clone_conn();
    run_db(conn, |c| settings_repository::get_whatsapp_settings(c)).await
}

#[tauri::command]
pub async fn save_whatsapp_settings(
    state: State<'_, Database>,
    settings: WhatsAppSettings,
) -> Result<(), AppError> {
    let conn = state.inner().clone_conn();
    run_db(conn, move |c| {
        settings_repository::save_whatsapp_settings(c, &settings)
    })
    .await
}

#[tauri::command]
pub async fn open_whatsapp_url(url: String) -> Result<(), AppError> {
    auth_service::require_authenticated()?;
    let trimmed = url.trim();
    if !trimmed.starts_with("whatsapp://send?")
        && !trimmed.starts_with("https://wa.me/")
        && !trimmed.starts_with("https://web.whatsapp.com/")
    {
        return Err(AppError::ValidationError(
            "Only WhatsApp URLs are permitted".into(),
        ));
    }

    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        const CREATE_NO_WINDOW: u32 = 0x08000000;
        std::process::Command::new("rundll32")
            .args(["url.dll,FileProtocolHandler", trimmed])
            .creation_flags(CREATE_NO_WINDOW)
            .spawn()
            .map_err(|e| AppError::InternalError(format!("Failed to launch WhatsApp: {e}")))?;
        return Ok(());
    }

    #[cfg(target_os = "macos")]
    {
        let mut child = std::process::Command::new("open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| AppError::InternalError(format!("Failed to launch WhatsApp: {e}")))?;
        tauri::async_runtime::spawn_blocking(move || {
            let _ = child.wait();
        });
        return Ok(());
    }

    #[cfg(target_os = "linux")]
    {
        let mut child = std::process::Command::new("xdg-open")
            .arg(trimmed)
            .spawn()
            .map_err(|e| AppError::InternalError(format!("Failed to launch WhatsApp: {e}")))?;
        tauri::async_runtime::spawn_blocking(move || {
            let _ = child.wait();
        });
        return Ok(());
    }

    #[cfg(not(any(target_os = "windows", target_os = "macos", target_os = "linux")))]
    {
        let _ = trimmed;
        Err(AppError::InternalError(
            "Opening WhatsApp is not supported on this operating system".into(),
        ))
    }
}

#[tauri::command]
pub async fn get_member_form_settings(
    state: State<'_, Database>,
) -> Result<MemberFormSettings, AppError> {
    let conn = state.inner().clone_conn();
    run_db(conn, |c| settings_repository::get_member_form_settings(c)).await
}

#[tauri::command]
pub async fn save_member_form_settings(
    state: State<'_, Database>,
    settings: MemberFormSettings,
) -> Result<(), AppError> {
    let conn = state.inner().clone_conn();
    run_db(conn, move |c| {
        settings_repository::save_member_form_settings(c, &settings)
    })
    .await
}

#[tauri::command]
pub async fn get_payment_form_settings(
    state: State<'_, Database>,
) -> Result<PaymentFormSettings, AppError> {
    let conn = state.inner().clone_conn();
    run_db(conn, |c| settings_repository::get_payment_form_settings(c)).await
}

#[tauri::command]
pub async fn save_payment_form_settings(
    state: State<'_, Database>,
    settings: PaymentFormSettings,
) -> Result<(), AppError> {
    let conn = state.inner().clone_conn();
    run_db(conn, move |c| {
        settings_repository::save_payment_form_settings(c, &settings)
    })
    .await
}

#[tauri::command]
pub async fn save_gym_settings(
    state: State<'_, Database>,
    gym: GymSettings,
) -> Result<(), AppError> {
    let conn = state.inner().clone_conn();
    run_db(conn, move |c| {
        settings_repository::save_gym_settings(c, &gym)
    })
    .await
}

#[tauri::command]
pub async fn save_receipt_settings(
    state: State<'_, Database>,
    receipt: ReceiptSettings,
) -> Result<(), AppError> {
    let conn = state.inner().clone_conn();
    run_db(conn, move |c| {
        settings_repository::save_receipt_settings(c, &receipt)
    })
    .await
}

#[tauri::command]
pub async fn save_print_settings(
    state: State<'_, Database>,
    print: PrintSettings,
) -> Result<(), AppError> {
    let conn = state.inner().clone_conn();
    run_db(conn, move |c| {
        settings_repository::save_print_settings(c, &print)
    })
    .await
}

#[tauri::command]
pub async fn get_billing_settings(
    state: State<'_, Database>,
) -> Result<BillingSettings, AppError> {
    let conn = state.inner().clone_conn();
    run_db(conn, |c| Ok(settings_repository::get_billing_settings(c))).await
}

#[tauri::command]
pub async fn save_billing_settings(
    state: State<'_, Database>,
    settings: BillingSettings,
) -> Result<(), AppError> {
    let conn = state.inner().clone_conn();
    run_db(conn, move |c| {
        settings_repository::save_billing_settings(c, &settings)
    })
    .await
}

#[tauri::command]
pub async fn save_backup_settings(
    state: State<'_, Database>,
    backup: BackupSettings,
) -> Result<(), AppError> {
    auth_service::require_authenticated()?;
    let keep_count = backup.keep_count;
    if let Some(directory) = backup.directory.as_deref() {
        let path = std::path::Path::new(directory);
        std::fs::create_dir_all(path).map_err(|error| {
            AppError::ValidationError(format!("Could not use the selected folder: {error}"))
        })?;
        if !path.is_dir() {
            return Err(AppError::ValidationError(
                "The selected backup location is not a folder".into(),
            ));
        }
    }

    let conn = state.inner().clone_conn();
    run_db(conn, move |c| {
        settings_repository::save_backup_settings(c, &backup)?;
        if let Some(directory) = backup.directory.as_deref() {
            if let Err(error) =
                backup_service::prune_old_backups(std::path::Path::new(directory), keep_count, &[])
            {
                log::warn!("Could not remove old backups: {error}");
            }
        }
        Ok(())
    })
    .await
}

#[tauri::command]
pub async fn select_backup_folder() -> Result<Option<String>, AppError> {
    auth_service::require_authenticated()?;
    Ok(rfd::AsyncFileDialog::new()
        .set_title("Select backup folder")
        .pick_folder()
        .await
        .map(|folder| folder.path().to_string_lossy().to_string()))
}

#[tauri::command]
pub async fn select_backup_file() -> Result<Option<String>, AppError> {
    auth_service::require_authenticated()?;
    Ok(rfd::AsyncFileDialog::new()
        .set_title("Select a backup to restore")
        .add_filter("Gym POS backup", &["db", "sqlite", "bak"])
        .pick_file()
        .await
        .map(|file| file.path().to_string_lossy().to_string()))
}

#[tauri::command]
pub async fn select_gym_logo() -> Result<Option<String>, AppError> {
    auth_service::require_authenticated()?;
    let Some(file) = rfd::AsyncFileDialog::new()
        .set_title("Select gym logo")
        .add_filter("Logo image", &["png", "jpg", "jpeg"])
        .pick_file()
        .await
    else {
        return Ok(None);
    };

    let bytes = file.read().await;
    if bytes.len() > 2 * 1024 * 1024 {
        return Err(AppError::ValidationError(
            "Logo image must be smaller than 2 MB".into(),
        ));
    }
    printpdf::image_crate::load_from_memory(&bytes).map_err(|_| {
        AppError::ValidationError("The selected file is not a valid PNG or JPEG image".into())
    })?;
    let extension = file
        .path()
        .extension()
        .and_then(|value| value.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    let mime = match extension.as_str() {
        "png" => "image/png",
        "jpg" | "jpeg" => "image/jpeg",
        _ => {
            return Err(AppError::ValidationError(
                "Select a PNG or JPEG logo image".into(),
            ))
        }
    };
    let encoded = base64::engine::general_purpose::STANDARD.encode(bytes);
    Ok(Some(format!("data:{mime};base64,{encoded}")))
}

#[tauri::command]
pub async fn backup_database(
    state: State<'_, Database>,
    directory: String,
) -> Result<String, AppError> {
    let conn = state.inner().clone_conn();
    run_db(conn, move |c| {
        let path =
            backup_service::create_backup(c, std::path::Path::new(&directory), BackupKind::Manual)?;
        Ok(path.to_string_lossy().to_string())
    })
    .await
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct RestoreBackupResult {
    source: String,
    safety_backup: Option<String>,
}

/// Replaces all live data with the contents of a backup file.
///
/// The admin password is verified in the same locked scope as the restore, so the
/// destructive step cannot run without it. A copy of the current data is written
/// to the backup folder first, so a restore is always reversible. The current
/// session is dropped afterwards because the restored data carries its own
/// account and login details.
#[tauri::command]
pub async fn restore_backup(
    app: AppHandle,
    state: State<'_, Database>,
    auth: State<'_, AuthState>,
    source: String,
    admin_password: String,
) -> Result<RestoreBackupResult, AppError> {
    auth_service::require_authenticated()?;
    crate::licensing::require_valid_license()?;

    let source = std::path::PathBuf::from(source);
    let live_path = state.inner().path().to_path_buf();
    if same_file(&source, &live_path) {
        return Err(AppError::ValidationError(
            "That is the live database, not a backup. Choose a backup file.".into(),
        ));
    }

    // The configured folder is where the user already looks for backups; the app
    // data directory is the fallback when no folder has been chosen yet.
    let safety_directory = {
        let conn = state.inner().clone_conn();
        let configured = tauri::async_runtime::spawn_blocking(move || {
            let guard = conn.lock().unwrap_or_else(|e| e.into_inner());
            settings_repository::get_backup_settings(&guard).directory
        })
        .await
        .map_err(|e| AppError::InternalError(format!("Database task failed: {e}")))?;
        match configured {
            Some(directory) if !directory.trim().is_empty() => std::path::PathBuf::from(directory),
            _ => app
                .path()
                .app_data_dir()
                .map_err(|error| AppError::InternalError(format!("{error}")))?,
        }
    };

    let conn = state.inner().clone_conn();
    let session = auth.inner().clone();
    let outcome = tauri::async_runtime::spawn_blocking(move || {
        let mut guard = conn.lock().unwrap_or_else(|e| e.into_inner());
        auth_service::verify_password(&guard, &session, &admin_password)?;
        backup_service::restore_backup(&mut guard, &source, &safety_directory)
    })
    .await
    .map_err(|e| AppError::InternalError(format!("Database task failed: {e}")))??;

    // The restored data has its own accounts, so the in-memory session can point
    // at a user that no longer exists.
    auth.logout()?;

    Ok(RestoreBackupResult {
        source: outcome.source.to_string_lossy().to_string(),
        safety_backup: Some(outcome.safety_backup.to_string_lossy().to_string()),
    })
}

/// Compares two paths after resolving them, so a backup restored through a
/// different spelling of the same location is still rejected.
fn same_file(left: &std::path::Path, right: &std::path::Path) -> bool {
    let resolve =
        |path: &std::path::Path| path.canonicalize().unwrap_or_else(|_| path.to_path_buf());
    resolve(left) == resolve(right)
}
