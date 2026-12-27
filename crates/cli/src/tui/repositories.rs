//! One editor per authorized (session, workspace, repository). The outer
//! session owns grant lifetime and correlation across page changes.
use super::{clip, unsafe_char};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use triai_daemon::{
    protocol::{Error, Request, Response, local::LocalOutput},
    repository_sync::{Action, Binding, OP, Selection, Status},
};

mod page;
pub(super) use page::RepositoryPage;

pub(super) enum Edit {
    Sync(Action),
    // The sync channel cannot issue picker capabilities or send workspace
    // actions. Keep the staged workspace protocol out of this entry point.
    #[cfg(test)]
    Save { handle: String, binding: Binding },
    #[cfg(test)]
    Remove,
}

struct Draft {
    op: &'static str,
    args: Value,
}

pub(super) struct Repositories {
    epoch: u64,
    workspace: String,
    repository: String,
    recipes: BTreeSet<(String, String)>,
    status: Option<Status>,
    revision: Option<(String, bool)>, // workspace revision and existence
    floor: u64,
    last_id: Option<u64>,
    pending: Option<Request>,
    draft: Option<Draft>,
    revoked: bool,
}

fn identity(s: &str) -> bool {
    (1..=128).contains(&s.len()) && !matches!(s, "." | "..")
        && s.chars().all(|c| c.is_alphanumeric() || matches!(c, '_' | '-' | '.'))
}
fn number(s: &str) -> Result<u64, Error> {
    s.parse::<u64>().ok().filter(|n| n.to_string() == s).ok_or(Error::BadFrame)
}
fn hex(s: &str) -> bool {
    s.bytes().all(|c| c.is_ascii_hexdigit() && !c.is_ascii_uppercase())
}
fn label(selection: &Selection) -> String {
    match selection {
        Selection::Branch(branch) => format!("分支 {branch}"),
        Selection::Commit(commit) => format!("固定提交 {commit}"),
    }
}
fn schedule(enabled: bool, paused: bool, interval: u64) -> String {
    let timer = if enabled { "定时开启" } else { "定时关闭" };
    let state = if paused { "已暂停" } else { "可同步" };
    format!("{timer} · {interval} 秒 · {state}")
}

impl Repositories {
    pub(super) fn new(
        epoch: u64, workspace: &str, repository: &str, recipes: BTreeSet<(String, String)>,
    ) -> Result<Self, Error> {
        if !identity(workspace) || !identity(repository)
            || recipes.iter().any(|(a,b)| !identity(a) || !identity(b)) {
            return Err(Error::BadQuery);
        }
        Ok(Self {
            epoch, workspace: workspace.into(), repository: repository.into(), recipes,
            status: None, revision: None, floor: 0, last_id: None, pending: None,
            draft: None, revoked: false,
        })
    }

    pub(super) fn revoke(&mut self) {
        self.revoked = true;
        self.pending = None;
        self.draft = None;
        self.status = None;
        self.revision = None;
        self.recipes.clear();
    }

    fn idle(&self) -> Result<(), Error> {
        if self.revoked { return Err(Error::Forbidden); }
        if self.pending.is_some() { return Err(Error::Busy); }
        Ok(())
    }

    fn issue(&mut self, id: &str, draft: Draft) -> Result<Request, Error> {
        self.idle()?;
        let next = number(id).map_err(|_| Error::BadQuery)?;
        if self.last_id.is_some_and(|last| next <= last) { return Err(Error::DuplicateRequest); }
        self.last_id = Some(next);
        self.draft = None;
        let request = Request { id: id.into(), op: draft.op.into(), args: draft.args };
        self.pending = Some(Request {
            id: id.into(), op: draft.op.into(), args: request.args.clone(),
        });
        Ok(request)
    }

    pub(super) fn refresh(&mut self, id: &str) -> Result<Request, Error> {
        self.issue(id, Draft { op: OP, args: json!({
            "action":"status", "workspace":self.workspace, "repository":self.repository
        })})
    }

    #[cfg(test)]
    pub(super) fn workspace_get(&mut self, id: &str) -> Result<Request, Error> {
        self.issue(id, Draft { op: "workspace_get", args: json!({"workspace":self.workspace}) })
    }

    fn check_binding(&self, tracking: &str, selection: &Selection, profile: &str, deps: &str) -> Result<(), Error> {
        if !identity(tracking) || !identity(profile) || !identity(deps) { return Err(Error::BadQuery); }
        if !self.recipes.contains(&(profile.to_owned(), deps.to_owned())) { return Err(Error::Forbidden); }
        if matches!(selection, Selection::Branch(s) if s.chars().any(unsafe_char)) {
            return Err(Error::BadQuery);
        }
        selection.mount(&self.repository)?;
        Ok(())
    }

