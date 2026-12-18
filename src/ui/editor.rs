use crate::document::{
    Annotation, AnnotationShape, AnnotationStyle, CutOutAxis, Document, LineStyle, StampKind,
    ToolKind,
};
use crate::library::LibraryManager;
use crate::render::compose_document_with_padding;
use crate::ui::{icons, rgba_to_texture};
use egui::{
    Color32, Context, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, TextureHandle, Vec2,
};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub enum EditorAction {
    None,
    SaveToLibrary,
    CopyImage,
    ExportImage,
    RunOcr,
    CopyOcrText,
    OpenFromLibrary(Uuid),
    PasteFromClipboard,
}

pub struct EditorState {
    pub active_tool: ToolKind,
    pub style: AnnotationStyle,
    pub use_fill: bool,
    pub fill_rgba: [u8; 4],
    pub text_input: String,
    pub selected_id: Option<Uuid>,
    pub zoom: f32,
    pub pan: Vec2,
    pub new_tag_input: String,
    pub resize_w_input: String,
    pub resize_h_input: String,

    preview_tex: Option<TextureHandle>,
    preview_dirty: bool,
    preview_pad: [f32; 2],
    pub auto_expand_canvas: bool,
    inline_edit_id: Option<Uuid>,

    // Active drag state
    drag_start_img: Option<[f32; 2]>,
    drag_curr_img: Option<[f32; 2]>,
    freehand_pts: Vec<[f32; 2]>,
    dragging_selection: bool,
    dragging_handle: Option<usize>,
    last_drag_img: Option<[f32; 2]>,
}

impl Default for EditorState {
    fn default() -> Self {
        Self {
            active_tool: ToolKind::Arrow,
            style: AnnotationStyle::default(),
            use_fill: false,
            fill_rgba: [254, 240, 138, 220],
            text_input: "Note".to_string(),
            selected_id: None,
            zoom: 1.0,
            pan: Vec2::ZERO,
            new_tag_input: String::new(),
            resize_w_input: String::new(),
            resize_h_input: String::new(),
            preview_tex: None,
            preview_dirty: true,
            preview_pad: [0.0, 0.0],
            auto_expand_canvas: true,
            inline_edit_id: None,
            drag_start_img: None,
            drag_curr_img: None,
            freehand_pts: Vec::new(),
            dragging_selection: false,
            dragging_handle: None,
            last_drag_img: None,
        }
    }
}

impl EditorState {
    #[allow(dead_code)]
    pub fn mark_preview_dirty(&mut self) {
        self.preview_dirty = true;
    }

    pub fn on_document_loaded(&mut self, doc: &Document) {
        self.selected_id = None;
        self.pan = Vec2::ZERO;
        self.zoom = 1.0;
        self.resize_w_input = doc.base_image.width().to_string();
        self.resize_h_input = doc.base_image.height().to_string();
        self.preview_dirty = true;
    }

