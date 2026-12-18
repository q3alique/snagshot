use crate::capture::{capture_all_monitors, capture_primary_monitor, stitch::ScrollingStitcher};
use crate::document::Document;
use crate::library::LibraryManager;
use crate::ocr::extract_text_from_image;
use crate::render::compose_document;
use crate::settings::{AppSettings, ExportFormat, HotkeyPreset};
use crate::system::{
    active_window_title, copy_image_to_clipboard, copy_text_to_clipboard,
    paste_image_from_clipboard, restore_snagshot_window, set_windows_autostart, SystemAction,
    SystemIntegration,
};
use crate::ui::capture_overlay::{CaptureOverlayState, OverlayOutcome};
use crate::ui::editor::{EditorAction, EditorState};
use crate::ui::library_view::{LibraryAction, LibraryViewState};
use crate::ui::video_editor::{VideoEditorAction, VideoEditorState};
use crate::video::{export, RecordOptions, ScreenRecorder, VideoClip};
use egui::{Color32, Context, RichText, ViewportCommand};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
use uuid::Uuid;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ActiveView {
    Editor,
    Video,
    Library,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PendingCaptureMode {
    Region,
    Fullscreen,
    VideoRegion,
}

pub struct SnagShotApp {
    view: ActiveView,
    library: LibraryManager,
    active_doc: Option<Document>,
    editor: EditorState,
    library_view: LibraryViewState,
    overlay: Option<CaptureOverlayState>,
    system: SystemIntegration,
    initial_action: Option<SystemAction>,
    settings: AppSettings,
    show_settings: bool,
    status_msg: String,

    // Video recording & simple video editor
    recorder: Option<ScreenRecorder>,
    recording_countdown: Option<(Instant, Option<[u32; 4]>)>,
    active_video: Option<VideoClip>,
    video_editor: VideoEditorState,

    // Background capture channel (wakes window reliably after Visible(false))
    capture_tx: Sender<(PendingCaptureMode, anyhow::Result<crate::capture::CaptureResult>)>,
    capture_rx: Receiver<(PendingCaptureMode, anyhow::Result<crate::capture::CaptureResult>)>,

    // Scrolling / panoramic stitch session
    stitcher: ScrollingStitcher,
    scrolling_active: bool,
}

impl SnagShotApp {
    pub fn new(cc: &eframe::CreationContext<'_>, initial_action: Option<SystemAction>) -> Self {
        let settings = AppSettings::load();
        let library = LibraryManager::open().expect("Failed to initialize SnagShot library");
        let system = SystemIntegration::init(settings.region_hotkey, Some(cc.egui_ctx.clone()));

        // Automatically open the most recent image capture if library isn't empty
        let mut editor = EditorState::default();
        editor.auto_expand_canvas = settings.auto_expand_canvas;
        let active_doc = library
            .entries()
            .iter()
            .find(|e| !e.is_video)
            .and_then(|e| library.load_document(e.id).ok());
        if let Some(ref doc) = active_doc {
            editor.on_document_loaded(doc);
        }

        let (capture_tx, capture_rx) = mpsc::channel();
        let hk_label = settings.region_hotkey.label();

        Self {
            view: if active_doc.is_some() {
                ActiveView::Editor
            } else {
                ActiveView::Library
            },
            library,
            active_doc,
            editor,
            library_view: LibraryViewState::default(),
            overlay: None,
            system,
            initial_action,
            settings,
            show_settings: false,
            status_msg: format!("Ready — Press {hk_label} for Region Capture"),
            recorder: None,
            recording_countdown: None,
            active_video: None,
            video_editor: VideoEditorState::default(),
            capture_tx,
            capture_rx,
            stitcher: ScrollingStitcher::new(),
            scrolling_active: false,
        }
    }

    fn begin_recording_flow(&mut self, ctx: &Context, region: Option<[u32; 4]>) {
        if self.settings.video_countdown_321 {
            // Show compact floating 3-2-1 countdown pill at top-center
            restore_snagshot_window();
            ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
            ctx.send_viewport_cmd(ViewportCommand::Decorations(false));
            ctx.send_viewport_cmd(ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop));
            ctx.send_viewport_cmd(ViewportCommand::InnerSize(egui::vec2(260.0, 68.0)));
            ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(440.0, 24.0)));
            ctx.send_viewport_cmd(ViewportCommand::Visible(true));
            ctx.request_repaint();
            self.recording_countdown = Some((Instant::now() + Duration::from_secs(3), region));
        } else {
            self.start_recording(ctx, region);
        }
    }

    fn start_recording(&mut self, ctx: &Context, region: Option<[u32; 4]>) {
        // Shrink SnagShot into a compact floating AlwaysOnTop recording bar at top-center
        restore_snagshot_window();
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Decorations(false));
        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(egui::vec2(450.0, 48.0)));
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(340.0, 12.0)));
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.request_repaint();

        let opts = RecordOptions {
            fps: self.settings.video_fps,
            cursor_highlight: self.settings.video_cursor_highlight,
            click_ripples: self.settings.video_click_ripples,
        };
        self.recorder = Some(ScreenRecorder::start(region, opts));
        self.status_msg = "Recording screen...".to_string();
    }

    fn schedule_capture(&mut self, ctx: &Context, delay: Duration, mode: PendingCaptureMode) {
        // Move window off-screen instead of Visible(false) or Minimized(true),
        // keeping eframe's event loop alive on Windows while removing it from the screenshot.
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(-10000.0, -10000.0)));
        let tx = self.capture_tx.clone();
        let ctx_clone = ctx.clone();
        std::thread::spawn(move || {
            std::thread::sleep(delay);
            let source_app = active_window_title();
            let res = match mode {
                PendingCaptureMode::Region | PendingCaptureMode::VideoRegion => {
                    capture_primary_monitor(source_app)
                }
                PendingCaptureMode::Fullscreen => capture_all_monitors(source_app),
            };
            let _ = tx.send((mode, res));
            // Un-minimize via Win32 so the overlay/editor pops right to the front even if SnagShot was minimized
            restore_snagshot_window();
            ctx_clone.request_repaint();
        });
    }

    fn enter_overlay_window(&self, ctx: &Context, cap: &crate::capture::CaptureResult) {
        let ppp = ctx.pixels_per_point().max(1.0);
        let logical_w = cap.image.width() as f32 / ppp;
        let logical_h = cap.image.height() as f32 / ppp;
        let logical_x = cap.origin_x as f32 / ppp;
        let logical_y = cap.origin_y as f32 / ppp;

        restore_snagshot_window();
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::Decorations(false));
        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(egui::WindowLevel::AlwaysOnTop));
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(logical_x, logical_y)));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(egui::vec2(logical_w, logical_h)));
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        ctx.request_repaint();
    }

    fn exit_overlay_window(&self, ctx: &Context) {
        restore_snagshot_window();
        ctx.send_viewport_cmd(ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd(ViewportCommand::WindowLevel(egui::WindowLevel::Normal));
        ctx.send_viewport_cmd(ViewportCommand::Decorations(true));
        ctx.send_viewport_cmd(ViewportCommand::InnerSize(egui::vec2(1280.0, 820.0)));
        ctx.send_viewport_cmd(ViewportCommand::OuterPosition(egui::pos2(100.0, 80.0)));
        ctx.send_viewport_cmd(ViewportCommand::Visible(true));
        ctx.send_viewport_cmd(ViewportCommand::Focus);
        ctx.request_repaint();
    }

    fn handle_capture_result(
        &mut self,
        ctx: &Context,
        mode: PendingCaptureMode,
        res: anyhow::Result<crate::capture::CaptureResult>,
    ) {
        match (mode, res) {
            (PendingCaptureMode::Region, Ok(cap)) => {
                self.enter_overlay_window(ctx, &cap);
                self.overlay = Some(CaptureOverlayState::new(cap, false));
            }
            (PendingCaptureMode::VideoRegion, Ok(cap)) => {
                self.enter_overlay_window(ctx, &cap);
                self.overlay = Some(CaptureOverlayState::new(cap, true));
            }
            (PendingCaptureMode::Fullscreen, Ok(cap)) => {
                self.exit_overlay_window(ctx);
                self.open_new_capture(cap.image, cap.source_app);
            }
            (_, Err(e)) => {
                self.exit_overlay_window(ctx);
                self.status_msg = format!("Capture failed: {e}");
            }
        }
    }

    fn open_new_capture(&mut self, img: image::RgbaImage, source_app: String) {
        let mut doc = Document::from_capture(img, source_app);
        let id = doc.meta.id;
        if let Err(e) = self.library.save_document(&mut doc) {
            self.status_msg = format!("Captured (library save error: {e})");
        } else {
            self.library_view.invalidate_thumb(id);
            self.status_msg = "Captured and saved to Library".to_string();
        }
        self.editor.on_document_loaded(&doc);
        self.active_doc = Some(doc);
        self.view = ActiveView::Editor;
    }

    fn open_from_library(&mut self, id: Uuid) {
        match self.library.load_document(id) {
            Ok(doc) => {
                self.editor.on_document_loaded(&doc);
                self.active_doc = Some(doc);
                self.view = ActiveView::Editor;
                self.status_msg = "Loaded capture from Library".to_string();
            }
            Err(e) => {
                self.status_msg = format!("Failed to load capture: {e}");
            }
        }
    }

    fn save_active_to_library(&mut self) {
        if let Some(ref mut doc) = self.active_doc {
            let id = doc.meta.id;
            match self.library.save_document(doc) {
                Ok(()) => {
                    self.library_view.invalidate_thumb(id);
                    self.status_msg = "Saved changes to Library".to_string();
                }
                Err(e) => {
                    self.status_msg = format!("Library save failed: {e}");
                }
            }
        }
    }

    fn export_active_dialog(&mut self) {
        let Some(ref doc) = self.active_doc else {
            return;
        };
        let ext = self.settings.default_export_format.ext();
        if let Some(path) = rfd::FileDialog::new()
            .set_file_name(format!("{}.{ext}", doc.meta.title))
            .add_filter("PNG Image", &["png"])
            .add_filter("JPEG Image", &["jpg", "jpeg"])
            .add_filter("WebP Image", &["webp"])
            .add_filter("BMP Image", &["bmp"])
            .save_file()
        {
            let composed = compose_document(doc);
            match composed.save(&path) {
                Ok(()) => self.status_msg = format!("Exported to {}", path.display()),
                Err(e) => self.status_msg = format!("Export failed: {e}"),
            }
        }
    }
}

