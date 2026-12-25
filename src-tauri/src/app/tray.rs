//! The tray icon and its menu.

use super::{commands, window};
use crate::pipeline::PipelineSender;
use crate::update;
use std::sync::atomic::{AtomicBool, Ordering};
use tauri::image::Image;
use tauri::menu::{Menu, MenuItem};
use tauri::tray::TrayIconBuilder;
use tauri::App;

/// The tray image drawn for the size Windows shows it at (16 px at 100% scaling gets a
/// thicker tile edge so it stays visible on a light taskbar; see scripts/make-icon.py).
fn icon() -> Image<'static> {
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_CXSMICON};
    let wanted = unsafe { GetSystemMetrics(SM_CXSMICON) };
    let (size, rgba): (u32, &'static [u8]) = match wanted {
        ..=17 => (16, include_bytes!("../../icons/tray-16.rgba")),
        18..=21 => (20, include_bytes!("../../icons/tray-20.rgba")),
        22..=27 => (24, include_bytes!("../../icons/tray-24.rgba")),
        _ => (32, include_bytes!("../../icons/tray-32.rgba")),
    };
    Image::new(rgba, size, size)
}

/// `pipeline`: None without voice input; its items are then left out.
pub(super) fn create(app: &App, pipeline: Option<PipelineSender>) -> tauri::Result<()> {
    let item = |id: &str, text: &str| MenuItem::with_id(app, id, text, true, None::<&str>);
    let settings = item("settings", "設定を開く")?;
    let quit = item("quit", "終了")?;
    let menu = if pipeline.is_some() {
        let copy_last = item("copy_last_result", "直前の結果をコピー")?;
        let cancel = item("cancel_capture", "音声入力を取り消す")?;
        let retry = item("retry_engine", "認識エンジンを再準備")?;
        Menu::with_items(app, &[&settings, &copy_last, &cancel, &retry, &quit])?
    } else {
        Menu::with_items(app, &[&settings, &quit])?
    };
    // Many never open the settings window, so the tray menu tells of a new version too.
    let news = item("download_update", "")?;
    let news_menu = menu.clone();
    let shown = AtomicBool::new(false);
    update::start(app.handle().clone(), move |version| {
        let _ = news.set_text(format!("新しい版 {version} をダウンロード"));
        if !shown.swap(true, Ordering::AcqRel) {
            let _ = news_menu.insert(&news, 0);
        }
    });
    TrayIconBuilder::new()
        .icon(icon())
        .tooltip("VoiceWeave")
        .menu(&menu)
        .on_menu_event(move |app, event| {
            let pipeline = pipeline.as_ref();
            match event.id.as_ref() {
                "settings" => window::show(app),
                "cancel_capture" => {
                    if let Some(pipeline) = pipeline {
                        pipeline.cancel(app);
                    }
                }
                "retry_engine" => {
                    if let Some(pipeline) = pipeline {
                        pipeline.retry_engine(app);
                    }
                }
                "copy_last_result" => {
                    if let Some(pipeline) = pipeline {
                        pipeline.copy_last_result(app);
                    }
                }
                "download_update" => {
                    let _ = commands::about::open_download_page();
                }
                "quit" => app.exit(0),
                _ => {}
            }
        })
        .build(app)?;
    Ok(())
}
