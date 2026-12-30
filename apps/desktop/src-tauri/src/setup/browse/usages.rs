//! Lexical candidates in the immutable tree already open in the source viewer.
//! A match is not a compiler-resolved edge. Change requests only select a
//! literal entry from the verified first-parent diff of an authorized pin.
use super::*;
use crate::setup::{directory, record};
use tauri::Manager;

#[path = "projected.rs"]
pub(super) mod projected;

const LIMIT: usize = 500;
const MAX_BYTES: u64 = 8 * 1024 * 1024;

// A tree is replaced on a new repository, revision, or source session. Keep
// the immutable projection with that tree and re-check the host grant and
// installed selection on every hit. No lock on the UI session is held here.
type Grant = Option<(String, String)>;
struct Cached {
    grant: Grant,
    binding: Vec<u8>,
    profile: Value,
    index: Arc<projected::Index>,
}

#[derive(Default)]
pub(super) struct Projection(std::sync::Mutex<Option<Cached>>);

impl Projection {
    fn get(
        &self,
        data: &std::path::Path,
        profile: &Value,
        tree: &Tree,
        grant: &Grant,
    ) -> Option<Arc<projected::Index>> {
        let mut cache = self.0.lock().ok()?;
        let binding = projected::binding(data)?;
        if let Some(row) = cache.as_ref()
            && &row.grant == grant
            && row.binding == binding
            && &row.profile == profile
        {
            return Some(Arc::clone(&row.index));
        }
        let workspace = grant.as_ref().map(|(name, _)| name.as_str());
        let index = Arc::new(projected::load(data, profile, tree, workspace));
        if projected::binding(data)? != binding {
            return None;
        }
        *cache = Some(Cached {
            grant: grant.clone(),
            binding,
            profile: profile.clone(),
            index: Arc::clone(&index),
        });
        Some(index)
    }
}

pub(super) fn symbols(
    data: &std::path::Path,
    profile: &Value,
    tree: &Tree,
    grant: &Grant,
    path: &str,
    body: &str,
) -> Vec<Value> {
    let mut rows = Vec::new();
    if !path.ends_with(".cj") && !path.ends_with(".ets") {
        return rows;
    }
    let Some(index) = tree.projection.get(data, profile, tree, grant) else {
        return rows;
    };
    let Some(roles) = index.roles(path, body.as_bytes()) else {
        return rows;
    };
    // BTreeMap entries are in byte order. Convert each prefix just once.
    let (mut cursor, mut line, mut column) = (0, 1usize, 1usize);
    for (&(lo, hi), &kind) in roles {
        let Some(symbol) = body.get(lo..hi) else {
            continue;
        };
        if symbol.is_empty()
            || symbol.len() > 1024
            || !symbol.chars().all(ident)
            || symbol.starts_with(|c: char| c.is_numeric())
            || symbol.encode_utf16().count() > 256
        {
            continue;
        }
        for c in body[cursor..lo].chars() {
            if c == '\n' {
                line += 1;
                column = 1;
            } else {
                column += c.len_utf16();
            }
        }
        cursor = lo;
        rows.push(json!({"line":line,"column":column,"symbol":symbol,"kind":kind}));
    }
    rows
}

fn ident(c: char) -> bool {
    c.is_alphanumeric() || matches!(c, '_' | '$')
}

fn is_cxx(ext: &str) -> bool {
    matches!(
        ext,
        "c" | "h"
            | "cc"
            | "cpp"
            | "cxx"
            | "c++"
            | "hpp"
            | "hxx"
            | "hh"
            | "ipp"
            | "inl"
            | "tpp"
            | "ixx"
            | "cppm"
    )
}

