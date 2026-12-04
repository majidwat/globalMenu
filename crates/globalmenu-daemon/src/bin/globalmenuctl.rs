//! Small command-line client for the Global Menu daemon IPC socket.
use globalmenu_core::ipc::{IpcEnvelope, IpcEvent, IpcMessage, IpcRequest, IpcResponse};
use std::{
    env,
    error::Error,
    path::{Path, PathBuf},
};
use tokio::{
    io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt, BufReader},
    net::UnixStream,
};

const MAX_FRAME_BYTES: usize = 1024 * 1024;

fn default_socket_path() -> Result<PathBuf, Box<dyn Error>> {
    let runtime_dir = env::var_os("XDG_RUNTIME_DIR").ok_or_else(|| {
        std::io::Error::new(
            std::io::ErrorKind::NotFound,
            "XDG_RUNTIME_DIR is not set; pass --socket PATH",
        )
    })?;
    Ok(PathBuf::from(runtime_dir).join("globalmenu.sock"))
}

async fn request_inner(
    socket_path: &Path,
    request: IpcRequest,
) -> Result<IpcResponse, Box<dyn Error>> {
    let stream = UnixStream::connect(socket_path).await?;
    let (read_half, mut write_half) = stream.into_split();
    let mut frame = serde_json::to_vec(&IpcEnvelope::request(request))?;
    if frame.len() > MAX_FRAME_BYTES {
        return Err("request exceeds the 1 MiB IPC frame limit".into());
    }
    frame.push(b'\n');
    write_half.write_all(&frame).await?;
    write_half.shutdown().await?;

    let reader = BufReader::new(read_half);
    let mut limited = reader.take((MAX_FRAME_BYTES + 2) as u64);
    let mut response_line = String::new();
    let read = limited.read_line(&mut response_line).await?;
    if read == 0 {
        return Err("daemon closed the connection without a response".into());
    }
    if read > MAX_FRAME_BYTES + 1 {
        return Err("daemon response exceeds the 1 MiB IPC frame limit".into());
    }
    if !response_line.ends_with('\n') {
        return Err("daemon response is not newline-terminated".into());
    }
    let envelope: IpcEnvelope = serde_json::from_str(response_line.trim_end())?;
    envelope.validate_version()?;
    match envelope.message {
        IpcMessage::Response(response) => Ok(response),
        _ => Err("daemon returned a non-response IPC message".into()),
    }
}

async fn stream_events(socket_path: &Path) -> Result<(), Box<dyn Error>> {
    let stream = UnixStream::connect(socket_path).await?;
    let (read_half, mut write_half) = stream.into_split();
    let mut frame = serde_json::to_vec(&IpcEnvelope::request(IpcRequest::SubscribeEvents))?;
    if frame.len() > MAX_FRAME_BYTES {
        return Err("event subscription request exceeds the IPC frame limit".into());
    }
    frame.push(b'\n');
    write_half.write_all(&frame).await?;
    write_half.flush().await?;

    let mut reader = BufReader::new(read_half);
    let mut subscribed = false;
    loop {
        let mut line = String::new();
        let read = reader.read_line(&mut line).await?;
        if read == 0 {
            return if subscribed {
                Ok(())
            } else {
                Err("daemon closed the connection before confirming event subscription".into())
            };
        }
        if read > MAX_FRAME_BYTES + 1 {
            return Err("daemon event frame exceeds the 1 MiB IPC frame limit".into());
        }
        if !line.ends_with('\n') {
            return Err("daemon event frame is not newline-terminated".into());
        }
        let envelope: IpcEnvelope = serde_json::from_str(line.trim_end())?;
        envelope.validate_version()?;
        match envelope.message {
            IpcMessage::Response(IpcResponse::EventsSubscribed) => subscribed = true,
            IpcMessage::Response(IpcResponse::Error { code, message, .. }) => {
                return Err(format!("event subscription rejected ({code}): {message}").into());
            }
            IpcMessage::Event(event) if subscribed => print_json(&event)?,
            IpcMessage::Event(_) => {
                return Err("daemon sent an event before confirming subscription".into());
            }
            _ => return Err("daemon returned an unexpected IPC message in event stream".into()),
        }
    }
}

