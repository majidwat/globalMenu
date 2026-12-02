//! Length-bounded newline-delimited JSON IPC over a private Unix-domain socket.
#![cfg(unix)]

use globalmenu_core::ipc::{IpcEnvelope, IpcEvent, IpcMessage, IpcRequest, IpcResponse};
use std::future::Future;
use std::io;
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::net::{UnixListener, UnixStream};
use tokio::sync::broadcast;
use tokio::task::JoinSet;

/// Maximum encoded envelope size, excluding the trailing newline.
pub const MAX_FRAME_BYTES: usize = 1024 * 1024;

/// Synchronous request dispatch boundary; implementations should not block on
/// slow provider operations and should return structured acceptance/errors.
pub trait IpcRequestHandler: Send + Sync + 'static {
    /// Dispatch synchronously; the socket server runs this method on Tokio's blocking pool.
    fn handle(&self, request: IpcRequest) -> IpcResponse;

    /// Return a receiver for backend events when this handler supports streaming.
    fn subscribe_events(&self) -> Option<broadcast::Receiver<IpcEvent>> {
        None
    }
}

/// Bound socket. Dropping the server removes only the socket path it created.
pub struct UnixIpcServer {
    listener: UnixListener,
    socket_path: PathBuf,
    socket_dev: u64,
    socket_ino: u64,
}

impl UnixIpcServer {
    /// Bind a socket with owner-only permissions (0600).
    ///
    /// An existing socket is removed to support crash recovery. Existing
    /// regular files and symlinks are never removed.
    pub fn bind(path: impl AsRef<Path>) -> io::Result<Self> {
        let supplied_path = path.as_ref();
        let socket_path = if supplied_path.is_absolute() {
            supplied_path.to_path_buf()
        } else {
            std::env::current_dir()?.join(supplied_path)
        };
        if let Some(parent) = socket_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        match std::fs::symlink_metadata(&socket_path) {
            Ok(metadata) if metadata.file_type().is_socket() => {
                match std::os::unix::net::UnixStream::connect(&socket_path) {
                    Ok(_) => {
                        return Err(io::Error::new(
                            io::ErrorKind::AddrInUse,
                            "IPC socket is already accepting connections",
                        ));
                    }
                    Err(error)
                        if matches!(
                            error.kind(),
                            io::ErrorKind::ConnectionRefused | io::ErrorKind::NotFound
                        ) =>
                    {
                        std::fs::remove_file(&socket_path)?;
                    }
                    Err(error) => return Err(error),
                }
            }
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::AlreadyExists,
                    "refusing to replace a non-socket IPC path",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }

        let listener = UnixListener::bind(&socket_path)?;
        if let Err(error) =
            std::fs::set_permissions(&socket_path, std::fs::Permissions::from_mode(0o600))
        {
            let _ = std::fs::remove_file(&socket_path);
            return Err(error);
        }
        let metadata = std::fs::symlink_metadata(&socket_path)?;
        Ok(Self {
            listener,
            socket_path,
            socket_dev: metadata.dev(),
            socket_ino: metadata.ino(),
        })
    }

    /// Accept connections indefinitely. Each client is isolated in its own task.
    pub async fn run<H>(self, handler: Arc<H>) -> io::Result<()>
    where
        H: IpcRequestHandler,
    {
        self.run_until(handler, std::future::pending()).await
    }

    /// Serve clients until the supplied shutdown future resolves. Active
    /// connections are aborted before the socket path is cleaned up.
    pub async fn run_until<H, F>(self, handler: Arc<H>, shutdown: F) -> io::Result<()>
    where
        H: IpcRequestHandler,
        F: Future<Output = ()> + Send,
    {
        tokio::pin!(shutdown);
        let mut connections = JoinSet::new();
        loop {
            tokio::select! {
                _ = &mut shutdown => break,
                Some(_) = connections.join_next(), if !connections.is_empty() => {}
                accepted = self.listener.accept() => {
                    let (stream, _) = accepted?;
                    let handler = Arc::clone(&handler);
                    connections.spawn(async move {
                        let _ = serve_connection(stream, handler).await;
                    });
                }
            }
        }
        connections.abort_all();
        while connections.join_next().await.is_some() {}
        Ok(())
    }

