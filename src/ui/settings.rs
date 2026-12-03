//! Settings, FFmpeg information, shortcuts and about windows.

use egui::{Grid, RichText};

use super::theme;
use super::widgets::prop_label;
use crate::app::application::{GaugeApp, ToastKind};
use crate::project::autosave::Theme;
use crate::utils::timecode::format_bytes;
use crate::video::ffmpeg_install::{self, Progress};

pub fn window(app: &mut GaugeApp, ctx: &egui::Context) {
    let mut open = app.ui.show_settings;
    egui::Window::new("Settings").open(&mut open).default_width(460.0).collapsible(false).show(ctx, |ui| {
        super::widgets::section(ui, "FFmpeg");
        match (&app.ffmpeg, &app.ffmpeg_error) {
            (Some(ff), _) => {
                ui.label(RichText::new(ff.summary()).color(theme::OK));
                ui.label(RichText::new(ff.ffmpeg.display().to_string()).small().monospace());
            }
            (None, Some(e)) => {
                ui.colored_label(theme::WARN, e);
                if app.ffmpeg_install.is_some() {
                    install_progress(app, ui);
                } else if ffmpeg_install::source().is_some() {
                    if ui.button("Download FFmpeg").clicked() {
                        app.ui.show_ffmpeg_missing = true;
                        app.install_ffmpeg();
                    }
                } else {
                    ui.label("Install FFmpeg with your package manager, or locate the ffmpeg executable:");
                }
            }
            _ => {
                ui.spinner();
            }
        }
        ui.horizontal(|ui| {
            let label = app.settings.ffmpeg_path.as_ref().map(|p| p.display().to_string()).unwrap_or_else(|| "Automatic".into());
            prop_label(ui, "Location");
            ui.label(RichText::new(label).monospace().small());
        });
        ui.horizontal(|ui| {
            if ui.button("Browse…").clicked()
                && let Some(p) = rfd::FileDialog::new().set_title("Locate ffmpeg").pick_file()
            {
                app.settings.ffmpeg_path = Some(p);
                app.settings.save(&app.paths);
                app.detect_ffmpeg();
            }
            if ui.button("Use automatic").clicked() {
                app.settings.ffmpeg_path = None;
                app.settings.save(&app.paths);
                app.detect_ffmpeg();
            }
            if ui.button("Re-detect").clicked() {
                app.detect_ffmpeg();
            }
        });

        super::widgets::section(ui, "Preview");
        Grid::new("settings_grid").num_columns(2).spacing([10.0, 6.0]).show(ui, |ui| {
            prop_label(ui, "Hardware decoding");
            if ui.checkbox(&mut app.settings.hardware_decode, "").changed() {
                app.settings.save(&app.paths);
                app.reconfigure_decoder(true);
            }
            ui.end_row();
            prop_label(ui, "Auto-generate proxies");
            if ui.checkbox(&mut app.settings.auto_proxy, "").on_hover_text("For sources larger than 1440p").changed() {
                app.settings.save(&app.paths);
            }
            ui.end_row();
            prop_label(ui, "Theme");
            let before = app.settings.theme;
            egui::ComboBox::from_id_salt("theme")
                .selected_text(before.label())
                .show_ui(ui, |ui| {
                    for t in Theme::ALL {
                        ui.selectable_value(&mut app.settings.theme, t, t.label());
                    }
                });
            if before != app.settings.theme {
                app.settings.save(&app.paths);
            }
            ui.end_row();
        });

        super::widgets::section(ui, "Cache");
        ui.horizontal(|ui| {
            ui.label(format!("{} in {}", format_bytes(app.paths.cache_size()), app.paths.cache_dir.display()));
        });
        ui.horizontal(|ui| {
            if ui.button("Clear Cache").on_hover_text("Removes proxies, thumbnails and cached metadata").clicked() {
                app.cancel_proxy();
                match app.paths.clear_cache() {
                    Ok(()) => {
                        app.proxy = crate::app::application::ProxyState::None;
                        app.reconfigure_decoder(true);
                        app.toast(ToastKind::Success, "Cache cleared");
                    }
                    Err(e) => app.toast(ToastKind::Error, format!("Could not clear cache: {e}")),
                }
            }
            if ui.button("Open Cache Folder").clicked() {
                crate::platform::reveal_in_file_manager(&app.paths.cache_dir);
            }
            if ui.button("Open Logs").clicked() {
                crate::platform::reveal_in_file_manager(&app.paths.log_dir);
            }
        });
    });
    app.ui.show_settings = open;
}

