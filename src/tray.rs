//! System tray icon (StatusNotifierItem) with a small DBusMenu.
//!
//! The same tray item is used by the standalone window and the user service.

use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::sync::Arc;
use zbus::blocking::{connection::Builder, fdo::DBusProxy, Proxy};
use zbus::zvariant::{OwnedObjectPath, OwnedValue, Type, Value};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM_PATH: &str = "/StatusNotifierItem";
const MENU_PATH: &str = "/MenuBar";

const ROOT_ID: i32 = 0;
const TOGGLE_ID: i32 = 1;
const SEPARATOR_ID: i32 = 2;
const QUIT_ID: i32 = 3;

pub(crate) enum Event {
    Ready,
    Unavailable,
    Activate,
    Quit,
}

pub(crate) fn print_event(event: Event) {
    println!(
        "{}",
        match event {
            Event::Ready => "ready",
            Event::Unavailable => "unavailable",
            Event::Activate => "activate",
            Event::Quit => "quit",
        }
    );
}

type EventSink = Arc<dyn Fn(Event) + Send + Sync>;

struct TrayItem(EventSink);

#[zbus::interface(name = "org.kde.StatusNotifierItem")]
impl TrayItem {
    #[zbus(property)]
    fn category(&self) -> &str {
        "ApplicationStatus"
    }

    #[zbus(property)]
    fn id(&self) -> &str {
        "cleanit"
    }

    #[zbus(property)]
    fn title(&self) -> &str {
        "Cleanit"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "Active"
    }

    #[zbus(property)]
    fn icon_name(&self) -> &str {
        "user-trash"
    }

    #[zbus(property)]
    fn item_is_menu(&self) -> bool {
        false
    }

    #[zbus(property)]
    fn menu(&self) -> OwnedObjectPath {
        OwnedObjectPath::try_from(MENU_PATH).expect("valid menu path")
    }

    fn activate(&self, _x: i32, _y: i32) {
        (self.0)(Event::Activate);
    }

    fn secondary_activate(&self, _x: i32, _y: i32) {
        (self.0)(Event::Activate);
    }
}

/// One node of a DBusMenu layout: `(ia{sv}av)`.
#[derive(Debug, Clone, Serialize, Deserialize, Type, Value, OwnedValue)]
#[zvariant(crate = "zbus::zvariant")]
struct Layout {
    id: i32,
    properties: HashMap<String, OwnedValue>,
    children: Vec<OwnedValue>,
}

struct Labels {
    toggle: &'static str,
    quit: &'static str,
}

fn labels() -> Labels {
    if crate::i18n::from_environment().code == "es" {
        Labels {
            toggle: "Mostrar u ocultar Cleanit",
            quit: "Salir de Cleanit",
        }
    } else {
        Labels {
            toggle: "Show or hide Cleanit",
            quit: "Quit Cleanit",
        }
    }
}

fn text(value: &str) -> OwnedValue {
    OwnedValue::try_from(Value::from(value)).expect("strings convert to owned values")
}

fn properties(id: i32) -> HashMap<String, OwnedValue> {
    let labels = labels();
    let mut props = HashMap::new();
    match id {
        ROOT_ID => {
            props.insert("children-display".into(), text("submenu"));
        }
        TOGGLE_ID => {
            props.insert("label".into(), text(labels.toggle));
        }
        SEPARATOR_ID => {
            props.insert("type".into(), text("separator"));
        }
        QUIT_ID => {
            props.insert("label".into(), text(labels.quit));
            props.insert("icon-name".into(), text("application-exit"));
        }
        _ => {}
    }
    props
}

fn filtered(id: i32, names: &[String]) -> HashMap<String, OwnedValue> {
    properties(id)
        .into_iter()
        .filter(|(name, _)| names.is_empty() || names.contains(name))
        .collect()
}

fn layout(id: i32, depth: i32, names: &[String]) -> Layout {
    let children = if id == ROOT_ID && depth != 0 {
        [TOGGLE_ID, SEPARATOR_ID, QUIT_ID]
            .into_iter()
            .map(|child| {
                OwnedValue::try_from(Value::from(layout(child, depth - 1, names)))
                    .expect("layouts convert to owned values")
            })
            .collect()
    } else {
        Vec::new()
    };
    Layout {
        id,
        properties: filtered(id, names),
        children,
    }
}

