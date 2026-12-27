use std::process::Command;
fn cli(args: &[&str]) -> std::process::Output {
    Command::new(env!("CARGO_BIN_EXE_triai"))
        .current_dir(std::env::temp_dir())
        .args(args)
        .output()
        .unwrap()
}
#[test]
fn offline_checks_run_outside_checkout() {
    let check = cli(&["self-check"]);
    assert!(check.status.success());
    assert!(
        String::from_utf8(check.stdout)
            .unwrap()
            .contains("162 predicates, 425 column positions")
    );
}
#[test]
fn version_includes_revision() {
    let output = cli(&["version"]);
    assert!(output.status.success());
    assert!(
        String::from_utf8(output.stdout)
            .unwrap()
            .contains(env!("TRIAI_REVISION"))
    );
}
#[test]
fn rejects_bad_input() {
    for args in [&["unsupported"][..], &["version", "unexpected"]] {
        let output = cli(args);
        assert_eq!(output.status.code(), Some(2));
        assert!(output.stdout.is_empty());
    }
}

#[test]
fn read_only_queries_and_honey_round_trip() {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../fixtures/packages/minimal.json"
    );
    let ask = cli(&[
        "offline",
        "ask",
        path,
        "demo",
        r#"["absent",["atom","R68",0,0,2]]"#,
    ]);
    assert!(ask.status.success());
    assert_eq!(ask.stdout, b"true\n");
    let select = cli(&["offline", "select", path, "demo", "R46", "[0,1,null]"]);
    assert_eq!(select.stdout, b"[[0,1,0]]\n");
    let miss = cli(&["offline", "ask", path, "other", "invalid"]);
    assert!(!miss.status.success());
    assert_eq!(miss.stderr, b"NO_RELEASE\n");
    let out = cli(&["offline", "explain", path, "demo", "R69", "[0,1,2]"]);
    assert!(out.status.success());
    let h = triai_core::honey::Honey::decode(&out.stdout).unwrap();
    assert!(!h.replay(10000).unwrap());
}

#[test]
fn online_arguments_never_fall_back_to_files() {
    for args in [
        vec!["context", "--json", "{"],
        vec!["search", "--json", "{}"],
        vec!["context", "--json", r#"{"authorized":true}"#],
        vec!["context", "--json", "{}", "extra"],
    ] {
        let output = cli(&args);
        assert_eq!(output.status.code(), Some(2));
        assert_eq!(output.stderr, b"BAD_QUERY\n");
        assert!(output.stdout.is_empty());
    }
    let output = Command::new(env!("CARGO_BIN_EXE_triai"))
        .env_remove("TRIAI_STORE")
        .args(["context", "--json", "{}"])
        .output()
        .unwrap();
    assert_eq!(output.status.code(), Some(3));
    assert_eq!(output.stderr, b"UNAVAILABLE\n");
    assert!(output.stdout.is_empty());
}

#[cfg(any(target_os = "linux", target_os = "macos"))]
mod support;
#[cfg(any(target_os = "linux", target_os = "macos"))]
#[test]
fn all_eight_tools_share_structured_responses_and_exit_codes() {
    use serde_json::{Value, json};
    use triai_daemon::protocol::{Error, Response};
    let mut pairs: Vec<Value> =
        serde_json::from_str(include_str!("../../../integrations/v1/requests.json")).unwrap();
    pairs[1]["request"]["params"]["arguments"]["text"] = json!("发布 请求");
    let mut expected = pairs.clone().into_iter();
    let endpoint = support::Endpoint::serve(pairs.len() + 1, move |request| {
        let Some(pair) = expected.next() else {
            return Response::Failure {
                id: request.id,
                error: Error::NoRelease,
            };
        };
        let params = &pair["request"]["params"];
        assert_eq!(params["name"], format!("triai_{}", request.op));
        assert_eq!(request.args, params["arguments"]);
        Response::Success {
            id: request.id,
            result: pair["expected"].clone(),
        }
    });
    let invoke = |op: &str, json: &str| {
        Command::new(env!("CARGO_BIN_EXE_triai"))
            .env("TRIAI_STORE", &endpoint.root)
            .args([op, "--json", json])
            .output()
            .unwrap()
    };
    for pair in pairs {
        let params = &pair["request"]["params"];
        let output = invoke(
            &params["name"].as_str().unwrap()[6..],
            &params["arguments"].to_string(),
        );
        assert!(output.status.success(), "{:?}", output.stderr);
        assert!(output.stderr.is_empty());
        assert_eq!(
            serde_json::from_slice::<Value>(&output.stdout).unwrap(),
            pair["expected"]
        );
    }
    let missing = invoke("context", r#"{"release":"missing"}"#);
    assert_eq!(missing.status.code(), Some(1));
    assert_eq!(missing.stderr, b"NO_RELEASE\n");
    assert!(missing.stdout.is_empty());
    endpoint.finish();
}