pub fn ffmpeg_window(app: &mut GaugeApp, ctx: &egui::Context) {
    let mut open = app.ui.show_ffmpeg_info;
    egui::Window::new("FFmpeg Information")
        .open(&mut open)
        .default_width(420.0)
        .show(ctx, |ui| match &app.ffmpeg {
            Some(ff) => {
                Grid::new("ff_grid")
                    .num_columns(2)
                    .spacing([10.0, 6.0])
                    .show(ui, |ui| {
                        prop_label(ui, "Version");
                        ui.label(&ff.version);
                        ui.end_row();
                        prop_label(ui, "ffmpeg");
                        ui.label(
                            RichText::new(ff.ffmpeg.display().to_string())
                                .monospace()
                                .small(),
                        );
                        ui.end_row();
                        prop_label(ui, "ffprobe");
                        ui.label(
                            RichText::new(ff.ffprobe.display().to_string())
                                .monospace()
                                .small(),
                        );
                        ui.end_row();
                        prop_label(ui, "HW decoding");
                        ui.label(if ff.hwaccels.is_empty() {
                            "none".to_string()
                        } else {
                            ff.hwaccels.join(", ")
                        });
                        ui.end_row();
                        prop_label(ui, "Encoders");
                        ui.label(ff.encoders.join(", "));
                        ui.end_row();
                        prop_label(ui, "Verified");
                        ui.vertical(|ui| {
                            for (f, c) in &ff.working {
                                ui.label(
                                    RichText::new(format!(
                                        "✔ {} — {}",
                                        f.label(),
                                        f.encoder_name(*c)
                                    ))
                                    .color(
                                        if f.is_hardware() {
                                            theme::OK
                                        } else {
                                            ui.visuals().text_color()
                                        },
                                    ),
                                );
                            }
                        });
                        ui.end_row();
                    });
            }
            None => {
                ui.label("FFmpeg is not available.");
            }
        });
    app.ui.show_ffmpeg_info = open;
}

pub fn shortcuts_window(app: &mut GaugeApp, ctx: &egui::Context) {
    let mut open = app.ui.show_shortcuts;
    egui::Window::new("Keyboard Shortcuts")
        .open(&mut open)
        .default_width(360.0)
        .show(ctx, |ui| {
            Grid::new("keys")
                .num_columns(2)
                .striped(true)
                .spacing([16.0, 4.0])
                .show(ui, |ui| {
                    for (k, v) in [
                        ("Space", "Play / pause"),
                        ("← / →", "Previous / next frame (nudge gauge when selected)"),
                        ("⇧ ← / ⇧ →", "Back / forward 10 frames (nudge 10 px)"),
                        (", / .", "Previous / next frame"),
                        ("Home / End", "Beginning / end"),
                        ("I / O", "Set render start / end at the playhead"),
                        ("⌥X", "Clear trim (render the whole video)"),
                        ("Delete", "Delete selected gauge"),
                        ("Esc", "Deselect"),
                        ("⌘/Ctrl Z", "Undo"),
                        ("⌘/Ctrl ⇧ Z", "Redo"),
                        ("⌘/Ctrl D", "Duplicate"),
                        ("⌘/Ctrl A", "Select all gauges"),
                        ("⌘/Ctrl G / ⇧G", "Group / ungroup"),
                        ("⌘/Ctrl S", "Save"),
                        ("⌘/Ctrl ⇧ S", "Save as"),
                        ("⌘/Ctrl O", "Open project"),
                        ("⌘/Ctrl I / ⇧I", "Import video / GPS"),
                        ("⌘/Ctrl R", "Render"),
                        ("⇧ drag", "Constrain move / keep aspect / snap rotation"),
                        ("⌥/Alt drag", "Move without snapping"),
                        ("⌘/Ctrl click", "Add to selection"),
                        ("⌘/Ctrl scroll", "Zoom timeline"),
                    ] {
                        ui.label(RichText::new(k).monospace());
                        ui.label(v);
                        ui.end_row();
                    }
                });
        });
    app.ui.show_shortcuts = open;
}

