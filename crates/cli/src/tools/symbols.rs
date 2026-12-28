use super::{BAD, ClientError, decimal, evidence::Boundary, shape, text};
use serde_json::Value;

// The reader scans sites first, then the opposite endpoint. One endpoint
// is constant by direction; reachability has no site. Compare decimals
// without narrowing potentially large cross-language identity numbers.
fn key(item: &Value) -> Option<Vec<(usize,&str)>> {
    let fields: &[&str] = if item.get("reference").is_some() {
        &["reference"]
    } else if item.get("site").is_some() {
        &["site","caller","callee"]
    } else {
        &["caller","callee"]
    };
    fields.iter().map(|&field| {
        let raw = item[field].as_str()?;
        decimal(&item[field]).then_some((raw.len(),raw))
    }).collect()
}

impl Boundary {
    /// Called after validation of each page, on the peer that issued the
    /// original cursor. Coverage describes extraction, independent of paging.
    pub fn advance_symbols(previous: Option<Self>, out:&Value) -> Result<Option<Self>,ClientError> {
        let items = out["items"].as_array().ok_or(BAD)?;
        if let Some(previous) = previous {
            let Self::Symbols { last,coverage } = previous else { return Err(BAD) };
            if coverage != out["coverage"]
                || key(&last).ok_or(BAD)? >= key(items.first().ok_or(BAD)?).ok_or(BAD)?
            { return Err(BAD); }
        }
        Ok(if out["next_cursor"].is_string() {
            Some(Self::Symbols { last:items.last().ok_or(BAD)?.clone(),coverage:out["coverage"].clone() })
        } else { None })
    }
}

pub(super) fn valid(op: &str, args: &Value, out: &Value) -> bool {
    let endpoint = if args["direction"] == "incoming" {
        "callee"
    } else {
        "caller"
    };
    out["items"].as_array().is_some_and(|items| {
        if items.is_empty() && (out["next_cursor"].is_string() || args.get("cursor").is_some()) {
            return false;
        }
        let mut last = None;
        items.iter().all(|item| {
            if !text(&item["honey_id"]) {
                return false;
            }
            let Some(current) = key(item) else { return false };
            if last.as_ref().is_some_and(|prev| prev >= &current) { return false; }
            last = Some(current);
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
