//! Keep only detached, anonymous row containers for the next list refill.
use super::*;

const LIMIT: usize = 32;

#[derive(Default)]
pub(in crate::desktop) struct Mounts {
    pub(in crate::desktop) focus: std::cell::OnceCell<gtk4::CssProvider>,
    rows: RefCell<Vec<(Target, Widget)>>,
}

pub(in crate::desktop) fn plain(c: &Control) -> bool {
    c.passive
        && c.role == Role::Listitem
        && c.state == 0
        && c.menu.is_none()
        && !c.meta.toggle
        && c.meta.popover.is_none()
        && c.name.is_empty()
        && c.title.is_empty()
}

impl Mounts {
    pub(super) fn button(&self) -> Button {
        let button: Button = glib::Object::new::<Pressable>().upcast();
        button.set_has_frame(false);
        let style = self.focus.get_or_init(|| {
            let style = gtk4::CssProvider::new();
            style.load_from_string(
                "* { padding: 0; min-width: 0; min-height: 0; border-width: 0; }\n\
                 *:focus-visible { outline: 2px solid alpha(@theme_selected_bg_color, 0.5); outline-offset: -2px; }",
            );
            style
        });
        #[allow(deprecated)]
        button
            .style_context()
            .add_provider(style, gtk4::STYLE_PROVIDER_PRIORITY_APPLICATION);
        button
    }

    pub(in crate::desktop) fn reveal(
        &self,
        title: &str,
        width: i32,
        height: i32,
    ) -> (Fixed, Button) {
        let row: Fixed = glib::Object::new::<Group>().upcast();
        row.set_accessible_role(Ar::ListItem);
        row.set_size_request(width, height);
        let button = self.button();
        button.update_property(&[Property::Label(title)]);
        button.set_size_request(width, height);
        button.set_parent(&row);
        (row, button)
    }

    pub(super) fn group(&self, c: &Control) -> Widget {
        if plain(c) {
            let mut rows = self.rows.borrow_mut();
            if let Some(i) = rows
                .iter()
                .rposition(|(list, row)| Some(*list) == c.parent && row.ref_count() == 1)
            {
                return rows.swap_remove(i).1;
            }
        }
        glib::Object::new::<Group>().upcast()
    }

    pub(in crate::desktop) fn retire(&mut self, old: &Widgets, live: &Widgets) {
        let rows = self.rows.get_mut();
        rows.clear();
        for native in old.values() {
            let Some(list) = native.parent else { continue };
            if native.role != Role::Listitem || !live.contains_key(&list) {
                continue;
            }
            let w = &native.widget;
            // GTK withdraws the accessible object at unroot. A controller or
            // focus owner must never see its widget assigned to another row.
            if w.downcast_ref::<Group>()
                .is_some_and(|g| !g.imp().bound.get())
                && native.background.0.is_none()
                && w.ref_count() == 1
                && w.first_child().is_none()
                && w.parent().is_none()
                && !w.is_realized()
                && !w
                    .state_flags()
                    .intersects(Flags::PRELIGHT | Flags::ACTIVE | Flags::FOCUS_WITHIN)
            {
                rows.push((list, w.clone()));
                if rows.len() == LIMIT {
                    break;
                }
            }
        }
    }
}
