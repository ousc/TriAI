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
        "Usage: triai <version|self-check|mcp|offline>\ntriai <{}> --json JSON\nSet TRIAI_STORE to the absolute store directory of the local service.\ntriai offline ask FILE RELEASE JSON\ntriai offline <select|explain> FILE RELEASE RULE ARGS\ntriai offline replay HONEY",
        TOOLS.join("|")
    );
    #[cfg(target_os = "linux")]
    return format!("{help}\ntriai mcp --desktop WORKSPACE\ntriai <tool> --desktop WORKSPACE --json JSON");
    #[cfg(not(target_os = "linux"))]
    help
}

fn run_tool(op: &str, mut args: impl Iterator<Item = std::ffi::OsString>) -> ExitCode {
    let invalid = ClientError::Tool(triai_daemon::protocol::Error::BadQuery);
    let result = (|| {
        let flag = args.next().ok_or(invalid)?;
        #[cfg(target_os = "linux")]
        let (desktop, flag) = if flag == "--desktop" {
            let id = args.next().and_then(|s| s.into_string().ok())
                .filter(|id| local::desktop_workspace(id)).ok_or(invalid)?;
            (Some(id), args.next().ok_or(invalid)?)
        } else { (None, flag) };
        let (Some(payload), None) = (args.next(), args.next()) else {
            return Err(invalid);
        };
        if flag != "--json" {
            return Err(invalid);
        }
        let json: serde_json::Value = serde_json::from_str(payload.to_str().ok_or(invalid)?).map_err(|_| invalid)?;
        #[cfg(target_os = "linux")]
        if let Some(id) = desktop {
            if !json.is_object() || (op != "context" || json.get("workspace").is_some())
                && json["workspace"].as_str() != Some(&id) {
                return Err(invalid);
            }
            return local::dispatch(&mut local::Local(Some(local::connect_desktop(&id)?)), op, json);
        }
        local::dispatch(&mut local::Local::default(), op, json)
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
            #[cfg(target_os = "linux")]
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
