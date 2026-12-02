use globalmenu_core::identity::{ApplicationKey, WindowAssociation, WindowKey};
use globalmenu_daemon::{MenuProvider, atspi::AtspiProvider};
use std::{
    env, fs,
    path::PathBuf,
    thread,
    time::{Duration, Instant},
};

fn find_action<'a>(
    items: &'a [globalmenu_core::MenuItem],
    label: &str,
) -> Option<&'a globalmenu_core::MenuItem> {
    for item in items {
        if item.label == label && item.action.is_some() {
            return Some(item);
        }
        if let Some(found) = find_action(&item.children, label) {
            return Some(found);
        }
    }
    None
}

#[test]
fn discovers_and_activates_a_real_gtk_accessible_menu_item() {
    let Ok(pid) = env::var("GLOBALMENU_ATSPI_FIXTURE_PID") else {
        eprintln!("Skipping live AT-SPI fixture: GLOBALMENU_ATSPI_FIXTURE_PID is not set");
        return;
    };
    let pid = pid.parse::<u32>().expect("fixture PID must be numeric");
    let marker = PathBuf::from(
        env::var_os("GLOBALMENU_ATSPI_MARKER").expect("fixture marker path must be set"),
    );
    let _ = fs::remove_file(&marker);

    let window = WindowAssociation {
        window: WindowKey {
            tracker: "atspi-live-test".into(),
            value: "gtk-fixture-window".into(),
        },
        application: Some(ApplicationKey {
            namespace: "app_id".into(),
            value: "org.example.GlobalMenuAtspiFixture".into(),
        }),
        pid: Some(pid),
        title: Some("GlobalMenu AT-SPI Fixture".into()),
        focused: true,
    };
    let provider = AtspiProvider;
    let deadline = Instant::now() + Duration::from_secs(12);
    let snapshot = loop {
        match provider.menu_for_window(&window) {
            Ok(Some(snapshot)) => {
                if find_action(&snapshot.items, "Activate Marker").is_some() {
                    break snapshot;
                }
            }
            Ok(None) | Err(_) => {}
        }
        assert!(
            Instant::now() < deadline,
            "GTK fixture did not publish its AT-SPI menu"
        );
        thread::sleep(Duration::from_millis(150));
    };

    let item = find_action(&snapshot.items, "Activate Marker")
        .expect("fixture menu item must expose an AT-SPI action");
    let action = item.action.clone().expect("checked above");
    provider
        .activate(&window, &action)
        .expect("AT-SPI DoAction must activate the GTK menu item");

    let deadline = Instant::now() + Duration::from_secs(5);
    while !marker.is_file() && Instant::now() < deadline {
        thread::sleep(Duration::from_millis(50));
    }
    let contents = fs::read_to_string(&marker).expect("GTK activation marker must be written");
    assert_eq!(contents, "activated");
}