fn is_source(ext: &str) -> bool {
    is_cxx(ext)
        || matches!(
            ext,
            "cj" | "ets"
                | "ts"
                | "tsx"
                | "js"
                | "jsx"
                | "mts"
                | "mtsx"
                | "mjs"
                | "mjsx"
                | "cts"
                | "cjs"
                | "rs"
                | "java"
                | "kt"
                | "kts"
                | "swift"
                | "py"
                | "pyi"
                | "go"
                | "cs"
                | "scala"
                | "dart"
                | "m"
                | "mm"
                | "php"
                | "rb"
                | "sh"
                | "bash"
                | "zsh"
        )
}

// Lex the entire pinned blob, not just lines containing the search term.
// All replacements retain byte offsets and LF; columns use the original UTF-16 text.
pub(super) fn mask_source(source: &str, ext: &str) -> Option<String> {
    let cpp = is_cxx(ext);
    let hash = matches!(ext, "py" | "pyi" | "rb" | "sh" | "bash" | "zsh" | "php");
    let slash = !hash || ext == "php";
    let nested = matches!(ext, "cj" | "rs" | "swift" | "kt" | "kts" | "scala");
    let ticks = matches!(
        ext,
        "ets"
            | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "mts"
            | "mtsx"
            | "mjs"
            | "mjsx"
            | "cts"
            | "cjs"
            | "go"
            | "sh"
            | "bash"
            | "zsh"
            | "php"
            | "rb"
    );
    let triples = matches!(
        ext,
        "py" | "pyi" | "cj" | "swift" | "java" | "kt" | "kts" | "scala" | "dart" | "cs"
    );
    let bytes = source.as_bytes();
    let mut masked = bytes.to_vec();
    let mut i = 0;
    while i < bytes.len() {
        let rest = &bytes[i..];
        let directive = cpp
            && bytes[i] == b'#'
            && bytes[..i]
                .iter()
                .rev()
                .find(|&&b| !matches!(b, b' ' | b'\t'))
                .is_none_or(|&b| b == b'\n');
        let end = if directive || slash && rest.starts_with(b"//") || hash && bytes[i] == b'#' {
            let mut j = i + 1;
            while j < bytes.len() {
                if bytes[j] == b'\n' {
                    let last = j - usize::from(bytes[j - 1] == b'\r');
                    if !cpp || bytes[last - 1] != b'\\' {
                        break;
                    }
                }
                j += 1;
            }
            j
        } else if slash && rest.starts_with(b"/*") {
            let mut j = i + 2;
            let mut depth = 1;
            while depth > 0 && j < bytes.len() {
                if bytes[j..].starts_with(b"*/") {
                    depth -= 1;
                    j += 2;
                } else if nested && bytes[j..].starts_with(b"/*") {
                    depth += 1;
                    j += 2;
                } else {
                    j += 1;
                }
            }
            j
        } else if cpp && rest.starts_with(b"R\"") {
            let Some(open) = rest[2..].iter().take(17).position(|&b| b == b'(') else {
                i += 1;
                continue;
            };
            let delimiter = &rest[2..2 + open];
            let close = [b")".as_slice(), delimiter, b"\""].concat();
            rest[3 + open..]
                .windows(close.len())
                .position(|s| s == close.as_slice())
                .map_or(bytes.len(), |n| i + 3 + open + n + close.len())
        } else if bytes[i] == b'#' && matches!(ext, "cj" | "rs" | "swift") {
            let hashes = rest.iter().take_while(|&&b| b == b'#').count();
            let quoted = &rest[hashes..];
            if (ext == "rs" && (i == 0 || bytes[i - 1] != b'r'))
                || !(quoted.starts_with(b"\"") || ext == "cj" && quoted.starts_with(b"'"))
            {
                i += hashes;
                continue;
            }
            let width = if ext == "swift" && quoted.starts_with(b"\"\"\"") {
                3
            } else {
                1
            };
            let close = [&quoted[..width], &rest[..hashes]].concat();
            quoted[width..]
                .windows(close.len())
                .position(|s| s == close.as_slice())
                .map_or(bytes.len(), |n| i + hashes + width + n + close.len())
        } else if matches!(bytes[i], b'"' | b'\'') || ticks && bytes[i] == b'`' {
            let quote = bytes[i];
            let digit_separator = cpp
                && i > 0
                && bytes[i - 1].is_ascii_hexdigit()
                && bytes.get(i + 1).is_some_and(u8::is_ascii_hexdigit);
            let lifetime = ext == "rs"
                && quote == b'\''
                && source[i + 1..].chars().next().is_some_and(|c| {
                    (c == '_' || c.is_alphabetic())
                        && bytes.get(i + 1 + c.len_utf8()) != Some(&b'\'')
                });
            if quote == b'\'' && (digit_separator || lifetime) {
                i += 1;
                continue;
            }
            let triple = triples && rest.starts_with(&[quote; 3]);
            let raw = ext == "go" && quote == b'`'
                || ext == "rs" && quote == b'"' && i > 0 && bytes[i - 1] == b'r';
            let width = if triple { 3 } else { 1 };
            let mut j = i + width;
            while j < bytes.len() {
                if bytes[j..].starts_with(&rest[..width]) {
                    j += width;
                    break;
                }
                let c = bytes[j];
                j += 1;
                if !raw && c == b'\\' && j < bytes.len() {
                    if bytes[j] == b'\r' && bytes.get(j + 1) == Some(&b'\n') {
                        j += 1;
                    }
                    j += 1;
                } else if c == b'\n' && !triple && quote != b'`' && ext != "rs" {
                    break;
                }
            }
            j
        } else {
            i += 1;
            continue;
        };
        for b in &mut masked[i..end] {
            if *b != b'\n' {
                *b = b' ';
            }
        }
        i = end;
    }
    String::from_utf8(masked).ok()
}

