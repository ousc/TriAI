//! SSH workspace selector. The daemon authorizes reads. Management status
//! comes exclusively from the TUI host's independent session.
mod jobs;
mod repositories;
mod session;
mod terminal;

use self::{session::{Delivery, Session, State, Ticket, Work}, terminal::Terminal};
use std::{cell::Cell, sync::mpsc};
use triai_daemon::protocol::Error;
use std::{ffi::OsString, io, process::ExitCode};

const HELP: &str = "triai tui [--workspace ID ...]\n使用 TRIAI_STORE 指定本机服务目录。未选择时使用 TRIAI_WORKSPACE 或由服务解析。\n↑ ↓ 或 j k 选择工作区，Enter 连接，r 重连，? 帮助，q 退出。";

fn choices(mut args: impl Iterator<Item=OsString>) -> Option<Vec<Option<String>>> {
    let mut options = Vec::new();
    while let Some(flag) = args.next() {
        if flag != "--workspace" || options.len() == 64 {
            return None;
        }
        let id = Some(args.next()?.into_string().ok()?);
        if options.contains(&id) {
            return None;
        }
        options.push(id);
    }
    if options.is_empty() {
        options.push(std::env::var_os("TRIAI_WORKSPACE").map(OsString::into_string).transpose().ok()?);
    }
    for id in options.iter().flatten() {
        if id.is_empty() || id.trim() != id || id.len() > 256 || id.chars().any(unsafe_char) {
            return None;
        }
    }
    Some(options)
}

fn unsafe_char(c: char) -> bool {
    c.is_control() || matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}' | '\u{2028}'..='\u{202e}'
        | '\u{2060}'..='\u{206f}' | '\u{feff}')
}

// Drop control bytes and the payload of terminal commands. Render only
// Unicode text, never splice a service-supplied escape into a screen frame.
fn clip(line: &str, width: usize) -> String {
    let mut text = String::new();
    let mut chars = line.chars();
    let mut used = 0;
    while let Some(c) = chars.next() {
        if c == '\x1b' || matches!(c, '\u{90}' | '\u{98}' | '\u{9b}' | '\u{9d}'..='\u{9f}') {
            let code = if c == '\x1b' { chars.next() } else { char::from_u32(c as u32 - 64) };
            match code {
                Some('[') => { chars.find(|x| ('@'..='~').contains(x)); }
                Some(']' | 'P' | 'X' | '^' | '_') => {
                    let mut escaped = false;
                    for ch in chars.by_ref() {
                        if matches!(ch, '\x07' | '\u{9c}') || (escaped && ch == '\\') { break; }
                        escaped = ch == '\x1b';
                    }
                }
                _ => {}
            }
            continue;
        }
        if unsafe_char(c) { continue; }
        let cells = match c as u32 {
            0x300..=0x36f | 0xfe00..=0xfe0f => 0,
            0x1100..=0x115f | 0x2329..=0x232a | 0x2e80..=0xa4cf | 0xac00..=0xd7a3
            | 0xf900..=0xfaff | 0xfe10..=0xfe19 | 0xfe30..=0xfe6f | 0xff01..=0xff60
            | 0xffe0..=0xffe6 | 0x1f000..=0x1faff | 0x20000..=0x3fffd => 2,
            _ => 1,
        };
        if used + cells > width || text.len() > width * 8 { break; }
        used += cells;
        text.push(c);
    }
    text
}

#[derive(Default)]
enum Page {
    #[default]
    Home,
    Opening,
    Repository(Box<repositories::RepositoryPage>),
    Tasks(jobs::Panel),
    Message(String),
}

#[derive(Default)]
struct Menu {
    page: Page,
    pending: Option<Work>,
    reply: Option<mpsc::Receiver<Result<Delivery, Error>>>,
    selected: usize,
    confirm: Option<jobs::Command>,
    displayed: Cell<bool>,
}

impl Menu {
    fn queued(&self) -> bool { self.pending.is_some() }

    fn ticket(&mut self) -> Option<Ticket> {
        let work = self.pending.take().or_else(|| {
            (matches!(self.page, Page::Tasks(_)) && self.confirm.is_none()).then_some(Work::Tasks(None))
        })?;
        let (send, rx) = mpsc::sync_channel(1);
        self.reply = Some(rx);
        Some((work, send))
    }

