/* page.rs
 *
 * Copyright 2026 Haydn Trowell
 *
 * This program is free software: you can redistribute it and/or modify
 * it under the terms of the GNU General Public License as published by
 * the Free Software Foundation, either version 3 of the License, or
 * (at your option) any later version.
 *
 * This program is distributed in the hope that it will be useful,
 * but WITHOUT ANY WARRANTY; without even the implied warranty of
 * MERCHANTABILITY or FITNESS FOR A PARTICULAR PURPOSE.  See the
 * GNU General Public License for more details.
 *
 * You should have received a copy of the GNU General Public License
 * along with this program.  If not, see <https://www.gnu.org/licenses/>.
 *
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

use adw::{prelude::*, subclass::prelude::*};
use gtk::{gio, glib};
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::Rc,
};

use crate::bbox_layer::MojitoriBoundingBoxLayer;
use crate::zoom_view::MojitoriZoomView;

/// What kind of layout element a paragraph came from, for styling.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ParagraphKind {
    DocTitle,
    ParagraphTitle,
    Text,
    Content,
    Abstract,
    Image,
    Table,
    Chart,
    Formula,
    FigureTitle,
    TableTitle,
    ChartTitle,
    FigureTableChartTitle,
    Header,
    HeaderImage,
    Footer,
    FooterImage,
    Footnote,
    Seal,
    Number,
    Reference,
    ReferenceContent,
    Algorithm,
    FormulaNumber,
    AsideText,
    List,
    Region,
    Other,
}

impl ParagraphKind {
    /// CSS class name for this kind, e.g. `"doc-title"`.
    pub fn css_class(self) -> &'static str {
        match self {
            ParagraphKind::DocTitle => "ocr-doc-title",
            ParagraphKind::ParagraphTitle => "ocr-paragraph-title",
            ParagraphKind::Text => "ocr-text",
            ParagraphKind::Content => "ocr-content",
            ParagraphKind::Abstract => "ocr-abstract",
            ParagraphKind::Image => "ocr-image",
            ParagraphKind::Table => "ocr-table",
            ParagraphKind::Chart => "ocr-chart",
            ParagraphKind::Formula => "ocr-formula",
            ParagraphKind::FigureTitle => "ocr-figure-title",
            ParagraphKind::TableTitle => "ocr-table-title",
            ParagraphKind::ChartTitle => "ocr-chart-title",
            ParagraphKind::FigureTableChartTitle => "ocr-figure-table-chart-title",
            ParagraphKind::Header => "ocr-header",
            ParagraphKind::HeaderImage => "ocr-header-image",
            ParagraphKind::Footer => "ocr-footer",
            ParagraphKind::FooterImage => "ocr-footer-image",
            ParagraphKind::Footnote => "ocr-footnote",
            ParagraphKind::Seal => "ocr-seal",
            ParagraphKind::Number => "ocr-number",
            ParagraphKind::Reference => "ocr-reference",
            ParagraphKind::ReferenceContent => "ocr-reference-content",
            ParagraphKind::Algorithm => "ocr-algorithm",
            ParagraphKind::FormulaNumber => "ocr-formula-number",
            ParagraphKind::AsideText => "ocr-aside-text",
            ParagraphKind::List => "ocr-list",
            ParagraphKind::Region => "ocr-region",
            ParagraphKind::Other => "ocr-other",
        }
    }
}

/// A single OCR'd paragraph, ready to display.
#[derive(Debug, Clone)]
pub struct ParagraphBox {
    /// (x, y, width, height) in the displayed image's pixel space.
    pub rect: (f32, f32, f32, f32),
    pub text: String,
    pub kind: ParagraphKind,
}

/// Removes every child from a `GtkListBox`.
fn clear_list_box(list_box: &gtk::ListBox) {
    while let Some(child) = list_box.first_child() {
        list_box.remove(&child);
    }
}

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/net/trowell/mojitori/gtk/page.ui")]
    pub struct MojitoriPage {
        #[template_child]
        pub stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub page_split_view: TemplateChild<adw::NavigationSplitView>,
        #[template_child]
        pub zoom_view: TemplateChild<MojitoriZoomView>,
        #[template_child]
        pub pane_overlay: TemplateChild<gtk::Overlay>,
        #[template_child]
        pub zoom_controls_revealer: TemplateChild<gtk::Revealer>,
        #[template_child]
        pub zoom_info_revealer: TemplateChild<gtk::Revealer>,
        #[template_child]
        pub zoom_label: TemplateChild<gtk::Label>,
        #[template_child]
        pub zoom_level_button: TemplateChild<gtk::MenuButton>,
        #[template_child]
        pub reset_zoom_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub zoom_out_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub zoom_in_button: TemplateChild<gtk::Button>,
        pub image_overlay: OnceCell<gtk::Overlay>,
        pub picture: OnceCell<gtk::Picture>,
        pub bbox_layer: OnceCell<MojitoriBoundingBoxLayer>,
        #[template_child]
        pub paragraph_list: TemplateChild<gtk::ListBox>,
        pub text_views: RefCell<Vec<gtk::TextView>>,
        pub focused_paragraph: Cell<Option<usize>>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MojitoriPage {
        const NAME: &'static str = "MojitoriPage";
        type Type = super::MojitoriPage;
        type ParentType = adw::BreakpointBin;

        fn class_init(klass: &mut Self::Class) {
            MojitoriZoomView::ensure_type();
            klass.bind_template();
        }
        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for MojitoriPage {
        fn constructed(&self) {
            self.parent_constructed();

            let picture = gtk::Picture::builder()
                .can_shrink(true)
                .content_fit(gtk::ContentFit::Contain)
                .build();

            let overlay = gtk::Overlay::builder().child(&picture).build();

            // Sits above the picture in the same overlay, filling the same
            // area (default fill alignment), so it always lines up with
            // whatever the picture is currently showing.
            let bbox_layer = MojitoriBoundingBoxLayer::new();
            overlay.add_overlay(&bbox_layer);

            self.zoom_view.set_child(overlay.clone());
            self.zoom_view.set_picture(&picture);

            self.picture.set(picture).expect("picture already set");
            self.image_overlay
                .set(overlay)
                .expect("image_overlay already set");
            self.bbox_layer
                .set(bbox_layer)
                .expect("bbox_layer already set");

            let zoom_view = self.zoom_view.get();

            let zv = zoom_view.clone();
            self.zoom_out_button.connect_clicked(move |_| zv.zoom_out());

            let zv = zoom_view.clone();
            self.zoom_in_button.connect_clicked(move |_| zv.zoom_in());

            let zv = zoom_view.clone();
            self.reset_zoom_button
                .connect_clicked(move |_| zv.reset_zoom());

            let set_zoom_level_action =
                gio::SimpleAction::new("set-zoom-level", Some(glib::VariantTy::INT32));
            let zv = zoom_view.clone();
            set_zoom_level_action.connect_activate(move |_, parameter| {
                let Some(percentage) = parameter.and_then(glib::Variant::get::<i32>) else {
                    return;
                };
                zv.set_display_scale(f64::from(percentage) / 100.0);
            });
            let action_group = gio::SimpleActionGroup::new();
            action_group.add_action(&set_zoom_level_action);
            self.obj().insert_action_group("page", Some(&action_group));

            let label = self.zoom_label.get();
            let revealer = self.zoom_info_revealer.get();
            let zoom_out_button = self.zoom_out_button.get();
            let zoom_in_button = self.zoom_in_button.get();

            zoom_view.connect_zoom_changed(move |zv, zoom| {
                let scale = zv.display_scale();
                let percentage = (scale * 100.0).round() as i32;
                label.set_label(&format!("{percentage}%"));
                revealer.set_reveal_child((zoom - 1.0).abs() > 0.01);
                zoom_out_button.set_sensitive(scale > zv.min_zoom());
                zoom_in_button.set_sensitive(scale < zv.max_zoom());
            });

            // Only show the zoom controls while the pointer is actually
            // over the image pane.
            let pointer_over = Rc::new(Cell::new(false));
            let revealer = self.zoom_controls_revealer.get();
            let zoom_level_button = self.zoom_level_button.get();

            let sync_reveal = {
                let revealer = revealer.clone();
                let zoom_level_button = zoom_level_button.clone();
                let pointer_over = pointer_over.clone();
                move || {
                    revealer.set_reveal_child(pointer_over.get() || zoom_level_button.is_active());
                }
            };

            let motion_controller = gtk::EventControllerMotion::new();
            let sync = sync_reveal.clone();
            let pointer_over_state = pointer_over.clone();
            motion_controller.connect_enter(move |_, _, _| {
                pointer_over_state.set(true);
                sync();
            });
            let sync = sync_reveal.clone();
            let pointer_over_state = pointer_over.clone();
            motion_controller.connect_leave(move |_| {
                pointer_over_state.set(false);
                sync();
            });
            self.pane_overlay.add_controller(motion_controller);

            zoom_level_button.connect_active_notify(move |_| {
                sync_reveal();
            });

            // Hit-tests paragraph boxes as the pointer moves over the image,
            // driving the bbox layer's hover highlight.
            let bbox_motion_controller = gtk::EventControllerMotion::new();
            let zv = zoom_view.clone();
            let bbox_layer = self
                .bbox_layer
                .get()
                .expect("bbox_layer not yet set")
                .clone();
            bbox_motion_controller.connect_motion(move |_, x, y| {
                let hovered = zv
                    .widget_point_to_image(x, y)
                    .and_then(|(image_x, image_y)| bbox_layer.hit_test(image_x, image_y));
                bbox_layer.set_hovered(hovered);
            });
            let bbox_layer = self
                .bbox_layer
                .get()
                .expect("bbox_layer not yet set")
                .clone();
            bbox_motion_controller.connect_leave(move |_| {
                bbox_layer.set_hovered(None);
            });
            zoom_view.add_controller(bbox_motion_controller);

            // Click-to-focus on the image side.
            let click_gesture = gtk::GestureClick::new();
            let press_point: Rc<Cell<Option<(f64, f64)>>> = Rc::new(Cell::new(None));
            let press_point_for_press = press_point.clone();
            click_gesture.connect_pressed(move |_, _, x, y| {
                press_point_for_press.set(Some((x, y)));
            });
            let zv = zoom_view.clone();
            let bbox_layer = self
                .bbox_layer
                .get()
                .expect("bbox_layer not yet set")
                .clone();
            let page_split_view = self.page_split_view.get();
            let obj = self.obj().clone();
            click_gesture.connect_released(move |_, _, x, y| {
                const CLICK_DRAG_THRESHOLD: f64 = 6.0;
                let was_click = press_point.get().is_none_or(|(px, py)| {
                    let (dx, dy) = (x - px, y - py);
                    (dx * dx + dy * dy).sqrt() <= CLICK_DRAG_THRESHOLD
                });
                if !was_click {
                    return;
                }
                // Clicking the image but missing every box clears focus.
                let hit = zv
                    .widget_point_to_image(x, y)
                    .and_then(|(image_x, image_y)| bbox_layer.hit_test(image_x, image_y));
                obj.set_focused_paragraph(hit);

                // When collapsed (narrow layout), a box click is also a
                // navigation action.
                if hit.is_some() {
                    page_split_view.set_show_content(true);
                }
            });
            zoom_view.add_controller(click_gesture);

            // Click-to-focus on the text side, plus click-outside-clears.
            let list_click_gesture = gtk::GestureClick::new();
            let list_box = self.paragraph_list.get();
            let obj = self.obj().clone();
            list_click_gesture.connect_released(move |_, _, _x, y| {
                let index = list_box.row_at_y(y as i32).map(|row| row.index() as usize);
                obj.set_focused_paragraph(index);
            });
            self.paragraph_list.add_controller(list_click_gesture);
        }
    }
    impl WidgetImpl for MojitoriPage {}
    impl BreakpointBinImpl for MojitoriPage {}
}

glib::wrapper! {
    pub struct MojitoriPage(ObjectSubclass<imp::MojitoriPage>)
        @extends gtk::Widget, adw::BreakpointBin,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for MojitoriPage {
    fn default() -> Self {
        Self::new()
    }
}

impl MojitoriPage {
    pub fn new() -> Self {
        glib::Object::builder().build()
    }

    /// Exposed so bounding boxes can be layered over the image.
    pub fn image_overlay(&self) -> gtk::Overlay {
        self.imp()
            .image_overlay
            .get()
            .expect("page not yet constructed")
            .clone()
    }

    pub fn set_image_file(&self, file: &gio::File) {
        self.imp()
            .picture
            .get()
            .expect("page not yet constructed")
            .set_file(Some(file));
    }

    /// Shows an in-memory image (the OCR pipeline's rectified or original
    /// output) rather than a file.
    pub fn set_display_image(&self, image: &image::RgbImage) {
        let width = image.width() as i32;
        let height = image.height() as i32;
        let stride = image.width() as usize * 3;
        let bytes = glib::Bytes::from(image.as_raw().as_slice());
        let texture = gtk::gdk::MemoryTexture::new(
            width,
            height,
            gtk::gdk::MemoryFormat::R8g8b8,
            &bytes,
            stride,
        );
        self.imp()
            .picture
            .get()
            .expect("page not yet constructed")
            .set_paintable(Some(&texture));

        self.imp().zoom_view.get().refresh_zoom_display();
    }

    pub fn show_loading(&self) {
        self.imp().stack.set_visible_child_name("loading");
    }

    /// Displays OCR'd paragraphs as one row per paragraph (styled by
    /// `ParagraphKind`) and draws their bounding boxes over the image.
    pub fn show_paragraphs(
        &self,
        paragraphs: &[ParagraphBox],
        image_width: f64,
        image_height: f64,
    ) {
        let imp = self.imp();
        let list_box = imp.paragraph_list.get();
        clear_list_box(&list_box);

        imp.stack.set_visible_child_name("content");

        let mut text_views = Vec::with_capacity(paragraphs.len());

        for (index, paragraph) in paragraphs.iter().enumerate() {
            let buffer = gtk::TextBuffer::builder().text(&paragraph.text).build();
            let text_view = gtk::TextView::builder()
                .buffer(&buffer)
                .editable(false)
                .cursor_visible(false)
                .wrap_mode(gtk::WrapMode::WordChar)
                .build();

            text_view.add_css_class(paragraph.kind.css_class());

            #[cfg(debug_assertions)]
            {
                let preview: String = paragraph.text.chars().take(40).collect();
                let (x, y, w, h) = paragraph.rect;
                println!(
                    "[CSS] paragraph {index}: kind={:?} class=\"{}\" rect=({x:.0}, {y:.0}, {w:.0}, {h:.0}) text={preview:?}{}",
                    paragraph.kind,
                    paragraph.kind.css_class(),
                    if paragraph.text.chars().count() > 40 { "…" } else { "" }
                );
            }

            list_box.append(&text_view);
            if let Some(row) = list_box.row_at_index(index as i32) {
                row.add_css_class("paragraph-row");
            }

            text_views.push(text_view);
        }

        imp.text_views.replace(text_views);
        imp.focused_paragraph.set(None);

        // GtkTextView doesn't compute line heights when the buffer text is
        // set - it validates them lazily via a background idle job (see
        // incremental_validate_callback in GTK's own gtktextview.c),
        // since a buffer could in principle be huge and laying the whole
        // thing out up front would be wasteful. Until that job runs, our
        // very first measurement of each row is only an estimate - in
        // practice almost always assuming a narrower width than it'll
        // actually get, wrapping into far more (and shorter) lines than
        // it should, hence the "way too tall" - and once validation does
        // finish, nothing tells the row to re-measure itself; the stale
        // estimate just sits there until some unrelated layout pass
        // (scrolling, resizing) forces a fresh one.
        //
        // A plain idle callback isn't a reliable fix for this: GLib gives
        // no ordering guarantee between it and GTK's own idle-driven
        // validation, so it can just as easily run first and get stale
        // measurements anyway. A frame-clock tick callback is the actual
        // right tool - it runs during a frame's update phase, *before*
        // that frame's layout pass, so calling queue_resize() from it
        // gets picked up by that same frame's layout before anything is
        // painted (no flicker), by which point GTK's validation has had a
        // full frame to catch up. Repeating it for a few frames covers
        // paragraph batches where validation needs more than one frame to
        // fully settle.
        let remaining_nudges = Cell::new(3);
        list_box.add_tick_callback(move |list_box, _frame_clock| {
            list_box.queue_resize();
            remaining_nudges.set(remaining_nudges.get() - 1);
            if remaining_nudges.get() > 0 {
                glib::ControlFlow::Continue
            } else {
                glib::ControlFlow::Break
            }
        });

        if let Some(bbox_layer) = imp.bbox_layer.get() {
            bbox_layer.set_boxes(paragraphs, image_width, image_height);
        }
    }

    /// TODO: There's no per-page error state in the UI yet, so a failed page
    /// switches to content with a single explanatory row, and the window
    /// shows a toast alongside it. Revisit this.
    pub fn show_error(&self, message: &str) {
        let imp = self.imp();
        let list_box = imp.paragraph_list.get();
        clear_list_box(&list_box);
        imp.stack.set_visible_child_name("content");

        let label = gtk::Label::builder()
            .label(format!("Could not extract text: {message}"))
            .wrap(true)
            .wrap_mode(gtk::pango::WrapMode::WordChar)
            .xalign(0.0)
            .build();
        list_box.append(&label);

        imp.text_views.borrow_mut().clear();
        imp.focused_paragraph.set(None);

        if let Some(bbox_layer) = imp.bbox_layer.get() {
            bbox_layer.set_boxes(&[], 0.0, 0.0);
        }
    }

    /// Sets which paragraph is activated.
    pub fn set_focused_paragraph(&self, index: Option<usize>) {
        let imp = self.imp();
        if imp.focused_paragraph.get() == index {
            return;
        }

        let count = imp.text_views.borrow().len();
        let index = index.filter(|&i| i < count);
        imp.focused_paragraph.set(index);

        if let Some(bbox_layer) = imp.bbox_layer.get() {
            bbox_layer.set_focused(index);
        }

        let list_box = imp.paragraph_list.get();
        for i in 0..count {
            let Some(row) = list_box.row_at_index(i as i32) else {
                continue;
            };
            if index == Some(i) {
                row.add_css_class("paragraph-focused");
                let _ = row.grab_focus();
            } else {
                row.remove_css_class("paragraph-focused");
            }
        }
    }

    pub fn copy_text(&self) {
        let text = self
            .imp()
            .text_views
            .borrow()
            .iter()
            .map(|text_view| {
                let buffer = text_view.buffer();
                let (start, end) = buffer.bounds();
                buffer.text(&start, &end, false).to_string()
            })
            .collect::<Vec<_>>()
            .join("\n\n");
        self.clipboard().set_text(&text);
    }

    /// Whether OCR has finished (successfully or not) for this page.
    pub fn is_ready(&self) -> bool {
        self.imp().stack.visible_child_name().as_deref() != Some("loading")
    }

    /// Notifies `callback` any time `is_ready()` might have changed.
    pub fn connect_ready_notify<F: Fn(&Self) + 'static>(&self, callback: F) {
        let page = self.clone();
        self.imp()
            .stack
            .connect_notify_local(Some("visible-child-name"), move |_, _| callback(&page));
    }

    /// Whether the image|text split is currently collapsed and showing
    /// the text pane on its own.
    pub fn showing_back_button(&self) -> bool {
        let split_view = &self.imp().page_split_view;
        split_view.is_collapsed() && split_view.shows_content()
    }

    /// Returns from the text pane to the image pane.
    pub fn navigate_back(&self) {
        self.imp().page_split_view.set_show_content(false);
    }

    /// Notifies `callback` any time `showing_back_button()` might have
    /// changed.
    pub fn connect_back_state_notify<F: Fn(&Self) + 'static>(&self, callback: F) {
        let callback = Rc::new(callback);

        let page = self.clone();
        let cb = callback.clone();
        self.imp()
            .page_split_view
            .connect_notify_local(Some("collapsed"), move |_, _| cb(&page));

        let page = self.clone();
        self.imp()
            .page_split_view
            .connect_notify_local(Some("show-content"), move |_, _| callback(&page));
    }
}