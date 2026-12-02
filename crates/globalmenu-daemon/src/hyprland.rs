//! Hyprland compositor window tracker using the documented IPC command socket.
//!
//! This adapter reports compositor-owned identity/focus metadata and can resolve
//! the active XWayland XID when the X11 active-window PID matches the focused
//! Hyprland client. D-Bus service/object paths still come only from the canonical
//! AppMenu Registrar, never from guessed class-name conventions.

use globalmenu_core::identity::{
    ApplicationKey, WindowAssociation, WindowKey, WindowTracker, WindowTrackerError,
};
use serde::Deserialize;
use std::{
    collections::BTreeMap,
    io::{Read, Write},
    os::unix::{fs::FileTypeExt, net::UnixStream},
    path::{Component, Path, PathBuf},
    process::{Command, Output, Stdio},
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
    thread,
    time::{Duration, Instant},
};

const TRACKER_ID: &str = "hyprland";
const MAX_RESPONSE_BYTES: usize = 16 * 1024 * 1024;

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum HyprlandEvent {
    ActiveWindowChanged(String),
    WindowClosed(String),
}

pub struct HyprlandEventMonitor {
    stop: Arc<AtomicBool>,
    stream: Arc<Mutex<Option<UnixStream>>>,
    thread: Option<thread::JoinHandle<()>>,
}

impl Drop for HyprlandEventMonitor {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Ok(mut stream) = self.stream.lock()
            && let Some(stream) = stream.take()
        {
            let _ = stream.shutdown(std::net::Shutdown::Both);
        }
        if let Some(thread) = self.thread.take() {
            thread.thread().unpark();
            let _ = thread.join();
        }
    }
}

fn run_command_with_timeout(program: &str, args: &[&str], timeout: Duration) -> Option<Output> {
    let mut child = Command::new(program)
        .args(args)
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .spawn()
        .ok()?;
    let deadline = Instant::now() + timeout;
    loop {
        match child.try_wait() {
            Ok(Some(status)) if status.success() => return child.wait_with_output().ok(),
            Ok(Some(_)) => return None,
            Ok(None) if Instant::now() < deadline => {
                thread::sleep(Duration::from_millis(10));
            }
            Ok(None) | Err(_) => {
                let _ = child.kill();
                let _ = child.wait();
                return None;
            }
        }
    }
}

fn parse_xprop_string_properties(output: &str) -> BTreeMap<String, String> {
    output
        .lines()
        .filter_map(|line| {
            let (name, value) = line.split_once('=')?;
            let name = name.split('(').next()?.trim();
            let value = value.trim();
            let value = value.strip_prefix('"')?.strip_suffix('"')?;
            (!name.is_empty() && !value.is_empty()).then(|| {
                (
                    name.to_owned(),
                    value.replace("\\\"", "\"").replace("\\\\", "\\"),
                )
            })
        })
        .collect()
}

fn parse_xprop_window_id(output: &str) -> Option<u32> {
    let (_, value) = output.split_once("window id #")?;
    let value = value.split_whitespace().next()?.trim_start_matches("0x");
    let id = u32::from_str_radix(value, 16).ok()?;
    (id != 0).then_some(id)
}

fn parse_xprop_pid(output: &str) -> Option<u32> {
    let (_, value) = output.split_once('=')?;
    value.trim().parse().ok()
}

fn parse_event_line(line: &str) -> Option<HyprlandEvent> {
    let (name, payload) = line.trim_end().split_once(">>")?;
    match name {
        "activewindowv2" => Some(HyprlandEvent::ActiveWindowChanged(
            payload.trim().to_owned(),
        )),
        "closewindow" if !payload.trim().is_empty() => {
            Some(HyprlandEvent::WindowClosed(payload.trim().to_owned()))
        }
        _ => None,
    }
}

#[derive(Clone, Debug)]
pub struct HyprlandWindowTracker {
    socket_path: PathBuf,
    timeout: Duration,
}

#[derive(Deserialize)]
struct HyprlandClient {
    address: String,
    #[serde(default)]
    class: String,
    #[serde(default)]
    title: String,
    #[serde(default)]
    pid: u32,
    #[serde(default)]
    xwayland: bool,
    #[serde(default = "default_true")]
    mapped: bool,
}

#[derive(Deserialize)]
struct HyprlandActiveWindow {
    #[serde(default)]
    address: String,
}

fn default_true() -> bool {
    true
}