    fn accept_status(&mut self, s: Status) -> Result<(), Error> {
        if s.workspace != self.workspace || s.repository != self.repository {
            return Err(Error::Forbidden);
        }
        let version = number(&s.revision)?;
        if version < self.floor { return Err(Error::StaleParent); }
        if !(1..=31_536_000).contains(&s.interval_seconds) { return Err(Error::BadFrame); }
        for time in [s.last_success.as_ref(), s.next_sync.as_ref()].into_iter().flatten() {
            number(time)?;
        }
        let mut known = BTreeSet::new();
        for b in &s.branches {
            self.check_binding(&b.tracking, &b.selection, &b.profile, &b.dependencies)?;
            number(&b.generation)?;
            if let Some(time) = &b.last_success { number(time)?; }
            if !known.insert(b.tracking.as_str()) || b.published_commit.is_some() != b.release.is_some()
                || b.release.as_ref().is_some_and(|r| r.trim().is_empty() || r.chars().any(unsafe_char))
                || [&b.remote_commit, &b.published_commit].into_iter().flatten()
                    .any(|id| !matches!(id.len(), 40 | 64) || !hex(id)) {
                return Err(Error::BadFrame);
            }
        }
        if s.default_tracking.as_deref().is_some_and(|id| !known.contains(id)) {
            return Err(Error::BadFrame);
        }
        self.floor = version;
        self.status = Some(s);
        Ok(())
    }

    pub(super) fn apply(&mut self, epoch: u64, reply: Response) -> Result<(), Error> {
        if self.revoked { return Err(Error::Forbidden); }
        if epoch != self.epoch { return Err(Error::Cancelled); }
        if self.pending.as_ref().is_none_or(|p| p.id != reply.id()) {
            return Err(Error::BadFrame);
        }
        let request = self.pending.take().ok_or(Error::BadFrame)?;
        let result = if request.op == OP {
            self.status = None;
            match reply {
                Response::Failure { error, .. } => Err(error),
                Response::Success { result, .. } => serde_json::from_value(result)
                    .map_err(|_| Error::BadFrame).and_then(|s| self.accept_status(s)),
            }
        } else {
            self.revision = None;
            self.workspace_reply(request, reply)
        };
        if matches!(result, Err(Error::Forbidden | Error::Unauthorized)) { self.revoke(); }
        if matches!(result, Err(Error::StaleParent)) {
            self.status = None;
            self.revision = None;
        }
        result
    }

    fn workspace_reply(&mut self, request: Request, reply: Response) -> Result<(), Error> {
        match request.local_reply(reply)? {
            LocalOutput::WorkspaceGet { revision, configuration } => {
                number(&revision)?;
                if configuration != "absent" && (configuration.len() != 64 || !hex(&configuration)) {
                    return Err(Error::BadFrame);
                }
                self.revision = Some((revision, configuration != "absent"));
            }
            LocalOutput::WorkspaceSave { revision } => {
                let prior = request.args["revision"].as_str().ok_or(Error::BadFrame)?;
                if Some(number(&revision)?) != number(prior)?.checked_add(1) { return Err(Error::BadFrame); }
                // Re-open against the resulting repository grants and recipes.
                self.revoke();
            }
            LocalOutput::WorkspaceRemove { removed: true } => self.revoke(),
            _ => return Err(Error::BadFrame),
        }
        Ok(())
    }

    fn sync_draft(&self, edit: Action) -> Result<(Value, String), Error> {
        let s = self.status.as_ref().ok_or(Error::StaleParent)?;
        let tracked = |name: &str| s.branches.iter().any(|b| b.tracking == name);
        let (mut args, text) = match edit {
            Action::Status => return Err(Error::BadQuery),
            Action::Configure { enabled, paused, interval_seconds } => {
                if !(1..=31_536_000).contains(&interval_seconds) { return Err(Error::BadQuery); }
                let summary = format!("{} → {}", schedule(s.enabled, s.paused, s.interval_seconds),
                    schedule(enabled, paused, interval_seconds));
                (json!({"action":"configure","enabled":enabled,"paused":paused,"interval_seconds":interval_seconds}), summary)
            }
            Action::Sync => {
                if s.paused || s.running || s.manual_pending { return Err(Error::Busy); }
                (json!({"action":"sync"}), format!("立即同步 · {} 项跟踪", s.branches.len()))
            }
            Action::Cancel => {
                if !s.running && !s.manual_pending { return Err(Error::BadQuery); }
                (json!({"action":"cancel"}), "取消本次同步".into())
            }
            Action::SetDefault { tracking } if tracked(&tracking) => {
                (json!({"action":"set_default","tracking":tracking}), format!("设为默认 · {tracking}"))
            }
            Action::Untrack { tracking } if tracked(&tracking) => {
                (json!({"action":"untrack","tracking":tracking}), format!("取消跟踪 {tracking} · 保留历史快照"))
            }
            Action::Track(b) if !tracked(&b.tracking) => self.binding_draft("track", "跟踪", b)?,
            Action::Rebind(b) if tracked(&b.tracking) => self.binding_draft("rebind", "重新绑定", b)?,
            _ => return Err(Error::BadQuery),
        };
        args["workspace"] = json!(self.workspace);
        args["repository"] = json!(self.repository);
        args["revision"] = json!(s.revision);
        Ok((args, text))
    }

