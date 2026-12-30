#[cfg_attr(windows, path = "install_windows.rs")]
mod install;
mod policy;
mod source_index;
#[cfg_attr(windows, path = "selection_windows.rs")]
mod selection;

use std::{collections::BTreeMap, path::PathBuf, sync::Arc};
use triai_analysis::{grammar::Tool, workspace::{initial, sync::Failure}};
use triai_daemon::selection_binding::MAX_PROFILE;

fn read_grants(mut input: impl std::io::Read) -> Result<Vec<PathBuf>, &'static str> {
    let mut header = [0u8; 8];
    input.read_exact(&mut header).map_err(|_| "NO_GRANT")?;
    let len = u64::from_be_bytes(header);
    if len == 0 || len > MAX_PROFILE as u64 { return Err("NO_GRANT"); }
    let mut bytes = vec![0; len as usize];
    input.read_exact(&mut bytes).map_err(|_| "NO_GRANT")?;
    let paths: Vec<String> = serde_json::from_slice(&bytes).map_err(|_| "NO_GRANT")?;
    if paths.is_empty() || paths.iter().any(|p| !std::path::Path::new(p).is_absolute()
        || p.chars().any(char::is_control)) { return Err("NO_GRANT"); }
    Ok(paths.into_iter().map(PathBuf::from).collect())
}

struct Request {
    profile: PathBuf,
    store: PathBuf,
    workspace: String,
    release: String,
    grammar: PathBuf,
    digest: String,
    staged: bool,
    allowed: Vec<PathBuf>,
    expect_stdin: bool,
    api_slot: bool,
}

fn parse(mut args: impl Iterator<Item = String>) -> Result<Request, &'static str> {
    let mut fields = BTreeMap::new();
    let mut allowed = Vec::new();
    let mut expect_stdin = false;
    let mut pipe = false;
    let mut api_slot = false;
    let mut staged = false;
    while let Some(key) = args.next() {
        if key == "--grants-stdin" {
            if pipe { return Err("ARGUMENTS"); }
            pipe = true;
            continue;
        }
        if key == "--staged" {
            if staged { return Err("ARGUMENTS"); }
            staged = true;
            continue;
        }
        if key == "--api-slot" {
            if api_slot { return Err("ARGUMENTS"); }
            api_slot = true;
            continue;
        }
        if key == "--expect-stdin" {
            if expect_stdin { return Err("ARGUMENTS"); }
            expect_stdin = true;
            continue;
        }
        let value = args.next().ok_or("ARGUMENTS")?;
        if value.trim().is_empty() || value.starts_with("--") || value.chars().any(char::is_control) {
            return Err("ARGUMENTS");
        }
        match key.as_str() {
            "--allow" => allowed.push(PathBuf::from(value)),
            "--profile" | "--store" | "--workspace" | "--release" | "--grammar" | "--sha256" => {
                if fields.insert(key, value).is_some() {
                    return Err("ARGUMENTS");
                }
            }
            _ => return Err("ARGUMENTS"),
        }
    }
    if pipe {
        if !expect_stdin || !allowed.is_empty() { return Err("ARGUMENTS"); }
        allowed = read_grants(std::io::stdin().lock())?;
    }
    if allowed.is_empty() || (api_slot && allowed.len() != 2) { return Err("NO_GRANT"); }
    let mut take = |key: &str| fields.remove(key).ok_or("ARGUMENTS");
    let workspace = take("--workspace")?;
    let release = take("--release")?;
    // Match the local bridge's byte limit and the snapshot identity rules
    // before building a store the host cannot subsequently reopen.
    if workspace.len() > 256 || matches!(workspace.as_str(), "." | "..")
        || !workspace.chars().all(|c| c.is_alphanumeric() || matches!(c, '-' | '_' | '.'))
        || release.len() > 255 || release.trim() != release
    {
        return Err("ARGUMENTS");
    }
    Ok(Request {
        profile: take("--profile")?.into(),
        store: take("--store")?.into(),
        workspace,
        release,
        grammar: take("--grammar")?.into(),
        digest: take("--sha256")?,
        staged,
        allowed,
        expect_stdin,
        api_slot,
    })
}