async fn stream_one_event(
    socket_path: &Path,
    wait: std::time::Duration,
) -> Result<Option<IpcEvent>, Box<dyn Error>> {
    let stream = UnixStream::connect(socket_path).await?;
    let (read_half, mut write_half) = stream.into_split();
    let mut frame = serde_json::to_vec(&IpcEnvelope::request(IpcRequest::SubscribeEvents))?;
    if frame.len() > MAX_FRAME_BYTES {
        return Err("event subscription request exceeds the IPC frame limit".into());
    }
    frame.push(b'\n');
    write_half.write_all(&frame).await?;
    write_half.flush().await?;

    let mut reader = BufReader::new(read_half);
    let mut line = String::new();
    let read = tokio::time::timeout(wait, reader.read_line(&mut line)).await??;
    if read == 0 {
        return Err("daemon closed the connection before confirming event subscription".into());
    }
    if read > MAX_FRAME_BYTES + 1 || !line.ends_with('\n') {
        return Err("daemon returned an invalid event subscription frame".into());
    }
    let acknowledgement: IpcEnvelope = serde_json::from_str(line.trim_end())?;
    acknowledgement.validate_version()?;
    match acknowledgement.message {
        IpcMessage::Response(IpcResponse::EventsSubscribed) => {}
        IpcMessage::Response(IpcResponse::Error { code, message, .. }) => {
            return Err(format!("event subscription rejected ({code}): {message}").into());
        }
        _ => return Err("daemon did not confirm event subscription".into()),
    }

    line.clear();
    let read = match tokio::time::timeout(wait, reader.read_line(&mut line)).await {
        Ok(result) => result?,
        Err(_) => return Ok(None),
    };
    if read == 0 {
        return Ok(None);
    }
    if read > MAX_FRAME_BYTES + 1 || !line.ends_with('\n') {
        return Err("daemon event frame is invalid or exceeds the 1 MiB limit".into());
    }
    let envelope: IpcEnvelope = serde_json::from_str(line.trim_end())?;
    envelope.validate_version()?;
    match envelope.message {
        IpcMessage::Event(event) => {
            print_json(&event)?;
            Ok(Some(event))
        }
        IpcMessage::Response(IpcResponse::Error { code, message, .. }) => {
            Err(format!("event stream failed ({code}): {message}").into())
        }
        _ => Err("daemon returned an unexpected message in one-shot event stream".into()),
    }
}

async fn request(socket_path: &Path, request: IpcRequest) -> Result<IpcResponse, Box<dyn Error>> {
    tokio::time::timeout(
        std::time::Duration::from_secs(5),
        request_inner(socket_path, request),
    )
    .await
    .map_err(|_| {
        std::io::Error::new(
            std::io::ErrorKind::TimedOut,
            "Global Menu daemon request timed out",
        )
    })?
}

fn print_json(value: &impl serde::Serialize) -> Result<(), Box<dyn Error>> {
    println!("{}", serde_json::to_string(value)?);
    Ok(())
}