    fn binding_draft(&self, action: &str, title: &str, b: Binding) -> Result<(Value, String), Error> {
        self.check_binding(&b.tracking, &b.selection, &b.profile, &b.dependencies)?;
        let text = format!("{title} {} · {} · 配置 {} · 依赖 {}", b.tracking,
            label(&b.selection), b.profile, b.dependencies);
        let mut args = serde_json::to_value(b).map_err(|_| Error::BadQuery)?;
        args["action"] = json!(action);
        Ok((args, text))
    }

    /// Return complete, untruncated preview lines for the confirmation view.
    /// Rendering must wrap long values, never confirm a clipped identifier.
    pub(super) fn preview(&mut self, edit: Edit) -> Result<Vec<String>, Error> {
        self.idle()?;
        self.discard();
        let (op, args, text) = match edit {
            Edit::Sync(action) => {
                let (args, text) = self.sync_draft(action)?;
                (OP, args, text)
            }
            #[cfg(test)]
            Edit::Save { handle, binding } => {
                let (revision, _) = self.revision.as_ref().ok_or(Error::StaleParent)?;
                if handle.len() != 64 || !hex(&handle) { return Err(Error::BadQuery); }
                let (_, text) = self.binding_draft("track", "保存配置", binding)?;
                ("workspace_save", json!({"workspace":self.workspace,"revision":revision,"configuration":handle}), text)
            }
            #[cfg(test)]
            Edit::Remove => {
                let (revision, true) = self.revision.as_ref().ok_or(Error::StaleParent)? else {
                    return Err(Error::BadQuery);
                };
                ("workspace_remove", json!({"workspace":self.workspace,"revision":revision}),
                    "移除整个工作区配置".into())
            }
        };
        self.draft = Some(Draft { op, args });
        Ok(vec![format!("工作区 {} · 仓库 {}", self.workspace, self.repository), text])
    }

    pub(super) fn discard(&mut self) { self.draft = None; }

    pub(super) fn confirm(&mut self, id: &str) -> Result<Request, Error> {
        self.idle()?;
        let draft = self.draft.take().ok_or(Error::BadQuery)?;
        self.issue(id, draft)
    }

    pub(super) fn status(&self) -> Option<&Status> { self.status.as_ref() }

