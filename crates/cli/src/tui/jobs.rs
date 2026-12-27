//! Workspace-local cursors. The host supplies an authenticated dispatcher
//! for each operation. A cached row never grants authority to mutate a job.
use serde_json::Value;
use std::collections::BTreeMap;
use triai_daemon::{
    jobs::{Outcome, Phase},
    protocol::{Error, Request, Response, local::{LocalInput, LocalOutput}},
    repository_sync::{Failure, OP, Status},
    tui::Client,
};

const WINDOW: usize = 12;

fn number(s: &str) -> Result<u64, Error> {
    s.parse::<u64>().ok().filter(|n| n.to_string() == s).ok_or(Error::BadFrame)
}

fn identity(id: &str) -> Result<(&str, u64), Error> {
    let (epoch, serial) = id.rsplit_once('-').ok_or(Error::BadFrame)?;
    let (namespace, generation) = epoch.split_once('-').ok_or(Error::BadFrame)?;
    let serial = number(serial)?;
    if serial == 0 || namespace.len() != 65 || !namespace.starts_with('j')
        || !namespace[1..].bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return Err(Error::BadFrame);
    }
    number(generation)?;
    Ok((epoch, serial))
}

fn phase(name: &str) -> Result<Phase, Error> {
    use Phase::*;
    Ok(match name {
        "queued" => Queued,
        "capturing" => Capturing,
        "analyzing" => Analyzing,
        "merging" => Merging,
        "committing" => Committing,
        "indexing" => Indexing,
        "completed" => Completed,
        "failed" => Failed,
        "cancelled" => Cancelled,
        _ => return Err(Error::BadFrame),
    })
}

// Includes the daemon's short paths for unchanged captures and index repair.
// A reset must still be reachable in exactly the missing number of events.
fn reachable(from: Phase, to: Phase, steps: u64) -> bool {
    use Phase::*;
    if steps == 0 { return from == to; }
    if steps > 6 || matches!(from, Completed | Failed | Cancelled) { return false; }
    let next: &[Phase] = match from {
        Queued => &[Capturing, Indexing],
        Capturing => &[Analyzing, Indexing, Completed],
        Analyzing => &[Merging],
        Merging => &[Committing],
        Committing => &[Indexing, Completed],
        Indexing => &[Completed],
        _ => return false,
    };
    (steps == 1 && matches!(to, Failed | Cancelled))
        || next.iter().any(|&p| reachable(p, to, steps - 1))
}

#[derive(Clone, Debug)]
struct Job {
    revision: String,
    sequence: u64,
    phase: Phase,
    reset: bool,
    // Only transitions actually delivered by the server, at most seven.
    observed: Vec<Phase>,
    result: Vec<String>,
}

fn label(phase: Phase) -> &'static str {
    use Phase::*;
    match phase {
        Queued => "排队中",
        Capturing => "采集修订",
        Analyzing => "分析中",
        Merging => "合并中",
        Committing => "提交中",
        Indexing => "更新索引",
        Completed => "已完成",
        Failed => "失败",
        Cancelled => "已取消",
    }
}

impl Job {
    fn follows(&self, prior: &Self) -> bool {
        self.revision == prior.revision && self.sequence >= prior.sequence
            && (self.sequence != prior.sequence || self.result == prior.result)
            && reachable(prior.phase, self.phase, self.sequence - prior.sequence)
    }

    fn line(&self, serial: u64) -> String {
        let label = label(self.phase);
        // The protocol allows opaque revisions, including paths. Only show
        // numeric revision counters; never echo raw event JSON or error text.
        let revision = if number(&self.revision).is_ok() { &self.revision } else { "已隐藏" };
        let reset = if self.reset { " · 已同步最新状态" } else { "" };
        format!("#{serial}  目标修订 {revision} · {label} · 事件 {}{reset}", self.sequence)
    }

    fn details(&self) -> Vec<String> {
        let prefix = if self.observed.len() as u64 == self.sequence { "阶段" } else { "恢复后阶段" };
        let path = self.observed.iter().copied().map(label).collect::<Vec<_>>().join(" → ");
        let mut lines = self.result.clone();
        lines.push(format!("{prefix}  {path}"));
        lines
    }
}