    pub fn socket_path(&self) -> &Path {
        &self.socket_path
    }
}

impl Drop for UnixIpcServer {
    fn drop(&mut self) {
        if let Ok(metadata) = std::fs::symlink_metadata(&self.socket_path)
            && metadata.file_type().is_socket()
            && metadata.dev() == self.socket_dev
            && metadata.ino() == self.socket_ino
        {
            let _ = std::fs::remove_file(&self.socket_path);
        }
    }
}

/// Serve one client until EOF or a framing/IO error.
pub async fn serve_connection<H>(stream: UnixStream, handler: Arc<H>) -> io::Result<()>
where
    H: IpcRequestHandler,
{
    enum Incoming {
        Frame(io::Result<Option<Vec<u8>>>),
        Event(Result<IpcEvent, broadcast::error::RecvError>),
    }

    let (read_half, mut write_half) = stream.into_split();
    let mut reader = BufReader::new(read_half);
    let mut event_receiver = None;
    let mut subscribed = false;

    loop {
        let incoming = if subscribed {
            tokio::select! {
                frame = read_bounded_frame(&mut reader) => Incoming::Frame(frame),
                event = receive_event(&mut event_receiver) => Incoming::Event(event),
            }
        } else {
            Incoming::Frame(read_bounded_frame(&mut reader).await)
        };

        match incoming {
            Incoming::Frame(Ok(Some(frame))) => {
                let response = match serde_json::from_slice::<IpcEnvelope>(&frame) {
                    Ok(envelope) => match envelope.validate_version() {
                        Ok(()) => match envelope.message {
                            IpcMessage::Request(request) => {
                                let wants_events = matches!(&request, IpcRequest::SubscribeEvents);
                                if wants_events {
                                    event_receiver = handler.subscribe_events();
                                    if event_receiver.is_none() {
                                        IpcResponse::Error {
                                            code: "event_stream_unavailable".into(),
                                            message: "This daemon handler does not publish events"
                                                .into(),
                                            retryable: false,
                                        }
                                    } else {
                                        let handler = Arc::clone(&handler);
                                        tokio::task::spawn_blocking(move || handler.handle(request))
                                            .await
                                            .map_err(io::Error::other)?
                                    }
                                } else {
                                    let handler = Arc::clone(&handler);
                                    tokio::task::spawn_blocking(move || handler.handle(request))
                                        .await
                                        .map_err(io::Error::other)?
                                }
                            }
                            _ => IpcResponse::Error {
                                code: "invalid_message".into(),
                                message: "client messages must contain a request".into(),
                                retryable: false,
                            },
                        },
                        Err(error) => IpcResponse::Error {
                            code: "unsupported_version".into(),
                            message: error.to_string(),
                            retryable: false,
                        },
                    },
                    Err(error) => IpcResponse::Error {
                        code: "invalid_json".into(),
                        message: error.to_string(),
                        retryable: false,
                    },
                };
                subscribed = matches!(&response, IpcResponse::EventsSubscribed);
                write_envelope(&mut write_half, IpcEnvelope::response(response)).await?;
            }
            Incoming::Frame(Ok(None)) => break,
            Incoming::Frame(Err(error)) => return Err(error),
            Incoming::Event(Ok(event)) => {
                write_envelope(&mut write_half, IpcEnvelope::event(event)).await?;
            }
            Incoming::Event(Err(broadcast::error::RecvError::Lagged(skipped))) => {
                return Err(io::Error::other(format!(
                    "IPC event subscriber lagged by {skipped} messages; reconnect and refresh state"
                )));
            }
            Incoming::Event(Err(broadcast::error::RecvError::Closed)) => break,
        }
    }
    Ok(())
}