    pub fn show(
        &mut self,
        ctx: &Context,
        doc: &mut Document,
        library: &LibraryManager,
    ) -> EditorAction {
        let mut action = EditorAction::None;

        // Keyboard shortcuts: Ctrl+Z, Ctrl+Y, Delete, Ctrl+C, Ctrl+S
        let wants_kb = ctx.wants_keyboard_input();
        let (undo_pressed, redo_pressed, copy_pressed, save_pressed, del_pressed) = ctx.input(|i| {
            (
                i.modifiers.ctrl && i.key_pressed(egui::Key::Z),
                i.modifiers.ctrl && i.key_pressed(egui::Key::Y),
                !wants_kb && i.modifiers.ctrl && i.key_pressed(egui::Key::C),
                i.modifiers.ctrl && i.key_pressed(egui::Key::S),
                !wants_kb
                    && (i.key_pressed(egui::Key::Delete) || i.key_pressed(egui::Key::Backspace)),
            )
        });

        if undo_pressed && doc.undo() {
            self.preview_dirty = true;
        }
        if redo_pressed && doc.redo() {
            self.preview_dirty = true;
        }
        if copy_pressed {
            action = EditorAction::CopyImage;
        }
        if save_pressed {
            action = EditorAction::SaveToLibrary;
        }
        if del_pressed {
            if let Some(sel) = self.selected_id.take() {
                doc.push_undo_checkpoint();
                doc.meta.annotations.retain(|a| a.id != sel);
                self.preview_dirty = true;
            }
        }

        // Single-key tool shortcuts (when not typing in a text field)
        if !wants_kb {
            let shortcut_tool = ctx.input(|i| {
                if i.modifiers.ctrl || i.modifiers.alt {
                    return None;
                }
                if i.key_pressed(egui::Key::V) { Some(ToolKind::Select) }
                else if i.key_pressed(egui::Key::H) { Some(ToolKind::Pan) }
                else if i.key_pressed(egui::Key::A) { Some(ToolKind::Arrow) }
                else if i.key_pressed(egui::Key::L) { Some(ToolKind::Line) }
                else if i.key_pressed(egui::Key::R) { Some(ToolKind::Rectangle) }
                else if i.key_pressed(egui::Key::E) { Some(ToolKind::Ellipse) }
                else if i.key_pressed(egui::Key::Q) { Some(ToolKind::Callout) }
                else if i.key_pressed(egui::Key::T) { Some(ToolKind::Text) }
                else if i.key_pressed(egui::Key::S) { Some(ToolKind::Step) }
                else if i.key_pressed(egui::Key::M) { Some(ToolKind::Highlighter) }
                else if i.key_pressed(egui::Key::P) { Some(ToolKind::Freehand) }
                else if i.key_pressed(egui::Key::B) { Some(ToolKind::Blur) }
                else if i.key_pressed(egui::Key::X) { Some(ToolKind::Pixelate) }
                else if i.key_pressed(egui::Key::O) { Some(ToolKind::Spotlight) }
                else if i.key_pressed(egui::Key::K) { Some(ToolKind::Stamp) }
                else if i.key_pressed(egui::Key::U) { Some(ToolKind::CutOut) }
                else if i.key_pressed(egui::Key::F) { Some(ToolKind::MagicFill) }
                else if i.key_pressed(egui::Key::C) { Some(ToolKind::Crop) }
                else { None }
            });
            if let Some(t) = shortcut_tool {
                self.active_tool = t;
            }
        }

        // Refresh composited preview texture when needed
        if self.preview_dirty || self.preview_tex.is_none() {
            let (composed, pad) = compose_document_with_padding(doc, self.auto_expand_canvas);
            self.preview_pad = pad;
            self.preview_tex = Some(rgba_to_texture(ctx, "editor_canvas_preview", &composed));
            self.preview_dirty = false;
        }

        // Left Tool Palette (Icon Grid with hover tooltips)
        egui::SidePanel::left("editor_tools_panel")
            .resizable(false)
            .exact_width(88.0)
            .show(ctx, |ui| {
                ui.add_space(6.0);
                ui.vertical_centered(|ui| {
                    ui.label(RichText::new("TOOLS").strong().size(10.5).color(Color32::GRAY));
                });
                ui.separator();

                let tools = [
                    ToolKind::Select,
                    ToolKind::Pan,
                    ToolKind::Arrow,
                    ToolKind::Line,
                    ToolKind::Rectangle,
                    ToolKind::Ellipse,
                    ToolKind::Callout,
                    ToolKind::Text,
                    ToolKind::Step,
                    ToolKind::Highlighter,
                    ToolKind::Freehand,
                    ToolKind::Blur,
                    ToolKind::Pixelate,
                    ToolKind::Spotlight,
                    ToolKind::Stamp,
                    ToolKind::CutOut,
                    ToolKind::MagicFill,
                    ToolKind::Crop,
                ];

                egui::ScrollArea::vertical().show(ui, |ui| {
                    egui::Grid::new("tool_icons_grid")
                        .num_columns(2)
                        .spacing(Vec2::splat(6.0))
                        .show(ui, |ui| {
                            for (idx, tool) in tools.iter().copied().enumerate() {
                                let selected = self.active_tool == tool;
                                let (rect, resp) =
                                    ui.allocate_exact_size(Vec2::splat(34.0), Sense::click());
                                let bg = if selected {
                                    Color32::from_rgb(59, 130, 246)
                                } else if resp.hovered() {
                                    Color32::from_rgb(51, 65, 85)
                                } else {
                                    Color32::from_rgb(30, 41, 59)
                                };
                                let border = if selected {
                                    Stroke::new(1.5, Color32::from_rgb(147, 197, 253))
                                } else {
                                    Stroke::new(1.0, Color32::from_rgb(71, 85, 105))
                                };
                                let fg = if selected {
                                    Color32::WHITE
                                } else {
                                    Color32::from_rgb(226, 232, 240)
                                };

                                ui.painter().rect_filled(rect, 5.0, bg);
                                ui.painter()
                                    .rect_stroke(rect, 5.0, border, StrokeKind::Inside);
                                icons::draw_tool_icon(ui.painter(), rect, tool, fg);

                                let clicked = resp.on_hover_text(tool.label()).clicked();
                                if clicked {
                                    self.active_tool = tool;
                                    if tool == ToolKind::Highlighter {
                                        self.style.stroke_color = [250, 204, 21, 255];
                                    }
                                }

                                if idx % 2 == 1 {
                                    ui.end_row();
                                }
                            }
                        });
                });
            });

        // Right Inspector Panel (Properties, Effects, Metadata, OCR)
        egui::SidePanel::right("editor_inspector_panel")
            .resizable(true)
            .default_width(270.0)
            .min_width(230.0)
            .show(ctx, |ui| {
                egui::ScrollArea::vertical().show(ui, |ui| {
                    // --- Quick Export & Document Actions ---
                    ui.add_space(4.0);
                    ui.horizontal_wrapped(|ui| {
                        if ui.button("Copy Image").clicked() {
                            action = EditorAction::CopyImage;
                        }
                        if ui.button("Export As...").clicked() {
                            action = EditorAction::ExportImage;
                        }
                        if ui.button("Save Library").clicked() {
                            action = EditorAction::SaveToLibrary;
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        if ui
                            .add_enabled(doc.history.can_undo(), egui::Button::new("Undo"))
                            .clicked()
                            && doc.undo()
                        {
                            self.preview_dirty = true;
                        }
                        if ui
                            .add_enabled(doc.history.can_redo(), egui::Button::new("Redo"))
                            .clicked()
                            && doc.redo()
                        {
                            self.preview_dirty = true;
                        }
                        if ui.button("Grab Text (OCR)").clicked() {
                            action = EditorAction::RunOcr;
                        }
                        if ui.button("Paste").clicked() {
                            action = EditorAction::PasteFromClipboard;
                        }
                    });

                    ui.separator();

                    // --- Tool Properties ---
                    egui::CollapsingHeader::new(RichText::new("Tool Style").strong())
                        .default_open(true)
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label("Color:");
                                let mut c = Color32::from_rgba_unmultiplied(
                                    self.style.stroke_color[0],
                                    self.style.stroke_color[1],
                                    self.style.stroke_color[2],
                                    self.style.stroke_color[3],
                                );
                                if ui.color_edit_button_srgba(&mut c).changed() {
                                    self.style.stroke_color = [c.r(), c.g(), c.b(), c.a()];
                                }
                            });

                            // Quick Snagit-style color swatches
                            ui.horizontal_wrapped(|ui| {
                                let swatches: [[u8; 4]; 8] = [
                                    [239, 68, 68, 255],
                                    [249, 115, 22, 255],
                                    [250, 204, 21, 255],
                                    [34, 197, 94, 255],
                                    [59, 130, 246, 255],
                                    [168, 85, 247, 255],
                                    [15, 23, 42, 255],
                                    [255, 255, 255, 255],
                                ];
                                for sw in swatches {
                                    let col = Color32::from_rgba_unmultiplied(sw[0], sw[1], sw[2], sw[3]);
                                    let (r, resp) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
                                    ui.painter().rect_filled(r, 3.0, col);
                                    ui.painter().rect_stroke(r, 3.0, Stroke::new(1.0, Color32::GRAY), StrokeKind::Inside);
                                    if resp.clicked() {
                                        self.style.stroke_color = sw;
                                    }
                                }
                            });

                            ui.horizontal(|ui| {
                                ui.checkbox(&mut self.use_fill, "Fill");
                                if self.use_fill {
                                    let mut fc = Color32::from_rgba_unmultiplied(
                                        self.fill_rgba[0],
                                        self.fill_rgba[1],
                                        self.fill_rgba[2],
                                        self.fill_rgba[3],
                                    );
                                    if ui.color_edit_button_srgba(&mut fc).changed() {
                                        self.fill_rgba = [fc.r(), fc.g(), fc.b(), fc.a()];
                                    }
                                }
                            });
                            self.style.fill_color = if self.use_fill {
                                Some(self.fill_rgba)
                            } else {
                                None
                            };

                            ui.add(
                                egui::Slider::new(&mut self.style.stroke_width, 1.0..=24.0)
                                    .text("Width"),
                            );
                            ui.add(
                                egui::Slider::new(&mut self.style.font_size, 10.0..=72.0)
                                    .text("Font"),
                            );
                            ui.add(
                                egui::Slider::new(&mut self.style.opacity, 0.1..=1.0)
                                    .text("Opacity"),
                            );

                            // Line Style (Solid / Dashed / Dotted) + Arrow/Rect extras
                            ui.horizontal(|ui| {
                                ui.label("Line:");
                                for ls in [LineStyle::Solid, LineStyle::Dashed, LineStyle::Dotted] {
                                    ui.selectable_value(&mut self.style.line_style, ls, ls.label());
                                }
                            });
                            if self.active_tool == ToolKind::Arrow {
                                ui.checkbox(&mut self.style.double_headed, "Double-Headed Arrow");
                            }
                            if matches!(self.active_tool, ToolKind::Rectangle | ToolKind::Callout) {
                                ui.add(
                                    egui::Slider::new(&mut self.style.corner_radius, 0.0..=32.0)
                                        .text("Corner"),
                                );
                            }

                            // Quick Styles (Snagit-style presets)
                            ui.separator();
                            ui.label(RichText::new("Quick Styles:").size(11.5).color(Color32::GRAY));
                            ui.horizontal_wrapped(|ui| {
                                if ui.small_button("Red Bold").clicked() {
                                    self.style.stroke_color = [239, 68, 68, 255];
                                    self.style.stroke_width = 5.0;
                                    self.style.line_style = LineStyle::Solid;
                                    self.style.double_headed = false;
                                }
                                if ui.small_button("Blue Dash").clicked() {
                                    self.style.stroke_color = [59, 130, 246, 255];
                                    self.style.stroke_width = 3.5;
                                    self.style.line_style = LineStyle::Dashed;
                                    self.style.corner_radius = 8.0;
                                }
                                if ui.small_button("Green Box").clicked() {
                                    self.style.stroke_color = [34, 197, 94, 255];
                                    self.style.stroke_width = 3.0;
                                    self.use_fill = true;
                                    self.fill_rgba = [220, 252, 231, 180];
                                    self.style.corner_radius = 10.0;
                                }
                                if ui.small_button("Purple <->").clicked() {
                                    self.style.stroke_color = [168, 85, 247, 255];
                                    self.style.stroke_width = 4.0;
                                    self.style.double_headed = true;
                                    self.style.line_style = LineStyle::Solid;
                                }
                                if ui.small_button("Dark Note").clicked() {
                                    self.style.stroke_color = [15, 23, 42, 255];
                                    self.style.stroke_width = 2.5;
                                    self.use_fill = true;
                                    self.fill_rgba = [254, 249, 195, 240];
                                    self.style.corner_radius = 8.0;
                                }
                            });

                            if self.active_tool == ToolKind::Blur {
                                ui.add(
                                    egui::Slider::new(&mut self.style.blur_radius, 2.0..=30.0)
                                        .text("Blur Sigma"),
                                );
                            }
                            if self.active_tool == ToolKind::Pixelate {
                                ui.add(
                                    egui::Slider::new(&mut self.style.pixel_block_size, 4..=40)
                                        .text("Block Px"),
                                );
                            }
                            if self.active_tool == ToolKind::Stamp {
                                ui.horizontal_wrapped(|ui| {
                                    for sk in StampKind::all() {
                                        ui.selectable_value(
                                            &mut self.style.stamp_kind,
                                            *sk,
                                            sk.label(),
                                        );
                                    }
                                });
                            }
                            if self.active_tool == ToolKind::CutOut {
                                ui.horizontal(|ui| {
                                    ui.selectable_value(
                                        &mut self.style.cutout_axis,
                                        CutOutAxis::Horizontal,
                                        "Horizontal",
                                    );
                                    ui.selectable_value(
                                        &mut self.style.cutout_axis,
                                        CutOutAxis::Vertical,
                                        "Vertical",
                                    );
                                });
                            }
                            if matches!(self.active_tool, ToolKind::Text | ToolKind::Callout) {
                                ui.label("Label text:");
                                ui.text_edit_multiline(&mut self.text_input);
                            }
                            if self.active_tool == ToolKind::Step {
                                ui.horizontal(|ui| {
                                    ui.label(format!("Next step: #{}", doc.meta.next_step_number));
                                    if ui.small_button("Reset to 1").clicked() {
                                        doc.meta.next_step_number = 1;
                                    }
                                });
                            }
                        });

                    // --- Selected Layer Inspector (Full Live Property Editing) ---
                    if let Some(sel_id) = self.selected_id {
                        if let Some(idx) = doc.meta.annotations.iter().position(|a| a.id == sel_id) {
                            ui.separator();
                            let kind_name = annotation_kind_name(&doc.meta.annotations[idx].shape);
                            egui::CollapsingHeader::new(
                                RichText::new(format!("Selected: {kind_name}"))
                                    .strong()
                                    .color(Color32::from_rgb(147, 197, 253)),
                            )
                            .default_open(true)
                            .show(ui, |ui| {
                                let mut changed = false;
                                let ann_count = doc.meta.annotations.len();

                                // Determine which property controls apply to this annotation type
                                let shape_flags = shape_capabilities(&doc.meta.annotations[idx].shape);

                                if shape_flags.has_color {
                                    let ann = &mut doc.meta.annotations[idx];
                                    ui.horizontal(|ui| {
                                        ui.label("Color:");
                                        let mut c = Color32::from_rgba_unmultiplied(
                                            ann.style.stroke_color[0],
                                            ann.style.stroke_color[1],
                                            ann.style.stroke_color[2],
                                            ann.style.stroke_color[3],
                                        );
                                        if ui.color_edit_button_srgba(&mut c).changed() {
                                            ann.style.stroke_color = [c.r(), c.g(), c.b(), c.a()];
                                            changed = true;
                                        }
                                    });
                                    if let Some(sw) = draw_color_swatches(ui) {
                                        ann.style.stroke_color = sw;
                                        changed = true;
                                    }
                                }

                                if shape_flags.has_fill {
                                    let ann = &mut doc.meta.annotations[idx];
                                    let mut has_fill = ann.style.fill_color.is_some();
                                    ui.horizontal(|ui| {
                                        if ui.checkbox(&mut has_fill, "Fill").changed() {
                                            ann.style.fill_color = if has_fill {
                                                Some([254, 240, 138, 220])
                                            } else {
                                                None
                                            };
                                            changed = true;
                                        }
                                        if let Some(ref mut fc_arr) = ann.style.fill_color {
                                            let mut fc = Color32::from_rgba_unmultiplied(
                                                fc_arr[0], fc_arr[1], fc_arr[2], fc_arr[3],
                                            );
                                            if ui.color_edit_button_srgba(&mut fc).changed() {
                                                *fc_arr = [fc.r(), fc.g(), fc.b(), fc.a()];
                                                changed = true;
                                            }
                                        }
                                    });
                                }

                                if shape_flags.has_stroke_width {
                                    let ann = &mut doc.meta.annotations[idx];
                                    if ui
                                        .add(
                                            egui::Slider::new(&mut ann.style.stroke_width, 1.0..=24.0)
                                                .text("Line Width"),
                                        )
                                        .changed()
                                    {
                                        changed = true;
                                    }
                                    ui.horizontal(|ui| {
                                        ui.label("Style:");
                                        for ls in [
                                            LineStyle::Solid,
                                            LineStyle::Dashed,
                                            LineStyle::Dotted,
                                        ] {
                                            if ui
                                                .selectable_value(
                                                    &mut ann.style.line_style,
                                                    ls,
                                                    ls.label(),
                                                )
                                                .changed()
                                            {
                                                changed = true;
                                            }
                                        }
                                    });
                                    if matches!(ann.shape, AnnotationShape::Arrow { .. })
                                        && ui
                                            .checkbox(
                                                &mut ann.style.double_headed,
                                                "Double-Headed",
                                            )
                                            .changed()
                                    {
                                        changed = true;
                                    }
                                    if matches!(
                                        ann.shape,
                                        AnnotationShape::Rectangle { .. }
                                            | AnnotationShape::Callout { .. }
                                    ) && ui
                                        .add(
                                            egui::Slider::new(
                                                &mut ann.style.corner_radius,
                                                0.0..=32.0,
                                            )
                                            .text("Corner"),
                                        )
                                        .changed()
                                    {
                                        changed = true;
                                    }
                                }

                                if shape_flags.has_font_size {
                                    let ann = &mut doc.meta.annotations[idx];
                                    if ui
                                        .add(
                                            egui::Slider::new(&mut ann.style.font_size, 10.0..=72.0)
                                                .text("Font Size"),
                                        )
                                        .changed()
                                    {
                                        changed = true;
                                    }
                                }

                                if shape_flags.has_opacity {
                                    let ann = &mut doc.meta.annotations[idx];
                                    if ui
                                        .add(
                                            egui::Slider::new(&mut ann.style.opacity, 0.1..=1.0)
                                                .text("Opacity"),
                                        )
                                        .changed()
                                    {
                                        changed = true;
                                    }
                                }

                                // Shape-specific controls
                                {
                                    let ann = &mut doc.meta.annotations[idx];
                                    match &mut ann.shape {
                                        AnnotationShape::Text { text, .. }
                                        | AnnotationShape::Callout { text, .. } => {
                                            ui.label("Text:");
                                            if ui.text_edit_multiline(text).changed() {
                                                changed = true;
                                            }
                                        }
                                        AnnotationShape::Step { number, radius, .. } => {
                                            ui.horizontal(|ui| {
                                                ui.label("Step #:");
                                                if ui
                                                    .add(egui::DragValue::new(number).range(1..=999))
                                                    .changed()
                                                {
                                                    changed = true;
                                                }
                                            });
                                            if ui
                                                .add(
                                                    egui::Slider::new(radius, 10.0..=80.0)
                                                        .text("Radius"),
                                                )
                                                .changed()
                                            {
                                                changed = true;
                                            }
                                        }
                                        AnnotationShape::Blur { .. } => {
                                            if ui
                                                .add(
                                                    egui::Slider::new(
                                                        &mut ann.style.blur_radius,
                                                        2.0..=30.0,
                                                    )
                                                    .text("Blur Sigma"),
                                                )
                                                .changed()
                                            {
                                                changed = true;
                                            }
                                        }
                                        AnnotationShape::Pixelate { .. } => {
                                            if ui
                                                .add(
                                                    egui::Slider::new(
                                                        &mut ann.style.pixel_block_size,
                                                        4..=40,
                                                    )
                                                    .text("Block Px"),
                                                )
                                                .changed()
                                            {
                                                changed = true;
                                            }
                                        }
                                        AnnotationShape::Stamp { size, kind, .. } => {
                                            ui.horizontal_wrapped(|ui| {
                                                for sk in StampKind::all() {
                                                    if ui
                                                        .selectable_value(kind, *sk, sk.label())
                                                        .changed()
                                                    {
                                                        changed = true;
                                                    }
                                                }
                                            });
                                            if ui
                                                .add(
                                                    egui::Slider::new(size, 16.0..=160.0)
                                                        .text("Size"),
                                                )
                                                .changed()
                                            {
                                                changed = true;
                                            }
                                        }
                                        AnnotationShape::CutOut { axis, .. } => {
                                            ui.horizontal(|ui| {
                                                if ui
                                                    .selectable_value(
                                                        axis,
                                                        CutOutAxis::Horizontal,
                                                        "Horizontal",
                                                    )
                                                    .changed()
                                                {
                                                    changed = true;
                                                }
                                                if ui
                                                    .selectable_value(
                                                        axis,
                                                        CutOutAxis::Vertical,
                                                        "Vertical",
                                                    )
                                                    .changed()
                                                {
                                                    changed = true;
                                                }
                                            });
                                        }
                                        _ => {}
                                    }
                                }

                                ui.add_space(4.0);
                                ui.horizontal_wrapped(|ui| {
                                    if ui
                                        .add_enabled(
                                            idx + 1 < ann_count,
                                            egui::Button::new("Forward").small(),
                                        )
                                        .clicked()
                                    {
                                        doc.push_undo_checkpoint();
                                        doc.meta.annotations.swap(idx, idx + 1);
                                        changed = true;
                                    }
                                    if ui
                                        .add_enabled(idx > 0, egui::Button::new("Back").small())
                                        .clicked()
                                    {
                                        doc.push_undo_checkpoint();
                                        doc.meta.annotations.swap(idx, idx - 1);
                                        changed = true;
                                    }
                                    if ui.small_button("Duplicate").clicked() {
                                        doc.push_undo_checkpoint();
                                        let mut copy = doc.meta.annotations[idx].clone();
                                        copy.id = Uuid::new_v4();
                                        copy.translate(18.0, 18.0);
                                        let new_id = copy.id;
                                        doc.meta.annotations.push(copy);
                                        self.selected_id = Some(new_id);
                                        changed = true;
                                    }
                                    if ui.small_button("Delete").clicked() {
                                        doc.push_undo_checkpoint();
                                        doc.meta.annotations.remove(idx);
                                        self.selected_id = None;
                                        changed = true;
                                    }
                                });

                                if changed {
                                    doc.dirty = true;
                                    self.preview_dirty = true;
                                }
                            });
                        }
                    }

                    ui.separator();

                    // --- Canvas & Image Effects (Snagit Effects) ---
                    egui::CollapsingHeader::new(RichText::new("Canvas & Image Effects").strong())
                        .default_open(false)
                        .show(ui, |ui| {
                            let mut fx_changed = false;
                            if doc.meta.effects.crop.is_some() && ui.button("Clear Crop").clicked() {
                                doc.push_undo_checkpoint();
                                doc.meta.effects.crop = None;
                                fx_changed = true;
                            }

                            fx_changed |= ui
                                .add(
                                    egui::Slider::new(&mut doc.meta.effects.border_width, 0..=32)
                                        .text("Border px"),
                                )
                                .changed();

                            if doc.meta.effects.border_width > 0 {
                                ui.horizontal(|ui| {
                                    ui.label("Border color:");
                                    let mut bc = Color32::from_rgba_unmultiplied(
                                        doc.meta.effects.border_color[0],
                                        doc.meta.effects.border_color[1],
                                        doc.meta.effects.border_color[2],
                                        doc.meta.effects.border_color[3],
                                    );
                                    if ui.color_edit_button_srgba(&mut bc).changed() {
                                        doc.meta.effects.border_color = [bc.r(), bc.g(), bc.b(), bc.a()];
                                        fx_changed = true;
                                    }
                                });
                            }

                            fx_changed |= ui
                                .checkbox(&mut doc.meta.effects.drop_shadow, "Drop Shadow")
                                .changed();
                            if doc.meta.effects.drop_shadow {
                                fx_changed |= ui
                                    .add(
                                        egui::Slider::new(&mut doc.meta.effects.shadow_size, 4..=48)
                                            .text("Shadow size"),
                                    )
                                    .changed();
                            }

                            fx_changed |= ui
                                .checkbox(&mut doc.meta.effects.grayscale, "Grayscale")
                                .changed();
                            fx_changed |= ui
                                .checkbox(&mut doc.meta.effects.invert, "Invert Colors")
                                .changed();
                            fx_changed |= ui
                                .add(
                                    egui::Slider::new(&mut doc.meta.effects.brightness, -80..=80)
                                        .text("Brightness"),
                                )
                                .changed();
                            fx_changed |= ui
                                .add(
                                    egui::Slider::new(&mut doc.meta.effects.contrast, -60.0..=60.0)
                                        .text("Contrast"),
                                )
                                .changed();

                            ui.separator();
                            ui.label(RichText::new("Resize Canvas").strong().size(12.0));
                            ui.horizontal(|ui| {
                                ui.add(egui::TextEdit::singleline(&mut self.resize_w_input).desired_width(60.0));
                                ui.label("x");
                                ui.add(egui::TextEdit::singleline(&mut self.resize_h_input).desired_width(60.0));
                                if ui.button("Apply").clicked() {
                                    if let (Ok(nw), Ok(nh)) = (
                                        self.resize_w_input.trim().parse::<u32>(),
                                        self.resize_h_input.trim().parse::<u32>(),
                                    ) {
                                        doc.resize_canvas(nw, nh);
                                        fx_changed = true;
                                    }
                                }
                            });

                            if fx_changed {
                                doc.dirty = true;
                                self.preview_dirty = true;
                            }
                        });

                    ui.separator();

                    // --- Metadata, Tags & OCR ---
                    egui::CollapsingHeader::new(RichText::new("Details & OCR").strong())
                        .default_open(true)
                        .show(ui, |ui| {
                            ui.label("Title:");
                            if ui.text_edit_singleline(&mut doc.meta.title).changed() {
                                doc.dirty = true;
                            }
                            ui.horizontal(|ui| {
                                if ui
                                    .checkbox(&mut doc.meta.favorite, "★ Favorite")
                                    .changed()
                                {
                                    doc.dirty = true;
                                }
                                ui.label(
                                    RichText::new(&doc.meta.source_app)
                                        .size(11.0)
                                        .color(Color32::GRAY),
                                );
                            });

                            ui.label("Tags:");
                            ui.horizontal(|ui| {
                                ui.add(
                                    egui::TextEdit::singleline(&mut self.new_tag_input)
                                        .hint_text("Add tag...")
                                        .desired_width(140.0),
                                );
                                if ui.small_button("Add").clicked() {
                                    let t = self.new_tag_input.trim().to_string();
                                    if !t.is_empty() && !doc.meta.tags.contains(&t) {
                                        doc.meta.tags.push(t);
                                        doc.dirty = true;
                                    }
                                    self.new_tag_input.clear();
                                }
                            });
                            let mut remove_tag = None;
                            ui.horizontal_wrapped(|ui| {
                                for (i, tag) in doc.meta.tags.iter().enumerate() {
                                    if ui.small_button(format!("#{tag} ×")).clicked() {
                                        remove_tag = Some(i);
                                    }
                                }
                            });
                            if let Some(i) = remove_tag {
                                doc.meta.tags.remove(i);
                                doc.dirty = true;
                            }

                            if !doc.meta.ocr_text.is_empty() {
                                ui.separator();
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Extracted Text (OCR):").strong().size(12.0));
                                    if ui.small_button("Copy Text").clicked() {
                                        action = EditorAction::CopyOcrText;
                                    }
                                });
                                egui::ScrollArea::vertical()
                                    .max_height(120.0)
                                    .show(ui, |ui| {
                                        ui.add(
                                            egui::TextEdit::multiline(&mut doc.meta.ocr_text)
                                                .desired_width(f32::INFINITY),
                                        );
                                    });
                            }
                        });
                });
            });

        // Bottom Snagit-style Recent Captures Filmstrip + Zoom Controls
        egui::TopBottomPanel::bottom("editor_recent_tray")
            .exact_height(64.0)
            .show(ctx, |ui| {
                ui.horizontal(|ui| {
                    ui.label(RichText::new("Recent:").strong().size(12.0));
                    egui::ScrollArea::horizontal()
                        .max_width((ui.available_width() - 220.0).max(120.0))
                        .show(ui, |ui| {
                            ui.horizontal(|ui| {
                                for entry in library.entries().iter().take(12) {
                                    let active = entry.id == doc.meta.id;
                                    let label = if entry.title.len() > 20 {
                                        format!("{}...", &entry.title[..20])
                                    } else {
                                        entry.title.clone()
                                    };
                                    if ui.selectable_label(active, label).clicked() && !active {
                                        action = EditorAction::OpenFromLibrary(entry.id);
                                    }
                                }
                            });
                        });

                    ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                        if ui.small_button("100%").clicked() {
                            self.zoom = 1.0;
                            self.pan = Vec2::ZERO;
                        }
                        if ui.small_button("+").clicked() {
                            self.zoom = (self.zoom * 1.25).min(8.0);
                        }
                        ui.label(format!("{}%", (self.zoom * 100.0).round() as i32));
                        if ui.small_button("-").clicked() {
                            self.zoom = (self.zoom / 1.25).max(0.15);
                        }
                    });
                });
            });

        // Central Interactive Canvas
        egui::CentralPanel::default().show(ctx, |ui| {
            let canvas_rect = ui.max_rect();
            let resp = ui.allocate_rect(canvas_rect, Sense::click_and_drag());

            // Dark checkered workspace background
            ui.painter()
                .rect_filled(canvas_rect, 0.0, Color32::from_rgb(24, 28, 38));

            // Zoom with Scroll wheel
            if resp.hovered() {
                let scroll_y = ctx.input(|i| i.smooth_scroll_delta.y);
                if scroll_y.abs() > 0.1 {
                    let factor = if scroll_y > 0.0 { 1.1 } else { 0.9 };
                    self.zoom = (self.zoom * factor).clamp(0.15, 8.0);
                }
            }

            // Hand / Pan mode (Hand tool, Space + Left-drag, or Middle-mouse drag)
            let space_held = !wants_kb && ctx.input(|i| i.key_down(egui::Key::Space));
            let pan_mode = self.active_tool == ToolKind::Pan || space_held;
            let panning_now = resp.dragged_by(egui::PointerButton::Middle)
                || (pan_mode && resp.dragged_by(egui::PointerButton::Primary));

            if panning_now {
                self.pan += resp.drag_delta();
                ctx.set_cursor_icon(egui::CursorIcon::Grabbing);
            } else if pan_mode && resp.hovered() {
                ctx.set_cursor_icon(egui::CursorIcon::Grab);
            }

            let Some(tex) = self.preview_tex.clone() else {
                return;
            };

            let tex_size = tex.size_vec2();
            let fit_scale = ((canvas_rect.width() - 40.0) / tex_size.x.max(1.0))
                .min((canvas_rect.height() - 40.0) / tex_size.y.max(1.0))
                .min(1.0);
            let scale = fit_scale * self.zoom;
            let draw_size = tex_size * scale;
            let img_rect = Rect::from_center_size(canvas_rect.center() + self.pan, draw_size);

            ui.painter().image(
                tex.id(),
                img_rect,
                Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)),
                Color32::WHITE,
            );
            ui.painter().rect_stroke(
                img_rect,
                0.0,
                Stroke::new(1.0, Color32::from_rgb(71, 85, 105)),
                StrokeKind::Outside,
            );

            // Coordinate mapping helpers between screen and base image pixels (accounting for auto-expand padding)
            let comp_w = tex_size.x.max(1.0);
            let comp_h = tex_size.y.max(1.0);
            let pad = self.preview_pad;
            let screen_to_img = |p: Pos2| -> [f32; 2] {
                [
                    ((p.x - img_rect.min.x) / img_rect.width().max(1.0)) * comp_w - pad[0],
                    ((p.y - img_rect.min.y) / img_rect.height().max(1.0)) * comp_h - pad[1],
                ]
            };
            let img_to_screen = |pt: [f32; 2]| -> Pos2 {
                Pos2::new(
                    img_rect.min.x + ((pt[0] + pad[0]) / comp_w) * img_rect.width(),
                    img_rect.min.y + ((pt[1] + pad[1]) / comp_h) * img_rect.height(),
                )
            };

            // Handle primary mouse interactions on canvas (disabled while Hand/Pan is active)
            if !pan_mode && resp.drag_started_by(egui::PointerButton::Primary) {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let ip = screen_to_img(pos);
                    if self.active_tool == ToolKind::Select {
                        // Check handles of selected annotation first
                        self.dragging_handle = None;
                        self.dragging_selection = false;
                        if let Some(sel_id) = self.selected_id {
                            if let Some(ann) = doc.meta.annotations.iter().find(|a| a.id == sel_id) {
                                let handles = annotation_handles(ann);
                                for (hi, hp) in handles.iter().enumerate() {
                                    let sp = img_to_screen(*hp);
                                    if sp.distance(pos) <= 9.0 {
                                        doc.push_undo_checkpoint();
                                        self.dragging_handle = Some(hi);
                                        break;
                                    }
                                }
                            }
                        }
                        if self.dragging_handle.is_none() {
                            // Hit-test topmost annotation
                            let hit = doc
                                .meta
                                .annotations
                                .iter()
                                .rev()
                                .find(|a| a.hit_test(ip, 10.0 / scale.max(0.2)))
                                .map(|a| a.id);
                            self.selected_id = hit;
                            if hit.is_some() {
                                doc.push_undo_checkpoint();
                                self.dragging_selection = true;
                                self.last_drag_img = Some(ip);
                            }
                        }
                    } else {
                        self.drag_start_img = Some(ip);
                        self.drag_curr_img = Some(ip);
                        if matches!(self.active_tool, ToolKind::Freehand | ToolKind::Highlighter) {
                            self.freehand_pts.clear();
                            self.freehand_pts.push(ip);
                        }
                    }
                }
            }

            if !pan_mode && resp.dragged_by(egui::PointerButton::Primary) {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let ip = screen_to_img(pos);
                    if self.active_tool == ToolKind::Select {
                        if let (Some(hi), Some(sel_id)) = (self.dragging_handle, self.selected_id) {
                            if let Some(ann) = doc.meta.annotations.iter_mut().find(|a| a.id == sel_id) {
                                ann.move_handle(hi, ip);
                                doc.dirty = true;
                                self.preview_dirty = true;
                            }
                        } else if self.dragging_selection {
                            if let (Some(prev), Some(sel_id)) = (self.last_drag_img, self.selected_id) {
                                let dx = ip[0] - prev[0];
                                let dy = ip[1] - prev[1];
                                if let Some(ann) = doc.meta.annotations.iter_mut().find(|a| a.id == sel_id) {
                                    ann.translate(dx, dy);
                                    doc.dirty = true;
                                    self.preview_dirty = true;
                                }
                            }
                            self.last_drag_img = Some(ip);
                        }
                    } else {
                        self.drag_curr_img = Some(ip);
                        if matches!(self.active_tool, ToolKind::Freehand | ToolKind::Highlighter) {
                            self.freehand_pts.push(ip);
                        }
                    }
                }
            }

            if !pan_mode && resp.drag_stopped_by(egui::PointerButton::Primary) {
                if self.active_tool == ToolKind::Select {
                    self.dragging_selection = false;
                    self.dragging_handle = None;
                    self.last_drag_img = None;
                } else if let (Some(a), Some(b)) = (self.drag_start_img.take(), self.drag_curr_img.take()) {
                    self.commit_drag_tool(doc, a, b);
                }
            }

            // Single-click tools (Step, Stamp, Text, Select)
            if !pan_mode && resp.clicked_by(egui::PointerButton::Primary) {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let ip = screen_to_img(pos);
                    match self.active_tool {
                        ToolKind::Select => {
                            self.selected_id = doc
                                .meta
                                .annotations
                                .iter()
                                .rev()
                                .find(|a| a.hit_test(ip, 10.0 / scale.max(0.2)))
                                .map(|a| a.id);
                        }
                        ToolKind::Step => {
                            doc.push_undo_checkpoint();
                            let num = doc.meta.next_step_number;
                            doc.meta.next_step_number += 1;
                            let ann = Annotation::new(
                                AnnotationShape::Step {
                                    center: ip,
                                    number: num,
                                    radius: (self.style.font_size * 0.95).clamp(14.0, 48.0),
                                },
                                self.style.clone(),
                            );
                            self.selected_id = Some(ann.id);
                            doc.meta.annotations.push(ann);
                            self.preview_dirty = true;
                        }
                        ToolKind::Stamp => {
                            doc.push_undo_checkpoint();
                            let ann = Annotation::new(
                                AnnotationShape::Stamp {
                                    center: ip,
                                    size: (self.style.font_size * 2.2).clamp(24.0, 128.0),
                                    kind: self.style.stamp_kind,
                                },
                                self.style.clone(),
                            );
                            self.selected_id = Some(ann.id);
                            doc.meta.annotations.push(ann);
                            self.preview_dirty = true;
                        }
                        ToolKind::Text => {
                            doc.push_undo_checkpoint();
                            let ann = Annotation::new(
                                AnnotationShape::Text {
                                    pos: ip,
                                    text: if self.text_input.trim().is_empty() {
                                        "Text".to_string()
                                    } else {
                                        self.text_input.clone()
                                    },
                                },
                                self.style.clone(),
                            );
                            let id = ann.id;
                            self.selected_id = Some(id);
                            self.inline_edit_id = Some(id);
                            doc.meta.annotations.push(ann);
                            self.preview_dirty = true;
                        }
                        _ => {}
                    }
                }
            }

            // Double-click any Text or Callout annotation to edit text inline on the canvas
            if !pan_mode && resp.double_clicked_by(egui::PointerButton::Primary) {
                if let Some(pos) = resp.interact_pointer_pos() {
                    let ip = screen_to_img(pos);
                    if let Some(ann) = doc.meta.annotations.iter().rev().find(|a| {
                        matches!(
                            a.shape,
                            AnnotationShape::Text { .. } | AnnotationShape::Callout { .. }
                        ) && a.hit_test(ip, 12.0 / scale.max(0.2))
                    }) {
                        self.selected_id = Some(ann.id);
                        self.inline_edit_id = Some(ann.id);
                    }
                }
            }

            // Floating Live On-Canvas Inline Text Editor
            if let Some(edit_id) = self.inline_edit_id {
                if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
                    self.inline_edit_id = None;
                } else if let Some(idx) = doc.meta.annotations.iter().position(|a| a.id == edit_id) {
                    let [x0, y0, x1, _] = doc.meta.annotations[idx].bounding_box();
                    let anchor = img_to_screen([x0, y0]);
                    let width = ((img_to_screen([x1, y0]).x - anchor.x).max(160.0)).min(360.0);
                    let mut close_inline = false;
                    let mut text_changed = false;
                    egui::Area::new(egui::Id::new("inline_canvas_text_editor"))
                        .order(egui::Order::Foreground)
                        .fixed_pos(anchor)
                        .show(ctx, |ui| {
                            egui::Frame::popup(ui.style())
                                .fill(Color32::from_rgba_unmultiplied(15, 23, 42, 240))
                                .stroke(Stroke::new(1.5, Color32::from_rgb(96, 165, 250)))
                                .show(ui, |ui| {
                                    ui.set_width(width);
                                    match &mut doc.meta.annotations[idx].shape {
                                        AnnotationShape::Text { text, .. }
                                        | AnnotationShape::Callout { text, .. } => {
                                            let r = ui.add(
                                                egui::TextEdit::multiline(text)
                                                    .desired_rows(2)
                                                    .desired_width(width - 12.0),
                                            );
                                            if r.changed() {
                                                text_changed = true;
                                            }
                                        }
                                        _ => {
                                            close_inline = true;
                                        }
                                    }
                                    ui.horizontal(|ui| {
                                        if ui.small_button("Done (Esc)").clicked() {
                                            close_inline = true;
                                        }
                                    });
                                });
                        });
                    if text_changed {
                        doc.dirty = true;
                        self.preview_dirty = true;
                    }
                    if close_inline {
                        self.inline_edit_id = None;
                    }
                } else {
                    self.inline_edit_id = None;
                }
            }

            // Draw live rubber-band preview while dragging a new tool
            if let (Some(a), Some(b)) = (self.drag_start_img, self.drag_curr_img) {
                let pa = img_to_screen(a);
                let pb = img_to_screen(b);
                let accent = Stroke::new(2.0, Color32::from_rgb(56, 189, 248));
                match self.active_tool {
                    ToolKind::Arrow | ToolKind::Line => {
                        ui.painter().line_segment([pa, pb], accent);
                    }
                    ToolKind::Freehand | ToolKind::Highlighter => {
                        let pts: Vec<Pos2> = self.freehand_pts.iter().map(|p| img_to_screen(*p)).collect();
                        if pts.len() >= 2 {
                            ui.painter().add(egui::Shape::line(pts, accent));
                        }
                    }
                    _ => {
                        let r = Rect::from_two_pos(pa, pb);
                        ui.painter().rect_stroke(r, 0.0, accent, StrokeKind::Outside);
                    }
                }
            }

            // Draw selection box & resize handles for selected annotation
            if let Some(sel_id) = self.selected_id {
                if let Some(ann) = doc.meta.annotations.iter().find(|a| a.id == sel_id) {
                    let [x0, y0, x1, y1] = ann.bounding_box();
                    let r = Rect::from_min_max(img_to_screen([x0, y0]), img_to_screen([x1, y1]));
                    ui.painter().rect_stroke(
                        r,
                        0.0,
                        Stroke::new(1.5, Color32::from_rgb(99, 102, 241)),
                        StrokeKind::Outside,
                    );
                    for hp in annotation_handles(ann) {
                        let sp = img_to_screen(hp);
                        ui.painter().circle_filled(sp, 5.0, Color32::WHITE);
                        ui.painter().circle_stroke(
                            sp,
                            5.0,
                            Stroke::new(1.5, Color32::from_rgb(99, 102, 241)),
                        );
                    }
                }
            }
        });

        action
    }

    fn commit_drag_tool(&mut self, doc: &mut Document, a: [f32; 2], b: [f32; 2]) {
        let min = [a[0].min(b[0]), a[1].min(b[1])];
        let max = [a[0].max(b[0]), a[1].max(b[1])];
        let dx = (b[0] - a[0]).abs();
        let dy = (b[1] - a[1]).abs();

        if self.active_tool == ToolKind::Crop {
            if dx > 8.0 && dy > 8.0 {
                doc.push_undo_checkpoint();
                doc.meta.effects.crop = Some([
                    min[0].max(0.0) as u32,
                    min[1].max(0.0) as u32,
                    dx.max(1.0) as u32,
                    dy.max(1.0) as u32,
                ]);
                self.preview_dirty = true;
            }
            return;
        }

        let shape = match self.active_tool {
            ToolKind::Arrow if dx + dy > 4.0 => Some(AnnotationShape::Arrow { start: a, end: b }),
            ToolKind::Line if dx + dy > 4.0 => Some(AnnotationShape::Line { start: a, end: b }),
            ToolKind::Rectangle if dx > 3.0 && dy > 3.0 => Some(AnnotationShape::Rectangle { min, max }),
            ToolKind::Ellipse if dx > 3.0 && dy > 3.0 => Some(AnnotationShape::Ellipse { min, max }),
            ToolKind::Callout if dx > 12.0 && dy > 12.0 => Some(AnnotationShape::Callout {
                min,
                max,
                tail: [min[0] + (max[0] - min[0]) * 0.25, max[1] + 28.0],
                text: if self.text_input.trim().is_empty() {
                    "Callout".to_string()
                } else {
                    self.text_input.clone()
                },
            }),
            ToolKind::Blur if dx > 4.0 && dy > 4.0 => Some(AnnotationShape::Blur { min, max }),
            ToolKind::Pixelate if dx > 4.0 && dy > 4.0 => Some(AnnotationShape::Pixelate { min, max }),
            ToolKind::Spotlight if dx > 4.0 && dy > 4.0 => Some(AnnotationShape::Spotlight { min, max }),
            ToolKind::MagicFill if dx > 4.0 && dy > 4.0 => Some(AnnotationShape::MagicFill { min, max }),
            ToolKind::CutOut if dx + dy > 6.0 => {
                let (s, e) = match self.style.cutout_axis {
                    CutOutAxis::Horizontal => (min[1], max[1]),
                    CutOutAxis::Vertical => (min[0], max[0]),
                };
                Some(AnnotationShape::CutOut {
                    start: s,
                    end: e,
                    axis: self.style.cutout_axis,
                })
            }
            ToolKind::Freehand if self.freehand_pts.len() >= 2 => Some(AnnotationShape::Freehand {
                points: std::mem::take(&mut self.freehand_pts),
            }),
            ToolKind::Highlighter if self.freehand_pts.len() >= 2 => {
                Some(AnnotationShape::Highlighter {
                    points: std::mem::take(&mut self.freehand_pts),
                })
            }
            _ => None,
        };

        if let Some(shape) = shape {
            let open_inline = matches!(shape, AnnotationShape::Callout { .. });
            doc.push_undo_checkpoint();
            let ann = Annotation::new(shape, self.style.clone());
            let id = ann.id;
            self.selected_id = Some(id);
            if open_inline {
                self.inline_edit_id = Some(id);
            }
            doc.meta.annotations.push(ann);
            self.preview_dirty = true;
        }
    }
}

