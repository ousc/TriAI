//! In-order frames on an authenticated connection. The coordinator assigns a
//! fresh transfer number per request, binds it to the grant and lease, and
//! rejects oversized transport frames before deserialization. A terminal hash
//! verifies transport integrity only. Trusted replay still uses verify_against.
use super::Honey;
use crate::session::{Grant, Lease, SessionError};
use serde::{Deserialize, Serialize};
use sha2::{Digest, Sha256};
use std::{
    io::{self, Write},
    sync::atomic::{AtomicBool, Ordering},
    time::Instant,
};

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Frame {
    pub transfer: u64,
    pub release: String,
    pub index: u64,
    pub body: Body,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub enum Body {
    Data(Vec<u8>),
    End { total: u64, sha256: [u8; 32] },
}

#[derive(Debug, PartialEq, Eq)]
pub enum Error {
    Session(SessionError),
    Cancelled,
    Limit,
    Binding,
    Order,
    Incomplete,
    Integrity,
    Delivery,
    Encoding,
}

pub struct Channel<'a> {
    lease: &'a Lease,
    grant: &'a Grant,
    cancelled: &'a AtomicBool,
    transfer: u64,
    chunk: usize,
    limit: usize,
}

impl<'a> Channel<'a> {
    pub fn new(
        lease: &'a Lease,
        grant: &'a Grant,
        cancelled: &'a AtomicBool,
        transfer: u64,
        chunk: usize,
        limit: usize,
    ) -> Result<Self, Error> {
        if chunk == 0 || chunk > limit || limit > isize::MAX as usize {
            return Err(Error::Limit);
        }
        let stream = Self {
            lease,
            grant,
            cancelled,
            transfer,
            chunk,
            limit,
        };
        stream.check()?;
        Ok(stream)
    }

    fn check(&self) -> Result<&str, Error> {
        if self.cancelled.load(Ordering::Acquire) {
            return Err(Error::Cancelled);
        }
        let rev = self
            .lease
            .read(self.grant, Instant::now())
            .map_err(Error::Session)?;
        if rev.rules != *super::RULES {
            return Err(Error::Binding);
        }
        Ok(&rev.id)
    }

    /// Sender holds at most one pending data frame. A failed sink never gets
    /// an end marker for a partial serialization.
    pub fn send(
        &self,
        honey: &Honey,
        mut emit: impl FnMut(Frame) -> Result<(), Error>,
    ) -> Result<(), Error> {
        if self.check()? != honey.projection().release {
            return Err(Error::Binding);
        }
        let mut writer = Sender {
            channel: self,
            emit: &mut emit,
            bytes: Vec::new(),
            index: 0,
            total: 0,
            digest: Sha256::new(),
            failure: None,
        };
        if honey.write_to(&mut writer).is_err() {
            return Err(writer.failure.unwrap_or(Error::Encoding));
        }
        writer.push()?;
        let body = Body::End {
            total: writer.total as u64,
            sha256: writer.digest.finalize().into(),
        };
        (writer.emit)(Frame {
            transfer: self.transfer,
            release: self.check()?.into(),
            index: writer.index,
            body,
        })
    }

    /// Consume a bounded stream atomically. No temporary files or reusable
    /// partial decoder state survive cancellation or a malformed frame.
    pub fn receive(&self, frames: impl IntoIterator<Item = Frame>) -> Result<Honey, Error> {
        let mut data = Vec::new();
        let mut digest = Sha256::new();
        let mut end = None;
        self.check()?;
        for (i, frame) in frames.into_iter().enumerate() {
            if self.check()? != frame.release || frame.transfer != self.transfer {
                return Err(Error::Binding);
            }
            if end.is_some() || frame.index != i as u64 {
                return Err(Error::Order);
            }
            match frame.body {
                Body::Data(bytes) => {
                    if bytes.is_empty()
                        || bytes.len() > self.chunk
                        || bytes.len() > self.limit - data.len()
                    {
                        return Err(Error::Limit);
                    }
                    if data.capacity() - data.len() < bytes.len() {
                        let target = data
                            .capacity()
                            .saturating_mul(2)
                            .max(data.len() + bytes.len())
                            .min(self.limit);
                        data.try_reserve_exact(target - data.len())
                            .map_err(|_| Error::Limit)?;
                    }
                    digest.update(&bytes);
                    data.extend_from_slice(&bytes);
                }
                Body::End { total, sha256 } => {
                    if total != data.len() as u64 {
                        return Err(Error::Integrity);
                    }
                    end = Some(sha256);
                }
            }
        }
        self.check()?;
        let expected = end.ok_or(Error::Incomplete)?;
        if <[u8; 32]>::from(digest.finalize()) != expected {
            return Err(Error::Integrity);
        }
        let honey = Honey::decode(&data).map_err(|_| Error::Encoding)?;
        drop(data);
        let mut canonical = Sha256::new();
        honey
            .write_to(&mut canonical)
            .map_err(|_| Error::Encoding)?;
        if <[u8; 32]>::from(canonical.finalize()) != expected {
            return Err(Error::Integrity);
        }
        if self.check()? != honey.projection().release {
            return Err(Error::Binding);
        }
        Ok(honey)
    }
}

struct Sender<'a, 'b> {
    channel: &'a Channel<'b>,
    emit: &'a mut dyn FnMut(Frame) -> Result<(), Error>,
    bytes: Vec<u8>,
    index: u64,
    total: usize,
    digest: Sha256,
    failure: Option<Error>,
}

