//! Linux terminal-only management channel. The descriptor locates an endpoint;
//! the actual reader connection, parent and every sender must agree.
use crate::{
    protocol::{Error, Request, Response, VERSION, local::{LocalInput, LocalOutput}},
    repository_sync::{OP, Status, port::{Sender, Task, credentials}},
    transport::{read_frame, write_frame},
};
use serde::{Deserialize, Serialize};
use std::{
    collections::BTreeSet, env, net::Shutdown,
    os::{fd::FromRawFd, unix::net::UnixStream},
    time::Duration,
};

#[cfg(all(feature="native",target_arch="x86_64"))]
pub(crate) mod host;

#[cfg(all(feature="native",feature="repository-sync",target_arch="x86_64"))]
mod installation;
#[cfg(all(feature="native",feature="repository-sync",target_arch="x86_64"))]
pub use installation::{launch_repository,launch_publications};

const FD: &str = "TRIAI_TUI_FD";
const LIMIT: u32 = crate::protocol::MAX_FRAME;
const DENIED: Error = Error::Forbidden;

#[derive(Clone, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
struct Probe {
    protocol: u16,
    workspace: String,
    serial: u64,
}

#[derive(Clone, Debug, Deserialize, Serialize, Eq, PartialEq)]
#[serde(deny_unknown_fields)]
pub struct Binding {
    pub repository: String,
    pub profiles: BTreeSet<String>,
    pub dependencies: BTreeSet<String>,
    pub recipes: BTreeSet<(String, String)>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Frame {
    probe: Probe,
    request: Option<Request>,
}

#[derive(Deserialize, Serialize)]
#[serde(deny_unknown_fields)]
struct Authorized {
    probe: Probe,
    uid: u32,
    binding: Option<Binding>,
    response: Option<Response>,
}

fn uid() -> u32 {
    rustix::process::geteuid().as_raw()
}

pub fn peer_pid(socket: &UnixStream) -> Result<u32, Error> {
    let peer = rustix::net::sockopt::socket_peercred(socket).map_err(|_| DENIED)?;
    let pid = peer.pid.as_raw_pid();
    if pid <= 1 || peer.uid.as_raw() != uid() { return Err(DENIED); }
    Ok(pid as u32)
}

fn parent() -> Result<u32, Error> {
    rustix::process::getppid().map(|p| p.as_raw_nonzero().get() as u32)
        .filter(|p| *p > 1).ok_or(DENIED)
}

fn configure(socket: &UnixStream) -> Result<(), Error> {
    credentials(socket)?;
    let timeout = Some(Duration::from_secs(1));
    socket.set_read_timeout(timeout).and_then(|()| socket.set_write_timeout(timeout))
        .map_err(|_| DENIED)
}

pub struct Client {
    socket: UnixStream,
    host: u32,
    serial: u64,
    binding: Option<Binding>,
}

impl Client {
    pub fn inherited() -> Result<Option<Self>, Error> {
        let Some(raw) = env::var_os(FD) else { return Ok(None) };
        let fd = raw.to_str().and_then(|v| v.parse::<i32>().ok())
            .filter(|n| *n >= 3 && raw.to_str() == Some(n.to_string().as_str())).ok_or(DENIED)?;
        // SAFETY: only a new, successful duplication becomes an owned FD.
        let socket = unsafe {
            let copy = libc::fcntl(fd, libc::F_DUPFD_CLOEXEC, 3);
            if copy < 0 { return Err(DENIED); }
            UnixStream::from_raw_fd(copy)
        };
        let host = peer_pid(&socket)?;
        if parent()? != host { return Err(DENIED); }
        // SAFETY: restore close-on-exec on the original inherited descriptor.
        if unsafe { libc::fcntl(fd, libc::F_SETFD, libc::FD_CLOEXEC) } < 0 { return Err(DENIED); }
        configure(&socket)?;
        Ok(Some(Self { socket, host, serial: 0, binding: None }))
    }

    /// The caller obtains daemon_pid from the authenticated read socket,
    /// before negotiating context. A different daemon can never grant access.
    pub fn check(&mut self, workspace: &str, daemon_pid: u32) -> Result<(), Error> {
        self.exchange(workspace, daemon_pid, None).map(|_| ())
    }

    pub fn binding(&self) -> Option<&Binding> { self.binding.as_ref() }

    pub fn call(&mut self, workspace: &str, daemon_pid: u32, request: &Request) -> Result<Response, Error> {
        if request.op != OP { return Err(DENIED); }
        self.operation(workspace, daemon_pid, request)
    }

