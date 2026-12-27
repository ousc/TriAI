//! Blocking, single-flight local client. Each independent CLI invocation or
//! concurrent tool call owns a connection. Never retry on Head after a failure.
use serde_json::Value;
use std::io::{self, Read, Write};
use triai_daemon::{
    protocol::{CATALOG, Error, Hello, MAX_FRAME, Request, Response, VERSION},
    transport::{read_frame, write_frame},
};

pub const TOOLS: [&str; 8] = [
    "context",
    "search",
    "references",
    "calls",
    "trace",
    "impact",
    "query",
    "explain",
];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum ClientError {
    Offline,
    Disconnected,
    Timeout,
    Protocol(Error),
    Tool(Error),
}

impl ClientError {
    /// Safe for CLI stderr and MCP tool errors. Never forward paths or payloads.
    pub fn code(self) -> String {
        match self {
            Self::Offline => "UNAVAILABLE".into(),
            Self::Disconnected => "DISCONNECTED".into(),
            Self::Timeout => "TIMEOUT".into(),
            Self::Protocol(e) | Self::Tool(e) => match serde_json::to_value(e) {
                Ok(Value::String(code)) => code,
                _ => "INTERNAL".into(),
            },
        }
    }

    pub fn exit_code(self) -> u8 {
        match self {
            Self::Offline | Self::Disconnected | Self::Timeout => 3,
            Self::Protocol(_) => 4,
            Self::Tool(Error::BadQuery) => 2,
            Self::Tool(_) => 1,
        }
    }
}

// Shared framing intentionally collapses I/O and malformed input to BAD_FRAME.
// Remember failed I/O separately, including EOF partway through a frame.
struct Link<S> {
    stream: S,
    failure: Option<ClientError>,
}
impl<S> Link<S> {
    fn track<T>(&mut self, result: io::Result<T>) -> io::Result<T> {
        if let Err(e) = &result {
            self.failure = Some(match e.kind() {
                io::ErrorKind::TimedOut | io::ErrorKind::WouldBlock => ClientError::Timeout,
                _ => ClientError::Disconnected,
            });
        }
        result
    }

    fn error(&self, error: Error) -> ClientError {
        self.failure.unwrap_or(ClientError::Protocol(error))
    }
}
impl<S: Read> Read for Link<S> {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        self.stream.read(buf)
    }
    fn read_exact(&mut self, buf: &mut [u8]) -> io::Result<()> {
        let result = self.stream.read_exact(buf);
        self.track(result)
    }
}
impl<S: Write> Write for Link<S> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.stream.write(buf)
    }
    fn write_all(&mut self, buf: &[u8]) -> io::Result<()> {
        let result = self.stream.write_all(buf);
        self.track(result)
    }
    fn flush(&mut self) -> io::Result<()> {
        let result = self.stream.flush();
        self.track(result)
    }
}

pub struct Client<S> {
    link: Option<Link<S>>,
    limit: u32,
    sequence: u64,
}

#[cfg(unix)]
impl Client<std::os::unix::net::UnixStream> {
    /// Only for shutting down the sole in-flight call on this connection.
    pub fn interrupt_handle(&self) -> Result<impl FnOnce() + Send + 'static, ClientError> {
        let socket = self
            .link
            .as_ref()
            .ok_or(ClientError::Disconnected)?
            .stream
            .try_clone()
            .map_err(|_| ClientError::Disconnected)?;
        Ok(move || {
            let _ = socket.shutdown(std::net::Shutdown::Both);
        })
    }

    /// The host selects the private endpoint, never an Agent argument.
    pub fn connect(
        path: &std::path::Path,
        timeout: std::time::Duration,
    ) -> Result<Self, ClientError> {
        use std::os::unix::net::UnixStream;
        let stream = UnixStream::connect(path).map_err(|_| ClientError::Offline)?;
        stream
            .set_read_timeout(Some(timeout))
            .and_then(|_| stream.set_write_timeout(Some(timeout)))
            .map_err(|_| ClientError::Offline)?;
        Self::handshake(stream)
    }
}

