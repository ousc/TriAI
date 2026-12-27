//! Encode one snapshot before handing its bytes to a verified reader.
use super::MAX_TRANSFER;
use crate::protocol::Error;
use std::io::{self, Write};

const BLOCK: usize = 64 * 1024;

// Never allocate an unbounded JSON request and check its length afterwards.
struct Request<'a> {
    bytes: Vec<u8>,
    check: &'a dyn Fn() -> Result<(), Error>,
    next_check: usize,
    failure: Option<Error>,
}

impl Write for Request<'_> {
    fn write(&mut self, bytes: &[u8]) -> io::Result<usize> {
        if bytes.len() > MAX_TRANSFER as usize - self.bytes.len() {
            self.failure = Some(Error::BadFrame);
            return Err(io::ErrorKind::InvalidData.into());
        }
        if self.bytes.len() + bytes.len() >= self.next_check {
            if let Err(reason) = (self.check)() {
                self.failure = Some(reason);
                return Err(io::ErrorKind::PermissionDenied.into());
            }
            self.next_check = self.bytes.len() + bytes.len() + BLOCK;
        }
        self.bytes.extend_from_slice(bytes);
        Ok(bytes.len())
    }

    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}

// The caller checks authorization before encoding and again before transfer.
pub(super) fn encode(
    input: &super::Input,
    check: &dyn Fn() -> Result<(), Error>,
) -> Result<Vec<u8>, Error> {
    let mut request = Request {
        bytes: Vec::new(),
        check,
        next_check: BLOCK,
        failure: None,
    };
    serde_json::to_writer(&mut request, input)
        .map_err(|_| request.failure.unwrap_or(Error::Internal))?;
    Ok(request.bytes)
}
