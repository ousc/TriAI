use super::{BAD, ClientError, decimal, evidence::Boundary, shape, text};
use serde_json::Value;
use std::collections::BTreeSet;

// Numeric ordering over arbitrary precision decimal strings. The trace
// reader appends the R82 stream after the R81 stream, not interleaved.
fn key(item:&Value) -> Option<(&str,(usize,&str),(usize,&str))> {
    if let Some(usage) = item.get("old_use") {
        let raw = usage.as_str()?;
        return Some(("R53",(raw.len(),raw),(0,"")));
    }
    let write = item["write"].as_str()?;
    let object = item["object"].as_str()?;
    Some((item["relation"].as_str()?,(write.len(),write),(object.len(),object)))
}

impl Boundary {
    pub fn advance_changes(previous: Option<Self>, out:&Value) -> Result<Option<Self>,ClientError> {
        let items = out["items"].as_array().ok_or(BAD)?;
        let mut endpoints = match previous {
            None => BTreeSet::new(),
            Some(Self::Changes { last, coverage, endpoints }) => {
                if coverage != out["coverage"]
                    || key(&last).ok_or(BAD)? >= key(items.first().ok_or(BAD)?).ok_or(BAD)?
                { return Err(BAD); }
                endpoints
            }
            _ => return Err(BAD),
        };
        // A pair reported on an earlier page as causal must never return
        // later as missing, even when the relation changes between pages.
        for item in items {
            if item.get("relation").is_some() && !endpoints.insert((
                item["write"].as_str().ok_or(BAD)?.to_owned(),
                item["object"].as_str().ok_or(BAD)?.to_owned(),
            )) { return Err(BAD); }
        }
        Ok(if out["next_cursor"].is_string() {
            Some(Self::Changes { last:items.last().ok_or(BAD)?.clone(),
                coverage:out["coverage"].clone(), endpoints })
        } else { None })
    }
}

pub(super) fn valid(op: &str, out: &Value) -> bool {
    let mut seen = BTreeSet::new();
    out["items"].as_array().is_some_and(|items| {
        if items.is_empty() && out["next_cursor"].is_string() { return false; }
        if items.windows(2).any(|pair| key(&pair[0]) >= key(&pair[1])) { return false; }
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