fn cxx_kind(code: &str, pos: usize, symbol: &str) -> &'static str {
    if !code.get(pos..).is_some_and(|rest| rest.starts_with(symbol)) {
        return "occurrence";
    }
    let before = code[..pos]
        .rsplit([';', '{', '}', '\n'])
        .next()
        .unwrap_or("")
        .trim();
    let after = code[pos + symbol.len()..].trim_start();
    if matches!(
        before.split_whitespace().last(),
        Some("class" | "struct" | "union" | "enum" | "namespace")
    ) && (after.starts_with(['{', ':', ';']) || after.starts_with("final"))
    {
        return "declaration";
    }
    if !after.starts_with('(') {
        return "occurrence";
    }
    if before == "#define" {
        return "declaration";
    }
    let ty = if before.ends_with("::") {
        before
            .rsplit_once(char::is_whitespace)
            .map_or("", |(prefix, _)| prefix.trim())
    } else {
        before
    };
    let type_shaped = !ty.is_empty()
        && ty.chars().any(ident)
        && ty
            .chars()
            .all(|c| ident(c) || c.is_whitespace() || "*&:<>,".contains(c))
        && !ty.ends_with([',', ':', '<'])
        && !ty.ends_with("->")
        && !ty.split(|c| !ident(c)).any(|s| {
            matches!(
                s,
                "return"
                    | "co_return"
                    | "throw"
                    | "new"
                    | "delete"
                    | "if"
                    | "while"
                    | "for"
                    | "case"
                    | "sizeof"
                    | "else"
                    | "co_await"
                    | "co_yield"
            )
        });
    if type_shaped { "declaration" } else { "call" }
}

fn classify(path: &str, before: &str, after: &str) -> &'static str {
    let suffix = path
        .rsplit('.')
        .next()
        .unwrap_or_default()
        .to_ascii_lowercase();
    if !matches!(
        suffix.as_str(),
        "cj" | "ets"
            | "ts"
            | "tsx"
            | "js"
            | "jsx"
            | "rs"
            | "java"
            | "kt"
            | "swift"
            | "py"
            | "c"
            | "h"
            | "cpp"
            | "hpp"
            | "cc"
            | "go"
    ) {
        return "occurrence";
    }
    let keyword = before.trim_end().rsplit(|c| !ident(c)).next();
    match keyword {
        Some(
            "class" | "interface" | "enum" | "struct" | "trait" | "type" | "fn" | "function"
            | "func" | "def" | "fun" | "let" | "var" | "const" | "object" | "record",
        ) => "declaration",
        _ if after.trim_start().starts_with('(') => "call",
        _ => "occurrence",
    }
}

