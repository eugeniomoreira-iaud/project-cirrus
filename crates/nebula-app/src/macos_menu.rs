//! The macOS menu bar: mirrors the app's `MenuModel` through muda. Menu objects are
//! main-thread only, so everything here runs from `NebulaApp::launch` and `update`.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use eframe::egui;
use muda::accelerator::{Accelerator, Code, Modifiers};
use muda::{
    AboutMetadata, CheckMenuItem, Menu, MenuEvent, MenuId, MenuItem, PredefinedMenuItem, Submenu,
};

use crate::app::menu_model::{MenuModel, MenuRow};
use crate::commands::Command;

/// The live muda item behind a row, kept for in-place updates.
enum Node {
    Separator,
    Item(MenuItem),
    Check(CheckMenuItem),
    Submenu(Submenu, Vec<Node>),
}

/// A top-level menu and the number of fixed items before its model rows.
struct Top {
    menu: Submenu,
    fixed: usize,
    nodes: Vec<Node>,
}

pub(crate) struct NativeMenuBar {
    _menu: Menu,
    tops: Vec<Top>,
    commands: HashMap<MenuId, Command>,
    last: Vec<MenuModel>,
    /// A click may have flipped a check mark natively; reapply everything once.
    dirty: bool,
    events: Arc<Mutex<Vec<MenuId>>>,
}

impl NativeMenuBar {
    pub(crate) fn new(ctx: &egui::Context, model: &[MenuModel]) -> muda::Result<Self> {
        let menu = Menu::new();
        let app = Submenu::new("Cirrus", true);
        let about = AboutMetadata {
            name: Some("Cirrus".into()),
            version: Some(env!("CARGO_PKG_VERSION").into()),
            ..Default::default()
        };
        let quit = MenuItem::with_id(
            "app/quit",
            "Quit Cirrus",
            true,
            Some(Accelerator::new(Modifiers::META, Code::KeyQ)),
        );
        app.append_items(&[
            &PredefinedMenuItem::about(Some("About Cirrus"), Some(about)),
            &PredefinedMenuItem::separator(),
            &PredefinedMenuItem::hide(Some("Hide Cirrus")),
            &PredefinedMenuItem::hide_others(None),
            &PredefinedMenuItem::show_all(None),
            &PredefinedMenuItem::separator(),
            &quit,
        ])?;
        menu.append(&app)?;
        let mut commands = HashMap::from([(quit.id().clone(), Command::Quit)]);
        let mut tops = Vec::new();
        for (i, top) in model.iter().enumerate() {
            let menu_item = Submenu::new(top.title, true);
            let mut fixed = 0;
            if top.title == "Window" {
                menu_item.append_items(&[
                    &PredefinedMenuItem::minimize(None),
                    &PredefinedMenuItem::maximize(None),
                    &PredefinedMenuItem::fullscreen(None),
                    &PredefinedMenuItem::separator(),
                ])?;
                fixed = 4;
            }
            let nodes = build(&top.rows, &i.to_string(), &menu_item, &mut commands)?;
            menu.append(&menu_item)?;
            tops.push(Top {
                menu: menu_item,
                fixed,
                nodes,
            });
        }
        menu.init_for_nsapp();
        for (top, model) in tops.iter().zip(model) {
            match model.title {
                "Window" => top.menu.set_as_windows_menu_for_nsapp(),
                "Help" => top.menu.set_as_help_menu_for_nsapp(),
                _ => {}
            }
        }
        let events = Arc::new(Mutex::new(Vec::new()));
        let (queue, ctx) = (events.clone(), ctx.clone());
        MenuEvent::set_event_handler(Some(Arc::new(move |event: MenuEvent| {
            queue.lock().unwrap().push(event.id);
            ctx.request_repaint();
        })));
        Ok(Self {
            _menu: menu,
            tops,
            commands,
            last: model.to_vec(),
            dirty: false,
            events,
        })
    }

    /// Applies changes: enabled, checked and text in place; a top menu whose structure
    /// (row kinds, submenu titles, row count) changed is rebuilt.
    pub(crate) fn sync(&mut self, model: &[MenuModel]) {
        if self.last == model && !self.dirty {
            return;
        }
        for (i, (top, new)) in self.tops.iter_mut().zip(model).enumerate() {
            let old = &self.last[i];
            if old == new && !self.dirty {
                continue;
            }
            let path = i.to_string();
            if same_shape(&old.rows, &new.rows) {
                update(&top.nodes, &new.rows, &path, &mut self.commands);
                continue;
            }
            while top.menu.items().len() > top.fixed {
                top.menu.remove_at(top.fixed);
            }
            match build(&new.rows, &path, &top.menu, &mut self.commands) {
                Ok(nodes) => top.nodes = nodes,
                Err(error) => eprintln!("menu bar: rebuilding {} failed: {error}", new.title),
            }
        }
        self.last = model.to_vec();
        self.dirty = false;
    }

    pub(crate) fn drain(&mut self) -> Vec<Command> {
        let ids = std::mem::take(&mut *self.events.lock().unwrap());
        self.dirty |= !ids.is_empty();
        ids.iter()
            .filter_map(|id| self.commands.get(id).copied())
            .collect()
    }
}