    #[cfg(test)]
    pub(super) fn lines(&self, width: usize) -> Vec<String> {
        let Some(s) = self.status() else { return Vec::new() };
        let mut rows = vec![clip(&format!("{} · {}", self.repository,
            schedule(s.enabled, s.paused, s.interval_seconds)), width)];
        for b in &s.branches {
            let default = if s.default_tracking.as_ref() == Some(&b.tracking) { "默认 · " } else { "" };
            let remote = if b.missing { "分支已消失" } else { b.remote_commit.as_deref().unwrap_or("未知") };
            rows.push(clip(&format!("{default}{} · {}", b.tracking, label(&b.selection)), width));
            rows.push(clip(&format!("配置 {} · 依赖 {}", b.profile, b.dependencies), width));
            rows.push(clip(&format!("远端 {remote}"), width));
            rows.push(clip(&format!("已发布 {} · {}", b.published_commit.as_deref().unwrap_or("—"),
                b.release.as_deref().unwrap_or("—")), width));
        }
        rows
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn editor(repo: &str) -> Repositories {
        Repositories::new(4, "work", repo, BTreeSet::from([
            ("debug".into(), "local".into()), ("release".into(), "frozen".into()),
        ])).unwrap()
    }

    fn binding(name: &str) -> Binding {
        Binding {
            tracking: name.into(), selection: Selection::Branch(name.into()),
            profile: "debug".into(), dependencies: "local".into(),
        }
    }

    fn status(repository: &str, revision: &str) -> Value {
        let branch = |name: &str| json!({
            "tracking":name,"selection":{"branch":name},"profile":"debug","dependencies":"local",
            "generation":"4","remote_commit":"b".repeat(40),"published_commit":"a".repeat(40),
            "release":"stable","missing":false,"last_success":"5","failure":null
        });
        json!({
            "workspace":"work","repository":repository,"revision":revision,"enabled":true,
            "paused":false,"interval_seconds":60,"running":false,"manual_pending":false,
            "default_tracking":"main","last_success":"5","next_sync":"65","failure":null,
            "branches":[branch("main"),branch("dev")],
        })
    }

    fn reply(id: &str, result: Value) -> Response {
        Response::Success { id: id.into(), result }
    }

    fn loaded(repo: &str) -> Repositories {
        let mut panel = editor(repo);
        let request = panel.refresh("1").unwrap();
        assert_eq!(request.op, OP);
        assert_eq!(request.args, json!({"workspace":"work","repository":repo,"action":"status"}));
        panel.apply(4, reply("1", status(repo,"9"))).unwrap();
        panel
    }

    #[test]
    fn independent_repositories_and_published_pins_survive_remote_changes() {
        let mut app = loaded("app");
        let lib = loaded("lib");
        app.refresh("2").unwrap();
        let mut moved = status("app", "10");
        moved["branches"][0]["remote_commit"] = json!("c".repeat(64));
        moved["branches"][1]["missing"] = json!(true);
        moved["branches"][1]["remote_commit"] = Value::Null;
        app.apply(4, reply("2", moved.clone())).unwrap();
        let lines = app.lines(100).join("\n");
        assert!(lines.contains(&format!("远端 {}", "c".repeat(64))));
        assert_eq!(lines.matches(&format!("已发布 {}", "a".repeat(40))).count(), 2);
        assert!(lines.contains("分支已消失"));
        assert!(!lib.lines(100).join("\n").contains("分支已消失"));
        let mut resumed = editor("app");
        resumed.refresh("1").unwrap();
        resumed.apply(4, reply("1", moved)).unwrap();
        assert_eq!(app.status(), resumed.status());
        app.refresh("3").unwrap();
        assert_eq!(app.apply(4, reply("3",status("app","9"))), Err(Error::StaleParent));
        assert!(app.status().is_none());
    }

    #[test]
    fn drafts_bind_repository_revision_and_exact_recipe() {
        let mut panel = loaded("app");
        let mut pin = binding("main");
        pin.selection = Selection::Commit("c".repeat(64));
        pin.dependencies = "frozen".into();
        assert_eq!(panel.preview(Edit::Sync(Action::Rebind(pin.clone()))), Err(Error::Forbidden));
        pin.profile = "release".into();
        let preview = panel.preview(Edit::Sync(Action::Rebind(pin))).unwrap();
        assert!(preview[1].contains(&"c".repeat(64)));
        let req = panel.confirm("2").unwrap();
        assert_eq!(req.args, json!({
            "workspace":"work","repository":"app","revision":"9","action":"rebind",
            "tracking":"main","selection":{"commit":"c".repeat(64)},"profile":"release","dependencies":"frozen",
        }));
        assert!(matches!(panel.confirm("3"), Err(Error::Busy)));
        assert_eq!(panel.apply(3, reply("2",status("app","11"))), Err(Error::Cancelled));
        assert_eq!(panel.apply(4, reply("1",status("app","11"))), Err(Error::BadFrame));
        assert_eq!(panel.apply(4, Response::Failure{id:req.id,error:Error::StaleParent}), Err(Error::StaleParent));
        assert!(matches!(panel.confirm("3"), Err(Error::BadQuery)));
        assert_eq!(panel.preview(Edit::Sync(Action::Sync)), Err(Error::StaleParent));
        assert!(matches!(panel.refresh("2"), Err(Error::DuplicateRequest)));
        panel.refresh("3").unwrap();
        panel.apply(4, reply("3",status("app","11"))).unwrap();
        panel.preview(Edit::Sync(Action::Untrack{tracking:"dev".into()})).unwrap();
        panel.discard();
        assert!(matches!(panel.confirm("4"), Err(Error::BadQuery)));
        panel.preview(Edit::Sync(Action::Untrack{tracking:"dev".into()})).unwrap();
        let req = panel.confirm("4").unwrap();
        assert_eq!(req.args["revision"], "11");
        assert_eq!(req.args["action"], "untrack");
        assert_eq!(panel.apply(4, reply("4",status("other","12"))), Err(Error::Forbidden));
        assert!(panel.lines(60).is_empty());
        assert!(matches!(panel.refresh("5"), Err(Error::Forbidden)));
    }

    #[test]
    fn requests_follow_the_daemon_action_contract() {
        for action in [
            Action::Track(binding("topic")), Action::SetDefault { tracking: "dev".into() },
            Action::Sync, Action::Configure { enabled:true, paused:true, interval_seconds:90 },
            Action::Configure { enabled:true, paused:false, interval_seconds:30 },
        ] {
            let mut panel = loaded("app");
            panel.preview(Edit::Sync(action)).unwrap();
            let mut args = panel.confirm("2").unwrap().args;
            let fields = args.as_object_mut().unwrap();
            for key in ["workspace","repository","revision"] { fields.remove(key).unwrap(); }
            let _: Action = serde_json::from_value(args).unwrap();
        }
        let mut panel = loaded("app");
        for invalid in [
            Action::Configure {enabled:true, paused:false, interval_seconds:0},
            Action::Track(binding("dev")), Action::Track(binding("bad\x1b[31m")),
            Action::Untrack{tracking:"unknown".into()}, Action::Cancel,
        ] {
            assert_eq!(panel.preview(Edit::Sync(invalid)), Err(Error::BadQuery));
        }
        panel.refresh("2").unwrap();
        let mut paused = status("app","10");
        paused["paused"] = json!(true);
        panel.apply(4, reply("2",paused)).unwrap();
        assert_eq!(panel.preview(Edit::Sync(Action::Sync)), Err(Error::Busy));
        panel.preview(Edit::Sync(Action::Untrack{tracking:"main".into()})).unwrap();
        panel.revoke();
        assert!(matches!(panel.confirm("3"), Err(Error::Forbidden)));
    }

    #[test]
    fn staged_workspace_uses_its_own_version_and_never_displays_the_handle() {
        let mut panel = loaded("app");
        let handle = "f".repeat(64);
        panel.workspace_get("2").unwrap();
        panel.apply(4,reply("2",json!({"revision":"0","configuration":"absent"}))).unwrap();
        assert_eq!(panel.preview(Edit::Remove),Err(Error::BadQuery));
        let preview = panel.preview(Edit::Save{handle:handle.clone(),binding:binding("main")}).unwrap();
        assert!(!preview.join(" ").contains(&handle));
        let save = panel.confirm("3").unwrap();
        assert_eq!(save.op,"workspace_save");
        assert_eq!(save.args,json!({"workspace":"work","revision":"0","configuration":handle}));
        panel.apply(4,reply("3",json!({"revision":"1"}))).unwrap();
        assert!(panel.status().is_none());
        let mut panel = editor("app");
        panel.workspace_get("1").unwrap();
        panel.apply(4,reply("1",json!({"revision":"1","configuration":handle}))).unwrap();
        assert!(panel.preview(Edit::Remove).unwrap()[1].contains("整个工作区"));
        let remove = panel.confirm("2").unwrap();
        assert_eq!(remove.op,"workspace_remove");
        assert_eq!(remove.args,json!({"workspace":"work","revision":"1"}));
        panel.apply(4,reply("2",json!({"removed":true}))).unwrap();
        assert!(matches!(panel.workspace_get("3"),Err(Error::Forbidden)));
    }

    #[test]
    fn conflicting_removal_requires_both_fresh_configuration_and_confirmation() {
        let mut panel = loaded("app");
        panel.workspace_get("2").unwrap();
        panel.apply(4,reply("2",json!({"revision":"5","configuration":"b".repeat(64)}))).unwrap();
        panel.preview(Edit::Remove).unwrap();
        let req = panel.confirm("3").unwrap();
        assert_eq!(req.args["revision"],"5");
        let stale = Response::Failure { id:req.id, error:Error::StaleParent };
        assert_eq!(panel.apply(4, stale), Err(Error::StaleParent));
        assert_eq!(panel.preview(Edit::Remove), Err(Error::StaleParent));
        assert!(panel.status().is_none());
        panel.workspace_get("4").unwrap();
        panel.apply(4,reply("4",json!({"revision":"6","configuration":"c".repeat(64)}))).unwrap();
        assert!(matches!(panel.confirm("5"),Err(Error::BadQuery)));
        panel.preview(Edit::Remove).unwrap();
        assert_eq!(panel.confirm("5").unwrap().args["revision"], "6");
    }
}