fn bounded(root: &Root, args: &[&str], limit: u64) -> Reply<(Vec<u8>, bool)> {
    if Root::resolve(&root.path)? != *root {
        return Err("STALE");
    }
    let mut child = import::fetch::command(&root.path)?
        .env("GIT_NO_LAZY_FETCH", "1")
        .env("GIT_OPTIONAL_LOCKS", "0")
        .env("GIT_LITERAL_PATHSPECS", "1")
        .env(
            "GIT_GRAFT_FILE",
            if cfg!(windows) { "NUL" } else { "/dev/null" },
        )
        .args(args)
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|_| "UNAVAILABLE")?;
    let mut bytes = Vec::new();
    let read = child
        .stdout
        .take()
        .ok_or("UNAVAILABLE")?
        .take(limit + 1)
        .read_to_end(&mut bytes);
    let truncated = bytes.len() as u64 > limit;
    if read.is_err() || truncated {
        let _ = child.kill();
    }
    let status = child.wait().map_err(|_| "UNAVAILABLE")?;
    if read.is_err()
        || (!truncated
            && !status.success()
            && !(args.first() == Some(&"grep") && status.code() == Some(1)))
    {
        return Err("UNAVAILABLE");
    }
    if Root::resolve(&root.path)? != *root {
        return Err("STALE");
    }
    bytes.truncate(limit as usize);
    Ok((bytes, truncated))
}

