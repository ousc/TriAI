//! VA1 inspection process: compile independently of triai-analysis.
//! Reference is resolved and verified before the first production file opens.
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap as Map, BTreeSet as Set},
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::Path,
    process::Command,
};
type R<T> = Result<T, Box<dyn std::error::Error>>;
const PIN: &str = "8316ab3bba95b282145d8611dd80c2ec501e0642";
const CORPUS: &str = "3037f8f818727fceb582c4ef045ee2306e09cd94d9841426483a16963fe782d7";
const TITLES: [&str; 5] = ["词法结构", "类型", "跨语言互操作", "常量求值", "仓颉语法"];
const ANCHORS:[&[&str];5]=[
 &["| var       | VArray       | where      |"],
 &["### VArray 类型:en{VArray Type}:","使用泛型类型 `VArray<T, $N>` 表示 `VArray` 类型","`VArray` 同样可以使用 `Array` 字面量来创建新的实例","`VArray` 的长度必须为 `Int64` 的字面量类型","1. `VArray<T, $N>` 中的元素是有序的","`VArray<Int32, $5>` 和 `VArray<Float64, $5>`"],
 &["仓颉使用 `VArray` 类型与 C 数组类型映射。当 `VArray<T, $N>` 中的元素类型 `T` 满足`CType`约束时"],
 &["let c: VArray<Int64, $0> = [] // 正确","let c: VArray<Int64, $0> = [] // ok"],
 &["VARRAY: 'VArray';","| varrayType","\nvarrayType\n",": VARRAY NL* LT NL* type NL* COMMA NL* DOLLAR literalConstant NL* GT"]
];
fn digest(x: impl AsRef<[u8]>) -> String {
    format!("{:x}", Sha256::digest(x))
}
struct Doc {
    file: Value,
    oid: String,
    hash: String,
    s: String,
    expected: Vec<(usize, usize)>,
    anchors: Vec<usize>,
}
fn lock(input: &Path) -> R<Map<String, Doc>> {
    let mut files = Map::new();
    let mut hashes = vec![];
    let mut pack = File::open(input.join("inputs.bin"))?;
    for l in BufReader::new(File::open(input.join("catalog.jsonl"))?).lines() {
        let item: Value = serde_json::from_str(&l?)?;
        if item["role"] != "document" {
            continue;
        }
        let f = &item["file"];
        if f["commit"] != PIN {
            return Err("wrong specification revision".into());
        }
        pack.seek(SeekFrom::Start(item["offset"].as_u64().ok_or("offset")?))?;
        let mut data = vec![0; num(&item, "size")?];
        pack.read_exact(&mut data)?;
        let hash = digest(&data);
        if item["hash"] != hash {
            return Err("raw document hash".into());
        }
        hashes.push(hash.clone());
        let s = String::from_utf8(data)?;
        let title = s
            .lines()
            .next()
            .ok_or("no title")?
            .split(":en{")
            .next()
            .unwrap()
            .trim_start_matches('#')
            .trim()
            .to_string();
        let mut anchors = vec![];
        if let Some(k) = TITLES.iter().position(|a| *a == title) {
            for needle in ANCHORS[k] {
                let mut hits = s.match_indices(needle);
                let pos = hits.next().ok_or(format!("anchor missing {needle}"))?.0
                    + usize::from(needle.starts_with('\n'));
                if hits.next().is_some() {
                    return Err(format!("ambiguous anchor {needle}").into());
                }
                anchors.push(1 + s.as_bytes()[..pos].iter().filter(|&&b| b == 10).count())
            }
        }
        let expected = s
            .as_bytes()
            .windows(6)
            .enumerate()
            .filter_map(|(i, b)| b.eq_ignore_ascii_case(b"varray").then_some((i, i + 6)))
            .collect();
        if files
            .insert(
                title,
                Doc {
                    file: f.clone(),
                    s,
                    hash,
                    oid: item["oid"].as_str().ok_or("oid")?.into(),
                    expected,
                    anchors,
                },
            )
            .is_some()
        {
            return Err("duplicate title".into());
        }
    }
    hashes.sort();
    if files.len() != 18
        || digest(hashes.concat()) != CORPUS
        || !TITLES.iter().all(|t| files.contains_key(*t))
    {
        return Err("incompatible sources".into());
    }
    Ok(files)
}
fn num(v: &Value, k: &str) -> R<usize> {
    Ok(v[k].as_u64().ok_or(format!("missing {k}"))? as usize)
}

