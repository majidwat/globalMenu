use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use globalmenu_dbusmenu_provider::zbus_transport::{
    DbusMenuEvent, ZbusDbusMenuTransport, decode_item_activation_requested,
};
use zbus::blocking::connection::Builder;
use zbus::zvariant::{OwnedObjectPath, OwnedValue};

type MockNode = (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>);
type MockLayout = (u32, MockNode);
type MockProperties = Vec<(i32, HashMap<String, OwnedValue>)>;

#[derive(Clone, Default)]
struct Calls {
    about_to_show: Arc<Mutex<Vec<i32>>>,
    events: Arc<Mutex<Vec<(i32, String, u32)>>>,
}

struct MockDbusMenu {
    calls: Calls,
}

#[zbus::interface(name = "com.canonical.dbusmenu")]
impl MockDbusMenu {
    fn get_layout(
        &self,
        _parent_id: i32,
        _recursion_depth: i32,
        _property_names: Vec<String>,
        _known_revision: u32,
    ) -> MockLayout {
        (17, (0, HashMap::new(), Vec::new()))
    }

    fn about_to_show(&self, item_id: i32) -> bool {
        self.calls.about_to_show.lock().unwrap().push(item_id);
        true
    }

    fn about_to_show_group(&self, _item_ids: Vec<i32>) -> (Vec<i32>, Vec<i32>) {
        (Vec::new(), Vec::new())
    }

    fn get_group_properties(
        &self,
        item_ids: Vec<i32>,
        _property_names: Vec<String>,
    ) -> MockProperties {
        item_ids
            .into_iter()
            .map(|item_id| (item_id, HashMap::new()))
            .collect()
    }

    fn event(&self, item_id: i32, event: String, _data: OwnedValue, timestamp: u32) {
        self.calls
            .events
            .lock()
            .unwrap()
            .push((item_id, event, timestamp));
    }
}

#[test]
fn transport_calls_a_real_session_bus_service() {
    let calls = Calls::default();
    let service = Builder::session()
        .unwrap()
        .name("com.example.GlobalMenuTest")
        .unwrap()
        .serve_at(
            "/com/example/GlobalMenu",
            MockDbusMenu {
                calls: calls.clone(),
            },
        )
        .unwrap()
        .build()
        .unwrap();

    let transport =
        ZbusDbusMenuTransport::session("com.example.GlobalMenuTest", "/com/example/GlobalMenu")
            .unwrap();

    let (revision, root) = transport.get_layout(0, -1, &[], 0).unwrap();
    assert_eq!(revision, 17);
    assert_eq!(root.id, 0);
    assert!(root.children.is_empty());

    assert!(transport.about_to_show(23).unwrap());
    assert_eq!(*calls.about_to_show.lock().unwrap(), vec![23]);

    assert_eq!(
        transport.about_to_show_group(&[23]).unwrap(),
        (Vec::<i32>::new(), Vec::<i32>::new())
    );
    assert_eq!(
        transport.get_group_properties(&[23], &[]).unwrap(),
        vec![(23, serde_json::json!({}))]
    );

    let rejected = transport.event(-1, DbusMenuEvent::Clicked, OwnedValue::from(0_i32), 1234);
    assert_eq!(
        rejected.unwrap_err().to_string(),
        "DBusMenu item ID must not be negative"
    );
    assert!(calls.events.lock().unwrap().is_empty());

    let mut cache = globalmenu_dbusmenu_provider::DbusMenuCache::new(
        Some("com.example.Editor".into()),
        Some("Editor".into()),
        vec![globalmenu_dbusmenu_provider::DbusMenuNode {
            id: 23,
            properties: serde_json::json!({"label": "Before"}),
            children: Vec::new(),
        }],
        17,
        true,
    );

    let mut layout_signals = transport.receive_layout_updated().unwrap();
    std::thread::sleep(Duration::from_millis(50));
    service
        .emit_signal(
            None::<&str>,
            "/com/example/GlobalMenu",
            "com.canonical.dbusmenu",
            "LayoutUpdated",
            &(18_u32, 0_i32),
        )
        .unwrap();
    let layout_message = layout_signals.next().unwrap();
    assert!(cache.apply_layout_signal_message(&layout_message).unwrap());
    assert!(cache.refresh_required());

    let mut property_signals = transport.receive_items_properties_updated().unwrap();
    std::thread::sleep(Duration::from_millis(50));
    let updated_properties = BTreeMap::from([(
        "label".to_owned(),
        zbus::zvariant::Value::new("After".to_owned())
            .try_into_owned()
            .unwrap(),
    )]);
    let updates = vec![(23, updated_properties)];
    let empty_removals: Vec<(i32, Vec<String>)> = Vec::new();
    service
        .emit_signal(
            None::<&str>,
            "/com/example/GlobalMenu",
            "com.canonical.dbusmenu",
            "ItemsPropertiesUpdated",
            &(updates, empty_removals),
        )
        .unwrap();
    let properties_message = property_signals.next().unwrap();
    let result = cache
        .apply_items_properties_signal_message(&properties_message)
        .unwrap();
    assert_eq!(result.updated_nodes, 1);
    assert_eq!(cache.snapshot().items[0].label, "After");

    let mut activation_signals = transport.receive_item_activation_requested().unwrap();
    std::thread::sleep(Duration::from_millis(50));
    service
        .emit_signal(
            None::<&str>,
            "/com/example/GlobalMenu",
            "com.canonical.dbusmenu",
            "ItemActivationRequested",
            &(31_i32, 987_u32),
        )
        .unwrap();
    let activation_message = activation_signals.next().unwrap();
    assert_eq!(
        decode_item_activation_requested(&activation_message).unwrap(),
        globalmenu_dbusmenu_provider::zbus_transport::ItemActivationRequested {
            item_id: 31,
            timestamp: 987,
        }
    );

    transport
        .event(23, DbusMenuEvent::Clicked, OwnedValue::from(0_i32), 1234)
        .unwrap();
    assert_eq!(
        *calls.events.lock().unwrap(),
        vec![(23, "clicked".to_owned(), 1234)]
    );

    drop(transport);
    drop(service);
}

struct MockAppMenuRegistrar;

#[zbus::interface(name = "com.canonical.AppMenu.Registrar")]
impl MockAppMenuRegistrar {
    fn get_menu_for_window(&self, _window_id: u32) -> (String, OwnedObjectPath) {
        (
            "com.example.Editor".to_owned(),
            "/com/example/Menu".try_into().unwrap(),
        )
    }
}

#[test]
fn discovers_x11_endpoint_from_canonical_appmenu_registrar() {
    let service = Builder::session()
        .unwrap()
        .name("com.canonical.AppMenu.Registrar")
        .unwrap()
        .serve_at("/com/canonical/AppMenu/Registrar", MockAppMenuRegistrar)
        .unwrap()
        .build()
        .unwrap();

    let (destination, object_path) = ZbusDbusMenuTransport::discover_x11_window(42).unwrap();
    assert_eq!(destination, "com.example.Editor");
    assert_eq!(object_path, "/com/example/Menu");

    let zero_window = ZbusDbusMenuTransport::discover_x11_window(0).unwrap_err();
    assert_eq!(zero_window.to_string(), "X11 window ID must be non-zero");

    drop(service);
}