    fn accept(&mut self, state: &State) -> bool {
        let Some(workspace) = state.managed_workspace() else {
            let visible = !matches!(self.page, Page::Home);
            *self = Self::default();
            return visible;
        };
        if matches!(state, State::Monitoring { .. }) && matches!(self.page, Page::Repository(_)) {
            *self = Self::default();
            return true;
        }
        let Some(rx) = self.reply.take() else { return false };
        let result = rx.try_recv().unwrap_or(Err(Error::Cancelled)).and_then(|response| {
            match response {
                Delivery::Unbound => self.page = Page::Message("管理会话未绑定仓库".into()),
                Delivery::Open(status, recipes) => {
                    let editor = repositories::RepositoryPage::new(workspace, status, recipes)?;
                    self.page = Page::Repository(Box::new(editor));
                }
                Delivery::Repository(reply) => {
                    let Page::Repository(editor) = &mut self.page else { return Err(Error::Cancelled) };
                    self.pending = editor.apply(reply).map(Work::Repository);
                }
                Delivery::Tasks(panel) => {
                    self.selected = self.selected.min(panel.len().saturating_sub(1));
                    if let Some(command) = &self.confirm {
                        if ![b'c', b't'].iter().any(|&key| panel.command(self.selected, key).as_ref() == Some(command)) {
                            self.confirm = None;
                        }
                    }
                    self.page = Page::Tasks(panel);
                }
            }
            Ok(())
        });
        if let Err(error) = result {
            *self = Self { page: Page::Message(triai_cli::client::ClientError::Tool(error).code()),
                ..Self::default() };
        }
        true
    }

    fn lines(&self, release: Option<&str>, width: usize, height: usize) -> Vec<String> {
        let title = match self.page {
            Page::Repository(_) => "仓库",
            Page::Tasks(_) => "任务",
            _ => "管理",
        };
        let mut rows = vec![match release {
            Some(id) => format!("{title} · 当前发布 {id}"),
            None => format!("{title} · 尚未发布 · NO_RELEASE"),
        }];
        let room = height.saturating_sub(2);
        match &self.page {
            Page::Home => return Vec::new(),
            Page::Opening => rows.push("正在读取…".into()),
            Page::Message(message) => rows.push(message.clone()),
            Page::Repository(editor) => rows.extend(editor.lines(width, room)),
            Page::Tasks(panel) => {
                if let Some(command) = &self.confirm {
                    let line = format!("{}？ y 确认  n 取消", command.label());
                    let visible = room > 0 && clip(&line, width) == line;
                    self.displayed.set(visible);
                    rows.push(if visible { line } else { "请放大终端或按 n 取消".into() });
                } else {
                    rows.extend(panel.lines(self.selected, room));
                }
            }
        }
        rows.truncate(height.saturating_sub(1));
        rows.push(match self.page {
            _ if release.is_none() => "0 工作区  m 任务  Ctrl+R 重连  q 退出",
            Page::Repository(_) => "Ctrl+G 工作区  Ctrl+R 重连",
            Page::Tasks(_) => "0 工作区  b 仓库  Ctrl+R 重连  q 退出",
            _ => "0 工作区  b 仓库  m 任务  Ctrl+R 重连  q 退出",
        }.into());
        rows.into_iter().take(height).map(|s| clip(&s, width)).collect()
    }

    fn typing(&self) -> bool {
        matches!(&self.page, Page::Repository(editor) if editor.text_input())
    }

    fn key(&mut self, action: u8) -> bool {
        if action == 18 { return false; }
        if action == 7 {
            *self = Self::default();
            return true;
        }
        if !self.typing() {
            if matches!(action, b'q' | b'Q') { return false; }
            if action == b'0' && !matches!(self.page, Page::Home) {
                *self = Self::default();
                return true;
            }
            if action == b'm' && !matches!(self.page, Page::Tasks(_)) {
                *self = Self { page: Page::Opening, pending: Some(Work::Tasks(None)), ..Self::default() };
                return true;
            }
            if action == b'b' && !matches!(self.page, Page::Repository(_)) {
                *self = Self { page: Page::Opening, pending: Some(Work::Open), ..Self::default() };
                return true;
            }
        }
        match &mut self.page {
            Page::Home => return false,
            Page::Repository(editor) if !editor.submitting() => {
                self.pending = editor.key(action).map(Work::Repository);
            }
            Page::Tasks(panel) if self.pending.is_none() => {
                if self.confirm.is_some() {
                    match action {
                        b'y' if self.displayed.get() => {
                            self.pending = Some(Work::Tasks(self.confirm.take()));
                            self.page = Page::Opening;
                            self.displayed.set(false);
                        }
                        b'n' => self.confirm = None,
                        _ => {}
                    }
                } else {
                    let count = panel.len().max(1);
                    match action {
                        b'j' => self.selected = (self.selected + 1) % count,
                        b'k' => self.selected = (self.selected + count - 1) % count,
                        b'c' | b't' => {
                            self.confirm = panel.command(self.selected, action);
                            self.displayed.set(false);
                        }
                        b'r' => self.pending = Some(Work::Tasks(None)),
                        _ => {}
                    }
                }
            }
            _ => {}
        }
        true
    }
}