fn search(
    tree: &Tree,
    symbol: &str,
    index: &projected::Index,
    cursor: Option<&str>,
) -> Reply<Value> {
    let (start_file, start_byte) = cursor
        .unwrap_or("0:0")
        .split_once(':')
        .and_then(|(file, byte)| Some((file.parse::<usize>().ok()?, byte.parse::<usize>().ok()?)))
        .ok_or("BAD_FRAME")?;
    let mut next = None;

    // -F takes the literal pattern following -e. The only revision is the
    // full, previously verified commit. No text conversion or working files.
    let (bytes, mut truncated) = bounded(
        &tree.root,
        &[
            "grep",
            "--no-color",
            "--no-textconv",
            "--full-name",
            "-I",
            "-l",
            "-z",
            "-F",
            "-e",
            symbol,
            &tree.commit,
            "--",
        ],
        MAX_BYTES,
    )?;
    let prefix = format!("{}:", tree.commit);
    let mut items = Vec::new();
    let mut candidates = Vec::new();
    let mut budget = 32 * 1024 * 1024u64;
    let mut files_left = 256;
    // Never interpret a partial path if the output budget was reached.
    let complete = bytes.iter().rposition(|&b| b == 0).map_or(0, |i| i + 1);
    let mut files = Vec::new();
    for raw in bytes[..complete].split(|&b| b == 0) {
        let Some(path) = std::str::from_utf8(raw)
            .ok()
            .and_then(|s| s.strip_prefix(&prefix))
        else {
            continue;
        };
        let Some(blob) = tree.blobs.get(path) else {
            continue;
        };
        if path.len() > 4096
            || path.contains('\\')
            || path.chars().any(char::is_control)
            || path.split('/').any(|part| matches!(part, "" | "." | ".."))
        {
            continue;
        }
        let ext = path.rsplit('/').next().and_then(|file| file.rsplit_once('.'))
            .map_or_else(String::new, |(_, suffix)| suffix.to_ascii_lowercase());
        files.push((path, blob, ext));
    }
    // A large set of lexical candidates must never push approved positions
    // out of the result before their pinned blobs have been checked.
    files.sort_by_key(|(path, _, ext)| (!index.contains(path), !is_source(ext)));
    'files: for (file, (path, blob, ext)) in files.into_iter().enumerate().skip(start_file) {
        // Leave room for a whole blob. Running out of a batch budget must
        // never drop a file that would have fit in the next batch.
        if budget < MAX_BYTES || files_left == 0 {
            next = Some(format!("{file}:0"));
            break;
        }
        files_left -= 1;
        let bytes = match git(
            &tree.root,
            &["cat-file", "blob", blob],
            MAX_BYTES.min(budget),
        ) {
            Ok(bytes) => bytes,
            Err("LIMIT") => {
                budget = budget.saturating_sub(MAX_BYTES);
                truncated = true;
                continue;
            }
            Err(error) => return Err(error),
        };
        budget -= bytes.len() as u64;
        let Ok(original) = String::from_utf8(bytes) else {
            continue;
        };
        if original.contains('\0') {
            continue;
        }
        // Plain-text hits (including extensionless files) carry no symbol role.
        // Only a source grammar or a verified archive may refine that candidate.
        let source = is_source(&ext);
        let roles = index.roles(path, original.as_bytes());
        let masked_source = if source {
            let Some(masked) = mask_source(&original, &ext) else {
                truncated = true;
                continue;
            };
            Some(masked)
        } else {
            None
        };
        let code = masked_source.as_deref().unwrap_or(&original);
        let mut line_start = 0;
        for (index, masked) in code.split('\n').enumerate() {
            let start = line_start;
            line_start += masked.len() + 1;
            let text = &original[start..start + masked.len()];
            if !text.contains(symbol) {
                continue;
            }
            let text = text.strip_suffix('\r').unwrap_or(text);
            let long_line = text.encode_utf16().take(2049).count() > 2048;
            if long_line && roles.is_none() {
                truncated = true;
                continue;
            }
            let line = index + 1;
            let mut offset = 0;
            let mut column = 1;
            for (pos, _) in text.match_indices(symbol) {
                let lo = start + pos;
                if file == start_file && lo < start_byte {
                    continue;
                }
                let role = roles
                    .and_then(|spans| spans.get(&(lo, lo + symbol.len())))
                    .copied();
                if role.is_none() && long_line {
                    truncated = true;
                    continue;
                }
                if role.is_none() && !masked[pos..].starts_with(symbol) {
                    continue;
                }
                let before = &masked[..pos];
                let after = &masked[pos + symbol.len()..];
                if role.is_none()
                    && (before.chars().next_back().is_some_and(ident)
                        || after.chars().next().is_some_and(ident))
                {
                    continue;
                }
                if items.len() + candidates.len() == LIMIT {
                    next = Some(format!("{file}:{lo}"));
                    break 'files;
                }
                let output = if role.is_some() {
                    &mut items
                } else {
                    &mut candidates
                };
                column += text[offset..pos].encode_utf16().count();
                offset = pos;
                let kind = role.unwrap_or_else(|| {
                    if !source {
                        "occurrence"
                    } else if is_cxx(&ext) {
                        cxx_kind(code, start + pos, symbol)
                    } else {
                        classify(path, before, after)
                    }
                });
                let text = if long_line { symbol } else { text };
                output.push(json!({"path":path,"line":line,"column":column,
                    "kind":kind,"text":text,"indexed":role.is_some()}));
            }
        }
    }
    items.extend(candidates);
    let mut page = json!({"items":items,"truncated":truncated});
    if let Some(cursor) = next {
        page["next"] = json!(cursor);
    }
    Ok(page)
}