// Outcome::valid bounds the calendar to four-digit UTC years. Avoid locale,
// terminal time zone and the client's own clock on SSH reconnect.
fn utc(seconds: u64) -> String {
    let mut days = seconds / 86_400;
    let mut year = 1970;
    let leap = loop {
        let leap = year % 4 == 0 && (year % 100 != 0 || year % 400 == 0);
        let length = if leap { 366 } else { 365 };
        if days < length { break leap; }
        days -= length;
        year += 1;
    };
    let months = [31, if leap { 29 } else { 28 }, 31, 30, 31, 30, 31, 31, 30, 31, 30, 31];
    let mut month = 0;
    while days >= months[month] {
        days -= months[month];
        month += 1;
    }
    format!("{year:04}-{:02}-{:02} {:02}:{:02}:{:02} UTC",
        month + 1, days + 1, seconds / 3600 % 24, seconds / 60 % 60, seconds % 60)
}

// Legacy events have no outcome. A failed index step can follow a successful
// publication, so show the two facts independently, including after a reset.
fn outcome_lines(raw: &Value, phase: &str) -> Result<Vec<String>, Error> {
    let fields = if raw.get("publication_confirmed_at").is_some() { 4 } else { 3 };
    if raw.as_object().map(|map| map.len()) != Some(fields) || raw.get("release").is_none() {
        return Err(Error::BadFrame);
    }
    let result: Outcome = serde_json::from_value(raw.clone()).map_err(|_| Error::BadFrame)?;
    if !result.valid(phase) { return Err(Error::BadFrame); }
    let mut lines = Vec::new();
    if !result.failures.is_empty() {
        let reasons = result.failures.into_iter().map(reason).collect::<Vec<_>>().join("、");
        lines.push(format!("任务失败 · {reasons}"));
    }
    lines.push(match (result.release_count, result.release) {
        (0, _) => "本次已确认发布 · 0 个版本".to_owned(),
        (1, Some(id)) => format!("本次发布 · {id}"),
        (1, None) => "本次发布 · 标识已隐藏".to_owned(),
        (count, _) => format!("本次发布 · {count} 个版本"),
    });
    if let Some(time) = result.publication_confirmed_at {
        lines.push(format!("发布确认时间 · {}", utc(time)));
    }
    Ok(lines)
}

fn advance(prior: Option<&Job>, reply: LocalOutput) -> Result<Job, Error> {
    let LocalOutput::JobEvents { sequence, events, gap } = reply else { return Err(Error::BadFrame) };
    let last = number(&sequence)?;
    let after = prior.map_or(0, |job| job.sequence);
    if last == 0 || last > 7 || last < after
        || (gap && (events.len() != 1 || last - after < 2))
        || (!gap && events.len() as u64 != last - after)
    {
        return Err(Error::BadFrame);
    }
    let mut current = prior.cloned();
    for (offset, encoded) in events.iter().enumerate() {
        if encoded.len() > 4096 { return Err(Error::BadFrame); }
        let event: Value = serde_json::from_str(encoded).map_err(|_| Error::BadFrame)?;
        let field = |key: &str| event[key].as_str().ok_or(Error::BadFrame);
        let sequence = if gap { last } else { after + offset as u64 + 1 };
        let revision = field("revision")?;
        let outcome = event.get("outcome");
        if event.as_object().map(|map| map.len()) != Some(if outcome.is_some() { 5 } else { 4 })
            || event["reset"].as_bool() != Some(gap)
            || number(field("sequence")?)? != sequence
            || revision.trim().is_empty() || revision.len() > 256 || revision.chars().any(super::unsafe_char)
        {
            return Err(Error::BadFrame);
        }
        let name = field("phase")?;
        let mut job = Job {
            revision: revision.to_owned(), sequence, phase: phase(name)?,
            reset: gap, observed: Vec::new(),
            result: outcome.map(|raw| outcome_lines(raw, name)).transpose()?.unwrap_or_default(),
        };
        let valid = match &current {
            Some(old) => job.follows(old),
            None => reachable(Phase::Queued, job.phase, sequence - 1),
        };
        if !valid { return Err(Error::BadFrame); }
        if !gap && let Some(old) = current { job.observed = old.observed; }
        job.observed.push(job.phase);
        current = Some(job);
    }
    current.ok_or(Error::BadFrame)
}