fn out(report: &mut Value, k: &str, ok: bool, what: &str, e: Value) {
    report[k] = json!({"status":if ok{"pass"}else{"fail"},"reason":format!("{} · {}",what,if ok{"符合"}else{"缺失或不符"}),"observed":e});
}
fn array(v: &Value) -> &[Value] {
    v.as_array().map(|x| x.as_slice()).unwrap_or_default()
}
fn n(v: &Value) -> usize {
    v.as_u64().map(|x| x as usize).unwrap_or(usize::MAX)
}
fn pages(
    prod: &str,
    root: &Path,
    did: usize,
    limit: usize,
    doc: &Value,
    definition: &Value,
    occ: &[Value],
) -> R<Vec<usize>> {
    let mut ids = vec![];
    loop {
        let result = Command::new(prod)
            .arg("query")
            .arg(root)
            .args([
                "definition",
                &did.to_string(),
                &ids.len().to_string(),
                &limit.to_string(),
            ])
            .output()?;
        if !result.status.success() {
            return Err(String::from_utf8_lossy(&result.stderr).into_owned().into());
        }
        let page: Value = serde_json::from_slice(&result.stdout)?;
        if page["offset"] != ids.len()
            || page["limit"] != limit
            || array(&page["items"]).len() > limit
        {
            return Err("bad page position".into());
        }
        for v in array(&page["items"]) {
            let id = num(v, "id")?;
            if occ.get(id) != Some(&v["occurrence"])
                || v["definition"]["span"] != *definition
                || v["definition"]["file"] != *doc
                || v["definition"]["id"] != did
                || v["file"] != *doc
                || ids.contains(&id)
            {
                return Err("wrong or repeated member".into());
            }
            ids.push(id)
        }
        if page["next"].is_null() {
            if page["total"] != ids.len() {
                return Err("wrong total".into());
            }
            return Ok(ids);
        }
        if page["next"] != ids.len() || array(&page["items"]).is_empty() || ids.len() >= occ.len() {
            return Err("cursor".into());
        }
    }
}
fn read(p: &Path) -> R<Value> {
    Ok(serde_json::from_reader(BufReader::new(File::open(p)?))?)
}
fn verify(input: &Path, root: &Path, prod: &str) -> R<Value> {
    let refs = lock(input)?;
    let mut report = json!({});
    let view = read(&root.join("concepts.json"))?;
    let docs = array(&view["docs"]);
    let occ = array(&view["occurrences"]);
    let duties: Vec<Value> = BufReader::new(File::open(root.join("duties.jsonl"))?)
        .lines()
        .map(|s| serde_json::from_str(&s.unwrap()))
        .collect::<Result<_, _>>()?;
    let mut locations = Map::new();
    let mut rest = vec![];
    let mut all = true;
    for (title, d) in &refs {
        let matches = docs
            .iter()
            .enumerate()
            .filter(|(_, f)| **f == d.file)
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        let id = matches.first().copied().unwrap_or(usize::MAX);
        locations.insert(title.as_str(), id);
        let mut actual = vec![];
        let mut invalid = vec![];
        for (i, v) in occ.iter().enumerate().filter(|(_, v)| {
            n(&v["doc"]) == id
                && v["text"]
                    .as_str()
                    .is_some_and(|x| x.eq_ignore_ascii_case("VArray"))
        }) {
            let (a, b) = (num(v, "start")?, num(v, "end")?);
            actual.push((a, b));
            let interior = |i: usize| {
                d.s.as_bytes()
                    .get(i)
                    .is_some_and(|c| c.is_ascii_alphanumeric() || *c == 95)
            };
            if d.s.get(a..b) != v["text"].as_str()
                || n(&v["line"])
                    != d.s.as_bytes()[..a.min(d.s.len())]
                        .iter()
                        .filter(|&&c| c == 10)
                        .count()
                        + 1
                || ((interior(a.wrapping_sub(1)) || interior(b))
                    && (v["role"] != "fragment"
                        || !v["definition"].is_null()
                        || v["reason"] != "embedded_identifier"))
            {
                invalid.push(i)
            }
        }
        actual.sort_unstable();
        let pass = matches.len() == 1 && d.expected == actual && invalid.is_empty();
        let ev = json!({"file":d.file,"object":d.oid,"sha256":d.hash,"expected":d.expected,"actual":actual,"invalid":invalid,"matches":matches});
        if let Some(col) = TITLES.iter().position(|x| x == title) {
            out(
                &mut report,
                &format!("A1.{}", col + 1),
                pass,
                "独立 UTF-8 字节区间及复合名分类",
                ev,
            )
        } else {
            all &= pass;
            rest.push(ev)
        }
    }
    out(
        &mut report,
        "A3.1",
        all,
        "其他源文逐对象逐区间对账",
        json!(rest),
    );
    let line = |k: usize, j: usize| refs[TITLES[k]].anchors[j];
    let hits = |k: usize, j: usize, name: &str| {
        occ.iter()
            .enumerate()
            .filter(|(_, v)| {
                v["doc"] == locations[TITLES[k]]
                    && v["line"] == line(k, j)
                    && v["text"]
                        .as_str()
                        .is_some_and(|x| x.eq_ignore_ascii_case(name))
            })
            .map(|(i, _)| i)
            .collect::<Vec<_>>()
    };
    let evidence = |k: usize, indices: &[usize]| json!({"sha256":refs[TITLES[k]].hash,"anchors":refs[TITLES[k]].anchors,"occurrences":indices.iter().map(|&i|json!({"id":i,"row":occ[i]})).collect::<Vec<_>>()});
    let h = hits(0, 0, "VArray");
    out(
        &mut report,
        "A2.1",
        h.len() == 1 && occ[h[0]]["role"] == "keyword",
        "关键字表",
        evidence(0, &h),
    );
    let def = hits(1, 1, "VArray")
        .into_iter()
        .find(|&i| occ[i]["status"] == "constructor_definition" && occ[i]["role"] == "definition");
    let did = def.map(|i| n(&occ[i]["definition"])).unwrap_or(usize::MAX);
    let definition = array(&view["definitions"])
        .get(did)
        .cloned()
        .unwrap_or_default();
    let has = |i: usize, action: &str| {
        array(&occ[i]["duties"]).iter().any(|x| {
            duties.get(n(x)).is_some_and(|record| {
                let d = &record["duty"];
                let span = &d["span"];
                let doc = &docs[n(&occ[i]["doc"])];
                d["action"] == action
                    && d["subject"] == "VArray"
                    && record["file"] == *doc
                    && n(&span["start"]) <= n(&occ[i]["start"])
                    && n(&span["end"]) >= n(&occ[i]["end"])
                    && refs.values().any(|r| {
                        r.file == *doc
                            && r.s.get(n(&span["start"])..n(&span["end"])) == span["text"].as_str()
                    })
            })
        })
    };
    let h = (0..4)
        .flat_map(|j| hits(1, j, "VArray"))
        .collect::<Vec<_>>();
    out(
        &mut report,
        "A2.2",
        def.is_some()
            && definition["text"] == "VArray"
            && definition["line"] == line(1, 1)
            && hits(1, 0, "VArray")
                .iter()
                .any(|&i| occ[i]["role"] == "heading")
            && hits(1, 2, "VArray").iter().any(|&i| has(i, "construct"))
            && hits(1, 3, "VArray").iter().any(|&i| has(i, "length")),
        "类型定义、字面量构造及长度",
        evidence(1, &h),
    );
    let h = hits(2, 0, "VArray");
    out(
        &mut report,
        "A2.3",
        h.iter().any(|&i| {
            has(i, "constraint")
                && array(&occ[i]["duties"]).iter().any(|x| {
                    let d = &duties[n(x)]["duty"];
                    d["span"]["text"]
                        .as_str()
                        .is_some_and(|t| t.contains("CType"))
                        && array(&d["roles"]).iter().any(|r| r["kind"] == "element")
                })
        }),
        "互操作约束中的元素角色",
        evidence(2, &h),
    );
    let h = (0..2)
        .flat_map(|j| hits(3, j, "VArray"))
        .collect::<Vec<_>>();
    out(
        &mut report,
        "A2.4",
        h.len() == 2
            && h.iter().all(|&i| {
                occ[i]["role"] == "example"
                    && array(&occ[i]["duties"]).is_empty()
                    && occ[i]["definition"].is_null()
            }),
        "常量求值代码示例不作规范支持",
        evidence(3, &h),
    );
    let mut grammar = vec![];
    let grammar_ok = [
        ("VARRAY", "VARRAY", 0, 3),
        ("varrayType", "varrayType", 2, 1),
    ]
    .iter()
    .all(|&(a, b, j, k)| {
        let defs = hits(4, j, a);
        let uses = hits(4, k, b);
        grammar.extend(&defs);
        grammar.extend(&uses);
        defs.iter().any(|&x| {
            occ[x]["text"] == a
                && occ[x]["role"] == "definition"
                && occ[x]["status"] == "production"
                && uses.iter().any(|&y| {
                    occ[y]["text"] == b
                        && occ[y]["role"] == "grammar"
                        && (occ[y]["definition"] == occ[x]["definition"]
                            || array(&occ[y]["alternatives"]).contains(&occ[x]["definition"]))
                })
        })
    });
    out(
        &mut report,
        "A2.5",
        grammar_ok,
        "词法及类型产生式的定义和引用",
        evidence(4, &grammar),
    );
    let mut pairs = vec![];
    let mut aligned = true;
    for (k, j, en) in [(1, 3, line(1, 3) + 3), (3, 0, line(3, 1))] {
        let a = hits(k, j, "VArray");
        let b = occ
            .iter()
            .enumerate()
            .filter(|(_, v)| {
                v["doc"] == locations[TITLES[k]] && v["line"] == en && v["text"] == "VArray"
            })
            .map(|(i, _)| i)
            .collect::<Vec<_>>();
        let links = array(&view["parallel"])
            .iter()
            .filter(|v| {
                v["doc"] == locations[TITLES[k]]
                    && v["source"] == line(k, j)
                    && array(&v["translations"]).iter().any(|u| *u == en)
            })
            .collect::<Vec<_>>();
        let text = refs[TITLES[k]].s.lines().nth(en - 1).unwrap_or_default();
        aligned &= !a.is_empty()
            && !b.is_empty()
            && links.len() == 1
            && a.iter().all(|&i| occ[i]["language"] == "source")
            && b.iter()
                .all(|&i| occ[i]["language"] == "en" && array(&occ[i]["duties"]).is_empty())
            && (k != 1 || text.contains("The length of a `VArray` must be an `Int64`"));
        pairs.push(
            json!({"source":evidence(k,&a),"translation":evidence(k,&b),"link":links,"text":text}),
        );
    }
    out(
        &mut report,
        "A3.2",
        aligned,
        "双语条款及示例各保留出处，译文不独立计证",
        json!(pairs),
    );
    let originals = docs.len() == refs.len()
        && refs
            .values()
            .all(|d| docs.iter().filter(|x| **x == d.file).count() == 1)
        && duties.iter().all(|d| docs.contains(&d["file"]))
        && occ.iter().all(|o| n(&o["doc"]) < docs.len());
    out(
        &mut report,
        "A3.3",
        originals,
        "唯一源文件清单与全部义务来源",
        json!({"docs":docs,"duty_count":duties.len()}),
    );
    let mut apps = vec![];
    let mut ok = true;
    for (j, t, v) in [(1, "T", "$N"), (5, "Int32", "$5"), (5, "Float64", "$5")] {
        let ids = hits(1, j, "VArray");
        let valid = array(&view["applications"])
            .iter()
            .filter(|app| {
                let i = n(&app["occurrence"]);
                if !ids.contains(&i)
                    || (j == 1 && Some(i) != def)
                    || (j != 1 && occ[i]["role"] == "definition")
                {
                    return false;
                }
                let args = array(&app["arguments"]);
                let raw = &refs[TITLES[1]].s;
                args.len() == 2
                    && args[0]["text"] == t
                    && args[1]["text"] == v
                    && args[0]["kind"] == "type_candidate"
                    && args[1]["kind"] == "value"
                    && args
                        .iter()
                        .all(|a| raw.get(n(&a["start"])..n(&a["end"])) == a["text"].as_str())
                    && raw.get(n(&occ[i]["start"])..n(&app["end"]))
                        == Some(format!("VArray<{t}, {v}>").as_str())
            })
            .collect::<Vec<_>>();
        ok &= !valid.is_empty();
        apps.push(json!({"type":t,"value":v,"apps":valid,"hits":evidence(1,&ids)}));
    }
    out(
        &mut report,
        "A3.4",
        ok,
        "构造器及两种具体实例的类型与值参数",
        json!(apps),
    );
    let expected = occ
        .iter()
        .enumerate()
        .filter_map(|(i, v)| (v["definition"] == did).then_some(i))
        .collect::<Set<_>>();
    let mut reverse = def.is_some()
        && did != usize::MAX
        && [3, 4]
            .iter()
            .all(|&j| hits(1, j, "VArray").iter().any(|i| expected.contains(i)));
    let mut actual = vec![];
    if did != usize::MAX {
        for limit in [1, 17] {
            match pages(
                prod,
                root,
                did,
                limit,
                &docs[locations[TITLES[1]]],
                &definition,
                occ,
            ) {
                Ok(ids) => {
                    reverse &= ids.iter().copied().collect::<Set<_>>() == expected;
                    actual.push(json!({"limit":limit,"ids":ids}))
                }
                Err(e) => {
                    reverse = false;
                    actual.push(json!({"limit":limit,"error":e.to_string()}))
                }
            }
        }
    }
    out(
        &mut report,
        "A3.5",
        reverse,
        "按定义身份反查，核对页长 1 和 17 的完整成员",
        json!({"id":did,"definition":definition,"expected":expected,"actual":actual}),
    );
    Ok(report)
}
fn main() -> R<()> {
    let args = std::env::args().collect::<Vec<_>>();
    if args.len() != 5 {
        return Err("INPUT_DIR RUN_DIR PROD_BINARY OUT_JSON".into());
    }
    let report = verify(Path::new(&args[1]), Path::new(&args[2]), &args[3]).unwrap_or_else(|e| {
        let mut report = json!({});
        for i in 1..=3 {
            for j in 1..=5 {
                report[format!("A{i}.{j}")] =
                    json!({"status":"error","reason":e.to_string(),"observed":null});
            }
        }
        report
    });
    fs::write(&args[4], serde_json::to_vec_pretty(&report)?)?;
    Ok(())
}
