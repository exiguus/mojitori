/* application.rs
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
use gettextrs::gettext;
use gtk::{gio, glib};

use crate::MojitoriWindow;
use crate::config::VERSION;

mod imp {
    use super::*;

    #[derive(Debug, Default)]
    pub struct MojitoriApplication {}

    #[glib::object_subclass]
    impl ObjectSubclass for MojitoriApplication {
        const NAME: &'static str = "MojitoriApplication";
        type Type = super::MojitoriApplication;
        type ParentType = adw::Application;
    }

    impl ObjectImpl for MojitoriApplication {
        fn constructed(&self) {
            self.parent_constructed();
            let obj = self.obj();
            obj.setup_gactions();
            obj.set_accels_for_action("window.close-tab", &["<control>w"]);
            obj.set_accels_for_action("window.open", &["<control>o"]);
            obj.set_accels_for_action("app.new-window", &["<control>n"]);
            obj.set_accels_for_action("app.quit", &["<control>q"]);
        }
    }

    impl ApplicationImpl for MojitoriApplication {
        fn activate(&self) {
            let application = self.obj();
            let window = application.get_or_create_window();
            window.show_empty_state();
            window.present();
        }

        fn open(&self, files: &[gio::File], _hint: &str) {
            let application = self.obj();
            let window = application.get_or_create_window();

            window.open_files(files);

            window.present();
        }
    }
    impl GtkApplicationImpl for MojitoriApplication {}
    impl AdwApplicationImpl for MojitoriApplication {}
}

glib::wrapper! {
    pub struct MojitoriApplication(ObjectSubclass<imp::MojitoriApplication>)
        @extends gio::Application, gtk::Application, adw::Application,
        @implements gio::ActionGroup, gio::ActionMap;
}

impl MojitoriApplication {
    pub fn new(application_id: &str, flags: &gio::ApplicationFlags) -> Self {
        glib::Object::builder()
            .property("application-id", application_id)
            .property("flags", flags)
            .property("resource-base-path", "/net/trowell/mojitori")
            .build()
    }

    fn get_or_create_window(&self) -> MojitoriWindow {
        self.active_window()
            .and_downcast::<MojitoriWindow>()
            .unwrap_or_else(|| MojitoriWindow::new(self))
    }

    pub fn new_window(&self) -> MojitoriWindow {
        MojitoriWindow::new(self)
    }

    fn setup_gactions(&self) {
        let quit_action = gio::ActionEntry::builder("quit")
            .activate(move |app: &Self, _, _| app.quit())
            .build();
        let about_action = gio::ActionEntry::builder("about")
            .activate(move |app: &Self, _, _| app.show_about())
            .build();
        let new_window_action = gio::ActionEntry::builder("new-window")
            .activate(move |app: &Self, _, _| {
                app.new_window().present();
            })
            .build();
        self.add_action_entries([quit_action, about_action, new_window_action]);
    }

    fn show_about(&self) {
        let window = self.active_window().unwrap();
        let about = adw::AboutDialog::builder()
            .application_name("Mojitori")
            .application_icon("net.trowell.mojitori")
            .developer_name("Haydn Trowell")
            .version(VERSION)
            .developers(vec!["Haydn Trowell"])
            .license_type(gtk::License::Gpl30)
            .translator_credits(gettext("translator-credits"))
            .copyright("© 2026 Haydn Trowell")
            .build();
        about.add_other_app(
            "net.trowell.kotoba",
            "Kotoba",
            "Japanese–English dictionary",
        );
        about.add_other_app(
            "net.trowell.typesetter",
            "Typesetter",
            "Minimalist Typst editor",
        );
        about.present(Some(&window));
    }
}