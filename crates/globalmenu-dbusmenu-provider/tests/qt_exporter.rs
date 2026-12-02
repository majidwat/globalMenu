use std::{
    env, fs,
    io::{BufRead, BufReader},
    process::{Child, Command, Stdio},
    thread,
    time::{Duration, Instant},
};

use globalmenu_dbusmenu_provider::{
    DbusMenuNode,
    zbus_transport::{DbusMenuEvent, DbusMenuSignal, ZbusDbusMenuTransport, decode_signal},
};
use zbus::zvariant::OwnedValue;

struct ChildGuard(Child);

impl Drop for ChildGuard {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

fn find_by_label<'a>(node: &'a DbusMenuNode, label: &str) -> Option<&'a DbusMenuNode> {
    if node
        .properties
        .get("label")
        .and_then(serde_json::Value::as_str)
        == Some(label)
    {
        return Some(node);
    }
    node.children
        .iter()
        .find_map(|child| find_by_label(child, label))
}

fn start_signal_monitor() -> (
    std::sync::mpsc::Receiver<DbusMenuSignal>,
    zbus::blocking::Connection,
    thread::JoinHandle<()>,
) {
    let (signal_sender, signal_receiver) = std::sync::mpsc::channel();
    let (connection_sender, connection_receiver) = std::sync::mpsc::channel();
    let monitor = thread::spawn(move || {
        let transport = ZbusDbusMenuTransport::session(
            "com.example.GlobalMenuQtExporter",
            "/com/example/GlobalMenu",
        )
        .expect("connect Qt exporter signal monitor");
        let connection = transport.connection_handle();
        let signals = transport
            .receive_all_signals()
            .expect("subscribe to Qt exporter signals");
        connection_sender
            .send(connection)
            .expect("send signal monitor connection");
        for message in signals {
            if let Ok(Some(signal)) = decode_signal(&message)
                && signal_sender.send(signal).is_err()
            {
                break;
            }
        }
    });
    let connection = connection_receiver
        .recv_timeout(Duration::from_secs(3))
        .expect("Qt exporter signal monitor becomes ready");
    (signal_receiver, connection, monitor)
}

#[test]
fn qt_dbusmenu_exporter_serves_layout_lazy_submenus_and_clicked_events() {
    let Ok(fixture) = env::var("GLOBALMENU_QT_DBUSMENU_FIXTURE") else {
        // The Qt integration fixture is optional for local developer machines.
        // CI installs libdbusmenu-qt5 and sets this variable explicitly.
        return;
    };

    let marker = env::temp_dir().join(format!(
        "globalmenu-dbusmenu-qt-click-{}.txt",
        std::process::id()
    ));
    let _ = fs::remove_file(&marker);

    let mut child = Command::new(fixture)
        .arg(&marker)
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("start the Qt DBusMenu exporter fixture");
    let stdout = child.stdout.take().expect("fixture stdout is piped");
    let _child_guard = ChildGuard(child);
    let mut reader = BufReader::new(stdout);
    let mut ready = String::new();
    reader
        .read_line(&mut ready)
        .expect("read Qt fixture readiness");
    assert_eq!(ready.trim(), "READY", "Qt DBusMenu fixture did not start");

    let transport = ZbusDbusMenuTransport::session(
        "com.example.GlobalMenuQtExporter",
        "/com/example/GlobalMenu",
    )
    .expect("connect to the real Qt DBusMenu exporter");

    let (signal_receiver, monitor_connection, monitor_thread) = start_signal_monitor();

    let (revision, root) = transport
        .get_layout(0, -1, &[], 0)
        .expect("read Qt exporter root layout");
    assert_eq!(root.id, 0);
    assert!(revision > 0);

    let open = find_by_label(&root, "Open").expect("Qt exporter exposes Open");
    let open_id = open.id;
    assert!(open.properties.get("shortcut").is_some());

    let tools = find_by_label(&root, "Tools").expect("Qt exporter exposes Tools submenu");
    let tools_id = tools.id;
    assert_eq!(
        tools
            .properties
            .get("children-display")
            .and_then(serde_json::Value::as_str),
        Some("submenu")
    );

    let toggle = find_by_label(&root, "Toggle").expect("Qt exporter exposes Toggle");
    let toggle_id = toggle.id;
    assert_eq!(
        toggle
            .properties
            .get("toggle-type")
            .and_then(serde_json::Value::as_str),
        Some("checkmark")
    );
    assert_eq!(
        toggle
            .properties
            .get("toggle-state")
            .and_then(serde_json::Value::as_i64),
        Some(1)
    );

    let disabled = find_by_label(&root, "Disabled").expect("Qt exporter exposes Disabled");
    assert_eq!(
        disabled
            .properties
            .get("enabled")
            .and_then(serde_json::Value::as_bool),
        Some(false)
    );

    assert!(
        transport.about_to_show(tools_id).expect("AboutToShow"),
        "Qt exporter should populate the lazy submenu"
    );
    let layout_signal = signal_receiver
        .recv_timeout(Duration::from_secs(3))
        .expect("real Qt exporter emits LayoutUpdated for lazy submenu changes");
    assert!(
        matches!(
            layout_signal,
            DbusMenuSignal::LayoutUpdated(update) if update.parent_id == tools_id
        ),
        "lazy submenu update should be reported as a subtree LayoutUpdated signal"
    );
    let (_, submenu) = transport
        .get_layout(tools_id, -1, &[], 0)
        .expect("read lazily populated submenu");
    assert_eq!(submenu.id, tools_id);
    assert!(
        find_by_label(&submenu, "Inspect").is_some(),
        "AboutToShow should populate the submenu through the real Qt exporter"
    );

    transport
        .event(open_id, DbusMenuEvent::Clicked, OwnedValue::from(0u32), 0)
        .expect("send clicked event to the Qt exporter");

    transport
        .event(toggle_id, DbusMenuEvent::Clicked, OwnedValue::from(0u32), 0)
        .expect("toggle a checkable Qt action");
    let property_signal = signal_receiver
        .recv_timeout(Duration::from_secs(3))
        .expect("real Qt exporter emits ItemsPropertiesUpdated for toggle changes");
    assert!(
        matches!(
            property_signal,
            DbusMenuSignal::ItemsPropertiesUpdated(ref update)
                if update.updated.iter().any(|(id, properties)| {
                    *id == toggle_id && properties.get("toggle-state") == Some(&serde_json::json!(0))
                })
        ),
        "checkmark state changes should arrive as an incremental property delta"
    );
    let (_, updated_root) = transport
        .get_layout(0, -1, &[], 0)
        .expect("read Qt menu after toggle event");
    let updated_toggle =
        find_by_label(&updated_root, "Toggle").expect("toggle remains in the menu");
    assert_eq!(
        updated_toggle
            .properties
            .get("toggle-state")
            .and_then(serde_json::Value::as_i64),
        Some(0)
    );

    let deadline = Instant::now() + Duration::from_secs(3);
    while Instant::now() < deadline && !marker.exists() {
        thread::sleep(Duration::from_millis(20));
    }
    assert!(
        marker.exists(),
        "the Qt QAction was not triggered by the DBusMenu clicked event"
    );
    let contents = fs::read_to_string(&marker).expect("read clicked marker");
    assert_eq!(contents, "clicked");
    let _ = fs::remove_file(marker);
    let _ = monitor_connection.close();
    monitor_thread
        .join()
        .expect("stop Qt exporter signal monitor cleanly");
}
