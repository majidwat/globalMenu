use globalmenu_core::identity::{ApplicationKey, WindowAssociation, WindowKey};
use globalmenu_core::provider_error::ProviderErrorKind;
use globalmenu_daemon::{
    MenuProvider,
    atspi::{AtspiEventMonitor, AtspiProvider},
};
use std::{
    env, fs,
    path::PathBuf,
    sync::{
        Arc,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

fn find_submenu<'a>(
    items: &'a [globalmenu_core::MenuItem],
    label: &str,
) -> Option<&'a globalmenu_core::MenuItem> {
    for item in items {
        if item.label == label && item.kind == globalmenu_core::MenuItemKind::Submenu {
            return Some(item);
        }
        if let Some(found) = find_submenu(&item.children, label) {
            return Some(found);
        }
    }
    None
}

fn find_visible_action<'a>(
    items: &'a [globalmenu_core::MenuItem],
    label: &str,
) -> Option<&'a globalmenu_core::MenuItem> {
    for item in items {
        if item.label == label && item.visible && item.action.is_some() {
            return Some(item);
        }
        if let Some(found) = find_visible_action(&item.children, label) {
            return Some(found);
        }
    }
    None
}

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
    let event_count = Arc::new(AtomicUsize::new(0));
    let event_count_callback = Arc::clone(&event_count);
    let event_monitor = AtspiEventMonitor::start(Arc::new(move || {
        event_count_callback.fetch_add(1, Ordering::Relaxed);
    }))
    .expect("AT-SPI event monitor thread must start");
    let deadline = Instant::now() + Duration::from_secs(12);
    let snapshot = loop {
        if let Ok(Some(snapshot)) = provider.menu_for_window(&window)
            && find_submenu(&snapshot.items, "File").is_some()
        {
            break snapshot;
        }
        assert!(
            Instant::now() < deadline,
            "GTK fixture did not publish its AT-SPI menu"
        );
        thread::sleep(Duration::from_millis(150));
    };

    // Exercise actual nested GTK menu expansion. LibreOffice exposes
    // several top-level menus whose accessibility children may be hidden
    // until the corresponding native menu item is opened.
    let file_menu =
        find_submenu(&snapshot.items, "File").expect("File must be exposed as a native submenu");
    let file_opened = provider
        .open_submenu(&window, &file_menu.id)
        .expect("opening File must succeed")
        .expect("File must return an expanded snapshot");
    let advanced = find_submenu(&file_opened.items, "Advanced")
        .expect("File must expose its nested Advanced submenu");
    let advanced_opened = provider
        .open_submenu(&window, &advanced.id)
        .expect("opening Advanced must succeed")
        .expect("Advanced must return an expanded snapshot");
    assert!(
        find_visible_action(&advanced_opened.items, "Activate Marker").is_some(),
        "nested submenu expansion must expose its native action"
    );

    for label in ["Window", "Tools", "Table", "Help"] {
        let submenu = find_submenu(&snapshot.items, label)
            .unwrap_or_else(|| panic!("{label} must be exposed as a native submenu"));
        let expanded = provider
            .open_submenu(&window, &submenu.id)
            .unwrap_or_else(|error| panic!("opening {label} must succeed: {error:?}"))
            .unwrap_or_else(|| panic!("{label} must return an expanded snapshot"));
        let action_label = format!("{label} Action");
        assert!(
            find_visible_action(&expanded.items, &action_label).is_some(),
            "{label} must expose its menu actions after opening"
        );
    }

    let item = find_visible_action(&advanced_opened.items, "Activate Marker")
        .expect("fixture menu item must expose an AT-SPI action");
    let action = item.action.clone().expect("checked above");
    let event_count_before_activation = event_count.load(Ordering::Relaxed);
    provider
        .activate(&window, &action)
        .expect("AT-SPI DoAction must activate the GTK menu item");

    let deadline = Instant::now() + Duration::from_secs(5);
    let contents = loop {
        if let Ok(contents) = fs::read_to_string(&marker)
            && contents == "activated"
        {
            break contents;
        }
        assert!(
            Instant::now() < deadline,
            "GTK activation marker was not fully written"
        );
        thread::sleep(Duration::from_millis(50));
    };
    assert_eq!(contents, "activated");

    let event_deadline = Instant::now() + Duration::from_secs(5);
    while event_count.load(Ordering::Relaxed) <= event_count_before_activation
        && Instant::now() < event_deadline
    {
        thread::sleep(Duration::from_millis(50));
    }
    assert!(
        event_count.load(Ordering::Relaxed) > event_count_before_activation,
        "AT-SPI Object/Cache event monitor did not receive a new GTK state-change event"
    );

    // Linux comm names are limited to 15 bytes; use a bracketed full-command-line
    // match so pkill does not silently miss `at-spi2-registryd`.
    // Restart the accessibility registry while the GTK application remains alive.
    // The event monitor must reconnect, re-subscribe, and notify the daemon so the
    // focused application's menu snapshot can be rebuilt.
    let reconnect_baseline = event_count.load(Ordering::Relaxed);
    let registry_restart = std::process::Command::new("pkill")
        .args(["-TERM", "-f", "[a]t-spi2-registryd"])
        .status()
        .expect("pkill must be available in the Linux smoke-test environment");
    assert!(
        registry_restart.success(),
        "the live AT-SPI registry daemon must be running and restartable"
    );
    let reconnect_deadline = Instant::now() + Duration::from_secs(12);
    while event_count.load(Ordering::Relaxed) <= reconnect_baseline
        && Instant::now() < reconnect_deadline
    {
        thread::sleep(Duration::from_millis(100));
    }
    assert!(
        event_count.load(Ordering::Relaxed) > reconnect_baseline,
        "AT-SPI monitor did not reconnect and request a focused-window refresh after registry restart"
    );
    let refresh_deadline = Instant::now() + Duration::from_secs(8);
    let refreshed = loop {
        if let Ok(Some(snapshot)) = provider.menu_for_window(&window)
            && find_action(&snapshot.items, "Activate Marker").is_some()
        {
            break snapshot;
        }
        assert!(
            Instant::now() < refresh_deadline,
            "GTK menu was not rediscovered after AT-SPI registry reconnection"
        );
        thread::sleep(Duration::from_millis(100));
    };
    assert!(
        find_action(&refreshed.items, "Activate Marker").is_some(),
        "reconnected AT-SPI registry should expose the GTK fixture menu again"
    );

    let terminated = std::process::Command::new("kill")
        .args(["-TERM", &pid.to_string()])
        .status()
        .expect("kill utility must be available in the Linux smoke-test environment");
    assert!(
        terminated.success(),
        "GTK fixture process must terminate cleanly"
    );
    let disconnect_deadline = Instant::now() + Duration::from_secs(3);
    while std::process::Command::new("kill")
        .args(["-0", &pid.to_string()])
        .status()
        .is_ok_and(|status| status.success())
        && Instant::now() < disconnect_deadline
    {
        thread::sleep(Duration::from_millis(25));
    }
    let disconnected = provider
        .activate(&window, &action)
        .expect_err("an action owned by an exited application must not be invoked");
    assert_eq!(disconnected.kind, ProviderErrorKind::Unavailable);

    drop(event_monitor);
}