#[tauri::command]
pub async fn triai_usages(
    webview: tauri::Webview,
    session: tauri::State<'_, Arc<Session>>,
    bridge: tauri::State<'_, Arc<Bridge>>,
    repositories: tauri::State<'_, Arc<Repositories>>,
    name: String,
    commit: String,
    branch: Option<String>,
    symbol: String,
    cursor: Option<String>,
) -> Reply<Value> {
    trusted_document(&webview)?;
    if !oid(&commit)
        || symbol.is_empty()
        || symbol.encode_utf16().count() > 256
        || !symbol.chars().all(ident)
        || symbol.starts_with(|c: char| c.is_numeric())
    {
        return Err("BAD_FRAME");
    }
    let grant = bridge.grant();
    let dir = directory(&webview)?;
    let data = webview
        .app_handle()
        .path()
        .app_data_dir()
        .ok()
        .map(crate::setup::active_data);
    let (tree, profile, published) = {
        let state = session.inner().0.lock().map_err(|_| "UNAVAILABLE")?;
        if state.reader_ready && grant.is_none() {
            return Err("FORBIDDEN");
        }
        let tree = state.source.clone().ok_or("STALE")?;
        let profile = authorized_profile(&state)?;
        let row = selected_row(
            profile,
            tree.scope.as_ref(),
            &name,
            &commit,
            branch.as_deref(),
        )?;
        if tree.name != name
            || tree.commit != commit
            || &tree.selection != row
            || branch.as_deref().is_some_and(|b| row["branch"] != b)
        {
            return Err("STALE");
        }
        (
            tree,
            profile.clone(),
            state.published_only || (state.reader_ready && grant.is_some()),
        )
    };
    let authorize = || -> Reply<()> {
        trusted_document(&webview)?;
        if grant != bridge.grant() {
            return Err("STALE");
        }
        if grant.is_some() {
            boundary::authorize(&webview, &bridge)?;
        }
        if let Some(scope) = &tree.scope {
            if managed(
                &webview,
                &bridge,
                &repositories,
                Some(&scope.workspace),
                Some(&scope.repository),
                &name,
            )?
            .as_ref()
                != Some(scope)
            {
                return Err("FORBIDDEN");
            }
        }
        Ok(())
    };
    authorize()?;
    let active = tree.clone();
    let issued = grant.map(|(id, generation)| (id.to_owned(), generation.to_owned()));
    let handle = session.inner().clone();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let check = || {
            if record::load(&dir)?.as_ref() != Some(&profile) {
                return Err("STALE");
            }
            let state = handle.0.lock().map_err(|_| "UNAVAILABLE")?;
            if authorized_profile(&state)? != &profile
                || (published && !(state.published_only || state.reader_ready && issued.is_some()))
                || !state
                    .source
                    .as_ref()
                    .is_some_and(|t| Arc::ptr_eq(t, &active))
            {
                return Err("STALE");
            }
            Ok(())
        };
        check()?;
        let index = data
            .as_deref()
            .filter(|_| published)
            .and_then(|data| active.projection.get(data, &profile, &active, &issued))
            .unwrap_or_default();
        check()?;
        let result = search(&active, &symbol, &index, cursor.as_deref())?;
        check()?;
        Ok::<_, &'static str>(result)
    })
    .await
    .map_err(|_| "UNAVAILABLE")??;
    authorize()?;
    Ok(result)
}

