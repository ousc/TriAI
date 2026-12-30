// VA1 E independent witness checker. No production imports.
// Every reference is located by unique source bytes before reading any output.
use serde_json::{json, Value as V};
use sha2::{Digest, Sha256};
use std::{
    collections::{BTreeMap as Map, BTreeSet as Set},
    fs::{self, File},
    io::{BufRead, BufReader, Read, Seek, SeekFrom},
    path::Path,
    process::Command,
};
type Node = (&'static str, &'static str);
type Edge = (usize, usize, &'static str); // source, destination, slot witness or field/control provenance
type Case = (&'static str, Node, Vec<Node>, Vec<Edge>);
const T: &str = "docs/Chapter_02_Types.md";
const C: &str = "docs/Chapter_13_Interop.md";
const PC: &str = "src/Sema/PreCheck.cpp";
const TM: &str = "src/Sema/TypeManager.cpp";
const TC: &str = "src/Sema/TypeChecker.cpp";
const RR: &str = "src/CHIR/Optimization/RangePropagation.cpp";
const CG: &str = "src/CodeGen/CJNative/CJNativeIntrinsicsCall.cpp";
const DS: &str = "src/CodeGen/Base/IntrinsicsDispatcher.cpp";
const IB: &str = "src/CodeGen/IRBuilder.cpp";
const FF: &str = "src/Sema/FFI/CFFICheck.cpp";
const TY: &str = "src/Sema/TypeCheckType.cpp";
const BL: &str = "src/Sema/TypeCheckBuiltinExpr.cpp";
fn cases() -> Vec<Case> {
    let len = (T, "长度必须为 `Int64` 的字面量类型");
    let count = (T, "必须与提供的字面量 Array 长度一致");
    let bounds = (T, "在编译期间能够推导出下标的则编译报错");
    let runtime = (T, "否则在运行时抛出异常");
    let ret = (C, "允许作为 CFunc 签名的参数类型，但不允许为返回类型");
    let size = (BL, "vt->size != static_cast<int64_t>(al.children.size())");
    let sig = (TY, "DiagKindRefactor::sema_varray_in_cfunc, type");
    let ext = (FF, "DiagKindRefactor::sema_varray_in_cfunc, *fb.retType");
    vec![
 ("E1.1",len,vec![("src/Parse/ParseType.cpp","constType->constantExpr = ParseLitConst()"),("src/Parse/ParseType.cpp","ret->constantType = std::move(constType)"),(PC,"StaticAs<ASTKind::CONSTANT_TYPE>(varrayType.constantType.get())->constantExpr.get()")],vec![(0,1,"move:constType"),(1,2,"field:constantType")]),
 ("E1.2",len,vec![(PC,"le->constNumValue.asInt.InitIntLiteral(le->stringValue, lengthLimitKind)"),(PC,"le->constNumValue.asInt.IsOutOfRange()"),(PC,"GetVArrayTy(*varrayType.typeArgument->GetTy(), le->constNumValue.asInt.Int64())"),(TM,"GetVArrayTy(Ty& elemTy, int64_t size)")],vec![(0,1,"field:constNumValue"),(1,2,"control:false"),(2,3,"1|le->constNumValue.asInt.Int64()|int64_t size")]),
 ("E1.3",len,vec![(TM,"GetTypeTy<VArrayTy>(&elemTy, size)"),(TM,"GetTypeTy(Args&&... args)"),(TM,"new TypeT(std::forward<Args>(args)...)"),("include/cangjie/AST/Types.h","VArrayTy(Ptr<Ty> elemTy, int64_t size) : Ty(TypeKind::TYPE_VARRAY), size(size)")],vec![(0,1,"1|size|Args&&... args"),(1,2,"forward:args"),(2,3,"1|std::forward<Args>(args)...|int64_t size")]),
 ("E1.4",count,vec![("src/Parse/ParseAtom.cpp","ret->children.emplace_back(ParseExpr(ExprKind::EXPR_IN_ARRAY))"),size],vec![(0,1,"field:children")]),
 ("E1.5",count,vec![(TC,"ChkArrayLit(*curCtx, realTarget, *StaticAs<ASTKind::ARRAY_LIT>(node))"),(BL,"ChkArrayLit(ASTContext& ctx, ModalTy target, ArrayLit& al)"),size],vec![(0,1,"1|realTarget|ModalTy target"),(0,1,"2|*StaticAs<ASTKind::ARRAY_LIT>(node)|ArrayLit& al"),(1,2,"flow:target,al")]),
 ("E2.1",bounds,vec![(RR,"CheckVarrayIndex(intrinic, state)"),(RR,"CheckVarrayIndex(intrinsic, state)"),(RR,"CheckVarrayIndex(const Ptr<IntrinsicBase>& intrin, const RangeDomain& state)"),(RR,"ltUpperBound.IsFalse() || geLowerBound.IsFalse()")],vec![(0,2,"0|intrinic|const Ptr<IntrinsicBase>& intrin"),(1,2,"0|intrinsic|const Ptr<IntrinsicBase>& intrin"),(0,2,"1|state|const RangeDomain& state"),(1,2,"1|state|const RangeDomain& state"),(2,3,"flow:intrin,state")]),
 ("E2.2",runtime,vec![(DS,"if (needIdxCheck) {\n                irBuilder.CallVArrayIntrinsicIndexCheck(varrPtr, idxList)"),(DS,"irBuilder.CallVArrayIntrinsicIndexCheck(varrPtr, idxList);\n            auto elePtr = irBuilder.CreateVArrayGEP(varrPtr, idxList, \"varr.idx.get.gep\")"),(CG,"CallVArrayIntrinsicIndexCheck(const CGValue* arrayPtr, std::vector<llvm::Value*>& index)"),(CG,"CallIntrinsicIndexCheck(len, iter)")],vec![(0,2,"0|varrPtr|const CGValue* arrayPtr"),(1,2,"0|varrPtr|const CGValue* arrayPtr"),(0,2,"1|idxList|std::vector<llvm::Value*>& index"),(1,2,"1|idxList|std::vector<llvm::Value*>& index"),(2,3,"flow:arrayPtr,index")]),
 ("E2.3",runtime,vec![(CG,"CallIntrinsicIndexCheck(len, iter)"),(CG,"CallIntrinsicIndexCheck(llvm::Value* len, llvm::Value* index)"),(CG,"CreateICmpSGE(index, len)"),(CG,"CreateICmpSLT(index, zero)")],vec![(0,1,"0|len|llvm::Value* len"),(0,1,"1|iter|llvm::Value* index"),(1,2,"flow:index,len"),(1,3,"flow:index")]),
 ("E2.4",runtime,vec![(CG,"CreateExceptionAndThrow(*this, indexOutOfBoundsExceptionClassName, indexOutOfBoundsExceptionInitFuncName)"),(CG,"CreateExceptionAndThrow(\n    IRBuilder2& irBuilder, const std::string& exceptionClassName, const std::string& exceptionInitFuncName)"),(CG,"irBuilder, exceptionInitFuncName, {exceptionValue, irBuilder.CreateTypeInfo(*exceptionClassDef->GetType())}"),(CG,"irBuilder.CallExceptionIntrinsicThrow(exceptionValue)")],vec![(0,1,"2|indexOutOfBoundsExceptionInitFuncName|const std::string& exceptionInitFuncName"),(1,2,"flow:exceptionInitFuncName"),(2,3,"flow:exceptionValue")]),
 ("E2.5",runtime,vec![(IB,"GetExceptionIntrinsicThrow()"),(CG,"GetExceptionIntrinsicThrow() const"),(CG,"llvm::Intrinsic::getDeclaration(GetLLVMModule(), llvm::Intrinsic::cj_throw_exception)")],vec![(0,1,"return|llvm::Intrinsic::getDeclaration(GetLLVMModule(), llvm::Intrinsic::cj_throw_exception)|throwFunc"),(1,2,"flow:return")]),
 ("E3.1",ret,vec![(TY,"CheckCFuncReturnType(signature ? *signature->retType : type, func->retTy)"),(TY,"CheckCFuncReturnType(const Type& type, ModalTy ty)"),sig],vec![(0,1,"1|func->retTy|ModalTy ty"),(0,1,"0|signature ? *signature->retType : type|const Type& type"),(1,2,"flow:ty")]),
 ("E3.2",ret,vec![(FF,"UnsafeCheck(const FuncBody& fb)"),(FF,"!arktsDecl && !Native::FFI::ArkTS::IsGatedArkTSDecl(*fb.funcDecl)"),(FF,"Is<VArrayTy>(fb.retType->DataTy())"),ext],vec![(0,1,"flow:fb"),(1,2,"control:true"),(2,3,"control:true")]),
 ("E3.3",(C,"对应的实参也只能是被 `inout` 修饰的"),vec![(TC,"if (!ChkInoutFuncArg(fa))"),(TC,"ChkInoutFuncArg(const FuncArg& fa)"),(TC,"ChkInoutRefExpr(*StaticCast<RefExpr*>(fa.expr.get()))"),(TC,"ChkInoutRefExpr(RefExpr& re, bool isBase)"),(TC,"if (!vd->isVar) {\n        auto builder = diag.DiagnoseRefactor(DiagKindRefactor::sema_inout_must_be_var_variable, re)")],vec![(0,1,"0|fa|const FuncArg& fa"),(1,2,"flow:fa"),(2,3,"0|*StaticCast<RefExpr*>(fa.expr.get())|RefExpr& re"),(3,4,"flow:re")]),
 ("E3.4",(C,"对应的实参可以是被 `inout` 修饰的"),vec![(TC,"GetVArrayTy(*ptrParamTy->typeArgs[0], argTy->size)"),(TC,"fa.SetTy({typeManager.GetPointerTy(Is<VArrayTy>(realTarget.Ty()) ? realTarget->TyArg(0) : realTarget.Ty())")],vec![(0,1,"projection:realTarget")]),
 ("E3.5",ret,vec![sig,ext],vec![(0,1,"reverse")])]
}
fn hash(data: &[u8]) -> String {
    format!("{:x}", Sha256::digest(data))
}
fn n(v: &V) -> usize {
    v.as_u64().unwrap_or(u64::MAX) as usize
}
fn s(v: &V) -> &str {
    v.as_str().unwrap_or("")
}
fn arr(v: &V) -> &[V] {
    v.as_array().map(Vec::as_slice).unwrap_or(&[])
}
fn lines(path: &Path) -> impl Iterator<Item = String> {
    BufReader::new(File::open(path).unwrap())
        .lines()
        .map(Result::unwrap)
}
fn parse(t: &str) -> V {
    serde_json::from_str(t).unwrap()
}
struct Sources {
    files: Map<String, (V, String)>,
    catalog: String,
}
impl Sources {
    fn load(input: &Path) -> Self {
        let cat = fs::read(input.join("catalog.jsonl")).unwrap();
        let catalog = hash(&cat);
        let snap = parse(&fs::read_to_string(input.join("snapshot.json")).unwrap());
        assert_eq!(snap["catalog"], catalog);
        let mut pack = File::open(input.join("inputs.bin")).unwrap();
        let needed: Set<_> = cases()
            .into_iter()
            .flat_map(|(_, doc, mut nodes, _)| {
                nodes.push(doc);
                nodes.into_iter().map(|e| e.0)
            })
            .collect();
        let mut files = Map::new();
        for row in std::str::from_utf8(&cat).unwrap().lines() {
            if !row.contains("\"repo\":\"compiler\"") && !row.contains("\"repo\":\"app\"") {
                continue;
            }
            let j = parse(row);
            let f = &j["file"];
            let k = s(&f["path"]);
            if !needed.contains(k) {
                continue;
            }
            assert!(arr(&snap["repositories"])
                .iter()
                .any(|p| p["commit"] == f["commit"]
                    && p["config"] == f["config"]
                    && p["repo"] == f["repo"]));
            let mut bytes = vec![0; n(&j["size"])];
            pack.seek(SeekFrom::Start(n(&j["offset"]) as u64)).unwrap();
            pack.read_exact(&mut bytes).unwrap();
            assert_eq!(j["hash"], hash(&bytes));
            assert!(files
                .insert(k.to_string(), (j, String::from_utf8(bytes).unwrap()))
                .is_none());
        }
        Self { files, catalog }
    }
    fn locate(&self, node: Node) -> V {
        let Some((j, t)) = self.files.get(node.0) else {
            return json!({"incompatible":node});
        };
        let hits: Vec<_> = t.match_indices(node.1).map(|v| v.0).collect();
        if hits.len() != 1 {
            return json!({"incompatible":node,"hits":hits});
        }
        let a = hits[0];
        json!({"file":j["file"],"hash":j["hash"],"oid":j["oid"],"start":a,"end":a+node.1.len(),"line":1+t[..a].bytes().filter(|b|*b==b'\n').count(),"text":node.1})
    }
    fn valid(&self, f: &V, span: &V) -> bool {
        self.files.get(s(&f["path"])).is_some_and(|(j, t)| {
            j["file"] == *f
                && n(&span["start"]) < n(&span["end"])
                && t.get(n(&span["start"])..n(&span["end"])) == span["text"].as_str()
        })
    }
}
fn overlap(a: &V, b: &V) -> bool {
    n(&a["start"]) < n(&b["end"]) && n(&b["start"]) < n(&a["end"])
}
fn contained(a: &V, b: &V) -> bool {
    n(&a["start"]) <= n(&b["start"]) && n(&b["end"]) <= n(&a["end"])
}
fn references(src: &Sources) -> V {
    let mut refs = json!({});
    for (id, doc, nodes, edges) in cases() {
        let d = src.locate(doc);
        let anchors: Vec<_> = nodes.into_iter().map(|a| src.locate(a)).collect();
        refs[id] = json!({"obligation":d,"nodes":anchors,"required":edges,"catalog":src.catalog});
    }
    refs
}
fn main() {
    let args: Vec<_> = std::env::args().collect();
    let src = Sources::load(Path::new(&args[1]));
    let refs = references(&src);
    let out = Path::new(&args[4]);
    if args[2] == "--freeze" {
        fs::write(out, serde_json::to_vec_pretty(&refs).unwrap()).unwrap();
        return;
    }
    let run = Path::new(&args[2]);
    let binary = &args[3];
    if let Some(reference) = args.get(5) {
        assert_eq!(
            refs,
            parse(&fs::read_to_string(reference).unwrap()),
            "frozen E reference differs"
        );
    }
    let report = verify(&src, &refs, run, binary);
    fs::write(out, serde_json::to_vec_pretty(&report).unwrap()).unwrap()
}
// Keep the reference independent of the retrieval index. Rejoin by (full
// file identity, byte span) rather than the run-local ordinal or the line.
fn intersects(src: &Sources, node: &V, p: &V) -> bool {
    let f = &p["file"];
    let pt = &p["point"];
    *f == node["file"]
        && ["guard", "effect", "decl"].iter().any(|k| {
            let a = &pt[*k];
            src.valid(f, a) && overlap(node, a)
        })
}
fn reverse(binary: &str, run: &Path, point: usize, accepted: &Set<usize>) -> V {
    let mut offset = 0;
    let mut matches = vec![];
    loop {
        let cmd = Command::new(binary)
            .arg("query")
            .arg(run)
            .arg("point-pairs")
            .arg(point.to_string())
            .arg(offset.to_string())
            .arg("64")
            .output();
        let Ok(out) = cmd else {
            return json!({"error":"query invocation"});
        };
        if !out.status.success() {
            return json!({"error":String::from_utf8_lossy(&out.stderr)});
        }
        let Ok(row) = serde_json::from_slice::<V>(&out.stdout) else {
            return json!({"error":"invalid query reply"});
        };
        let items = arr(&row["items"]);
        for item in items {
            if n(&item["point"]) == point
                && accepted.contains(&n(&item["duty"]))
                && item["pair"]["status"] == "local_support"
                && arr(&item["pair"]["gaps"]).is_empty()
                && arr(&item["pair"]["counter"]).is_empty()
            {
                matches.push(item["duty"].clone())
            }
        }
        offset += items.len();
        if items.len() < 64 {
            break;
        }
        if offset > 1000000 {
            return json!({"error":"invalid pagination"});
        }
    }
    json!({"point":point,"read":offset,"matches":matches})
}
// Fast prefilter for the canonical JSONL writer. Always parse each selected row.
fn needed(row: &str, points: &Map<usize, V>) -> bool {
    let Some((_, id)) = row.split_once(r#""point":"#) else {
        return true;
    };
    id.split([',', '}'])
        .next()
        .and_then(|s| s.parse::<usize>().ok())
        .is_none_or(|i| points.contains_key(&i))
}
fn verify(src: &Sources, refs: &V, run: &Path, binary: &str) -> V {
    let receipt = parse(&fs::read_to_string(run.join("receipt.json")).unwrap());
    let anchors: Vec<_> = refs
        .as_object()
        .unwrap()
        .values()
        .flat_map(|r| arr(&r["nodes"]))
        .collect();
    let mut duties = Map::new();
    let mut points = Map::new();
    let mut slices = Map::new();
    let mut pairs = vec![];
    for row in lines(&run.join("duties.jsonl")) {
        let v = parse(&row);
        if src.valid(&v["file"], &v["duty"]["span"]) {
            duties.insert(n(&v["id"]), v);
        }
    }
    for row in lines(&run.join("points.jsonl")) {
        let path = row
            .split_once(r#""path":""#)
            .and_then(|(_, v)| v.split('"').next());
        if path.is_some_and(|path| !path.contains('\\') && !src.files.contains_key(path)) {
            continue;
        }
        let p = parse(&row);
        if anchors.iter().any(|a| intersects(src, a, &p)) {
            points.insert(n(&p["id"]), p);
        }
    }
    for row in lines(&run.join("pairs.jsonl")) {
        if !needed(&row, &points) {
            continue;
        }
        let p = parse(&row);
        if points.contains_key(&n(&p["point"])) {
            pairs.push(p)
        }
    }
    for row in lines(&run.join("slices.jsonl")) {
        if !needed(&row, &points) {
            continue;
        }
        let v = parse(&row);
        let pid = n(&v["point"]);
        if points.contains_key(&pid) {
            slices.insert(pid, v["slice"].clone());
        }
    }
    let mut report = json!({});
    for (id, _, _, edges) in cases() {
        let reference = &refs[id];
        let doc = &reference["obligation"];
        let nodes = arr(&reference["nodes"]);
        let relevant: Set<_> = duties
            .iter()
            .filter(|(_, d)| d["file"] == doc["file"] && contained(&d["duty"]["span"], doc))
            .map(|(k, _)| *k)
            .collect();
        let mut support = Map::<usize, Set<usize>>::new();
        let mut witnessed = vec![];
        let mut misses = vec![];
        let mut query_errors = false;
        let hits: Vec<Vec<usize>> = nodes
            .iter()
            .map(|a| {
                points
                    .iter()
                    .filter(|(_, p)| intersects(src, a, p))
                    .map(|(k, _)| *k)
                    .collect()
            })
            .collect();
        let mut nearby = vec![];
        for pair in &pairs {
            let pid = n(&pair["point"]);
            let did = n(&pair["duty"]);
            if !relevant.contains(&did) || !hits.iter().any(|p| p.contains(&pid)) {
                continue;
            }
            nearby.push(json!({"point":pid,"duty":did,"pair":pair["pair"],"trace":pair["trace"]}));
            let p = &pair["pair"];
            if p["status"] == "local_support"
                && arr(&p["gaps"]).is_empty()
                && arr(&p["counter"]).is_empty()
                && !arr(&p["mapping"]).is_empty()
            {
                support.entry(pid).or_default().insert(did);
            }
        }
        let mut shared = relevant.clone();
        for (a, b, kind) in edges {
            let x = &nodes[a];
            let y = &nodes[b];
            let mut closed = Set::new();
            let mut proof = vec![];
            if kind == "reverse" {
                let mut common = relevant.clone();
                for &i in &[a, b] {
                    let mut by_point = Set::new();
                    for pid in &hits[i] {
                        let p = &points[pid]["point"];
                        if !["guard", "effect"]
                            .iter()
                            .any(|k| overlap(&nodes[i], &p[*k]))
                        {
                            continue;
                        }
                        let result = reverse(binary, run, *pid, &relevant);
                        query_errors |= result["error"].is_string();
                        for did in arr(&result["matches"]).iter().map(n) {
                            if support.get(pid).is_some_and(|set| set.contains(&did)) {
                                by_point.insert(did);
                            }
                        }
                        proof.push(result);
                    }
                    common.retain(|d| by_point.contains(d));
                }
                closed = common;
            } else {
                for pid in hits[a].iter().chain(&hits[b]).copied().collect::<Set<_>>() {
                    let Some(slice) = slices.get(&pid) else {
                        continue;
                    };
                    let p = &points[&pid];
                    let pt = &p["point"];
                    let f = &p["file"];
                    let sources = arr(&slice["sources"]);
                    let valid = |v: &V, file: &V| src.valid(file, &v["span"]);
                    let mut ok = false;
                    if kind.contains('|') {
                        let slot: Vec<_> = kind.split('|').collect();
                        for c in arr(&slice["calls"]) {
                            if *f != x["file"]
                                || c["callee"] != y["file"]
                                || !contained(x, &c["site"])
                                || !overlap(y, &c["definition"])
                                || !src.valid(f, &c["site"])
                                || !src.valid(&c["callee"], &c["definition"])
                            {
                                continue;
                            }
                            let cid = s(&c["id"]);
                            let owner = format!("{}@{}", cid, slot[0]);
                            let has = |k: &str, o: &str, t: &str, node: &V| {
                                sources.iter().any(|v| {
                                    s(&v["kind"]).split(':').next() == Some(k)
                                        && v["owner"] == o
                                        && v["span"]["text"] == t
                                        && valid(v, &node["file"])
                                        && contained(node, &v["span"])
                                })
                            };
                            let bound = if slot[0] == "return" {
                                has("return", cid, slot[1], &nodes[2])
                                    && sources.iter().any(|v| {
                                        v["owner"] == slot[2]
                                            && valid(v, f)
                                            && overlap(x, &v["span"])
                                    })
                            } else {
                                has("argument", &owner, slot[1], x)
                                    && has("formal", &owner, slot[2], y)
                            };
                            let confirmed = c["confirmed"] == true
                                && !cid.is_empty()
                                && !cid.starts_with("navigation:")
                                && arr(&slice["calls"])
                                    .iter()
                                    .filter(|e| e["site"] == c["site"] && e["confirmed"] == true)
                                    .count()
                                    == 1;
                            proof.push(
                                json!({"point":pid,"edge":c,"slots":bound,"confirmed":confirmed}),
                            );
                            ok |= bound && confirmed;
                        }
                    } else if x["file"] == y["file"] && *f == x["file"] {
                        let (role, target) = kind.split_once(':').unwrap();
                        let dest = ["guard", "effect"]
                            .iter()
                            .any(|k| src.valid(f, &pt[*k]) && overlap(y, &pt[*k]));
                        if role == "control" {
                            let control = arr(&slice["controls"])
                                .iter()
                                .find(|span| src.valid(f, span) && overlap(x, span));
                            let direct = src.valid(f, &pt["guard"])
                                && overlap(x, &pt["guard"])
                                && pt["truth"].as_bool() == Some(target == "true");
                            let guarded = control.is_some_and(|span| {
                                sources.iter().any(|v| {
                                    valid(v, f)
                                        && v["kind"]
                                            == format!("continue-if-{}:{}", target, span["start"])
                                })
                            });
                            ok = dest && (direct || guarded);
                            proof.push(json!({"point":pid,"control":control,"direct":direct,"continuation":guarded,"destination":dest}));
                        } else {
                            let mut matched = vec![];
                            for name in target.split(',') {
                                let found = sources.iter().find(|v| {
                                    let k = s(&v["kind"]).split(':').next().unwrap_or("");
                                    let origin = if name == "return" {
                                        k == "return" && overlap(&v["span"], y)
                                    } else {
                                        v["owner"] == name
                                            && overlap(x, &v["span"])
                                            && match role {
                                                "flow" => matches!(
                                                    k,
                                                    "parameter" | "definition" | "field"
                                                ),
                                                "projection" => {
                                                    k == "definition"
                                                        && s(&y["text"])
                                                            .contains(&format!("{name}->TyArg("))
                                                }
                                                "move" | "forward" => k == role,
                                                _ => false,
                                            }
                                    };
                                    valid(v, f) && origin
                                });
                                if let Some(v) = found {
                                    matched.push(v)
                                }
                            }
                            ok = dest && matched.len() == target.split(',').count();
                            proof.push(json!({"point":pid,"sources":matched,"destination":dest}));
                        }
                    } else if kind.starts_with("field:") {
                        // Reading the same spelling in two translation units does not bind the object.
                        let field = kind.strip_prefix("field:").unwrap();
                        let mut owners = Set::new();
                        for v in sources.iter().filter(|v| {
                            s(&v["kind"]).starts_with("field-write:")
                                && v["unit"] == field
                                && valid(v, &x["file"])
                                && overlap(x, &v["span"])
                        }) {
                            let obj = s(&v["owner"]);
                            if !obj.is_empty()
                                && sources.iter().any(|w| {
                                    s(&w["kind"]).starts_with("field-read:")
                                        && w["unit"] == field
                                        && w["owner"] == obj
                                        && valid(w, &y["file"])
                                        && overlap(y, &w["span"])
                                })
                            {
                                owners.insert(obj);
                            }
                        }
                        ok = owners.len() == 1;
                        proof.push(json!({"point":pid,"object_ids":owners}));
                    }
                    if ok && arr(&slice["unknown"]).is_empty() {
                        if let Some(ids) = support.get(&pid) {
                            closed.extend(ids.iter().copied())
                        }
                    }
                }
            }
            shared.retain(|v| closed.contains(v));
            if closed.is_empty() {
                misses.push(format!("{a}→{b} {kind}"));
            }
            witnessed.push(
                json!({"from":a,"to":b,"type":kind,"evidence":proof,"verified_duties":closed}),
            );
        }
        let incompatible = doc.get("incompatible").is_some()
            || nodes.iter().any(|x| x.get("incompatible").is_some());
        let (status, reason) = if query_errors || incompatible {
            ("error", "输入锚点不唯一或反查执行失败".to_string())
        } else if relevant.is_empty() {
            ("unknown", "没有覆盖规定原文范围的规范义务".into())
        } else if shared.is_empty() {
            (
                "unknown",
                format!("没有同一义务下可组合的确证路径。缺少 {}", misses.join("、")),
            )
        } else {
            (
                "pass",
                "每段均绑定相同规范义务，有确定端点及槽位证据".into(),
            )
        };
        report[id] = json!({"status":status,"reason":reason,"observed":{"release":receipt["release"],"reference":reference,"duties":relevant,"node_points":hits,"pairs":nearby,"edges":witnessed,"verified":shared}});
    }
    report
}