struct Menu(EventSink);

impl Menu {
    fn handle_event(&self, id: i32, event: &str) {
        if event != "clicked" {
            return;
        }
        match id {
            TOGGLE_ID => (self.0)(Event::Activate),
            QUIT_ID => (self.0)(Event::Quit),
            _ => {}
        }
    }
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl Menu {
    #[zbus(property)]
    fn version(&self) -> u32 {
        3
    }

    #[zbus(property)]
    fn text_direction(&self) -> &str {
        "ltr"
    }

    #[zbus(property)]
    fn status(&self) -> &str {
        "normal"
    }

    #[zbus(property)]
    fn icon_theme_path(&self) -> Vec<String> {
        Vec::new()
    }

    fn get_layout(
        &self,
        parent_id: i32,
        recursion_depth: i32,
        property_names: Vec<String>,
    ) -> (u32, Layout) {
        (1, layout(parent_id, recursion_depth, &property_names))
    }

    fn get_group_properties(
        &self,
        ids: Vec<i32>,
        property_names: Vec<String>,
    ) -> Vec<(i32, HashMap<String, OwnedValue>)> {
        let ids = if ids.is_empty() {
            vec![ROOT_ID, TOGGLE_ID, SEPARATOR_ID, QUIT_ID]
        } else {
            ids
        };
        ids.into_iter()
            .map(|id| (id, filtered(id, &property_names)))
            .collect()
    }

    fn get_property(&self, id: i32, name: String) -> zbus::fdo::Result<OwnedValue> {
        properties(id)
            .remove(&name)
            .ok_or_else(|| zbus::fdo::Error::InvalidArgs(format!("unknown property {name}")))
    }

    fn event(&self, id: i32, event_id: String, _data: OwnedValue, _timestamp: u32) {
        self.handle_event(id, &event_id);
    }

    fn event_group(&self, events: Vec<(i32, String, OwnedValue, u32)>) -> Vec<i32> {
        for (id, event_id, _, _) in &events {
            self.handle_event(*id, event_id);
        }
        Vec::new()
    }

    fn about_to_show(&self, _id: i32) -> bool {
        false
    }

    fn about_to_show_group(&self, _ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (Vec::new(), Vec::new())
    }
}

pub(crate) fn run(report: impl Fn(Event) + Send + Sync + 'static) -> zbus::Result<()> {
    let report: EventSink = Arc::new(report);
    let connection = Builder::session()?
        .serve_at(ITEM_PATH, TrayItem(report.clone()))?
        .serve_at(MENU_PATH, Menu(report.clone()))?
        .build()?;
    let bus = DBusProxy::new(&connection)?;
    let changes = bus.receive_name_owner_changed_with_args(&[(0, WATCHER)])?;
    let watcher = Proxy::new(&connection, WATCHER, WATCHER_PATH, WATCHER)?;

    // Subscribe before registering so a watcher restart cannot leave the item unregistered.
    let register = || match watcher.call::<_, _, ()>("RegisterStatusNotifierItem", &(ITEM_PATH,)) {
        Ok(()) => report(Event::Ready),
        Err(error) => {
            report(Event::Unavailable);
            eprintln!("cleanit tray: {error}");
        }
    };
    register();
    for change in changes {
        if change.args().is_ok_and(|args| args.new_owner().is_some()) {
            register();
        } else {
            // The tray host went away; the window must be able to quit on close again.
            report(Event::Unavailable);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn menu_layout_has_toggle_separator_and_quit() {
        let root = layout(ROOT_ID, -1, &[]);
        assert_eq!(root.id, ROOT_ID);
        assert_eq!(root.children.len(), 3);
        let quit = Layout::try_from(root.children[2].try_clone().unwrap()).unwrap();
        assert_eq!(quit.id, QUIT_ID);
        assert!(quit.properties.contains_key("label"));
        assert!(layout(ROOT_ID, 0, &[]).children.is_empty());
        let only_labels = layout(ROOT_ID, 1, &["label".into()]);
        let separator = Layout::try_from(only_labels.children[1].try_clone().unwrap()).unwrap();
        assert!(separator.properties.is_empty());
        assert_eq!(
            zbus::zvariant::Signature::from(Layout::SIGNATURE).to_string(),
            "(ia{sv}av)"
        );
    }
}
