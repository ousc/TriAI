use super::{BAD, ClientError, Error, Exchange, Plan, Tools, decimal, page, shape, text};
use base64::{Engine, engine::general_purpose::STANDARD};
use serde_json::{Value, json};
use std::collections::BTreeSet;
use triai_core::honey::Honey;

const MAX_BYTES: usize = 64 * 1024 * 1024;
const BUSY: ClientError = ClientError::Tool(Error::Busy);

/// A peer may repeat an older token without repeating the immediately
/// preceding one. Bound both the number of turns and the retained token bytes.
#[derive(Default)]
struct Cursors {
    seen: BTreeSet<String>,
    bytes: usize,
}

impl Cursors {
    fn follow(&mut self, token: &Value) -> Result<(), ClientError> {
        let token = token.as_str().ok_or(BAD)?;
        self.bytes = self.bytes.checked_add(token.len()).ok_or(BUSY)?;
        if self.bytes > 8 * 1024 * 1024 || self.seen.len() >= 65_536 {
            return Err(BUSY);
        }
        if !self.seen.insert(token.to_owned()) {
            return Err(BAD);
        }
        Ok(())
    }
}

fn tuple_key(row: &Value) -> Option<Vec<(usize, &str)>> {
    row.as_array()?
        .iter()
        .map(|arg| {
            let s = arg.as_str()?;
            decimal(arg).then_some((s.len(), s))
        })
        .collect()
}

// Source identities can exceed u128. Compare canonical decimal strings by
// length first, and never turn an unresolved candidate into a proven edge.
fn source_id(value: &Value) -> Option<(usize, &str)> {
    let id = value.as_str()?;
    (id.len() <= 128 && decimal(value)).then_some((id.len(), id))
}

// Keep document text and tool arguments out of the MCP projection. Nullable
// target fields must still be present, and form a single evidence location.
fn document_row(row: &Value) -> bool {
    let digest = |v: &Value| v.as_str().is_some_and(|s| {
        s.len() == 64 && s.bytes().all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    });
    let line = |v: &Value| v.as_u64().is_some_and(|n| n > 0);
    let (Some(to), Some(target_line)) = (row.get("to"), row.get("target_line")) else {
        return false;
    };
    shape(row, 8) && digest(&row["from"]) && line(&row["line"]) && digest(&row["trace"])
        && (matches!(row["kind"].as_str(), Some("term" | "reference" | "definition_use" | "binding" | "condition" | "exception"))
            && matches!(row["status"].as_str(), Some("verified" | "candidate" | "ambiguous" | "unknown"))
            || (matches!(row["kind"].as_str(),Some("interface_contract"|"generated_call"|"intrinsic_mapping"|"runtime_binding"|"diagnostic_guard"|"clause_implementation"|"exception_guard"|"api_declaration"|"compiler_option"))
                && (matches!(row["status"].as_str(),Some("static_verified"|"excluded"|"candidate"|"unknown"))
                || (matches!(row["kind"].as_str(),Some("diagnostic_guard"|"clause_implementation"|"exception_guard"|"api_declaration"|"compiler_option"))
                    && matches!(row["status"].as_str(),Some("agent_supported"|"agent_disputed")))) && !to.is_null())
            || (row["kind"]=="list_context"
                && row["status"]=="candidate" && !to.is_null())
            || (row["kind"] == "grammar_placeholder" && to.is_null() && row["status"] == "unknown"))
        && ((digest(to) && line(target_line))
            || (to.is_null() && target_line.is_null() && row["status"] != "verified"))
}

fn indexed_rows(query: &Value, result: &Value) -> bool {
    let Some(rows) = result["rows"].as_array() else { return false };
    if !shape(result, 3) || !page(query, result)
        || rows.len() > query["limit"].as_u64().unwrap_or(10) as usize
        || (rows.is_empty() && (result["next_cursor"].is_string() || query.get("cursor").is_some()))
    {
        return false;
    }
    let mut previous = None;
    for row in rows {
        let Some(site) = source_id(&row["site"]) else { return false };
        if previous.is_some_and(|last| last >= site) { return false; }
        previous = Some(site);
        if query["op"] == "document_relations" {
            if !document_row(row) { return false; }
            continue;
        }
        let Some(candidates) = row["candidates"].as_array() else { return false };
        let Some(truncated) = row["truncated"].as_bool() else { return false };
        if !shape(row, 6) || source_id(&row["reference"]).is_none()
            || row["site"] == row["reference"]
            || !["owner", "target"].iter().all(|key|
                row.get(*key).is_some_and(|v| v.is_null() || source_id(v).is_some()))
            || (!row["target"].is_null() && (row["owner"].is_null() || !candidates.is_empty()))
            || candidates.len() > 32 || (truncated && candidates.len() != 32)
            || candidates.iter().any(|v| source_id(v).is_none())
            || candidates.windows(2).any(|pair| source_id(&pair[0]) >= source_id(&pair[1]))
            || query.get("entity").is_some_and(|id|
                !["site", "reference", "owner", "target"].iter().any(|key| &row[*key] == id)
                && !candidates.contains(id))
        {
            return false;
        }
    }
    true
}

