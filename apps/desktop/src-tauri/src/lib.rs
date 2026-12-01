use serde::Serialize;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use tauri::menu::{MenuBuilder, MenuItemBuilder, PredefinedMenuItem, SubmenuBuilder};
use tauri::{Emitter, State};
use tauri_plugin_opener::OpenerExt;
use tokio::sync::RwLock;
use tokio_util::sync::CancellationToken;
use transcodepilot_core::{
    cleanup_stale_temp_files, probe_capabilities, probe_media, tools as media_tools, AppSettings,
    ConversionGroup, ConversionQueueManager, GroupOptions, HistoryRecord, HistoryStore,
    HwCapabilities, ItemOverrides, MediaInfo, OutputDestination, Preset, PresetRegistry,
    QualityTier, QueueItem, ToolPaths,
};

struct AppState {
    queue: Arc<ConversionQueueManager>,
    settings: RwLock<AppSettings>,
    startup_error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
struct HistoryItemView {
    #[serde(flatten)]
    record: HistoryRecord,
    outputs_exist: bool,
}

#[derive(Debug, Clone, Serialize)]
struct SystemInfo {
    tools: Option<ToolPaths>,
    capabilities: HwCapabilities,
    max_concurrency: usize,
    startup_error: Option<String>,
}

fn err_str(e: impl std::fmt::Display) -> String {
    e.to_string()
}

#[tauri::command]
async fn get_system_info(state: State<'_, AppState>) -> Result<SystemInfo, String> {
    Ok(SystemInfo {
        tools: if state.startup_error.is_none() {
            Some(state.queue.tools().clone())
        } else {
            None
        },
        capabilities: state.queue.hw().clone(),
        max_concurrency: state.queue.max_concurrency().await,
        startup_error: state.startup_error.clone(),
    })
}

#[tauri::command]
async fn set_max_concurrency(state: State<'_, AppState>, value: usize) -> Result<usize, String> {
    state.queue.set_max_concurrency(value).await;
    let clamped = state.queue.max_concurrency().await;
    let mut cfg = state.settings.write().await;
    cfg.max_concurrency = clamped;
    let _ = cfg.save(None);
    Ok(clamped)
}

#[tauri::command]
async fn get_settings(state: State<'_, AppState>) -> Result<AppSettings, String> {
    Ok(state.settings.read().await.clone())
}

#[tauri::command]
async fn save_settings(
    state: State<'_, AppState>,
    mut settings: AppSettings,
) -> Result<AppSettings, String> {
    settings.max_concurrency = settings.max_concurrency.clamp(1, 16);
    for (label, opt) in [
        ("ffmpeg", &settings.ffmpeg_path),
        ("ffprobe", &settings.ffprobe_path),
        ("rsvg-convert", &settings.rsvg_convert_path),
    ] {
        if let Some(p) = opt {
            if !p.is_file() {
                return Err(format!("{label} binary not found at {}", p.display()));
            }
        }
    }
    if let Some(dir) = &settings.default_output_dir {
        if !dir.is_dir() {
            return Err(format!("output directory not found: {}", dir.display()));
        }
    }
    settings.save(None).map_err(err_str)?;
    state.queue.set_max_concurrency(settings.max_concurrency).await;
    state
        .queue
        .set_default_output_dir(settings.default_output_dir.clone())
        .await;
    *state.settings.write().await = settings.clone();
    Ok(settings)
}

#[tauri::command]
async fn list_presets(state: State<'_, AppState>) -> Result<Vec<Preset>, String> {
    Ok(state.queue.list_presets().await)
}

#[tauri::command]
async fn upsert_custom_preset(
    state: State<'_, AppState>,
    preset: Preset,
) -> Result<Vec<Preset>, String> {
    state
        .queue
        .upsert_custom_preset(preset)
        .await
        .map_err(err_str)?;
    Ok(state.queue.list_presets().await)
}

#[tauri::command]
async fn delete_custom_preset(
    state: State<'_, AppState>,
    id: String,
) -> Result<Vec<Preset>, String> {
    state
        .queue
        .delete_custom_preset(&id)
        .await
        .map_err(err_str)?;
    Ok(state.queue.list_presets().await)
}

#[tauri::command]
async fn list_groups(state: State<'_, AppState>) -> Result<Vec<ConversionGroup>, String> {
    Ok(state.queue.list_groups().await)
}

#[tauri::command]
async fn add_files(
    state: State<'_, AppState>,
    paths: Vec<PathBuf>,
    target_group_id: Option<String>,
    create_new_group: Option<bool>,
) -> Result<Vec<ConversionGroup>, String> {
    state
        .queue
        .add_files(
            &paths,
            target_group_id.as_deref(),
            create_new_group.unwrap_or(false),
        )
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn update_group(
    state: State<'_, AppState>,
    group_id: String,
    name: Option<String>,
    preset_id: Option<String>,
    options: Option<GroupOptions>,
) -> Result<ConversionGroup, String> {
    state
        .queue
        .update_group(&group_id, name, preset_id, options)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn update_item_overrides(
    state: State<'_, AppState>,
    group_id: String,
    item_id: String,
    overrides: ItemOverrides,
) -> Result<QueueItem, String> {
    state
        .queue
        .update_item_overrides(&group_id, &item_id, overrides)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn remove_item(
    state: State<'_, AppState>,
    group_id: String,
    item_id: String,
) -> Result<Vec<ConversionGroup>, String> {
    state
        .queue
        .remove_item(&group_id, &item_id)
        .await
        .map_err(err_str)
}

#[tauri::command]
async fn remove_group(
    state: State<'_, AppState>,
    group_id: String,
) -> Result<Vec<ConversionGroup>, String> {
    state.queue.remove_group(&group_id).await.map_err(err_str)
}

#[tauri::command]
async fn clear_finished(state: State<'_, AppState>) -> Result<Vec<ConversionGroup>, String> {
    Ok(state.queue.clear_finished().await)
}

#[tauri::command]
async fn start_queue(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    group_id: Option<String>,
) -> Result<(), String> {
    let q = state.queue.clone();
    tokio::spawn(async move {
        let _ = q.run_queue(group_id.as_deref()).await;
        let groups = q.list_groups().await;
        let _ = app.emit("queue-updated", groups);
    });
    Ok(())
}

#[tauri::command]
async fn reconvert_item(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    group_id: String,
    item_id: String,
) -> Result<Vec<ConversionGroup>, String> {
    let groups = state
        .queue
        .reset_item(&group_id, &item_id)
        .await
        .map_err(err_str)?;
    let _ = app.emit("queue-updated", &groups);
    let q = state.queue.clone();
    let gid = group_id.clone();
    tokio::spawn(async move {
        let _ = q.run_queue(Some(&gid)).await;
        let next = q.list_groups().await;
        let _ = app.emit("queue-updated", next);
    });
    Ok(groups)
}

#[tauri::command]
async fn reconvert_group(
    app: tauri::AppHandle,
    state: State<'_, AppState>,
    group_id: String,
) -> Result<Vec<ConversionGroup>, String> {
    let groups = state.queue.reset_group(&group_id).await.map_err(err_str)?;
    let _ = app.emit("queue-updated", &groups);
    let q = state.queue.clone();
    let gid = group_id.clone();
    tokio::spawn(async move {
        let _ = q.run_queue(Some(&gid)).await;
        let next = q.list_groups().await;
        let _ = app.emit("queue-updated", next);
    });
    Ok(groups)
}

#[tauri::command]
async fn cancel_item(state: State<'_, AppState>, item_id: String) -> Result<bool, String> {
    Ok(state.queue.cancel_item(&item_id).await)
}

#[tauri::command]
async fn cancel_all(state: State<'_, AppState>) -> Result<(), String> {
    state.queue.cancel_all().await;
    Ok(())
}

#[tauri::command]
async fn has_active_jobs(state: State<'_, AppState>) -> Result<bool, String> {
    Ok(state.queue.active_job_count() > 0)
}

#[tauri::command]
async fn cancel_and_close(
    window: tauri::Window,
    state: State<'_, AppState>,
) -> Result<(), String> {
    let _ = state.queue.cancel_all_and_wait(Duration::from_secs(5)).await;
    window.destroy().map_err(err_str)
}

#[tauri::command]
async fn list_history(
    state: State<'_, AppState>,
    limit: Option<usize>,
) -> Result<Vec<HistoryItemView>, String> {
    let records = state
        .queue
        .history()
        .list(limit.unwrap_or(100))
        .map_err(err_str)?;
    Ok(records
        .into_iter()
        .map(|record| {
            let outputs_exist =
                !record.outputs.is_empty() && record.outputs.iter().any(|p| p.exists());
            HistoryItemView {
                record,
                outputs_exist,
            }
        })
        .collect())
}

#[tauri::command]
async fn clear_history(state: State<'_, AppState>) -> Result<(), String> {
    state.queue.history().clear().map_err(err_str)
}

#[tauri::command]
async fn probe_single_file(state: State<'_, AppState>, path: PathBuf) -> Result<MediaInfo, String> {
    let tools = state.queue.tools().clone();
    tokio::task::spawn_blocking(move || probe_media(&tools, &path))
        .await
        .map_err(err_str)?
        .map_err(err_str)
}

#[tauri::command]
async fn reveal_in_finder(path: PathBuf) -> Result<(), String> {
    #[cfg(target_os = "macos")]
    {
        std::process::Command::new("open")
            .arg("-R")
            .arg(&path)
            .spawn()
            .map_err(err_str)?;
        Ok(())
    }
    #[cfg(not(target_os = "macos"))]
    {
        let _ = path;
        Ok(())
    }
}

// === Media Utility Tool Commands ===

#[tauri::command]
async fn tool_mp4_faststart(
    state: State<'_, AppState>,
    input: PathBuf,
) -> Result<PathBuf, String> {
    let tools = state.queue.tools().clone();
    let out = media_tools::default_tool_output(
        &input,
        "faststart",
        "mp4",
        &OutputDestination::SameAsSource,
    );
    tokio::task::spawn_blocking(move || media_tools::mp4_faststart(&tools, &input, &out))
        .await
        .map_err(err_str)?
        .map_err(err_str)
}

#[tauri::command]
async fn tool_audio_image_to_video(
    state: State<'_, AppState>,
    image_path: PathBuf,
    audio_path: PathBuf,
    quality: Option<QualityTier>,
) -> Result<PathBuf, String> {
    let tools = state.queue.tools().clone();
    let hw = state.queue.hw().clone();
    let out = media_tools::default_tool_output(
        &audio_path,
        "video",
        "mp4",
        &OutputDestination::SameAsSource,
    );
    let q = quality.unwrap_or(QualityTier::Medium);
    tokio::task::spawn_blocking(move || {
        media_tools::audio_image_to_video(&tools, &hw, &image_path, &audio_path, &out, q, true)
    })
    .await
    .map_err(err_str)?
    .map_err(err_str)
}

#[tauri::command]
async fn tool_video_to_images(
    state: State<'_, AppState>,
    input: PathBuf,
    fps: f32,
    format: String,
) -> Result<Vec<PathBuf>, String> {
    let tools = state.queue.tools().clone();
    let stem = input
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or("frames");
    let out_dir = input
        .parent()
        .unwrap_or_else(|| std::path::Path::new("."))
        .join(format!("{stem}_frames"));
    tokio::task::spawn_blocking(move || {
        media_tools::video_to_images(&tools, &input, &out_dir, fps, &format)
    })
    .await
    .map_err(err_str)?
    .map_err(err_str)
}

#[tauri::command]
async fn tool_export_track(
    state: State<'_, AppState>,
    input: PathBuf,
    stream_index: usize,
    stream_type: String,
    codec: String,
) -> Result<PathBuf, String> {
    let tools = state.queue.tools().clone();
    let ext = media_tools::suggested_extension_for_track(&stream_type, &codec);
    let suffix = format!("track{stream_index}");
    let out =
        media_tools::default_tool_output(&input, &suffix, ext, &OutputDestination::SameAsSource);
    tokio::task::spawn_blocking(move || {
        media_tools::export_track(&tools, &input, stream_index, &out)
    })
    .await
    .map_err(err_str)?
    .map_err(err_str)
}

#[tauri::command]
async fn tool_multi_preset(
    state: State<'_, AppState>,
    input: PathBuf,
    preset_ids: Vec<String>,
    quality: Option<QualityTier>,
) -> Result<Vec<media_tools::MultiPresetResult>, String> {
    let tools = state.queue.tools().clone();
    let hw = state.queue.hw().clone();
    let reg = PresetRegistry::load(None).map_err(err_str)?;
    let concurrency = state.queue.max_concurrency().await;
    let opts = GroupOptions {
        quality: quality.unwrap_or(QualityTier::Medium),
        ..Default::default()
    };
    media_tools::multi_preset_convert(
        &tools,
        &hw,
        &reg,
        &input,
        &preset_ids,
        &opts,
        concurrency,
        CancellationToken::new(),
    )
    .await
    .map_err(err_str)
}

#[tauri::command]
async fn tool_read_metadata(
    state: State<'_, AppState>,
    path: PathBuf,
) -> Result<media_tools::MediaMetadata, String> {
    let tools = state.queue.tools().clone();
    tokio::task::spawn_blocking(move || media_tools::read_metadata(&tools, &path))
        .await
        .map_err(err_str)?
        .map_err(err_str)
}

#[tauri::command]
async fn tool_write_metadata(
    state: State<'_, AppState>,
    path: PathBuf,
    update: media_tools::MetadataUpdate,
    in_place: Option<bool>,
) -> Result<media_tools::MediaMetadata, String> {
    let tools = state.queue.tools().clone();
    let overwrite_original = in_place.unwrap_or(false);
    tokio::task::spawn_blocking(move || {
        media_tools::write_metadata_with_mode(&tools, &path, &update, overwrite_original)
    })
    .await
    .map_err(err_str)?
    .map_err(err_str)
}

#[cfg_attr(mobile, tauri::mobile_entry_point)]
pub fn run() {
    let _ = cleanup_stale_temp_files(Duration::from_secs(24 * 3600));
    let settings = AppSettings::load(None).unwrap_or_default();

    let (tools, hw, startup_error) = match ToolPaths::discover_with_overrides(
        settings.ffmpeg_path.as_deref(),
        settings.ffprobe_path.as_deref(),
        settings.rsvg_convert_path.as_deref(),
    ) {
        Ok(t) => {
            let caps = probe_capabilities(&t);
            (t, caps, None)
        }
        Err(e) => (
            ToolPaths {
                ffmpeg: PathBuf::from("ffmpeg"),
                ffprobe: PathBuf::from("ffprobe"),
                rsvg_convert: None,
                sips: None,
                pdftoppm: None,
            },
            HwCapabilities::default(),
            Some(e.to_string()),
        ),
    };

    let registry = PresetRegistry::load(None).expect("load preset registry");
    let history = HistoryStore::new(None);
    let queue = Arc::new(ConversionQueueManager::new(
        tools,
        hw,
        registry,
        history,
        settings.max_concurrency,
    ));
    if let Some(dir) = settings.default_output_dir.clone() {
        tauri::async_runtime::block_on(queue.set_default_output_dir(Some(dir)));
    }

    let q_for_events = queue.clone();
    let q_for_close = queue.clone();
    let q_for_exit = queue.clone();
    let q_for_open = queue.clone();

    tauri::Builder::default()
        .plugin(tauri_plugin_dialog::init())
        .plugin(tauri_plugin_opener::init())
        .manage(AppState {
            queue,
            settings: RwLock::new(settings),
            startup_error,
        })
        .on_window_event(move |window, event| {
            if let tauri::WindowEvent::CloseRequested { api, .. } = event {
                let active = q_for_close.active_job_count();
                if active > 0 {
                    api.prevent_close();
                    let _ = window.emit("close-blocked-converting", active);
                }
            }
        })
        .setup(move |app| {
            let app_menu = SubmenuBuilder::new(app, "TranscodePilot")
                .about(None)
                .separator()
                .services()
                .separator()
                .hide()
                .hide_others()
                .show_all()
                .separator()
                .quit()
                .build()?;

            let add_files_item = MenuItemBuilder::with_id("menu-add-files", "Add Files…")
                .accelerator("CmdOrCtrl+O")
                .build(app)?;
            let clear_done_item = MenuItemBuilder::with_id("menu-clear-finished", "Clear Completed")
                .accelerator("CmdOrCtrl+K")
                .build(app)?;
            let file_menu = SubmenuBuilder::new(app, "File")
                .item(&add_files_item)
                .item(&clear_done_item)
                .separator()
                .close_window()
                .build()?;

            let edit_menu = SubmenuBuilder::new(app, "Edit")
                .undo()
                .redo()
                .separator()
                .cut()
                .copy()
                .paste()
                .select_all()
                .build()?;

            let window_menu = SubmenuBuilder::new(app, "Window")
                .minimize()
                .maximize()
                .separator()
                .close_window()
                .build()?;

            let help_faq_item =
                MenuItemBuilder::with_id("menu-help", "TranscodePilot Help").build(app)?;
            let help_github_item =
                MenuItemBuilder::with_id("menu-github", "GitHub Repository").build(app)?;
            let help_menu = SubmenuBuilder::new(app, "Help")
                .item(&help_faq_item)
                .item(&help_github_item)
                .build()?;

            let _ = PredefinedMenuItem::separator(app);
            let menu = MenuBuilder::new(app)
                .items(&[&app_menu, &file_menu, &edit_menu, &window_menu, &help_menu])
                .build()?;
            app.set_menu(menu)?;

            let handle = app.handle().clone();
            let mut rx = q_for_events.subscribe();
            tauri::async_runtime::spawn(async move {
                while let Ok(ev) = rx.recv().await {
                    let _ = handle.emit("conversion-progress", ev);
                }
            });
            Ok(())
        })
        .on_menu_event(|app, event| match event.id().as_ref() {
            "menu-add-files" => {
                let _ = app.emit("menu-add-files", ());
            }
            "menu-clear-finished" => {
                let _ = app.emit("menu-clear-finished", ());
            }
            "menu-help" => {
                let _ = app.opener().open_url(
                    "https://github.com/PilotFoundry/TranscodePilot/blob/main/FAQ.md",
                    None::<&str>,
                );
            }
            "menu-github" => {
                let _ = app.opener().open_url(
                    "https://github.com/PilotFoundry/TranscodePilot",
                    None::<&str>,
                );
            }
            _ => {}
        })
        .invoke_handler(tauri::generate_handler![
            get_system_info,
            set_max_concurrency,
            get_settings,
            save_settings,
            list_presets,
            upsert_custom_preset,
            delete_custom_preset,
            list_groups,
            add_files,
            update_group,
            update_item_overrides,
            remove_item,
            remove_group,
            clear_finished,
            start_queue,
            reconvert_item,
            reconvert_group,
            cancel_item,
            cancel_all,
            has_active_jobs,
            cancel_and_close,
            list_history,
            clear_history,
            probe_single_file,
            reveal_in_finder,
            tool_mp4_faststart,
            tool_audio_image_to_video,
            tool_video_to_images,
            tool_export_track,
            tool_multi_preset,
            tool_read_metadata,
            tool_write_metadata,
        ])
        .build(tauri::generate_context!())
        .expect("error building TranscodePilot desktop app")
        .run(move |app, event| {
            #[cfg(any(target_os = "macos", target_os = "ios"))]
            if let tauri::RunEvent::Opened { urls } = &event {
                let paths: Vec<PathBuf> = urls
                    .iter()
                    .filter_map(|u| u.to_file_path().ok())
                    .collect();
                if !paths.is_empty() {
                    let q = q_for_open.clone();
                    let handle = app.clone();
                    tauri::async_runtime::spawn(async move {
                        if let Ok(groups) = q.add_files(&paths, None, false).await {
                            let _ = handle.emit("queue-updated", groups);
                        }
                    });
                }
            }
            if let tauri::RunEvent::ExitRequested { .. } | tauri::RunEvent::Exit = event {
                let _ = tauri::async_runtime::block_on(
                    q_for_exit.cancel_all_and_wait(Duration::from_secs(5)),
                );
            }
        });
}