#[tokio::main]
async fn main() -> Result<(), Box<dyn Error>> {
    let mut args = env::args().skip(1);
    let first = args.next().unwrap_or_else(|| "help".into());
    let (socket_override, command) = if first == "--socket" {
        (
            Some(PathBuf::from(
                args.next().ok_or("--socket requires a path")?,
            )),
            args.next().unwrap_or_else(|| "help".into()),
        )
    } else {
        (None, first)
    };

    if matches!(command.as_str(), "help" | "--help" | "-h") {
        println!(
            "globalmenuctl [--socket PATH] COMMAND\n\n\
             Commands:\n\
             status                 Show daemon and registered providers\n\
             focused                Show the focused window\n\
             snapshot                Fetch focused window and its native menu\n\
             menu WINDOW_ID          Fetch a window menu\n\
             activate WINDOW_ID ITEM_ID  Activate a native menu item\n\
             submenu WINDOW_ID ITEM_ID   Open a native submenu\n             close-submenu WINDOW_ID ITEM_ID  Close a native submenu\n             events                       Stream daemon events until disconnected\n"
        );
        return Ok(());
    }

    let socket_path = match socket_override {
        Some(path) => path,
        None => default_socket_path()?,
    };

    if command == "events" {
        return match args.next().as_deref() {
            Some("--once") => {
                let _ = stream_one_event(&socket_path, std::time::Duration::from_secs(1)).await?;
                Ok(())
            }
            None => stream_events(&socket_path).await,
            Some(argument) => Err(format!("unknown events option: {argument}").into()),
        };
    }

    let response = match command.as_str() {
        "status" => request(&socket_path, IpcRequest::GetStatus).await?,
        "focused" => request(&socket_path, IpcRequest::GetFocusedWindow).await?,
        "menu" => {
            let window_id = args.next().ok_or("menu requires WINDOW_ID")?;
            request(&socket_path, IpcRequest::GetMenu { window_id }).await?
        }
        "activate" => {
            let window_id = args.next().ok_or("activate requires WINDOW_ID ITEM_ID")?;
            let item_id = args.next().ok_or("activate requires WINDOW_ID ITEM_ID")?;
            request(
                &socket_path,
                IpcRequest::ActivateItem { window_id, item_id },
            )
            .await?
        }
        "submenu" => {
            let window_id = args.next().ok_or("submenu requires WINDOW_ID ITEM_ID")?;
            let item_id = args.next().ok_or("submenu requires WINDOW_ID ITEM_ID")?;
            request(&socket_path, IpcRequest::OpenSubmenu { window_id, item_id }).await?
        }
        "close-submenu" => {
            let window_id = args
                .next()
                .ok_or("close-submenu requires WINDOW_ID ITEM_ID")?;
            let item_id = args
                .next()
                .ok_or("close-submenu requires WINDOW_ID ITEM_ID")?;
            request(
                &socket_path,
                IpcRequest::CloseSubmenu { window_id, item_id },
            )
            .await?
        }
        "snapshot" => {
            let focused = request(&socket_path, IpcRequest::GetFocusedWindow).await?;
            match focused {
                IpcResponse::FocusedWindow {
                    window: Some(window),
                } => {
                    let window_id = window
                        .get("window")
                        .and_then(|value| value.get("value"))
                        .and_then(serde_json::Value::as_str)
                        .ok_or("focused-window response did not contain window.value")?
                        .to_owned();
                    let menu = request(
                        &socket_path,
                        IpcRequest::GetMenu {
                            window_id: window_id.clone(),
                        },
                    )
                    .await?;
                    return print_json(&serde_json::json!({
                        "window": window,
                        "window_id": window_id,
                        "menu": menu,
                    }));
                }
                other => {
                    return print_json(&serde_json::json!({
                        "window": other,
                        "menu": null,
                    }));
                }
            }
        }
        _ => return Err(format!("unknown command: {command}; run globalmenuctl help").into()),
    };
    if let IpcResponse::Error { code, message, .. } = &response {
        return Err(format!("Global Menu request failed ({code}): {message}").into());
    }
    print_json(&response)
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::{io::AsyncWriteExt, net::UnixListener};

    #[tokio::test]
    async fn event_client_receives_streamed_events_after_subscription_acknowledgement() {
        let path =
            env::temp_dir().join(format!("globalmenuctl-events-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (read_half, mut write_half) = stream.into_split();
            let mut reader = BufReader::new(read_half);
            let mut request_line = String::new();
            reader.read_line(&mut request_line).await.unwrap();
            let request: IpcEnvelope = serde_json::from_str(request_line.trim()).unwrap();
            assert_eq!(
                request.message,
                IpcMessage::Request(IpcRequest::SubscribeEvents)
            );

            let acknowledgement = IpcEnvelope::response(IpcResponse::EventsSubscribed);
            write_half
                .write_all(serde_json::to_string(&acknowledgement).unwrap().as_bytes())
                .await
                .unwrap();
            write_half.write_all(b"\n").await.unwrap();

            let event = IpcEnvelope::event(globalmenu_core::ipc::IpcEvent::WindowClosed {
                window_id: "window-9".into(),
            });
            write_half
                .write_all(serde_json::to_string(&event).unwrap().as_bytes())
                .await
                .unwrap();
            write_half.write_all(b"\n").await.unwrap();
        });

        stream_events(&path).await.unwrap();
        server.await.unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn one_shot_event_client_receives_one_event_and_returns() {
        let path = env::temp_dir().join(format!(
            "globalmenuctl-events-once-{}.sock",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (read_half, mut write_half) = stream.into_split();
            let mut reader = BufReader::new(read_half);
            let mut request_line = String::new();
            reader.read_line(&mut request_line).await.unwrap();
            let request: IpcEnvelope = serde_json::from_str(request_line.trim()).unwrap();
            assert_eq!(
                request.message,
                IpcMessage::Request(IpcRequest::SubscribeEvents)
            );
            let acknowledgement = IpcEnvelope::response(IpcResponse::EventsSubscribed);
            write_half
                .write_all(serde_json::to_string(&acknowledgement).unwrap().as_bytes())
                .await
                .unwrap();
            write_half.write_all(b"\n").await.unwrap();
            let event = IpcEvent::MenuActivationRequested {
                window_id: "window-10".into(),
                item_id: 17,
                timestamp: 99,
            };
            let envelope = IpcEnvelope::event(event.clone());
            write_half
                .write_all(serde_json::to_string(&envelope).unwrap().as_bytes())
                .await
                .unwrap();
            write_half.write_all(b"\n").await.unwrap();
            event
        });

        let event = stream_one_event(&path, std::time::Duration::from_secs(1))
            .await
            .unwrap();
        assert_eq!(
            event,
            Some(IpcEvent::MenuActivationRequested {
                window_id: "window-10".into(),
                item_id: 17,
                timestamp: 99,
            })
        );
        server.await.unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn one_shot_event_client_returns_none_when_no_event_arrives() {
        let path = env::temp_dir().join(format!(
            "globalmenuctl-events-empty-{}.sock",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (read_half, mut write_half) = stream.into_split();
            let mut reader = BufReader::new(read_half);
            let mut request_line = String::new();
            reader.read_line(&mut request_line).await.unwrap();
            let acknowledgement = IpcEnvelope::response(IpcResponse::EventsSubscribed);
            write_half
                .write_all(serde_json::to_string(&acknowledgement).unwrap().as_bytes())
                .await
                .unwrap();
            write_half.write_all(b"\n").await.unwrap();
            tokio::time::sleep(std::time::Duration::from_millis(100)).await;
        });

        let event = stream_one_event(&path, std::time::Duration::from_millis(20))
            .await
            .unwrap();
        assert_eq!(event, None);
        server.await.unwrap();
        std::fs::remove_file(path).unwrap();
    }

    #[tokio::test]
    async fn client_round_trips_a_versioned_request_and_response() {
        let path = env::temp_dir().join(format!("globalmenuctl-test-{}.sock", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let listener = UnixListener::bind(&path).unwrap();
        let server = tokio::spawn(async move {
            let (stream, _) = listener.accept().await.unwrap();
            let (read_half, mut write_half) = stream.into_split();
            let mut reader = BufReader::new(read_half);
            let mut frame = String::new();
            reader.read_line(&mut frame).await.unwrap();
            let envelope: IpcEnvelope = serde_json::from_str(frame.trim_end()).unwrap();
            assert_eq!(envelope.message, IpcMessage::Request(IpcRequest::GetStatus));
            let response = IpcEnvelope::response(IpcResponse::Status {
                running: true,
                backend: "fixture".into(),
                providers: vec!["gtk_menus".into()],
            });
            write_half
                .write_all(serde_json::to_string(&response).unwrap().as_bytes())
                .await
                .unwrap();
            write_half.write_all(b"\n").await.unwrap();
        });

        let response = request(&path, IpcRequest::GetStatus).await.unwrap();
        assert_eq!(
            response,
            IpcResponse::Status {
                running: true,
                backend: "fixture".into(),
                providers: vec!["gtk_menus".into()],
            }
        );
        server.await.unwrap();
        std::fs::remove_file(path).unwrap();
    }
}