    pub fn jobs(&mut self, workspace: &str, daemon_pid: u32, input: LocalInput) -> Result<LocalOutput, Error> {
        let task = Task::check(&input, workspace)?;
        let binding = self.binding.as_ref().ok_or(DENIED)?;
        let mut wire = serde_json::to_value(input).map_err(|_| Error::BadQuery)?;
        let op = wire["op"].as_str().filter(|op| crate::repository_sync::task_op(op))
            .ok_or(DENIED)?.to_owned();
        let mut args = wire["data"].take();
        args["repository"] = serde_json::Value::from(binding.repository.clone());
        let request = Request { id: format!("task-{}", self.serial), op, args };
        let result = match self.operation(workspace, daemon_pid, &request)? {
            Response::Failure { error, .. } => return Err(error),
            Response::Success { result, .. } => result,
        };
        let result = (|| {
            let value = serde_json::json!({"op":request.op, "data":result});
            let output = serde_json::from_value(value).map_err(|_| Error::BadFrame)?;
            task.verify_tui(&output)?;
            if matches!(&output, LocalOutput::JobRetry{job_id} if request.args["job_id"] == *job_id) {
                return Err(Error::BadFrame);
            }
            Ok(output)
        })();
        if result.is_err() { self.close(); }
        result
    }

    fn operation(&mut self, workspace: &str, daemon_pid: u32, request: &Request) -> Result<Response, Error> {
        let binding = self.binding.as_ref().ok_or(DENIED)?;
        if !request.valid_id() || request.args["workspace"] != workspace
            || request.args["repository"] != binding.repository { return Err(DENIED); }
        self.exchange(workspace, daemon_pid, Some(request))?.ok_or(Error::BadFrame)
    }

    fn close(&mut self) {
        self.binding = None;
        let _ = self.socket.shutdown(Shutdown::Both);
    }

    fn exchange(&mut self, workspace: &str, daemon_pid: u32, request: Option<&Request>) -> Result<Option<Response>, Error> {
        let result = self.transfer(workspace, daemon_pid, request);
        if result.is_err() { self.close(); }
        result
    }

    fn transfer(&mut self, workspace: &str, daemon_pid: u32, request: Option<&Request>) -> Result<Option<Response>, Error> {
        if daemon_pid != self.host || parent()? != self.host { return Err(DENIED); }
        self.serial = self.serial.checked_add(1).ok_or(DENIED)?;
        let probe = Probe { protocol: VERSION, workspace: workspace.into(), serial: self.serial };
        let frame = Frame { probe: probe.clone(), request: request.map(|r| Request {
            id: r.id.clone(), op: r.op.clone(), args: r.args.clone(),
        }) };
        write_frame(&mut self.socket, &frame, LIMIT)?;
        let mut input = Sender { socket: &self.socket, pid: self.host };
        let reply: Authorized = read_frame(&mut input, LIMIT)?;
        if reply.uid != uid() || reply.probe != probe || parent()? != self.host { return Err(DENIED); }
        if self.serial > 1 && reply.binding != self.binding { return Err(DENIED); }
        if reply.response.as_ref().map(Response::id) != request.map(|r| r.id.as_str()) {
            return Err(Error::BadFrame);
        }
        if let (Some(r), Some(Response::Success { result, .. })) = (request, &reply.response) {
            if r.op == OP {
                let status: Status = serde_json::from_value(result.clone()).map_err(|_| Error::BadFrame)?;
                let binding = self.binding.as_ref().ok_or(DENIED)?;
                status.check(workspace, &binding.repository)?;
                if status.branches.iter().any(|b| !binding.recipes.contains(&(b.profile.clone(), b.dependencies.clone()))) {
                    return Err(DENIED);
                }
            }
        }
        self.binding = reply.binding;
        Ok(reply.response)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn authenticated_probe_rejects_another_sender_and_request_supplied_roles() {
        let (mut sender, receiver) = UnixStream::pair().unwrap();
        configure(&receiver).unwrap();
        let probe = Probe { protocol: VERSION, workspace: "w".into(), serial: 1 };
        let pid = std::process::id();
        let receive = |pid| read_frame::<Probe>(&mut Sender { socket: &receiver, pid }, LIMIT);
        write_frame(&mut sender, &probe, LIMIT).unwrap();
        assert!(receive(pid).unwrap() == probe);
        write_frame(&mut sender, &probe, LIMIT).unwrap();
        assert!(receive(pid + 1).is_err());
        let mut forged = serde_json::to_value(probe).unwrap();
        forged["role"] = serde_json::json!("manager");
        assert!(serde_json::from_value::<Probe>(forged).is_err());
    }

    #[test]
    fn mismatched_reader_pid_does_not_send_a_probe() {
        let (socket, mut other) = UnixStream::pair().unwrap();
        let mut client = Client { socket, host: std::process::id(), serial: 0, binding: None };
        assert_eq!(client.check("w", 0), Err(DENIED));
        assert_eq!(client.serial, 0);
        use std::io::Read;
        assert_eq!(other.read(&mut [0]).unwrap(), 0);
    }
}