impl<S: Read + Write> Client<S> {
    /// Accept an already connected, local duplex stream (including a named pipe).
    pub fn handshake(stream: S) -> Result<Self, ClientError> {
        let mut link = Link {
            stream,
            failure: None,
        };
        let hello = Hello {
            protocol: VERSION,
            max_frame: MAX_FRAME,
        };
        write_frame(&mut link, &hello, 256).map_err(|e| link.error(e))?;
        let reply: Hello = read_frame(&mut link, 256).map_err(|e| link.error(e))?;
        if reply.max_frame > hello.max_frame {
            return Err(ClientError::Protocol(Error::BadFrame));
        }
        let limit = reply
            .negotiate(true)
            .map_err(ClientError::Protocol)?
            .max_frame;
        Ok(Self {
            link: Some(link),
            limit,
            sequence: 0,
        })
    }

    pub fn call(&mut self, op: &str, args: Value) -> Result<Value, ClientError> {
        if !TOOLS.contains(&op) || !args.is_object() {
            return Err(ClientError::Tool(Error::BadQuery));
        }
        self.sequence = self
            .sequence
            .checked_add(1)
            .ok_or(ClientError::Disconnected)?;
        let request = Request {
            id: self.sequence.to_string(),
            op: op.into(),
            args,
        };
        // Restore the stream only after receiving a well-formed matching reply.
        let mut link = self.link.take().ok_or(ClientError::Disconnected)?;
        write_frame(&mut link, &request, self.limit).map_err(|e| link.error(e))?;
        let reply: Response = read_frame(&mut link, self.limit).map_err(|e| link.error(e))?;
        if reply.id() != request.id {
            return Err(ClientError::Protocol(Error::BadFrame));
        }
        let outcome = match reply {
            Response::Failure { error, .. } => Err(ClientError::Tool(error)),
            Response::Success { result, .. } => {
                check_result(&request, &result)?;
                Ok(result)
            }
        };
        self.link = Some(link);
        outcome
    }
}