fn annotation_handles(ann: &Annotation) -> Vec<[f32; 2]> {
    match &ann.shape {
        AnnotationShape::Arrow { start, end } | AnnotationShape::Line { start, end } => {
            vec![*start, *end]
        }
        AnnotationShape::Rectangle { min, max }
        | AnnotationShape::Ellipse { min, max }
        | AnnotationShape::Blur { min, max }
        | AnnotationShape::Pixelate { min, max }
        | AnnotationShape::Spotlight { min, max }
        | AnnotationShape::MagicFill { min, max } => {
            vec![
                [min[0], min[1]],
                [max[0], min[1]],
                [max[0], max[1]],
                [min[0], max[1]],
            ]
        }
        AnnotationShape::Callout { min, max, tail, .. } => {
            vec![
                [min[0], min[1]],
                [max[0], min[1]],
                [max[0], max[1]],
                [min[0], max[1]],
                *tail,
            ]
        }
        AnnotationShape::Step { center, radius, .. } => {
            vec![[center[0] + radius, center[1]]]
        }
        AnnotationShape::Stamp { center, size, .. } => {
            vec![[center[0] + size * 0.5, center[1] + size * 0.5]]
        }
        _ => Vec::new(),
    }
}

struct ShapeCapabilities {
    has_color: bool,
    has_fill: bool,
    has_stroke_width: bool,
    has_font_size: bool,
    has_opacity: bool,
}