/// Bound to the same connection and exact request as the opaque cursor.
/// No replay bytes are cached on the proxy between calls.
pub enum Boundary {
    Select(Value),
    SourceSite(Value),
    Symbols { last: Value, coverage: Value },
    Changes {
        last: Value,
        coverage: Value,
        endpoints: std::collections::BTreeSet<(String,String)>,
    },
    Replay { id: String, next: u64 },
}
impl Boundary {
    pub fn advance(previous: Option<Self>, out: &Value) -> Result<Option<Self>, ClientError> {
        let result = &out["result"];
        let more = result["next_cursor"].is_string();
        if result["op"] == "select" {
            let rows = result["rows"].as_array().ok_or(BAD)?;
            if let Some(boundary) = previous {
                let Self::Select(last) = boundary else { return Err(BAD) };
                if tuple_key(&last).ok_or(BAD)? >= tuple_key(rows.first().ok_or(BAD)?).ok_or(BAD)? {
                    return Err(BAD);
                }
            }
            if more {
                return Ok(Some(Self::Select(rows.last().ok_or(BAD)?.clone())));
            }
        } else if matches!(result["op"].as_str(), Some("source_symbols" | "document_relations")) {
            let rows = result["rows"].as_array().ok_or(BAD)?;
            if let Some(boundary) = previous {
                let Self::SourceSite(last) = boundary else { return Err(BAD) };
                if source_id(&last).ok_or(BAD)? >= source_id(&rows.first().ok_or(BAD)?["site"]).ok_or(BAD)? {
                    return Err(BAD);
                }
            }
            if more {
                return Ok(Some(Self::SourceSite(rows.last().ok_or(BAD)?["site"].clone())));
            }
        } else if result["view"] == "replay" {
            let id = result["honey_id"].as_str().ok_or(BAD)?;
            let part = result["part"].as_u64().ok_or(BAD)?;
            match previous {
                None if part == 0 => {}
                Some(Self::Replay { id: expected, next }) if expected == id && next == part => {}
                _ => return Err(BAD),
            }
            if more {
                return Ok(Some(Self::Replay { id: id.to_owned(), next: part.checked_add(1).ok_or(BAD)? }));
            }
        } else if previous.is_some() {
            return Err(BAD);
        }
        Ok(None)
    }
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
        if matches!(r["op"].as_str(), Some("source_symbols" | "document_relations")) {
            return indexed_rows(q, r);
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
    /// A one-shot CLI process cannot hand a connection-scoped cursor to a
    /// subsequent invocation. Finish on this peer before writing any output.
    pub fn collect_pages(
        &mut self,
        connection: &mut impl Exchange,
        op: &str,
        mut args: Value,
    ) -> Result<String, ClientError> {
        if args.get("cursor").is_some() {
            return Err(ClientError::Tool(Error::BadQuery));
        }
        if matches!(op, "search" | "references" | "calls" | "trace" | "impact") {
            return self.collect_items(connection, op, args);
        }
        if op == "explain" {
            let honey = self.verified_replay(connection, args, MAX_BYTES, 1_000_000)?;
            let bytes = honey.encode().map_err(|_| BAD)?;
            if bytes.len() > MAX_BYTES { return Err(BUSY); }
            return String::from_utf8(bytes).map_err(|_| BAD);
        }
        if op != "query" || !matches!(args["request"]["op"].as_str(), Some("select" | "source_symbols" | "document_relations"))
            || args["request"].get("cursor").is_some()
        {
            return Err(ClientError::Tool(Error::BadQuery));
        }
        let mut boundary = None;
        let mut cursors = Cursors::default();
        // Buffer encoded rows only, so the size bound also applies when many
        // tiny decimal cells would otherwise accumulate as heap allocations.
        let mut bytes = Vec::new();
        let mut first = true;
        loop {
            let mut answer = self.call(connection, op, args.clone())?;
            boundary = Boundary::advance(boundary, &answer)?;
            if bytes.is_empty() {
                bytes.extend_from_slice(br#"{"workspace":"#);
                serde_json::to_writer(&mut bytes, &answer["workspace"]).map_err(|_| BAD)?;
                bytes.extend_from_slice(br#","release":"#);
                serde_json::to_writer(&mut bytes, &answer["release"]).map_err(|_| BAD)?;
                bytes.extend_from_slice(br#","result":{"op":"#);
                serde_json::to_writer(&mut bytes, &answer["result"]["op"]).map_err(|_| BAD)?;
                bytes.extend_from_slice(br#","next_cursor":null,"rows":["#);
            }
            let page = &mut answer["result"];
            for row in page["rows"].as_array().ok_or(BAD)? {
                if !first { bytes.push(b','); }
                first = false;
                serde_json::to_writer(&mut bytes, row).map_err(|_| BAD)?;
                if bytes.len() > MAX_BYTES - 3 { return Err(BUSY); }
            }
            if boundary.is_none() {
                bytes.extend_from_slice(b"]}}");
                return String::from_utf8(bytes).map_err(|_| BAD);
            }
            cursors.follow(&page["next_cursor"])?;
            args["request"]["cursor"] = page["next_cursor"].take();
        }
    }

    fn collect_items(
        &mut self,
        connection: &mut impl Exchange,
        op: &str,
        mut args: Value,
    ) -> Result<String, ClientError> {
        let mut cursors = Cursors::default();
        let mut bytes = Vec::new();
        let mut coverage = "complete";
        let mut first = true;
        let mut endpoints = BTreeSet::new();
        loop {
            // call validates each page against the original release, workspace,
            // query direction, item shape and limit. Only the cursor changes.
            let mut page = self.call(connection, op, args.clone())?;
            if bytes.is_empty() {
                bytes.extend_from_slice(br#"{"workspace":"#);
                serde_json::to_writer(&mut bytes, &page["workspace"]).map_err(|_| BAD)?;
                bytes.extend_from_slice(br#","release":"#);
                serde_json::to_writer(&mut bytes, &page["release"]).map_err(|_| BAD)?;
                bytes.extend_from_slice(br#","next_cursor":null,"items":["#);
            }
            // Exhausting the stream does not prove complete extraction.
            coverage = match (coverage, page["coverage"].as_str()) {
                ("unknown", _) | (_, Some("unknown")) => "unknown",
                ("partial", _) | (_, Some("partial")) => "partial",
                _ => "complete",
            };
            for item in page["items"].as_array().ok_or(BAD)? {
                // R81/R82 are mutually exclusive, even across page boundaries.
                if op == "trace" && !endpoints.insert((
                    item["write"].as_str().ok_or(BAD)?.to_owned(),
                    item["object"].as_str().ok_or(BAD)?.to_owned(),
                )) {
                    return Err(BAD);
                }
                if !first { bytes.push(b','); }
                first = false;
                serde_json::to_writer(&mut bytes, item).map_err(|_| BAD)?;
                if bytes.len() > MAX_BYTES { return Err(BUSY); }
            }
            if page["next_cursor"].is_null() {
                bytes.extend_from_slice(br#"],"coverage":"#);
                serde_json::to_writer(&mut bytes, coverage).map_err(|_| BAD)?;
                bytes.push(b'}');
                if bytes.len() > MAX_BYTES { return Err(BUSY); }
                return String::from_utf8(bytes).map_err(|_| BAD);
            }
            cursors.follow(&page["next_cursor"])?;
            args["cursor"] = page["next_cursor"].take();
        }
    }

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
        let mut cursors = Cursors::default();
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
            cursors.follow(&block["next_cursor"])?;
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
    fn glossary_hole_cannot_claim_a_declaration() {
        let mut row = json!({"site":"1","kind":"grammar_placeholder","from":"a".repeat(64),
            "line":3,"to":null,"target_line":null,"status":"unknown","trace":"b".repeat(64)});
        assert!(document_row(&row));
        row["to"] = json!("c".repeat(64));
        row["target_line"] = json!(7);
        assert!(!document_row(&row));
    }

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
