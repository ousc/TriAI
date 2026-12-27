use super::{decimal, shape, text};
use serde_json::Value;
use std::collections::BTreeSet;

pub(super) fn valid(op: &str, out: &Value) -> bool {
    let mut seen = BTreeSet::new();
    out["items"].as_array().is_some_and(|items| {
        items.iter().all(|item| {
            if !text(&item["honey_id"]) {
                return false;
            }
            if op == "impact" {
                return shape(item, 2) && decimal(&item["old_use"]);
            }
            shape(item, 4)
                && decimal(&item["write"])
                && decimal(&item["object"])
                && matches!(item["relation"].as_str(), Some("R81" | "R82"))
                && seen.insert((
                    item["write"].as_str().unwrap(),
                    item["object"].as_str().unwrap(),
                ))
        })
    })
}

#[test]
fn a_single_endpoint_pair_cannot_be_both_linked_and_missing() {
    use serde_json::json;
    let mut out = json!({"items":[{"write":"2","object":"5","relation":"R81","honey_id":"a"},
        {"write":"3","object":"5","relation":"R82","honey_id":"b"}]});
    assert!(valid("trace", &out));
    out["items"][1]["write"] = json!("2");
    assert!(!valid("trace", &out));
    assert!(!valid("impact", &out));
}
