// Cold query verifier. No lookup into a checkout or production cache.
use serde_json::{json, Value};
use std::{
    env, fs,
    io::{BufRead, BufReader},
    path::Path,
    process::Command,
};
fn main() {
    let args: Vec<_> = env::args().collect();
    let root = Path::new(&args[2]);
    let edge = BufReader::new(fs::File::open(root.join("pairs.jsonl")).unwrap())
        .lines()
        .map(|s| serde_json::from_str::<Value>(&s.unwrap()).unwrap())
        .find(|r| {
            r["anchor"]["kind"] == "source_location"
                && r["pair"]["rank"].as_u64().unwrap() > 0
                && r["pair"]["status"] != "rejected"
        });
    let mut results = json!({});
    let profile=format!("(version 1)(deny default)(allow sysctl-read mach-lookup file-read-metadata)(allow file-read* (literal \"/\") (subpath \"/usr/lib\") (subpath \"/System/Library\") (subpath \"/dev\") (subpath {:?}) (literal {:?}))(allow process-exec (literal {:?}))",root,args[3],args[3]);
    let run = |kind: &str, n: &Value, offset: usize| {
        let out = Command::new("/usr/bin/sandbox-exec")
            .args([
                "-p",
                &profile,
                &args[3],
                "query",
                &args[2],
                kind,
                &n.to_string(),
                &offset.to_string(),
                "32",
            ])
            .env_clear()
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{:?}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice::<Value>(&out.stdout).unwrap()
    };
    let source = |row: &Value, field: &str| {
        let f = &row["file"];
        let span = &row[field][if field == "duty" { "span" } else { "guard" }];
        let item =
            BufReader::new(fs::File::open(Path::new(&args[1]).join("catalog.jsonl")).unwrap())
                .lines()
                .map(|l| serde_json::from_str::<Value>(&l.unwrap()).unwrap())
                .find(|r| r["file"] == *f)
                .unwrap();
        use std::io::{Read, Seek, SeekFrom};
        let mut buf = vec![0; item["size"].as_u64().unwrap() as usize];
        let mut file = fs::File::open(Path::new(&args[1]).join("inputs.bin")).unwrap();
        file.seek(SeekFrom::Start(item["offset"].as_u64().unwrap()))
            .unwrap();
        file.read_exact(&mut buf).unwrap();
        use sha2::{Digest, Sha256};
        format!("{:x}", Sha256::digest(&buf)) == item["hash"]
            && buf.get(
                span["start"].as_u64().unwrap() as usize..span["end"].as_u64().unwrap() as usize,
            ) == Some(span["text"].as_str().unwrap().as_bytes())
    };
    let empty = run("duty", &json!(0), 0);
    results["G2.1"] = json!({"status":if empty["items"][0]["id"]==0{"pass"}else{"fail"},"reason":"独立冷进程仅挂载发布和二进制，拒绝网络、缓存和原始仓库，读取首个义务","observed":[profile,empty]});
    for (k, kind, id) in [
        ("G2.2", "duty-pairs", "duty"),
        ("G2.3", "point-pairs", "point"),
    ] {
        let mut found = None;
        if let Some(e) = &edge {
            let mut offset = 0;
            loop {
                let page = run(kind, &e[id], offset);
                let rows = page["items"].as_array().unwrap();
                if let Some(r) = rows.iter().find(|r| {
                    r["point"] == e["point"]
                        && r["duty"] == e["duty"]
                        && r["anchor"] == e["anchor"]
                        && r["trace"] == e["trace"]
                        && source(&r["duty_record"], "duty")
                        && source(&r["point_record"], "point")
                }) {
                    found = Some(r.clone());
                    break;
                }
                offset += rows.len();
                if rows.is_empty() || offset >= page["total"].as_u64().unwrap_or(0) as usize {
                    break;
                }
            }
        }
        results[k] = json!({"status":if found.is_some(){"pass"}else{"unknown"},"reason":if found.is_some(){"离线分页查询返回同一静态判断位置与义务，重新对照归档字节和读取轨迹"}else{"未恢复可对照的双端锚点"},"observed":[edge,found]});
    }
    fs::write(&args[4], serde_json::to_vec(&results).unwrap()).unwrap()
}
