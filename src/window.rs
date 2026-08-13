/* window.rs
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

use adw::subclass::prelude::*;
use gettextrs::gettext;
use gtk::{gdk, gio, glib, prelude::*};
use oar_ocr::{
    core::config::onnx::{OrtExecutionProvider, OrtSessionConfig},
    domain::structure::{LayoutElementType, StructureResult},
    prelude::*,
};
use std::{
    path::PathBuf,
    sync::{Arc, OnceLock, mpsc},
};

use crate::page::{MojitoriPage, ParagraphBox, ParagraphKind};

mod imp {
    use super::*;

    #[derive(Debug, Default, gtk::CompositeTemplate)]
    #[template(resource = "/net/trowell/mojitori/gtk/window.ui")]
    pub struct MojitoriWindow {
        #[template_child]
        pub toast_overlay: TemplateChild<adw::ToastOverlay>,
        #[template_child]
        pub window_stack: TemplateChild<gtk::Stack>,
        #[template_child]
        pub tab_view: TemplateChild<adw::TabView>,
        #[template_child]
        pub browser_title: TemplateChild<adw::WindowTitle>,
        #[template_child]
        pub save_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub save_button_start: TemplateChild<gtk::Button>,
        #[template_child]
        pub copy_button: TemplateChild<gtk::Button>,
        #[template_child]
        pub copy_button_start: TemplateChild<gtk::Button>,
    }

    #[glib::object_subclass]
    impl ObjectSubclass for MojitoriWindow {
        const NAME: &'static str = "MojitoriWindow";
        type Type = super::MojitoriWindow;
        type ParentType = adw::ApplicationWindow;

        fn class_init(klass: &mut Self::Class) {
            klass.bind_template();

            klass.install_action("window.open", None, |window, _, _| {
                window.open_dialog();
            });

            klass.install_action("window.close-tab", None, |window, _, _| {
                window.close_current_tab();
            });

            klass.add_binding(gdk::Key::w, gdk::ModifierType::CONTROL_MASK, |window| {
                window.close_current_tab();
                glib::Propagation::Stop
            });
        }
        fn instance_init(obj: &glib::subclass::InitializingObject<Self>) {
            obj.init_template();
        }
    }

    impl ObjectImpl for MojitoriWindow {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.setup_tab_view();
            obj.setup_copy_button();
            obj.setup_drop_target();
            obj.update_page_actions();
        }
    }
    impl WidgetImpl for MojitoriWindow {}
    impl WindowImpl for MojitoriWindow {}
    impl ApplicationWindowImpl for MojitoriWindow {}
    impl AdwApplicationWindowImpl for MojitoriWindow {}
}

glib::wrapper! {
    pub struct MojitoriWindow(ObjectSubclass<imp::MojitoriWindow>)
        @extends gtk::Widget, gtk::Window, gtk::ApplicationWindow, adw::ApplicationWindow,
        @implements gio::ActionGroup, gio::ActionMap, gtk::Accessible, gtk::Buildable,
                    gtk::ConstraintTarget, gtk::Native, gtk::Root, gtk::ShortcutManager;
}

fn models_dir() -> PathBuf {
    let flatpak_path = PathBuf::from("/app/share/net.trowell.mojitori/models");
    if flatpak_path.exists() {
        flatpak_path
    } else {
        // Fallback
        PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/models")
    }
}

// Lazily built and cached for the lifetime of the process.
fn get_structure() -> Result<Arc<OARStructure>, String> {
    static STRUCTURE_ENGINE: OnceLock<Result<Arc<OARStructure>, String>> = OnceLock::new();

    STRUCTURE_ENGINE
        .get_or_init(|| {
            let models = models_dir();
            let layout = models.join("layout/pp-doclayoutv3.onnx");
            let det = models.join("det/inference.onnx");
            let rec = models.join("rec/inference.onnx");
            let dict = models.join("rec/ppocrv6_dict.txt");
            let doc_ori = models.join("doc_ori/PP-LCNet_x1_0_doc_ori_infer.onnx");
            let textline_ori = models.join("textline_ori/PP-LCNet_x1_0_textline_ori_infer.onnx");
            // TODO: Consider dropping UVDOC, see below.
            //let uvdoc = models.join("uvdoc/uvdoc.onnx");
            let table_cls = models.join("table/pp-lcnet_x1_0_table_cls.onnx");
            let table_structure = models.join("table/slanet.onnx");
            let table_structure_dict = models.join("table/table_structure_dict_ch.txt");

            // Try the Intel NPU via OpenVINO first. ONNX Runtime falls back
            // to GPU for anything the NPU plugin can't run, and falls back
            // to CPU entirely if the EP can't initialize at all.
            let ort_config = OrtSessionConfig::new()
                .with_execution_providers(vec![
                    OrtExecutionProvider::OpenVINO {
                        device_type: Some("NPU".to_string()),
                        num_threads: None,
                    },
                    OrtExecutionProvider::OpenVINO {
                        device_type: Some("GPU".to_string()),
                        num_threads: None,
                    },
                    // TODO: Should we also add support for other hardware, like AMD, CUDA, the ARM NPU options, etc.?
                    OrtExecutionProvider::CPU,
                ])
                .with_log_severity_level(if cfg!(debug_assertions) { 0 } else { 3 });

            OARStructureBuilder::new(layout)
                .with_document_orientation(doc_ori)
                // FIXME: UVDOC seems to make the image rather blurry, which affects OCR quality. Is that fixable or should we drop UVDOC?
                //.with_document_rectification(uvdoc)
                .with_text_line_orientation(textline_ori)
                .with_table_classification(table_cls)
                .with_table_structure_recognition(&table_structure, "wired")
                .with_table_structure_recognition(&table_structure, "wireless")
                .table_structure_dict_path(table_structure_dict)
                .with_ocr(det, rec, dict)
                .ort_session(ort_config)
                .build()
                .map(Arc::new)
                .map_err(|e| format!("Failed to load structure analysis models: {e}"))
        })
        .clone()
}

const ORIENTATION_ANGLE_IS_CLOCKWISE: bool = false;

fn effective_clockwise_angle(angle: f32) -> i32 {
    let angle = angle.round() as i32 % 360;
    if ORIENTATION_ANGLE_IS_CLOCKWISE {
        angle
    } else {
        (360 - angle) % 360
    }
}

fn rotate_for_display(image: &image::RgbImage, orientation_angle: f32) -> Arc<image::RgbImage> {
    use image::imageops;
    let rotated = match effective_clockwise_angle(orientation_angle) {
        90 => imageops::rotate90(image),
        180 => imageops::rotate180(image),
        270 => imageops::rotate270(image),
        _ => return Arc::new(image.clone()),
    };
    Arc::new(rotated)
}

fn rotate_rect_for_display(
    rect: (f32, f32, f32, f32),
    orientation_angle: f32,
    orig_width: f32,
    orig_height: f32,
) -> (f32, f32, f32, f32) {
    let (x, y, w, h) = rect;
    match effective_clockwise_angle(orientation_angle) {
        90 => (orig_height - y - h, x, h, w),
        180 => (orig_width - x - w, orig_height - y - h, w, h),
        270 => (y, orig_width - x - w, h, w),
        _ => rect,
    }
}

fn classify_element(element_type: LayoutElementType) -> ParagraphKind {
    match element_type {
        LayoutElementType::DocTitle => ParagraphKind::DocTitle,
        LayoutElementType::ParagraphTitle => ParagraphKind::ParagraphTitle,
        LayoutElementType::Text => ParagraphKind::Text,
        LayoutElementType::Content => ParagraphKind::Content,
        LayoutElementType::Abstract => ParagraphKind::Abstract,
        LayoutElementType::Image => ParagraphKind::Image,
        LayoutElementType::Table => ParagraphKind::Table,
        LayoutElementType::Chart => ParagraphKind::Chart,
        LayoutElementType::Formula => ParagraphKind::Formula,
        LayoutElementType::FigureTitle => ParagraphKind::FigureTitle,
        LayoutElementType::TableTitle => ParagraphKind::TableTitle,
        LayoutElementType::ChartTitle => ParagraphKind::ChartTitle,
        LayoutElementType::FigureTableChartTitle => ParagraphKind::FigureTableChartTitle,
        LayoutElementType::Header => ParagraphKind::Header,
        LayoutElementType::HeaderImage => ParagraphKind::HeaderImage,
        LayoutElementType::Footer => ParagraphKind::Footer,
        LayoutElementType::FooterImage => ParagraphKind::FooterImage,
        LayoutElementType::Footnote => ParagraphKind::Footnote,
        LayoutElementType::Seal => ParagraphKind::Seal,
        LayoutElementType::Number => ParagraphKind::Number,
        LayoutElementType::Reference => ParagraphKind::Reference,
        LayoutElementType::ReferenceContent => ParagraphKind::ReferenceContent,
        LayoutElementType::Algorithm => ParagraphKind::Algorithm,
        LayoutElementType::FormulaNumber => ParagraphKind::FormulaNumber,
        LayoutElementType::AsideText => ParagraphKind::AsideText,
        LayoutElementType::List => ParagraphKind::List,
        LayoutElementType::Region => ParagraphKind::Region,
        LayoutElementType::Other => ParagraphKind::Other,
    }
}

/// Builds paragraph boxes (text + bounding box) from a structure result,
/// in reading order.
fn structure_result_to_paragraphs(
    result: &StructureResult,
    orig_width: f32,
    orig_height: f32,
) -> Vec<ParagraphBox> {
    let angle = result.orientation_angle.unwrap_or(0.0);
    let needs_rotation = angle != 0.0;

    // Precompute each element's display-space rect up front.
    let mut elements: Vec<_> = result
        .layout_elements
        .iter()
        .filter_map(|e| {
            let text = e.text.clone()?;
            let (x_min, y_min, x_max, y_max) = e.bbox.aabb();
            let rect = (x_min, y_min, x_max - x_min, y_max - y_min);
            let rect = if needs_rotation {
                rotate_rect_for_display(rect, angle, orig_width, orig_height)
            } else {
                rect
            };
            Some((e, text, rect))
        })
        .collect();

    // Flow elements (order_index present) keep the library's own reading order.
    let (mut flow, non_flow): (Vec<_>, Vec<_>) = elements
        .drain(..)
        .partition(|(e, _, _)| e.order_index.is_some());

    flow.sort_by_key(|(e, _, _)| e.order_index.unwrap());

    for item in non_flow {
        let y = item.2.1;
        let position = flow.iter().position(|f| f.2.1 >= y).unwrap_or(flow.len());
        flow.insert(position, item);
    }

    flow.into_iter()
        .map(|(e, text, rect)| {
            let kind = classify_element(e.element_type);
            ParagraphBox { rect, text, kind }
        })
        .collect()
}

type OcrResult = Result<(Arc<image::RgbImage>, Vec<ParagraphBox>), String>;
type OcrResponder = async_channel::Sender<OcrResult>;

/// One image queued for OCR, paired with a private one-shot channel back to
/// whichever future is waiting on this specific page's result.
struct OcrRequest {
    path: PathBuf,
    responder: OcrResponder,
}

// A persistent worker thread processes OCR requests one batch at a time.
fn ocr_queue() -> &'static mpsc::Sender<Vec<OcrRequest>> {
    static QUEUE: OnceLock<mpsc::Sender<Vec<OcrRequest>>> = OnceLock::new();

    QUEUE.get_or_init(|| {
        let (sender, receiver) = mpsc::channel::<Vec<OcrRequest>>();

        std::thread::spawn(move || {
            #[cfg(debug_assertions)]
            println!(
                "[OCR] worker thread started: {:?}",
                std::thread::current().id()
            );
            for batch in receiver {
                run_ocr_batch(batch);
            }
        });

        sender
    })
}

// Runs on the single persistent OCR worker thread.
fn run_ocr_batch(batch: Vec<OcrRequest>) {
    #[cfg(debug_assertions)]
    println!(
        "[OCR] start batch of {} on thread {:?}",
        batch.len(),
        std::thread::current().id()
    );

    let structure = match get_structure() {
        Ok(s) => s,
        Err(message) => {
            for request in batch {
                let _ = request.responder.send_blocking(Err(message.clone()));
            }
            return;
        }
    };

    let mut images = Vec::with_capacity(batch.len());
    let mut originals = Vec::with_capacity(batch.len());
    let mut responders = Vec::with_capacity(batch.len());

    for request in batch {
        match oar_ocr::utils::load_image(&request.path) {
            Ok(image) => {
                originals.push(Arc::new(image.clone()));
                images.push(image);
                responders.push(request.responder);
            }
            Err(e) => {
                let _ = request
                    .responder
                    .send_blocking(Err(format!("Failed to load image: {e}")));
            }
        }
    }

    if images.is_empty() {
        return;
    }

    let results = structure.predict_images(images);

    for ((result, responder), original) in results.into_iter().zip(responders.iter()).zip(originals)
    {
        match result {
            Ok(structure_result) => {
                let angle = structure_result.orientation_angle.unwrap_or(0.0);
                let (orig_width, orig_height) = (original.width() as f32, original.height() as f32);

                let display_image = match &structure_result.rectified_img {
                    Some(rectified) => rectified.clone(),
                    None if angle != 0.0 => rotate_for_display(&original, angle),
                    None => original,
                };

                let paragraphs =
                    structure_result_to_paragraphs(&structure_result, orig_width, orig_height);
                let _ = responder.send_blocking(Ok((display_image, paragraphs)));
            }
            Err(e) => {
                let _ = responder.send_blocking(Err(format!("OCR failed: {e}")));
            }
        }
    }

    #[cfg(debug_assertions)]
    println!("[OCR] batch done");
}

impl MojitoriWindow {
    pub fn new<P: IsA<gtk::Application>>(application: &P) -> Self {
        glib::Object::builder()
            .property("application", application)
            .build()
    }

    /// Closes whichever tab is currently selected or the window if there are no tabs.
    fn close_current_tab(&self) {
        let tab_view = &self.imp().tab_view;

        if tab_view.n_pages() == 0 {
            self.close();
            return;
        }

        if let Some(page) = tab_view.selected_page() {
            tab_view.close_page(&page);
        }
    }

    fn setup_tab_view(&self) {
        let window = self.clone();
        self.imp()
            .tab_view
            .connect_notify_local(Some("n-pages"), move |tab_view, _| {
                if tab_view.n_pages() == 0 {
                    window.show_empty_state();
                } else {
                    window.imp().window_stack.set_visible_child_name("browser");
                }
                window.sync_title();
                window.update_page_actions();
            });

        let window = self.clone();
        self.imp()
            .tab_view
            .connect_notify_local(Some("selected-page"), move |_, _| {
                window.update_page_actions();
            });

        let window = self.clone();
        self.imp().tab_view.connect_create_window(move |_| {
            let app = window.application()?;
            let app = app.downcast::<crate::application::MojitoriApplication>().ok()?;
            let new_window = app.new_window();
            new_window.present();
            Some(new_window.imp().tab_view.get())
        });
    }

    fn sync_title(&self) {
        let tab_view = self.imp().tab_view.get();
        let title = match tab_view.n_pages() {
            1 => tab_view.nth_page(0).title().to_string(),
            _ => gettext("Mojitori"),
        };
        self.imp().browser_title.set_title(&title);
    }

    fn current_page(&self) -> Option<MojitoriPage> {
        self.imp()
            .tab_view
            .selected_page()
            .and_then(|tab_page| tab_page.child().downcast::<MojitoriPage>().ok())
    }

    fn setup_copy_button(&self) {
        let window = self.clone();
        self.imp().copy_button.connect_clicked(move |_| {
            if let Some(page) = window.current_page() {
                page.copy_text();
                window.show_toast("Copied to clipboard");
            }
        });

        let window = self.clone();
        self.imp().copy_button_start.connect_clicked(move |_| {
            if let Some(page) = window.current_page() {
                page.copy_text();
                window.show_toast("Copied to clipboard");
            }
        });
    }

    fn update_page_actions(&self) {
        let page = self.current_page();
        let ready = page.as_ref().is_some_and(|page| page.is_ready());

        self.imp().save_button.set_visible(ready);
        self.imp().save_button_start.set_visible(ready);
        self.imp().copy_button.set_visible(ready);
        self.imp().copy_button_start.set_visible(ready);
    }

    fn setup_drop_target(&self) {
        let drop_target = gtk::DropTarget::new(gdk::FileList::static_type(), gdk::DragAction::COPY);

        let window = self.clone();
        drop_target.connect_drop(move |_, value, _x, _y| {
            let Ok(file_list) = value.get::<gdk::FileList>() else {
                return false;
            };

            window.open_files(&file_list.files());
            true
        });

        self.add_controller(drop_target);
    }

    fn open_dialog(&self) {
        let dialog = gtk::FileDialog::builder().title("Open").build();

        let window = self.clone();
        dialog.open_multiple(Some(self), gio::Cancellable::NONE, move |result| {
            if let Ok(files) = result {
                let files: Vec<gio::File> = files.iter::<gio::File>().flatten().collect();
                window.open_files(&files);
            }
        });
    }

    /// Opens one or more files as new pages, batching files passed together.
    pub fn open_files(&self, files: &[gio::File]) {
        let mut batch = Vec::with_capacity(files.len());

        for file in files {
            if let Some(request) = self.add_page_for_file(file) {
                batch.push(request);
            }
        }

        if !batch.is_empty() {
            #[cfg(debug_assertions)]
            println!(
                "[OCR] sending batch of {} file(s) to the queue",
                batch.len()
            );
            let _ = ocr_queue().send(batch);
        }
    }

    // Creates the tab and page widget for a single file and wires up its
    // copy button, returning the OcrRequest to be queued alongside
    // whatever else was opened in the same `open_files` call. Returns None
    // if the file has no local path, since there's nothing to queue then.
    fn add_page_for_file(&self, file: &gio::File) -> Option<OcrRequest> {
        let path = file.path().or_else(|| {
            self.show_toast("Selected file has no local path");
            None
        })?;

        let title = file
            .basename()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "Untitled".to_string());

        // The page widget shows its own loading state immediately.
        let page = MojitoriPage::new();
        page.set_image_file(file);
        page.show_loading();

        let window = self.clone();
        page.connect_ready_notify(move |_| {
            window.update_page_actions();
        });

        // Each open image is its own tab.
        let tab_page = self.imp().tab_view.append(&page);

        // Keep the header bar title in sync with this tab's own title property.
        let window = self.clone();
        tab_page.connect_title_notify(move |_| {
            window.sync_title();
        });

        tab_page.set_title(&title);
        self.imp().tab_view.set_selected_page(&tab_page);

        let weak_page = page.downgrade();
        let (sender, receiver) =
            async_channel::bounded::<Result<(Arc<image::RgbImage>, Vec<ParagraphBox>), String>>(1);

        glib::spawn_future_local(async move {
            let result = receiver.recv().await;
            let Some(target_page) = weak_page.upgrade() else {
                return;
            };
            match result {
                Ok(Ok((image, paragraphs))) => {
                    let (width, height) = (image.width() as f64, image.height() as f64);
                    target_page.set_display_image(&image);
                    target_page.show_paragraphs(&paragraphs, width, height);
                }
                Ok(Err(message)) => target_page.show_error(&message),
                Err(_) => target_page.show_error("Internal error running OCR"),
            }
        });

        Some(OcrRequest {
            path,
            responder: sender,
        })
    }

    fn show_toast(&self, message: &str) {
        self.imp().toast_overlay.add_toast(adw::Toast::new(message));
    }

    /// Reset the window back to its initial, no-pages-open state.
    pub fn show_empty_state(&self) {
        self.imp().window_stack.set_visible_child_name("empty");
    }
}