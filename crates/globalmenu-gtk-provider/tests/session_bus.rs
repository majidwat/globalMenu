use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};

use globalmenu_gtk_provider::{
    protocol::{GtkAttribute, GtkMenuTransport},
    zbus_actions::ZbusGtkActionsTransport,
    zbus_transport::ZbusGtkMenuTransport,
};
use zbus::blocking::connection::Builder;
use zbus::zvariant::{OwnedValue, Value};

type WireAttributes = HashMap<String, OwnedValue>;
type WireMenu = (u32, u32, Vec<WireAttributes>);

#[derive(Clone, Default)]
struct Calls {
    started: Arc<Mutex<Vec<Vec<u32>>>>,
    ended: Arc<Mutex<Vec<Vec<u32>>>>,
}

struct MockGtkMenus {
    calls: Calls,
}

#[zbus::interface(name = "org.gtk.Menus")]
impl MockGtkMenus {
    fn start(&self, groups: Vec<u32>) -> Vec<WireMenu> {
        self.calls.started.lock().unwrap().push(groups.clone());
        let label = Value::new("Open".to_owned()).try_into_owned().unwrap();
        let enabled = Value::new(true).try_into_owned().unwrap();
        let mut attributes = HashMap::new();
        attributes.insert("label".to_owned(), label);
        attributes.insert("enabled".to_owned(), enabled);
        vec![(groups[0], 7, vec![attributes])]
    }

    fn end(&self, groups: Vec<u32>) {
        self.calls.ended.lock().unwrap().push(groups);
    }
}

struct MockDiscoverMenus;

#[zbus::interface(name = "org.gtk.Menus")]
impl MockDiscoverMenus {
    fn start(&self, groups: Vec<u32>) -> Vec<WireMenu> {
        vec![(groups[0], 0, Vec::new())]
    }

    fn end(&self, _groups: Vec<u32>) {}
}

#[test]
fn discovers_application_menu_from_standard_gapplication_export_path() {
    let application_id = "org.example.Global-MenuGtkDiscoverTest";
    let menu_path = "/org/example/Global_MenuGtkDiscoverTest/menus/MenuBar";
    let service = Builder::session()
        .unwrap()
        .name(application_id)
        .unwrap()
        .serve_at(menu_path, MockDiscoverMenus)
        .unwrap()
        .build()
        .unwrap();

    let discovered =
        globalmenu_gtk_provider::zbus_transport::ZbusGtkMenuTransport::discover_application(
            application_id,
        )
        .unwrap()
        .unwrap();
    assert!(discovered.destination.starts_with(':'));
    assert_eq!(
        discovered.application_object_path,
        "/org/example/Global_MenuGtkDiscoverTest"
    );
    assert_eq!(discovered.menu_object_path, menu_path);
    drop(service);
}

#[test]
fn gtk_menu_transport_calls_start_and_end_on_session_bus() {
    let calls = Calls::default();
    let service = Builder::session()
        .unwrap()
        .name("org.example.GlobalMenuGtkTest")
        .unwrap()
        .serve_at(
            "/org/example/Menus",
            MockGtkMenus {
                calls: calls.clone(),
            },
        )
        .unwrap()
        .build()
        .unwrap();

    let mut transport =
        ZbusGtkMenuTransport::session("org.example.GlobalMenuGtkTest", "/org/example/Menus")
            .unwrap();
    let menus = transport.start(&[3]).unwrap();
    assert_eq!(menus.len(), 1);
    assert_eq!(menus[0].group, 3);
    assert_eq!(menus[0].id, 7);
    assert_eq!(
        menus[0].items[0].attributes.get("label"),
        Some(&GtkAttribute::String("Open".to_owned()))
    );
    assert_eq!(
        menus[0].items[0].attributes.get("enabled"),
        Some(&GtkAttribute::Bool(true))
    );
    assert_eq!(*calls.started.lock().unwrap(), vec![vec![3]]);

    transport.end(&[3]).unwrap();
    assert_eq!(*calls.ended.lock().unwrap(), vec![vec![3]]);
    drop(service);
}

#[derive(Clone, Default)]
struct ActionCalls {
    activated: Arc<Mutex<Vec<String>>>,
    changed: Arc<Mutex<Vec<String>>>,
}

struct MockGtkActions {
    calls: ActionCalls,
}

#[zbus::interface(name = "org.gtk.Actions")]
impl MockGtkActions {
    fn list(&self) -> Vec<String> {
        vec!["quit".to_owned(), "toggle".to_owned(), "open".to_owned()]
    }

    fn describe(&self, name: String) -> (bool, String, Vec<OwnedValue>) {
        match name.as_str() {
            "quit" => (true, String::new(), Vec::new()),
            "toggle" => (
                true,
                String::new(),
                vec![Value::new(false).try_into_owned().unwrap()],
            ),
            "open" => (true, "s".to_owned(), Vec::new()),
            _ => (false, String::new(), Vec::new()),
        }
    }

    fn describe_all(&self) -> BTreeMap<String, (bool, String, Vec<OwnedValue>)> {
        BTreeMap::from([
            ("quit".to_owned(), self.describe("quit".to_owned())),
            ("toggle".to_owned(), self.describe("toggle".to_owned())),
            ("open".to_owned(), self.describe("open".to_owned())),
        ])
    }

    fn activate(
        &self,
        name: String,
        parameters: Vec<OwnedValue>,
        _platform_data: BTreeMap<String, OwnedValue>,
    ) {
        let call = match parameters.into_iter().next() {
            Some(value) => format!("{name}:{}", String::try_from(value).unwrap()),
            None => name,
        };
        self.calls.activated.lock().unwrap().push(call);
    }

    fn set_state(
        &self,
        name: String,
        _state: OwnedValue,
        _platform_data: BTreeMap<String, OwnedValue>,
    ) {
        self.calls.changed.lock().unwrap().push(name);
    }
}

#[test]
fn gtk_actions_transport_lists_describes_activates_and_sets_state() {
    let calls = ActionCalls::default();
    let service = Builder::session()
        .unwrap()
        .name("org.example.GlobalMenuGtkActionsTest")
        .unwrap()
        .serve_at(
            "/org/example/Actions",
            MockGtkActions {
                calls: calls.clone(),
            },
        )
        .unwrap()
        .build()
        .unwrap();

    let transport = ZbusGtkActionsTransport::session(
        "org.example.GlobalMenuGtkActionsTest",
        "/org/example/Actions",
    )
    .unwrap();
    assert_eq!(transport.list().unwrap(), vec!["quit", "toggle", "open"]);
    let quit = transport.describe("quit").unwrap();
    assert!(quit.enabled);
    assert_eq!(quit.parameter_type, None);
    assert!(quit.state.is_empty());

    transport.activate("quit", None, BTreeMap::new()).unwrap();
    transport
        .activate(
            "open",
            Some(Value::new("document".to_owned()).try_into_owned().unwrap()),
            BTreeMap::new(),
        )
        .unwrap();
    transport
        .set_state(
            "toggle",
            Value::new(true).try_into_owned().unwrap(),
            BTreeMap::new(),
        )
        .unwrap();
    assert_eq!(
        *calls.activated.lock().unwrap(),
        vec!["quit", "open:document"]
    );
    assert_eq!(*calls.changed.lock().unwrap(), vec!["toggle"]);
    drop(service);
}