// Only the authorized pin enters the revision walker. Ignore local grafts
// and replacements, and never evaluate a client-provided revision expression.
fn recent(root: &Root, tip: &str) -> Reply<Vec<Value>> {
    let (raw, cut) = bounded(
        root,
        &[
            "log",
            "--first-parent",
            "--no-show-signature",
            "--no-notes",
            "--no-decorate",
            "--no-color",
            "--encoding=UTF-8",
            "-n",
            "12",
            "-z",
            "--format=%H%x00%ct%x00%s",
            tip,
            "--",
        ],
        1024 * 1024,
    )?;
    if cut {
        return Err("LIMIT");
    }
    let fields: Vec<_> = raw
        .strip_suffix(&[0])
        .ok_or("UNAVAILABLE")?
        .split(|&c| c == 0)
        .collect();
    if fields.len() > 36 || fields.len() % 3 != 0 || fields[0] != tip.as_bytes() {
        return Err("UNAVAILABLE");
    }
    let mut history = Vec::new();
    for row in fields.chunks_exact(3) {
        let commit = std::str::from_utf8(row[0]).map_err(|_| "UNAVAILABLE")?;
        if !oid(commit) || commit.len() != tip.len() {
            return Err("UNAVAILABLE");
        }
        let time = std::str::from_utf8(row[1])
            .ok()
            .and_then(|s| s.parse::<i64>().ok())
            .and_then(|t| t.checked_mul(1000))
            .filter(|t| t.unsigned_abs() <= 8_640_000_000_000_000)
            .ok_or("UNAVAILABLE")?;
        let subject: String = String::from_utf8_lossy(row[2])
            .trim()
            .chars()
            .take(240)
            .map(|c| {
                let format = matches!(c, '\u{061c}' | '\u{200b}'..='\u{200f}'
                    | '\u{202a}'..='\u{202e}' | '\u{2060}'..='\u{206f}' | '\u{feff}');
                if c.is_control() || format { ' ' } else { c }
            })
            .collect();
        history.push(json!({"commit":commit,"subject":subject,"time":time}));
    }
    Ok(history)
}

fn first_parent(root: &Root, commit: &str) -> Reply<Option<String>> {
    // Reading the original commit headers preserves a shallow boundary:
    // failure to load the parent is not equivalent to a root commit.
    let bytes = git(root, &["cat-file", "commit", commit], MAX_BYTES)?;
    for line in bytes
        .split(|&b| b == b'\n')
        .take_while(|line| !line.is_empty())
    {
        if let Some(raw) = line.strip_prefix(b"parent ") {
            let id = std::str::from_utf8(raw).map_err(|_| "STALE")?;
            if !oid(id) || id.len() != commit.len() {
                return Err("STALE");
            }
            return Ok(Some(id.to_owned()));
        }
    }
    Ok(None)
}

fn changes(
    root: &Root,
    commit: &str,
    path: Option<&str>,
    offset: usize,
    dirs: &[String],
) -> Reply<Value> {
    let parent = first_parent(root, commit)?;
    let args = vec![
        "diff-tree",
        "--no-commit-id",
        "-r",
        "--no-renames",
        "--no-color",
        "--no-ext-diff",
        "--no-textconv",
    ];
    let base = parent.as_deref().unwrap_or("--root");
    let mut stat = args.clone();
    stat.extend(["--numstat", "-z", base, commit, "--"]);
    let (mut bytes, mut truncated) = bounded(root, &stat, MAX_BYTES)?;
    if truncated {
        let end = bytes.iter().rposition(|&b| b == 0).map_or(0, |i| i + 1);
        bytes.truncate(end);
    }
    let mut files = Vec::new();
    let mut seen = 0;
    for raw in bytes.split(|&b| b == 0).filter(|r| !r.is_empty()) {
        let Ok(row) = std::str::from_utf8(raw) else {
            continue;
        };
        let mut parts = row.splitn(3, '\t');
        let count = |value: Option<&str>| -> Reply<Option<u64>> {
            match value {
                Some("-") => Ok(None),
                Some(n) => n.parse().map(Some).map_err(|_| "STALE"),
                None => Err("STALE"),
            }
        };
        let added = count(parts.next())?;
        let deleted = count(parts.next())?;
        let file = parts.next().ok_or("STALE")?;
        if !triai_core::workspace::directories::includes(dirs, file.as_bytes())
            || file.is_empty()
            || file.len() > 4096
            || file.chars().any(char::is_control)
            || file
                .split('/')
                .any(|segment| matches!(segment, "" | "." | ".."))
        {
            continue;
        }
        if let Some(requested) = path {
            if file != requested {
                continue;
            }
            let mut patch_args = args.clone();
            patch_args.extend(["--patch", base, commit, "--", file]);
            let (patch, cut) = bounded(root, &patch_args, 512 * 1024)?;
            return Ok(json!({"commit":commit,"parent":parent,"path":file,
                "patch":String::from_utf8_lossy(&patch),"truncated":cut}));
        }
        seen += 1;
        if seen <= offset {
            continue;
        }
        if files.len() == 1000 {
            truncated = true;
            break;
        }
        files.push(json!({"path":file,"added":added,"deleted":deleted}));
    }
    if path.is_some() {
        return Err("FORBIDDEN");
    }
    if files.is_empty() && truncated {
        return Err("LIMIT");
    }
    Ok(json!({"commit":commit,"parent":parent,"files":files,"truncated":truncated}))
}