/// Whether two row lists can share muda items: same kinds, submenu titles and counts.
fn same_shape(a: &[MenuRow], b: &[MenuRow]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|pair| match pair {
            (MenuRow::Separator, MenuRow::Separator) => true,
            (MenuRow::Item { checked: x, .. }, MenuRow::Item { checked: y, .. }) => {
                x.is_some() == y.is_some()
            }
            (
                MenuRow::Submenu {
                    title: x, rows: p, ..
                },
                MenuRow::Submenu {
                    title: y, rows: q, ..
                },
            ) => x == y && same_shape(p, q),
            _ => false,
        })
}

/// muda strips a single `&` as a mnemonic marker.
fn text(label: &str) -> String {
    label.replace('&', "&&")
}

fn build(
    rows: &[MenuRow],
    path: &str,
    parent: &Submenu,
    commands: &mut HashMap<MenuId, Command>,
) -> muda::Result<Vec<Node>> {
    let mut nodes = Vec::new();
    for (i, row) in rows.iter().enumerate() {
        let id = format!("{path}/{i}");
        nodes.push(match row {
            MenuRow::Separator => {
                parent.append(&PredefinedMenuItem::separator())?;
                Node::Separator
            }
            MenuRow::Item {
                command,
                label,
                enabled,
                checked,
                shortcut,
            } => {
                commands.insert(MenuId::new(&id), *command);
                let key = shortcut.and_then(accelerator);
                match checked {
                    Some(on) => {
                        let item = CheckMenuItem::with_id(id, text(label), *enabled, *on, key);
                        parent.append(&item)?;
                        Node::Check(item)
                    }
                    None => {
                        let item = MenuItem::with_id(id, text(label), *enabled, key);
                        parent.append(&item)?;
                        Node::Item(item)
                    }
                }
            }
            MenuRow::Submenu {
                title,
                enabled,
                rows,
            } => {
                let sub = Submenu::with_id(id.as_str(), text(title), *enabled);
                parent.append(&sub)?;
                let children = build(rows, &id, &sub, commands)?;
                Node::Submenu(sub, children)
            }
        });
    }
    Ok(nodes)
}

/// Pushes new state into items built for rows of the same shape.
fn update(nodes: &[Node], rows: &[MenuRow], path: &str, commands: &mut HashMap<MenuId, Command>) {
    for (i, (node, row)) in nodes.iter().zip(rows).enumerate() {
        let id = format!("{path}/{i}");
        match (node, row) {
            (
                Node::Item(item),
                MenuRow::Item {
                    command,
                    label,
                    enabled,
                    ..
                },
            ) => {
                item.set_text(text(label));
                item.set_enabled(*enabled);
                commands.insert(MenuId::new(&id), *command);
            }
            (
                Node::Check(item),
                MenuRow::Item {
                    command,
                    label,
                    enabled,
                    checked: Some(on),
                    ..
                },
            ) => {
                item.set_text(text(label));
                item.set_enabled(*enabled);
                item.set_checked(*on);
                commands.insert(MenuId::new(&id), *command);
            }
            (
                Node::Submenu(sub, children),
                MenuRow::Submenu {
                    title,
                    enabled,
                    rows,
                },
            ) => {
                sub.set_text(text(title));
                sub.set_enabled(*enabled);
                update(children, rows, &id, commands);
            }
            _ => {}
        }
    }
}

/// The muda key equivalent for a shortcut: letters and Slash, with Command as Cmd.
fn accelerator(shortcut: egui::KeyboardShortcut) -> Option<Accelerator> {
    let mut mods = Modifiers::empty();
    for (on, flag) in [
        (shortcut.modifiers.command, Modifiers::META),
        (shortcut.modifiers.shift, Modifiers::SHIFT),
        (shortcut.modifiers.alt, Modifiers::ALT),
    ] {
        if on {
            mods |= flag;
        }
    }
    let key = shortcut.logical_key;
    let code = if key == egui::Key::Slash {
        "Slash".to_owned()
    } else {
        format!("Key{}", key.name())
    };
    Some(Accelerator::new(mods, code.parse().ok()?))
}

#[cfg(test)]
mod tests {
    use super::*;
    use egui::{Key, KeyboardShortcut, Modifiers as M};

    #[test]
    fn shortcuts_become_accelerators() {
        let cmd = |keys, key| accelerator(KeyboardShortcut::new(keys, key));
        assert_eq!(
            cmd(M::COMMAND, Key::O),
            Some(Accelerator::new(Modifiers::META, Code::KeyO))
        );
        assert_eq!(
            cmd(M::COMMAND, Key::Slash),
            Some(Accelerator::new(Modifiers::META, Code::Slash))
        );
        assert_eq!(
            cmd(M::COMMAND | M::SHIFT, Key::Z),
            Some(Accelerator::new(
                Modifiers::META | Modifiers::SHIFT,
                Code::KeyZ
            ))
        );
        assert_eq!(cmd(M::NONE, Key::Delete), None);
    }

    #[test]
    fn shape_ignores_state_but_not_count_or_kind() {
        let item = |enabled, checked| MenuRow::Item {
            command: Command::FitAll,
            label: "x".into(),
            enabled,
            checked,
            shortcut: None,
        };
        let sub = |rows| MenuRow::Submenu {
            title: "Assign to".into(),
            enabled: true,
            rows,
        };
        assert!(same_shape(
            &[item(true, Some(true)), sub(vec![item(true, None)])],
            &[item(false, Some(false)), sub(vec![item(false, None)])]
        ));
        assert!(!same_shape(&[sub(vec![])], &[sub(vec![item(true, None)])]));
        assert!(!same_shape(&[item(true, None)], &[item(true, Some(true))]));
        assert!(!same_shape(&[item(true, None)], &[MenuRow::Separator]));
    }
}
