//! Four-byte big-endian byte length followed by one UTF-8 JSON value.
//! One reader and one writer per authenticated peer. Only the caller supplies
//! the split stream halves. Blocking I/O must stay off the async runtime.
use crate::protocol::{Error, Hello, MAX_FRAME, Request, Response};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    collections::BTreeSet,
    io::{Read, Write},
    sync::{Arc, Mutex},
};

pub fn read_frame<T: DeserializeOwned>(r: &mut impl Read, limit: u32) -> Result<T, Error> {
    let mut header = [0; 4];
    r.read_exact(&mut header).map_err(|_| Error::BadFrame)?;
    let n = u32::from_be_bytes(header);
    if n == 0 || n > limit.min(MAX_FRAME) {
        return Err(Error::BadFrame);
    }
    let mut bytes = vec![0; n as usize];
    r.read_exact(&mut bytes).map_err(|_| Error::BadFrame)?;
    serde_json::from_slice(&bytes).map_err(|_| Error::BadFrame)
}

pub fn write_frame<T: Serialize>(w: &mut impl Write, value: &T, limit: u32) -> Result<(), Error> {
    let bytes = serde_json::to_vec(value).map_err(|_| Error::BadFrame)?;
    if bytes.len() > limit.min(MAX_FRAME) as usize {
        return Err(Error::BadFrame);
    }
    w.write_all(&(bytes.len() as u32).to_be_bytes())
        .and_then(|_| w.write_all(&bytes))
        .and_then(|_| w.flush())
        .map_err(|_| Error::BadFrame)
}

type Disconnect = Box<dyn FnOnce(BTreeSet<String>) + Send>;
struct State {
    active: BTreeSet<String>,
    disconnect: Option<Disconnect>,
}
#[derive(Clone)]
struct Peer {
    state: Arc<Mutex<State>>,
    limit: u32,
}
impl Peer {
    fn close(&self) {
        let mut s = self.state.lock().unwrap();
        if let Some(notify) = s.disconnect.take() {
            let ids = std::mem::take(&mut s.active);
            drop(s);
            notify(ids)
        }
    }
}

pub struct Reader<R> {
    stream: R,
    peer: Peer,
}
pub struct Writer<W> {
    stream: W,
    peer: Peer,
}
impl<R> Drop for Reader<R> {
    fn drop(&mut self) {
        self.peer.close()
    }
}
impl<W> Drop for Writer<W> {
    fn drop(&mut self) {
        self.peer.close()
    }
}

