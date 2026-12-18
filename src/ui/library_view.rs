use crate::library::{CombineLayout, LibraryManager};
use crate::ui::rgba_to_texture;
use egui::{Color32, Context, RichText, TextureHandle, Vec2};
use std::collections::{HashMap, HashSet};
use uuid::Uuid;

#[derive(Debug, Clone)]
pub enum LibraryAction {
    None,
    OpenInEditor(Uuid),
    OpenVideoInEditor(Uuid),
    CopyToClipboard(Uuid),
    ToggleFavorite(Uuid),
    Delete(Uuid),
    BatchExport(Vec<Uuid>),
    CombineImages(Vec<Uuid>, CombineLayout),
}

pub struct LibraryViewState {
    pub search_query: String,
    pub only_favorites: bool,
    pub selected_tag: String,
    pub selected_ids: HashSet<Uuid>,
    thumb_cache: HashMap<Uuid, TextureHandle>,
}

impl Default for LibraryViewState {
    fn default() -> Self {
        Self {
            search_query: String::new(),
            only_favorites: false,
            selected_tag: String::new(),
            selected_ids: HashSet::new(),
            thumb_cache: HashMap::new(),
        }
    }
}

impl LibraryViewState {
    pub fn invalidate_thumb(&mut self, id: Uuid) {
        self.thumb_cache.remove(&id);
    }

