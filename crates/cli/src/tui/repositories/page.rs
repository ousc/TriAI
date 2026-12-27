//! Keyboard interaction for a single authenticated host binding. The
//! connection owner drops this page on a workspace or grant change.
use super::*;
use std::cell::Cell;
use triai_daemon::repository_sync::{Branch, Failure};

enum Field {
    Seconds,
    Tracking,
    Source { tracking: String, add: bool, commit: bool },
}

enum Mode {
    Browse,
    Input(Field, Vec<u8>),
    Recipe { binding: Binding, add: bool, index: usize },
    Preview(Vec<String>),
}

#[derive(Default, Clone, Copy)]
struct Screen {
    size: (usize, usize),
    page: usize,
    count: usize,
    confirmable: bool,
    shown: bool,
}

pub(in crate::tui) struct RepositoryPage {
    editor: Repositories,
    selected: usize,
    mode: Mode,
    message: &'static str,
    recovering: bool,
    screen: Cell<Screen>,
}

fn failure(reason: Failure) -> &'static str {
    match reason {
        Failure::Offline => "远端离线",
        Failure::Forbidden => "未授权",
        Failure::BuildFailed => "构建失败",
        Failure::Internal => "同步失败",
        Failure::Missing => "来源缺失",
        Failure::Cancelled => "已取消",
    }
}

fn binding(branch: &Branch) -> Binding {
    Binding {
        tracking: branch.tracking.clone(),
        selection: branch.selection.clone(),
        profile: branch.profile.clone(),
        dependencies: branch.dependencies.clone(),
    }
}

impl RepositoryPage {
    pub(in crate::tui) fn new(
        workspace: &str, status: Status, recipes: BTreeSet<(String, String)>,
    ) -> Result<Self, Error> {
        let mut editor = Repositories::new(1, workspace, &status.repository, recipes)?;
        editor.accept_status(status)?;
        Ok(Self {
            editor, selected: 0, mode: Mode::Browse, message: "", recovering: false,
            screen: Cell::default(),
        })
    }

    pub(in crate::tui) fn submitting(&self) -> bool { self.editor.pending.is_some() }

    pub(in crate::tui) fn text_input(&self) -> bool { matches!(self.mode, Mode::Input(..)) }

    fn next_id(&self) -> Result<String, Error> {
        self.editor.last_id.unwrap_or(0).checked_add(1).map(|n| n.to_string()).ok_or(Error::Internal)
    }

    fn reset(&mut self, message: &'static str) {
        self.editor.discard();
        self.mode = Mode::Browse;
        self.message = message;
        self.screen.set(Screen::default());
    }

    fn failed(&mut self, code: Error) {
        self.reset(match code {
            Error::Forbidden | Error::Unauthorized => "操作未授权",
            Error::Busy => "同步已暂停或进行中",
            Error::StaleParent => "配置已变化 · r 刷新",
            Error::BadQuery => "操作或输入无效",
            _ => "请求失败 · r 刷新",
        });
    }

    pub(in crate::tui) fn apply(&mut self, reply: Response) -> Option<Request> {
        let write = self.editor.pending.as_ref()
            .is_some_and(|r| r.args["action"] != "status");
        let selected = self.current().ok().map(|b| b.tracking.clone());
        let conflict = std::mem::take(&mut self.recovering);
        match self.editor.apply(self.editor.epoch, reply) {
            Ok(()) => {
                self.selected = self.editor.status().and_then(|s| s.branches.iter()
                    .position(|b| Some(&b.tracking) == selected.as_ref())).unwrap_or(0);
                self.reset(if conflict { "配置已刷新 · 请重新选择操作" }
                    else if write { "已提交" } else { "已刷新" });
            }
            Err(Error::StaleParent) if write => {
                // A write is never replayed, even if its reply was lost.
                self.reset("配置已变化 · 刷新中");
                match self.next_id().and_then(|id| self.editor.refresh(&id)) {
                    Ok(request) => {
                        self.recovering = true;
                        return Some(request);
                    }
                    Err(code) => self.failed(code),
                }
            }
            Err(code) => self.failed(code),
        }
        None
    }