fn staged_tool(req: &Request) -> Result<Tool, &'static str> {
    // Keep the installed asset root disjoint from both the destination
    // and the checked-out sources, even on direct bootstrap invocations.
    let root = &req.grammar;
    let canonical = root.canonicalize().map_err(|_| "GRAMMAR")?;
    #[cfg(windows)]
    let exact = {
        // windows_grants pins the local drive paths and checks overlap across
        // both spellings. Allow only the verbatim prefix added by canonicalize.
        let actual = canonical.to_str().ok_or("GRAMMAR")?;
        let supplied = root.to_str().ok_or("GRAMMAR")?;
        supplied == actual || actual.strip_prefix(r"\\?\") == Some(supplied)
    };
    #[cfg(not(windows))]
    let exact = canonical.as_os_str() == root.as_os_str();
    if !exact
        || root.starts_with(&req.store) || req.store.starts_with(root)
        || req.allowed.iter().any(|repo| repo.starts_with(root) || root.starts_with(repo))
    {
        return Err("GRAMMAR");
    }
    Tool::staged(&canonical, &req.digest).map_err(|_| "GRAMMAR")
}

#[cfg(windows)]
fn windows_grants(req: &Request) -> Result<Vec<std::fs::File>, &'static str> {
    use triai_daemon::windows_policy::{pin_parent, pin_resource, valid};
    // Only independently pinned, staged resources are supported here.
    if !req.staged || !req.expect_stdin { return Err("NO_GRANT"); }
    let paths = [&req.grammar, &req.store, &req.profile].into_iter().chain(&req.allowed);
    let mut roots = Vec::<PathBuf>::new();
    for path in paths {
        let text = path.to_str().ok_or("ARGUMENTS")?;
        let key = PathBuf::from(text.strip_prefix(r"\\?\").unwrap_or(text).to_uppercase());
        if roots.iter().any(|old| key.starts_with(old) || old.starts_with(&key)) {
            return Err("OVERLAP");
        }
        roots.push(key);
    }
    let leaf = req.store.file_name().and_then(|n| n.to_str()).ok_or("STORE_PATH")?;
    let parent = req.store.parent().ok_or("STORE_PATH")?;
    if !valid(leaf) || parent.join(leaf).as_os_str() != req.store.as_os_str() {
        return Err("STORE_PATH");
    }
    let mut pins = pin_parent(parent).map_err(|_| "STORE_PATH")?;
    let grammar = req.grammar.join("assets").join("grammar");
    for path in [
        req.grammar.join("resources.json"),
        grammar.join("triai-syntax.exe"),
        grammar.join("THIRD-PARTY-NOTICES.txt"),
    ] {
        pins.extend(pin_resource(&path).map_err(|_| "GRAMMAR")?);
    }
    Ok(pins)
}

pub fn run() -> Result<(), &'static str> {
    let args = std::env::args_os().skip(1).map(|s| s.into_string().map_err(|_| "ARGUMENTS"))
        .collect::<Result<Vec<_>, _>>()?;
    let req = parse(args.into_iter())?;
    #[cfg(windows)]
    let _pins = windows_grants(&req)?;
    let granted = selection::load(&req.profile, &req.allowed, req.expect_stdin.then(std::io::stdin))?;
    if req.allowed.iter().any(|repo| req.store.starts_with(repo)) {
        return Err("STORE_INSIDE_REPOSITORY");
    }
    // The host selects exactly one manifest. In staged mode --grammar is
    // the staging root and --sha256 pins its resources.json.
    let tool = if req.staged {
        staged_tool(&req)?
    } else {
        Tool::bundle(&req.grammar, &req.digest).map_err(|_| "GRAMMAR")?
    };
    // Neither a second repository nor its filename selects an import rule.
    let profile = granted.profile()?;
    let dirs=profile["repositories"].as_array().ok_or("BAD_PROFILE")?.iter().map(|row| {
        row.get("includeDirs").cloned().map(serde_json::from_value::<Vec<String>>)
            .transpose().map(Option::unwrap_or_default).map_err(|_|"BAD_PROFILE")
    }).collect::<Result<Vec<_>,_>>()?;
    if req.api_slot && dirs.iter().any(|d|!d.is_empty()) {return Err("INVALID_SOURCES");}
    let initial = if req.api_slot {
        let [dep] = granted.dependencies.as_slice() else { return Err("NO_GRANT") };
        initial::build_api_slot(&granted.registry, &req.workspace, &req.release, &granted.root,
            Some(dep), Arc::new(tool), &|| false).map_err(|_| "BUILD")?
    } else {
        source_index::build(&granted.registry, &req.workspace, &req.release, &granted.root,
            &granted.dependencies, Arc::new(tool), &|| false,req.profile.parent(),&dirs).map_err(|err| match err {
                Failure::Missing => "NO_SOURCES",
                Failure::Invalid => "INVALID_SOURCES",
                Failure::Offline => "OFFLINE",
                Failure::Cancelled => "STALE",
                Failure::Unauthorized => "FORBIDDEN",
                Failure::Build => "BUILD",
            })?
    };
    let (policy, spans) = policy::policy(&req.workspace, &initial, req.api_slot)?;

    let _guard = granted.publication_guard()?;
    granted.recheck(&req.profile, &req.allowed)?;
    // The selected loader checked this manifest digest. The snapshot uses
    // the digest of the executable, which is distinct from the host grant.
    install::install(&req.store, &initial, &policy, &profile, &req.digest, req.api_slot, || {
        // The build can outlive an installation update. Never publish under
        // a stale manifest if the staged resources changed during analysis.
        if req.staged { staged_tool(&req)?; }
        granted.recheck(&req.profile, &req.allowed)
    })?;
    println!("{}", serde_json::json!({
        "workspace": req.workspace, "release": req.release, "files": initial.files.len(), "spans": spans
    }));
    Ok(())
}

