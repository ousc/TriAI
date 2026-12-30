// VA1 black-box regression checker. No production code linked.
// rustc --edition=2021 g.rs ...; g INPUT RUN BINARY NEW_REPORT.json
use serde_json::{json, Value as V};
use sha2::{Digest, Sha256};
use std::{
    collections::BTreeMap as Map,
    env,
    fs::OpenOptions,
    fs::{self, File},
    io::Write,
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
    process::Command,
};
const DOC: &str = "docs/Chapter_02_Types.md";
const TYPE: &str = "src/Sema/TypeCheckType.cpp";
const LIT: &str = "src/Sema/TypeCheckBuiltinExpr.cpp";
const FFI: &str = "src/Sema/FFI/CFFICheck.cpp";
const PATHS: [&str; 6] = [
    DOC,
    "docs/Chapter_13_Interop.md",
    "src/AST/Types.cpp",
    FFI,
    LIT,
    TYPE,
];
const ALIAS: &str = "整数字面量";
const NAME: &str = "constructor";
const NE: &str = "vt->size != static_cast<int64_t>(al.children.size())";
const EQ: &str = "vt->size == static_cast<int64_t>(al.children.size())";
const YES: &str = "return {true, ty.String()}";
const NO: &str = "return {false, ty.String()}";
const REMOVE: &str = "diag.DiagnoseRefactor(DiagKindRefactor::sema_varray_in_cfunc, type);";
const CF: &str = "sema_varray_in_cfunc";
const CASES:[(&str,&str,&str);5]=[
(DOC,"","\n**长度字面量**（整数字面量）是指用来表示长度的整数。\n"),
(DOC,"声明为 `enum` 类型的值，其在任何时刻只能取 `enum` 类型定义中的某个 `constructor`。","声明为 `enum` 类型的值，其在任何时刻只能取 `enum` 类型定义中的某个 `constructor`。\n\n`constructor` 是指创建实例的操作。"),
(LIT,NE,EQ),(TYPE,YES,NO),(TYPE,REMOVE,";")];
const QUERIES: [(&str, &str); 5] = [
    ("concept", ALIAS),
    ("concept", NAME),
    ("diagnostic", "sema_varray_size_match"),
    ("branch", "CheckVArrayWithRefType"),
    ("diagnostic", CF),
];
fn text(v: &V) -> &str {
    v.as_str().unwrap_or("")
}
fn n(v: &V) -> usize {
    v.as_u64().unwrap() as usize
}
fn hash(b: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(b.as_ref()))
}
fn load(p: PathBuf) -> V {
    serde_json::from_slice(&fs::read(p).unwrap()).unwrap()
}
fn save(p: &Path, v: &V) {
    fs::write(p, serde_json::to_vec_pretty(v).unwrap()).unwrap()
}
fn sha_json(v: &V) -> String {
    hash(serde_json::to_vec(v).unwrap())
}
type Set = Vec<(V, String)>;
fn read(input: &Path) -> (Set, V) {
    let mut rows = Vec::new();
    let snap = load(input.join("snapshot.json"));
    let mut pack = File::open(input.join("inputs.bin")).unwrap();
    let cat = fs::read(input.join("catalog.jsonl")).unwrap();
    assert_eq!(snap["catalog"], hash(&cat));
    for line in cat.split(|&x| x == 10).filter(|x| {
        x.windows(5)
            .any(|w| w == b"docs/" || w == b"src/S" || w == b"src/A")
    }) {
        let row: V = serde_json::from_slice(line).unwrap();
        let path = text(&row["file"]["path"]);
        if !PATHS.contains(&path)
            || text(&row["file"]["repo"])
                != if path.starts_with("docs/") {
                    "app"
                } else {
                    "compiler"
                }
        {
            continue;
        }
        assert!(snap["repositories"]
            .as_array()
            .unwrap()
            .iter()
            .any(|r| r["repo"] == row["file"]["repo"]
                && r["commit"] == row["file"]["commit"]
                && r["config"] == row["file"]["config"]));
        let mut buf = vec![0; n(&row["size"])];
        pack.seek(SeekFrom::Start(n(&row["offset"]) as u64))
            .unwrap();
        pack.read_exact(&mut buf).unwrap();
        assert_eq!(row["hash"], hash(&buf));
        rows.push((row, String::from_utf8(buf).unwrap()));
    }
    assert_eq!(rows.len(), PATHS.len());
    (rows, snap)
}
fn snapshot(path: &Path, rows: &Set, parent: &V, change: Option<usize>) -> V {
    fs::create_dir(path).unwrap();
    let (mut cat, mut pack) = (Vec::new(), Vec::new());
    let mut counts = Map::new();
    let mut manifest = parent.clone();
    let mut log = V::Null;
    for (record, src) in rows {
        let mut row = record.clone();
        let mut data = src.clone();
        if let Some(i) = change {
            let (target, a, b) = CASES[i];
            if row["file"]["path"] == target {
                let start = if a.is_empty() {
                    data.len()
                } else {
                    assert_eq!(data.matches(a).count(), 1, "{target}: {a}");
                    data.find(a).unwrap()
                };
                data.replace_range(start..start + a.len(), b);
                log = json!({"source":record["file"],"sha256":row["hash"],"offset":start,"before":a,"after":b,"mutated":hash(&data)});
                row["hash"] = json!(hash(&data));
                row["oid"] = V::Null;
            }
        }
        row["offset"] = json!(pack.len());
        row["size"] = json!(data.len());
        *counts
            .entry(format!(
                "{}/{}",
                text(&row["file"]["repo"]),
                text(&row["role"])
            ))
            .or_insert(0usize) += 1;
        pack.extend_from_slice(data.as_bytes());
        serde_json::to_writer(&mut cat, &row).unwrap();
        cat.push(b'\n');
    }
    manifest["counts"] = json!(counts);
    manifest["catalog"] = json!(hash(&cat));
    manifest["parent_catalog"] = parent["catalog"].clone();
    manifest["overlay_sha256"] = json!(sha_json(&log));
    fs::write(path.join("catalog.jsonl"), cat).unwrap();
    fs::write(path.join("inputs.bin"), pack).unwrap();
    save(&path.join("snapshot.json"), &manifest);
    log
}
fn copy(source: &Path, dest: &Path) {
    fs::create_dir(dest).unwrap();
    for entry in fs::read_dir(source).unwrap() {
        let path = entry.unwrap().path();
        let to = dest.join(path.file_name().unwrap());
        if path.is_dir() {
            copy(&path, &to)
        } else {
            fs::copy(path, to).unwrap();
        }
    }
}
struct Test {
    root: PathBuf,
    profile: String,
}
impl Test {
    fn run(&self, args: &[&str]) -> V {
        let mut policy = self.profile.clone();
        if args[0] == "build" {
            for name in &args[1..] {
                policy.push_str(&format!(
                    "(allow file-read* (subpath {:?}))",
                    self.root.join(name)
                ));
            }
            for name in &args[4..] {
                policy.push_str(&format!(
                    "(allow file-write* (subpath {:?}))",
                    self.root.join(name)
                ));
            }
        } else {
            policy.push_str(&format!(
                "(allow file-read* (subpath {:?}))",
                self.root.join(args[1])
            ));
        }
        let mut log = OpenOptions::new()
            .create(true)
            .append(true)
            .open(self.root.join("commands.jsonl"))
            .unwrap();
        writeln!(log, "{}", json!({"args":args,"policy":policy})).unwrap();
        let out = Command::new("/usr/bin/sandbox-exec")
            .args(["-p", &policy, "./prod"])
            .args(args)
            .current_dir(&self.root)
            .env_clear()
            .output()
            .unwrap();
        assert!(
            out.status.success(),
            "{args:?}: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }
    fn build(&self, s: &str, cache: &str, out: &str) -> V {
        let cmd = ["build", s, "empty", "empty", cache, out];
        let mut receipt = self.run(&cmd);
        assert_eq!(receipt["summary"]["model_requests"], 0);
        assert_eq!(receipt, load(self.root.join(out).join("receipt.json")));
        let reuse = receipt["reused"].clone();
        for k in ["scan_ms", "align_ms", "total_ms", "reused"] {
            receipt.as_object_mut().unwrap().remove(k);
        }
        let mut sums = Map::new();
        for e in fs::read_dir(self.root.join(out)).unwrap() {
            let e = e.unwrap();
            let name = e.file_name().into_string().unwrap();
            if name.ends_with(".jsonl") || matches!(&name[..], "concepts.json" | "proposals.json") {
                sums.insert(name, hash(fs::read(e.path()).unwrap()));
            } else if name == "query.idx" {
                let idx = fs::read(e.path()).unwrap();
                assert_eq!(&idx[..8], b"TRIALN02");
                // query.rs uses bytes 8..88 only for file lengths and mtime-based freshness.
                sums.insert("query.idx:body".into(), hash(&idx[88..]));
            }
        }
        for k in [
            "points.jsonl",
            "pairs.jsonl",
            "tasks.jsonl",
            "slices.jsonl",
            "duties.jsonl",
            "query.idx:body",
            "concepts.json",
            "proposals.json",
        ] {
            assert!(sums.contains_key(k))
        }
        let task_count =
            BufReader::new(File::open(self.root.join(out).join("tasks.jsonl")).unwrap())
                .lines()
                .count();
        json!({"cmd":cmd,"semantic":{"receipt":receipt,"hashes":sums},"reused":reuse,"recomputed_tasks":task_count})
    }
    fn query(&self, out: &str, i: usize) -> V {
        let (k, q) = QUERIES[i];
        let mut pages = vec![];
        let mut off = 0;
        loop {
            let p = self.run(&["query", out, k, q, &off.to_string(), "17"]);
            assert_eq!(n(&p["offset"]), off);
            let next = p["next"].as_u64();
            let total = n(&p["total"]);
            off += p["items"].as_array().unwrap().len();
            pages.push(p);
            if next.is_none() {
                assert_eq!(off, total);
                break;
            }
            assert_eq!(off, next.unwrap() as usize);
            assert!(off > 0);
        }
        let result = V::Array(pages);
        save(&self.root.join(format!("{out}-q{i}.json")), &result);
        result
    }
}
fn items(v: &V) -> Vec<&V> {
    v.as_array()
        .unwrap()
        .iter()
        .flat_map(|p| p["items"].as_array().unwrap())
        .collect()
}
fn witness(i: usize, before: &V, after: &V, src: &str, mutant: &str, book: &V) -> V {
    let rows = items(before);
    let changed = items(after);
    let location =
        |s: &str, v: &V| -> bool { s.get(n(&v["start"])..n(&v["end"])) == Some(text(&v["text"])) };
    let mut ids = vec![];
    let ok = match i {
        0 => {
            for x in &changed {
                let y = &x["occurrence"];
                if x["file"]["path"] == DOC
                    && location(src, y)
                    && y["text"] == ALIAS
                    && y["alternatives"].as_array().is_some_and(|a| {
                        a.iter().any(|id| {
                            book["aliases"].as_array().unwrap().iter().any(|x| {
                                x["definition"] == *id && x["text"] == ALIAS && location(mutant, x)
                            })
                        })
                    })
                {
                    ids.push(json!({"file":x["file"],"hit":y,"id":x["id"]}));
                }
            }
            rows.is_empty() && !ids.is_empty()
        }
        1 => {
            for x in &rows {
                let y = &x["occurrence"];
                if x["file"]["path"] == DOC && y["status"] == "bound" && location(src, y) {
                    if let Some(z) = changed.iter().find(|p| {
                        let q = &p["occurrence"];
                        q["start"] == y["start"]
                            && p["file"] == x["file"]
                            && q["status"] == "ambiguous"
                            && location(mutant, q)
                            && q["alternatives"].as_array().is_some_and(|a| {
                                a.len() >= 2
                                    && a.iter().all(|id| {
                                        let def = &book["definitions"][n(id)];
                                        def["text"] == NAME && location(mutant, def)
                                    })
                            })
                    }) {
                        ids.push(json!({"from":y,"to":z["occurrence"],"file":x["file"]}));
                    }
                }
            }
            !ids.is_empty()
        }
        2 | 3 => {
            let (file, old, new) = CASES[i];
            let which = if i == 2 { "guard" } else { "effect" };
            let select = |v: &V, s: &str, q: &str| {
                v["file"]["path"] == file
                    && v["point"][which]["text"] == q
                    && location(s, &v["point"][which])
                    && location(s, &v["point"]["decl"])
                    && text(&v["point"]["decl"]["text"]).contains(if i == 2 {
                        "::ChkArrayLit("
                    } else {
                        "::CheckVArrayWithRefType("
                    })
            };
            for a in rows.iter().filter(|x| select(x, src, old)) {
                for b in changed.iter().filter(|x| {
                    select(x, mutant, new)
                        && x["point"]["decl"] == a["point"]["decl"]
                        && x["point"][which]["start"] == a["point"][which]["start"]
                }) {
                    ids.push(json!({"file":a["file"],"from":a["point"],"to":b["point"],"old_id":a["id"],"new_id":b["id"]}));
                }
            }
            !ids.is_empty() && !changed.iter().any(|x| select(x, mutant, old))
        }
        _ => {
            for x in rows.iter().chain(changed.iter()) {
                ids.push(json!({"file":x["file"],"point":x["point"],"id":x["id"]}));
            }
            let kept = rows.iter().find(|x| {
                x["file"]["path"] == FFI
                    && text(&x["point"]["decl"]["text"]).contains("::UnsafeCheck(")
            });
            rows.iter().any(|x| {
                x["file"]["path"] == TYPE
                    && text(&x["point"]["decl"]["text"]).contains("::CheckCFuncReturnType(")
                    && location(src, &x["point"]["effect"])
            }) && rows.len() == 2
                && changed.len() == 1
                && kept.is_some_and(|x| {
                    x["point"] == changed[0]["point"] && x["file"] == changed[0]["file"]
                })
        }
    };
    json!({"ok":ok,"before_count":rows.len(),"after_count":changed.len(),"spans":ids})
}
fn rec(pass: bool, reason: &str, data: V) -> V {
    json!({"status":if pass{"pass"}else{"fail"},"reason":if pass{reason.to_string()}else{format!("未满足全部条件：{reason}，详见 observed")},"observed":data})
}
fn main() {
    let args: Vec<PathBuf> = env::args_os().map(PathBuf::from).collect();
    let out = &args[4];
    let root = out.with_extension("work");
    fs::create_dir(&root).unwrap();
    let root = root.canonicalize().unwrap();
    let (units, snap) = read(&args[1]);
    let reference = load(args[2].join("receipt.json"));
    assert_eq!(
        sha_json(&snap),
        reference["inputs"],
        "receipt is for another input"
    );
    assert_eq!(reference["summary"]["model_requests"], 0);
    fs::copy(&args[3], root.join("prod")).unwrap();
    fs::write(root.join("empty"), "[]").unwrap();
    let identity = json!({"binary":hash(fs::read(root.join("prod")).unwrap()),"checker":hash(include_bytes!("g.rs")),"rules":reference["rules"],"release":reference["release"],"input":snap["catalog"],"scope":PATHS,"limits":"isolated source projection, calls and migration are empty. Branch retrieval recalculated, point cache reused. Source overlays preserve parent locator and separately bind changed bytes.","dir":root});
    save(
        &root.join("lock.json"),
        &json!({"id":identity,"cases":CASES,"queries":QUERIES}),
    );
    let profile=format!("(version 1)(allow default)(deny network*)(deny file-read* file-write* (subpath {:?}))(allow file-read* (literal {:?}) (literal {:?}))",env::var("HOME").unwrap(),root,root.join("prod"));
    let t = Test {
        root: root.clone(),
        profile,
    };
    snapshot(&root.join("original"), &units, &snap, None);
    // Freeze independent mutations before any production result exists.
    let changes = (0..CASES.len())
        .map(|i| snapshot(&root.join(format!("m{i}")), &units, &snap, Some(i)))
        .collect::<Vec<_>>();
    save(&root.join("changes.json"), &json!(changes));
    let base = t.build("original", "cache", "initial");
    let sem = &base["semantic"];
    assert_eq!(sem["receipt"]["rules"], reference["rules"]);
    assert_eq!(sem["receipt"]["verifier"], reference["verifier"]);
    let original = (0..5).map(|i| t.query("initial", i)).collect::<Vec<_>>();
    let mut result = json!({});
    let messages = [
        "新增别名使原文中的整数字面量由零命中转为可检索候选",
        "新增同名定义使原有绑定转为歧义",
        "长度诊断守卫的比较由不等变为相等",
        "辅助函数返回元组首槽由真变假",
        "签名诊断入口撤销，外部函数体同一诊断保留",
    ];
    for i in 0..5 {
        let input = format!("m{i}");
        let cache = format!("cache{i}");
        let warm = format!("w{i}");
        let cold = format!("c{i}");
        let log = &changes[i];
        copy(&root.join("cache"), &root.join(&cache));
        let a = t.build(&input, &cache, &warm);
        let b = t.build(&input, &format!("fresh{i}"), &cold);
        let q = t.query(&warm, i);
        let same = q == t.query(&cold, i);
        let book = load(root.join(&warm).join("concepts.json"));
        let src = &units
            .iter()
            .find(|x| x.0["file"]["path"] == CASES[i].0)
            .unwrap()
            .1;
        let mut mutant = src.clone();
        let pos = n(&log["offset"]);
        mutant.replace_range(pos..pos + CASES[i].1.len(), CASES[i].2);
        let hit = witness(i, &original[i], &q, src, &mutant, &book);
        let exact = a["semantic"] == b["semantic"]
            && sem["receipt"]["release"] != a["semantic"]["receipt"]["release"];
        let pass = exact
            && same
            && hit["ok"] == true
            && n(&a["reused"]) == if i < 2 { 4 } else { 3 }
            && b["reused"] == 0;
        eprintln!("{i} {pass} {exact} {same} {}", hit["ok"]);
        result[format!("G1.{}", i + 1)] = rec(
            pass,
            messages[i],
            json!({"identity":identity,"mutation":log,"initial":base,"incremental":a,"full":b,"readback":hit,"query":QUERIES[i],"query_sha256":[sha_json(&original[i]),sha_json(&q)],"same_queries":same,"same_semantics":exact}),
        );
        save(out, &result);
    }
    let mut reversed = units.clone();
    reversed.reverse();
    snapshot(&root.join("reverse"), &reversed, &snap, None);
    let rev = t.build("reverse", "reverse-cache", "reverse-run");
    let reordered = t.build("original", "reverse-cache", "reordered");
    let restored = t.build("original", "rollback-cold", "restored");
    for (key, run, r, name, desc) in [
        (
            "G2.4",
            "reordered",
            reordered,
            "reverse-run",
            "逆序预生产各源文件后，按原冻结身份归并并查询",
        ),
        (
            "G2.5",
            "restored",
            restored,
            "w4",
            "从删除诊断的隔离副本回退，原发布仍可独立读取",
        ),
    ] {
        let mut queries = vec![];
        for i in 0..5 {
            queries.push([
                sha_json(&original[i]),
                sha_json(&t.query(run, i)),
                sha_json(&t.query("initial", i)),
            ]);
        }
        let pass = r["semantic"] == *sem
            && n(&r["reused"]) == (if key == "G2.4" { 4 } else { 0 })
            && queries.iter().all(|v| v[0] == v[1] && v[1] == v[2])
            && rev["reused"] == 0;
        result[key] = rec(
            pass,
            desc,
            json!({"identity":identity,"prior":name,"reverse":rev,"initial":base,"actual":r,"query_hashes":queries}),
        );
    }
    save(out, &result);
}