// Verify the envelope and pin before handing results to tool-specific decoders.
fn check_result(request: &Request, result: &Value) -> Result<(), ClientError> {
    let bad = ClientError::Protocol(Error::BadFrame);
    let fields = &CATALOG.operations.get(&request.op).ok_or(bad)?.output;
    let object = result.as_object().ok_or(bad)?;
    if object.len() != fields.len() || !fields.iter().all(|field| object.contains_key(field)) {
        return Err(bad);
    }
    for key in ["workspace", "release"] {
        if result[key].as_str().is_none_or(str::is_empty)
            || request
                .args
                .get(key)
                .is_some_and(|value| value != &result[key])
        {
            return Err(bad);
        }
    }
    if result.get("rule_version").is_some_and(|v| v != "triai/1") {
        return Err(ClientError::Protocol(Error::BadProtocol));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    use std::io::Cursor;

    struct Mock {
        replies: Cursor<Vec<u8>>,
        sent: Vec<u8>,
    }
    impl Read for Mock {
        fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
            self.replies.read(buf)
        }
    }
    impl Write for Mock {
        fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
            self.sent.write(buf)
        }
        fn flush(&mut self) -> io::Result<()> {
            Ok(())
        }
    }
    fn mock(version: u16, replies: &[Value]) -> Mock {
        let mut bytes = Vec::new();
        write_frame(
            &mut bytes,
            &Hello {
                protocol: version,
                max_frame: 512,
            },
            256,
        )
        .unwrap();
        for value in replies {
            write_frame(&mut bytes, value, 512).unwrap();
        }
        Mock {
            replies: Cursor::new(bytes),
            sent: Vec::new(),
        }
    }
    fn context() -> Value {
        json!({"workspace":"w","release":"old","targets":[],"snapshots":[],"changes":[],"rule_version":"triai/1"})
    }
    fn pin() -> Value {
        json!({"workspace":"w","release":"old"})
    }

    #[test]
    fn keeps_old_release_distinct_from_missing_and_disconnect() {
        let stream = mock(
            VERSION,
            &[
                json!({"id":"1","error":"NO_RELEASE"}),
                json!({"id":"2","result":context()}),
            ],
        );
        let mut client = Client::handshake(stream).unwrap();
        assert_eq!(
            client.call("init", json!({})),
            Err(ClientError::Tool(Error::BadQuery))
        );
        let err = client
            .call("context", json!({"release":"missing"}))
            .unwrap_err();
        assert_eq!((err.code(), err.exit_code()), ("NO_RELEASE".to_owned(), 1));
        assert_eq!(client.call("context", pin()).unwrap(), context());
        let mut sent = client.link.as_ref().unwrap().stream.sent.as_slice();
        let _: Hello = read_frame(&mut sent, 256).unwrap();
        let first: Request = read_frame(&mut sent, 512).unwrap();
        let second: Request = read_frame(&mut sent, 512).unwrap();
        assert_eq!(first.args["release"], "missing");
        assert_eq!(second.args, pin());
        assert!(sent.is_empty());
        assert_eq!(
            client.call("context", pin()),
            Err(ClientError::Disconnected)
        );
        assert_eq!(
            client.call("context", pin()),
            Err(ClientError::Disconnected)
        );
    }

    #[test]
    fn invalid_handshake_and_foreign_replies_fail_closed() {
        assert!(matches!(
            Client::handshake(mock(VERSION + 1, &[])),
            Err(ClientError::Protocol(Error::BadProtocol))
        ));
        let mut other = context();
        other["release"] = json!("head");
        for bad in [
            json!({"id":"2","result":context()}),
            json!({"id":"1","result":other}),
            json!({"id":"1","result":pin()}),
        ] {
            let mut client = Client::handshake(mock(VERSION, &[bad])).unwrap();
            assert_eq!(
                client.call("context", pin()),
                Err(ClientError::Protocol(Error::BadFrame))
            );
            assert_eq!(
                client.call("context", pin()),
                Err(ClientError::Disconnected)
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn real_local_socket_uses_daemon_transport_and_never_reads_a_fallback() {
        use std::{
            os::unix::{fs::DirBuilderExt, net::UnixListener},
            time::Duration,
        };
        use triai_daemon::transport::accept;
        let dir = std::env::temp_dir().join(format!("triai-cli-{}", std::process::id()));
        std::fs::DirBuilder::new().mode(0o700).create(&dir).unwrap();
        let path = dir.join("socket");
        let timeout = Duration::from_secs(5);
        let listener = UnixListener::bind(&path).unwrap();
        let server = std::thread::spawn(move || {
            let (socket, _) = listener.accept().unwrap();
            socket.set_read_timeout(Some(timeout)).unwrap();
            let (mut reader, mut writer) =
                accept(socket.try_clone().unwrap(), socket, true, |_| {}).unwrap();
            let req = reader.receive().unwrap();
            assert_eq!(req.op, "context");
            assert_eq!(req.args, pin());
            writer
                .respond(&Response::Success {
                    id: req.id,
                    result: context(),
                })
                .unwrap();
            let req = reader.receive().unwrap();
            assert_eq!(req.args["release"], "missing");
            writer
                .respond(&Response::Failure {
                    id: req.id,
                    error: Error::NoRelease,
                })
                .unwrap();
        });
        let mut client = Client::connect(&path, timeout).unwrap();
        assert_eq!(client.call("context", pin()).unwrap(), context());
        assert_eq!(
            client.call("context", json!({"workspace":"w","release":"missing"})),
            Err(ClientError::Tool(Error::NoRelease))
        );
        server.join().unwrap();
        std::fs::remove_file(&path).unwrap();
        std::fs::remove_dir(&dir).unwrap();
        assert!(matches!(
            Client::connect(&path, timeout),
            Err(ClientError::Offline)
        ));
    }
}
