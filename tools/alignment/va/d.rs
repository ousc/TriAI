// VA1 D. Independent static reference evaluator. No production module imports.
// Byte coordinates are found in the raw archive, never from ranked hits.
use serde_json::{json, Value as V};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::Path,
};
const RULE: &str = "VA1/D/2026-12-30/1";
const SPEC: &str = "8316ab3bba95b282145d8611dd80c2ec501e0642";
const COMP: &str = "0d0f7fa59525ec82ab6860d2a4849dc3f9bded58";
const LENGTH: &str = "且必须与提供的字面量 Array 长度一致";
const IDENTITY: &str = "或 `$N` 标注长度不相等时";
const INDEX: &str = "索引值的表达式，它们的类型均为 `Int64`";
const RANGE: &str = "如果提供的索引大于或等于其长度";
const EXCEPTION: &str = "否则在运行时抛出异常";
const ELEMENT: &str = "中的元素类型 `T` 满足`CType`约束时";
const UNIT: &str = "`Unit` 类型仅可作为 `CFunc` 中的返回类型和 `CPointer` 的泛型参数";
const RETURN: &str = "但不允许为返回类型";
const PARAM: &str = "`VArray` 允许作为 CFunc 签名的参数类型";
const L: &str = "bool TypeChecker::TypeCheckerImpl::ChkArrayLit(";
const EQ: &str = "bool VArrayTy::operator==(const Ty& other) const";
const I: &str = "bool TypeChecker::TypeCheckerImpl::ChkVArrayAccess(";
const R: &str = "void RangePropagation::CheckVarrayIndex(";
const G: &str = "void IRBuilder2::CallIntrinsicIndexCheck(";
const C: &str = "bool Ty::IsMetCType() const";
const F: &str = "void TypeChecker::TypeCheckerImpl::CheckCFuncReturnType(";
const X: &str = "void TypeChecker::TypeCheckerImpl::UnsafeCheck(const FuncBody& fb)";
const GUARD: &str = "vt->size != static_cast<int64_t>(al.children.size())";
const SAME: &str = "q && typeArgs == q->typeArgs && size == q->size";
const RANGE_TEST: &str = "ltUpperBound.IsFalse() || geLowerBound.IsFalse()";
const ELEM_TEST: &str = "!typeArgs[0]->IsUnit() && typeArgs[0]->IsMetCType()";
const RET_GUARD: &str = "Is<VArrayTy>(ty.Ty())";
const EXT_GUARD: &str = "Is<VArrayTy>(fb.retType->DataTy())";
const ERR: &str = "sema_varray_in_cfunc";
type Check = (
    &'static str,
    &'static str,
    &'static str,
    &'static [&'static str],
    &'static str,
);
const CASES: &[Check] = &[
    (
        "D1.1",
        L,
        LENGTH,
        &[
            GUARD,
            "DynamicCast<VArrayTy*>(targetTy.Ty())",
            "UnboxOptionType(target)",
        ],
        "target.size != literal count; forbid comma count",
    ),
    (
        "D1.2",
        L,
        LENGTH,
        &[GUARD, "ArrayLit& al", "al.children.size()"],
        "literal.children.size; forbid separator size",
    ),
    (
        "D1.3",
        L,
        LENGTH,
        &[GUARD, "static_cast<int64_t>(al.children.size())"],
        "signed 64 with preservation domain or gap",
    ),
    (
        "D1.4",
        L,
        LENGTH,
        &["vt && vt->size !=", GUARD],
        "true nonnull and mismatch, never equality",
    ),
    (
        "D1.5",
        L,
        LENGTH,
        &[
            GUARD,
            "sema_varray_size_match",
            "!Check(ctx, arrayElemTy, child.get())",
            "matched = false",
        ],
        "length diagnostic vs element rejection",
    ),
    (
        "D2.1",
        EQ,
        IDENTITY,
        &[SAME, "dynamic_cast<const VArrayTy*>(&other)"],
        "receiver vs cast operand, not hash",
    ),
    (
        "D2.2",
        EQ,
        IDENTITY,
        &[SAME],
        "both equalities and successful cast, never disjunction",
    ),
    (
        "D2.3",
        I,
        INDEX,
        &[
            "se.indexExprs.size() != 1",
            "sema_varray_subscript_num",
            "return false",
        ],
        "count failure, not index bound",
    ),
    (
        "D2.4",
        I,
        INDEX,
        &[
            "!Check(ctx, i64, idxExpr)",
            "GetPrimitiveTy(TypeKind::TYPE_INT64)",
            "se.indexExprs[0].get()",
            "return false",
        ],
        "index type test fails",
    ),
    (
        "D2.5",
        I,
        INDEX,
        &[
            "DiagSuppressor ds(diag)",
            "ds.ReportDiag()",
            "!ds.HasError()",
        ],
        "suppression vs report",
    ),
    (
        "D3.1",
        R,
        RANGE,
        &[
            "CHIR::IntrinsicKind::VARRAY_GET ? 1U : 2U",
            "VARRAY_SET",
            "i = begin",
        ],
        "read 1 write 2",
    ),
    (
        "D3.2",
        R,
        RANGE,
        &[
            "sizes[i - begin]",
            "args[i]",
            "GetVArraySizeList(args[0]->GetType())",
        ],
        "dimension i-begin vs argument i",
    ),
    (
        "D3.3",
        R,
        RANGE,
        &["indexRange.IsTop()", "continue;"],
        "skip unknown",
    ),
    (
        "D3.4",
        R,
        RANGE,
        &[
            RANGE_TEST,
            "indexRange, varraySizeNode, index, nullptr, BinaryExprKind::LT",
            "chir_idx_out_of_bounds",
        ],
        "upper comparison definitely false, not unknown",
    ),
    (
        "D3.5",
        G,
        EXCEPTION,
        &[
            "CreateICmpSLT(index, zero)",
            "CreateICmpSGE(index, len)",
            "CreateOr(cmpZero, cmpLen)",
            "CreateCondBr(isThrow, thenBB, elseBB)",
            "SetInsertPoint(thenBB)",
            "CreateOutOfBoundException()",
        ],
        "signed disjunction; negative side implementation only",
    ),
    (
        "D4.1",
        C,
        ELEMENT,
        &[ELEM_TEST, "Is<VArrayTy>(*this)"],
        "recursive and nonunit",
    ),
    (
        "D4.2",
        C,
        UNIT,
        &[ELEM_TEST, "func.retTy->IsMetCType()", "!param->IsUnit()"],
        "Unit permitted locations reverse evidence",
    ),
    (
        "D4.3",
        F,
        RETURN,
        &[RET_GUARD, ERR],
        "return forbidden, parameter permitted",
    ),
    (
        "D4.4",
        F,
        RETURN,
        &[
            "!ty->IsMetCType() || ty->HasGeneric()",
            RET_GUARD,
            "sema_invalid_cfunc_return_type",
            ERR,
        ],
        "earlier generic/non-C rejection wins",
    ),
    (
        "D4.5",
        X,
        RETURN,
        &[
            "!arktsDecl",
            "!Native::FFI::ArkTS::IsGatedArkTSDecl(*fb.funcDecl)",
            "TestAttr(Attribute::FOREIGN)",
            "HasAnno(AnnotationKind::ARKTS)",
            EXT_GUARD,
            ERR,
        ],
        "both ArkTS exclusions",
    ),
];
fn digest(bytes: &[u8]) -> String {
    format!("{:x}", Sha256::digest(bytes))
}
fn rows(p: &Path) -> impl Iterator<Item = V> {
    BufReader::new(File::open(p).unwrap())
        .lines()
        .map(|line| serde_json::from_str(&line.unwrap()).unwrap())
}
fn u(v: &V) -> usize {
    v.as_u64().unwrap_or(u64::MAX) as usize
}
fn t(v: &V) -> &str {
    v.as_str().unwrap_or("")
}
fn at(s: &str, a: usize, b: usize) -> V {
    json!({"start":a,"end":b,"line":s[..a].bytes().filter(|x|*x==10).count()+1,"text":&s[a..b]})
}
fn references(input: &Path) -> V {
    let mut bin = File::open(input.join("inputs.bin")).unwrap();
    let mut anchors = BTreeMap::new();
    let mut found = BTreeMap::new();
    for row in rows(&input.join("catalog.jsonl")) {
        let doc = row["role"] == "document";
        let file = &row["file"];
        if !(doc && file["repo"] == "app" || file["repo"] == "compiler" && row["role"] == "source")
        {
            continue;
        }
        assert_eq!(t(&file["commit"]), if doc { SPEC } else { COMP });
        let mut buf = vec![0; u(&row["size"])];
        bin.seek(SeekFrom::Start(row["offset"].as_u64().unwrap()))
            .unwrap();
        bin.read_exact(&mut buf).unwrap();
        assert_eq!(digest(&buf), row["hash"]);
        let src = std::str::from_utf8(&buf).unwrap();
        let terms = if doc {
            CASES
                .iter()
                .map(|r| r.2)
                .chain([PARAM])
                .collect::<BTreeSet<_>>()
        } else {
            CASES.iter().map(|r| r.1).collect()
        };
        for term in terms {
            for (a, _) in src.match_indices(term) {
                let end = if doc {
                    a + term.len()
                } else {
                    a + src[a..].find("\n}").unwrap() + 2
                };
                let ctx = if doc {
                    src[..a]
                        .rfind("\n#")
                        .map(|n| src[n + 1..].lines().next().unwrap())
                        .unwrap_or("")
                } else {
                    src[a..].split('{').next().unwrap().trim()
                };
                if term == INDEX && !ctx.contains("VArray") {
                    continue;
                }
                let mut spans = vec![];
                if !doc {
                    let needles = CASES
                        .iter()
                        .filter(|x| x.1 == term)
                        .flat_map(|r| r.3.iter().copied())
                        .collect::<BTreeSet<_>>();
                    for x in needles {
                        let mut hits = 0;
                        for (i, _) in src[a..end].match_indices(x) {
                            hits += 1;
                            spans.push(at(src, a + i, a + i + x.len()))
                        }
                        assert!(hits > 0, "missing {x} in {term}");
                    }
                }
                let reference = json!({"file":file,"sha256":row["hash"],"context":ctx,"region":at(src,a,end),"spans":spans});
                if let Some(old) = anchors.insert(term, reference) {
                    panic!("duplicate {term} {}", old["file"])
                }
            }
        }
    }
    for &(id, sig, doc, need, expect) in CASES {
        assert!(
            anchors.contains_key(doc) && anchors.contains_key(sig),
            "missing {id}"
        );
        found.insert(
            id,
            json!({"document":doc,"declaration":sig,"required":need,"predicate":expect}),
        );
    }
    assert!(anchors.contains_key(PARAM));
    json!({"rules":RULE,"anchors":anchors,"checks":found,"extra_parameter":PARAM,
 "domain":{"length":[[0,0,false],[0,1,true],[1,0,true],[1,1,false],[2,2,false]],"index":[[3,-1,true],[3,0,false],[3,2,false],[3,3,true],[0,0,true],[0,-1,true],[3,null,null]],"binary":[[true,true],[false,true],[true,false],[false,false]]}})
}
const FROZEN: &str = "28dc05d2e9b52144eecf4a24e90835e64d19f54caff97467176d1a33b9e8bebe";
fn list(v: &V) -> &[V] {
    v.as_array().map(Vec::as_slice).unwrap_or_default()
}
fn inside(a: &V, b: &V) -> bool {
    u(&a["start"]) <= u(&b["start"]) && u(&b["end"]) <= u(&a["end"])
}
fn raw(a: &V, b: &V) -> bool {
    let base = u(&a["start"]);
    inside(a, b)
        && !t(&b["text"]).is_empty()
        && t(&a["text"]).get(u(&b["start"]) - base..u(&b["end"]) - base) == b["text"].as_str()
}
struct Hit<'a> {
    p: &'a V,
    s: &'a V,
    d: &'a V,
    row: &'a V,
    region: &'a V,
}
impl Hit<'_> {
    fn bound(&self, kind: &str, operand: &str) -> bool {
        list(&self.row["pair"]["mapping"]).iter().any(|m| {
            let r = &self.d["roles"][u(&m[0])];
            let o = &self.p["operands"][u(&m[1])];
            r["kind"] == kind
                && o["span"]["text"] == operand
                && raw(&self.d["span"], &r["span"])
                && inside(&self.p["guard"], &o["span"])
        })
    }
    fn source(&self, n: usize, text: &str) -> bool {
        list(&self.s["sources"]).iter().any(|x| {
            t(&x["kind"]).ends_with(&format!(":{n}"))
                && raw(self.region, &x["span"])
                && t(&x["span"]["text"]).contains(text)
        })
    }
    fn ctrl(&self, x: &str) -> bool {
        list(&self.p["controls"])
            .iter()
            .chain(list(&self.s["controls"]))
            .any(|c| raw(self.region, c) && t(&c["text"]).contains(x))
    }
    fn has(&self, x: &str) -> bool {
        self.ctrl(x)
            || ["guard", "effect", "decl"]
                .iter()
                .any(|k| t(&self.p[*k]["text"]).contains(x))
            || (0..list(&self.p["operands"]).len()).any(|n| self.source(n, x))
    }
    fn test(&self, g: &str, e: &str) -> bool {
        self.p["truth"] == true
            && self.p["guard"]["text"] == g
            && t(&self.p["effect"]["text"]).contains(e)
    }
    fn valid(&self) -> bool {
        let a = &self.row["anchor"];
        let active = self.row["pair"]["status"] == "local_support"
            || (a["kind"] == "source_location"
                && a["subject"] == self.d["subject"]
                && a["action"] == self.d["action"]
                && ["guard", "effect"]
                    .iter()
                    .all(|k| list(&a["witnesses"]).contains(&self.p[*k])));
        active
            && self.row["pair"]["status"] != "rejected"
            && ["guard", "effect", "decl"]
                .iter()
                .all(|k| raw(self.region, &self.p[*k]))
            && list(&self.p["operands"])
                .iter()
                .all(|o| raw(self.region, &o["span"]))
    }
}
fn evaluate(id: &str, h: &[Hit], refs: &V) -> (bool, V) {
    let dom = &refs["domain"];
    let mut tests = vec![];
    let mut matrix = true;
    let mut run = |x: &V, a: bool, b: bool| {
        tests.push(json!({"inputs":x,"observed":a,"expected":b}));
        matrix &= a == b;
    };
    let mut ok = false;
    if id.starts_with("D1") {
        for z in h {
            if !z.test(GUARD, "")
                || z.p["op"] != "!="
                || z.d["op"] != "=="
                || !z.ctrl(&format!("vt && {GUARD}"))
            {
                continue;
            }
            let lhs = z.bound("declared", "vt->size");
            let rhs = z.bound("actual", "static_cast<int64_t>(al.children.size())");
            let checked = match id {
                "D1.1" => {
                    lhs && z.source(0, "DynamicCast<VArrayTy*>(targetTy.Ty())")
                        && z.source(0, "UnboxOptionType(target)")
                }
                "D1.2" => rhs && z.has("ArrayLit& al") && z.source(1, "al.children"),
                "D1.3" => {
                    rhs && list(&z.row["pair"]["gaps"])
                        .iter()
                        .any(|g| t(g).contains("count_conversion"))
                }
                "D1.4" => lhs && rhs,
                _ => {
                    lhs && rhs
                        && z.test(GUARD, "sema_varray_size_match")
                        && h.iter().any(|q| {
                            q.test("!Check(ctx, arrayElemTy, child.get())", "matched = false")
                        })
                }
            };
            if checked {
                for v in list(&dom["length"]) {
                    let n = u(&v[0]);
                    let m = u(&v[1]);
                    run(
                        v,
                        (n as i64 != m as i64) == (z.p["truth"] == true),
                        v[2] == true,
                    )
                }
                ok = true;
            }
        }
    } else if id == "D2.1" || id == "D2.2" {
        for z in h {
            if !z.test("size == q->size", SAME)
                || z.p["op"] != "=="
                || z.d["op"] != "!="
                || !z.has("dynamic_cast<const VArrayTy*>(&other)")
            {
                continue;
            }
            let args = h.iter().any(|q| {
                q.test("typeArgs == q->typeArgs", SAME)
                    && q.p["op"] == "=="
                    && q.p["effect"] == z.p["effect"]
            });
            if id == "D2.2" && !args {
                continue;
            }
            if id == "D2.1"
                && !(z.p["operands"][0]["span"]["text"] == "size"
                    && z.p["operands"][1]["span"]["text"] == "q->size")
            {
                continue;
            }
            for v in list(&dom["binary"]) {
                let same_type = v[0] == true;
                let same_size = v[1] == true;
                run(v, same_size && same_type, v == &json!([true, true]))
            }
            ok = true;
        }
    } else if id.starts_with("D2") {
        let check = "!Check(ctx, i64, idxExpr)";
        ok = match id {
            "D2.3" => h
                .iter()
                .any(|z| z.test("se.indexExprs.size() != 1", "return false") && z.p["op"] == "!="),
            "D2.4" => h.iter().any(|z| {
                z.test(check, "return false")
                    && z.bound("type", "i64")
                    && z.bound("index", "idxExpr")
                    && z.has("GetPrimitiveTy(TypeKind::TYPE_INT64)")
                    && z.has("se.indexExprs[0].get()")
            }),
            _ => h.iter().any(|z| {
                z.test(check, "ds.ReportDiag()")
                    && z.has("DiagSuppressor ds(diag)")
                    && z.has("!ds.HasError()")
            }),
        };
    } else if id.starts_with("D3") {
        let skip = h.iter().any(|z| z.test("indexRange.IsTop()", "continue"));
        ok = match id {
            "D3.1" => h.iter().any(|z| {
                z.has("VARRAY_GET ? 1U : 2U") && z.has("VARRAY_SET") && z.has("i = begin")
            }),
            "D3.2" => h.iter().any(|z| {
                z.has("sizes[i - begin]")
                    && z.has("args[i]")
                    && z.has("GetVArraySizeList(args[0]->GetType())")
            }),
            "D3.3" => skip,
            "D3.4" => h.iter().any(|z| {
                z.test("ltUpperBound.IsFalse()", "chir_idx_out_of_bounds")
                    && z.ctrl(RANGE_TEST)
                    && z.has("indexRange, varraySizeNode, index, nullptr, BinaryExprKind::LT")
            }),
            _ => h.iter().any(|z| {
                z.test("CreateICmpSLT(index, zero)", "CreateOutOfBoundException()")
                    && z.p["op"] == "<"
                    && z.ctrl("CreateOr(cmpZero, cmpLen)")
                    && z.ctrl("CreateCondBr(isThrow, thenBB, elseBB)")
                    && z.ctrl("SetInsertPoint(thenBB)")
                    && h.iter().any(|q| {
                        q.test("CreateICmpSGE(index, len)", "CreateOutOfBoundException()")
                            && q.p["op"] == ">="
                            && q.p["effect"] == z.p["effect"]
                    })
            }),
        };
        if ok && id == "D3.1" {
            for read in [false, true] {
                run(&json!({"read":read}), (if read { 1 } else { 2 }) == 1, read);
            }
        }
        if ok && matches!(id, "D3.3" | "D3.4" | "D3.5") {
            for v in list(&dom["index"]) {
                let n = v[0].as_i64().unwrap();
                let i = v[1].as_i64();
                match id {
                    "D3.3" => run(v, i.is_none() && skip, v[2].is_null()),
                    "D3.4" => {
                        if let Some(j) = i {
                            run(v, !(j < n), j >= 0 && v[2] == true)
                        }
                    }
                    _ => {
                        if let Some(j) = i {
                            run(v, j < 0 || j >= n, v[2] == true)
                        }
                    }
                }
            }
        }
    } else {
        let elem = h.iter().any(|z| z.test("Is<VArrayTy>(*this)", ELEM_TEST));
        ok = match id {
            "D4.1" => elem,
            "D4.2" => {
                elem && h.iter().any(|z| z.has("func.retTy->IsMetCType()"))
                    && h.iter().any(|z| z.has("!param->IsUnit()"))
            }
            "D4.3" => {
                h.iter().any(|z| {
                    z.test(RET_GUARD, ERR)
                        && z.d["modality"] == "forbid"
                        && z.d["action"] == "return"
                }) && h.iter().any(|z| {
                    z.d["action"] == "parameter"
                        && z.d["modality"] == "may"
                        && !z.test(RET_GUARD, ERR)
                })
            }
            "D4.4" => h.iter().any(|z| {
                z.test(RET_GUARD, ERR)
                    && z.ctrl("!ty->IsMetCType() || ty->HasGeneric()")
                    && h.iter().any(|q| {
                        q.has("sema_invalid_cfunc_return_type")
                            && u(&q.p["effect"]["end"]) < u(&z.p["effect"]["start"])
                    })
            }),
            _ => h.iter().any(|z| {
                z.test(EXT_GUARD, ERR)
                    && z.ctrl("!arktsDecl")
                    && z.ctrl("!Native::FFI::ArkTS::IsGatedArkTSDecl(*fb.funcDecl)")
                    && z.ctrl("TestAttr(Attribute::FOREIGN)")
                    && z.has("HasAnno(AnnotationKind::ARKTS)")
            }),
        };
        if ok && id == "D4.4" {
            for v in list(&dom["binary"]) {
                let ctype = v[0] == true;
                let generic = v[1] == true;
                run(
                    &json!({"ctype":ctype,"generic":generic}),
                    !(!ctype || generic),
                    v == &json!([true, false]),
                );
            }
        }
        if ok && id == "D4.5" {
            for v in list(&dom["binary"]) {
                let ark = v[0] == true;
                let gated = v[1] == true;
                run(
                    &json!({"arkts":ark,"gated":gated}),
                    !ark && !gated,
                    v == &json!([false, false]),
                );
            }
        }
        if ok && elem {
            for v in list(&dom["binary"]) {
                let unit = v[0] == true;
                let ctype = v[1] == true;
                run(v, !unit && ctype, v == &json!([false, true]))
            }
        }
        if ok && id == "D4.3" {
            for ret in [true, false] {
                run(
                    &json!({"return":ret}),
                    h.iter().any(|z| {
                        z.d["action"] == if ret { "return" } else { "parameter" }
                            && z.test(RET_GUARD, ERR)
                    }),
                    ret,
                )
            }
        }
    }
    (ok && matrix, json!(tests))
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let freeze = args[1] == "--freeze";
    let refs = references(Path::new(&args[if freeze { 2 } else { 1 }]));
    let mut bytes = serde_json::to_vec(&refs).unwrap();
    bytes.push(b'\n');
    assert_eq!(digest(&bytes), FROZEN, "raw reference changed");
    if freeze {
        fs::write(&args[3], bytes).unwrap();
        return;
    }
    let run = Path::new(&args[2]);
    let receipt: V = serde_json::from_slice(&fs::read(run.join("receipt.json")).unwrap()).unwrap();
    assert_eq!(t(&receipt["release"]).len(), 64);
    let archive = digest(&fs::read(&args[3]).unwrap());
    let anchors = &refs["anchors"];
    let mut duties = BTreeMap::new();
    let mut points = BTreeMap::new();
    let mut pairs = Vec::new();
    let mut slices = BTreeMap::new();
    let mut needed = BTreeSet::new();
    for r in rows(&run.join("duties.jsonl")) {
        for doc in CASES
            .iter()
            .map(|x| x.2)
            .chain([PARAM])
            .collect::<BTreeSet<_>>()
        {
            let a = &anchors[doc];
            if a["file"] == r["file"] && raw(&r["duty"]["span"], &a["region"]) {
                duties.insert(u(&r["id"]), (doc, r.clone()));
            }
        }
    }
    let files = CASES
        .iter()
        .map(|x| t(&anchors[x.1]["file"]["path"]))
        .collect::<BTreeSet<_>>();
    for line in BufReader::new(File::open(run.join("points.jsonl")).unwrap()).lines() {
        let l = line.unwrap();
        if !files.iter().any(|p| {
            l.split_once("\"point\":")
                .map_or(l.as_str(), |x| x.0)
                .contains(p)
        }) {
            continue;
        }
        let r: V = serde_json::from_str(&l).unwrap();
        for sig in CASES.iter().map(|x| x.1).collect::<BTreeSet<_>>() {
            let a = &anchors[sig];
            if a["file"] == r["file"] && a["region"]["start"] == r["point"]["decl"]["start"] {
                points.insert(u(&r["id"]), (sig, r));
                break;
            }
        }
    }
    for r in rows(&run.join("pairs.jsonl")) {
        if duties.contains_key(&u(&r["duty"])) && points.contains_key(&u(&r["point"])) {
            needed.insert(u(&r["point"]));
            pairs.push(r);
        }
    }
    for r in rows(&run.join("slices.jsonl")) {
        if needed.contains(&u(&r["point"])) {
            slices.insert(u(&r["point"]), r);
        }
    }
    let mut out = json!({});
    for &(id, sig, doc, _, expect) in CASES {
        let mut groups = BTreeMap::<usize, Vec<Hit>>::new();
        let mut ids = vec![];
        for r in &pairs {
            let did = u(&r["duty"]);
            let pid = u(&r["point"]);
            let (article, d) = &duties[&did];
            let (decl, p) = &points[&pid];
            if !(*article == doc || (id == "D4.3" && *article == PARAM)) || *decl != sig {
                continue;
            }
            let s = slices.get(&pid).map(|r| &r["slice"]).unwrap_or(&V::Null);
            let hit = Hit {
                d: &d["duty"],
                p: &p["point"],
                s,
                row: r,
                region: &anchors[sig]["region"],
            };
            let obligation = &d["duty"];
            let intent = match *article {
                LENGTH => obligation["action"] == "length" && obligation["op"] == "==",
                RANGE => {
                    obligation["action"] == "index"
                        && obligation["op"] == ">="
                        && matches!(
                            t(&obligation["stage"]),
                            "compile" | "typecheck" | "analysis"
                        )
                }
                EXCEPTION => {
                    obligation["action"] == "index"
                        && obligation["op"] == ">="
                        && obligation["stage"] == "runtime"
                }
                IDENTITY => obligation["action"] == "identity" && obligation["op"] == "!=",
                ELEMENT => obligation["action"] == "constraint" && obligation["op"] == "is",
                INDEX => obligation["action"] == "index" && obligation["op"] == "is",
                RETURN => obligation["action"] == "return" && obligation["modality"] == "forbid",
                PARAM => obligation["action"] == "parameter" && obligation["modality"] == "may",
                UNIT => obligation["action"] == "return",
                _ => false,
            };
            let valid = hit.valid()
                && intent
                && obligation["subject"] == if *article == UNIT { "Unit" } else { "VArray" };
            ids.push(json!({"duty":did,"key":d["key"],"point":pid,"trace":r["trace"],"guard":hit.p["guard"],"effect":hit.p["effect"],"truth":hit.p["truth"],"operands":hit.p["operands"],"op":hit.p["op"],"controls":hit.p["controls"],"sources":s["sources"],"intent":intent,"mapping":r["pair"]["mapping"],"anchored":valid,"status":r["pair"]["status"]}));
            if valid {
                groups
                    .entry(if id == "D4.3" { 0 } else { did })
                    .or_default()
                    .push(hit);
            }
        }
        // A positively asserted wrong orientation/operand vetoes its own group.
        let conflict = groups.values().flatten().any(|z| {
            if z.row["pair"]["status"] != "local_support" {
                return false;
            }
            let g = t(&z.p["guard"]["text"]);
            match g {
                GUARD => {
                    z.p["op"] != "!="
                        || z.p["truth"] != true
                        || z.bound("declared", "static_cast<int64_t>(al.children.size())")
                        || z.bound("actual", "vt->size")
                }
                "!Check(ctx, i64, idxExpr)" => {
                    z.bound("type", "ctx") || z.bound("type", "idxExpr") || z.bound("index", "i64")
                }
                "CreateICmpSLT(index, zero)" => z.p["op"] != "<",
                "CreateICmpSGE(index, len)" => z.p["op"] != ">=",
                _ => false,
            }
        });
        let mut matrices = vec![];
        let mut ok = false;
        for (did, g) in groups {
            let (pass, tests) = evaluate(id, &g, &refs);
            ok |= pass;
            matrices.push(json!({"group":did,"verified":pass,"matrix":tests}));
        }
        let reason = if conflict {
            "conflicting confirmed source evidence"
        } else if ok {
            "source-only operand/control check passed"
        } else if ids.is_empty() {
            "missing linked obligation and declaration"
        } else if matrices.is_empty() {
            "no independently checkable source anchor"
        } else {
            "missing or inconsistent operand, guard or effect evidence"
        };
        out[id] = json!({"status":if conflict{"fail"}else if ok{"pass"}else{"unknown"},"reason":format!("{reason}: {expect}"),"observed":{"reference_sha256":FROZEN,"release":receipt["release"],"rules":receipt["rules"],"production_binary":archive,"document":{"file":anchors[doc]["file"],"span":anchors[doc]["region"]},"code":{"file":anchors[sig]["file"],"declaration":sig,"expected_spans":anchors[sig]["spans"]},"matches":ids,"groups":matrices}});
    }
    fs::write(&args[4], serde_json::to_vec(&out).unwrap()).unwrap();
}