#[derive(Default)]
struct View {
    menu: Menu,
    selected: usize,
    active: usize,
    help: bool,
    escape: u8,
}

impl View {
    fn lines(&self, options: &[Option<String>], state: &State, uid: u32, size: (usize,usize)) -> Vec<String> {
        let (width, height) = size;
        if !matches!(self.menu.page, Page::Home) {
            match state {
                State::Reading { release, management: true, .. } =>
                    return self.menu.lines(Some(release), width, height),
                State::Monitoring { .. } => return self.menu.lines(None, width, height),
                _ => {}
            }
        }
        let mut rows = vec![format!("triAI  ·  UID {uid}")];
        let label = |index: usize| options[index].as_deref().unwrap_or("自动选择");
        let workspace: &str = match state {
            State::Reading { workspace, .. } | State::Monitoring { workspace } => workspace,
            _ => label(self.active),
        };
        let status = match state {
            State::Connecting => "正在连接".to_owned(),
            State::Reading { management: true, .. } => "已连接 · 管理".to_owned(),
            State::Reading { .. } => "已连接 · 只读".to_owned(),
            State::Monitoring { .. } => "尚未发布 · NO_RELEASE · 任务管理".to_owned(),
            State::Unpublished => "尚未发布 · NO_RELEASE".to_owned(),
            State::Failed(code) => match code.as_str() {
                "FORBIDDEN" | "UNAUTHORIZED" => format!("{code} · 未授权"),
                _ => format!("{code} · 未连接"),
            },
        };
        rows.push(status);
        rows.push(format!("工作区  {workspace}"));
        if self.help {
            rows.extend([
                "j / ↓   下一工作区".into(),
                "k / ↑   上一工作区".into(),
                "Enter   连接所选工作区".into(),
                "r       重新连接当前工作区".into(),
                "? / h   返回".into(),
                "q       退出".into(),
                "权限由本机服务核验。".into(),
                "管理权限需单独授权。".into(),
                if matches!(state, State::Monitoring { .. }) {
                    "m 任务   0 工作区".into()
                } else {
                    "b 仓库   m 任务   0 工作区".into()
                },
                "Ctrl+G 返回工作区   Ctrl+R 重连".into(),
            ]);
        } else {
            if matches!(state, State::Monitoring { .. }) {
                rows.push("m 任务".into());
            }
            if let State::Reading { release,targets,snapshots,changes,.. } = state {
                rows.push(format!("发布    {release}"));
                rows.push(format!("目标 {targets}   快照 {snapshots}   变更 {changes}"));
                if matches!(state, State::Reading { management: true, .. }) {
                    rows.push("b 仓库   m 任务".into());
                }
            }
            if options.len() > 1 {
                let slots = height.saturating_sub(rows.len()+2).clamp(1, options.len());
                let start = self.selected.saturating_sub(slots/2).min(options.len()-slots);
                if height < rows.len()+3 {
                    // Keep the highlighted destination visible before Enter,
                    // even when the terminal has room for just one option.
                    let budget = height.saturating_sub(if height >= 4 { 2 } else { 1 });
                    if rows.len() > budget { rows.remove(0); }
                    rows.truncate(budget);
                } else {
                    rows.push(format!("选择工作区  {}/{}", self.selected+1, options.len()));
                }
                for i in start..start+slots {
                    rows.push(format!("{} {}  {}", if i==self.selected {">"} else {" "}, i+1, label(i)));
                }
            }
        }
        let footer = if width < 36 { "q 退出  ? 帮助  r 重连" }
            else { "q 退出   ? 帮助   r 重连   j/k 选择   Enter 连接" };
        if height >= 4 {
            rows.truncate(height-1);
            rows.push(footer.into());
        }
        rows.into_iter().take(height).map(|s|clip(&s,width)).collect()
    }