impl HyprlandWindowTracker {
    pub fn from_env() -> Result<Self, WindowTrackerError> {
        let runtime_dir = std::env::var_os("XDG_RUNTIME_DIR")
            .ok_or_else(|| Self::error("XDG_RUNTIME_DIR is not set"))?;
        let signature = std::env::var("HYPRLAND_INSTANCE_SIGNATURE")
            .map_err(|_| Self::error("HYPRLAND_INSTANCE_SIGNATURE is not set"))?;
        let socket_path = Self::socket_path(Path::new(&runtime_dir), &signature)?;
        let metadata = std::fs::symlink_metadata(&socket_path)
            .map_err(|error| Self::error(format!("cannot inspect Hyprland IPC socket: {error}")))?;
        if !metadata.file_type().is_socket() {
            return Err(Self::error(format!(
                "Hyprland IPC path is not a Unix socket: {}",
                socket_path.display()
            )));
        }
        Ok(Self {
            socket_path,
            timeout: Duration::from_secs(2),
        })
    }

    fn socket_path(runtime_dir: &Path, signature: &str) -> Result<PathBuf, WindowTrackerError> {
        let mut components = Path::new(signature).components();
        if !matches!(components.next(), Some(Component::Normal(_))) || components.next().is_some() {
            return Err(Self::error(
                "HYPRLAND_INSTANCE_SIGNATURE must be a single path component",
            ));
        }
        Ok(runtime_dir
            .join("hypr")
            .join(signature)
            .join(".socket.sock"))
    }

    pub fn new(socket_path: PathBuf) -> Self {
        Self {
            socket_path,
            timeout: Duration::from_secs(2),
        }
    }

    /// Resolve the active XWayland XID for a tracked window without guessing.
    ///
    /// The X11 active-window property is accepted only when its _NET_WM_PID
    /// matches the focused Hyprland client's PID. Missing xprop/XWayland support
    /// or ambiguous state returns None and leaves manual endpoint mapping intact.
    pub fn x11_window_id(
        &self,
        window: &WindowAssociation,
    ) -> Result<Option<u32>, WindowTrackerError> {
        let clients: Vec<HyprlandClient> = serde_json::from_slice(&self.query("j/clients")?)
            .map_err(|error| Self::error(format!("invalid client-list JSON: {error}")))?;
        let Some(client) = clients
            .iter()
            .find(|client| client.address == window.window.value && client.mapped)
        else {
            return Ok(None);
        };
        if !client.xwayland || client.pid == 0 {
            return Ok(None);
        }

        let Some(active) = run_command_with_timeout(
            "xprop",
            &["-root", "_NET_ACTIVE_WINDOW"],
            Duration::from_millis(750),
        ) else {
            return Ok(None);
        };
        let Some(window_id) = parse_xprop_window_id(&String::from_utf8_lossy(&active.stdout))
        else {
            return Ok(None);
        };
        let window_arg = format!("0x{window_id:x}");
        let Some(pid_output) = run_command_with_timeout(
            "xprop",
            &["-id", &window_arg, "_NET_WM_PID"],
            Duration::from_millis(750),
        ) else {
            return Ok(None);
        };
        let pid = parse_xprop_pid(&String::from_utf8_lossy(&pid_output.stdout));
        Ok((pid == Some(client.pid)).then_some(window_id))
    }

    /// Read GTK's documented X11 window properties for a PID-verified XWayland window.
    ///
    /// GTK exports its application/action/menu object paths as window properties.
    /// This deliberately returns no data for native Wayland windows without an XID.
    pub fn x11_window_properties(
        &self,
        window: &WindowAssociation,
    ) -> Result<Option<BTreeMap<String, String>>, WindowTrackerError> {
        let Some(xid) = self.x11_window_id(window)? else {
            return Ok(None);
        };
        let window_arg = format!("0x{xid:x}");
        let properties = [
            "_GTK_APPLICATION_ID",
            "_GTK_UNIQUE_BUS_NAME",
            "_GTK_APPLICATION_OBJECT_PATH",
            "_GTK_APP_MENU_OBJECT_PATH",
            "_GTK_MENUBAR_OBJECT_PATH",
            "_GTK_WINDOW_OBJECT_PATH",
        ];
        let mut args = vec!["-id", window_arg.as_str()];
        args.extend(properties);
        let Some(output) = run_command_with_timeout("xprop", &args, Duration::from_millis(750))
        else {
            return Ok(None);
        };
        let decoded = parse_xprop_string_properties(&String::from_utf8_lossy(&output.stdout));
        Ok((!decoded.is_empty()).then_some(decoded))
    }