    fn current(&self) -> Result<&Branch, Error> {
        self.editor.status().and_then(|s| s.branches.get(self.selected)).ok_or(Error::BadQuery)
    }

    fn preview(&mut self, action: Action) -> Result<(), Error> {
        let interrupts = matches!(&action,
            Action::Track(_) | Action::Rebind(_) | Action::Untrack { .. }
            | Action::Configure { enabled:false, .. } | Action::Configure { paused:true, .. });
        let mut lines = self.editor.preview(Edit::Sync(action))?;
        if interrupts && self.editor.status().is_some_and(|s| s.running) {
            lines.push("将中断本次同步".into());
        }
        self.mode = Mode::Preview(lines);
        self.screen.set(Screen::default());
        Ok(())
    }

    fn choices(&mut self, b: Binding, add: bool) -> Result<(), Error> {
        if self.editor.recipes.is_empty() { return Err(Error::Forbidden); }
        let index = self.editor.recipes.iter()
            .position(|(a,d)| *a == b.profile && *d == b.dependencies).unwrap_or(0);
        self.mode = Mode::Recipe { binding: b, add, index };
        self.screen.set(Screen::default());
        Ok(())
    }

    fn enter(&mut self, field: Field, input: Vec<u8>) -> Result<(), Error> {
        let text = String::from_utf8(input).map_err(|_| Error::BadQuery)?;
        if text.is_empty() || text.chars().any(unsafe_char) { return Err(Error::BadQuery); }
        match field {
            Field::Seconds => {
                let s = self.editor.status().ok_or(Error::StaleParent)?;
                let interval_seconds = number(&text).map_err(|_| Error::BadQuery)?;
                self.preview(Action::Configure { enabled:true, paused:s.paused, interval_seconds })
            }
            Field::Tracking => {
                if !identity(&text) || self.editor.status().is_none_or(|s| s.branches.iter().any(|b| b.tracking == text)) {
                    return Err(Error::BadQuery);
                }
                self.mode = Mode::Input(Field::Source { tracking:text, add:true, commit:false }, Vec::new());
                Ok(())
            }
            Field::Source { tracking, add, commit } => {
                let selection = if commit { Selection::Commit(text) } else { Selection::Branch(text) };
                selection.mount(&self.editor.repository)?;
                if add {
                    self.choices(Binding { tracking, selection, profile:String::new(), dependencies:String::new() }, true)
                } else {
                    let mut selected = binding(self.current()?);
                    if selected.tracking != tracking { return Err(Error::StaleParent); }
                    selected.selection = selection;
                    self.preview(Action::Rebind(selected))
                }
            }
        }
    }

    fn edit(&mut self, byte: u8) -> Result<Option<Request>, Error> {
        let mode = std::mem::replace(&mut self.mode, Mode::Browse);
        self.screen.set(Screen::default());
        match mode {
            Mode::Input(mut kind, mut buf) => {
                match byte {
                    b'\r' | b'\n' => { self.enter(kind, buf)?; return Ok(None); }
                    8 | 127 => {
                        while buf.pop().is_some_and(|b| b & 0xc0 == 0x80) {}
                    }
                    b'\t' => {
                        if let Field::Source { commit, .. } = &mut kind {
                            *commit = !*commit;
                            buf.clear();
                        }
                    }
                    21 => buf.clear(),
                    32..=126 | 128..=255 if buf.len() < 1024 => buf.push(byte),
                    _ => return Err(Error::BadQuery),
                }
                self.mode = Mode::Input(kind, buf);
            }
            Mode::Recipe { mut binding, add, mut index } => {
                let n = self.editor.recipes.len();
                match byte {
                    b'j' => index = (index + 1) % n,
                    b'k' => index = (index + n - 1) % n,
                    b'\r' | b'\n' => {
                        let (p, d) = self.editor.recipes.iter().nth(index).ok_or(Error::Forbidden)?;
                        binding.profile.clone_from(p);
                        binding.dependencies.clone_from(d);
                        self.preview(if add { Action::Track(binding) } else { Action::Rebind(binding) })?;
                        return Ok(None);
                    }
                    _ => {}
                }
                self.mode = Mode::Recipe { binding, add, index };
            }
            _ => return Err(Error::BadQuery),
        }
        Ok(None)
    }

