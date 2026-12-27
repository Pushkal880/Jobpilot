pub mod commands;
pub mod db;
pub mod native_host;
pub mod resume;
pub mod state;
pub mod sync;
pub mod vault;

use state::AppState;

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let pool = tauri::async_runtime::block_on(db::init_pool()).expect("database must initialize on startup");
    let has_user = tauri::async_runtime::block_on(db::repo::get_user(&pool))
        .expect("querying local_users must not fail on startup")
        .is_some();
    let app_state = tauri::async_runtime::block_on(AppState::new(pool, has_user));

    // Start the Named Pipe server for Chrome Native Messaging bridge (Phase 4).
    // Set the allowed extension ID from the registered native host manifest.
    // TODO: persist this in the database so the user can change it from the UI.
    tauri::async_runtime::block_on(async {
        let mut guard = app_state.pipe_server.allowed_extension_id.write().await;
        *guard = Some("iodddnddnkebhppbonookbmjjcplhkdm".to_string());
    });
    native_host::pipe_server::start_pipe_server(app_state.pipe_server.clone());

    tauri::Builder::default()
        .plugin(tauri_plugin_opener::init())
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_notification::init())
        .plugin(tauri_plugin_autostart::init(tauri_plugin_autostart::MacosLauncher::LaunchAgent, None))
        .manage(app_state)
        .invoke_handler(tauri::generate_handler![
            commands::auth::auth_status,
            commands::auth::auth_sign_up,
            commands::auth::auth_unlock,
            commands::auth::auth_lock,
            commands::auth::vault_export_backup,
            commands::auth::vault_import_backup,
            commands::profile::profile_get,
            commands::profile::profile_save,
            commands::profile::profile_import_pdf_preview,
            commands::vault::vault_list_metadata,
            commands::vault::vault_upsert_credential,
            commands::vault::vault_delete_credential,
            commands::jobs::companies_list,
            commands::jobs::companies_add_from_url,
            commands::jobs::companies_toggle,
            commands::jobs::jobs_sync_now,
            commands::jobs::jobs_list,
            commands::jobs::jobs_mark_delivered,
            commands::jobs::jobs_update_status,
            commands::dock::open_verified_application,
            commands::dock::close_review_dock,
            commands::dock::global_abort_session,
            commands::dock::dock_get_session,
            commands::dock::dock_update_application_status,
            commands::companion::companion_status,
            commands::companion::companion_set_extension_id,
            commands::companion::companion_confirm_connection,
            commands::companion::companion_disconnect,
            commands::companion::companion_send_command,
            commands::companion::companion_receive_message,
        ])
        .run(tauri::generate_context!())
        .expect("error while running tauri application");
}