#[tauri::command]
pub async fn triai_changes(
    webview: tauri::Webview,
    session: tauri::State<'_, Arc<Session>>,
    bridge: tauri::State<'_, Arc<Bridge>>,
    name: String,
    commit: String,
    branch: String,
    compare: Option<String>,
    path: Option<String>,
    offset: Option<usize>,
) -> Reply<Value> {
    trusted_document(&webview)?;
    if !oid(&commit)
        || compare
            .as_deref()
            .is_some_and(|c| !oid(c) || c.len() != commit.len())
        || name.is_empty()
        || branch.is_empty()
        || path.as_ref().is_some_and(|p| p.len() > 4096)
    {
        return Err("BAD_FRAME");
    }
    let grant = bridge.grant();
    if grant.is_some() {
        boundary::authorize(&webview, &bridge)?;
    }
    let dir = directory(&webview)?;
    let handle = session.inner().clone();
    let grant_active = grant.is_some();
    let result = tauri::async_runtime::spawn_blocking(move || {
        let (profile, document, published) = {
            let state = handle.0.lock().map_err(|_| "UNAVAILABLE")?;
            if state.reader_ready && !grant_active {
                return Err("FORBIDDEN");
            }
            (
                authorized_profile(&state)?.clone(),
                state.document.clone(),
                state.published_only || state.reader_ready && grant_active,
            )
        };
        let check = || -> Reply<()> {
            if record::load(&dir)?.as_ref() != Some(&profile) {
                return Err("STALE");
            }
            let state = handle.0.lock().map_err(|_| "UNAVAILABLE")?;
            if authorized_profile(&state)? != &profile
                || (published && !(state.published_only || state.reader_ready && grant_active))
            {
                return Err("STALE");
            }
            match (&document, &state.document) {
                (Some(a), Some(b)) if Arc::ptr_eq(a, b) => Ok(()),
                (None, None) => Ok(()),
                _ => Err("STALE"),
            }
        };
        check()?;
        let row = selected_row(&profile, None, &name, &commit, Some(&branch))?;
        let dirs = directory_scope(row)?;
        let root = browse_root(row)?;
        check()?;
        let target = compare.as_deref().unwrap_or(&commit);
        let history = if path.is_none() || target != commit {
            recent(&root, &commit)?
        } else {
            Vec::new()
        };
        if target != commit && !history.iter().any(|entry| entry["commit"] == target) {
            return Err("FORBIDDEN");
        }
        let mut result = changes(&root, target, path.as_deref(), offset.unwrap_or_default(), &dirs)?;
        if path.is_none() {
            result["history"] = Value::Array(history);
            // The native host attests only the active publication. Ancestors
            // reachable in Git do not inherit that publication.
            result["published"] = if published {
                json!([commit])
            } else {
                json!([])
            };
        }
        check()?;
        Ok::<_, &'static str>(result)
    })
    .await
    .map_err(|_| "UNAVAILABLE")??;
    trusted_document(&webview)?;
    if grant != bridge.grant() {
        return Err("STALE");
    }
    if grant.is_some() {
        boundary::authorize(&webview, &bridge)?;
    }
    Ok(result)
}

#[cfg(all(test, unix))]
#[path = "changes_tests.rs"]
mod changes_tests;