impl eframe::App for SnagShotApp {
    fn update(&mut self, ctx: &Context, _frame: &mut eframe::Frame) {
        // Keep polling hotkeys/tray & delayed timers smoothly
        ctx.request_repaint_after(Duration::from_millis(80));

        // 1. Poll global hotkeys, system tray, and Jump List IPC actions (plus any startup CLI action)
        let mut pending_actions = self.system.poll_actions();
        if let Some(init_act) = self.initial_action.take() {
            pending_actions.push(init_act);
        }
        for act in pending_actions {
            match act {
                SystemAction::CaptureRegion => {
                    self.schedule_capture(ctx, Duration::from_millis(220), PendingCaptureMode::Region);
                }
                SystemAction::CaptureFullscreen => {
                    self.schedule_capture(ctx, Duration::from_millis(220), PendingCaptureMode::Fullscreen);
                }
                SystemAction::CaptureDelayed3s => {
                    self.schedule_capture(ctx, Duration::from_secs(3), PendingCaptureMode::Region);
                }
                SystemAction::RecordRegion => {
                    self.schedule_capture(
                        ctx,
                        Duration::from_millis(220),
                        PendingCaptureMode::VideoRegion,
                    );
                }
                SystemAction::RecordScreen => {
                    self.begin_recording_flow(ctx, None);
                }
                SystemAction::ShowEditor => {
                    self.exit_overlay_window(ctx);
                    self.view = ActiveView::Editor;
                }
                SystemAction::ShowLibrary => {
                    self.exit_overlay_window(ctx);
                    self.view = ActiveView::Library;
                }
                SystemAction::Quit => {
                    ctx.send_viewport_cmd(ViewportCommand::Close);
                }
            }
        }

        // 2. Receive completed background captures
        while let Ok((mode, res)) = self.capture_rx.try_recv() {
            self.handle_capture_result(ctx, mode, res);
        }

        // 3. If Flameshot-style Capture Overlay is active, render it fullscreen
        if let Some(mut overlay) = self.overlay.take() {
            let outcome = overlay.show(ctx);
            match outcome {
                OverlayOutcome::None => {
                    self.overlay = Some(overlay);
                }
                OverlayOutcome::Cancel => {
                    self.exit_overlay_window(ctx);
                    self.status_msg = "Capture cancelled".to_string();
                }
                OverlayOutcome::Edit(x, y, w, h) => {
                    self.exit_overlay_window(ctx);
                    let cropped = overlay.cropped(x, y, w, h);
                    self.open_new_capture(cropped, overlay.capture.source_app);
                }
                OverlayOutcome::Copy(x, y, w, h) => {
                    self.exit_overlay_window(ctx);
                    let cropped = overlay.cropped(x, y, w, h);
                    match copy_image_to_clipboard(&cropped) {
                        Ok(()) => self.status_msg = "Region copied to clipboard".to_string(),
                        Err(e) => self.status_msg = format!("Clipboard error: {e}"),
                    }
                    self.open_new_capture(cropped, overlay.capture.source_app);
                }
                OverlayOutcome::Save(x, y, w, h) => {
                    self.exit_overlay_window(ctx);
                    let cropped = overlay.cropped(x, y, w, h);
                    if let Some(path) = rfd::FileDialog::new()
                        .set_file_name("capture.png")
                        .add_filter("PNG Image", &["png"])
                        .save_file()
                    {
                        let _ = cropped.save(&path);
                        self.status_msg = format!("Saved to {}", path.display());
                    }
                    self.open_new_capture(cropped, overlay.capture.source_app);
                }
                OverlayOutcome::StartRecord(x, y, w, h) => {
                    self.begin_recording_flow(ctx, Some([x, y, w, h]));
                }
            }
            return;
        }

        // 3a. If 3-2-1 Video Recording Countdown is active
        if let Some((start_at, region)) = self.recording_countdown {
            let now = Instant::now();
            if now >= start_at {
                self.recording_countdown = None;
                self.start_recording(ctx, region);
            } else {
                let rem = start_at.duration_since(now).as_secs() + 1;
                let mut cancel_cd = false;
                egui::CentralPanel::default()
                    .frame(
                        egui::Frame::NONE
                            .fill(Color32::from_rgb(15, 23, 42))
                            .inner_margin(egui::Margin::symmetric(14, 10)),
                    )
                    .show(ctx, |ui| {
                        ui.horizontal_centered(|ui| {
                            ui.label(
                                RichText::new(format!("Starting in {rem}..."))
                                    .strong()
                                    .size(22.0)
                                    .color(Color32::from_rgb(250, 204, 21)),
                            );
                            ui.add_space(12.0);
                            if ui.button("Cancel").clicked() {
                                cancel_cd = true;
                            }
                        });
                    });
                if cancel_cd {
                    self.recording_countdown = None;
                    self.exit_overlay_window(ctx);
                    self.status_msg = "Recording cancelled".to_string();
                }
                return;
            }
        }

        // 3b. If Video Recording is active, show compact floating recording control bar
        if let Some(ref rec) = self.recorder {
            let stats = rec.stats();
            let reg_info = rec.region;
            let mut stop_and_edit = false;
            let mut cancel_rec = false;
            let mut toggle_pause = false;

            egui::CentralPanel::default()
                .frame(
                    egui::Frame::NONE
                        .fill(Color32::from_rgb(15, 23, 42))
                        .inner_margin(egui::Margin::symmetric(10, 8)),
                )
                .show(ctx, |ui| {
                    ui.horizontal_centered(|ui| {
                        let secs = stats.elapsed_ms / 1000;
                        let dot_color = if stats.paused {
                            Color32::from_rgb(250, 204, 21)
                        } else {
                            Color32::from_rgb(239, 68, 68)
                        };
                        let label = if stats.paused { "PAUSED" } else { "REC" };
                        ui.label(RichText::new(label).strong().color(dot_color));
                        let dim_txt = if let Some([_, _, rw, rh]) = reg_info {
                            format!(" [{rw}x{rh}]")
                        } else {
                            String::new()
                        };
                        ui.label(
                            RichText::new(format!(
                                "{:02}:{:02} • {}f{}",
                                secs / 60,
                                secs % 60,
                                stats.frame_count,
                                dim_txt
                            ))
                            .monospace()
                            .color(Color32::WHITE),
                        );
                        ui.separator();
                        if ui
                            .button(if stats.paused { "Resume" } else { "Pause" })
                            .clicked()
                        {
                            toggle_pause = true;
                        }
                        if ui
                            .button(
                                RichText::new("Stop & Edit")
                                    .strong()
                                    .color(Color32::from_rgb(96, 165, 250)),
                            )
                            .clicked()
                        {
                            stop_and_edit = true;
                        }
                        if ui.button("Cancel").clicked() {
                            cancel_rec = true;
                        }
                    });
                });

            if toggle_pause {
                if let Some(ref rec) = self.recorder {
                    rec.toggle_pause();
                }
            }
            if stop_and_edit {
                if let Some(rec) = self.recorder.take() {
                    self.exit_overlay_window(ctx);
                    if let Some(clip) = rec.stop() {
                        let cid = clip.id;
                        let _ = self.library.save_video(&clip);
                        self.library_view.invalidate_thumb(cid);
                        self.video_editor.on_clip_loaded(&clip);
                        self.status_msg = format!(
                            "Recorded & saved {} frames ({}x{}) to Library",
                            clip.frames.len(),
                            clip.width,
                            clip.height
                        );
                        self.active_video = Some(clip);
                        self.view = ActiveView::Video;
                    } else {
                        self.status_msg = "Recording stopped (no frames captured)".to_string();
                    }
                }
            } else if cancel_rec {
                if let Some(rec) = self.recorder.take() {
                    let _ = rec.stop();
                    self.exit_overlay_window(ctx);
                    self.status_msg = "Recording cancelled".to_string();
                }
            }
            return;
        }

        // 4. Top Navigation & Capture Bar
        egui::TopBottomPanel::top("snagshot_top_bar").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(
                    RichText::new("SnagShot")
                        .strong()
                        .size(16.0)
                        .color(Color32::from_rgb(96, 165, 250)),
                );
                ui.separator();

                if ui.button("Capture Region").clicked() {
                    self.schedule_capture(ctx, Duration::from_millis(250), PendingCaptureMode::Region);
                }
                if ui.button("Fullscreen").clicked() {
                    self.schedule_capture(ctx, Duration::from_millis(250), PendingCaptureMode::Fullscreen);
                }
                if ui.button("Delay 3s").clicked() {
                    self.schedule_capture(ctx, Duration::from_secs(3), PendingCaptureMode::Region);
                }

                ui.separator();
                if ui
                    .button(
                        RichText::new("REC Region").color(Color32::from_rgb(248, 113, 113)),
                    )
                    .clicked()
                {
                    self.schedule_capture(
                        ctx,
                        Duration::from_millis(250),
                        PendingCaptureMode::VideoRegion,
                    );
                }
                if ui.button("REC Screen").clicked() {
                    self.begin_recording_flow(ctx, None);
                }

                // Scrolling / Panoramic Stitch controls
                if !self.scrolling_active {
                    if ui.button("Scrolling Capture").clicked() {
                        self.stitcher.clear();
                        self.scrolling_active = true;
                        self.status_msg = "Scrolling session started: scroll your target window and click 'Add Frame', then 'Finish Stitch'".to_string();
                    }
                } else {
                    if ui
                        .button(format!("+ Add Frame ({})", self.stitcher.frame_count()))
                        .clicked()
                    {
                        if let Ok(cap) = capture_primary_monitor(active_window_title()) {
                            self.stitcher.push_frame(cap.image);
                            self.status_msg = format!("Captured frame #{}", self.stitcher.frame_count());
                        }
                    }
                    if ui
                        .add_enabled(self.stitcher.frame_count() >= 1, egui::Button::new("Finish Stitch"))
                        .clicked()
                    {
                        if let Some(stitched) = self.stitcher.finish() {
                            self.open_new_capture(stitched, "Scrolling Capture".to_string());
                        }
                        self.stitcher.clear();
                        self.scrolling_active = false;
                    }
                    if ui.button("Cancel Stitch").clicked() {
                        self.stitcher.clear();
                        self.scrolling_active = false;
                    }
                }

                ui.separator();
                if ui
                    .selectable_label(self.view == ActiveView::Editor, "Image Editor")
                    .clicked()
                {
                    self.view = ActiveView::Editor;
                }
                if ui
                    .selectable_label(self.view == ActiveView::Video, "Video Editor")
                    .clicked()
                {
                    self.view = ActiveView::Video;
                }
                if ui
                    .selectable_label(self.view == ActiveView::Library, "Library")
                    .clicked()
                {
                    self.view = ActiveView::Library;
                }

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Settings").clicked() {
                        self.show_settings = !self.show_settings;
                    }
                    ui.label(RichText::new(&self.status_msg).size(11.5).color(Color32::GRAY));
                });
            });
            ui.add_space(4.0);
        });

        // 5. Render Active View (Editor or Library)
        match self.view {
            ActiveView::Editor => {
                if let Some(mut doc) = self.active_doc.take() {
                    let act = self.editor.show(ctx, &mut doc, &self.library);
                    self.active_doc = Some(doc);

                    match act {
                        EditorAction::None => {}
                        EditorAction::SaveToLibrary => self.save_active_to_library(),
                        EditorAction::CopyImage => {
                            if let Some(ref doc) = self.active_doc {
                                let composed = compose_document(doc);
                                match copy_image_to_clipboard(&composed) {
                                    Ok(()) => self.status_msg = "Copied flattened image to clipboard".to_string(),
                                    Err(e) => self.status_msg = format!("Clipboard error: {e}"),
                                }
                            }
                        }
                        EditorAction::ExportImage => self.export_active_dialog(),
                        EditorAction::RunOcr => {
                            if let Some(ref mut doc) = self.active_doc {
                                let composed = compose_document(doc);
                                match extract_text_from_image(&composed) {
                                    Ok(text) => {
                                        doc.meta.ocr_text = text.clone();
                                        doc.dirty = true;
                                        let _ = copy_text_to_clipboard(&text);
                                        self.status_msg = if text.trim().is_empty() {
                                            "OCR completed: no text detected".to_string()
                                        } else {
                                            "OCR text extracted and copied to clipboard".to_string()
                                        };
                                        self.save_active_to_library();
                                    }
                                    Err(e) => {
                                        self.status_msg = format!("OCR failed: {e}");
                                    }
                                }
                            }
                        }
                        EditorAction::CopyOcrText => {
                            if let Some(ref doc) = self.active_doc {
                                match copy_text_to_clipboard(&doc.meta.ocr_text) {
                                    Ok(()) => self.status_msg = "Copied OCR text to clipboard".to_string(),
                                    Err(e) => self.status_msg = format!("Clipboard error: {e}"),
                                }
                            }
                        }
                        EditorAction::OpenFromLibrary(id) => self.open_from_library(id),
                        EditorAction::PasteFromClipboard => match paste_image_from_clipboard() {
                            Ok(img) => self.open_new_capture(img, "Clipboard".to_string()),
                            Err(e) => self.status_msg = format!("Paste failed: {e}"),
                        },
                    }
                } else {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.centered_and_justified(|ui| {
                            ui.vertical_centered(|ui| {
                                ui.add_space(120.0);
                                ui.heading("No capture open in Editor");
                                ui.add_space(8.0);
                                ui.label("Take a screenshot with Capture Region (Ctrl+Shift+S), Fullscreen, or open one from the Library.");
                                ui.add_space(12.0);
                                if ui.button("Capture Region Now").clicked() {
                                    self.schedule_capture(ctx, Duration::from_millis(250), PendingCaptureMode::Region);
                                }
                            });
                        });
                    });
                }
            }
            ActiveView::Video => {
                if let Some(mut clip) = self.active_video.take() {
                    let act = self.video_editor.show(ctx, &mut clip);
                    match act {
                        VideoEditorAction::None => {}
                        VideoEditorAction::SaveToLibrary => {
                            let cid = clip.id;
                            match self.library.save_video(&clip) {
                                Ok(()) => {
                                    self.library_view.invalidate_thumb(cid);
                                    self.status_msg = "Saved video edits to Library".to_string();
                                }
                                Err(e) => {
                                    self.status_msg = format!("Video save failed: {e}");
                                }
                            }
                        }
                        VideoEditorAction::ExportMp4 => {
                            if let Some(path) = rfd::FileDialog::new()
                                .set_file_name(format!("{}.mp4", clip.title))
                                .add_filter("MP4 Video (H.264)", &["mp4"])
                                .save_file()
                            {
                                match export::export_mp4(&clip, &path) {
                                    Ok(()) => {
                                        self.status_msg =
                                            format!("Exported MP4 to {}", path.display());
                                    }
                                    Err(e) => {
                                        self.status_msg = format!("MP4 export failed: {e}");
                                    }
                                }
                            }
                        }
                        VideoEditorAction::ExportGif => {
                            if let Some(path) = rfd::FileDialog::new()
                                .set_file_name(format!("{}.gif", clip.title))
                                .add_filter("Animated GIF", &["gif"])
                                .save_file()
                            {
                                match export::export_gif(&clip, &path, 960) {
                                    Ok(()) => {
                                        self.status_msg =
                                            format!("Exported GIF to {}", path.display());
                                    }
                                    Err(e) => {
                                        self.status_msg = format!("GIF export failed: {e}");
                                    }
                                }
                            }
                        }
                        VideoEditorAction::SendFrameToImageEditor(img) => {
                            self.open_new_capture(img, clip.title.clone());
                        }
                    }
                    self.active_video = Some(clip);
                } else {
                    egui::CentralPanel::default().show(ctx, |ui| {
                        ui.centered_and_justified(|ui| {
                            ui.vertical_centered(|ui| {
                                ui.add_space(120.0);
                                ui.heading("No video recording loaded");
                                ui.add_space(8.0);
                                ui.label("Click ● Record Region or ● Record Screen in the top bar to capture a video, then trim, cut segments, adjust speed, and export MP4 or GIF.");
                                ui.add_space(12.0);
                                ui.horizontal(|ui| {
                                    ui.add_space(220.0);
                                    if ui.button("REC Region").clicked() {
                                        self.schedule_capture(
                                            ctx,
                                            Duration::from_millis(250),
                                            PendingCaptureMode::VideoRegion,
                                        );
                                    }
                                    if ui.button("REC Screen").clicked() {
                                        self.begin_recording_flow(ctx, None);
                                    }
                                });
                            });
                        });
                    });
                }
            }
            ActiveView::Library => {
                let act = self.library_view.show(ctx, &self.library);
                match act {
                    LibraryAction::None => {}
                    LibraryAction::OpenInEditor(id) => self.open_from_library(id),
                    LibraryAction::OpenVideoInEditor(id) => match self.library.load_video(id) {
                        Ok(clip) => {
                            self.video_editor.on_clip_loaded(&clip);
                            self.active_video = Some(clip);
                            self.view = ActiveView::Video;
                            self.status_msg = "Loaded video from Library".to_string();
                        }
                        Err(e) => {
                            self.status_msg = format!("Failed to load video: {e}");
                        }
                    },
                    LibraryAction::CombineImages(ids, layout) => {
                        match self.library.combine_images(&ids, layout, 20) {
                            Ok(combined) => {
                                self.library_view.selected_ids.clear();
                                self.open_new_capture(combined, "Combined Template".to_string());
                                self.status_msg =
                                    format!("Combined {} images into template", ids.len());
                            }
                            Err(e) => self.status_msg = format!("Combine failed: {e}"),
                        }
                    }
                    LibraryAction::CopyToClipboard(id) => {
                        if let Ok(doc) = self.library.load_document(id) {
                            let composed = compose_document(&doc);
                            match copy_image_to_clipboard(&composed) {
                                Ok(()) => self.status_msg = "Copied capture to clipboard".to_string(),
                                Err(e) => self.status_msg = format!("Clipboard error: {e}"),
                            }
                        }
                    }
                    LibraryAction::ToggleFavorite(id) => {
                        let _ = self.library.toggle_favorite(id);
                    }
                    LibraryAction::Delete(id) => {
                        if self.active_doc.as_ref().map(|d| d.meta.id) == Some(id) {
                            self.active_doc = None;
                        }
                        let _ = self.library.delete_entry(id);
                        self.library_view.invalidate_thumb(id);
                        self.status_msg = "Deleted capture from Library".to_string();
                    }
                    LibraryAction::BatchExport(ids) => {
                        if let Some(dir) = rfd::FileDialog::new().pick_folder() {
                            match self.library.batch_export_png(&ids, &dir) {
                                Ok(n) => {
                                    self.status_msg = format!("Batch exported {n} PNGs to {}", dir.display());
                                }
                                Err(e) => self.status_msg = format!("Batch export failed: {e}"),
                            }
                        }
                    }
                }
            }
        }

        // 6. Settings Modal Window
        if self.show_settings {
            let mut open = self.show_settings;
            let mut save_needed = false;
            let mut hotkey_changed = false;
            let mut autostart_changed = false;

            egui::Window::new("SnagShot Settings")
                .open(&mut open)
                .collapsible(false)
                .resizable(false)
                .default_width(360.0)
                .show(ctx, |ui| {
                    ui.label(RichText::new("Capture & Hotkeys").strong());
                    ui.horizontal(|ui| {
                        ui.label("Region Hotkey:");
                        egui::ComboBox::from_id_salt("settings_hk")
                            .selected_text(self.settings.region_hotkey.label())
                            .show_ui(ui, |ui| {
                                for preset in HotkeyPreset::all() {
                                    if ui
                                        .selectable_value(
                                            &mut self.settings.region_hotkey,
                                            *preset,
                                            preset.label(),
                                        )
                                        .changed()
                                    {
                                        hotkey_changed = true;
                                        save_needed = true;
                                    }
                                }
                            });
                    });

                    ui.horizontal(|ui| {
                        ui.label("Default Export Format:");
                        for fmt in [ExportFormat::Png, ExportFormat::Jpeg, ExportFormat::Webp] {
                            if ui
                                .selectable_value(
                                    &mut self.settings.default_export_format,
                                    fmt,
                                    fmt.label(),
                                )
                                .changed()
                            {
                                save_needed = true;
                            }
                        }
                    });

                    if ui
                        .checkbox(
                            &mut self.settings.auto_expand_canvas,
                            "Auto-expand canvas when annotations go outside image",
                        )
                        .changed()
                    {
                        self.editor.auto_expand_canvas = self.settings.auto_expand_canvas;
                        self.editor.mark_preview_dirty();
                        save_needed = true;
                    }

                    if ui
                        .checkbox(
                            &mut self.settings.auto_start_windows,
                            "Launch SnagShot automatically on Windows login",
                        )
                        .changed()
                    {
                        autostart_changed = true;
                        save_needed = true;
                    }

                    ui.separator();
                    ui.label(RichText::new("Video Recording").strong());
                    ui.horizontal(|ui| {
                        ui.label("Frame Rate:");
                        for fps in [15u32, 24, 30, 60] {
                            if ui
                                .selectable_value(&mut self.settings.video_fps, fps, format!("{fps} fps"))
                                .changed()
                            {
                                save_needed = true;
                            }
                        }
                    });
                    if ui
                        .checkbox(
                            &mut self.settings.video_countdown_321,
                            "Show 3-2-1 countdown before recording",
                        )
                        .changed()
                    {
                        save_needed = true;
                    }
                    if ui
                        .checkbox(
                            &mut self.settings.video_cursor_highlight,
                            "Highlight mouse cursor in recorded video",
                        )
                        .changed()
                    {
                        save_needed = true;
                    }
                    if ui
                        .checkbox(
                            &mut self.settings.video_click_ripples,
                            "Show click ripple animation in recorded video",
                        )
                        .changed()
                    {
                        save_needed = true;
                    }
                });

            self.show_settings = open;
            if hotkey_changed {
                self.system =
                    SystemIntegration::init(self.settings.region_hotkey, Some(ctx.clone()));
                self.status_msg = format!(
                    "Region hotkey updated to {}",
                    self.settings.region_hotkey.label()
                );
            }
            if autostart_changed {
                match set_windows_autostart(self.settings.auto_start_windows) {
                    Ok(()) => {
                        self.status_msg = if self.settings.auto_start_windows {
                            "Enabled Windows auto-start".to_string()
                        } else {
                            "Disabled Windows auto-start".to_string()
                        };
                    }
                    Err(e) => self.status_msg = format!("Auto-start error: {e}"),
                }
            }
            if save_needed {
                self.settings.save();
            }
        }
    }
}