fn shape_capabilities(shape: &AnnotationShape) -> ShapeCapabilities {
    match shape {
        AnnotationShape::Arrow { .. } | AnnotationShape::Line { .. } => ShapeCapabilities {
            has_color: true,
            has_fill: false,
            has_stroke_width: true,
            has_font_size: false,
            has_opacity: true,
        },
        AnnotationShape::Rectangle { .. } | AnnotationShape::Ellipse { .. } => ShapeCapabilities {
            has_color: true,
            has_fill: true,
            has_stroke_width: true,
            has_font_size: false,
            has_opacity: true,
        },
        AnnotationShape::Callout { .. } => ShapeCapabilities {
            has_color: true,
            has_fill: true,
            has_stroke_width: true,
            has_font_size: true,
            has_opacity: true,
        },
        AnnotationShape::Text { .. } => ShapeCapabilities {
            has_color: true,
            has_fill: false,
            has_stroke_width: false,
            has_font_size: true,
            has_opacity: true,
        },
        AnnotationShape::Step { .. } => ShapeCapabilities {
            has_color: true,
            has_fill: false,
            has_stroke_width: false,
            has_font_size: false,
            has_opacity: true,
        },
        AnnotationShape::Highlighter { .. } | AnnotationShape::Freehand { .. } => {
            ShapeCapabilities {
                has_color: true,
                has_fill: false,
                has_stroke_width: true,
                has_font_size: false,
                has_opacity: true,
            }
        }
        AnnotationShape::Stamp { .. } => ShapeCapabilities {
            has_color: false,
            has_fill: false,
            has_stroke_width: false,
            has_font_size: false,
            has_opacity: true,
        },
        AnnotationShape::Blur { .. }
        | AnnotationShape::Pixelate { .. }
        | AnnotationShape::Spotlight { .. }
        | AnnotationShape::MagicFill { .. }
        | AnnotationShape::CutOut { .. } => ShapeCapabilities {
            has_color: false,
            has_fill: false,
            has_stroke_width: false,
            has_font_size: false,
            has_opacity: false,
        },
    }
}

