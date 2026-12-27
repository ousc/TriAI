use super::{decimal, shape, text};
use serde_json::Value;

pub(super) fn valid(op: &str, args: &Value, out: &Value) -> bool {
    let endpoint = if args["direction"] == "incoming" {
        "callee"
    } else {
        "caller"
    };
    out["items"].as_array().is_some_and(|items| {
        items.iter().all(|item| {
            if !text(&item["honey_id"]) {
                return false;
            }
            if op == "references" {
                return shape(item, 2) && decimal(&item["reference"]);
            }
            decimal(&item["caller"])
                && decimal(&item["callee"])
                && item[endpoint] == args["symbol"]
                && if args["scope"] == "direct" {
                    shape(item, 4) && decimal(&item["site"])
                } else {
                    shape(item, 3) && item.get("site").is_none()
                }
        })
    })
}

#[test]
fn preserve_distinct_sites_but_never_attach_one_to_reachability() {
    use serde_json::json;
    let args = json!({"symbol":"7","direction":"outgoing","scope":"direct"});
    let mut out = json!({"items":[{"caller":"7","callee":"9","site":"1","honey_id":"a"},
        {"caller":"7","callee":"9","site":"2","honey_id":"b"}]});
    assert!(valid("calls", &args, &out));
    let mut reversed = args.clone();
    reversed["direction"] = json!("incoming");
    assert!(!valid("calls", &reversed, &out));
    let reach = json!({"symbol":"7","direction":"outgoing","scope":"reachable"});
    assert!(!valid("calls", &reach, &out));
    out["items"] = json!([{"caller":"7","callee":"9","honey_id":"path"}]);
    assert!(valid("calls", &reach, &out));
    assert!(!valid("calls", &args, &out));
}
