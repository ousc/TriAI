mod mcp;
mod offline;
#[cfg(target_os = "linux")]
mod tui;
use std::process::ExitCode;
use triai_cli::{
    client::{ClientError, TOOLS},
    local,
};
use triai_core::{SIGNATURES, check_catalog};

fn usage() -> String {
    let help = format!(
        "Usage: triai <version|self-check|mcp|offline>\ntriai mcp --catalog ABSOLUTE_MANIFEST\ntriai <{}> --json JSON\nSet TRIAI_STORE to the absolute store directory of the local service.\ntriai offline ask FILE RELEASE JSON\ntriai offline <select|explain> FILE RELEASE RULE ARGS\ntriai offline replay HONEY",
        TOOLS.join("|")
    );
    let help = format!(
        "{help}\ntriai <search|references|calls|trace|impact> --all-pages --json JSON  (merged items)\ntriai query --all-pages --json JSON    (select, source_symbols or document_relations, merged rows)\ntriai explain --all-pages --json JSON  (replay, verified Honey JSON)\nStart without a cursor. --all-pages follows continuations on one connection."
    );
    #[cfg(any(target_os = "linux", target_os = "macos", windows))]
    return format!("{help}\ntriai mcp --desktop WORKSPACE\ntriai <tool> --desktop WORKSPACE --json JSON");
    #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
    help
}

fn run_tool(op: &str, mut args: impl Iterator<Item = std::ffi::OsString>) -> ExitCode {
    let invalid = ClientError::Tool(triai_daemon::protocol::Error::BadQuery);
    let result = (|| {
        let flag = args.next().ok_or(invalid)?;
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        let (desktop, flag) = if flag == "--desktop" {
            let id = args.next().and_then(|s| s.into_string().ok())
                .filter(|id| local::desktop_workspace(id)).ok_or(invalid)?;
            (Some(id), args.next().ok_or(invalid)?)
        } else { (None, flag) };
        let collect = flag == "--all-pages";
        let flag = if collect {
            if op == "context" {
                return Err(invalid);
            }
            args.next().ok_or(invalid)?
        } else { flag };
        let (Some(payload), None) = (args.next(), args.next()) else {
            return Err(invalid);
        };
        if flag != "--json" {
            return Err(invalid);
        }
        let json: serde_json::Value = serde_json::from_str(payload.to_str().ok_or(invalid)?).map_err(|_| invalid)?;
        // No invocation inherits a previous process's live session. Only
        // the page collector may add a cursor it just received on this peer.
        if json.get("cursor").is_some() || json["request"].get("cursor").is_some() {
            return Err(invalid);
        }
        #[cfg(any(target_os = "linux", target_os = "macos", windows))]
        let mut io = if let Some(id) = desktop {
            if !json.is_object() || (op != "context" || json.get("workspace").is_some())
                && json["workspace"].as_str() != Some(&id) {
                return Err(invalid);
            }
            let (connection, context) = local::connect_desktop_context(&id)?;
            if op == "context" && json.as_object().is_some_and(|fields| {
                fields.keys().all(|key| key == "workspace")
            }) {
                return Ok(context.to_string());
            }
            local::Local(Some(connection))
        } else { local::Local::default() };
        #[cfg(not(any(target_os = "linux", target_os = "macos", windows)))]
        let mut io = local::Local::default();
        if collect {
            local::collect_pages(&mut io, op, json)
        } else {
            local::dispatch(&mut io, op, json).map(|out| out.to_string())
        }
    })();
    match result {
        Ok(value) => {
            println!("{value}");
            ExitCode::SUCCESS
        }
        Err(err) => {
            eprintln!("{}", err.code());
            ExitCode::from(err.exit_code())
        }
    }
}

fn main() -> ExitCode {
    let mut args = std::env::args_os().skip(1);
    let command = args.next();
    #[cfg(target_os = "linux")]
    if command.as_deref() == Some(std::ffi::OsStr::new("tui")) {
        return tui::run(args);
    }
    if command.as_deref() == Some(std::ffi::OsStr::new("mcp")) {
        let result = match (args.next(), args.next(), args.next()) {
            (None, None, None) => mcp::run(),
            (Some(flag), Some(path), None) if flag == "--catalog" && std::path::Path::new(&path).is_absolute() =>
                mcp::run_catalog(std::path::Path::new(&path)),
            #[cfg(any(target_os = "linux", target_os = "macos", windows))]
            (Some(flag), Some(id), None) if flag == "--desktop"
                && id.to_str().is_some_and(local::desktop_workspace)
                && std::env::var_os("TRIAI_STORE").is_none() =>
                mcp::run_desktop(id.into_string().expect("validated workspace")),
            _ => {
                eprintln!("BAD_QUERY");
                return ExitCode::from(2);
            }
        };
        return match result {
            Ok(()) => ExitCode::SUCCESS,
            Err(()) => {
                eprintln!("MCP_TRANSPORT_ERROR");
                ExitCode::FAILURE
            }
        };
    }
    if let Some(op) = command
        .as_ref()
        .and_then(|s| s.to_str())
        .filter(|op| TOOLS.contains(op))
    {
        return run_tool(op, args);
    }
    if command.as_deref() == Some(std::ffi::OsStr::new("offline")) {
        let params = args
            .map(|a| a.into_string().map_err(|_| String::from("BAD_QUERY")))
            .collect::<Result<Vec<_>, _>>();
        return match params.and_then(|args| offline::run(&args)) {
            Ok(result) => {
                println!("{result}");
                ExitCode::SUCCESS
            }
            Err(error) => {
                eprintln!("{error}");
                ExitCode::FAILURE
            }
        };
    }
    match (command.as_deref().and_then(|s| s.to_str()), args.next()) {
        (Some("version" | "--version" | "-V"), None) => println!(
            "triAI {} ({})",
            env!("CARGO_PKG_VERSION"),
            env!("TRIAI_REVISION")
        ),
        (Some("self-check"), None) => match check_catalog(SIGNATURES) {
            Ok((n, m)) => println!("OK: {n} predicates, {m} column positions"),
            Err(error) => {
                eprintln!("catalog: {error}");
                return ExitCode::FAILURE;
            }
        },
        (Some("--help" | "-h"), None) => println!("{}", usage()),
        _ => {
            eprintln!("{}", usage());
            return ExitCode::from(2);
        }
    }
    ExitCode::SUCCESS
}