#[derive(Default)]
struct Snapshot {
    order: Vec<(u64, String)>,
    jobs: BTreeMap<String, Job>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Action { Cancel, Retry }

impl Action {
    fn available(phase: Phase) -> Option<Self> {
        use Phase::*;
        match phase {
            Queued | Capturing | Analyzing | Merging => Some(Self::Cancel),
            Failed | Cancelled => Some(Self::Retry),
            _ => None,
        }
    }
}

// Bind confirmation to a job, never to a row position. Polls can insert a
// newer job or the scheduler may restart while the user is deciding.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Command {
    workspace: String,
    id: String,
    serial: u64,
    action: Action,
}

impl Command {
    pub(super) fn label(&self) -> String {
        let verb = match self.action { Action::Cancel => "取消", Action::Retry => "重试" };
        format!("{verb}任务 #{}", self.serial)
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
struct Row {
    line: String,
    details: Vec<String>,
    command: Option<Command>,
}

fn reason(failure: Failure) -> &'static str {
    match failure {
        Failure::Offline => "网络不可用",
        Failure::Forbidden => "仓库访问被拒绝",
        Failure::BuildFailed => "构建失败",
        Failure::Internal => "服务内部错误",
        Failure::Missing => "引用失联",
        Failure::Cancelled => "同步已取消",
    }
}

// Status describes a separate snapshot of repository state. Neither a job's
// configuration revision nor its serial identifies a branch publication.
fn repository_lines(status: &Status) -> Vec<String> {
    let mut lines = Vec::new();
    if let Some(failure) = status.failure {
        lines.push(format!("仓库同步 · {}", reason(failure)));
    }
    let default = status.branches.iter()
        .find(|b| status.default_tracking.as_ref() == Some(&b.tracking));
    if let Some(branch) = default {
        if let Some(failure) = branch.failure && Some(failure) != status.failure {
            lines.push(format!("默认跟踪 · {}", reason(failure)));
        }
        let release = match branch.release.as_deref() {
            None => "尚未发布",
            Some(id) if (1..=128).contains(&id.len()) && id.bytes().all(|c|
                c.is_ascii_alphanumeric() || matches!(c, b'-' | b'_' | b'.')) => id,
            Some(_) => "标识已隐藏",
        };
        lines.push(format!("默认跟踪发布 · {release}"));
    } else {
        lines.push("未设置默认跟踪".into());
    }
    lines
}

// Only safe display text and opaque action handles leave the worker.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(super) struct Panel {
    rows: Vec<Row>,
    repository: Vec<String>,
    busy: bool,
}

impl Panel {
    pub(super) fn len(&self) -> usize { self.rows.len() }

    pub(super) fn command(&self, selected: usize, key: u8) -> Option<Command> {
        let command = self.rows.get(selected)?.command.as_ref()?;
        match (key, command.action) {
            (b'c', Action::Cancel) | (b't', Action::Retry) => Some(command.clone()),
            _ => None,
        }
    }