/// The OS peer check precedes all input. The callback is invoked once after
/// a successful handshake, on EOF, malformed input, write failure or teardown.
/// The callback should shut down the peer stream and signal pending tasks.
pub fn accept<R: Read, W: Write>(
    mut r: R,
    mut w: W,
    authenticated: bool,
    on_close: impl FnOnce(BTreeSet<String>) + Send + 'static,
) -> Result<(Reader<R>, Writer<W>), Error> {
    if !authenticated {
        return Err(Error::Unauthorized);
    }
    let hello: Hello = read_frame(&mut r, 256)?;
    let negotiated = hello.negotiate(authenticated)?;
    write_frame(&mut w, &negotiated, negotiated.max_frame)?;
    let peer = Peer {
        state: Arc::new(Mutex::new(State {
            active: BTreeSet::new(),
            disconnect: Some(Box::new(on_close)),
        })),
        limit: negotiated.max_frame,
    };
    Ok((
        Reader {
            stream: r,
            peer: peer.clone(),
        },
        Writer { stream: w, peer },
    ))
}
impl<R: Read> Reader<R> {
    pub fn receive(&mut self) -> Result<Request, Error> {
        if self.peer.state.lock().unwrap().disconnect.is_none() {
            return Err(Error::Cancelled);
        }
        let result = read_frame::<Request>(&mut self.stream, self.peer.limit).and_then(|request| {
            if !request.valid_id() {
                return Err(Error::BadFrame);
            }
            let mut s = self.peer.state.lock().unwrap();
            if s.disconnect.is_none() {
                return Err(Error::Cancelled);
            }
            if !s.active.insert(request.id.clone()) {
                return Err(Error::DuplicateRequest);
            }
            Ok(request)
        });
        if result.is_err() {
            self.peer.close()
        }
        result
    }
}
impl<W: Write> Writer<W> {
    pub fn close(&self) { self.peer.close(); }
    pub fn frame_limit(&self)->u32{self.peer.limit}
    pub fn respond(&mut self, response: &Response) -> Result<(), Error> {
        let id = response.id();
        if !self.peer.state.lock().unwrap().active.contains(id) {
            return Err(Error::Cancelled);
        }
        if let Err(e) = write_frame(&mut self.stream, response, self.peer.limit) {
            self.peer.close();
            return Err(e);
        }
        self.peer.state.lock().unwrap().active.remove(id);
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;
    fn hello() -> Vec<u8> {
        let mut bytes = vec![];
        write_frame(
            &mut bytes,
            &Hello {
                protocol: 1,
                max_frame: 512,
            },
            512,
        )
        .unwrap();
        bytes
    }
    fn add(bytes: &mut Vec<u8>, id: &str) {
        write_frame(
            bytes,
            &Request {
                id: id.into(),
                op: "context".into(),
                args: json!({}),
            },
            512,
        )
        .unwrap();
    }
    #[test]
    fn truncated_duplicate_and_oversized() {
        for (tail, expected) in [
            (vec![0, 0, 0, 8, 1], Error::BadFrame),
            (513_u32.to_be_bytes().to_vec(), Error::BadFrame),
            (vec![0, 0], Error::BadFrame),
            (
                {
                    let mut x = vec![];
                    add(&mut x, "x");
                    x
                },
                Error::DuplicateRequest,
            ),
        ] {
            let mut bytes = hello();
            add(&mut bytes, "x");
            bytes.extend(tail);
            let (tx, rx) = std::sync::mpsc::channel();
            let (mut r, mut w) = accept(bytes.as_slice(), Vec::new(), true, move |ids| {
                tx.send(ids).unwrap()
            })
            .unwrap();
            assert_eq!(r.receive().unwrap().id, "x");
            assert_eq!(r.receive().unwrap_err(), expected);
            assert_eq!(rx.try_recv().unwrap(), BTreeSet::from(["x".into()]));
            assert_eq!(
                w.respond(&Response::Failure {
                    id: "x".into(),
                    error: Error::Busy
                }),
                Err(Error::Cancelled)
            );
            drop((r, w));
            assert!(rx.try_recv().is_err())
        }
    }
    #[test]
    fn split_and_coalesced() {
        struct ByteReader<'a>(&'a [u8]);
        impl Read for ByteReader<'_> {
            fn read(&mut self, b: &mut [u8]) -> std::io::Result<usize> {
                self.0.read(&mut b[..1])
            }
        }
        let mut bytes = hello();
        add(&mut bytes, "x");
        add(&mut bytes, "y");
        let (mut r, _w) = accept(ByteReader(&bytes), Vec::new(), true, |_| {}).unwrap();
        assert_eq!(r.receive().unwrap().id, "x");
        assert_eq!(r.receive().unwrap().id, "y");
    }
    #[cfg(unix)]
    #[test]
    fn local_duplex() {
        use std::os::unix::net::UnixStream;
        let (mut client, server) = UnixStream::pair().unwrap();
        let mut bytes = hello();
        add(&mut bytes, "x");
        add(&mut bytes, "y");
        client.write_all(&bytes).unwrap();
        let (mut r, mut w) = accept(server.try_clone().unwrap(), server, true, |ids| {
            assert!(ids.is_empty())
        })
        .unwrap();
        let _: Hello = read_frame(&mut client, 512).unwrap();
        let x = r.receive().unwrap();
        let y = r.receive().unwrap();
        for request in [y, x] {
            let reply = Response::Success {
                id: request.id.clone(),
                result: json!({}),
            };
            w.respond(&reply).unwrap();
            assert_eq!(
                read_frame::<Response>(&mut client, 512).unwrap().id(),
                request.id
            );
            assert_eq!(w.respond(&reply), Err(Error::Cancelled));
        }
        drop(client);
        assert!(r.receive().is_err())
    }
}
