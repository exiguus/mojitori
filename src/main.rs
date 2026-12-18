/* main.rs
 *
 * SPDX-FileCopyrightText: 2026 Haydn Trowell
 * SPDX-License-Identifier: GPL-3.0-or-later
 */

mod application;
mod bbox_layer;
mod config;
mod indexing;
mod markdown;
mod page;
mod window;
mod zoom_view;

use self::application::MojitoriApplication;
use self::window::MojitoriWindow;

use gettextrs::{bind_textdomain_codeset, bindtextdomain, textdomain};
use gtk::{gio, glib, prelude::*};

use config::{GETTEXT_PACKAGE, LOCALEDIR, PKGDATADIR};
use std::{
    ffi::{OsStr, OsString},
    io::{self, IsTerminal, Write},
    path::Path,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    thread,
    time::Duration,
};

const HELP: &str = "\
Usage:
  mojitori                    Launch the graphical application
  mojitori --text <image> [--process]
                              Extract text; --process shows a progress spinner
  mojitori --help, -h         Show this help
";

fn main() -> glib::ExitCode {
    let args: Vec<OsString> = std::env::args_os().skip(1).collect();
    match parse_arguments(&args) {
        Ok(CliAction::Help) => {
            print!("{HELP}");
            return glib::ExitCode::SUCCESS;
        }
        Ok(CliAction::Text { path, process }) => {
            return match recognize_text(Path::new(path), process) {
                Ok(text) => {
                    println!("{text}");
                    glib::ExitCode::SUCCESS
                }
                Err(error) => {
                    eprintln!("mojitori: {error}");
                    glib::ExitCode::FAILURE
                }
            };
        }
        Ok(CliAction::Gui) => {}
        Err(usage) => {
            eprintln!("mojitori: {usage}");
            return glib::ExitCode::FAILURE;
        }
    }

    // Set up gettext translations
    bindtextdomain(GETTEXT_PACKAGE, LOCALEDIR).expect("Unable to bind the text domain");
    bind_textdomain_codeset(GETTEXT_PACKAGE, "UTF-8")
        .expect("Unable to set the text domain encoding");
    textdomain(GETTEXT_PACKAGE).expect("Unable to switch to the text domain");

    // Load resources
    let resources = gio::Resource::load(PKGDATADIR.to_owned() + "/mojitori.gresource")
        .expect("Could not load resources");
    gio::resources_register(&resources);

    // Create a new GtkApplication
    let app = MojitoriApplication::new("net.trowell.mojitori", &gio::ApplicationFlags::empty());

    // Run the application
    app.run()
}

#[derive(Debug, PartialEq, Eq)]
enum CliAction<'a> {
    Gui,
    Help,
    Text { path: &'a OsStr, process: bool },
}

fn parse_arguments(args: &[OsString]) -> Result<CliAction<'_>, &'static str> {
    if args.len() == 1 && (args[0] == OsStr::new("--help") || args[0] == OsStr::new("-h")) {
        return Ok(CliAction::Help);
    }

    if args.first().is_none_or(|arg| arg != OsStr::new("--text")) {
        return Ok(CliAction::Gui);
    }

    if args.len() < 2 || args.len() > 3 || args[1].is_empty() {
        return Err("Usage: mojitori --text <image-path> [--process]");
    }

    let process = args.len() == 3 && args[2] == OsStr::new("--process");
    if args.len() == 3 && !process {
        return Err("Usage: mojitori --text <image-path> [--process]");
    }

    Ok(CliAction::Text {
        path: args[1].as_os_str(),
        process,
    })
}

fn recognize_text(path: &Path, show_spinner: bool) -> Result<String, String> {
    if !show_spinner || !io::stderr().is_terminal() {
        return window::recognize_text(path);
    }

    let running = Arc::new(AtomicBool::new(true));
    let spinner_running = Arc::clone(&running);
    let spinner = thread::Builder::new()
        .name("mojitori-spinner".to_string())
        .spawn(move || -> io::Result<()> {
            let mut stderr = io::stderr().lock();
            let frames = ["|", "/", "-", "\\"];
            let mut frame = 0;

            while spinner_running.load(Ordering::Relaxed) {
                write!(stderr, "\rProcessing OCR {}", frames[frame])?;
                stderr.flush()?;
                frame = (frame + 1) % frames.len();
                thread::sleep(Duration::from_millis(100));
            }

            write!(stderr, "\r\x1b[2K")?;
            stderr.flush()
        })
        .map_err(|error| format!("Failed to start progress spinner: {error}"))?;

    let result = window::recognize_text(path);
    running.store(false, Ordering::Relaxed);

    let spinner_result = spinner
        .join()
        .map_err(|_| "Progress spinner thread panicked".to_string())?
        .map_err(|error| format!("Failed to update progress spinner: {error}"));

    spinner_result?;
    result
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn text_option_accepts_one_path_with_optional_process_flag() {
        let args = [
            OsString::from("--text"),
            OsString::from("image with spaces.png"),
        ];

        assert_eq!(
            parse_arguments(&args),
            Ok(CliAction::Text {
                path: OsStr::new("image with spaces.png"),
                process: false,
            })
        );

        assert_eq!(
            parse_arguments(&[
                OsString::from("--text"),
                OsString::from("image.png"),
                OsString::from("--process"),
            ]),
            Ok(CliAction::Text {
                path: OsStr::new("image.png"),
                process: true,
            })
        );
    }

    #[test]
    fn text_option_requires_a_path_and_rejects_unknown_trailing_options() {
        for args in [
            vec![OsString::from("--text")],
            vec![OsString::from("--text"), OsString::new()],
            vec![
                OsString::from("--text"),
                OsString::from("image.png"),
                OsString::from("extra.png"),
            ],
            vec![
                OsString::from("--text"),
                OsString::from("image.png"),
                OsString::from("--unknown"),
            ],
        ] {
            assert!(parse_arguments(&args).is_err());
        }
    }

    #[test]
    fn help_options_show_cli_usage() {
        for arg in ["--help", "-h"] {
            assert_eq!(
                parse_arguments(&[OsString::from(arg)]),
                Ok(CliAction::Help)
            );
        }
        assert!(HELP.contains("--text <image> [--process]"));
    }

    #[test]
    fn other_arguments_keep_gui_startup() {
        assert_eq!(
            parse_arguments(&[OsString::from("image.png")]),
            Ok(CliAction::Gui)
        );
    }
}