fn annotation_kind_name(shape: &AnnotationShape) -> &'static str {
    match shape {
        AnnotationShape::Arrow { .. } => "Arrow",
        AnnotationShape::Line { .. } => "Line",
        AnnotationShape::Rectangle { .. } => "Rectangle",
        AnnotationShape::Ellipse { .. } => "Ellipse",
        AnnotationShape::Callout { .. } => "Callout",
        AnnotationShape::Text { .. } => "Text",
        AnnotationShape::Step { .. } => "Step Badge",
        AnnotationShape::Highlighter { .. } => "Highlighter",
        AnnotationShape::Freehand { .. } => "Freehand Pen",
        AnnotationShape::Blur { .. } => "Blur",
        AnnotationShape::Pixelate { .. } => "Pixelate",
        AnnotationShape::Spotlight { .. } => "Spotlight",
        AnnotationShape::MagicFill { .. } => "Magic Fill",
        AnnotationShape::Stamp { .. } => "Stamp",
        AnnotationShape::CutOut { .. } => "Cut Out",
    }
}

fn draw_color_swatches(ui: &mut egui::Ui) -> Option<[u8; 4]> {
    let mut picked = None;
    ui.horizontal_wrapped(|ui| {
        let swatches: [[u8; 4]; 8] = [
            [239, 68, 68, 255],
            [249, 115, 22, 255],
            [250, 204, 21, 255],
            [34, 197, 94, 255],
            [59, 130, 246, 255],
            [168, 85, 247, 255],
            [15, 23, 42, 255],
            [255, 255, 255, 255],
        ];
        for sw in swatches {
            let col = Color32::from_rgba_unmultiplied(sw[0], sw[1], sw[2], sw[3]);
            let (r, resp) = ui.allocate_exact_size(Vec2::splat(18.0), Sense::click());
            ui.painter().rect_filled(r, 3.0, col);
            ui.painter()
                .rect_stroke(r, 3.0, Stroke::new(1.0, Color32::GRAY), StrokeKind::Inside);
            if resp.clicked() {
                picked = Some(sw);
            }
        }
    });
    picked
}
