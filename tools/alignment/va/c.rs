//! VA1 C. Read-only inspection of the frozen export, not a call to the ranker.
//! The reference was relocated from the independent public corpus before the
//! VA1 production run. Its line numbers are for display only.
use serde_json::{json, Value as V};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap as Map, BTreeSet as Set},
    env, fs,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};
const REF: &str = include_str!("c_reference.json");
const HASH: &str = "ac047a5bf7bea72810fbc034ce4c0da61d2849e632312a60a60a56590b4edd1d";
fn hash(s: &[u8]) -> String {
    format!("{:x}", Sha256::digest(s))
}
fn n(v: &V) -> usize {
    v.as_u64().unwrap_or(u64::MAX) as usize
}
fn s(v: &V) -> &str {
    v.as_str().unwrap_or_default()
}
fn array(v: &V) -> &[V] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn rows(path: PathBuf) -> impl Iterator<Item = V> {
    BufReader::new(fs::File::open(path).unwrap())
        .lines()
        .map(|l| serde_json::from_str(&l.unwrap()).unwrap())
}
fn valid(v: &V, text: &str) -> bool {
    let (a, b) = (n(&v["start"]), n(&v["end"]));
    a < b
        && b <= text.len()
        && v["text"].is_string()
        && text.get(a..b) == v["text"].as_str()
        && text[..a].bytes().filter(|c| *c == 10).count() + 1 == n(&v["line"])
}
fn contains(container: &V, item: &V) -> bool {
    n(&container["start"]) <= n(&item["start"]) && n(&container["end"]) >= n(&item["end"])
}
fn same(a: &V, b: &V) -> bool {
    ["repo", "commit", "path"].iter().all(|&k| a[k] == b[k])
}
fn normalize(t: &str) -> String {
    t.chars().filter(|x| !x.is_whitespace()).collect()
}
fn expression(v: &V, target: &V) -> bool {
    // No arbitrary enclosing function or neighbouring statement is a witness.
    if !contains(v, target) {
        return false;
    }
    let text = normalize(s(&v["text"]));
    let text = text.trim_end_matches(';');
    let t = normalize(s(&target["text"]));
    ["", "return", "(void)", "autobd=", "autolen="]
        .iter()
        .any(|prefix| text.strip_prefix(*prefix) == Some(&t))
        || text == format!("if({t})")
}
fn correct_duty(id: &str, d: &V, origin: &V, text: &str) -> bool {
    if !valid(&d["span"], text)
        || !contains(&origin["clause"], &d["span"])
        || !array(&d["roles"]).iter().all(|r| valid(&r["span"], text))
    {
        return false;
    }
    let has = |needle: &str| {
        array(&d["roles"]).iter().any(|r| {
            (r["kind"] == "conclusion"
                || (r["kind"] == "result"
                    && array(&d["roles"])
                        .iter()
                        .any(|o| o["kind"] == "otherwise" && o["span"] == r["span"])))
                && s(&r["span"]["text"]).contains(needle)
                && contains(&origin["clause"], &r["span"])
        })
    };
    if !has(s(&origin["needle"]["text"])) {
        return false;
    }
    let action = s(&d["action"]);
    let op = s(&d["op"]);
    let outcome = s(&d["outcome"]);
    let varray = d["subject"] == "VArray" || array(&d["terms"]).iter().any(|t| t == "VArray");
    varray
        && match id {
            "C1.1" | "C1.2" => {
                matches!(action, "length" | "literal") && has("字面量") && d["modality"] == "must"
            }
            "C1.3" => action == "length" && op == "==" && has("一致"),
            "C1.4" => action == "identity" && has("不同"),
            "C1.5" => action == "index" && has("Int64"),
            "C2.1" => {
                action == "index"
                    && op == ">="
                    && outcome == "diagnostic"
                    && d["stage"] == "compile"
            }
            "C2.2" | "C2.3" | "C2.4" | "C2.5" => {
                action == "index"
                    && op == ">="
                    && outcome == "throw"
                    && d["stage"] == "runtime"
                    && has("否则在运行时抛出异常")
                    && has("大于或等于")
            }
            "C3.1" => has("CType") && has("元素") && has("满足"),
            "C3.2" | "C3.3" => d["modality"] == "forbid" && action == "return",
            "C3.4" => action == "argument" && has("CPointer") && has("inout"),
            "C3.5" => {
                matches!(action, "argument" | "pass" | "convert") && has("传递") && has("CPointer")
            }
            _ => false,
        }
}
struct Check {
    expected: V,
    duties: Map<usize, V>,
    points: Map<usize, V>,
    hits: Vec<V>,
    misses: Vec<V>,
    contrary: Vec<V>,
}
impl Check {
    fn inspect(&mut self, row: &V, src: &str, task: &V) {
        let (did, pid) = (n(&row["duty"]), n(&row["point"]));
        let (Some(d), Some(p)) = (self.duties.get(&did), self.points.get(&pid)) else {
            return;
        };
        let pair = &row["pair"];
        let anchor = &row["anchor"];
        let rank = n(&pair["rank"]);
        let mut obs = json!({"duty":did,"point":pid,"rank":pair["rank"],"trace":row["trace"],"channels":pair["channels"],"status":pair["status"]});
        let reason = if !valid(&p["decl"], src)
            || !array(&anchor["witnesses"]).iter().all(|v| valid(v, src))
        {
            "判断或证据区间不能回读"
        } else if anchor["kind"] != "source_location" || array(&anchor["witnesses"]).is_empty() {
            "没有经核验的源码位置锚点"
        } else if pair["status"] == "rejected" || !array(&pair["counter"]).is_empty() {
            "目标存在相反证据"
        } else if anchor["action"] != d["action"]
            || !(anchor["subject"] == d["subject"]
                || array(&d["terms"]).contains(&anchor["subject"]))
        {
            "锚点不属于对应义务的主体和动作"
        } else if (!(1..=20).contains(&rank) || row["stages"]["reverse"] != rank)
            && anchor["direct"] != true
        {
            "超出前二十且无直接锚点来源"
        } else if s(&row["trace"]).len() != 64
            || array(&pair["channels"]).is_empty()
            || task["read"] != row["trace"]
            || array(&task["retained"]).get(rank.wrapping_sub(1)) != Some(&row["point"])
        {
            "缺少排序来源或读取轨迹"
        } else {
            let witnesses = array(&anchor["witnesses"]);
            let mut spans = vec![&p["guard"], &p["effect"]];
            spans.extend(array(&p["controls"]));
            let nodes = array(&self.expected["nodes"]);
            let missing: Vec<_> = nodes
                .iter()
                .filter(|t| {
                    !spans
                        .iter()
                        .copied()
                        .chain(witnesses.iter())
                        .any(|v| expression(v, t))
                })
                .collect();
            let connected = witnesses.contains(&p["guard"])
                && witnesses.contains(&p["effect"])
                && witnesses.iter().any(|v| {
                    s(&v["text"])
                        .split(|c: char| !c.is_ascii_alphanumeric())
                        .any(|w| {
                            matches!(
                                w.to_ascii_lowercase().as_str(),
                                "varray" | "varrayty" | "varraytype"
                            )
                        })
                });
            obs["missing"] = json!(missing);
            if !connected {
                "锚点证据与判断节点无重合"
            } else if !missing.is_empty() {
                "缺少完整条件、出口或调用节点"
            } else if !p["truth"].is_boolean() {
                "未导出分支方向"
            } else if p["truth"] == false {
                self.contrary.push(obs);
                return;
            } else {
                obs["obligation"] = d.clone();
                obs["anchor"] = anchor.clone();
                obs["point_evidence"] = p.clone();
                self.hits.push(obs);
                return;
            }
        };
        obs["reason"] = json!(reason);
        self.misses.push(obs)
    }
}
fn main() {
    let a: Vec<PathBuf> = env::args_os().skip(1).map(PathBuf::from).collect();
    assert_eq!(a.len(), 4, "INPUT_DIR RUN_DIR PROD_BINARY OUT_JSON");
    assert_eq!(hash(REF.as_bytes()), HASH);
    let refs: Map<String, V> = serde_json::from_str(REF).unwrap();
    let mut tests: Map<_, _> = refs
        .into_iter()
        .map(|(id, expected)| {
            (
                id,
                Check {
                    expected,
                    duties: Map::new(),
                    points: Map::new(),
                    hits: vec![],
                    misses: vec![],
                    contrary: vec![],
                },
            )
        })
        .collect();
    let (input, run) = (&a[0], &a[1]);
    let read = |p: &Path| -> V { serde_json::from_slice(&fs::read(p).unwrap()).unwrap() };
    let receipt = read(&run.join("receipt.json"));
    let binary = hash(&fs::read(&a[2]).unwrap());
    let snapshot = read(&input.join("snapshot.json"));
    assert_eq!(
        hash(&fs::read(input.join("snapshot.json")).unwrap()),
        "14af153aa059f514124e6be849b6aafdb0e887cf804b933635b1fe3dfe6ec945"
    );
    let catalog = input.join("catalog.jsonl");
    assert_eq!(hash(&fs::read(&catalog).unwrap()), snapshot["catalog"]);
    let mut bytes = fs::File::open(input.join("inputs.bin")).unwrap();
    let mut texts = Map::new();
    let mut files = Map::new();
    for item in rows(catalog) {
        let f = &item["file"];
        if let Some(w) = tests
            .values()
            .flat_map(|t| [&t.expected["implementation"], &t.expected["document"]])
            .find(|w| same(f, w))
        {
            bytes
                .seek(SeekFrom::Start(n(&item["offset"]) as u64))
                .unwrap();
            let mut buf = vec![0; n(&item["size"])];
            bytes.read_exact(&mut buf).unwrap();
            assert_eq!(hash(&buf), w["sha256"]);
            assert_eq!(item["hash"], w["sha256"]);
            let key = s(&f["path"]).to_owned();
            assert!(texts
                .insert(key.clone(), String::from_utf8(buf).unwrap())
                .is_none());
            files.insert(key, f.clone());
        }
    }
    for t in tests.values() {
        let doc = &texts[s(&t.expected["document"]["path"])];
        let code = &texts[s(&t.expected["implementation"]["path"])];
        for o in array(&t.expected["origins"]) {
            for part in ["heading", "clause", "needle"] {
                assert!(valid(&o[part], doc))
            }
            assert_eq!(doc.matches(s(&o["clause"]["text"])).count(), 1);
        }
        let sig = &t.expected["signature"];
        assert!(valid(sig, code));
        assert_eq!(code.matches(s(&sig["text"])).count(), 1);
        for node in array(&t.expected["nodes"]) {
            assert!(valid(node, code))
        }
    }
    for row in rows(run.join("duties.jsonl")) {
        let Some(doc) = texts.get(s(&row["file"]["path"])) else {
            continue;
        };
        if files[s(&row["file"]["path"])] != row["file"] {
            continue;
        }
        for (id, t) in &mut tests {
            if same(&row["file"], &t.expected["document"])
                && array(&t.expected["origins"])
                    .iter()
                    .any(|o| correct_duty(id, &row["duty"], o, doc))
            {
                t.duties.insert(n(&row["id"]), row["duty"].clone());
            }
        }
    }
    let mut dids = Set::new();
    for t in tests.values() {
        dids.extend(t.duties.keys().copied())
    }
    for l in BufReader::new(fs::File::open(run.join("points.jsonl")).unwrap()).lines() {
        let l = l.unwrap();
        if let Some((head, _)) = l.split_once(",\"point\":") {
            if let Some((_, path)) = head.split_once("\"path\":\"") {
                if let Some((path, _)) = path.split_once('"') {
                    if !path.contains('\\') && !texts.contains_key(path) {
                        continue;
                    }
                }
            }
        }
        let row: V = serde_json::from_str(&l).unwrap();
        let Some(src) = texts.get(s(&row["file"]["path"])) else {
            continue;
        };
        if files[s(&row["file"]["path"])] != row["file"] {
            continue;
        }
        let p = &row["point"];
        for t in tests.values_mut() {
            if !same(&row["file"], &t.expected["implementation"])
                || p["decl"] != t.expected["signature"]
            {
                continue;
            }
            let connected = array(&t.expected["nodes"]).iter().any(|node| {
                [&p["guard"], &p["effect"]]
                    .into_iter()
                    .chain(array(&p["controls"]))
                    .any(|v| contains(v, node) || contains(node, v))
            });
            if connected
                && [&p["guard"], &p["effect"]]
                    .into_iter()
                    .chain(array(&p["controls"]))
                    .all(|v| valid(v, src))
            {
                t.points.insert(n(&row["id"]), p.clone());
            }
        }
    }
    let tasks: Map<_, _> = rows(run.join("tasks.jsonl"))
        .filter(|t| dids.contains(&n(&t["duty"])))
        .map(|t| (n(&t["duty"]), t))
        .collect();
    for l in BufReader::new(fs::File::open(run.join("pairs.jsonl")).unwrap()).lines() {
        let l = l.unwrap();
        if let Some(i) = l
            .strip_prefix("{\"duty\":")
            .and_then(|r| r.split_once(','))
            .and_then(|(k, _)| k.parse::<usize>().ok())
        {
            if !dids.contains(&i) {
                continue;
            }
        }
        let row: V = serde_json::from_str(&l).unwrap();
        if !dids.contains(&n(&row["duty"])) {
            continue;
        }
        for t in tests.values_mut() {
            t.inspect(
                &row,
                &texts[s(&t.expected["implementation"]["path"])],
                tasks.get(&n(&row["duty"])).unwrap_or(&V::Null),
            )
        }
    }
    let mut result = json!({});
    for (id, t) in tests {
        let (status, reason) = if !t.contrary.is_empty() {
            ("fail", "相同位置存在反向确证")
        } else if !t.hits.is_empty() {
            ("pass", "同版义务、声明和精确源码节点可回读，限于源码位置")
        } else if t.duties.is_empty() {
            ("unknown", "未提取对应义务")
        } else if t.points.is_empty() {
            ("unknown", "声明内无对应判断点")
        } else if t.misses.is_empty() {
            ("unknown", "该义务没有召回目标判断点")
        } else {
            ("unknown", "候选缺少核实锚点或证据不足，见逐项差异")
        };
        result[&id] = json!({"status":status,"reason":reason,"observed":{"release":receipt["release"],"binary":binary,"inputs":receipt["inputs"],"rules":receipt["rules"],"reference_sha256":HASH,"expected":t.expected,"duties":t.duties.keys().collect::<Vec<_>>(),"points":t.points.keys().collect::<Vec<_>>(),"hits":t.hits,"differences":t.misses,"contrary":t.contrary}});
    }
    fs::write(&a[3], serde_json::to_vec(&result).unwrap()).unwrap();
}