    fn action(&mut self, byte: u8) -> Result<Option<Request>, Error> {
        self.editor.idle()?;
        if byte == 24 || (!self.text_input() && byte == b'n') {
            self.reset("已取消");
            return Ok(None);
        }
        if !self.text_input() && matches!(byte, b'[' | b']') {
            let mut frame = self.screen.get();
            if !frame.shown { return Ok(None); }
            frame.page = if byte == b'[' { frame.page.saturating_sub(1) }
                else { (frame.page+1).min(frame.count.saturating_sub(1)) };
            frame.confirmable = false;
            frame.shown = false;
            self.screen.set(frame);
            return Ok(None);
        }
        if matches!(self.mode, Mode::Preview(_)) {
            if byte != b'y' || !self.screen.get().confirmable { return Ok(None); }
            let id = self.next_id()?;
            let request = self.editor.confirm(&id)?;
            self.reset("提交中");
            return Ok(Some(request));
        }
        if !matches!(self.mode, Mode::Browse) { return self.edit(byte); }
        self.reset("");
        if byte == b'r' {
            let id = self.next_id()?;
            return self.editor.refresh(&id).map(Some);
        }
        let s = self.editor.status().ok_or(Error::StaleParent)?;
        let n = s.branches.len();
        match byte {
            b'j' if n > 0 => self.selected = (self.selected + 1) % n,
            b'k' if n > 0 => self.selected = (self.selected + n - 1) % n,
            b's' => self.preview(Action::Sync)?,
            b'c' => self.preview(Action::Cancel)?,
            b'p' | b'o' => self.preview(Action::Configure {
                enabled:s.enabled ^ (byte == b'o'), paused:s.paused ^ (byte == b'p'),
                interval_seconds:s.interval_seconds,
            })?,
            b't' => self.mode = Mode::Input(Field::Seconds, Vec::new()),
            b'a' => self.mode = Mode::Input(Field::Tracking, Vec::new()),
            b'b' | b'f' => {
                let tracking = self.current()?.tracking.clone();
                self.mode = Mode::Input(Field::Source { tracking, add:false, commit:byte==b'f' }, Vec::new());
            }
            b'e' => self.choices(binding(self.current()?), false)?,
            b'd' => self.preview(Action::SetDefault{tracking:self.current()?.tracking.clone()})?,
            b'u' => self.preview(Action::Untrack{tracking:self.current()?.tracking.clone()})?,
            _ => {}
        }
        Ok(None)
    }

    pub(in crate::tui) fn key(&mut self, byte: u8) -> Option<Request> {
        if self.submitting() { return None; }
        self.action(byte).unwrap_or_else(|code| { self.failed(code); None })
    }
}