pub fn about_window(app: &mut GaugeApp, ctx: &egui::Context) {
    let mut open = app.ui.show_about;
    egui::Window::new("About TelemetryVibe").open(&mut open).collapsible(false).resizable(false).show(ctx, |ui| {
        ui.heading("TelemetryVibe");
        ui.label(format!("Version {}", env!("CARGO_PKG_VERSION")));
        ui.label("GPS telemetry gauge overlays for video.");
        ui.add_space(6.0);
        ui.label(RichText::new("Built with Rust, egui/wgpu, tiny-skia and FFmpeg. Inter font (SIL Open Font License).").small().weak());
    });
    app.ui.show_about = open;
}

/// Progress bar and Cancel button for an FFmpeg download in progress.
fn install_progress(app: &mut GaugeApp, ui: &mut egui::Ui) {
    let Some(inst) = &app.ffmpeg_install else { return };
    let (fraction, text) = match inst.progress {
        Progress::Downloading { done, total } if total > 0 => (
            (done as f32 / total as f32).min(1.0),
            format!("Downloading… {} of {}", format_bytes(done), format_bytes(total)),
        ),
        Progress::Downloading { done, .. } => (0.0, format!("Downloading… {}", format_bytes(done))),
        Progress::Extracting => (1.0, "Unpacking…".to_string()),
        Progress::Verifying => (1.0, "Checking it runs…".to_string()),
    };
    let animate = !matches!(inst.progress, Progress::Downloading { total, .. } if total > 0);
    ui.add(egui::ProgressBar::new(fraction).text(text).animate(animate));
    if ui.button("Cancel").clicked() {
        app.cancel_ffmpeg_install();
    }
}

/// The "FFmpeg is needed" prompt: one click downloads FFmpeg into the app's data folder.
pub fn ffmpeg_missing_dialog(app: &mut GaugeApp, ctx: &egui::Context) {
    if !app.ui.show_ffmpeg_missing || app.ffmpeg.is_some() {
        return;
    }
    let source = ffmpeg_install::source();
    let mut close = false;
    let resp = egui::Modal::new(egui::Id::new("ffmpeg_missing")).show(ctx, |ui| {
        ui.set_width(440.0);
        ui.heading("FFmpeg is needed");
        ui.add_space(4.0);
        ui.label("TelemetryVibe uses FFmpeg to read and render video, and it isn't installed on this computer.");
        if let Some(e) = &app.ui.ffmpeg_install_error {
            ui.add_space(6.0);
            ui.colored_label(theme::WARN, e);
        }
        ui.add_space(8.0);
        if app.ffmpeg_install.is_some() {
            install_progress(app, ui);
            ui.add_space(4.0);
            if ui.button("Hide").on_hover_text("Keep working; the download continues in the background").clicked() {
                close = true;
            }
        } else if app.ffmpeg_detecting {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Checking FFmpeg…");
            });
        } else {
            ui.horizontal(|ui| {
                if let Some(src) = &source {
                    let label = if app.ui.ffmpeg_install_error.is_some() { "Try Again" } else { "Download FFmpeg" };
                    if ui
                        .button(RichText::new(format!("{label} (≈{} MB)", src.approx_mb)).strong())
                        .clicked()
                    {
                        app.install_ffmpeg();
                    }
                }
                if ui.button("Locate ffmpeg…").clicked()
                    && let Some(p) = rfd::FileDialog::new().set_title("Locate ffmpeg").pick_file()
                {
                    app.settings.ffmpeg_path = Some(p);
                    app.settings.save(&app.paths);
                    app.detect_ffmpeg();
                }
                if ui.button("Not Now").clicked() {
                    close = true;
                }
            });
            ui.add_space(6.0);
            let note = match (&source, ffmpeg_install::install_dir()) {
                (Some(src), Some(dir)) => format!(
                    "Downloads a free GPL build of FFmpeg from {} into {}. Nothing is installed system-wide and no admin rights are needed.",
                    src.provider,
                    dir.display()
                ),
                _ => "Install FFmpeg with your package manager (e.g. `brew install ffmpeg`, `winget install Gyan.FFmpeg`, `sudo apt install ffmpeg`), then press Locate or restart the app.".to_string(),
            };
            ui.label(RichText::new(note).small().weak());
        }
    });
    if close || resp.should_close() && app.ffmpeg_install.is_none() {
        app.ui.show_ffmpeg_missing = false;
        app.pending_video = None;
    }
}
