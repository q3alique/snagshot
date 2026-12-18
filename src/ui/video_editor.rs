use crate::ui::rgba_to_texture;
use crate::video::VideoClip;
use egui::{Color32, Context, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, Vec2};
use image::RgbaImage;
use std::time::Instant;

#[derive(Debug, Clone)]
pub enum VideoEditorAction {
    None,
    SaveToLibrary,
    ExportMp4,
    ExportGif,
    SendFrameToImageEditor(RgbaImage),
}

pub struct VideoEditorState {
    pub playhead_raw_ms: u64,
    pub playing: bool,
    pub looping: bool,
    pub cut_in_ms: Option<u64>,
    pub cut_out_ms: Option<u64>,

    last_tick: Option<Instant>,
    cached_frame_idx: Option<usize>,
    frame_tex: Option<TextureHandle>,
}

impl Default for VideoEditorState {
    fn default() -> Self {
        Self {
            playhead_raw_ms: 0,
            playing: false,
            looping: true,
            cut_in_ms: None,
            cut_out_ms: None,
            last_tick: None,
            cached_frame_idx: None,
            frame_tex: None,
        }
    }
}

impl VideoEditorState {
    pub fn on_clip_loaded(&mut self, clip: &VideoClip) {
        self.playhead_raw_ms = clip.trim_start_ms;
        self.playing = false;
        self.cut_in_ms = None;
        self.cut_out_ms = None;
        self.last_tick = None;
        self.cached_frame_idx = None;
        self.frame_tex = None;
    }