    /// Return the sibling Hyprland event socket path.
    pub fn event_socket_path(&self) -> PathBuf {
        self.socket_path.with_file_name(".socket2.sock")
    }

    /// Start a reconnecting monitor for focus and window-close events.
    pub fn start_event_monitor(
        &self,
        callback: Arc<dyn Fn(HyprlandEvent) + Send + Sync>,
    ) -> Result<HyprlandEventMonitor, WindowTrackerError> {
        let socket_path = self.event_socket_path();
        let stop = Arc::new(AtomicBool::new(false));
        let stream = Arc::new(Mutex::new(None));
        let thread_stop = Arc::clone(&stop);
        let thread_stream = Arc::clone(&stream);
        let monitor_thread = thread::Builder::new()
            .name("hyprland-events".to_owned())
            .spawn(move || {
                let mut retry_delay = Duration::from_secs(2);
                loop {
                    if thread_stop.load(Ordering::Acquire) {
                        break;
                    }
                    match UnixStream::connect(&socket_path) {
                        Ok(mut connection) => {
                            if let Err(error) =
                                connection.set_read_timeout(Some(Duration::from_millis(500)))
                            {
                                eprintln!("Hyprland event socket timeout setup failed: {error}");
                                thread::park_timeout(retry_delay);
                                continue;
                            }
                            if let Ok(mut active) = thread_stream.lock() {
                                *active = connection.try_clone().ok();
                            }
                            let mut pending = String::new();
                            let mut bytes = [0_u8; 4096];
                            loop {
                                if thread_stop.load(Ordering::Acquire) {
                                    break;
                                }
                                match connection.read(&mut bytes) {
                                    Ok(0) => break,
                                    Ok(count) => {
                                        pending.push_str(
                                            String::from_utf8_lossy(&bytes[..count]).as_ref(),
                                        );
                                        while let Some(newline) = pending.find('\n') {
                                            let line = pending[..newline].to_owned();
                                            pending.drain(..=newline);
                                            if let Some(event) = parse_event_line(&line) {
                                                callback(event);
                                            }
                                        }
                                        if pending.len() > 65_536 {
                                            eprintln!("Hyprland event line exceeded 64 KiB; discarding buffered data");
                                            pending.clear();
                                        }
                                        retry_delay = Duration::from_secs(2);
                                    }
                                    Err(error)
                                        if matches!(
                                            error.kind(),
                                            std::io::ErrorKind::WouldBlock
                                                | std::io::ErrorKind::TimedOut
                                        ) => {}
                                    Err(error) => {
                                        eprintln!("Hyprland event socket read failed: {error}");
                                        break;
                                    }
                                }
                            }
                        }
                        Err(error) => {
                            eprintln!("Hyprland event socket connection failed: {error}");
                        }
                    }
                    if let Ok(mut active) = thread_stream.lock() {
                        active.take();
                    }
                    if thread_stop.load(Ordering::Acquire) {
                        break;
                    }
                    thread::park_timeout(retry_delay);
                    retry_delay = retry_delay.saturating_mul(2).min(Duration::from_secs(30));
                }
            })
            .map_err(|error| {
                Self::error(format!("could not start Hyprland event monitor: {error}"))
            })?;
        Ok(HyprlandEventMonitor {
            stop,
            stream,
            thread: Some(monitor_thread),
        })
    }

    fn error(message: impl Into<String>) -> WindowTrackerError {
        WindowTrackerError {
            tracker: TRACKER_ID.into(),
            message: message.into(),
            recoverable: true,
        }
    }

    fn query(&self, command: &str) -> Result<Vec<u8>, WindowTrackerError> {
        let mut stream = UnixStream::connect(&self.socket_path)
            .map_err(|error| Self::error(format!("connect failed: {error}")))?;
        stream
            .set_read_timeout(Some(self.timeout))
            .map_err(|error| Self::error(format!("set read timeout failed: {error}")))?;
        stream
            .set_write_timeout(Some(self.timeout))
            .map_err(|error| Self::error(format!("set write timeout failed: {error}")))?;
        stream
            .write_all(command.as_bytes())
            .map_err(|error| Self::error(format!("send command failed: {error}")))?;
        stream
            .shutdown(std::net::Shutdown::Write)
            .map_err(|error| Self::error(format!("close command stream failed: {error}")))?;
        let mut response = Vec::new();
        let mut chunk = [0_u8; 8192];
        loop {
            let count = stream
                .read(&mut chunk)
                .map_err(|error| Self::error(format!("read response failed: {error}")))?;
            if count == 0 {
                break;
            }
            response.extend_from_slice(&chunk[..count]);
            if response.len() > MAX_RESPONSE_BYTES {
                return Err(Self::error("Hyprland IPC response exceeded 16 MiB"));
            }
            if serde_json::from_slice::<serde_json::Value>(&response).is_ok() {
                break;
            }
        }
        if response.is_empty() {
            return Err(Self::error("Hyprland IPC returned an empty response"));
        }
        Ok(response)
    }

