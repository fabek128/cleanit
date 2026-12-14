use zbus::blocking::{connection::Builder, fdo::DBusProxy, Proxy};

const WATCHER: &str = "org.kde.StatusNotifierWatcher";
const WATCHER_PATH: &str = "/StatusNotifierWatcher";
const ITEM_PATH: &str = "/StatusNotifierItem";

struct TrayItem;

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

    fn activate(&self, _x: i32, _y: i32) {
        println!("activate");
    }
}

pub(crate) fn run() -> zbus::Result<()> {
    let connection = Builder::session()?.serve_at(ITEM_PATH, TrayItem)?.build()?;
    let bus = DBusProxy::new(&connection)?;
    let changes = bus.receive_name_owner_changed_with_args(&[(0, WATCHER)])?;
    let watcher = Proxy::new(&connection, WATCHER, WATCHER_PATH, WATCHER)?;

    // Subscribe before registering so a watcher restart cannot leave the item unregistered.
    let register = || {
        if let Err(error) = watcher.call::<_, _, ()>("RegisterStatusNotifierItem", &(ITEM_PATH,)) {
            eprintln!("cleanit tray: {error}");
        }
    };
    register();
    for change in changes {
        if change.args().is_ok_and(|args| args.new_owner().is_some()) {
            register();
        }
    }
    Ok(())
}