#[test]
fn api_slot_requires_two_grants_and_an_explicit_switch() {
    let parse_line = |line: &str| parse(line.split_whitespace().map(String::from));
    let args = "--workspace w --release a --profile /p --grammar /g --store /s --sha256 x";
    let pair = format!("{args} --allow /app --allow /api");
    assert!(!parse_line(&pair).unwrap().api_slot);
    for line in [
        format!("--api-slot {pair} --expect-stdin"),
        format!("{pair} --expect-stdin --api-slot"),
    ] {
        let req = parse_line(&line).unwrap();
        assert!(req.api_slot && req.expect_stdin);
        assert_eq!(req.allowed, [PathBuf::from("/app"), PathBuf::from("/api")]);
    }
    for grants in ["", "--allow /app"] {
        assert!(matches!(parse_line(&format!("{args} {grants} --api-slot")), Err("NO_GRANT")));
    }
    for extra in ["--api-slot --api-slot", "--api-slot yes", "--api-slot=true", "--allow --api-slot"] {
        assert!(matches!(parse_line(&format!("{pair} {extra}")), Err("ARGUMENTS")));
    }
}

#[test]
fn explicit_grants_and_unique_arguments() {
    let parse_line = |line: &str| parse(line.split_whitespace().map(String::from));
    let args = "--workspace w --release a --profile /p --grammar /g --store /s --sha256 x";
    assert!(parse_line(args).is_err());
    assert!(matches!(parse_line(&format!("{args} --expect-stdin")), Err("NO_GRANT")));
    assert!(!parse_line(&format!("{args} --allow /r")).unwrap().expect_stdin);
    for line in [format!("{args} --allow /r --expect-stdin"), format!("--expect-stdin {args} --allow /r")] {
        assert!(parse_line(&line).unwrap().expect_stdin);
    }
    let grants = (0..1000).map(|i| format!(" --allow /r{i}")).collect::<String>();
    assert_eq!(parse_line(&format!("{args}{grants}")).unwrap().allowed.len(), 1000);
    assert_eq!(parse_line(&format!("{args}{grants} --allow /extra")).unwrap().allowed.len(), 1001);
    assert!(parse_line(&format!("{args}{grants} --api-slot")).is_err());
    for extra in ["--workspace z", "--unsafe true", "--store",
        "--expect-stdin --expect-stdin", "--expect-stdin yes", "--allow --expect-stdin"] {
        assert!(parse_line(&format!("{args} --allow /r {extra}")).is_err());
    }
}
