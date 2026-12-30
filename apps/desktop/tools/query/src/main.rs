use redb::{Database, TableDefinition};
use serde_json::{json, Value};
use std::io::{self, BufRead, Write};

type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const STORE: TableDefinition<&str, &str> = TableDefinition::new("atlas-v1");

fn query(db: &Database, input: &str) -> Result<Value> {
    let request: Value = serde_json::from_str(input)?;
    let key = request["key"].as_str().ok_or("missing key")?;
    let tx = db.begin_read()?;
    let table = tx.open_table(STORE)?;
    match request["op"].as_str() {
        Some("get") => match table.get(key)? {
            Some(item) => Ok(serde_json::from_str(item.value())?),
            None => Ok(Value::Null),
        },
        Some("range") => {
            let lower = request["start"].as_str().unwrap_or(key);
            let count = request["count"].as_u64().unwrap_or(u64::MAX) as usize;
            let mut values = Vec::new();
            for item in table.range(lower..)?.take(count) {
                let (k, v) = item?;
                if !k.value().starts_with(key) {
                    break;
                }
                values.push(serde_json::from_str::<Value>(v.value())?);
            }
            Ok(Value::Array(values))
        }
        Some("scope") => {
            let mut count = 0;
            for dir in request["dirs"].as_array().ok_or("missing dirs")? {
                let prefix = format!("{key}{}/", dir.as_str().ok_or("missing directory")?);
                let mut found = false;
                for row in table.range(prefix.as_str()..)? {
                    if !row?.0.value().starts_with(&prefix) {
                        break;
                    }
                    found = true;
                    count += 1;
                }
                if !found {
                    return Ok(Value::Null);
                }
            }
            Ok(json!(count))
        }
        Some("map") => {
            use std::collections::BTreeMap;
            let grants = request["grants"].as_object().ok_or("missing grants")?;
            let focus = request["focus"].as_str();
            let mut groups = BTreeMap::<String, Value>::new();
            let mut links = Vec::new();
            for row in table.range("edge:"..)? {
                let (k, v) = row?;
                if !k.value().starts_with("edge:") {
                    break;
                }
                let edge: Value = serde_json::from_str(v.value())?;
                let visible = |side: &str, path: &str| -> bool {
                    let Some(repo) = edge[side].as_str() else {
                        return false;
                    };
                    let Some(dirs) = grants.get(repo).and_then(Value::as_array) else {
                        return false;
                    };
                    dirs.is_empty()
                        || dirs.iter().filter_map(Value::as_str).any(|d| {
                            edge[path].as_str().is_some_and(|p| {
                                p.strip_prefix(d).is_some_and(|s| s.starts_with('/'))
                            })
                        })
                };
                if !visible("source", "from") || !visible("target", "to") {
                    continue;
                }
                if focus.is_some_and(|repo| edge["source"] == repo || edge["target"] == repo) {
                    links.push(edge);
                } else {
                    let id = json!([edge["source"], edge["target"], edge["kind"], edge["status"]])
                        .to_string();
                    groups
                        .entry(id)
                        .and_modify(|old| {
                            old["count"] = json!(
                                old["count"].as_u64().unwrap_or(1)
                                    + edge["count"].as_u64().unwrap_or(1)
                            );
                        })
                        .or_insert(edge);
                }
            }
            links.extend(groups.into_values());
            Ok(Value::Array(links))
        }
        Some("children") => {
            let dirs = request["dirs"].as_array().ok_or("missing scope")?;
            let mut files = Vec::new();
            let mut lower = key.to_owned();
            loop {
                let Some(row) = table.range(lower.as_str()..)?.next() else {
                    break;
                };
                let (name, _) = row?;
                let Some(rest) = name.value().strip_prefix(key) else {
                    break;
                };
                let child = rest.find('/').map_or(rest, |i| &rest[..=i]);
                let path = format!("{key}{child}");
                let relative = path.split_once('/').ok_or("bad key")?.1;
                if dirs.is_empty()
                    || dirs.iter().filter_map(Value::as_str).any(|dir| {
                        let prefix = format!("{dir}/");
                        relative.starts_with(&prefix)
                            || (child.ends_with('/') && prefix.starts_with(relative))
                    })
                {
                    files.push(relative.to_owned());
                }
                lower = match path.strip_suffix('/') {
                    Some(parent) => format!("{parent}0"),
                    None => format!("{path}\0"),
                };
            }
            Ok(json!(files))
        }
        _ => Err("unknown operation".into()),
    }
}

fn main() -> Result<()> {
    let mut args = std::env::args().skip(1);
    let mode = args.next().ok_or("mode")?;
    let path = args.next().ok_or("database")?;
    if mode != "serve" {
        return Err("unknown mode".into());
    }
    let db = Database::open(path)?;
    let mut out = io::BufWriter::new(io::stdout().lock());
    for line in io::stdin().lock().lines() {
        let result = match query(&db, &line?) {
            Ok(value) => json!({"value":value}),
            Err(e) => {
                eprintln!("{e}");
                json!({"error":"BAD_FRAME"})
            }
        };
        writeln!(out, "{result}")?;
        out.flush()?;
    }
    Ok(())
}
