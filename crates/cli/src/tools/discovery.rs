use super::{decimal, shape, text};
use serde_json::Value;

pub(super) fn valid(op: &str, args: &Value, out: &Value) -> bool {
    if op == "context" {
        return out["rule_version"] == "triai/1"
            && ["targets", "snapshots", "changes"].iter().all(|k| {
                out[*k]
                    .as_array()
                    .is_some_and(|ids| ids.iter().all(decimal))
            });
    }
    out["items"].as_array().is_some_and(|items| {
        items.iter().all(|hit| {
            shape(hit, 5)
                && decimal(&hit["entity"])
                && text(&hit["kind"])
                && text(&hit["label"])
                && hit["score"].as_f64().is_some_and(f64::is_finite)
                && matches!(
                    hit["source"].as_str(),
                    Some("exact" | "text" | "vector" | "hybrid")
                )
                && (args["mode"] == "hybrid" || hit["source"] == args["mode"])
        })
    })
}

#[cfg(test)]
mod tests {
    use super::super::{
        tests::{Stub, session},
        *,
    };
    use serde_json::json;

    #[test]
    fn resolve_head_only_once_and_dont_choose_between_workspaces() {
        let mut tools = session();
        let mut stub = Stub(
            vec![],
            json!({"workspace":"fixture","release":"old","rule_version":"triai/1","targets":[],"snapshots":[],"changes":[]}),
        );
        tools.call(&mut stub, "context", json!({})).unwrap();
        tools.call(&mut stub, "context", json!({})).unwrap();
        assert_eq!(stub.0[0].1, json!({"workspace":"fixture"}));
        assert_eq!(stub.0[1].1["release"], "old");
        stub.1["release"] = json!("head");
        assert_eq!(tools.call(&mut stub, "context", json!({})), Err(BAD));
        tools
            .grants
            .insert("other".into(), BTreeSet::from([Permission::Read]));
        assert!(tools.call(&mut stub, "context", json!({})).is_err());
        assert_eq!(stub.0.len(), 3);
    }

    #[test]
    fn source_must_match_the_selected_channel() {
        for mode in ["exact", "text", "vector", "hybrid"] {
            let args = json!({"mode":mode});
            let mut out = json!({"items":[{"entity":"123","kind":"fn","label":"发出","score":0.8,"source":mode}]});
            assert!(super::valid("search", &args, &out));
            out["items"][0]["source"] = json!("missing");
            assert!(!super::valid("search", &args, &out));
        }
    }
}