    pub(super) fn lines(&self, selected: usize, height: usize) -> Vec<String> {
        if height == 0 { return Vec::new(); }
        if self.busy { return vec!["仓库忙 · 等待刷新".into()]; }
        if self.rows.is_empty() {
            let mut lines = vec!["暂无任务".into()];
            lines.extend(self.repository.iter().take(height - 1).cloned());
            return lines;
        }
        let count = self.len();
        let selected = selected.min(count - 1);
        let selected_details = &self.rows[selected].details;
        let details = height.saturating_sub(2).min(selected_details.len() + self.repository.len());
        let slots = height.saturating_sub(1 + details).clamp(1, count);
        let start = selected.saturating_sub(slots / 2).min(count - slots);
        let mut lines = Vec::with_capacity(slots + details + 1);
        for index in start..start + slots {
            let marker = if index == selected { ">" } else { " " };
            lines.push(format!("{marker} {}", self.rows[index].line));
        }
        lines.extend(selected_details.iter().chain(&self.repository).take(details).cloned());
        if height > 1 {
            let hint = match self.rows[selected].command.as_ref().map(|c| c.action) {
                Some(Action::Cancel) => "c 取消任务   ",
                Some(Action::Retry) => "t 重试任务   ",
                None => "",
            };
            lines.push(format!("{hint}j/k 选择   最近任务 {}/{count}", selected + 1));
        }
        lines
    }
}

#[derive(Default)]
pub(super) struct Monitor {
    workspace: String,
    order: Vec<(u64, String)>,
    jobs: BTreeMap<String, Job>,
    // An interrupted retry might already have created a successor. Never
    // replay it on reconnect, even while the original job remains failed.
    submitted: BTreeMap<String, Action>,
    current: bool,
}

impl Monitor {
    pub(super) fn clear(&mut self) { *self = Self::default(); }

    pub(super) fn poll(&mut self, client: &mut Client, workspace: &str, pid: u32,
        command: Option<Command>) -> Result<Panel, Error> {
        let repository = client.binding().ok_or(Error::Forbidden)?.repository.clone();
        let mut panel = match self.update(workspace, command, |input| client.jobs(workspace, pid, input)) {
            // Stay on the polling page without exposing stale task actions.
            // The next poll only reads, even if a write preceded this refresh.
            Err(Error::Busy) => return Ok(Panel { busy: true, ..Panel::default() }),
            other => other?,
        };
        let request = Request {
            id: "0".into(), op: OP.into(),
            args: serde_json::json!({"action":"status","workspace":workspace,"repository":repository}),
        };
        // The management channel validates each reply, including the binding,
        // recipe grants, status schema and the request/response identity.
        match client.call(workspace, pid, &request) {
            Ok(Response::Success { result, .. }) => {
                let status: Status = serde_json::from_value(result).map_err(|_| Error::BadFrame)?;
                if status.workspace != workspace || status.repository != repository {
                    self.clear();
                    return Err(Error::Forbidden);
                }
                panel.repository = repository_lines(&status);
            }
            Ok(Response::Failure { error: Error::Busy, .. }) => {
                panel.repository.push("仓库状态暂不可用".into());
            }
            Ok(Response::Failure { error, .. }) | Err(error) => {
                if matches!(error, Error::Forbidden | Error::Unauthorized) { self.clear(); }
                return Err(error);
            }
        }
        Ok(panel)
    }

    /// Called by the serial session worker after the authenticated probe.
    /// Only render a new panel after all replies have passed validation.
    pub(super) fn update(
        &mut self, workspace: &str, command: Option<Command>,
        mut call: impl FnMut(LocalInput) -> Result<LocalOutput, Error>,
    ) -> Result<Panel, Error> {
        if let Some(command) = command {
            if command.workspace != workspace {
                self.clear();
                return Err(Error::Forbidden);
            }
            self.command(workspace, &command.id, command.action, &mut call)?;
        }
        let lines = self.refresh(workspace, call)?;
        let rows = lines.into_iter().zip(self.actions()).zip(&self.order)
            .map(|((line, command), (_, id))| Row { line, command, details: self.jobs[id].details() })
            .collect();
        Ok(Panel { rows, repository: Vec::new(), busy: false })
    }