    fn active_address(&self) -> Result<Option<String>, WindowTrackerError> {
        let bytes = self.query("j/activewindow")?;
        let active: HyprlandActiveWindow = serde_json::from_slice(&bytes)
            .map_err(|error| Self::error(format!("invalid active-window JSON: {error}")))?;
        Ok((!active.address.is_empty()).then_some(active.address))
    }

    fn parse_clients(
        bytes: &[u8],
        active_address: Option<&str>,
    ) -> Result<Vec<WindowAssociation>, WindowTrackerError> {
        let clients: Vec<HyprlandClient> = serde_json::from_slice(bytes)
            .map_err(|error| Self::error(format!("invalid client-list JSON: {error}")))?;
        Ok(clients
            .into_iter()
            .filter(|client| client.mapped && !client.address.is_empty())
            .map(|client| {
                let application = (!client.class.is_empty()).then(|| ApplicationKey {
                    namespace: "app_id".into(),
                    value: client.class,
                });
                WindowAssociation {
                    window: WindowKey {
                        tracker: TRACKER_ID.into(),
                        value: client.address.clone(),
                    },
                    application,
                    pid: (client.pid != 0).then_some(client.pid),
                    title: (!client.title.is_empty()).then_some(client.title),
                    focused: active_address == Some(client.address.as_str()),
                }
            })
            .collect())
    }
}

impl WindowTracker for HyprlandWindowTracker {
    fn windows(&self) -> Result<Vec<WindowAssociation>, WindowTrackerError> {
        let active = self.active_address()?;
        let clients = self.query("j/clients")?;
        Self::parse_clients(&clients, active.as_deref())
    }

