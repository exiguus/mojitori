/* page.rs
 *
 * SPDX-FileCopyrightText: 2026 Haydn Trowell
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

use adw::{prelude::*, subclass::prelude::*};
use gtk::{gdk, gio, glib};
use std::{
    cell::{Cell, OnceCell, RefCell},
    rc::Rc,
};

use crate::bbox_layer::MojitoriBoundingBoxLayer;
use crate::indexing::{reindex_after_merge, reindex_after_move};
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

    /// Whether this kind holds free-form prose the user can correct, versus
    /// rendered/structured content (tables, formulas, figures) that a plain
    /// multi-line text editor would just corrupt.
    pub fn is_editable(self) -> bool {
        !matches!(
            self,
            ParagraphKind::Table
                | ParagraphKind::Chart
                | ParagraphKind::Formula
                | ParagraphKind::Image
                | ParagraphKind::HeaderImage
                | ParagraphKind::FooterImage
                | ParagraphKind::Seal
        )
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

/// Whether `c` belongs to a script that's conventionally written without
/// spaces between characters/words (CJK ideographs, kana, hangul, and
/// related punctuation/form blocks).
fn is_cjk(c: char) -> bool {
    matches!(c as u32,
        0x3000..=0x303F   // CJK Symbols and Punctuation
        | 0x3040..=0x30FF // Hiragana + Katakana
        | 0x3400..=0x4DBF // CJK Unified Ideographs Extension A
        | 0x4E00..=0x9FFF // CJK Unified Ideographs
        | 0xAC00..=0xD7A3 // Hangul Syllables
        | 0xF900..=0xFAFF // CJK Compatibility Ideographs
        | 0xFF00..=0xFFEF // Halfwidth and Fullwidth Forms
    )
}

/// Whether a space should be inserted when joining `left` and `right` at a
/// paragraph merge.
fn needs_space_between(left: &str, right: &str) -> bool {
    let Some(last) = left.chars().last() else {
        return false;
    };
    let Some(first) = right.chars().next() else {
        return false;
    };
    !(is_cjk(last) && is_cjk(first))
}

/// Joins `into_text` (kept) with `dragged_text` (absorbed).
fn merged_text(into_text: &str, dragged_text: &str) -> String {
    let into_trimmed = into_text.trim_end();
    let dragged_trimmed = dragged_text.trim_start();

    if into_trimmed.is_empty() {
        return dragged_trimmed.to_string();
    }
    if dragged_trimmed.is_empty() {
        return into_trimmed.to_string();
    }

    let separator = if needs_space_between(into_trimmed, dragged_trimmed) {
        " "
    } else {
        ""
    };
    format!("{into_trimmed}{separator}{dragged_trimmed}")
}

/// Reads a TextView's current (possibly user-edited) content live from its
/// buffer.
fn text_view_text(text_view: &gtk::TextView) -> String {
    let buffer = text_view.buffer();
    let (start, end) = buffer.bounds();
    buffer.text(&start, &end, false).to_string()
}

/// Reverts a TextView from active editing back to its default inert
/// display state.
fn deactivate_paragraph_editing(text_view: &gtk::TextView) {
    text_view.set_editable(false);
    text_view.set_cursor_visible(false);
    text_view.set_can_target(false);

    let buffer = text_view.buffer();
    let cursor_iter = buffer.iter_at_offset(buffer.cursor_position());
    buffer.select_range(&cursor_iter, &cursor_iter);
}

#[cfg(test)]
mod merge_text_tests {
    use super::*;

    #[test]
    fn cjk_meeting_cjk_gets_no_space() {
        assert_eq!(merged_text("これは文章", "続きです"), "これは文章続きです");
    }

    #[test]
    fn latin_meeting_latin_gets_a_space() {
        assert_eq!(merged_text("Hello", "World"), "Hello World");
    }

    #[test]
    fn half_width_punctuation_before_cjk_gets_a_space() {
        assert_eq!(
            merged_text(
                "一冊だと思います!",
                "ありがとう、南高先生!"
            ),
            "一冊だと思います! ありがとう、南高先生!"
        );
    }

    #[test]
    fn cjk_meeting_latin_gets_a_space() {
        assert_eq!(merged_text("文章", "Text"), "文章 Text");
    }

    #[test]
    fn trims_whitespace_at_the_join() {
        assert_eq!(merged_text("Hello  ", "  World"), "Hello World");
    }

    #[test]
    fn empty_side_returns_the_other_untouched() {
        assert_eq!(merged_text("", "World"), "World");
        assert_eq!(merged_text("Hello", ""), "Hello");
    }
}

/// Where a drag hovering over the paragraph list would land if dropped.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DropZone {
    /// Insert before this position among the current rows.
    Insert(usize),
    /// Merge the dragged paragraph into the row at this index.
    Merge(usize),
}

impl DropZone {
    /// Which row index (into a list of `count` rows) this zone's indicator
    /// CSS class actually gets applied to by `set_drop_indicator`, if any.
    fn indicator_row(self, count: usize) -> Option<usize> {
        match self {
            DropZone::Insert(index) if index < count => Some(index),
            DropZone::Insert(_) if count > 0 => Some(count - 1),
            DropZone::Insert(_) => None,
            DropZone::Merge(index) => Some(index),
        }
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
        pub page_layout_view: TemplateChild<adw::MultiLayoutView>,
        #[template_child]
        pub text_sheet: TemplateChild<adw::BottomSheet>,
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
        pub text_views: RefCell<Vec<(ParagraphKind, gtk::TextView)>>,
        pub focused_paragraph: Cell<Option<usize>>,
        pub(super) drop_indicator: Cell<Option<DropZone>>,
        pub root_focus_handler: RefCell<Option<glib::SignalHandlerId>>,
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
            let revealer = self.zoom_controls_revealer.get();
            let zoom_level_button = self.zoom_level_button.get();
            let motion_controller = gtk::EventControllerMotion::new();

            // On enter, the pointer is unambiguously over the pane.
            let revealer_for_enter = revealer.clone();
            motion_controller.connect_enter(move |_, _, _| {
                revealer_for_enter.set_reveal_child(true);
            });

            let revealer_for_leave = revealer.clone();
            let zoom_level_button_for_leave = zoom_level_button.clone();
            motion_controller.connect_leave(move |_| {
                revealer_for_leave.set_reveal_child(zoom_level_button_for_leave.is_active());
            });

            self.pane_overlay.add_controller(motion_controller.clone());

            // The popover toggling is the one case that genuinely needs
            // to *ask* the motion controller for the current hover state
            // (rather than already knowing it from context, as the two
            // handlers above do), since this fires independently of any
            // enter/leave transition.
            zoom_level_button.connect_active_notify(move |button| {
                revealer.set_reveal_child(
                    button.is_active() || motion_controller.contains_pointer(),
                );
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

            // The reverse direction.
            let list_box = self.paragraph_list.get();
            let last_hovered_row: Rc<Cell<Option<usize>>> = Rc::new(Cell::new(None));
            self.bbox_layer
                .get()
                .expect("bbox_layer not yet set")
                .connect_hovered_changed(move |_, hovered| {
                    if let Some(previous) = last_hovered_row.take() {
                        if let Some(row) = list_box.row_at_index(previous as i32) {
                            row.remove_css_class("paragraph-hover");
                        }
                    }
                    if let Some(index) = hovered {
                        if let Some(row) = list_box.row_at_index(index as i32) {
                            row.add_css_class("paragraph-hover");
                        }
                    }
                    last_hovered_row.set(hovered);
                });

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
            let page_layout_view = self.page_layout_view.get();
            let text_sheet = self.text_sheet.get();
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

                // In the narrow (bottom sheet) layout, a box click is also
                // a navigation action. At wide widths, both panes are already
                // visible side by side, so there's nothing to open.
                if hit.is_some() && page_layout_view.layout_name().as_deref() == Some("sheet") {
                    text_sheet.set_open(true);
                }
            });
            zoom_view.add_controller(click_gesture);

            // Click-to-focus on the text side, plus click-outside-clears.
            let list_click_gesture = gtk::GestureClick::new();
            let list_box = self.paragraph_list.get();
            let obj = self.obj().clone();
            list_click_gesture.connect_released(move |_, n_press, x, y| {
                let index = list_box.row_at_y(y as i32).map(|row| row.index().max(0) as usize);

                // A click landing on the paragraph currently being edited
                // is a click *inside* it, so leave it entirely
                // to the TextView's own click handling rather than
                // touching focus or exiting the edit.
                let clicked_paragraph_is_editing = index.is_some_and(|i| {
                    obj.imp()
                        .text_views
                        .borrow()
                        .get(i)
                        .is_some_and(|(_, text_view)| text_view.is_editable())
                });
                if clicked_paragraph_is_editing {
                    return;
                }

                obj.set_focused_paragraph(index);
                if n_press == 2 {
                    if let Some(index) = index {
                        obj.activate_paragraph_editing(index, Some((x, y)));
                    }
                }
            });
            self.paragraph_list.add_controller(list_click_gesture);

            // Delete removes the focused paragraph (row, text, and its
            // bounding box); Return/Enter activates editing on it.
            let key_controller = gtk::EventControllerKey::new();
            let obj = self.obj().clone();
            key_controller.connect_key_pressed(move |_, keyval, _keycode, _state| {
                match keyval {
                    gdk::Key::Delete if obj.delete_focused_paragraph() => glib::Propagation::Stop,
                    gdk::Key::Return | gdk::Key::KP_Enter
                        if obj.activate_focused_paragraph_editing() =>
                    {
                        glib::Propagation::Stop
                    }
                    _ => glib::Propagation::Proceed,
                }
            });
            self.paragraph_list.add_controller(key_controller);

            // Drag-and-drop reordering, plus dropping one paragraph onto
            // the middle of another to merge them.
            let drop_target = gtk::DropTarget::new(glib::Type::I32, gdk::DragAction::MOVE);

            let list_box = self.paragraph_list.get();
            let obj = self.obj().clone();
            drop_target.connect_motion(move |_, _x, y| {
                let zone = obj.drop_zone(&list_box, y);
                obj.set_drop_indicator(Some(zone));
                gdk::DragAction::MOVE
            });

            let obj = self.obj().clone();
            drop_target.connect_leave(move |_| {
                obj.set_drop_indicator(None);
            });

            let list_box = self.paragraph_list.get();
            let obj = self.obj().clone();
            drop_target.connect_drop(move |_, value, _x, y| {
                let Ok(from) = value.get::<i32>() else {
                    return false;
                };
                if from < 0 {
                    return false;
                }
                let from = from as usize;
                match obj.drop_zone(&list_box, y) {
                    DropZone::Merge(into) => {
                        obj.merge_paragraph(from, into);
                    }
                    DropZone::Insert(insert_before) => {
                        // insert_before is a position among the CURRENT
                        // rows (0..=count); removing `from` first shifts
                        // everything after it down by one, so if we're
                        // inserting after where the dragged row used to
                        // be, the equivalent post-removal index is one
                        // less.
                        let to = if insert_before > from {
                            insert_before - 1
                        } else {
                            insert_before
                        };
                        obj.reorder_paragraph(from, to);
                    }
                }
                obj.set_drop_indicator(None);
                true
            });
            self.paragraph_list.add_controller(drop_target);

            // Keeps focused_paragraph (and the CSS/bbox-highlight that
            // follow it) in sync with whatever row actually holds GTK
            // keyboard focus, however that changes.
            let obj = self.obj().clone();
            self.obj().connect_map(move |_| {
                let Some(root) = obj.root() else {
                    return;
                };
                let obj_for_notify = obj.clone();
                let handler_id = root.connect_notify_local(Some("focus-widget"), move |_, _| {
                    obj_for_notify.sync_focused_paragraph_from_gtk_focus();
                });
                obj.imp().root_focus_handler.replace(Some(handler_id));
                // Focus may already be somewhere relevant by the time
                // we're mapped (e.g. re-mapped in a new window after a
                // tab tear-out), so sync once immediately too.
                obj.sync_focused_paragraph_from_gtk_focus();
            });

            let obj = self.obj().clone();
            self.obj().connect_unmap(move |_| {
                if let Some(handler_id) = obj.imp().root_focus_handler.take() {
                    if let Some(root) = obj.root() {
                        root.disconnect(handler_id);
                    }
                }
            });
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
            let can_edit = paragraph.kind.is_editable();

            // Paragraphs start inert.
            let text_view = gtk::TextView::builder()
                .buffer(&buffer)
                .editable(false)
                .cursor_visible(false)
                .can_target(false)
                .wrap_mode(gtk::WrapMode::WordChar)
                .hexpand(true)
                .build();

            text_view.add_css_class(paragraph.kind.css_class());

            if can_edit {
                // Keeps the paragraph-editing CSS class in sync with the
                // `editable` property.
                text_view.connect_notify_local(Some("editable"), |tv, _| {
                    let Some(row) = tv
                        .ancestor(gtk::ListBoxRow::static_type())
                        .and_downcast::<gtk::ListBoxRow>()
                    else {
                        return;
                    };
                    if tv.is_editable() {
                        row.add_css_class("paragraph-editing");
                    } else {
                        row.remove_css_class("paragraph-editing");
                    }
                });

                // Editing exits automatically whenever the view loses
                // keyboard focus, regardless of why (clicking elsewhere,
                // double-clicking a different paragraph, tabbing out,
                // pressing Escape below, ...).
                text_view.connect_notify_local(Some("has-focus"), |tv, _| {
                    if !tv.has_focus() {
                        deactivate_paragraph_editing(tv);
                    }
                });

                // Escape or plain Return/Enter exits edit mode.
                let key_controller = gtk::EventControllerKey::new();
                let text_view_for_exit_edit = text_view.clone();
                key_controller.connect_key_pressed(move |_, keyval, _keycode, state| {
                    if !text_view_for_exit_edit.is_editable() {
                        return glib::Propagation::Proceed;
                    }
                    let exits_edit_mode = match keyval {
                        gdk::Key::Escape => true,
                        gdk::Key::Return | gdk::Key::KP_Enter => !state.intersects(
                            gdk::ModifierType::SHIFT_MASK | gdk::ModifierType::CONTROL_MASK,
                        ),
                        _ => false,
                    };
                    if !exits_edit_mode {
                        return glib::Propagation::Proceed;
                    }
                    deactivate_paragraph_editing(&text_view_for_exit_edit);
                    // Move focus to the paragraph's own row rather than
                    // clearing it entirely.
                    if let Some(row) = text_view_for_exit_edit
                        .ancestor(gtk::ListBoxRow::static_type())
                        .and_downcast::<gtk::ListBoxRow>()
                    {
                        if !row.grab_focus() {
                            #[cfg(debug_assertions)]
                            eprintln!(
                                "[focus] grab_focus() returned false restoring focus to row after exiting edit mode"
                            );
                        }
                    }
                    glib::Propagation::Stop
                });
                text_view.add_controller(key_controller);
            }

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

            // Wrap the TextView in a ListBoxRow ourselves and hold onto
            // that reference directly.
            let row = gtk::ListBoxRow::builder().child(&text_view).build();
            row.add_css_class("paragraph-row");

            // Mirrors GTK's own hover tracking onto the bbox layer.
            if let Some(bbox_layer) = imp.bbox_layer.get() {
                let bbox_layer = bbox_layer.clone();
                let row_for_hover = row.clone();
                row.connect_state_flags_changed(move |row, previous_flags| {
                    let is_hovered = row.state_flags().contains(gtk::StateFlags::PRELIGHT);
                    if is_hovered == previous_flags.contains(gtk::StateFlags::PRELIGHT) {
                        return;
                    }
                    if is_hovered {
                        bbox_layer.set_hovered(Some(row_for_hover.index().max(0) as usize));
                    } else {
                        bbox_layer.set_hovered(None);
                    }
                });
            }

            // Whole-row drag-to-reorder. Reads the row's *current* index
            // at drag-start, so it stays correct across earlier reorders.
            let drag_source = gtk::DragSource::new();
            drag_source.set_actions(gdk::DragAction::MOVE);
            let row_for_prepare = row.clone();
            drag_source.connect_prepare(move |_, _, _| {
                let index = row_for_prepare.index();
                if index < 0 {
                    return None;
                }
                Some(gdk::ContentProvider::for_value(&index.to_value()))
            });
            row.add_controller(drag_source);

            list_box.append(&row);

            text_views.push((paragraph.kind, text_view));
        }

        imp.text_views.replace(text_views);

        self.sync_focused_paragraph_from_gtk_focus();

        // Nudge the UI to ensure text boxes are the right height. Repeating
        // it for a few frames covers paragraph batches where validation needs
        // more than one frame to fully settle.
        // TODO: This still sometimes lets incorrect paragraph height through.
        // We may need to rethink this approach.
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
        self.sync_focused_paragraph_from_gtk_focus();

        if let Some(bbox_layer) = imp.bbox_layer.get() {
            bbox_layer.set_boxes(&[], 0.0, 0.0);
        }
    }

    /// Requests that GTK move keyboard focus to the paragraph at `index`
    /// (or away from the list entirely, for `None`).
    pub fn set_focused_paragraph(&self, index: Option<usize>) {
        // Always exit editing first, synchronously.
        self.exit_editing();

        let imp = self.imp();
        let row = index.and_then(|i| imp.paragraph_list.get().row_at_index(i as i32));

        match row {
            Some(row) => {
                if !row.grab_focus() {
                    #[cfg(debug_assertions)]
                    eprintln!("[focus] grab_focus() returned false in set_focused_paragraph({index:?})");
                }
            }
            None => {
                if let Some(root) = self.root() {
                    root.set_focus(None::<&gtk::Widget>);
                }
            }
        }
    }

    /// Updates `focused_paragraph` and the bbox layer's highlight to
    /// match whichever row (if any) currently holds real GTK keyboard
    /// focus.
    fn sync_focused_paragraph_from_gtk_focus(&self) {
        let imp = self.imp();

        let focused_row = self
            .root()
            .and_then(|root| root.focus())
            .and_then(|widget| {
                widget
                    .ancestor(gtk::ListBoxRow::static_type())
                    .and_downcast::<gtk::ListBoxRow>()
            });

        // Exit editing only if focus moved to a genuinely different
        // paragraph (or nowhere).
        let editing_row = imp
            .text_views
            .borrow()
            .iter()
            .find(|(_, tv)| tv.is_editable())
            .and_then(|(_, tv)| tv.ancestor(gtk::ListBoxRow::static_type()))
            .and_downcast::<gtk::ListBoxRow>();

        if editing_row.is_some() && focused_row != editing_row {
            self.exit_editing();
        }

        let count = imp.text_views.borrow().len();
        let index = focused_row
            .map(|row| row.index().max(0) as usize)
            .filter(|&i| i < count);
        imp.focused_paragraph.set(index);

        if let Some(bbox_layer) = imp.bbox_layer.get() {
            bbox_layer.set_focused(index);
        }
    }

    /// Moves the paragraph at `from` to `to`, in response to a completed
    /// drag-reorder in the output pane.
    fn reorder_paragraph(&self, from: usize, to: usize) {
        if from == to {
            return;
        }

        let imp = self.imp();
        let list_box = imp.paragraph_list.get();

        let count = imp.text_views.borrow().len();
        if from >= count || to >= count {
            return;
        }

        let Some(row) = list_box.row_at_index(from as i32) else {
            return;
        };
        list_box.remove(&row);
        list_box.insert(&row, to as i32);

        {
            let mut text_views = imp.text_views.borrow_mut();
            let item = text_views.remove(from);
            text_views.insert(to, item);
        }

        imp.focused_paragraph
            .set(reindex_after_move(imp.focused_paragraph.get(), from, to));

        if let Some(bbox_layer) = imp.bbox_layer.get() {
            bbox_layer.reorder_box(from, to);
        }
    }

    /// Merges the paragraph at `from` into the paragraph at `into`: `into`
    /// keeps its position and its text gains `from`'s text appended (via
    /// `merged_text`, which decides whether a space belongs at the join),
    /// while `from` is removed entirely.
    fn merge_paragraph(&self, from: usize, into: usize) {
        if from == into {
            return;
        }

        let imp = self.imp();
        let list_box = imp.paragraph_list.get();

        let count = imp.text_views.borrow().len();
        if from >= count || into >= count {
            return;
        }

        let merged = {
            let text_views = imp.text_views.borrow();
            let (from_kind, from_view) = &text_views[from];
            let (into_kind, into_view) = &text_views[into];
            if !from_kind.is_editable() || !into_kind.is_editable() {
                return;
            }
            merged_text(&text_view_text(into_view), &text_view_text(from_view))
        };

        let Some(from_row) = list_box.row_at_index(from as i32) else {
            return;
        };
        list_box.remove(&from_row);

        {
            let mut text_views = imp.text_views.borrow_mut();
            text_views.remove(from);
        }

        let into_after_removal = if into > from { into - 1 } else { into };
        if let Some((_, text_view)) = imp.text_views.borrow().get(into_after_removal) {
            text_view.buffer().set_text(&merged);
        }

        imp.focused_paragraph
            .set(reindex_after_merge(imp.focused_paragraph.get(), from, into));

        if let Some(bbox_layer) = imp.bbox_layer.get() {
            bbox_layer.merge_box(from, into);
        }
    }

    /// Deletes the currently focused paragraph, but only when it isn't
    /// actively being edited (in which case Delete should behave as
    /// ordinary forward-delete inside the TextView instead).
    fn delete_focused_paragraph(&self) -> bool {
        let imp = self.imp();
        let Some(index) = imp.focused_paragraph.get() else {
            return false;
        };

        let is_editing = imp
            .text_views
            .borrow()
            .get(index)
            .is_some_and(|(_, text_view)| text_view.is_editable());
        if is_editing {
            return false;
        }

        self.delete_paragraph(index);
        true
    }

    /// Deletes the paragraph at `index` entirely: its row, its
    /// `text_views` entry, and its bounding box in the bbox layer. Then
    /// moves keyboard focus to whichever paragraph now occupies the old
    /// position (the one that was "next" before the deletion), or the
    /// previous one if the deleted paragraph was last, or nowhere if the
    /// list is now empty.
    fn delete_paragraph(&self, index: usize) {
        let imp = self.imp();
        let list_box = imp.paragraph_list.get();

        let count = imp.text_views.borrow().len();
        if index >= count {
            return;
        }

        if let Some(row) = list_box.row_at_index(index as i32) {
            list_box.remove(&row);
        }

        imp.text_views.borrow_mut().remove(index);

        if let Some(bbox_layer) = imp.bbox_layer.get() {
            bbox_layer.remove_box(index);
        }

        let remaining = count - 1;
        let next_index = if index < remaining {
            Some(index)
        } else if remaining > 0 {
            Some(remaining - 1)
        } else {
            None
        };

        match next_index.and_then(|i| list_box.row_at_index(i as i32)) {
            Some(row) => {
                if !row.grab_focus() {
                    #[cfg(debug_assertions)]
                    eprintln!(
                        "[focus] grab_focus() returned false in delete_paragraph, next_index={next_index:?}"
                    );
                }
            }
            None => {
                if let Some(root) = self.root() {
                    root.set_focus(None::<&gtk::Widget>);
                }
            }
        }
    }

    /// Activates editing for the currently focused paragraph, if any and
    /// if its kind supports editing (see `activate_paragraph_editing`).
    fn activate_focused_paragraph_editing(&self) -> bool {
        let Some(index) = self.imp().focused_paragraph.get() else {
            return false;
        };

        let is_editable_kind = self
            .imp()
            .text_views
            .borrow()
            .get(index)
            .is_some_and(|(kind, _)| kind.is_editable());
        if !is_editable_kind {
            return false;
        }

        self.activate_paragraph_editing(index, None);
        true
    }

    /// Activates in-place editing for the paragraph at `index`, entered via
    /// double-click (passing the click position) or Return/Enter (passing
    /// `None`, via `activate_focused_paragraph_editing`). No-ops for
    /// non-editable kinds (tables, formulas, and other structured content
    /// that isn't meant to be hand-edited).
    fn activate_paragraph_editing(&self, index: usize, click_pos: Option<(f64, f64)>) {
        let text_views = self.imp().text_views.borrow();
        let Some((kind, text_view)) = text_views.get(index) else {
            return;
        };
        if !kind.is_editable() {
            return;
        }

        text_view.set_can_target(true);
        text_view.set_editable(true);
        text_view.set_cursor_visible(true);
        if !text_view.grab_focus() {
            #[cfg(debug_assertions)]
            eprintln!("[focus] grab_focus() returned false in activate_paragraph_editing({index})");
        }

        if let Some((x, y)) = click_pos {
            self.place_cursor_at_click(text_view, x, y);
        }
    }

    /// Places `text_view`'s cursor at the buffer position under `(x, y)`,
    /// given in `paragraph_list`'s own coordinate space.
    fn place_cursor_at_click(&self, text_view: &gtk::TextView, x: f64, y: f64) {
        let list_box = self.imp().paragraph_list.get();
        let point = gtk::graphene::Point::new(x as f32, y as f32);
        let Some(point) = list_box.compute_point(text_view, &point) else {
            return;
        };

        let (buf_x, buf_y) = text_view.window_to_buffer_coords(
            gtk::TextWindowType::Widget,
            point.x() as i32,
            point.y() as i32,
        );

        if let Some(iter) = text_view.iter_at_location(buf_x, buf_y) {
            text_view.buffer().place_cursor(&iter);
        }
    }

    /// Deactivates whichever paragraph is currently being edited (if any).
    fn exit_editing(&self) {
        let text_views = self.imp().text_views.borrow();
        if let Some((_, text_view)) = text_views.iter().find(|(_, tv)| tv.is_editable()) {
            deactivate_paragraph_editing(text_view);
        }
    }

    /// Where a drag currently hovering at `y` (in `list_box`'s own
    /// coordinate space) would land if dropped.
    fn drop_zone(&self, list_box: &gtk::ListBox, y: f64) -> DropZone {
        const EDGE_FRACTION: f64 = 0.25;

        let count = self.imp().text_views.borrow().len();

        let Some(row) = list_box.row_at_y(y as i32) else {
            return DropZone::Insert(count);
        };
        let index = row.index().max(0) as usize;

        let Some(bounds) = row.compute_bounds(list_box) else {
            return DropZone::Insert(index);
        };
        let height = bounds.height() as f64;
        if height <= 0.0 {
            return DropZone::Insert(index);
        }
        let relative = (y - bounds.y() as f64) / height;

        if relative < EDGE_FRACTION {
            DropZone::Insert(index)
        } else if relative > 1.0 - EDGE_FRACTION {
            DropZone::Insert((index + 1).min(count))
        } else {
            DropZone::Merge(index)
        }
    }

    /// Shows (or, given `None`, clears) a live indicator of where a
    /// paragraph drag would land if dropped.
    fn set_drop_indicator(&self, zone: Option<DropZone>) {
        let imp = self.imp();
        let list_box = imp.paragraph_list.get();
        let count = imp.text_views.borrow().len();

        // This runs on every pointer-motion event during a drag, so it
        // matters that it not do O(n) work (scanning + CSS-toggling every
        // row) per event. At most one row ever carries an indicator class
        // at a time, so instead we just remember which row that was and
        // clear only it, rather than re-scanning the whole list.
        let previous_indicator_index = imp
            .drop_indicator
            .take()
            .and_then(|previous| previous.indicator_row(count));
        if let Some(index) = previous_indicator_index {
            if let Some(row) = list_box.row_at_index(index as i32) {
                row.remove_css_class("paragraph-drop-before");
                row.remove_css_class("paragraph-drop-after");
                row.remove_css_class("paragraph-drop-merge");
            }
        }

        if let Some(zone) = zone {
            match zone {
                DropZone::Insert(index) if index < count => {
                    if let Some(row) = list_box.row_at_index(index as i32) {
                        row.add_css_class("paragraph-drop-before");
                    }
                }
                DropZone::Insert(_) if count > 0 => {
                    if let Some(row) = list_box.row_at_index((count - 1) as i32) {
                        row.add_css_class("paragraph-drop-after");
                    }
                }
                DropZone::Insert(_) => {}
                DropZone::Merge(index) => {
                    if let Some(row) = list_box.row_at_index(index as i32) {
                        row.add_css_class("paragraph-drop-merge");
                    }
                }
            }
        }

        imp.drop_indicator.set(zone);
    }

    /// Snapshot of each paragraph's current (possibly user-edited) text,
    /// paired with its layout kind for copy and export.
    fn paragraph_data(&self) -> Vec<(ParagraphKind, String)> {
        self.imp()
            .text_views
            .borrow()
            .iter()
            .map(|(kind, text_view)| (*kind, text_view_text(text_view)))
            .collect()
    }

    pub fn copy_text(&self) {
        let text = crate::markdown::paragraphs_to_markdown(&self.paragraph_data());
        self.clipboard().set_text(&text);
    }

    /// Renders the page's current (corrected) content as Markdown.
    pub fn export_markdown(&self) -> String {
        crate::markdown::paragraphs_to_markdown(&self.paragraph_data())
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
}