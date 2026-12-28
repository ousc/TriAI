//! Read-only names from a pinned repository tree. The launcher chooses the
//! commit. A WebView may only select a relative path within that release.
use super::{Error, Operation, Reply, Request, Response, Value};
use std::collections::BTreeSet;

fn name(s: &str) -> bool {
    (1..=255).contains(&s.len())
        && !matches!(s, "." | "..")
        && !s.chars().any(|ch| ch.is_control() || matches!(ch, '/' | '\\' | ':'))
}

fn path(s: &str) -> bool {
    s.is_empty() || (s.len() <= 4096 && s.split('/').all(name))
}

fn hex(s: &str) -> bool {
    s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
}

fn cursor(value: &Value) -> bool {
    value.is_null() || value.as_str().is_some_and(|s| s.len() == 64 && hex(s))
}

pub(super) fn parse(frame: &Value, workspace: &str, repository: &str) -> Reply<Operation> {
    let req: Request = serde_json::from_value(frame.clone()).map_err(|_| "BAD_FRAME")?;
    if req.op != "list_directory" || !req.valid_id()
        || !req.id.strip_prefix("directory-").is_some_and(crate::policy::request_id)
    {
        return Err("BAD_FRAME");
    }
    let args = req.args.as_object().ok_or("BAD_FRAME")?;
    if req.args["workspace"] != workspace || req.args["repository"] != repository {
        return Err("FORBIDDEN");
    }
    if args.len() != 5
        || !req.args["release"].as_str().is_some_and(|s| !s.trim().is_empty() && !s.chars().any(char::is_control))
        || !req.args["path"].as_str().is_some_and(path)
        || !args.get("cursor").is_some_and(cursor)
    {
        return Err("BAD_FRAME");
    }
    Ok(Operation::Directory(req))
}

fn valid_page(req: &Request, result: &Value) -> bool {
    let Some(items) = result["entries"].as_array() else { return false };
    if result.as_object().is_none_or(|m| m.len() != 7)
        || ["workspace", "repository", "release", "path"].iter().any(|&k| result[k] != req.args[k])
        || !result["commit"].as_str().is_some_and(|s| matches!(s.len(), 40 | 64) && hex(s))
        || !result.get("next").is_some_and(cursor)
        || items.len() > 64
        || (!result["next"].is_null() && (items.is_empty() || result["next"] == req.args["cursor"]))
    {
        return false;
    }
    let mut names = BTreeSet::new();
    for item in items {
        let Some(filename) = item["name"].as_str() else { return false };
        if item.as_object().is_none_or(|m| m.len() != 2)
            || !item["directory"].is_boolean() || !name(filename) || !names.insert(filename)
        {
            return false;
        }
    }
    true
}