    fn actions(&self) -> impl Iterator<Item = Option<Command>> + '_ {
        self.order.iter().map(|(serial, id)| {
            Action::available(self.jobs[id].phase)
                .filter(|action| self.submitted.get(id) != Some(action))
                .map(|action| Command {
                    workspace: self.workspace.clone(), id: id.clone(), serial: *serial, action,
                })
        })
    }

    pub(super) fn refresh(
        &mut self, workspace: &str,
        mut call: impl FnMut(LocalInput) -> Result<LocalOutput, Error>,
    ) -> Result<Vec<String>, Error> {
        if self.workspace != workspace {
            self.clear();
            self.workspace = workspace.to_owned();
        }
        self.current = false;
        let result = self.read(&mut call);
        match result {
            Ok(Snapshot { order, jobs }) => {
                self.submitted.retain(|id, _| jobs.contains_key(id));
                self.jobs = jobs;
                self.order = order;
                self.current = true;
                Ok(self.order.iter().map(|(serial, id)| self.jobs[id].line(*serial)).collect())
            }
            Err(e) => {
                if matches!(e, Error::Unauthorized | Error::Forbidden) { self.clear(); }
                Err(e)
            }
        }
    }

    fn read(
        &self, call: &mut impl FnMut(LocalInput) -> Result<LocalOutput, Error>,
    ) -> Result<Snapshot, Error> {
        let LocalOutput::Jobs { job_ids } = call(LocalInput::Jobs { workspace: self.workspace.clone() })?
            else { return Err(Error::BadFrame) };
        let mut ids = BTreeMap::new();
        let mut epoch = None;
        for id in &job_ids {
            let (prefix, serial) = identity(id)?;
            if epoch.replace(prefix).is_some_and(|old| old != prefix) || ids.insert(serial, id).is_some() {
                return Err(Error::BadFrame);
            }
        }
        let mut snapshot = Snapshot::default();
        for (serial, id) in ids.into_iter().rev().take(WINDOW) {
            let prior = self.jobs.get(id);
            // The fresh, authorized list still contains this exact handle.
            // A finished job cannot emit a new phase; retry uses a new ID.
            if let Some(done) = prior.filter(|job| matches!(job.phase, Phase::Completed | Phase::Failed | Phase::Cancelled)) {
                snapshot.order.push((serial, id.clone()));
                snapshot.jobs.insert(id.clone(), done.clone());
                continue;
            }
            let mut fetch = |after: u64| call(LocalInput::JobEvents {
                workspace: self.workspace.clone(), job_id: id.clone(), after: after.to_string(),
            });
            let page = fetch(prior.map_or(0, |j| j.sequence))?;
            let recover = prior.is_some() && matches!(&page, LocalOutput::JobEvents { gap: true, .. });
            let mut job = advance(prior, page)?;
            if recover {
                let fresh = advance(None, fetch(0)?)?;
                if !fresh.follows(&job) { return Err(Error::BadFrame); }
                job = Job { reset: true, ..fresh };
            }
            snapshot.order.push((serial, id.clone()));
            snapshot.jobs.insert(id.clone(), job);
        }
        Ok(snapshot)
    }

    pub(super) fn command(
        &mut self, workspace: &str, id: &str, action: Action,
        call: impl FnOnce(LocalInput) -> Result<LocalOutput, Error>,
    ) -> Result<(), Error> {
        use Phase::*;
        if self.workspace != workspace || !self.current { return Err(Error::Forbidden); }
        let job = self.jobs.get(id).ok_or(Error::BadQuery)?;
        let workspace = workspace.to_owned();
        let job_id = id.to_owned();
        let request = match (action, job.phase) {
            (Action::Cancel, Queued | Capturing | Analyzing | Merging) =>
                LocalInput::JobCancel { workspace, job_id },
            (Action::Retry, Failed | Cancelled) =>
                LocalInput::JobRetry { workspace, job_id },
            _ => return Err(Error::BadQuery),
        };
        if self.submitted.get(id) == Some(&action) {
            return Err(Error::DuplicateRequest);
        }
        self.submitted.insert(id.to_owned(), action);
        self.current = false;
        match (action, call(request)) {
            (_, Err(Error::Busy)) => {
                // The host explicitly declined this command. Only a fresh
                // snapshot and another confirmation can submit it again.
                self.submitted.remove(id);
                Err(Error::Busy)
            }
            (_, Err(e)) => {
                if matches!(e, Error::Unauthorized | Error::Forbidden) { self.clear(); }
                Err(e)
            }
            (Action::Cancel, Ok(LocalOutput::JobCancel { cancelled: true })) => Ok(()),
            (Action::Cancel, Ok(LocalOutput::JobCancel { cancelled: false })) => Err(Error::BadQuery),
            (Action::Retry, Ok(LocalOutput::JobRetry { job_id })) => {
                let (epoch, serial) = identity(id)?;
                let (next_epoch, next) = identity(&job_id)?;
                if epoch != next_epoch || next <= serial || self.jobs.contains_key(&job_id) {
                    return Err(Error::BadFrame);
                }
                Ok(())
            }
            _ => Err(Error::BadFrame),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use triai_daemon::{jobs::Jobs, protocol::{Scope, Permission}};

    fn dispatch(jobs: &mut Jobs, input: LocalInput) -> Result<LocalOutput, Error> {
        jobs.handle(&Scope {
            workspace: "w", permissions: &[Permission::Read, Permission::Manage].into(),
        }, input)
    }

    #[test]
    fn resume_per_handle_and_verify_reset_against_a_new_read() {
        let mut jobs = Jobs::new("w".into(), 7, 2).unwrap();
        let a = jobs.create("11".into()).unwrap();
        let b = jobs.create("12".into()).unwrap();
        jobs.advance(&b, Phase::Capturing).unwrap();
        let mut monitor = Monitor::default();
        let rows = monitor.refresh("w", |req| dispatch(&mut jobs, req)).unwrap();
        assert!(rows[0].starts_with("#2  目标修订 12 · 采集修订"));
        assert_eq!(monitor.refresh("w", |_| Err(Error::Timeout)), Err(Error::Timeout));
        assert_eq!(monitor.command("w", &a, Action::Cancel, |_| panic!()), Err(Error::Forbidden));
        for p in [Phase::Capturing, Phase::Analyzing, Phase::Merging] {
            jobs.advance(&a, p).unwrap();
        }
        let mut cursors = Vec::new();
        let restored = monitor.refresh("w", |req| {
            if let LocalInput::JobEvents { job_id, after, .. } = &req {
                cursors.push((job_id.clone(), after.clone()));
            }
            dispatch(&mut jobs, req)
        }).unwrap();
        assert_eq!(cursors, [(b, "2".into()), (a.clone(), "1".into()), (a.clone(), "0".into())]);
        assert!(restored[1].contains("合并中 · 事件 4 · 已同步最新状态"));
        drop(monitor);
        assert_eq!(jobs.state(&a).unwrap().1, Phase::Merging);
    }

    #[test]
    fn terminal_state_requires_a_new_handle_and_lost_retry_is_not_replayed() {
        let mut jobs = Jobs::new("w".into(), 8, 8).unwrap();
        let id = jobs.create("16".into()).unwrap();
        let mut monitor = Monitor::default();
        monitor.refresh("w", |req| dispatch(&mut jobs, req)).unwrap();
        assert_eq!(monitor.command("other", &id, Action::Cancel, |_| panic!()), Err(Error::Forbidden));
        monitor.command("w", &id, Action::Cancel, |req| dispatch(&mut jobs, req)).unwrap();
        let rows = monitor.refresh("w", |req| dispatch(&mut jobs, req)).unwrap();
        assert!(rows[0].contains("已取消"));
        assert_eq!(monitor.command("w", &id, Action::Cancel, |_| panic!()), Err(Error::BadQuery));
        monitor.command("w", &id, Action::Retry, |req| dispatch(&mut jobs, req)).unwrap();
        monitor.refresh("w", |req| dispatch(&mut jobs, req)).unwrap();
        let next = monitor.jobs.keys().find(|key| *key != &id).unwrap().clone();
        jobs.advance(&next, Phase::Failed).unwrap();
        monitor.refresh("w", |req| dispatch(&mut jobs, req)).unwrap();
        let lost = monitor.command("w", &next, Action::Retry, |req| {
            dispatch(&mut jobs, req)?;
            Err(Error::Timeout)
        });
        assert_eq!(lost, Err(Error::Timeout));
        assert_eq!(monitor.refresh("w", |req| dispatch(&mut jobs, req)).unwrap().len(), 3);
        assert_eq!(monitor.command("w", &next, Action::Retry, |_| panic!()), Err(Error::DuplicateRequest));
    }

    #[test]
    fn revocation_during_read_or_write_clears_the_entire_snapshot() {
        let mut jobs = Jobs::new("w".into(), 1, 4).unwrap();
        let id = jobs.create("/private/token".into()).unwrap();
        let mut monitor = Monitor::default();
        let rows = monitor.refresh("w", |r| dispatch(&mut jobs, r)).unwrap();
        assert!(!rows[0].contains("token"));
        let denied = monitor.command("w", &id, Action::Cancel, |req| {
            jobs.handle(&Scope { workspace: "w", permissions: &[Permission::Read].into() }, req)
        });
        assert_eq!(denied, Err(Error::Forbidden));
        assert!(monitor.jobs.is_empty() && monitor.submitted.is_empty());
        monitor.refresh("w", |req| dispatch(&mut jobs, req)).unwrap();
        let denied = monitor.refresh("w", |req| match req {
            LocalInput::Jobs { .. } => dispatch(&mut jobs, req),
            _ => Err(Error::Unauthorized),
        });
        assert_eq!(denied, Err(Error::Unauthorized));
        assert!(monitor.jobs.is_empty());
        assert_eq!(monitor.command("w", &id, Action::Cancel, |_| panic!()), Err(Error::Forbidden));
    }

    #[test]
    fn malformed_or_stale_checkpoints_are_never_committed() {
        let mut jobs = Jobs::new("w".into(), 1, 1).unwrap();
        let id = jobs.create("17".into()).unwrap();
        let mut monitor = Monitor::default();
        monitor.refresh("w", |r| dispatch(&mut jobs, r)).unwrap();
        jobs.advance(&id, Phase::Capturing).unwrap();
        jobs.advance(&id, Phase::Analyzing).unwrap();
        let stale = monitor.refresh("w", |req| {
            if matches!(&req, LocalInput::JobEvents { after, .. } if after == "0") {
                return Ok(LocalOutput::JobEvents {
                    sequence: "2".into(), gap: true,
                    events: vec![r#"{"sequence":"2","phase":"capturing","revision":"17","reset":true}"#.into()],
                });
            }
            dispatch(&mut jobs, req)
        });
        assert_eq!(stale, Err(Error::BadFrame));
        assert_eq!(monitor.jobs[&id].sequence, 1);
        jobs.advance(&id, Phase::Cancelled).unwrap();
        monitor.refresh("w", |req| dispatch(&mut jobs, req)).unwrap();
        let forged = LocalOutput::JobEvents {
            sequence: "5".into(), gap: false,
            events: vec![r#"{"sequence":"5","phase":"committing","revision":"17","reset":false}"#.into()],
        };
        assert!(matches!(advance(monitor.jobs.get(&id), forged), Err(Error::BadFrame)));
    }

    #[test]
    fn restart_with_new_epoch_never_reuses_the_old_cursor_and_rendering_is_bounded() {
        let mut first = Jobs::new("w".into(), 1, 1).unwrap();
        let id = first.create("123".into()).unwrap();
        first.advance(&id, Phase::Failed).unwrap();
        let mut monitor = Monitor::default();
        monitor.refresh("w", |r| dispatch(&mut first, r)).unwrap();
        let mut second = Jobs::new("w".into(), 2, 1).unwrap();
        for i in 1..=15 { second.create(i.to_string()).unwrap(); }
        let rows = monitor.refresh("w", |r| {
            if let LocalInput::JobEvents { after, .. } = &r { assert_eq!(after, "0"); }
            dispatch(&mut second, r)
        }).unwrap();
        assert_eq!(rows.len(), WINDOW);
        assert!(rows[0].starts_with("#15 "));
        assert_eq!(monitor.command("w", &id, Action::Retry, |_| panic!()), Err(Error::BadQuery));
    }
}
