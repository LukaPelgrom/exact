//! What the desktop asks of every window: its font, its colors and its buttons.
use super::display::Buttons;
use super::*;
use appearance::System;
use gtk4::gio::{self, prelude::*};

/// Settings fixed when the window opens.
#[derive(Clone)]
pub(super) struct Desk {
    pub face: pango::FontDescription,
    pub buttons: Buttons,
}

impl Default for Desk {
    fn default() -> Self {
        Self {
            face: pango::FontDescription::from_string("Sans 10"),
            buttons: Buttons::read(":minimize,maximize,close"),
        }
    }
}

fn settings(id: &str, key: &str) -> Option<gio::Settings> {
    let schema = gio::SettingsSchemaSource::default()?.lookup(id, true)?;
    schema
        .has_key(key)
        .then(|| gio::Settings::new_full(&schema, gio::SettingsBackend::NONE, None))
}

// The desktop names its accents and leaves the colors to each toolkit.
fn accent(name: &str) -> Option<u32> {
    Some(match name {
        "blue" => 0x3584e4ff,
        "teal" => 0x2190a4ff,
        "green" => 0x3a944aff,
        "yellow" => 0xc88800ff,
        "orange" => 0xed5b00ff,
        "red" => 0xe62d42ff,
        "pink" => 0xd56199ff,
        "purple" => 0x9141acff,
        "slate" => 0x6f8396ff,
        "brown" => 0xb39169ff,
        _ => return None,
    })
}

fn system(interface: &gio::Settings) -> System {
    let schema = interface.settings_schema();
    let named = schema.filter(|s| s.has_key("accent-color"));
    System {
        dark: interface.string("color-scheme") == "prefer-dark",
        accent: named.and_then(|_| accent(&interface.string("accent-color"))),
    }
}

/// Read the settings on their own thread, which stays to report changes.
pub(super) fn watch(input: Sender<Action>) -> mpsc::Receiver<(Desk, System)> {
    let (send, first) = mpsc::sync_channel(1);
    thread::spawn(move || {
        let context = glib::MainContext::new();
        let _ = context.with_thread_default(|| {
            let mut desk = Desk::default();
            let Some(interface) = settings("org.gnome.desktop.interface", "color-scheme") else {
                let _ = send.send((desk, System::default()));
                return;
            };
            let name = interface.string("font-name");
            if !name.is_empty() {
                desk.face = pango::FontDescription::from_string(&name);
            }
            if let Some(windows) = settings("org.gnome.desktop.wm.preferences", "button-layout") {
                desk.buttons = Buttons::read(&windows.string("button-layout"));
            }
            if send.send((desk, system(&interface))).is_err() {
                return;
            }
            let main = glib::MainLoop::new(Some(&context), false);
            let end = main.clone();
            interface.connect_changed(None, move |interface, key| {
                if matches!(key, "color-scheme" | "accent-color")
                    && input.send(Action::Appearance(system(interface))).is_err()
                {
                    end.quit();
                }
            });
            main.run();
        });
    });
    first
}

#[cfg(test)]
#[path = "desk_tests.rs"]
mod tests;
