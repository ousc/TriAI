// VA1 assembly is intentionally standalone. It only links serde_json and sha2.
// No production types, no scoring weights and no fallback for missing suites.
use serde_json::{json, Value as V};
use sha2::{Digest, Sha256};
use std::{collections::BTreeSet, env, fs, path::Path};
fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn read(p: &Path) -> V {
    serde_json::from_slice(&fs::read(p).unwrap()).unwrap()
}
fn main() {
    let arg = env::args().nth(1).unwrap();
    let n = Path::new(&arg);
    let receipt = read(&n.join("full/receipt.json"));
    let command = read(&n.join("production.command.json"));
    let pre = fs::read_to_string(n.join("before")).unwrap();
    let prod = hash(&fs::read(n.join("prod")).unwrap());
    let locked = pre
        .lines()
        .any(|l| l.starts_with(&prod) && l.ends_with("/prod"));
    let mut audit = json!({});
    let mut checks = json!({});
    let mut gates = json!({});
    for key in ["a", "b", "c", "d", "e", "f", "g", "replay", "i"] {
        let row = read(&n.join(format!("{key}.json")));
        for (id, item) in row.as_object().unwrap() {
            assert!(
                audit[id].is_null() && !item["observed"].is_null(),
                "{key}/{id} data missing"
            );
            audit[id] = item.clone();
            if id != "isolation" {
                checks[id] = item.clone()
            }
        }
    }
    let ids: BTreeSet<_> = "ABCDEFG"
        .chars()
        .zip([3, 3, 3, 4, 3, 2, 2])
        .flat_map(|(g, n)| (1..=n).flat_map(move |i| (1..=5).map(move |j| format!("{g}{i}.{j}"))))
        .collect();
    assert_eq!(ids, checks.as_object().unwrap().keys().cloned().collect());
    let pass = |ok: bool, reason: &str, observed: V| json!({"status":if ok{"pass"}else{"fail"},"reason":reason,"observed":observed});
    let complete = ids.iter().all(|k| {
        matches!(
            checks[k]["status"].as_str(),
            Some("pass" | "fail" | "unknown")
        ) && (!k.starts_with('F') || checks[k]["negative"] != "not_run")
    });
    let mut identity = json!({});
    for k in ["a", "b", "c", "d", "e", "f", "g", "replay", "report"] {
        identity[k] = json!(hash(&fs::read(n.join(k)).unwrap()));
    }
    let frozen = [
        "a.rs",
        "b.rs",
        "c.rs",
        "c_reference.json",
        "d.rs",
        "e.rs",
        "f.rs",
        "g.rs",
        "replay.rs",
        "i.rs",
        "isolate.py",
        "seal.py",
    ]
    .iter()
    .all(|k| {
        let sha = hash(&fs::read(Path::new("tools/alignment/va").join(k)).unwrap());
        pre.lines()
            .any(|l| l.starts_with(&sha) && l.ends_with(&format!("/{k}")))
    });
    gates["input"] = pass(
        complete && locked && frozen && receipt["release"].is_string(),
        "逐格执行状态、生产程序及参考与检查器预冻结摘要核对",
        json!({"prelocked":frozen,"executed":complete,"binary":prod,"locked":locked,"receipt":receipt,"suite":identity,"before":pre}),
    );
    let profile = command[2].as_str().unwrap();
    let sealed = command[0] == "/usr/bin/sandbox-exec"
        && profile.contains("(deny default)")
        && !profile.contains("network")
        && !profile.contains("allow default")
        && profile.contains("(allow process-exec (literal")
        && command[3] == n.join("prod").to_str().unwrap()
        && command[4] == "build"
        && command[9] == n.join("full").to_str().unwrap()
        && locked;
    gates["isolation"] = pass(
        sealed && audit["isolation"]["status"] == "pass",
        "限读、断网生产与结构重定位结果交叉检查",
        json!({"command":command,"isolation":audit["isolation"],"sandbox":sealed}),
    );
    let f: Vec<_> = ids
        .iter()
        .filter(|k| k.starts_with('F'))
        .map(|k| json!([k, checks[k]["negative"]]))
        .collect();
    gates["negatives"] = pass(
        f.iter()
            .all(|v| matches!(v[1].as_str(), Some("rejected" | "unresolved"))),
        "逐一核实十个反例的实际返回",
        json!(f),
    );
    for (name, prefix) in [("consistency", "G1."), ("offline", "G2.")] {
        let statuses: Vec<_> = ids
            .iter()
            .filter(|k| k.starts_with(prefix) || matches!(k.as_str(), "G2.4" | "G2.5"))
            .map(|k| json!([k, checks[k]["status"]]))
            .collect();
        gates[name] = pass(
            statuses.iter().all(|v| v[1] == "pass"),
            "核对隔离变更或断网重放的每一项结果，变更范围见 G 组输入清单",
            json!(statuses),
        );
    }
    let metric = &receipt["summary"];
    gates["budget"] = pass(
        sealed
            && ["model_requests", "input_tokens", "output_tokens"]
                .iter()
                .all(|k| metric[k] == 0),
        "核实零模型运行计量与生产访问边界",
        json!([metric, profile]),
    );
    let mut records = json!({});
    for table in [&mut checks, &mut gates] {
        for (id, row) in table.as_object_mut().unwrap() {
            let record = json!({"run":receipt["release"],"id":id,"check":row});
            let key = hash(&serde_json::to_vec(&record).unwrap());
            records[&key] = record;
            row.as_object_mut().unwrap().remove("observed");
            row["evidence"] = json!([key]);
        }
    }
    let path = n.join("evidence.json");
    fs::write(&path, serde_json::to_vec(&records).unwrap()).unwrap();
    for (key, rec) in read(&path).as_object().unwrap() {
        assert_eq!(hash(&serde_json::to_vec(rec).unwrap()), *key)
    }
    fs::write(n.join("report.json"),serde_json::to_vec_pretty(&json!({"schema":"VA1","mode":"zero","run":receipt["release"],"checks":checks,"gates":gates})).unwrap()).unwrap();
}
