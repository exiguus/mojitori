/* bbox_layer.rs
 *
 * Copyright 2026 Haydn Trowell
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

use gtk::{glib, graphene, gsk, prelude::*, subclass::prelude::*};
use std::cell::{Cell, RefCell};
use std::sync::OnceLock;

use crate::indexing::{reindex_after_delete, reindex_after_merge, reindex_after_move};
use crate::page::ParagraphBox;

/// Smallest rect that contains both `a` and `b`.
fn union_rect(a: (f32, f32, f32, f32), b: (f32, f32, f32, f32)) -> (f32, f32, f32, f32) {
    let (ax, ay, aw, ah) = a;
    let (bx, by, bw, bh) = b;
    let x_min = ax.min(bx);
    let y_min = ay.min(by);
    let x_max = (ax + aw).max(bx + bw);
    let y_max = (ay + ah).max(by + bh);
    (x_min, y_min, x_max - x_min, y_max - y_min)
}

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct MojitoriBoundingBoxLayer {
        pub boxes: RefCell<Vec<ParagraphBox>>,
        pub image_size: Cell<Option<(f64, f64)>>,
        pub hovered: Cell<Option<usize>>,
        pub focused: Cell<Option<usize>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MojitoriBoundingBoxLayer {
        const NAME: &'static str = "MojitoriBoundingBoxLayer";
        type Type = super::MojitoriBoundingBoxLayer;
        type ParentType = gtk::Widget;
    }

    impl ObjectImpl for MojitoriBoundingBoxLayer {
        fn signals() -> &'static [glib::subclass::Signal] {
            static SIGNALS: OnceLock<Vec<glib::subclass::Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    // Emitted whenever `hovered` changes.
                    glib::subclass::Signal::builder("hovered-changed")
                        .param_types([i32::static_type()])
                        .build(),
                ]
            })
        }

        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.set_can_target(false);

            // Redraw whenever the system (or app-overridden) accent color
            // changes, so the highlight stays in sync.
            let style_manager = adw::StyleManager::default();
            style_manager.connect_notify_local(
                Some("accent-color-rgba"),
                glib::clone!(
                    #[weak]
                    obj,
                    move |_, _| obj.queue_draw()
                ),
            );
        }
    }

    impl WidgetImpl for MojitoriBoundingBoxLayer {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let widget_width = obj.width() as f64;
            let widget_height = obj.height() as f64;
            if widget_width <= 0.0 || widget_height <= 0.0 {
                return;
            }

            let Some((image_width, image_height)) = self.image_size.get() else {
                return;
            };
            if image_width <= 0.0 || image_height <= 0.0 {
                return;
            }

            let scale = (widget_width / image_width).min(widget_height / image_height);
            let content_width = image_width * scale;
            let content_height = image_height * scale;
            let offset_x = (widget_width - content_width) / 2.0;
            let offset_y = (widget_height - content_height) / 2.0;

            let to_widget_rect = |rect: (f32, f32, f32, f32)| -> graphene::Rect {
                let (x, y, w, h) = rect;
                graphene::Rect::new(
                    (offset_x + x as f64 * scale) as f32,
                    (offset_y + y as f64 * scale) as f32,
                    (w as f64 * scale) as f32,
                    (h as f64 * scale) as f32,
                )
            };

            // Pull the live system accent color.
            let accent = adw::StyleManager::default().accent_color_rgba();

            let mut color = accent;
            color.set_alpha(0.9);
            let widths = [1.5, 1.5, 1.5, 1.5];
            let colors = [color, color, color, color];

            let mut focus_fill = accent;
            focus_fill.set_alpha(0.18);
            let focus_color = accent;
            let focus_widths = [2.0, 2.0, 2.0, 2.0];
            let focus_colors = [focus_color; 4];

            let boxes = self.boxes.borrow();
            let hovered = self.hovered.get();
            let focused = self.focused.get().filter(|&i| i < boxes.len());

            for (index, paragraph_box) in boxes.iter().enumerate() {
                let is_hovered = hovered == Some(index);
                let is_focused = focused == Some(index);
                // Invisible by default.
                if !is_hovered && !is_focused {
                    continue;
                }

                // Draw the outline if hovered.
                let rect = to_widget_rect(paragraph_box.rect);
                let rounded = gsk::RoundedRect::from_rect(rect, 2.0);

                if is_focused {
                    // Fill only appears once a box has been clicked/activated.
                    snapshot.append_color(&focus_fill, &rect);
                    snapshot.append_border(&rounded, &focus_widths, &focus_colors);
                } else {
                    snapshot.append_border(&rounded, &widths, &colors);
                }
            }
        }
    }
}

glib::wrapper! {
    pub struct MojitoriBoundingBoxLayer(ObjectSubclass<imp::MojitoriBoundingBoxLayer>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for MojitoriBoundingBoxLayer {
    fn default() -> Self {
        Self::new()
    }
}

impl MojitoriBoundingBoxLayer {
    pub fn new() -> Self {
        glib::Object::builder().build()
    }

    pub fn set_boxes(&self, boxes: &[ParagraphBox], image_width: f64, image_height: f64) {
        self.imp().boxes.replace(boxes.to_vec());
        self.imp().image_size.set(Some((image_width, image_height)));
        self.imp().hovered.set(None);
        self.imp().focused.set(None);
        self.queue_draw();
    }

    /// Returns the index of whichever box contains `(image_x, image_y)`.
    pub fn hit_test(&self, image_x: f64, image_y: f64) -> Option<usize> {
        self.imp()
            .boxes
            .borrow()
            .iter()
            .enumerate()
            .rev()
            .find(|(_, b)| {
                let (x, y, w, h) = b.rect;
                let (x, y, w, h) = (x as f64, y as f64, w as f64, h as f64);
                image_x >= x && image_x <= x + w && image_y >= y && image_y <= y + h
            })
            .map(|(index, _)| index)
    }

    /// Currently highlighted box, if any.
    pub fn hovered(&self) -> Option<usize> {
        self.imp().hovered.get()
    }

    /// Sets which box (by index into the list passed to `set_boxes`) is
    /// drawn highlighted.
    pub fn set_hovered(&self, hovered: Option<usize>) {
        self.update_hovered(hovered);
    }

    /// Connects to `hovered-changed`, emitted any time `hovered` changes value.
    pub fn connect_hovered_changed<F: Fn(&Self, Option<usize>) + 'static>(
        &self,
        f: F,
    ) -> glib::SignalHandlerId {
        self.connect_local("hovered-changed", false, move |values| {
            let widget = values[0].get::<Self>().unwrap();
            let raw = values[1].get::<i32>().unwrap();
            f(&widget, (raw >= 0).then_some(raw as usize));
            None
        })
    }

    /// Single choke point for changing `hovered`.
    fn update_hovered(&self, hovered: Option<usize>) {
        if self.imp().hovered.get() != hovered {
            self.imp().hovered.set(hovered);
            self.queue_draw();
            let raw = hovered.map(|i| i as i32).unwrap_or(-1);
            self.emit_by_name::<()>("hovered-changed", &[&raw]);
        }
    }

    /// Currently activated box, if any.
    pub fn focused(&self) -> Option<usize> {
        self.imp().focused.get()
    }

    /// Sets which box is drawn with the filled "activated" highlight.
    pub fn set_focused(&self, focused: Option<usize>) {
        if self.imp().focused.get() != focused {
            self.imp().focused.set(focused);
            self.queue_draw();
        }
    }

    /// Moves the box at `from` to `to`, keeping `hovered`/`focused` pointing
    /// at the same logical box. Called alongside the matching row move in
    /// `MojitoriPage::reorder_paragraph` when the user drag-reorders a
    /// paragraph.
    pub fn reorder_box(&self, from: usize, to: usize) {
        if from == to {
            return;
        }

        let imp = self.imp();
        {
            let mut boxes = imp.boxes.borrow_mut();
            if from >= boxes.len() || to >= boxes.len() {
                return;
            }
            let item = boxes.remove(from);
            boxes.insert(to, item);
        }

        let hovered = reindex_after_move(imp.hovered.get(), from, to);
        imp.focused
            .set(reindex_after_move(imp.focused.get(), from, to));

        self.update_hovered(hovered);
        self.queue_draw();
    }

    /// Merges the box at `from` into the box at `into`: `into` keeps its
    /// position and its rect becomes the union of the two original rects,
    /// while `from` is removed.
    pub fn merge_box(&self, from: usize, into: usize) {
        if from == into {
            return;
        }

        let imp = self.imp();
        {
            let mut boxes = imp.boxes.borrow_mut();
            if from >= boxes.len() || into >= boxes.len() {
                return;
            }
            let removed = boxes.remove(from);
            let into_after_removal = if into > from { into - 1 } else { into };
            if let Some(target) = boxes.get_mut(into_after_removal) {
                target.rect = union_rect(target.rect, removed.rect);
                target.text = format!("{}{}", target.text, removed.text);
            }
        }

        let hovered = reindex_after_merge(imp.hovered.get(), from, into);
        imp.focused
            .set(reindex_after_merge(imp.focused.get(), from, into));

        self.update_hovered(hovered);
        self.queue_draw();
    }

    /// Removes the box at `index` entirely. Called alongside the matching
    /// row removal in `MojitoriPage::delete_paragraph`.
    pub fn remove_box(&self, index: usize) {
        let imp = self.imp();
        {
            let mut boxes = imp.boxes.borrow_mut();
            if index >= boxes.len() {
                return;
            }
            boxes.remove(index);
        }

        let hovered = reindex_after_delete(imp.hovered.get(), index);
        imp.focused
            .set(reindex_after_delete(imp.focused.get(), index));

        self.update_hovered(hovered);
        self.queue_draw();
    }
}