    pub fn show(&mut self, ctx: &Context, clip: &mut VideoClip) -> VideoEditorAction {
        let mut action = VideoEditorAction::None;
        let raw_total = clip.raw_duration_ms().max(1);

        // Spacebar toggles Play/Pause when not typing
        if !ctx.wants_keyboard_input() && ctx.input(|i| i.key_pressed(egui::Key::Space)) {
            self.playing = !self.playing;
            self.last_tick = Some(Instant::now());
        }

        // Advance playback respecting speed, trim bounds, and cut ranges
        if self.playing {
            ctx.request_repaint();
            let now = Instant::now();
            if let Some(prev) = self.last_tick {
                let dt_ms = (now.duration_since(prev).as_secs_f64() * 1000.0 * clip.speed as f64)
                    .round() as u64;
                if dt_ms > 0 {
                    let mut next = self.playhead_raw_ms + dt_ms;
                    // Jump cleanly over any cut-out segment
                    for cut in &clip.cuts {
                        if next >= cut.start_ms && next <= cut.end_ms {
                            next = cut.end_ms + 1;
                        }
                    }
                    if next > clip.trim_end_ms {
                        if self.looping {
                            next = clip.trim_start_ms;
                        } else {
                            next = clip.trim_end_ms;
                            self.playing = false;
                        }
                    }
                    self.playhead_raw_ms = next;
                    self.last_tick = Some(now);
                }
            } else {
                self.last_tick = Some(now);
            }
        } else {
            self.last_tick = None;
        }

        // Decode & upload current frame only when frame index changes
        let cur_idx = clip.frame_index_at_raw_ms(self.playhead_raw_ms).unwrap_or(0);
        if self.cached_frame_idx != Some(cur_idx) || self.frame_tex.is_none() {
            if let Ok(rgba) = clip.decode_frame(cur_idx) {
                self.frame_tex = Some(rgba_to_texture(ctx, "video_preview_frame", &rgba));
                self.cached_frame_idx = Some(cur_idx);
            }
        }

        // Right Inspector: Speed, Trim/Cut list, Export
        egui::SidePanel::right("video_inspector_panel")
            .resizable(true)
            .default_width(270.0)
            .min_width(230.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    ui.add_space(4.0);
                    ui.label(RichText::new("Video Export").strong().size(14.0));
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Save to Library").clicked() {
                            action = VideoEditorAction::SaveToLibrary;
                        }
                        if ui.button("Export MP4 (H.264)").clicked() {
                            action = VideoEditorAction::ExportMp4;
                        }
                        if ui.button("Export GIF").clicked() {
                            action = VideoEditorAction::ExportGif;
                        }
                    });
                    if ui.button("Send Frame to Image Editor").clicked() {
                        if let Ok(img) = clip.decode_frame(cur_idx) {
                            action = VideoEditorAction::SendFrameToImageEditor(img);
                        }
                    }

                    ui.separator();

                    // Playback Speed
                    ui.label(RichText::new("Playback Speed").strong());
                    ui.horizontal_wrapped(|ui| {
                        for spd in [0.5_f32, 1.0, 1.5, 2.0, 3.0, 4.0] {
                            let selected = (clip.speed - spd).abs() < 0.01;
                            if ui.selectable_label(selected, format!("{spd}x")).clicked() {
                                clip.speed = spd;
                            }
                        }
                    });
                    ui.add(
                        egui::Slider::new(&mut clip.speed, 0.25..=4.0)
                            .step_by(0.05)
                            .suffix("x")
                            .text("Speed"),
                    );

                    ui.separator();

                    // Trim & Cut Tools
                    ui.label(RichText::new("Trim & Cut Out").strong());
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button("Set Trim Start").clicked() {
                            clip.trim_start_ms = self.playhead_raw_ms.min(clip.trim_end_ms);
                        }
                        if ui.small_button("Set Trim End").clicked() {
                            clip.trim_end_ms = self.playhead_raw_ms.max(clip.trim_start_ms);
                        }
                    });
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.small_button("Mark Cut In").clicked() {
                            self.cut_in_ms = Some(self.playhead_raw_ms);
                        }
                        if ui.small_button("Mark Cut Out").clicked() {
                            self.cut_out_ms = Some(self.playhead_raw_ms);
                        }
                        let can_cut = self.cut_in_ms.is_some() && self.cut_out_ms.is_some();
                        if ui
                            .add_enabled(can_cut, egui::Button::new("Cut Selection").small())
                            .clicked()
                        {
                            if let (Some(a), Some(b)) = (self.cut_in_ms.take(), self.cut_out_ms.take()) {
                                clip.add_cut(a, b);
                            }
                        }
                    });

                    if let (Some(a), Some(b)) = (self.cut_in_ms, self.cut_out_ms) {
                        ui.label(
                            RichText::new(format!(
                                "Pending cut: {} -> {}",
                                fmt_ms(a.min(b)),
                                fmt_ms(a.max(b))
                            ))
                            .size(11.5)
                            .color(Color32::from_rgb(250, 204, 21)),
                        );
                    }

                    if !clip.cuts.is_empty() {
                        ui.add_space(4.0);
                        ui.label(RichText::new("Cut Segments:").size(12.0).color(Color32::GRAY));
                        let mut remove_idx = None;
                        for (i, c) in clip.cuts.iter().enumerate() {
                            ui.horizontal(|ui| {
                                ui.label(
                                    RichText::new(format!(
                                        "{} – {}",
                                        fmt_ms(c.start_ms),
                                        fmt_ms(c.end_ms)
                                    ))
                                    .size(11.5),
                                );
                                if ui.small_button("×").clicked() {
                                    remove_idx = Some(i);
                                }
                            });
                        }
                        if let Some(i) = remove_idx {
                            clip.cuts.remove(i);
                        }
                    }

                    ui.add_space(6.0);
                    if ui.button("Reset Trim, Cuts & Speed").clicked() {
                        clip.reset_edits();
                        self.cut_in_ms = None;
                        self.cut_out_ms = None;
                    }

                    ui.separator();

                    // Clip Summary
                    let edited_ms = clip.edited_duration_ms();
                    ui.label(RichText::new("Clip Details").strong());
                    ui.label(format!("Resolution: {} × {}", clip.width, clip.height));
                    ui.label(format!("Frames: {} ({} fps)", clip.frames.len(), clip.fps));
                    ui.label(format!("Original: {}", fmt_ms(raw_total)));
                    ui.label(
                        RichText::new(format!("Edited Output: {} ({:.2}x)", fmt_ms(edited_ms), clip.speed))
                            .strong()
                            .color(Color32::from_rgb(96, 165, 250)),
                    );
                });
            });

        // Bottom Timeline Scrubber Panel
        egui::TopBottomPanel::bottom("video_timeline_panel")
            .exact_height(98.0)
            .show(ctx, |ui| {
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    let play_label = if self.playing { "Pause" } else { "Play" };
                    if ui.button(play_label).clicked() {
                        self.playing = !self.playing;
                        self.last_tick = Some(Instant::now());
                    }
                    if ui.small_button("< Frame").clicked() {
                        self.playing = false;
                        let prev = cur_idx.saturating_sub(1);
                        if let Some(f) = clip.frames.get(prev) {
                            self.playhead_raw_ms = f.timestamp_ms;
                        }
                    }
                    if ui.small_button("Frame >").clicked() {
                        self.playing = false;
                        let next = (cur_idx + 1).min(clip.frames.len().saturating_sub(1));
                        if let Some(f) = clip.frames.get(next) {
                            self.playhead_raw_ms = f.timestamp_ms;
                        }
                    }
                    ui.checkbox(&mut self.looping, "Loop");
                    ui.separator();
                    ui.label(
                        RichText::new(format!(
                            "{} / {}",
                            fmt_ms(self.playhead_raw_ms),
                            fmt_ms(raw_total)
                        ))
                        .monospace(),
                    );
                });

                ui.add_space(6.0);

                // Custom Interactive Timeline Bar
                let desired = Vec2::new(ui.available_width().max(100.0), 40.0);
                let (bar_rect, resp) = ui.allocate_exact_size(desired, Sense::click_and_drag());
                let painter = ui.painter();

                // Background track
                painter.rect_filled(bar_rect, 4.0, Color32::from_rgb(30, 41, 59));
                painter.rect_stroke(
                    bar_rect,
                    4.0,
                    Stroke::new(1.0, Color32::from_rgb(71, 85, 105)),
                    StrokeKind::Inside,
                );

                let ms_to_x = |ms: u64| -> f32 {
                    let frac = (ms as f32 / raw_total as f32).clamp(0.0, 1.0);
                    bar_rect.min.x + frac * bar_rect.width()
                };

                // Active kept range highlight
                let keep_x0 = ms_to_x(clip.trim_start_ms);
                let keep_x1 = ms_to_x(clip.trim_end_ms);
                painter.rect_filled(
                    Rect::from_min_max(
                        Pos2::new(keep_x0, bar_rect.min.y + 2.0),
                        Pos2::new(keep_x1, bar_rect.max.y - 2.0),
                    ),
                    2.0,
                    Color32::from_rgba_unmultiplied(59, 130, 246, 95),
                );

                // Red cut-out segments
                for cut in &clip.cuts {
                    let cx0 = ms_to_x(cut.start_ms);
                    let cx1 = ms_to_x(cut.end_ms);
                    painter.rect_filled(
                        Rect::from_min_max(
                            Pos2::new(cx0, bar_rect.min.y + 2.0),
                            Pos2::new(cx1, bar_rect.max.y - 2.0),
                        ),
                        1.0,
                        Color32::from_rgba_unmultiplied(239, 68, 68, 175),
                    );
                }

                // Pending cut selection marker
                if let Some(a) = self.cut_in_ms {
                    let ax = ms_to_x(a);
                    painter.line_segment(
                        [Pos2::new(ax, bar_rect.min.y), Pos2::new(ax, bar_rect.max.y)],
                        Stroke::new(2.0, Color32::from_rgb(250, 204, 21)),
                    );
                    if let Some(b) = self.cut_out_ms {
                        let bx = ms_to_x(b);
                        painter.rect_filled(
                            Rect::from_min_max(
                                Pos2::new(ax.min(bx), bar_rect.min.y + 4.0),
                                Pos2::new(ax.max(bx), bar_rect.max.y - 4.0),
                            ),
                            1.0,
                            Color32::from_rgba_unmultiplied(250, 204, 21, 90),
                        );
                    }
                }

                // Playhead needle
                let px = ms_to_x(self.playhead_raw_ms);
                painter.line_segment(
                    [Pos2::new(px, bar_rect.min.y), Pos2::new(px, bar_rect.max.y)],
                    Stroke::new(2.5, Color32::WHITE),
                );
                painter.circle_filled(Pos2::new(px, bar_rect.min.y + 5.0), 4.5, Color32::WHITE);

                // Scrubbing on click/drag
                if resp.clicked() || resp.dragged() {
                    if let Some(pos) = resp.interact_pointer_pos() {
                        let frac = ((pos.x - bar_rect.min.x) / bar_rect.width().max(1.0)).clamp(0.0, 1.0);
                        self.playhead_raw_ms = (frac * raw_total as f32).round() as u64;
                        self.playing = false;
                    }
                }
            });

        // Central Video Preview Canvas
        egui::CentralPanel::default().show(ctx, |ui| {
            let rect = ui.max_rect();
            ui.painter()
                .rect_filled(rect, 0.0, Color32::from_rgb(18, 22, 30));

            if let Some(ref tex) = self.frame_tex {
                let ts = tex.size_vec2();
                let scale = ((rect.width() - 32.0) / ts.x.max(1.0))
                    .min((rect.height() - 32.0) / ts.y.max(1.0))
                    .min(1.0);
                let draw_rect = Rect::from_center_size(rect.center(), ts * scale);
                ui.painter().image(
                    tex.id(),
                    draw_rect,
                    Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                    Color32::WHITE,
                );
                ui.painter().rect_stroke(
                    draw_rect,
                    0.0,
                    Stroke::new(1.0, Color32::from_rgb(71, 85, 105)),
                    StrokeKind::Outside,
                );
            }
        });

        action
    }
}

fn fmt_ms(ms: u64) -> String {
    let total_sec = ms / 1000;
    let mins = total_sec / 60;
    let secs = total_sec % 60;
    let tenths = (ms % 1000) / 100;
    format!("{mins:02}:{secs:02}.{tenths}")
}
