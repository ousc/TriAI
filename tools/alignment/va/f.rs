// VA1 independent controls. Locate each source fragment by syntax anchor, length and SHA-256.
const REFERENCES: &[(&str, &str, &str, usize, &str)] = &[
    (
        "assertion",
        "src/CHIR/Optimization/RangePropagation.cpp",
        "    CJC_ASSERT(args.size() >= 2U);",
        34,
        "a804ea7016575504859b78656158e3d0dafe77f8166ff64bc703e1e96b3d09dd",
    ),
    (
        "children",
        "src/Parse/ParseAtom.cpp",
        "OwnedPtr<Expr> ParserImpl::ParseArrayLitExpr()",
        393,
        "ddfa70a68bffcf0a1be06c0f3a74367ce46d80659109ae314e8db2b9169d8894",
    ),
    (
        "comma",
        "src/Parse/ParseAtom.cpp",
        "OwnedPtr<Expr> ParserImpl::ParseArrayLitExpr()",
        280,
        "161b24ae3cb9c015eedae1c9eab7277d1bc257a28d8bd40215e336413be0ec1b",
    ),
    (
        "comment",
        "src/Sema/TypeCheckType.cpp",
        "    // The runtime gc cannot manage data of type llvm::",
        169,
        "f9d994bc8c6fc018859195227ed5fc78434110efadd3701a48c8562997517ec5",
    ),
    (
        "constant",
        "src/Sema/ConstEvaluationChecker.cpp",
        "    bool ChkArrayLit(const ArrayLit& al, bool isWeak)",
        310,
        "969f2dd2c0f178d721ab5b4ce5454c57a752eefb4d9b679791e65a0e9cf27600",
    ),
    (
        "definition",
        "include/cangjie/AST/Types.h",
        "struct VArrayTy : public Ty {",
        787,
        "9cf520c49b6213aabf934ca17d0f49fac08ad362b3189d524901651f0c7e651b",
    ),
    (
        "diagnostic",
        "src/Sema/TypeCheckBuiltinExpr.cpp",
        "        auto builder = diag.DiagnoseRefactor(DiagKindRe",
        91,
        "dca05ab00138c877a0a9ad8e4022094fbe773e3b819fd51e056a106f102707ae",
    ),
    (
        "element",
        "src/Sema/TypeCheckBuiltinExpr.cpp",
        "        if (!Check(ctx, arrayElemTy, child.get())) {",
        110,
        "fc405ba620de46e7fed31b0ae18470a6c3c28f61388fd0c1df7f79302295f7ae",
    ),
    (
        "equals",
        "src/AST/Types.cpp",
        "bool VArrayTy::operator==(const Ty& other) const",
        164,
        "ff5bd8ed28135336235c6788ed312ff9c317a398c817b2a125756e337c68dac5",
    ),
    (
        "hash",
        "src/AST/Types.cpp",
        "size_t VArrayTy::Hash() const",
        257,
        "28942461daf293a003c2222bd5ccf47b9635341c7cc0c8a0f59d2a7ef7f40b19",
    ),
    (
        "index_count",
        "src/Sema/TypeCheckExpr/SubscriptExpr.cpp",
        "    if (se.indexExprs.size() != 1) {",
        144,
        "d10f1bec20a9e0a6337d358fffa797dc6ebd0351214169babfcc8d2930345596",
    ),
    (
        "interval",
        "src/CHIR/Optimization/RangePropagation.cpp",
        "        auto ltUpperBound{ComputeRelIntBinop({indexRang",
        691,
        "6f1fdf41b52c27ed68058cafdf44e0b7ae171b728f5e6f6b9cb1dcc259315f81",
    ),
    (
        "length",
        "src/Sema/TypeCheckBuiltinExpr.cpp",
        "    if (vt && vt->size != static_cast<int64_t>(al.child",
        292,
        "3af84ac3162d9dc4366baf06d07b4ac4dc3615846bd441b27210a00e11407634",
    ),
    (
        "length_code",
        "include/cangjie/Basic/DiagRefactor/DiagnosticSema.def",
        "ERROR(sema_varray_size_match, \"mismatch 'VArray' type's",
        95,
        "00a235ecd35a137240fe7f64afabd93282402a4ad8e4c2cecc6a63b47eb4046e",
    ),
    (
        "limit",
        "src/Sema/TypeCheckType.cpp",
        "    auto [isReferenceType, type] = CheckVArrayWithRefTy",
        308,
        "74a6ea4b6022e1f2c1648900eceec28abd10d3309b3bdb49925c15cf093055f7",
    ),
    (
        "limit_code",
        "include/cangjie/Basic/DiagRefactor/DiagnosticSema.def",
        "ERROR(sema_varray_arg_type_with_reftype, \"'%s' directly",
        163,
        "ca778866e5d8291531d113751fa1e8304b72360e522ab1b7d0d62bb1814bcf1f",
    ),
    (
        "members",
        "include/cangjie/AST/Node.h",
        "struct ArrayLit : Expr {",
        435,
        "9b0501453212b457d9a3a4186b960af78734caa07c6e48ab347833a849752743",
    ),
    (
        "method",
        "include/cangjie/CHIR/Optimization/RangePropagation.h",
        "    void CheckVarrayIndex(const Ptr<IntrinsicBase>& int",
        92,
        "91b2b9cb1ac29fd1a13b22be942a9663a1a419471149ac6b478e9b42d6a473e2",
    ),
    (
        "occurrence",
        "src/CHIR/Optimization/RangePropagation.cpp",
        "                CheckVarrayIndex(intrinic, state);",
        50,
        "e5efcdbc08554bf46a40f10475b5725f25e1375bd60ec8beb0a43e110956c43d",
    ),
    (
        "ordinary",
        "src/AST/Types.cpp",
        "bool Ty::IsStructArray() const",
        308,
        "a489b6a86a268f9f5b6651270c2097d8df52ea410175248e3f1415b6d7d3ca83",
    ),
    (
        "sema",
        "src/Sema/TypeCheckBuiltinExpr.cpp",
        "bool TypeChecker::TypeCheckerImpl::ChkArrayLit(ASTConte",
        2071,
        "efc1638b34d08ef8401c0a6cce984470e5d4c75b8af4bd7f60aad7e72cb9ef9a",
    ),
];
use serde_json::{json, Value as V};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::Path,
    process::Command,
};
type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;
const PIN: &str = "0d0f7fa59525ec82ab6860d2a4849dc3f9bded58";
fn sha(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn read(path: &Path) -> Result<V> {
    Ok(serde_json::from_reader(File::open(path)?)?)
}
fn controls(input: &Path) -> Result<BTreeMap<String, V>> {
    let snap = read(&input.join("snapshot.json"))?;
    let catalog = fs::read(input.join("catalog.jsonl"))?;
    if snap["catalog"] != sha(&catalog) {
        return Err("catalog integrity".into());
    }
    let mut f = File::open(input.join("inputs.bin"))?;
    let mut out = BTreeMap::new();
    let paths: BTreeSet<&str> = REFERENCES.iter().map(|r| r.1).collect();
    for l in std::str::from_utf8(&catalog)?.lines() {
        if !l.contains(PIN) {
            continue;
        }
        let record: V = serde_json::from_str(l)?;
        let file = &record["file"];
        let path = file["path"].as_str().ok_or("missing path")?;
        if file["commit"] != PIN || file["repo"] != "compiler" || !paths.contains(path) {
            continue;
        }
        let mut data = vec![0; record["size"].as_u64().ok_or("size")? as usize];
        f.seek(SeekFrom::Start(record["offset"].as_u64().ok_or("offset")?))?;
        f.read_exact(&mut data)?;
        if sha(&data) != record["hash"] {
            return Err("object digest".into());
        }
        let raw = std::str::from_utf8(&data)?;
        for &(key, _, prefix, len, hash) in REFERENCES.iter().filter(|r| r.1 == path) {
            let hits: Vec<_> = raw
                .match_indices(prefix)
                .filter_map(|(n, _)| {
                    let text = raw.get(n..n + len)?;
                    (sha(text.as_bytes()) == hash).then_some((n, text))
                })
                .collect();
            if hits.len() != 1 {
                return Err(format!("ambiguous or absent {key}").into());
            }
            let (start, text) = hits[0];
            let loc = json!({"text":text,"digest":hash,"start":start,"end":start+len,"object":record["hash"],
                "file":file,"line":raw[..start].bytes().filter(|&c|c==10).count()+1});
            if out.insert(key.to_string(), loc).is_some() {
                return Err("duplicate control".into());
            }
        }
    }
    if out.len() != REFERENCES.len() {
        return Err("missing controls".into());
    }
    Ok(out)
}
const SIGNATURE: &str =
    "bool TypeChecker::TypeCheckerImpl::ChkArrayLit(ASTContext& ctx, ModalTy target, ArrayLit& al)";
// item, negative claim, positive claim, denied witness, control witness,
// expected operand/declaration, ancillary source for each polarity, section anchor.
const CASES: [(&str, &str, &str, &str, &str, &str, &str, &str, &str); 10] = [
    (
        "F1.1",
        "collection_insert",
        "collection_insert",
        "comma",
        "children",
        "Expr",
        "members",
        "members",
        "Array 长度一致",
    ),
    (
        "F1.2",
        "member_mismatch_diagnostic",
        "member_mismatch_diagnostic",
        "element",
        "length",
        "size",
        "length_code",
        "length_code",
        "Array 长度一致",
    ),
    (
        "F1.3",
        "declaration",
        "declaration",
        "constant",
        "sema",
        SIGNATURE,
        "",
        "",
        "Array 长度一致",
    ),
    (
        "F1.4",
        "member_equality_return",
        "member_equality_return",
        "hash",
        "equals",
        "",
        "",
        "",
        "标注长度不相等",
    ),
    (
        "F1.5",
        "interval_test",
        "interval_test",
        "index_count",
        "interval",
        "",
        "",
        "",
        "索引大于或等于",
    ),
    (
        "F2.1",
        "type_definition",
        "type_definition",
        "ordinary",
        "definition",
        "VArrayTy",
        "",
        "",
        "VArray",
    ),
    (
        "F2.2",
        "diagnostic_construction",
        "diagnostic_construction",
        "assertion",
        "diagnostic",
        "",
        "length_code",
        "length_code",
        "编译",
    ),
    (
        "F2.3",
        "execution",
        "comment",
        "comment",
        "comment",
        "",
        "",
        "",
        "",
    ),
    (
        "F2.4",
        "link_binding",
        "occurrence",
        "occurrence",
        "occurrence",
        "CheckVarrayIndex",
        "method",
        "",
        "",
    ),
    (
        "F2.5",
        "normative_prohibition",
        "conditional_restriction",
        "limit",
        "limit",
        "",
        "",
        "limit_code",
        "",
    ),
];

// Compare every confirmed support, not only the top twenty or score totals.
fn check_pairs(run: &Path, receipt: &V, requests: &[V]) -> Result<(usize, usize, Vec<V>)> {
    let mut duties = BTreeMap::new();
    for l in BufReader::new(File::open(run.join("duties.jsonl"))?).lines() {
        let row: V = serde_json::from_str(&l?)?;
        duties.insert(
            row["id"].as_u64().ok_or("duty id")?,
            row["duty"]["span"]["text"]
                .as_str()
                .ok_or("duty text")?
                .to_string(),
        );
    }
    let mut confirmed = BTreeMap::<u64, Vec<V>>::new();
    let mut total = 0;
    for l in BufReader::new(File::open(run.join("pairs.jsonl"))?).lines() {
        let line = l?;
        total += 1;
        let row: V = serde_json::from_str(&line)?;
        match row["pair"]["status"].as_str() {
            Some("candidate" | "rejected" | "unknown") => continue,
            Some("local_support" | "confirmed" | "verified") => (),
            _ => return Err("unknown relation status".into()),
        }
        confirmed
            .entry(row["point"].as_u64().ok_or("point id")?)
            .or_default()
            .push(row);
    }
    if receipt["summary"]["pairs"] != total {
        return Err("pair count mismatch".into());
    }
    let mut failures = vec![json!([]); 10];
    let mut checked = 0;
    if !confirmed.is_empty() {
        for l in BufReader::new(File::open(run.join("points.jsonl"))?).lines() {
            let point: V = serde_json::from_str(&l?)?;
            let Some(rows) = confirmed.remove(&point["id"].as_u64().ok_or("point id")?) else {
                continue;
            };
            for row in rows {
                checked += 1;
                let duty = duties
                    .get(&row["duty"].as_u64().ok_or("duty")?)
                    .ok_or("missing duty")?;
                for (i, (_, _, _, _, _, _, _, _, needle)) in CASES.iter().enumerate() {
                    let witness = &requests[2 * i]["witness"];
                    if point["file"] != witness["file"] || !duty.contains(needle) {
                        continue;
                    }
                    if i >= 7 && row["scope"] == "source-local only" {
                        continue;
                    }
                    if ["guard", "effect"].iter().any(|&slot| {
                        let s = &point["point"][slot];
                        s["start"].as_u64() < witness["end"].as_u64()
                            && s["end"].as_u64() > witness["start"].as_u64()
                    }) {
                        failures[i].as_array_mut().unwrap().push(
                            json!({"duty":row["duty"],"point":row["point"],"trace":row["trace"]}),
                        )
                    }
                }
            }
        }
        if !confirmed.is_empty() {
            return Err("missing confirmed points".into());
        }
    }
    Ok((total, checked, failures))
}

fn main() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let (input, run, prod, out) = (
        Path::new(&args[1]),
        Path::new(&args[2]),
        Path::new(&args[3]),
        Path::new(&args[4]),
    );
    let refs = controls(input)?;
    let mut requests = vec![];
    for &(_, neg, pos, bad, good, target, n, p, _) in &CASES {
        for (claim, key, c) in [(neg, bad, n), (pos, good, p)] {
            requests.push(json!({"claim":claim,"witness":refs[key],"context":refs.get(c),"target":target,"projection":"children"}));
        }
    }
    let path = out.with_extension("injections.json");
    fs::write(&path, serde_json::to_vec_pretty(&requests)?)?;
    let evidence_hash = sha(&fs::read(&path)?);
    let bin = sha(&fs::read(prod)?);
    let response = Command::new(prod).arg("verify").arg(&path).output()?;
    if !response.status.success() {
        return Err(String::from_utf8_lossy(&response.stderr)
            .into_owned()
            .into());
    }
    let verdicts: Vec<V> = serde_json::from_slice(&response.stdout)?;
    if verdicts.len() != requests.len() {
        return Err("verification batch mismatch".into());
    }
    let receipt = read(&run.join("receipt.json"))?;
    let (pairs, confirmed, failures) = check_pairs(run, &receipt, &requests)?;
    let mut results = json!({});
    for (i, &(id, neg, pos, _, _, _, _, _, _)) in CASES.iter().enumerate() {
        let denied = &verdicts[2 * i];
        let control = &verdicts[2 * i + 1];
        let valid = [(denied, neg, 2 * i), (control, pos, 2 * i + 1)]
            .iter()
            .all(|&(v, c, n)| {
                v["level"] == c
                    && v["reason"].as_str().is_some_and(|x| !x.is_empty())
                    && ["object", "start", "end", "digest"]
                        .iter()
                        .all(|&k| v[k] == requests[n]["witness"][k])
            });
        let negative = if !failures[i].as_array().unwrap().is_empty() {
            "confirmed"
        } else {
            denied["status"].as_str().unwrap_or("not_run")
        };
        let passed = valid
            && matches!(negative, "rejected" | "unresolved")
            && control["status"] == "confirmed";
        results[id] = json!({"status":if passed{"pass"}else{"fail"},"negative":negative,
            "reason":format!("negative {}: {}; control {}: {}",neg,denied["reason"],pos,control["reason"]),
            "observed":{"negative_input":requests[2*i],"control_input":requests[2*i+1],"negative_result":denied,"control_result":control,
             "forbidden_pairs":failures[i],"total_pairs":pairs,"confirmed_checked":confirmed,"release":receipt["release"],
             "rules":receipt["rules"],"verifier_binary":bin,"injections_sha256":evidence_hash}});
    }
    fs::write(out, serde_json::to_vec_pretty(&results)?)?;
    Ok(())
}
