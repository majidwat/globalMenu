use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use globalmenu_dbusmenu_provider::zbus_transport::{
    DbusMenuEvent, ZbusDbusMenuTransport,
};
use zbus::blocking::connection::Builder;
use zbus::zvariant::OwnedValue;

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
    ) -> (u32, (i32, HashMap<String, OwnedValue>, Vec<OwnedValue>)) {
        (17, (0, HashMap::new(), Vec::new()))
    }

    fn about_to_show(&self, item_id: i32) -> bool {
        self.calls.about_to_show.lock().unwrap().push(item_id);
        true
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

    let transport = ZbusDbusMenuTransport::session(
        "com.example.GlobalMenuTest",
        "/com/example/GlobalMenu",
    )
    .unwrap();

    let (revision, root) = transport.get_layout(0, -1, &[], 0).unwrap();
    assert_eq!(revision, 17);
    assert_eq!(root.id, 0);
    assert!(root.children.is_empty());

    assert!(transport.about_to_show(23).unwrap());
    assert_eq!(*calls.about_to_show.lock().unwrap(), vec![23]);

    transport
        .event(
            23,
            DbusMenuEvent::Clicked,
            OwnedValue::from(0_i32),
            1234,
        )
        .unwrap();
    assert_eq!(
        *calls.events.lock().unwrap(),
        vec![(23, "clicked".to_owned(), 1234)]
    );

    drop(transport);
    drop(service);
}
