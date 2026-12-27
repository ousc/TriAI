use std::{
    env,
    path::Path,
    process::{Command, ExitCode},
};

fn run(program: &str, args: &[&str]) -> bool {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).parent().unwrap();
    match Command::new(program).current_dir(root).args(args).status() {
        Ok(status) => status.success(),
        Err(error) => {
            eprintln!("Could not start {program}: {error}");
            false
        }
    }
}

fn main() -> ExitCode {
    let mut args = env::args().skip(1);
    let ok = match (args.next().as_deref(), args.next()) {
        (Some("test"), None) => run(
            &env::var("CARGO").unwrap_or_else(|_| "cargo".into()),
            &["test", "--workspace", "--locked"],
        ),
        (Some("check-rules"), None) => {
            let default = if cfg!(windows) { "python" } else { "python3" };
            let python = env::var("PYTHON").unwrap_or_else(|_| default.into());
            run(&python, &["-B", "tools/rules/compile_plan.py"])
                && run(&python, &["-B", "tools/rules/test_plan.py"])
        }
        _ => {
            eprintln!("Usage: cargo run --locked -p xtask -- <test|check-rules>");
            return ExitCode::from(2);
        }
    };
    if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    }
}
