use super::{BAD, ClientError, Error, Exchange, Plan, Tools, decimal, page, shape, text};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use triai_core::honey::Honey;

fn tuple_key(row: &Value) -> Option<Vec<(usize, &str)>> {
    row.as_array()?
        .iter()
        .map(|arg| {
            let s = arg.as_str()?;
            decimal(arg).then_some((s.len(), s))
        })
        .collect()
}
pub(super) fn valid(op: &str, args: &Value, out: &Value, plan: &Plan) -> bool {
    let r = &out["result"];
    if op == "query" {
        let q = &args["request"];
        if r["op"] != q["op"] {
            return false;
        }
        if r["op"] == "ask" {
            return shape(r, 2) && r["member"].is_boolean();
        }
        let Some(rows) = r["rows"].as_array() else {
            return false;
        };
        let Some(pattern) = q["args"].as_array() else {
            return false;
        };
        if !shape(r, 3) || !page(q, r) || rows.len() > q["limit"].as_u64().unwrap_or(100) as usize {
            return false;
        }
        let mut previous = None;
        for row in rows {
            let Some(key) = tuple_key(row) else {
                return false;
            };
            if key.len() != pattern.len()
                || pattern
                    .iter()
                    .enumerate()
                    .any(|(i, v)| !v.is_null() && row[i] != *v)
                || previous.as_ref().is_some_and(|prev| prev >= &key)
            {
                return false;
            }
            previous = Some(key);
        }
        return true;
    }
    let subject = &args["subject"];
    if out["rule_version"] != "triai/1"
        || r["view"] != args["view"]
        || !text(&r["honey_id"])
        || subject
            .get("honey_id")
            .is_some_and(|id| id != &r["honey_id"])
    {
        return false;
    }
    if r["view"] == "summary" {
        let Some(relation) = r["relation"].as_str() else {
            return false;
        };
        return shape(r, 5)
            && r["member"].is_boolean()
            && relation.len() == 3
            && relation.starts_with('R')
            && ("R01"..="R85").contains(&relation)
            && tuple_key(&r["args"]).is_some_and(|k| plan.arity(relation) == Some(k.len()))
            && (subject.get("relation").is_none()
                || (subject["relation"] == r["relation"] && subject["args"] == r["args"]));
    }
    shape(r, 5)
        && page(args, r)
        && r["part"]
            .as_u64()
            .is_some_and(|n| (n == 0) == args.get("cursor").is_none())
        && r["bytes_base64"]
            .as_str()
            .is_some_and(|s| !s.is_empty() && STANDARD.decode(s).is_ok())
}

impl Tools {
    /// No partial archive escapes. Resolve the precise atom first, then check
    /// transfer identity, ordinal, size, digest, recomputed member and R80 quotes.
    pub fn verified_replay(
        &mut self,
        connection: &mut impl Exchange,
        mut args: Value,
        limit: usize,
        budget: usize,
    ) -> Result<Honey, ClientError> {
        if args["view"] != "replay" || args.get("cursor").is_some() {
            return Err(ClientError::Tool(Error::BadQuery));
        }
        args["view"] = json!("summary");
        let answer = self.call(connection, "explain", args.clone())?;
        let summary = &answer["result"];
        args["view"] = json!("replay");
        args["subject"] = json!({"honey_id":summary["honey_id"]});
        let mut bytes = vec![];
        for part in 0_u64.. {
            let response = self.call(connection, "explain", args.clone())?;
            let block = &response["result"];
            if block["part"] != part {
                return Err(BAD);
            }
            let data = STANDARD
                .decode(block["bytes_base64"].as_str().ok_or(BAD)?)
                .map_err(|_| BAD)?;
            if data.len() > limit.saturating_sub(bytes.len()) {
                return Err(ClientError::Tool(Error::Busy));
            }
            bytes.extend(data);
            if block["next_cursor"].is_null() {
                break;
            }
            args["cursor"] = block["next_cursor"].clone();
        }
        let mismatch = ClientError::Protocol(Error::ReplayMismatch);
        let honey = Honey::decode(&bytes).map_err(|_| mismatch)?;
        let p = honey.projection();
        let numeric = p.args.iter().map(ToString::to_string).collect::<Vec<_>>();
        if answer["release"] != p.release
            || summary["relation"] != p.rule
            || summary["args"] != json!(numeric)
            || summary["member"] != honey.replay(budget).map_err(|_| mismatch)?
        {
            return Err(mismatch);
        }
        Ok(honey)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::tools::{Permission, tests::session};
    use std::collections::VecDeque;
    use triai_core::{honey, package::Package};

    #[test]
    fn natural_order_wildcards_and_fixed_slots() {
        let p = Plan::embedded().unwrap();
        let args = json!({"request":{"op":"select","args":[null,null,"18446744073709551616"]}});
        let mut out = json!({"result":{"op":"select","rows":[["2","1","18446744073709551616"],["10","0","18446744073709551616"]],"next_cursor":null}});
        assert!(valid("query", &args, &out, &p));
        out["result"]["rows"][0][0] = json!("11");
        assert!(!valid("query", &args, &out, &p));
        out["result"]["rows"][0][0] = json!("1");
        out["result"]["rows"][0][2] = json!("18446744073709551617");
        assert!(!valid("query", &args, &out, &p));
    }

    struct Stream(VecDeque<Value>);
    impl Exchange for Stream {
        fn send(&mut self, op: &str, _: Value) -> Result<Value, ClientError> {
            assert_eq!(op, "explain");
            let result = self
                .0
                .pop_front()
                .ok_or(ClientError::Tool(Error::Forbidden))?;
            Ok(
                json!({"workspace":"fixture","release":"demo","rule_version":"triai/1","result":result}),
            )
        }
    }

    #[test]
    fn negative_atom_replays_only_after_all_authorized_chunks() {
        let pkg =
            Package::parse(include_bytes!("../../../../fixtures/packages/minimal.json")).unwrap();
        let bytes = honey::explain(&pkg, "R01", &[0.into(), 0.into(), 1.into()], 10000)
            .unwrap()
            .encode()
            .unwrap();
        let (a, b) = bytes.split_at(bytes.len() / 2);
        let summary = json!({"view":"summary","honey_id":"h","member":false,"relation":"R01","args":["0","0","1"]});
        let first = json!({"view":"replay","honey_id":"h","part":0,"bytes_base64":STANDARD.encode(a),"next_cursor":"second"});
        let last = json!({"view":"replay","honey_id":"h","part":1,"bytes_base64":STANDARD.encode(b),"next_cursor":null});
        let args = json!({"workspace":"fixture","release":"demo","subject":{"honey_id":"h"},"view":"replay"});
        let mut tools = session();
        tools
            .grants
            .get_mut("fixture")
            .unwrap()
            .insert(Permission::Replay);
        let mut stream = Stream(VecDeque::from([
            summary.clone(),
            first.clone(),
            last.clone(),
        ]));
        let honey = tools
            .verified_replay(&mut stream, args.clone(), 65536, 10000)
            .unwrap();
        assert!(!honey.projection().member);
        let mut denied = Stream(VecDeque::from([summary.clone(), first]));
        assert!(matches!(
            tools.verified_replay(&mut denied, args.clone(), 65536, 10000),
            Err(ClientError::Tool(Error::Forbidden))
        ));
        let mut missing = Stream(VecDeque::from([summary, last]));
        assert!(matches!(
            tools.verified_replay(&mut missing, args, 65536, 10000),
            Err(BAD)
        ));
    }
}
