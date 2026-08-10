/* zoom_view.rs
 *
 * Copyright 2026 Haydn Trowell
 *
 * Zoom/pan behavior in this file is ported from Gradia's GradiaZoomController
 * (gradia/overlay/zoom_controller.py), Copyright (C) 2025 tfuxu, Alexander
 * Vanhee, also licensed GPL-3.0-or-later: https://github.com/tfuxu/Gradia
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

use gtk::{gdk, glib, graphene, prelude::*, subclass::prelude::*};
use std::{
    cell::{Cell, RefCell},
    sync::OnceLock,
    time::Duration,
};

mod imp {
    use super::*;

    #[derive(Debug)]
    pub struct MojitoriZoomView {
        pub zoom_level: Cell<f64>,
        pub manual_scale: Cell<Option<f64>>,
        pub min_zoom: Cell<f64>,
        pub max_zoom: Cell<f64>,
        pub pan_x: Cell<f64>,
        pub pan_y: Cell<f64>,
        pub mouse_x: Cell<f64>,
        pub mouse_y: Cell<f64>,
        pub gesture_start_zoom: Cell<f64>,
        pub drag_start_x: Cell<f64>,
        pub drag_start_y: Cell<f64>,
        pub is_dragging: Cell<bool>,
        pub animation_tick_id: RefCell<Option<glib::SourceId>>,
        pub child: RefCell<Option<gtk::Widget>>,
        pub picture: RefCell<Option<gtk::Picture>>,
        pub last_size: Cell<(i32, i32)>,
    }

    impl Default for MojitoriZoomView {
        fn default() -> Self {
            Self {
                zoom_level: Cell::new(1.0),
                manual_scale: Cell::new(None),
                min_zoom: Cell::new(0.25),
                max_zoom: Cell::new(4.0),
                pan_x: Cell::new(0.0),
                pan_y: Cell::new(0.0),
                mouse_x: Cell::new(0.0),
                mouse_y: Cell::new(0.0),
                gesture_start_zoom: Cell::new(1.0),
                drag_start_x: Cell::new(0.0),
                drag_start_y: Cell::new(0.0),
                is_dragging: Cell::new(false),
                animation_tick_id: RefCell::new(None),
                child: RefCell::new(None),
                picture: RefCell::new(None),
                last_size: Cell::new((0, 0)),
            }
        }
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MojitoriZoomView {
        const NAME: &'static str = "MojitoriZoomView";
        type Type = super::MojitoriZoomView;
        type ParentType = gtk::Widget;

        fn class_init(klass: &mut Self::Class) {
            klass.set_layout_manager_type::<gtk::BinLayout>();
        }
    }

    impl ObjectImpl for MojitoriZoomView {
        fn signals() -> &'static [glib::subclass::Signal] {
            static SIGNALS: OnceLock<Vec<glib::subclass::Signal>> = OnceLock::new();
            SIGNALS.get_or_init(|| {
                vec![
                    glib::subclass::Signal::builder("zoom-changed")
                        .param_types([f64::static_type()])
                        .build(),
                ]
            })
        }

        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();

            obj.set_focusable(true);
            obj.set_can_focus(true);
            obj.add_css_class("zoom-view");
            obj.set_overflow(gtk::Overflow::Hidden);

            obj.setup_controllers();
        }

        fn dispose(&self) {
            if let Some(child) = self.child.take() {
                child.unparent();
            }
        }
    }

    impl WidgetImpl for MojitoriZoomView {
        fn snapshot(&self, snapshot: &gtk::Snapshot) {
            let obj = self.obj();
            let width = obj.width() as f32;
            let height = obj.height() as f32;

            let current_size = (obj.width(), obj.height());
            if self.last_size.get() != current_size {
                self.last_size.set(current_size);
                obj.sync_zoom_level_for_size(current_size.0 as f64, current_size.1 as f64);
                obj.constrain_pan();
                // Deferred rather than emitted directly here.
                let obj_weak = obj.downgrade();
                glib::idle_add_local_once(move || {
                    if let Some(obj) = obj_weak.upgrade() {
                        obj.notify_zoom_changed();
                    }
                });
            }

            if width <= 0.0 || height <= 0.0 {
                return;
            }

            let zoom = self.zoom_level.get() as f32;
            let pan_x = self.pan_x.get() as f32;
            let pan_y = self.pan_y.get() as f32;

            snapshot.save();
            snapshot.translate(&graphene::Point::new(
                width / 2.0 + pan_x,
                height / 2.0 + pan_y,
            ));
            snapshot.scale(zoom, zoom);
            snapshot.translate(&graphene::Point::new(-width / 2.0, -height / 2.0));

            let mut child = obj.first_child();
            while let Some(c) = child {
                obj.snapshot_child(&c, snapshot);
                child = c.next_sibling();
            }

            snapshot.restore();
        }
    }
}

glib::wrapper! {
    pub struct MojitoriZoomView(ObjectSubclass<imp::MojitoriZoomView>)
        @extends gtk::Widget,
        @implements gtk::Accessible, gtk::Buildable, gtk::ConstraintTarget;
}

impl Default for MojitoriZoomView {
    fn default() -> Self {
        Self::new()
    }
}

impl MojitoriZoomView {
    pub fn new() -> Self {
        glib::Object::builder().build()
    }

    /// Sets the GtkOverlay wrapping the picture.
    pub fn set_child(&self, child: impl IsA<gtk::Widget>) {
        let child = child.upcast::<gtk::Widget>();
        if let Some(old) = self.imp().child.take() {
            old.unparent();
        }
        child.set_parent(self);
        self.imp().child.replace(Some(child));
    }

    /// Separately remembers which widget is the actual picture.
    pub fn set_picture(&self, picture: &gtk::Picture) {
        self.imp().picture.replace(Some(picture.clone()));
    }

    pub fn zoom_level(&self) -> f64 {
        self.imp().zoom_level.get()
    }

    pub fn min_zoom(&self) -> f64 {
        self.imp().min_zoom.get()
    }

    pub fn max_zoom(&self) -> f64 {
        self.imp().max_zoom.get()
    }

    pub fn connect_zoom_changed<F: Fn(&Self, f64) + 'static>(&self, f: F) -> glib::SignalHandlerId {
        self.connect_local("zoom-changed", false, move |values| {
            let widget = values[0].get::<Self>().unwrap();
            let zoom = values[1].get::<f64>().unwrap();
            f(&widget, zoom);
            None
        })
    }

    fn notify_zoom_changed(&self) {
        self.emit_by_name::<()>("zoom-changed", &[&self.imp().zoom_level.get()]);
    }

    pub fn zoom_in(&self) {
        self.animate_zoom_by_factor(1.2);
    }

    pub fn zoom_out(&self) {
        self.animate_zoom_by_factor(0.8);
    }

    pub fn reset_zoom(&self) {
        self.imp().manual_scale.set(None);
        self.animate_to(1.0, 0.0, 0.0, 150.0);
    }

    pub fn pan(&self, dx: f64, dy: f64) {
        if (self.imp().zoom_level.get() - 1.0).abs() < 0.01 {
            return;
        }
        let target_x = self.imp().pan_x.get() + dx;
        let target_y = self.imp().pan_y.get() + dy;
        self.animate_to(self.imp().zoom_level.get(), target_x, target_y, 150.0);
    }

    fn animate_zoom_by_factor(&self, factor: f64) {
        self.animate_to_display_scale(self.display_scale() * factor, 150.0);
    }

    /// Jumps straight to a specific real-world percentage.
    pub fn set_display_scale(&self, target_scale: f64) {
        self.animate_to_display_scale(target_scale, 150.0);
    }

    /// The single place that actually applies a new zoom target, in
    /// absolute display-scale (real, pixel-for-pixel percentage) terms.
    fn animate_to_display_scale(&self, target_scale: f64, duration_ms: f64) {
        let imp = self.imp();
        let target_scale = target_scale.clamp(imp.min_zoom.get(), imp.max_zoom.get());
        let old_zoom = imp.zoom_level.get();

        imp.manual_scale.set(Some(target_scale));
        let fit_scale = self.fit_scale();
        let target_zoom = if fit_scale > 0.0 {
            target_scale / fit_scale
        } else {
            old_zoom
        };

        if (target_zoom - old_zoom).abs() < f64::EPSILON {
            return;
        }

        let (center_x, center_y) = self.image_center_point();
        let width = self.width() as f64;
        let height = self.height() as f64;
        let widget_center_x = width / 2.0;
        let widget_center_y = height / 2.0;

        let old_content_x = center_x - widget_center_x - imp.pan_x.get();
        let old_content_y = center_y - widget_center_y - imp.pan_y.get();

        let zoom_ratio = target_zoom / old_zoom;
        let target_pan_x = center_x - widget_center_x - old_content_x * zoom_ratio;
        let target_pan_y = center_y - widget_center_y - old_content_y * zoom_ratio;

        self.animate_to(target_zoom, target_pan_x, target_pan_y, duration_ms);
    }

    fn transformed_bounds(&self) -> (f64, f64, f64, f64) {
        let (content_x, content_y, content_width, content_height) = self.content_bounds();
        let center_x = self.width() as f64 / 2.0;
        let center_y = self.height() as f64 / 2.0;

        let imp = self.imp();
        let zoom = imp.zoom_level.get();
        let rel_x = content_x - center_x;
        let rel_y = content_y - center_y;

        let transformed_x = center_x + rel_x * zoom + imp.pan_x.get();
        let transformed_y = center_y + rel_y * zoom + imp.pan_y.get();

        (
            transformed_x,
            transformed_y,
            content_width * zoom,
            content_height * zoom,
        )
    }

    fn image_center_point(&self) -> (f64, f64) {
        let (x, y, w, h) = self.transformed_bounds();
        (x + w / 2.0, y + h / 2.0)
    }

    fn animate_to(&self, target_zoom: f64, target_pan_x: f64, target_pan_y: f64, duration_ms: f64) {
        let imp = self.imp();

        if let Some(id) = imp.animation_tick_id.take() {
            id.remove();
        }

        let start_zoom = imp.zoom_level.get();
        let start_pan_x = imp.pan_x.get();
        let start_pan_y = imp.pan_y.get();
        let start_time = glib::monotonic_time();

        let widget = self.clone();
        let id = glib::timeout_add_local(Duration::from_millis(16), move || {
            let elapsed = (glib::monotonic_time() - start_time) as f64 / 1000.0;
            let t = (elapsed / duration_ms).min(1.0);
            let ease = 1.0 - (1.0 - t).powi(3);

            let imp = widget.imp();
            imp.zoom_level
                .set(start_zoom + (target_zoom - start_zoom) * ease);
            imp.pan_x
                .set(start_pan_x + (target_pan_x - start_pan_x) * ease);
            imp.pan_y
                .set(start_pan_y + (target_pan_y - start_pan_y) * ease);

            widget.constrain_pan();
            widget.queue_draw();
            widget.notify_zoom_changed();

            if t < 1.0 {
                glib::ControlFlow::Continue
            } else {
                widget.imp().animation_tick_id.take();
                glib::ControlFlow::Break
            }
        });

        imp.animation_tick_id.replace(Some(id));
    }

    /// The ratio of on-screen pixels to image pixels at the current zoom.
    /// "auto".
    pub fn display_scale(&self) -> f64 {
        self.imp()
            .manual_scale
            .get()
            .unwrap_or_else(|| self.fit_scale())
    }

    /// The scale that fits the image to a `width`x`height` pane.
    fn fit_scale_for_size(&self, width: f64, height: f64) -> f64 {
        let Some((image_width, image_height)) = self.picture_intrinsic_size() else {
            return 1.0;
        };
        if width <= 0.0 || height <= 0.0 {
            return 1.0;
        }
        (width / image_width).min(height / image_height)
    }

    fn fit_scale(&self) -> f64 {
        self.fit_scale_for_size(self.width() as f64, self.height() as f64)
    }

    /// Recomputes the cached `zoom_level`.
    fn sync_zoom_level_for_size(&self, width: f64, height: f64) {
        let imp = self.imp();
        let fit_scale = self.fit_scale_for_size(width, height);
        let target_scale = imp.manual_scale.get().unwrap_or(fit_scale);
        imp.zoom_level.set(if fit_scale > 0.0 {
            target_scale / fit_scale
        } else {
            1.0
        });
    }

    /// `sync_zoom_level_for_size` using the widget's own current
    /// `self.width()`/`self.height()`.
    fn sync_zoom_level(&self) {
        self.sync_zoom_level_for_size(self.width() as f64, self.height() as f64);
    }

    /// Resyncs `zoom_level`/pan and re-emits `zoom-changed` for anything
    /// derived from `display_scale()` (the zoom percentage label) when
    /// something other than a real zoom action changes what that reports.
    pub fn refresh_zoom_display(&self) {
        self.sync_zoom_level();
        self.constrain_pan();
        self.notify_zoom_changed();
    }

    fn setup_controllers(&self) {
        let zoom_gesture = gtk::GestureZoom::new();
        let widget = self.clone();
        zoom_gesture.connect_begin(move |_, _| {
            widget
                .imp()
                .gesture_start_zoom
                .set(widget.imp().zoom_level.get());
        });
        let widget = self.clone();
        zoom_gesture.connect_scale_changed(move |gesture, scale| {
            widget.handle_zoom_changed(gesture, scale);
        });
        self.add_controller(zoom_gesture);

        let drag_gesture = gtk::GestureDrag::new();
        drag_gesture.set_button(gdk::BUTTON_MIDDLE);
        let widget = self.clone();
        drag_gesture.connect_drag_begin(move |_, _, _| {
            widget.handle_drag_begin();
        });
        let widget = self.clone();
        drag_gesture.connect_drag_update(move |_, offset_x, offset_y| {
            widget.handle_drag_update(offset_x, offset_y);
        });
        let widget = self.clone();
        drag_gesture.connect_drag_end(move |_, _, _| {
            widget.handle_drag_end();
        });
        self.add_controller(drag_gesture);

        let scroll_controller = gtk::EventControllerScroll::new(
            gtk::EventControllerScrollFlags::VERTICAL | gtk::EventControllerScrollFlags::HORIZONTAL,
        );
        let widget = self.clone();
        scroll_controller
            .connect_scroll(move |controller, dx, dy| widget.handle_scroll(controller, dx, dy));
        self.add_controller(scroll_controller);

        let motion_controller = gtk::EventControllerMotion::new();
        let widget = self.clone();
        motion_controller.connect_motion(move |_, x, y| {
            widget.imp().mouse_x.set(x);
            widget.imp().mouse_y.set(y);
        });
        self.add_controller(motion_controller);

        let click_gesture = gtk::GestureClick::new();
        let widget = self.clone();
        click_gesture.connect_pressed(move |_, _, _, _| {
            widget.grab_focus();
        });
        self.add_controller(click_gesture);
    }

    fn handle_zoom_changed(&self, gesture: &gtk::GestureZoom, scale: f64) {
        let current = self.imp().zoom_level.get();
        let target = self.imp().gesture_start_zoom.get() * scale;
        let factor = if current > 0.0 { target / current } else { 1.0 };

        if let Some((center_x, center_y)) = gesture.bounding_box_center() {
            self.zoom_at_point(factor, center_x, center_y);
        }
    }

    fn handle_scroll(
        &self,
        controller: &gtk::EventControllerScroll,
        dx: f64,
        dy: f64,
    ) -> glib::Propagation {
        let modifiers = controller.current_event_state();

        if modifiers.contains(gdk::ModifierType::SHIFT_MASK)
            && modifiers.contains(gdk::ModifierType::CONTROL_MASK)
        {
            return glib::Propagation::Proceed;
        }

        if modifiers.contains(gdk::ModifierType::CONTROL_MASK) {
            let factor = if dy < 0.0 { 1.1 } else { 0.9 };
            let (mouse_x, mouse_y) = (self.imp().mouse_x.get(), self.imp().mouse_y.get());
            self.zoom_at_point(factor, mouse_x, mouse_y);
            return glib::Propagation::Stop;
        }

        // Not zoomed in, let a plain scroll propagate rather than eating it.
        if (self.imp().zoom_level.get() - 1.0).abs() < 0.01 {
            return glib::Propagation::Proceed;
        }

        let scroll_speed = 30.0;
        if modifiers.contains(gdk::ModifierType::SHIFT_MASK) {
            self.imp()
                .pan_x
                .set(self.imp().pan_x.get() - dy * scroll_speed);
            self.imp()
                .pan_y
                .set(self.imp().pan_y.get() - dx * scroll_speed);
        } else {
            self.imp()
                .pan_y
                .set(self.imp().pan_y.get() - dy * scroll_speed);
            self.imp()
                .pan_x
                .set(self.imp().pan_x.get() - dx * scroll_speed);
        }

        self.constrain_pan();
        self.queue_draw();
        glib::Propagation::Proceed
    }

    fn handle_drag_begin(&self) {
        self.imp().drag_start_x.set(self.imp().pan_x.get());
        self.imp().drag_start_y.set(self.imp().pan_y.get());
        self.imp().is_dragging.set(true);
        self.set_cursor(gdk::Cursor::from_name("grabbing", None).as_ref());
    }

    fn handle_drag_update(&self, offset_x: f64, offset_y: f64) {
        if !self.imp().is_dragging.get() {
            return;
        }
        self.imp()
            .pan_x
            .set(self.imp().drag_start_x.get() + offset_x);
        self.imp()
            .pan_y
            .set(self.imp().drag_start_y.get() + offset_y);
        self.constrain_pan();
        self.queue_draw();
    }

    fn handle_drag_end(&self) {
        self.imp().is_dragging.set(false);
        self.set_cursor(None);
    }

    fn zoom_at_point(&self, factor: f64, center_x: f64, center_y: f64) {
        let imp = self.imp();
        let old_zoom = imp.zoom_level.get();
        let target_scale =
            (self.display_scale() * factor).clamp(imp.min_zoom.get(), imp.max_zoom.get());
        imp.manual_scale.set(Some(target_scale));

        let fit_scale = self.fit_scale();
        let new_zoom = if fit_scale > 0.0 {
            target_scale / fit_scale
        } else {
            old_zoom
        };

        if (new_zoom - old_zoom).abs() < f64::EPSILON {
            return;
        }

        let width = self.width() as f64;
        let height = self.height() as f64;
        let widget_center_x = width / 2.0;
        let widget_center_y = height / 2.0;

        let old_content_x = center_x - widget_center_x - imp.pan_x.get();
        let old_content_y = center_y - widget_center_y - imp.pan_y.get();

        let zoom_ratio = new_zoom / old_zoom;
        let new_content_x = old_content_x * zoom_ratio;
        let new_content_y = old_content_y * zoom_ratio;

        imp.zoom_level.set(new_zoom);
        imp.pan_x.set(center_x - widget_center_x - new_content_x);
        imp.pan_y.set(center_y - widget_center_y - new_content_y);

        self.constrain_pan();
        self.queue_draw();
        self.notify_zoom_changed();
    }

    /// The image's intrinsic size, if a picture has been set and it has one.
    fn picture_intrinsic_size(&self) -> Option<(f64, f64)> {
        let picture = self.imp().picture.borrow().clone()?;
        let paintable = picture.paintable()?;
        let width = paintable.intrinsic_width();
        let height = paintable.intrinsic_height();
        (width > 0 && height > 0).then_some((width as f64, height as f64))
    }

    /// Converts a raw pointer position.
    pub fn widget_point_to_image(&self, widget_x: f64, widget_y: f64) -> Option<(f64, f64)> {
        let imp = self.imp();
        let width = self.width() as f64;
        let height = self.height() as f64;
        if width <= 0.0 || height <= 0.0 {
            return None;
        }

        let zoom = imp.zoom_level.get();
        let pan_x = imp.pan_x.get();
        let pan_y = imp.pan_y.get();

        // Invert snapshot()'s translate(w/2+pan) -> scale(zoom) -> translate(-w/2).
        let local_x = (widget_x - width / 2.0 - pan_x) / zoom + width / 2.0;
        let local_y = (widget_y - height / 2.0 - pan_y) / zoom + height / 2.0;

        // Invert the letterbox ("contain") fit to land in image-pixel space.
        let (image_width, _) = self.picture_intrinsic_size()?;
        let (content_x, content_y, content_width, content_height) = self.content_bounds();
        if content_width <= 0.0 || content_height <= 0.0 {
            return None;
        }
        let scale = content_width / image_width; // == content_height / image_height

        let image_x = (local_x - content_x) / scale;
        let image_y = (local_y - content_y) / scale;

        Some((image_x, image_y))
    }

    /// Where the image sits, fit to the widget at zoom-level 1.0.
    fn content_bounds(&self) -> (f64, f64, f64, f64) {
        let width = self.width() as f64;
        let height = self.height() as f64;

        let Some((image_width, image_height)) = self.picture_intrinsic_size() else {
            return (0.0, 0.0, width, height);
        };

        let scale = (width / image_width).min(height / image_height);
        let content_width = image_width * scale;
        let content_height = image_height * scale;
        let content_x = (width - content_width) / 2.0;
        let content_y = (height - content_height) / 2.0;

        (content_x, content_y, content_width, content_height)
    }

    fn constrain_pan(&self) {
        let imp = self.imp();
        let width = self.width() as f64;
        let height = self.height() as f64;

        if width <= 0.0 || height <= 0.0 {
            return;
        }

        let zoom = imp.zoom_level.get();

        if self.picture_intrinsic_size().is_some() {
            let (_, _, content_width, content_height) = self.content_bounds();
            let transformed_width = content_width * zoom;
            let transformed_height = content_height * zoom;

            let bounds = |transformed: f64, viewport: f64| -> (f64, f64) {
                if transformed > viewport {
                    let offset = (transformed - viewport) / 2.0;
                    (-offset, offset)
                } else {
                    (0.0, 0.0)
                }
            };

            let (min_pan_x, max_pan_x) = bounds(transformed_width, width);
            let (min_pan_y, max_pan_y) = bounds(transformed_height, height);

            imp.pan_x.set(imp.pan_x.get().clamp(min_pan_x, max_pan_x));
            imp.pan_y.set(imp.pan_y.get().clamp(min_pan_y, max_pan_y));
        }

        // No picture yet (still loading); fall back to a plain whole-widget
        // clamp so there's still some sane bound.
        let overpan_x = width / 2.0;
        let overpan_y = height / 2.0;
        let range_x = ((width * zoom - width) / 2.0).max(0.0);
        let range_y = ((height * zoom - height) / 2.0).max(0.0);
        let max_pan_x = range_x + overpan_x;
        let max_pan_y = range_y + overpan_y;

        imp.pan_x.set(imp.pan_x.get().clamp(-max_pan_x, max_pan_x));
        imp.pan_y.set(imp.pan_y.get().clamp(-max_pan_y, max_pan_y));
    }
}