    fn key(&mut self, byte: u8, options: &[Option<String>], session: &mut Session) -> bool {
        let n = options.len();
        let action = match (self.escape, byte) {
            (_, 3 | 4 | 26) => return false,
            (_, 27) => { self.escape = 1; return true; }
            (1, b'[' | b'O') => { self.escape = 2; return true; }
            (2 | 3, 0x20..=0x3f) => { self.escape = 3; return true; }
            (3, _) => { self.escape = 0; return true; }
            (2, _) if self.menu.typing() => { self.escape = 0; return true; }
            (2, b'A') => b'k',
            (2, b'B') => b'j',
            (2, _) => 0,
            _ => byte,
        };
        self.escape = 0;
        if session.state.managed_workspace().is_some()
            && !(matches!(session.state, State::Monitoring { .. }) && action == b'b')
            && self.menu.key(action)
        {
            self.help = false;
            return true;
        }
        match action {
            b'q' | b'Q' => return false,
            b'?' | b'h' => self.help = !self.help,
            b'j' => { self.help = false; self.selected = (self.selected+1)%n; }
            b'k' => { self.help = false; self.selected = (self.selected+n-1)%n; }
            b'1'..=b'9' if usize::from(action-b'0') <= n => {
                self.help = false;
                self.selected = usize::from(action-b'1');
            }
            b'\r' | b'\n' if self.help => self.help = false,
            b'r' | 18 => {
                self.menu = Menu::default();
                session.retry();
            }
            b'\r' | b'\n' => {
                self.active = self.selected;
                session.reconnect(options[self.active].clone());
            }
            _ => {}
        }
        true
    }
}

fn interact(options: Vec<Option<String>>) -> io::Result<()> {
    let mut tty = Terminal::open()?;
    let mut view = View::default();
    let mut session = Session::new(options[0].clone())?;
    let mut previous = (0,0);
    let mut dirty = true;
    loop {
        let size = tty.size();
        if session.update(&mut view.menu) || dirty || size != previous {
            tty.display(&view.lines(&options,&session.state,tty.uid(),size))?;
            previous = size;
            dirty = false;
        }
        let mut bytes = [0;128];
        let Some(n) = tty.read(&mut bytes)? else { break };
        for &byte in &bytes[..n] {
            if !view.key(byte, &options, &mut session) { return Ok(()); }
            dirty = true;
        }
    }
    Ok(())
}

pub(super) fn run(args: impl Iterator<Item=OsString>) -> ExitCode {
    let args: Vec<_> = args.collect();
    if args.len()==1 && (args[0]=="--help" || args[0]=="-h") {
        eprintln!("{HELP}");
        return ExitCode::SUCCESS;
    }
    let Some(options) = choices(args.into_iter()) else {
        eprintln!("BAD_QUERY\n{HELP}");
        return ExitCode::from(2);
    };
    if !Terminal::available() {
        eprintln!("TTY_REQUIRED");
        return ExitCode::from(2);
    }
    match interact(options) {
        Ok(()) => ExitCode::SUCCESS,
        Err(_) => { eprintln!("TERMINAL_ERROR"); ExitCode::FAILURE }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn width_and_terminal_commands() {
        assert_eq!(clip("a蜜b",2),"a");
        assert_eq!(clip("a蜜b",3),"a蜜");
        assert_eq!(clip("\x1b[31ma\x1b[0m\x1b]52;c;unsafe\x07b\r\n\u{202e}c",20),"abc");
        assert_eq!(clip("\u{9b}2J\u{9d}title\u{9c}蜜",4),"蜜");
    }

    #[test]
    fn short_screen_keeps_the_destination_visible() {
        let view = View { selected: 1, ..View::default() };
        let options = [Some("w".into()), Some("未授权".into())];
        let current = State::Reading { workspace: "w".into(), management: false, release: "demo".into(),
            targets: 0, snapshots: 0, changes: 0 };
        for height in 2..=8 {
            let lines = view.lines(&options, &current, 1000, (18, height));
            assert!(lines.len() <= height);
            assert!(lines.iter().any(|line| line == "> 2  未授权"));
            assert!(lines.iter().any(|line| line.contains("只读")));
        }
    }

    #[test]
    fn narrow_screen_shows_only_current_access() {
        let view = View::default();
        let options = [Some("w".into())];
        for (management, label) in [(true, "管理"), (false, "只读")] {
            let current = State::Reading { workspace: "w".into(), management, release: "demo".into(),
                targets: 0, snapshots: 0, changes: 0 };
            let lines = view.lines(&options, &current, 1000, (18, 4));
            assert_eq!(lines[1], format!("已连接 · {label}"));
        }
    }

    #[test]
    fn no_permission_or_credential_arguments() {
        for args in [["--manage","true"],["--workspace","bad\x1b[2J"],["--token","secret"]] {
            assert!(choices(args.into_iter().map(OsString::from)).is_none());
        }
        let args = ["--workspace","a","--workspace","仓库"];
        assert_eq!(choices(args.into_iter().map(OsString::from)).unwrap(),vec![Some("a".into()),Some("仓库".into())]);
    }
}