impl Sender<'_, '_> {
    fn push(&mut self) -> Result<(), Error> {
        if self.bytes.is_empty() {
            return Ok(());
        }
        let frame = Frame {
            transfer: self.channel.transfer,
            release: self.channel.check()?.into(),
            index: self.index,
            body: Body::Data(std::mem::take(&mut self.bytes)),
        };
        (self.emit)(frame)?;
        self.index += 1;
        Ok(())
    }

    fn feed(&mut self, mut buf: &[u8]) -> Result<(), Error> {
        if buf.len() > self.channel.limit - self.total {
            return Err(Error::Limit);
        }
        self.total += buf.len();
        while !buf.is_empty() {
            if self.bytes.capacity() == 0 {
                self.bytes
                    .try_reserve_exact(self.channel.chunk)
                    .map_err(|_| Error::Limit)?;
            }
            let count = buf.len().min(self.channel.chunk - self.bytes.len());
            self.bytes.extend_from_slice(&buf[..count]);
            self.digest.update(&buf[..count]);
            buf = &buf[count..];
            if self.bytes.len() == self.channel.chunk {
                self.push()?;
            }
        }
        Ok(())
    }
}

impl Write for Sender<'_, '_> {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        if let Err(e) = self.feed(buf) {
            self.failure = Some(e);
            return Err(io::Error::other("honey transfer interrupted"));
        }
        Ok(buf.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        honey::explain,
        package::{Nat, Package},
        session::{Revision, Sessions, Target},
    };
    use std::time::Duration;

    #[test]
    fn bounded_atomic_delivery() {
        let package = Package::parse(br#"{"schema":"triai/1","release":"r","parent":null,"ids":[0,1,2,3,4],"rows":[],"objects":[],"sources":[],"dictionary":[],"approvals":[]}"#).unwrap();
        let honey = explain(&package, "R65", &[0, 1, 2, 3, 0].map(Nat::from), 2_000_000).unwrap();
        let canonical = honey.encode().unwrap();
        let mut ws = Sessions::default();
        let target = Target {
            generation: 1,
            fingerprint: "build".into(),
        };
        ws.observe(target.clone()).unwrap();
        ws.publish(
            None,
            Revision {
                id: package.release,
                rules: honey.projection().rules_sha256.clone(),
                target,
            },
        )
        .unwrap();
        let grant = ws.connect("reader".into());
        let lease = ws
            .open(&grant, Some("r"), Instant::now() + Duration::from_secs(60))
            .unwrap();
        let stop = AtomicBool::new(false);
        let stream = |chunk, limit| Channel::new(&lease, &grant, &stop, 7, chunk, limit).unwrap();
        let size = canonical.len();
        let foreign = ws.connect("reader".into());
        assert!(matches!(
            Channel::new(&lease, &foreign, &stop, 7, 1, size),
            Err(Error::Session(SessionError::AccessDenied))
        ));
        let mut frames = Vec::new();
        for n in [1, size, 17] {
            frames.clear();
            let channel = stream(n, size);
            channel
                .send(&honey, |f| {
                    frames.push(f);
                    Ok(())
                })
                .unwrap();
            let original = channel.receive(frames.clone()).unwrap();
            assert_eq!(original.encode().unwrap(), canonical);
        }
        let receiver = stream(17, size);
        let rejected = |seq| receiver.receive(seq).unwrap_err();
        let mut modified = frames.clone();
        modified.remove(1);
        assert_eq!(rejected(modified), Error::Order);
        let mut modified = frames.clone();
        modified.insert(1, frames[0].clone());
        assert_eq!(rejected(modified), Error::Order);
        let mut modified = frames.clone();
        modified.swap(0, 1);
        assert_eq!(rejected(modified), Error::Order);
        let mut modified = frames.clone();
        modified[1].release = "another".into();
        assert_eq!(rejected(modified), Error::Binding);
        let mut modified = frames.clone();
        modified[1].transfer = 8;
        assert_eq!(rejected(modified), Error::Binding);
        let mut modified = frames.clone();
        if let Body::Data(data) = &mut modified[1].body {
            data[0] ^= 1;
        }
        assert_eq!(rejected(modified), Error::Integrity);
        let mut modified = frames.clone();
        modified.pop();
        assert_eq!(rejected(modified), Error::Incomplete);
        let mut modified = frames.clone();
        if let Body::End { total, .. } = &mut modified.last_mut().unwrap().body {
            *total += 1;
        }
        assert_eq!(rejected(modified), Error::Integrity);
        let small = stream(17, size - 1);
        assert_eq!(small.receive(frames.clone()).unwrap_err(), Error::Limit);
        assert_eq!(small.send(&honey, |_| Ok(())), Err(Error::Limit));
        let interrupted = frames.iter().cloned().inspect(|f| {
            if f.index == 1 {
                stop.store(true, Ordering::Release);
            }
        });
        assert_eq!(receiver.receive(interrupted).unwrap_err(), Error::Cancelled);
        stop.store(false, Ordering::Release);
        let mut delivered = 0;
        let cancelled = receiver.send(&honey, |_| {
            delivered += 1;
            stop.store(true, Ordering::Release);
            Ok(())
        });
        assert_eq!(cancelled, Err(Error::Cancelled));
        assert_eq!(delivered, 1);
        stop.store(false, Ordering::Release);
        ws.revoke(&grant);
        assert_eq!(rejected(frames), Error::Session(SessionError::AccessDenied));
    }
}