pub(super) fn output(req: &Request, reply: Result<Value, Error>) -> Result<Response, Error> {
    let id = req.id.clone();
    match reply {
        Ok(result) if valid_page(req, &result) => Ok(Response::Success { id, result }),
        Ok(_) => Err(Error::BadFrame),
        Err(e @ (Error::BadFrame | Error::BadProtocol)) => Err(e),
        Err(error) => Ok(Response::Failure { id, error }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use super::super::{Binding, Repositories};
    use serde_json::json;

    fn frame() -> Value {
        json!({"id":"directory-1","op":"list_directory","args":{
            "workspace":"w","repository":"r","release":"a","path":"","cursor":null
        }})
    }

    fn page() -> Value {
        json!({"workspace":"w","repository":"r","release":"a","path":"","commit":"f".repeat(40),
            "entries":[{"name":"src","directory":true},{"name":"保留 空格.md","directory":false}],"next":null})
    }

    #[test]
    fn directory_scope_is_independent_and_retires_with_the_reader() {
        let grant = Some(("w", "g"));
        for (source, directory) in [(false,false), (true,false), (false,true), (true,true)] {
            let session = Repositories {
                #[cfg(installed_bootstrap)]
                portable: std::sync::OnceLock::new(),
                binding: Some(Binding {
                    workspace: "w".into(), generation: "g".into(), repository: "r".into(),
                    source, directory, publications: false,
                }),
                retired: std::sync::atomic::AtomicBool::new(false),
                #[cfg(any(target_os = "linux", target_os = "macos"))]
                port: None,
            };
            assert_eq!(session.directory_enabled(grant), directory);
            assert_eq!(session.source_enabled(grant), source);
            for wrong in [None, Some(("w","other")), Some(("else","g"))] {
                assert!(!session.directory_enabled(wrong));
            }
            if directory {
                let req: Request = serde_json::from_value(frame()).unwrap();
                let denied = session.finish_directory(output(&req, Err(Error::Forbidden))).unwrap();
                assert_eq!(serde_json::to_value(denied).unwrap(), json!({"id":"directory-1","error":"FORBIDDEN"}));
                assert!(session.directory_enabled(grant));
                assert_eq!(session.source_enabled(grant), source);
                assert!(matches!(session.finish_directory(output(&req, Ok(page()))), Ok(Response::Success { .. })));
                if source {
                    session.finish_directory(output(&req, Err(Error::Unauthorized))).unwrap();
                } else {
                    assert!(matches!(session.finish_directory(Err(Error::BadFrame)), Err("UNAVAILABLE")));
                }
            } else {
                session.disconnect();
            }
            assert!(session.granted(grant).is_none());
            assert!(!session.directory_enabled(grant));
        }
    }

    #[test]
    fn selectors_are_relative_and_never_choose_a_commit_or_source() {
        let f = frame();
        assert!(matches!(parse(&f, "w", "r"), Ok(Operation::Directory(_))));
        assert!(!crate::policy::allows_operation("list_directory"));
        assert!(super::super::parse(&f, "w", "r").is_err());
        assert!(super::super::parse_task(&f, "w", "r").is_err());
        assert!(super::super::source::parse(&f, "w", "r").is_err());
        assert!(matches!(parse(&f, "else", "r"), Err("FORBIDDEN")));
        assert!(matches!(parse(&f, "w", "other"), Err("FORBIDDEN")));
        let mut valid = f.clone();
        valid["id"] = json!(format!("directory-{}", "9".repeat(118)));
        valid["args"]["cursor"] = json!("f".repeat(64));
        valid["args"]["path"] = json!("src/目录/.gitignore");
        assert!(parse(&valid, "w", "r").is_ok());
        let too_long = format!("directory-{}", "9".repeat(119));
        for id in ["source-1","directory-","directory-0","directory-01","directory-+1","directory-１",
            too_long.as_str()] {
            valid["id"] = json!(id);
            assert!(parse(&valid, "w", "r").is_err());
        }
        for s in ["/a","a/","a//b",".","a/../b","a/./b","a\\b","C:tmp","a\0b","a\nb"] {
            assert!(!path(s));
        }
        assert!(path(&"中".repeat(85)));
        assert!(!path(&"中".repeat(86)));
        let limit = format!("{}x", "ab/".repeat(1365));
        assert!(path(&limit));
        assert!(!path(&(limit + "x")));
        for (key, value) in [
            ("cursor",json!(1)), ("cursor",json!("F".repeat(64))), ("cursor",json!("f".repeat(63))),
            ("path",json!("../")), ("release",json!(" ")), ("release",json!("a\n")),
            ("commit",json!("f".repeat(40))), ("honey_id",json!("h")),
        ] {
            let mut invalid = f.clone();
            invalid["args"][key] = value;
            assert!(parse(&invalid, "w", "r").is_err());
        }
        let mut missing = f;
        missing["args"].as_object_mut().unwrap().remove("cursor");
        missing["args"]["extra"] = Value::Null;
        assert!(parse(&missing, "w", "r").is_err());
    }

    #[test]
    fn page_metadata_is_bound_and_file_contents_never_cross() {
        let mut req: Request = serde_json::from_value(frame()).unwrap();
        let ok = page();
        assert!(matches!(output(&req, Ok(ok.clone())), Ok(Response::Success { .. })));
        assert!(matches!(output(&req, Err(Error::BadCursor)),
            Ok(Response::Failure {error: Error::BadCursor, ..})));
        for key in ["workspace","repository","release","path","commit","next","chunk"] {
            let mut bad = ok.clone();
            bad[key] = json!("other");
            assert!(matches!(output(&req, Ok(bad)), Err(Error::BadFrame)));
        }
        for row in [
            json!({"name":"../x","directory":false}), json!({"name":"src","directory":false}),
            json!({"name":"x","directory":1}), json!({"name":"x","directory":false,"content":"bytes"}),
        ] {
            let mut bad = ok.clone();
            bad["entries"][1] = row;
            assert!(!valid_page(&req, &bad));
        }
        let mut full = ok;
        full["commit"] = json!("d".repeat(64));
        full["next"] = json!("e".repeat(64));
        full["entries"] = Value::Array((0..64).map(|i| json!({"name": i.to_string(),"directory":false})).collect());
        assert!(valid_page(&req, &full));
        full["entries"].as_array_mut().unwrap().push(json!({"name":"extra","directory":false}));
        assert!(!valid_page(&req, &full));
        full["entries"] = json!([]);
        assert!(!valid_page(&req, &full));
        full["entries"] = page()["entries"].clone();
        req.args["cursor"] = full["next"].clone();
        assert!(!valid_page(&req, &full));
    }
}
