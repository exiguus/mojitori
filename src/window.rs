/* window.rs
 *
 * SPDX-FileCopyrightText: 2026 Haydn Trowell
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
    path::{Path, PathBuf},
    sync::{Arc, OnceLock, mpsc},
};

use crate::{
    config::PKGDATADIR,
    page::{MojitoriPage, ParagraphBox, ParagraphKind},
};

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

            klass.install_action("window.copy", None, |window, _, _| {
                if let Some(page) = window.current_page() {
                    // TODO: Add error handling in case page.copy_text() fails.
                    page.copy_text();
                    window.show_toast("Copied to clipboard");
                }
            });

            klass.install_action("window.save", None, |window, _, _| {
                window.save_dialog();
            });

            klass.install_action(
                "window.open-exported-file",
                Some(glib::VariantTy::STRING),
                |window, _, parameter| {
                    let Some(path) = parameter.and_then(glib::Variant::get::<String>) else {
                        return;
                    };
                    window.open_file_externally(&path);
                },
            );

            klass.install_action("window.close-tab", None, |window, _, _| {
                window.close_current_tab();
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
        let installed_path = PathBuf::from(PKGDATADIR).join("models");
        if installed_path.exists() {
            installed_path
        } else {
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("data/models")
        }
    }
}

// Lazily built and cached for the lifetime of the process.
fn get_structure() -> Result<Arc<OARStructure>, String> {
    static STRUCTURE_ENGINE: OnceLock<Result<Arc<OARStructure>, String>> = OnceLock::new();

    STRUCTURE_ENGINE
        .get_or_init(|| {
            let models = models_dir();
            let layout = models.join("layout/pp-doclayoutv4.onnx");
            let det = models.join("det/inference.onnx");
            let rec = models.join("rec/inference.onnx");
            let dict = models.join("rec/ppocrv6_dict.txt");
            let doc_ori = models.join("doc_ori/PP-LCNet_x1_0_doc_ori_infer.onnx");
            let textline_ori = models.join("textline_ori/PP-LCNet_x1_0_textline_ori_infer.onnx");
            // NOTE: I've dropped the UVDOC model. It tended to make images rather blurry, which affected OCR quality.
            let table_cls = models.join("table/pp-lcnet_x1_0_table_cls.onnx");
            let table_structure = models.join("table/slanet_plus.onnx");
            let table_structure_dict = models.join("table/table_structure_dict_ch.txt");

            let ort_config = OrtSessionConfig::new()
                .with_execution_providers(vec![
                    // Try the GPU via WebGPU (Dawn, which uses Vulkan on Linux)
                    // first. This works across vendors and architectures.
                    OrtExecutionProvider::WebGPU,
                    // Fall back to CPU. Operators the WebGPU provider doesn't
                    // implement are also assigned to CPU automatically.
                    OrtExecutionProvider::CPU,
                ])
                .with_log_severity_level(if cfg!(debug_assertions) { 0 } else { 3 });

            OARStructureBuilder::new(layout)
                .layout_model_name("PP-DocLayoutV4")
                .with_document_orientation(doc_ori)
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

pub fn recognize_text(path: &Path) -> Result<String, String> {
    let image = oar_ocr::utils::load_image(path)
        .map_err(|e| format!("Failed to load image: {e}"))?;
    let (orig_width, orig_height) = (image.width() as f32, image.height() as f32);
    let structure = get_structure()?;
    let result = structure
        .predict_images(vec![image])
        .into_iter()
        .next()
        .ok_or_else(|| "OCR returned no result".to_string())?
        .map_err(|e| format!("OCR failed: {e}"))?;
    let paragraphs = structure_result_to_paragraphs(&result, orig_width, orig_height);

    Ok(paragraphs
        .into_iter()
        .map(|paragraph| paragraph.text)
        .collect::<Vec<_>>()
        .join("\n"))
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
            let app = app
                .downcast::<crate::application::MojitoriApplication>()
                .ok()?;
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

    /// Currently selected tab's `AdwTabPage` (distinct from `current_page()`
    /// which returns the `MojitoriPage` widget the tab wraps).
    fn current_tab_page(&self) -> Option<adw::TabPage> {
        self.imp().tab_view.selected_page()
    }

    /// Opens a save dialog for the current page's Markdown export.
    fn save_dialog(&self) {
        let Some(page) = self.current_page() else {
            return;
        };

        let markdown_filter = gtk::FileFilter::new();
        markdown_filter.add_suffix("md");
        markdown_filter.set_name(Some("Markdown"));

        let filters = gio::ListStore::new::<gtk::FileFilter>();
        filters.append(&markdown_filter);

        let dialog = gtk::FileDialog::builder()
            .title("Save")
            .initial_name(self.suggested_markdown_filename())
            .filters(&filters)
            .default_filter(&markdown_filter)
            .build();

        let window = self.clone();
        dialog.save(Some(self), gio::Cancellable::NONE, move |result| {
            let Ok(file) = result else {
                // Cancelled or an error
                return;
            };
            window.write_markdown(&file, &page);
        });
    }

    /// Derives a `<tab-title>.md` suggestion for the save dialog.
    fn suggested_markdown_filename(&self) -> String {
        let title = self
            .current_tab_page()
            .map(|tab_page| tab_page.title().to_string())
            .unwrap_or_else(|| gettext("Untitled"));

        let stem = std::path::Path::new(&title)
            .file_stem()
            .map(|stem| stem.to_string_lossy().into_owned())
            .filter(|stem| !stem.is_empty())
            .unwrap_or(title);

        format!("{stem}.md")
    }

    /// Writes `page`'s current Markdown export to a file.
    fn write_markdown(&self, file: &gio::File, page: &MojitoriPage) {
        let markdown = page.export_markdown();

        let filename = file
            .basename()
            .map(|name| name.to_string_lossy().into_owned())
            .unwrap_or_else(|| "file".to_string());
        let path = file.path().map(|path| path.to_string_lossy().into_owned());

        let window = self.clone();
        file.replace_contents_async(
            markdown.into_bytes(),
            None,
            false,
            gio::FileCreateFlags::REPLACE_DESTINATION,
            gio::Cancellable::NONE,
            move |result| {
                if result.is_err() {
                    window.show_toast("Could not save file");
                    return;
                }
                window.show_saved_toast(&filename, path);
            },
        );
    }

    /// Shows a `Saved "<filename>"` toast.
    fn show_saved_toast(&self, filename: &str, path: Option<String>) {
        let title = format!("Saved \"{filename}\"");

        let toast = match path {
            Some(path) => adw::Toast::builder()
                .title(title)
                .button_label("Open")
                .action_name("window.open-exported-file")
                .action_target(&path.to_variant())
                .build(),
            None => adw::Toast::builder().title(title).build(),
        };

        self.imp().toast_overlay.add_toast(toast);
    }

    /// Opens `path` in the system's default handler for its file type.
    fn open_file_externally(&self, path: &str) {
        let file = gio::File::for_path(path);
        let launcher = gtk::FileLauncher::new(Some(&file));

        let window = self.clone();
        launcher.launch(Some(self), gio::Cancellable::NONE, move |result| {
            if result.is_err() {
                window.show_toast("Could not open file");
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