async fn receive_event(
    receiver: &mut Option<broadcast::Receiver<IpcEvent>>,
) -> Result<IpcEvent, broadcast::error::RecvError> {
    receiver
        .as_mut()
        .expect("event receiver exists while subscription is active")
        .recv()
        .await
}

async fn write_envelope(
    writer: &mut tokio::net::unix::OwnedWriteHalf,
    envelope: IpcEnvelope,
) -> io::Result<()> {
    let mut encoded = serde_json::to_vec(&envelope).map_err(io::Error::other)?;
    if encoded.len() > MAX_FRAME_BYTES {
        if matches!(&envelope.message, IpcMessage::Response(_)) {
            encoded = serde_json::to_vec(&IpcEnvelope::response(IpcResponse::Error {
                code: "response_too_large".into(),
                message: "Response exceeds the configured IPC frame limit".into(),
                retryable: false,
            }))
            .map_err(io::Error::other)?;
        } else {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "IPC event exceeds the configured frame limit",
            ));
        }
    }
    writer.write_all(&encoded).await?;
    writer.write_all(b"\n").await?;
    writer.flush().await
}

async fn read_bounded_frame<R>(reader: &mut R) -> io::Result<Option<Vec<u8>>>
where
    R: AsyncBufRead + Unpin,
{
    let mut frame = Vec::new();
    loop {
        let available = reader.fill_buf().await?;
        if available.is_empty() {
            return if frame.is_empty() {
                Ok(None)
            } else {
                Ok(Some(frame))
            };
        }
        let length = available
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(available.len(), |index| index + 1);
        let newline_bytes = usize::from(available[length - 1] == b'\n');
        if frame.len() + length - newline_bytes > MAX_FRAME_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "IPC frame exceeds the configured size limit",
            ));
        }
        let complete = available[length - 1] == b'\n';
        frame.extend_from_slice(&available[..length]);
        reader.consume(length);
        if complete {
            frame.pop();
            return Ok(Some(frame));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use globalmenu_core::ipc::{
        IPC_SCHEMA_VERSION, IpcEnvelope, IpcEvent, IpcMessage, IpcRequest, IpcResponse,
    };
    use std::sync::atomic::{AtomicUsize, Ordering};
    use tokio::io::{AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};

    struct TestHandler(AtomicUsize);

    impl IpcRequestHandler for TestHandler {
        fn handle(&self, request: IpcRequest) -> IpcResponse {
            self.0.fetch_add(1, Ordering::SeqCst);
            match request {
                IpcRequest::GetStatus => IpcResponse::Status {
                    running: true,
                    backend: "test".into(),
                    providers: vec!["dbusmenu".into()],
                },
                _ => IpcResponse::ActionAccepted,
            }
        }
    }

    #[tokio::test]
    async fn graceful_shutdown_cleans_socket_and_aborts_clients() {
        let path =
            std::env::temp_dir().join(format!("globalmenu-ipc-shutdown-{}", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let server = UnixIpcServer::bind(&path).unwrap();
        let (shutdown_tx, shutdown_rx) = tokio::sync::oneshot::channel();
        let task = tokio::spawn(server.run_until(
            Arc::new(TestHandler(AtomicUsize::new(0))),
            async move {
                let _ = shutdown_rx.await;
            },
        ));
        shutdown_tx.send(()).unwrap();
        task.await.unwrap().unwrap();
        assert!(!path.exists());
    }

    #[tokio::test]
    async fn serves_versioned_request_and_returns_response() {
        let (client, server) = UnixStream::pair().expect("socket pair");
        let handler = Arc::new(TestHandler(AtomicUsize::new(0)));
        let server_task = tokio::spawn({
            let handler = Arc::clone(&handler);
            async move { serve_connection(server, Arc::clone(&handler)).await }
        });
        let (read, mut write) = client.into_split();
        let mut reader = BufReader::new(read);
        let request = IpcEnvelope::request(IpcRequest::GetStatus);
        let mut bytes = serde_json::to_vec(&request).unwrap();
        bytes.push(b'\n');
        write.write_all(&bytes).await.unwrap();
        write.shutdown().await.unwrap();

        let mut response = String::new();
        reader.read_line(&mut response).await.unwrap();
        let decoded: IpcEnvelope = serde_json::from_str(response.trim()).unwrap();
        assert_eq!(
            decoded.message,
            IpcMessage::Response(IpcResponse::Status {
                running: true,
                backend: "test".into(),
                providers: vec!["dbusmenu".into()],
            })
        );
        server_task.await.unwrap().unwrap();
        assert_eq!(handler.0.load(Ordering::SeqCst), 1);
    }

    struct EventHandler {
        sender: broadcast::Sender<IpcEvent>,
    }

    impl IpcRequestHandler for EventHandler {
        fn handle(&self, request: IpcRequest) -> IpcResponse {
            match request {
                IpcRequest::SubscribeEvents => IpcResponse::EventsSubscribed,
                _ => IpcResponse::ActionAccepted,
            }
        }

        fn subscribe_events(&self) -> Option<broadcast::Receiver<IpcEvent>> {
            Some(self.sender.subscribe())
        }
    }

    #[tokio::test]
    async fn streams_events_only_after_explicit_subscription() {
        let (client, server) = UnixStream::pair().expect("socket pair");
        let (sender, _) = broadcast::channel(8);
        let handler = Arc::new(EventHandler {
            sender: sender.clone(),
        });
        let server_task = tokio::spawn(async move { serve_connection(server, handler).await });

        let (read, mut write) = client.into_split();
        let mut reader = BufReader::new(read);
        let request = IpcEnvelope::request(IpcRequest::SubscribeEvents);
        let mut bytes = serde_json::to_vec(&request).unwrap();
        bytes.push(b'\n');
        write.write_all(&bytes).await.unwrap();
        write.flush().await.unwrap();

        let mut response_line = String::new();
        reader.read_line(&mut response_line).await.unwrap();
        let response: IpcEnvelope = serde_json::from_str(response_line.trim()).unwrap();
        assert_eq!(
            response.message,
            IpcMessage::Response(IpcResponse::EventsSubscribed)
        );

        sender
            .send(IpcEvent::ProviderStatus {
                provider: "dbusmenu".into(),
                available: true,
                detail: Some("session bus connected".into()),
            })
            .unwrap();

        let mut event_line = String::new();
        reader.read_line(&mut event_line).await.unwrap();
        let event: IpcEnvelope = serde_json::from_str(event_line.trim()).unwrap();
        assert_eq!(
            event.message,
            IpcMessage::Event(IpcEvent::ProviderStatus {
                provider: "dbusmenu".into(),
                available: true,
                detail: Some("session bus connected".into()),
            })
        );

        drop(write);
        server_task.await.unwrap().unwrap();
    }

    struct OversizedResponseHandler;

    impl IpcRequestHandler for OversizedResponseHandler {
        fn handle(&self, _request: IpcRequest) -> IpcResponse {
            IpcResponse::MenuSnapshot {
                snapshot: serde_json::json!({"payload": "x".repeat(MAX_FRAME_BYTES)}),
            }
        }
    }

    #[tokio::test]
    async fn replaces_oversized_responses_with_a_bounded_error() {
        let (client, server) = UnixStream::pair().expect("socket pair");
        let server_task = tokio::spawn(async move {
            serve_connection(server, Arc::new(OversizedResponseHandler)).await
        });
        let (read, mut write) = client.into_split();
        let mut reader = BufReader::new(read);
        let request = IpcEnvelope::request(IpcRequest::GetStatus);
        let mut bytes = serde_json::to_vec(&request).unwrap();
        bytes.push(b'\n');
        write.write_all(&bytes).await.unwrap();
        write.shutdown().await.unwrap();

        let mut response = String::new();
        reader.read_line(&mut response).await.unwrap();
        let decoded: IpcEnvelope = serde_json::from_str(response.trim()).unwrap();
        assert!(matches!(
            decoded.message,
            IpcMessage::Response(IpcResponse::Error { code, .. })
                if code == "response_too_large"
        ));
        assert!(response.len() < 1024);
        server_task.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn rejects_unsupported_schema_versions() {
        let (client, server) = UnixStream::pair().expect("socket pair");
        let handler = Arc::new(TestHandler(AtomicUsize::new(0)));
        let server_task = tokio::spawn(async move { serve_connection(server, handler).await });
        let (read, mut write) = client.into_split();
        let mut reader = BufReader::new(read);
        let mut request = IpcEnvelope::request(IpcRequest::GetStatus);
        request.schema_version = IPC_SCHEMA_VERSION + 1;
        let mut bytes = serde_json::to_vec(&request).unwrap();
        bytes.push(b'\n');
        write.write_all(&bytes).await.unwrap();
        write.shutdown().await.unwrap();

        let mut response = String::new();
        reader.read_line(&mut response).await.unwrap();
        let decoded: IpcEnvelope = serde_json::from_str(response.trim()).unwrap();
        assert!(matches!(
            decoded.message,
            IpcMessage::Response(IpcResponse::Error { code, .. })
                if code == "unsupported_version"
        ));
        server_task.await.unwrap().unwrap();
    }

    #[tokio::test]
    async fn rejects_oversized_frames_before_json_parsing() {
        let (client, server) = UnixStream::pair().expect("socket pair");
        let handler = Arc::new(TestHandler(AtomicUsize::new(0)));
        let server_task = tokio::spawn(async move { serve_connection(server, handler).await });
        let (read, mut write) = client.into_split();
        let mut reader = BufReader::new(read);
        write
            .write_all(&vec![b'x'; MAX_FRAME_BYTES + 1])
            .await
            .unwrap();
        write.write_all(b"\n").await.unwrap();
        write.shutdown().await.unwrap();
        let mut byte = [0u8; 1];
        assert_eq!(reader.read(&mut byte).await.unwrap(), 0);
        let error = server_task.await.unwrap().unwrap_err();
        assert_eq!(error.kind(), io::ErrorKind::InvalidData);
    }

    #[tokio::test]
    async fn refuses_to_replace_regular_files_and_sets_private_socket_mode() {
        let path = std::env::temp_dir().join(format!(
            "globalmenu-ipc-test-{}-{}",
            std::process::id(),
            std::thread::current().name().unwrap_or("test")
        ));
        let _ = std::fs::remove_file(&path);
        std::fs::write(&path, "keep").unwrap();
        let error = match UnixIpcServer::bind(&path) {
            Ok(_) => panic!("regular file must not be replaced"),
            Err(error) => error,
        };
        assert_eq!(error.kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "keep");
        std::fs::remove_file(&path).unwrap();

        let server = UnixIpcServer::bind(&path).unwrap();
        let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
        assert_eq!(mode, 0o600);
        drop(server);
        assert!(!path.exists());

        let server = UnixIpcServer::bind(&path).unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::write(&path, "replacement").unwrap();
        drop(server);
        assert_eq!(std::fs::read_to_string(&path).unwrap(), "replacement");
        std::fs::remove_file(&path).unwrap();

        let stale_listener = std::os::unix::net::UnixListener::bind(&path).unwrap();
        let error = match UnixIpcServer::bind(&path) {
            Ok(_) => panic!("active socket must not be unlinked"),
            Err(error) => error,
        };
        assert_eq!(error.kind(), io::ErrorKind::AddrInUse);
        drop(stale_listener);
        let recovered = UnixIpcServer::bind(&path).unwrap();
        drop(recovered);
        assert!(!path.exists());
    }
}