impl RepositoryPage {
    fn details(&self) -> Vec<String> {
        let mut rows = Vec::new();
        if !self.message.is_empty() { rows.push(self.message.into()); }
        if self.editor.revoked { return rows; }
        match &self.mode {
            Mode::Preview(preview) => rows.extend(preview.iter().cloned()),
            Mode::Input(kind, buf) => {
                rows.push(match kind {
                    Field::Seconds => "开启定时 · 周期秒数 1–31536000".into(),
                    Field::Tracking => "新增跟踪 · 名称".into(),
                    Field::Source { tracking, commit, .. } => {
                        let prompt = if *commit { "完整提交号" } else { "分支名" };
                        format!("{tracking} · {prompt} · Tab 切换")
                    }
                });
                rows.push(format!("> {}_", String::from_utf8_lossy(buf)));
            }
            Mode::Recipe { binding, index, .. } => {
                rows.push(format!("{} · {}", binding.tracking, label(&binding.selection)));
                if let Some((profile, deps)) = self.editor.recipes.iter().nth(*index) {
                    rows.push(format!("{}/{} · 配置 {profile} · 依赖 {deps}", index+1, self.editor.recipes.len()));
                }
            }
            Mode::Browse => {
                let Some(s) = self.editor.status() else { return rows };
                let state = if s.running { "同步中" } else if s.manual_pending { "等待同步" }
                    else if let Some(reason) = s.failure { failure(reason) } else { "空闲" };
                rows.push(format!("仓库 {} · {state} · 修订 {}", s.repository, s.revision));
                rows.push(schedule(s.enabled,s.paused,s.interval_seconds));
                if let Ok(b) = self.current() {
                    let default = if s.default_tracking.as_ref()==Some(&b.tracking) { "默认 · " } else { "" };
                    rows.push(format!("{}/{} · {default}{} · {}", self.selected+1, s.branches.len(),
                        b.tracking, label(&b.selection)));
                    rows.push(format!("配置 {} · 依赖 {}", b.profile, b.dependencies));
                    let remote = if b.missing { "分支已消失" } else { b.remote_commit.as_deref().unwrap_or("未知") };
                    rows.push(format!("远端 {remote}"));
                    rows.push(format!("已发布 {} · {}", b.published_commit.as_deref().unwrap_or("—"),
                        b.release.as_deref().unwrap_or("—")));
                    if let Some(reason) = b.failure { rows.push(failure(reason).into()); }
                } else {
                    rows.push("暂无跟踪".into());
                }
                rows.extend([
                    "j/k 选择 · a 新增跟踪 · b 分支 · f 固定提交".into(),
                    "d 设为默认 · e 配置与依赖 · u 取消跟踪".into(),
                    "s 立即同步 · c 取消同步 · p 暂停/恢复".into(),
                    "t 周期 · o 开关定时 · r 刷新".into(),
                ]);
            }
        }
        rows
    }

    pub(in crate::tui) fn lines(&self, width: usize, height: usize) -> Vec<String> {
        // The terminal event loop can batch a complete paste before drawing.
        // A confirmation key is ignored until the preview has actually been
        // rendered, including the last page after a resize.
        if width < 12 || height < 2 {
            self.screen.set(Screen::default());
            return vec![clip("请放大终端",width)].into_iter().take(height).collect();
        }
        let mut rows = Vec::new();
        for line in self.details() {
            let mut rest = line.as_str();
            while !rest.is_empty() {
                let fragment = clip(rest, width);
                let Some(tail) = rest.strip_prefix(fragment.as_str()).filter(|_| !fragment.is_empty()) else {
                    self.screen.set(Screen::default());
                    return vec![clip("内容无法显示", width)];
                };
                rows.push(fragment);
                rest = tail;
            }
        }
        let capacity = height - 1;
        let count = rows.len().div_ceil(capacity).max(1);
        let old = self.screen.get();
        let page = if self.text_input() { count-1 } else if old.size == (width,height) {
            old.page.min(count-1)
        } else { 0 };
        let confirmable = matches!(self.mode, Mode::Preview(_)) && page+1 == count;
        self.screen.set(Screen { size:(width,height), page, count, confirmable, shown:true });
        let mut visible: Vec<_> = rows.into_iter().skip(page*capacity).take(capacity).collect();
        let footer = match self.mode {
            _ if self.submitting() => "等待响应".into(),
            _ if self.editor.revoked => "Ctrl+R 重连".into(),
            Mode::Input(..) => "Enter 下一步 · Ctrl+X 取消 · Ctrl+U 清空".into(),
            Mode::Preview(_) if confirmable => "y 确认 n 取消".into(),
            _ if count > 1 => format!("[] {}/{} · 翻页", page+1, count),
            Mode::Recipe { .. } => "j/k 选择 · Enter 预览 · n 取消".into(),
            _ if self.editor.status().is_none() => "r 刷新".into(),
            _ => "j/k 选择".into(),
        };
        visible.push(clip(&footer,width));
        visible
    }
}