    fn focused_window(&self) -> Result<Option<WindowKey>, WindowTrackerError> {
        Ok(self.active_address()?.map(|value| WindowKey {
            tracker: TRACKER_ID.into(),
            value,
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    #[test]
    fn parses_xprop_active_window_and_pid_properties() {
        assert_eq!(
            parse_xprop_window_id("_NET_ACTIVE_WINDOW(WINDOW): window id # 0x1234"),
            Some(0x1234)
        );
        assert_eq!(
            parse_xprop_window_id("_NET_ACTIVE_WINDOW(WINDOW): window id # 0x0"),
            None
        );
        assert_eq!(
            parse_xprop_pid("_NET_WM_PID(CARDINAL) = 12345"),
            Some(12345)
        );
        assert_eq!(parse_xprop_pid("_NET_WM_PID(CARDINAL) = not found"), None);
    }

    #[test]
    fn parses_gtk_window_object_path_properties_without_untrusted_lines() {
        let output = concat!(
            "_GTK_APPLICATION_ID(STRING) = \"org.example.App\"\n",
            "_GTK_UNIQUE_BUS_NAME(STRING) = \":1.42\"\n",
            "_GTK_WINDOW_OBJECT_PATH(STRING) = \"/org/example/App/window/2\"\n",
            "_NET_WM_PID(CARDINAL) = 123",
        );
        let properties = parse_xprop_string_properties(output);
        assert_eq!(
            properties.get("_GTK_APPLICATION_ID").map(String::as_str),
            Some("org.example.App")
        );
        assert_eq!(
            properties.get("_GTK_UNIQUE_BUS_NAME").map(String::as_str),
            Some(":1.42")
        );
        assert!(!properties.contains_key("_NET_WM_PID"));
    }

    #[test]
    fn command_timeout_kills_a_stalled_helper_process() {
        let started = Instant::now();
        assert!(
            run_command_with_timeout("/bin/sleep", &["2"], Duration::from_millis(50)).is_none()
        );
        assert!(started.elapsed() < Duration::from_secs(1));
    }

    #[test]
    fn event_socket_path_is_sibling_of_command_socket() {
        let tracker =
            HyprlandWindowTracker::new(PathBuf::from("/run/user/1000/hypr/instance/.socket.sock"));
        assert_eq!(
            tracker.event_socket_path(),
            PathBuf::from("/run/user/1000/hypr/instance/.socket2.sock")
        );
    }

    #[test]
    fn parses_only_focus_and_window_close_events() {
        assert_eq!(
            parse_event_line("activewindowv2>>0x1234"),
            Some(HyprlandEvent::ActiveWindowChanged("0x1234".into()))
        );
        assert_eq!(
            parse_event_line("closewindow>>0x5678"),
            Some(HyprlandEvent::WindowClosed("0x5678".into()))
        );
        assert_eq!(parse_event_line("workspace>>2"), None);
        assert_eq!(parse_event_line("closewindow>>"), None);
    }

    #[test]
    fn parses_hyprland_clients_and_marks_only_the_active_window() {
        let clients = json!([
            {
                "address": "0xabc",
                "class": "org.example.Editor",
                "title": "Document",
                "pid": 42,
                "mapped": true
            },
            {
                "address": "0xdef",
                "class": "org.example.Terminal",
                "title": "Shell",
                "pid": 43,
                "mapped": true
            },
            {
                "address": "0xdead",
                "class": "hidden",
                "title": "Hidden",
                "pid": 44,
                "mapped": false
            }
        ]);
        let windows =
            HyprlandWindowTracker::parse_clients(clients.to_string().as_bytes(), Some("0xdef"))
                .unwrap();
        assert_eq!(windows.len(), 2);
        assert!(!windows[0].focused);
        assert!(windows[1].focused);
        assert_eq!(
            windows[0].application.as_ref().unwrap().value,
            "org.example.Editor"
        );
        assert_eq!(windows[1].window.tracker, "hyprland");
    }

    #[test]
    fn query_returns_when_complete_json_arrives_without_waiting_for_eof() {
        use std::os::unix::net::UnixListener;
        use std::sync::mpsc;
        use std::thread;

        let path =
            std::env::temp_dir().join(format!("globalmenu-hyprland-ipc-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let (release_tx, release_rx) = mpsc::channel();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut command = String::new();
            stream.read_to_string(&mut command).unwrap();
            assert_eq!(command, "j/clients");
            stream.write_all(b"[]").unwrap();
            release_rx.recv_timeout(Duration::from_secs(3)).unwrap();
        });

        let tracker = HyprlandWindowTracker::new(path.clone());
        assert_eq!(tracker.query("j/clients").unwrap(), b"[]");
        release_tx.send(()).unwrap();
        server.join().unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[test]
    fn event_monitor_receives_focus_and_close_events_from_socket() {
        use std::os::unix::net::UnixListener;
        use std::sync::mpsc;

        let directory =
            std::env::temp_dir().join(format!("globalmenu-hyprland-events-{}", std::process::id()));
        std::fs::create_dir_all(&directory).unwrap();
        let event_path = directory.join(".socket2.sock");
        let _ = std::fs::remove_file(&event_path);
        let listener = UnixListener::bind(&event_path).unwrap();
        let tracker = HyprlandWindowTracker::new(directory.join(".socket.sock"));
        let (sender, receiver) = mpsc::channel();
        let monitor = tracker
            .start_event_monitor(Arc::new(move |event| {
                let _ = sender.send(event);
            }))
            .unwrap();

        let (mut server, _) = listener.accept().unwrap();
        server
            .write_all(b"workspace>>2\nactivewindowv2>>0x1234\nclosewindow>>0x5678\n")
            .unwrap();
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(2)).unwrap(),
            HyprlandEvent::ActiveWindowChanged("0x1234".into())
        );
        assert_eq!(
            receiver.recv_timeout(Duration::from_secs(2)).unwrap(),
            HyprlandEvent::WindowClosed("0x5678".into())
        );

        drop(server);
        drop(monitor);
        std::fs::remove_file(event_path).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }

    #[test]
    fn rejects_hyprland_signatures_that_escape_the_runtime_directory() {
        let runtime = Path::new("/run/user/1000");
        for signature in [
            "",
            ".",
            "..",
            "../other",
            "nested/session",
            "/tmp/elsewhere",
        ] {
            assert!(HyprlandWindowTracker::socket_path(runtime, signature).is_err());
        }
        assert_eq!(
            HyprlandWindowTracker::socket_path(runtime, "session-123").unwrap(),
            runtime.join("hypr/session-123/.socket.sock")
        );
    }

    #[test]
    fn rejects_invalid_client_json() {
        assert!(HyprlandWindowTracker::parse_clients(b"not-json", None).is_err());
    }
}