    pub fn show(&mut self, ctx: &Context, library: &LibraryManager) -> LibraryAction {
        let mut action = LibraryAction::None;

        let all_tags = library.all_tags();
        let tag_filter = if self.selected_tag.is_empty() {
            None
        } else {
            Some(self.selected_tag.as_str())
        };
        let filtered: Vec<_> = library
            .filter_entries(&self.search_query, self.only_favorites, tag_filter)
            .into_iter()
            .cloned()
            .collect();

        // Filter & Search bar
        egui::TopBottomPanel::top("library_filter_bar").show(ctx, |ui| {
            ui.add_space(4.0);
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new("Search:").strong());
                ui.add(
                    egui::TextEdit::singleline(&mut self.search_query)
                        .hint_text("Title, source app, tag, or OCR text...")
                        .desired_width(280.0),
                );
                if !self.search_query.is_empty() && ui.button("Clear").clicked() {
                    self.search_query.clear();
                }

                ui.separator();
                ui.toggle_value(&mut self.only_favorites, "★ Favorites");

                ui.separator();
                ui.label("Tag:");
                egui::ComboBox::from_id_salt("lib_tag_filter")
                    .selected_text(if self.selected_tag.is_empty() {
                        "All Tags"
                    } else {
                        &self.selected_tag
                    })
                    .show_ui(ui, |ui| {
                        ui.selectable_value(&mut self.selected_tag, String::new(), "All Tags");
                        for tag in &all_tags {
                            ui.selectable_value(&mut self.selected_tag, tag.clone(), tag);
                        }
                    });

                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui
                        .add_enabled(!filtered.is_empty(), egui::Button::new("Batch Export PNG..."))
                        .clicked()
                    {
                        let ids = filtered.iter().filter(|e| !e.is_video).map(|e| e.id).collect();
                        action = LibraryAction::BatchExport(ids);
                    }
                    if self.selected_ids.len() >= 2 {
                        let sel_ordered: Vec<Uuid> = filtered
                            .iter()
                            .filter(|e| !e.is_video && self.selected_ids.contains(&e.id))
                            .map(|e| e.id)
                            .collect();
                        if sel_ordered.len() >= 2 {
                            if ui.small_button("2x2 Grid").clicked() {
                                action = LibraryAction::CombineImages(
                                    sel_ordered.clone(),
                                    CombineLayout::Grid2x2,
                                );
                            }
                            if ui.small_button("Stack Vertical").clicked() {
                                action = LibraryAction::CombineImages(
                                    sel_ordered.clone(),
                                    CombineLayout::Vertical,
                                );
                            }
                            if ui.small_button("Combine Side-by-Side").clicked() {
                                action = LibraryAction::CombineImages(
                                    sel_ordered,
                                    CombineLayout::Horizontal,
                                );
                            }
                        }
                    }
                    ui.label(
                        RichText::new(format!("{} items", filtered.len()))
                            .color(Color32::GRAY),
                    );
                });
            });
            ui.add_space(4.0);
        });

        // Grid of capture cards
        egui::CentralPanel::default().show(ctx, |ui| {
            if filtered.is_empty() {
                ui.centered_and_justified(|ui| {
                    ui.label(
                        RichText::new("No captures in library yet. Use Capture Region (Ctrl+Shift+S) or Capture Fullscreen to begin.")
                            .size(15.0)
                            .color(Color32::GRAY),
                    );
                });
                return;
            }

            egui::ScrollArea::vertical().show(ui, |ui| {
                let card_w = 240.0;
                let cols = ((ui.available_width() / (card_w + 14.0)).floor() as usize).max(1);

                egui::Grid::new("library_cards_grid")
                    .spacing(Vec2::new(12.0, 12.0))
                    .show(ui, |ui| {
                        for (idx, entry) in filtered.iter().enumerate() {
                            let tex = self.thumb_cache.entry(entry.id).or_insert_with(|| {
                                let img = library
                                    .load_thumbnail(entry.id)
                                    .unwrap_or_else(|| image::RgbaImage::new(2, 2));
                                rgba_to_texture(ctx, &format!("lib_thumb_{}", entry.id), &img)
                            });

                            egui::Frame::group(ui.style())
                                .inner_margin(8.0)
                                .show(ui, |ui| {
                                    ui.set_width(card_w);
                                    ui.vertical(|ui| {
                                        let size = tex.size_vec2();
                                        let scale = (card_w / size.x.max(1.0)).min(140.0 / size.y.max(1.0));
                                        let draw_size = size * scale;
                                        let img_resp = ui.add(
                                            egui::Image::new((tex.id(), draw_size))
                                                .sense(egui::Sense::click()),
                                        );
                                        if img_resp.clicked() {
                                            action = if entry.is_video {
                                                LibraryAction::OpenVideoInEditor(entry.id)
                                            } else {
                                                LibraryAction::OpenInEditor(entry.id)
                                            };
                                        }

                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            if !entry.is_video {
                                                let mut checked = self.selected_ids.contains(&entry.id);
                                                if ui.checkbox(&mut checked, "").changed() {
                                                    if checked {
                                                        self.selected_ids.insert(entry.id);
                                                    } else {
                                                        self.selected_ids.remove(&entry.id);
                                                    }
                                                }
                                            } else {
                                                ui.label(
                                                    RichText::new("VIDEO")
                                                        .strong()
                                                        .size(10.0)
                                                        .color(Color32::from_rgb(248, 113, 113)),
                                                );
                                            }
                                            ui.label(RichText::new(&entry.title).strong().size(13.0));
                                        });
                                        ui.label(
                                            RichText::new(format!(
                                                "{} • {}x{}",
                                                entry.created_at.format("%Y-%m-%d %H:%M"),
                                                entry.width,
                                                entry.height
                                            ))
                                            .size(11.0)
                                            .color(Color32::GRAY),
                                        );
                                        if !entry.source_app.is_empty() {
                                            ui.label(
                                                RichText::new(&entry.source_app)
                                                    .size(11.0)
                                                    .color(Color32::from_rgb(148, 163, 184)),
                                            );
                                        }

                                        if !entry.tags.is_empty() {
                                            ui.horizontal_wrapped(|ui| {
                                                for tag in &entry.tags {
                                                    ui.label(
                                                        RichText::new(format!("#{tag}"))
                                                            .size(11.0)
                                                            .color(Color32::from_rgb(96, 165, 250)),
                                                    );
                                                }
                                            });
                                        }

                                        ui.add_space(4.0);
                                        ui.horizontal(|ui| {
                                            if ui.small_button("Edit").clicked() {
                                                action = if entry.is_video {
                                                    LibraryAction::OpenVideoInEditor(entry.id)
                                                } else {
                                                    LibraryAction::OpenInEditor(entry.id)
                                                };
                                            }
                                            if !entry.is_video && ui.small_button("Copy").clicked() {
                                                action = LibraryAction::CopyToClipboard(entry.id);
                                            }
                                            let star = if entry.favorite { "★" } else { "☆" };
                                            if ui.small_button(star).clicked() {
                                                action = LibraryAction::ToggleFavorite(entry.id);
                                            }
                                            if ui.small_button("Delete").clicked() {
                                                self.selected_ids.remove(&entry.id);
                                                action = LibraryAction::Delete(entry.id);
                                            }
                                        });
                                    });
                                });

                            if (idx + 1) % cols == 0 {
                                ui.end_row();
                            }
                        }
                    });
            });
        });

        action
    }
}
