import TriAI.E2ECore

namespace TriAI.E2E

set_option maxHeartbeats 3000000


-- 由固定工作区的分支解析记录与修订树确定选中版本。
def R01P (db : Base) (w repo rev : Nat) : Prop :=
  (∃ branch ∈ db.ids, (∃ tree ∈ db.ids, ((fact db "refAt" [w, branch, repo, rev]) ∧ (fact db "treeOf" [rev, tree]))))

def R01B (db : Base) (w repo rev : Nat) : Bool :=
  (someId db (fun branch => (someId db (fun tree => ((scan db "refAt" [w, branch, repo, rev]) && (scan db "treeOf" [rev, tree]))))))

theorem R01_correct (db : Base) (w repo rev : Nat) :
    R01B db w repo rev = true ↔ R01P db w repo rev := by
  simp only [R01B, R01P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq]

-- Changing any other base tables preserves this answer.
theorem R01_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_refAt : scan db "refAt" = scan alt "refAt")
    (h_treeOf : scan db "treeOf" = scan alt "treeOf") :
    R01B db = R01B alt := by
  funext w repo rev
  simp only [R01B,
    someId,
    _domainEq,
    h_refAt,
    h_treeOf]

-- 按请求位置连接实际选择，仅返回在工作区中锁定的依赖。并存版本以独立挂载槽区分。
def R02P (db : Base) (w modId dep rev : Nat) : Prop :=
  (∃ req ∈ db.ids, (∃ repo ∈ db.ids, ((fact db "requires" [modId, req, dep]) ∧ (fact db "packageRepo" [dep, repo]) ∧ (fact db "picked" [w, req, rev]) ∧ (R01P db w repo rev))))

def R02B (db : Base) (w modId dep rev : Nat) : Bool :=
  (someId db (fun req => (someId db (fun repo => ((scan db "requires" [modId, req, dep]) && (scan db "packageRepo" [dep, repo]) && (scan db "picked" [w, req, rev]) && (R01B db w repo rev))))))

theorem R02_correct (db : Base) (w modId dep rev : Nat) :
    R02B db w modId dep rev = true ↔ R02P db w modId dep rev := by
  simp only [R02B, R02P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R01_correct]

-- Changing any other base tables preserves this answer.
theorem R02_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_packageRepo : scan db "packageRepo" = scan alt "packageRepo")
    (h_picked : scan db "picked" = scan alt "picked")
    (h_refAt : scan db "refAt" = scan alt "refAt")
    (h_requires : scan db "requires" = scan alt "requires")
    (h_treeOf : scan db "treeOf" = scan alt "treeOf") :
    R02B db = R02B alt := by
  funext w modId dep rev
  simp only [R02B,
    someId,
    _domainEq,
    (R01_reads db alt _domainEq h_refAt h_treeOf),
    h_packageRepo,
    h_picked,
    h_requires]

-- 分别投影父修订、树和内容对象。父序与路径仍在起始记录。
def R03P (db : Base) (rev kind obj : Nat) : Prop :=
  (((kind = 0) ∧ (∃ pos ∈ db.ids, (fact db "parentAt" [rev, pos, obj]))) ∨ ((kind = 1) ∧ (fact db "treeOf" [rev, obj])) ∨ ((kind = 2) ∧ (∃ tree ∈ db.ids, (∃ file ∈ db.ids, (∃ path ∈ db.ids, ((fact db "treeOf" [rev, tree]) ∧ (fact db "fileIn" [tree, file, path, obj])))))))

def R03B (db : Base) (rev kind obj : Nat) : Bool :=
  (((decide (kind = 0)) && (someId db (fun pos => (scan db "parentAt" [rev, pos, obj])))) || ((decide (kind = 1)) && (scan db "treeOf" [rev, obj])) || ((decide (kind = 2)) && (someId db (fun tree => (someId db (fun file => (someId db (fun path => ((scan db "treeOf" [rev, tree]) && (scan db "fileIn" [tree, file, path, obj]))))))))))

theorem R03_correct (db : Base) (rev kind obj : Nat) :
    R03B db rev kind obj = true ↔ R03P db rev kind obj := by
  simp only [R03B, R03P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq]

-- Changing any other base tables preserves this answer.
theorem R03_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_parentAt : scan db "parentAt" = scan alt "parentAt")
    (h_treeOf : scan db "treeOf" = scan alt "treeOf") :
    R03B db = R03B alt := by
  funext rev kind obj
  simp only [R03B,
    someId,
    _domainEq,
    h_fileIn,
    h_parentAt,
    h_treeOf]

-- 用文件内容长度验证半开区间。
def R04P (db : Base) (file pos : Nat) : Prop :=
  (∃ tree ∈ db.ids, (∃ path ∈ db.ids, (∃ blob ∈ db.ids, (∃ size ∈ db.ids, (∃ lo ∈ db.ids, (∃ hi ∈ db.ids, ((fact db "fileIn" [tree, file, path, blob]) ∧ (fact db "byteSize" [blob, size]) ∧ (fact db "rangeAt" [pos, file, lo, hi]) ∧ (lo ≤ hi) ∧ (hi ≤ size))))))))

def R04B (db : Base) (file pos : Nat) : Bool :=
  (someId db (fun tree => (someId db (fun path => (someId db (fun blob => (someId db (fun size => (someId db (fun lo => (someId db (fun hi => ((scan db "fileIn" [tree, file, path, blob]) && (scan db "byteSize" [blob, size]) && (scan db "rangeAt" [pos, file, lo, hi]) && (decide (lo ≤ hi)) && (decide (hi ≤ size)))))))))))))))

theorem R04_correct (db : Base) (file pos : Nat) :
    R04B db file pos = true ↔ R04P db file pos := by
  simp only [R04B, R04P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq]

-- Changing any other base tables preserves this answer.
theorem R04_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt") :
    R04B db = R04B alt := by
  funext file pos
  simp only [R04B,
    someId,
    _domainEq,
    h_byteSize,
    h_fileIn,
    h_rangeAt]

-- 路径按析取范式记录，一条路径全部开关满足才可达。缺值不作否定证据。
def R05P (db : Base) (t file : Nat) : Prop :=
  (∃ path ∈ db.ids, (∃ unitId ∈ db.ids, ((fact db "targetUnit" [t, unitId]) ∧ (fact db "memberOf" [unitId, file]) ∧ (fact db "buildPath" [unitId, file, path]) ∧ (fact db "validTarget" [t]) ∧ (¬ (∃ opt ∈ db.ids, (∃ val ∈ db.ids, ((fact db "requiresFlag" [path, opt, val]) ∧ (¬ (fact db "optionAt" [t, opt, val])))))))))

def R05B (db : Base) (t file : Nat) : Bool :=
  (someId db (fun path => (someId db (fun unitId => ((scan db "targetUnit" [t, unitId]) && (scan db "memberOf" [unitId, file]) && (scan db "buildPath" [unitId, file, path]) && (scan db "validTarget" [t]) && (!(someId db (fun opt => (someId db (fun val => ((scan db "requiresFlag" [path, opt, val]) && (!(scan db "optionAt" [t, opt, val])))))))))))))

theorem R05_correct (db : Base) (t file : Nat) :
    R05B db t file = true ↔ R05P db t file := by
  simp only [R05B, R05P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq]

-- Changing any other base tables preserves this answer.
theorem R05_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R05B db = R05B alt := by
  funext t file
  simp only [R05B,
    someId,
    _domainEq,
    h_buildPath,
    h_memberOf,
    h_optionAt,
    h_requiresFlag,
    h_targetUnit,
    h_validTarget]

-- 仅跨可见依赖边。
def depEdgeP (db : Base) (w x y : Nat) : Prop :=
  (∃ rev ∈ db.ids, ((R02P db w x y rev) ∧ (fact db "exposed" [x, y])))

def depEdgeB (db : Base) (w x y : Nat) : Bool :=
  (someId db (fun rev => ((R02B db w x y rev) && (scan db "exposed" [x, y]))))

theorem depEdge_correct (db : Base) (w x y : Nat) :
    depEdgeB db w x y = true ↔ depEdgeP db w x y := by
  simp only [depEdgeB, depEdgeP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R02_correct]

-- Changing any other base tables preserves this answer.
theorem depEdge_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_exposed : scan db "exposed" = scan alt "exposed")
    (h_packageRepo : scan db "packageRepo" = scan alt "packageRepo")
    (h_picked : scan db "picked" = scan alt "picked")
    (h_refAt : scan db "refAt" = scan alt "refAt")
    (h_requires : scan db "requires" = scan alt "requires")
    (h_treeOf : scan db "treeOf" = scan alt "treeOf") :
    depEdgeB db = depEdgeB alt := by
  funext w x y
  simp only [depEdgeB,
    someId,
    _domainEq,
    (R02_reads db alt _domainEq h_packageRepo h_picked h_refAt h_requires h_treeOf),
    h_exposed]

def depPathB (db : Base) (w x y : Nat) := warshall (depEdgeB db w) db.ids x y
def depPathP (db : Base) (w x y : Nat) := Via (depEdgeP db w) db.ids x y
theorem depPath_correct (db : Base) (w x y : Nat) :
    depPathB db w x y = true ↔ depPathP db w x y :=
  warshall_ok _ _ (depEdge_correct db w) _ _ _

-- Changing any other base tables preserves this answer.
theorem depPath_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_exposed : scan db "exposed" = scan alt "exposed")
    (h_packageRepo : scan db "packageRepo" = scan alt "packageRepo")
    (h_picked : scan db "picked" = scan alt "picked")
    (h_refAt : scan db "refAt" = scan alt "refAt")
    (h_requires : scan db "requires" = scan alt "requires")
    (h_treeOf : scan db "treeOf" = scan alt "treeOf") :
    depPathB db = depPathB alt := by
  funext w x y
  simp only [depPathB,
    someId,
    _domainEq,
    (depEdge_reads db alt _domainEq h_exposed h_packageRepo h_picked h_refAt h_requires h_treeOf)]

-- 从工作区根沿公开边求含根闭包，模块身份带解算上下文。
def R06P (db : Base) (w dep : Nat) : Prop :=
  (∃ root ∈ db.ids, ((fact db "rootModule" [w, root]) ∧ ((root = dep) ∨ (depPathP db w root dep))))

def R06B (db : Base) (w dep : Nat) : Bool :=
  (someId db (fun root => ((scan db "rootModule" [w, root]) && ((decide (root = dep)) || (depPathB db w root dep)))))

theorem R06_correct (db : Base) (w dep : Nat) :
    R06B db w dep = true ↔ R06P db w dep := by
  simp only [R06B, R06P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, depPath_correct]

-- Changing any other base tables preserves this answer.
theorem R06_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_exposed : scan db "exposed" = scan alt "exposed")
    (h_packageRepo : scan db "packageRepo" = scan alt "packageRepo")
    (h_picked : scan db "picked" = scan alt "picked")
    (h_refAt : scan db "refAt" = scan alt "refAt")
    (h_requires : scan db "requires" = scan alt "requires")
    (h_rootModule : scan db "rootModule" = scan alt "rootModule")
    (h_treeOf : scan db "treeOf" = scan alt "treeOf") :
    R06B db = R06B alt := by
  funext w dep
  simp only [R06B,
    someId,
    _domainEq,
    (depPath_reads db alt _domainEq h_exposed h_packageRepo h_picked h_refAt h_requires h_treeOf),
    h_rootModule]

-- 在生效文件内按词法所属和声明、引用角色选择。
def R07P (db : Base) (t scope occ : Nat) : Prop :=
  (∃ file ∈ db.ids, (∃ role ∈ db.ids, ((R05P db t file) ∧ (R04P db file occ) ∧ (fact db "lexical" [occ, scope, role]) ∧ ((role = 0) ∨ (role = 1)))))

def R07B (db : Base) (t scope occ : Nat) : Bool :=
  (someId db (fun file => (someId db (fun role => ((R05B db t file) && (R04B db file occ) && (scan db "lexical" [occ, scope, role]) && ((decide (role = 0)) || (decide (role = 1))))))))

theorem R07_correct (db : Base) (t scope occ : Nat) :
    R07B db t scope occ = true ↔ R07P db t scope occ := by
  simp only [R07B, R07P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R04_correct, R05_correct]

-- Changing any other base tables preserves this answer.
theorem R07_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R07B db = R07B alt := by
  funext t scope occ
  simp only [R07B,
    someId,
    _domainEq,
    (R04_reads db alt _domainEq h_byteSize h_fileIn h_rangeAt),
    (R05_reads db alt _domainEq h_buildPath h_memberOf h_optionAt h_requiresFlag h_targetUnit h_validTarget),
    h_lexical]

-- 区分父级和导入；受限语言模型只允许这两类边。
def R08P (db : Base) (t scope outer : Nat) : Prop :=
  (∃ file ∈ db.ids, (∃ kind ∈ db.ids, ((fact db "scopeFile" [scope, file]) ∧ (R05P db t file) ∧ (fact db "scopeLink" [scope, kind, outer]) ∧ ((kind = 0) ∨ (kind = 1)))))

def R08B (db : Base) (t scope outer : Nat) : Bool :=
  (someId db (fun file => (someId db (fun kind => ((scan db "scopeFile" [scope, file]) && (R05B db t file) && (scan db "scopeLink" [scope, kind, outer]) && ((decide (kind = 0)) || (decide (kind = 1))))))))

theorem R08_correct (db : Base) (t scope outer : Nat) :
    R08B db t scope outer = true ↔ R08P db t scope outer := by
  simp only [R08B, R08P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R05_correct]

-- Changing any other base tables preserves this answer.
theorem R08_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R08B db = R08B alt := by
  funext t scope outer
  simp only [R08B,
    someId,
    _domainEq,
    (R05_reads db alt _domainEq h_buildPath h_memberOf h_optionAt h_requiresFlag h_targetUnit h_validTarget),
    h_scopeFile,
    h_scopeLink]

def scopePathB (db : Base) (t x y : Nat) := warshall (R08B db t) db.ids x y
def scopePathP (db : Base) (t x y : Nat) := Via (R08P db t) db.ids x y
theorem scopePath_correct (db : Base) (t x y : Nat) :
    scopePathB db t x y = true ↔ scopePathP db t x y :=
  warshall_ok _ _ (R08_correct db t) _ _ _

-- Changing any other base tables preserves this answer.
theorem scopePath_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    scopePathB db = scopePathB alt := by
  funext t x y
  simp only [scopePathB,
    someId,
    _domainEq,
    (R08_reads db alt _domainEq h_buildPath h_memberOf h_optionAt h_requiresFlag h_scopeFile h_scopeLink h_targetUnit h_validTarget)]

-- 按名字空间和可见性连接。
def rawNameP (db : Base) (t ref decl : Nat) : Prop :=
  (∃ s ∈ db.ids, (∃ d ∈ db.ids, (∃ n ∈ db.ids, (∃ ns ∈ db.ids, ((R07P db t s ref) ∧ (fact db "lexical" [ref, s, 1]) ∧ (R07P db t d decl) ∧ (fact db "lexical" [decl, d, 0]) ∧ (fact db "spelling" [ref, n, ns]) ∧ (fact db "spelling" [decl, n, ns]) ∧ ((s = d) ∨ (scopePathP db t s d)) ∧ ((s = d) ∨ (fact db "exported" [decl])))))))

def rawNameB (db : Base) (t ref decl : Nat) : Bool :=
  (someId db (fun s => (someId db (fun d => (someId db (fun n => (someId db (fun ns => ((R07B db t s ref) && (scan db "lexical" [ref, s, 1]) && (R07B db t d decl) && (scan db "lexical" [decl, d, 0]) && (scan db "spelling" [ref, n, ns]) && (scan db "spelling" [decl, n, ns]) && ((decide (s = d)) || (scopePathB db t s d)) && ((decide (s = d)) || (scan db "exported" [decl])))))))))))

theorem rawName_correct (db : Base) (t ref decl : Nat) :
    rawNameB db t ref decl = true ↔ rawNameP db t ref decl := by
  simp only [rawNameB, rawNameP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R07_correct, scopePath_correct]

-- Changing any other base tables preserves this answer.
theorem rawName_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_exported : scan db "exported" = scan alt "exported")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_spelling : scan db "spelling" = scan alt "spelling")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    rawNameB db = rawNameB alt := by
  funext t ref decl
  simp only [rawNameB,
    someId,
    _domainEq,
    (R07_reads db alt _domainEq h_buildPath h_byteSize h_fileIn h_lexical h_memberOf h_optionAt h_rangeAt h_requiresFlag h_targetUnit h_validTarget),
    (scopePath_reads db alt _domainEq h_buildPath h_memberOf h_optionAt h_requiresFlag h_scopeFile h_scopeLink h_targetUnit h_validTarget),
    h_exported,
    h_lexical,
    h_spelling]

-- 用查找图的严格先后关系计算遮蔽。环中互达者并列。
def nearerP (db : Base) (t ref near far : Nat) : Prop :=
  (∃ origin ∈ db.ids, (∃ a ∈ db.ids, (∃ b ∈ db.ids, ((fact db "lexical" [ref, origin, 1]) ∧ (fact db "lexical" [near, a, 0]) ∧ (fact db "lexical" [far, b, 0]) ∧ (¬ (a = b)) ∧ ((origin = a) ∨ (scopePathP db t origin a)) ∧ (scopePathP db t a b) ∧ (¬ (scopePathP db t b a))))))

def nearerB (db : Base) (t ref near far : Nat) : Bool :=
  (someId db (fun origin => (someId db (fun a => (someId db (fun b => ((scan db "lexical" [ref, origin, 1]) && (scan db "lexical" [near, a, 0]) && (scan db "lexical" [far, b, 0]) && (!(decide (a = b))) && ((decide (origin = a)) || (scopePathB db t origin a)) && (scopePathB db t a b) && (!(scopePathB db t b a)))))))))

theorem nearer_correct (db : Base) (t ref near far : Nat) :
    nearerB db t ref near far = true ↔ nearerP db t ref near far := by
  simp only [nearerB, nearerP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, scopePath_correct]

-- Changing any other base tables preserves this answer.
theorem nearer_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    nearerB db = nearerB alt := by
  funext t ref near far
  simp only [nearerB,
    someId,
    _domainEq,
    (scopePath_reads db alt _domainEq h_buildPath h_memberOf h_optionAt h_requiresFlag h_scopeFile h_scopeLink h_targetUnit h_validTarget),
    h_lexical]

-- 按词法与导入图的可达偏序排除更远声明，并列保留。语言特有导入优先级不在片段内。
def R09P (db : Base) (t ref decl : Nat) : Prop :=
  ((rawNameP db t ref decl) ∧ (¬ (∃ other ∈ db.ids, ((rawNameP db t ref other) ∧ (nearerP db t ref other decl)))))

def R09B (db : Base) (t ref decl : Nat) : Bool :=
  ((rawNameB db t ref decl) && (!(someId db (fun other => ((rawNameB db t ref other) && (nearerB db t ref other decl))))))

theorem R09_correct (db : Base) (t ref decl : Nat) :
    R09B db t ref decl = true ↔ R09P db t ref decl := by
  simp only [R09B, R09P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, nearer_correct, rawName_correct]

-- Changing any other base tables preserves this answer.
theorem R09_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_exported : scan db "exported" = scan alt "exported")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_spelling : scan db "spelling" = scan alt "spelling")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R09B db = R09B alt := by
  funext t ref decl
  simp only [R09B,
    someId,
    _domainEq,
    (nearer_reads db alt _domainEq h_buildPath h_lexical h_memberOf h_optionAt h_requiresFlag h_scopeFile h_scopeLink h_targetUnit h_validTarget),
    (rawName_reads db alt _domainEq h_buildPath h_byteSize h_exported h_fileIn h_lexical h_memberOf h_optionAt h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_spelling h_targetUnit h_validTarget)]

-- 按位置精确类型匹配，允许不带参数约束的普通引用。
def viableP (db : Base) (t ref decl : Nat) : Prop :=
  ((R09P db t ref decl) ∧ (¬ (∃ i ∈ db.ids, (∃ typ ∈ db.ids, ((fact db "expects" [ref, i, typ]) ∧ (¬ (fact db "parameterType" [decl, i, typ])))))) ∧ ((¬ (∃ n ∈ db.ids, (fact db "callArity" [ref, n]))) ∨ (∃ n ∈ db.ids, ((fact db "callArity" [ref, n]) ∧ (fact db "formalArity" [decl, n])))))

def viableB (db : Base) (t ref decl : Nat) : Bool :=
  ((R09B db t ref decl) && (!(someId db (fun i => (someId db (fun typ => ((scan db "expects" [ref, i, typ]) && (!(scan db "parameterType" [decl, i, typ])))))))) && ((!(someId db (fun n => (scan db "callArity" [ref, n])))) || (someId db (fun n => ((scan db "callArity" [ref, n]) && (scan db "formalArity" [decl, n]))))))

theorem viable_correct (db : Base) (t ref decl : Nat) :
    viableB db t ref decl = true ↔ viableP db t ref decl := by
  simp only [viableB, viableP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R09_correct]

-- Changing any other base tables preserves this answer.
theorem viable_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_callArity : scan db "callArity" = scan alt "callArity")
    (h_expects : scan db "expects" = scan alt "expects")
    (h_exported : scan db "exported" = scan alt "exported")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_formalArity : scan db "formalArity" = scan alt "formalArity")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_parameterType : scan db "parameterType" = scan alt "parameterType")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_spelling : scan db "spelling" = scan alt "spelling")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    viableB db = viableB alt := by
  funext t ref decl
  simp only [viableB,
    someId,
    _domainEq,
    (R09_reads db alt _domainEq h_buildPath h_byteSize h_exported h_fileIn h_lexical h_memberOf h_optionAt h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_spelling h_targetUnit h_validTarget),
    h_callArity,
    h_expects,
    h_formalArity,
    h_parameterType]

-- 在已封闭查找范围内只确认唯一适用候选。未覆盖隐式转换排名。
def R10P (db : Base) (t ref decl : Nat) : Prop :=
  ((fact db "completeScope" [t, ref]) ∧ (viableP db t ref decl) ∧ (¬ (∃ other ∈ db.ids, ((viableP db t ref other) ∧ (¬ (other = decl))))))

def R10B (db : Base) (t ref decl : Nat) : Bool :=
  ((scan db "completeScope" [t, ref]) && (viableB db t ref decl) && (!(someId db (fun other => ((viableB db t ref other) && (!(decide (other = decl))))))))

theorem R10_correct (db : Base) (t ref decl : Nat) :
    R10B db t ref decl = true ↔ R10P db t ref decl := by
  simp only [R10B, R10P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, viable_correct]

-- Changing any other base tables preserves this answer.
theorem R10_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_callArity : scan db "callArity" = scan alt "callArity")
    (h_completeScope : scan db "completeScope" = scan alt "completeScope")
    (h_expects : scan db "expects" = scan alt "expects")
    (h_exported : scan db "exported" = scan alt "exported")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_formalArity : scan db "formalArity" = scan alt "formalArity")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_parameterType : scan db "parameterType" = scan alt "parameterType")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_spelling : scan db "spelling" = scan alt "spelling")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R10B db = R10B alt := by
  funext t ref decl
  simp only [R10B,
    someId,
    _domainEq,
    (viable_reads db alt _domainEq h_buildPath h_byteSize h_callArity h_expects h_exported h_fileIn h_formalArity h_lexical h_memberOf h_optionAt h_parameterType h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_spelling h_targetUnit h_validTarget),
    h_completeScope]

-- 交换查询参数反查确认使用点。
def R11P (db : Base) (t decl ref : Nat) : Prop :=
  (R10P db t ref decl)

def R11B (db : Base) (t decl ref : Nat) : Bool :=
  (R10B db t ref decl)

theorem R11_correct (db : Base) (t decl ref : Nat) :
    R11B db t decl ref = true ↔ R11P db t decl ref := by
  simp only [R11B, R11P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R10_correct]

-- Changing any other base tables preserves this answer.
theorem R11_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_callArity : scan db "callArity" = scan alt "callArity")
    (h_completeScope : scan db "completeScope" = scan alt "completeScope")
    (h_expects : scan db "expects" = scan alt "expects")
    (h_exported : scan db "exported" = scan alt "exported")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_formalArity : scan db "formalArity" = scan alt "formalArity")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_parameterType : scan db "parameterType" = scan alt "parameterType")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_spelling : scan db "spelling" = scan alt "spelling")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R11B db = R11B alt := by
  funext t decl ref
  simp only [R11B,
    someId,
    _domainEq,
    (R10_reads db alt _domainEq h_buildPath h_byteSize h_callArity h_completeScope h_expects h_exported h_fileIn h_formalArity h_lexical h_memberOf h_optionAt h_parameterType h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_spelling h_targetUnit h_validTarget)]

-- 由类型体作用域定位成员。
def R12P (db : Base) (t owner decl : Nat) : Prop :=
  (∃ scope ∈ db.ids, ((fact db "bodyScope" [owner, scope]) ∧ (R07P db t scope decl) ∧ (fact db "lexical" [decl, scope, 0])))

def R12B (db : Base) (t owner decl : Nat) : Bool :=
  (someId db (fun scope => ((scan db "bodyScope" [owner, scope]) && (R07B db t scope decl) && (scan db "lexical" [decl, scope, 0]))))

theorem R12_correct (db : Base) (t owner decl : Nat) :
    R12B db t owner decl = true ↔ R12P db t owner decl := by
  simp only [R12B, R12P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R07_correct]

-- Changing any other base tables preserves this answer.
theorem R12_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_bodyScope : scan db "bodyScope" = scan alt "bodyScope")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R12B db = R12B alt := by
  funext t owner decl
  simp only [R12B,
    someId,
    _domainEq,
    (R07_reads db alt _domainEq h_buildPath h_byteSize h_fileIn h_lexical h_memberOf h_optionAt h_rangeAt h_requiresFlag h_targetUnit h_validTarget),
    h_bodyScope,
    h_lexical]

-- 子节点角色 2 表示显式类型注记。
def R13P (db : Base) (t decl expr : Nat) : Prop :=
  (∃ scope ∈ db.ids, ((R07P db t scope decl) ∧ (fact db "lexical" [decl, scope, 0]) ∧ (fact db "syntaxChild" [decl, 2, expr])))

def R13B (db : Base) (t decl expr : Nat) : Bool :=
  (someId db (fun scope => ((R07B db t scope decl) && (scan db "lexical" [decl, scope, 0]) && (scan db "syntaxChild" [decl, 2, expr]))))

theorem R13_correct (db : Base) (t decl expr : Nat) :
    R13B db t decl expr = true ↔ R13P db t decl expr := by
  simp only [R13B, R13P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R07_correct]

-- Changing any other base tables preserves this answer.
theorem R13_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_syntaxChild : scan db "syntaxChild" = scan alt "syntaxChild")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R13B db = R13B alt := by
  funext t decl expr
  simp only [R13B,
    someId,
    _domainEq,
    (R07_reads db alt _domainEq h_buildPath h_byteSize h_fileIn h_lexical h_memberOf h_optionAt h_rangeAt h_requiresFlag h_targetUnit h_validTarget),
    h_lexical,
    h_syntaxChild]

-- 角色 3 表示调用，按最近函数体归属，保留独立调用位置。
def R14P (db : Base) (t fn site : Nat) : Prop :=
  (∃ file ∈ db.ids, ((R05P db t file) ∧ (R04P db file site) ∧ (fact db "enclosing" [site, fn]) ∧ (fact db "tokenRole" [site, 3])))

def R14B (db : Base) (t fn site : Nat) : Bool :=
  (someId db (fun file => ((R05B db t file) && (R04B db file site) && (scan db "enclosing" [site, fn]) && (scan db "tokenRole" [site, 3]))))

theorem R14_correct (db : Base) (t fn site : Nat) :
    R14B db t fn site = true ↔ R14P db t fn site := by
  simp only [R14B, R14P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R04_correct, R05_correct]

-- Changing any other base tables preserves this answer.
theorem R14_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_enclosing : scan db "enclosing" = scan alt "enclosing")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R14B db = R14B alt := by
  funext t fn site
  simp only [R14B,
    someId,
    _domainEq,
    (R04_reads db alt _domainEq h_byteSize h_fileIn h_rangeAt),
    (R05_reads db alt _domainEq h_buildPath h_memberOf h_optionAt h_requiresFlag h_targetUnit h_validTarget),
    h_enclosing,
    h_tokenRole]

-- 取显式基类头绑定与泛型实参。合法性片段为类型且非封闭。
def R15P (db : Base) (t owner parent subst : Nat) : Prop :=
  (∃ expr ∈ db.ids, (∃ ref ∈ db.ids, ((fact db "baseClause" [owner, expr]) ∧ (fact db "headToken" [expr, ref]) ∧ (R10P db t ref parent) ∧ (fact db "typeArgs" [expr, subst]) ∧ (fact db "typeDecl" [parent]) ∧ (¬ (fact db "sealedType" [parent])))))

def R15B (db : Base) (t owner parent subst : Nat) : Bool :=
  (someId db (fun expr => (someId db (fun ref => ((scan db "baseClause" [owner, expr]) && (scan db "headToken" [expr, ref]) && (R10B db t ref parent) && (scan db "typeArgs" [expr, subst]) && (scan db "typeDecl" [parent]) && (!(scan db "sealedType" [parent])))))))

theorem R15_correct (db : Base) (t owner parent subst : Nat) :
    R15B db t owner parent subst = true ↔ R15P db t owner parent subst := by
  simp only [R15B, R15P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R10_correct]

-- Changing any other base tables preserves this answer.
theorem R15_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_baseClause : scan db "baseClause" = scan alt "baseClause")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_callArity : scan db "callArity" = scan alt "callArity")
    (h_completeScope : scan db "completeScope" = scan alt "completeScope")
    (h_expects : scan db "expects" = scan alt "expects")
    (h_exported : scan db "exported" = scan alt "exported")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_formalArity : scan db "formalArity" = scan alt "formalArity")
    (h_headToken : scan db "headToken" = scan alt "headToken")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_parameterType : scan db "parameterType" = scan alt "parameterType")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_sealedType : scan db "sealedType" = scan alt "sealedType")
    (h_spelling : scan db "spelling" = scan alt "spelling")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_typeArgs : scan db "typeArgs" = scan alt "typeArgs")
    (h_typeDecl : scan db "typeDecl" = scan alt "typeDecl")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R15B db = R15B alt := by
  funext t owner parent subst
  simp only [R15B,
    someId,
    _domainEq,
    (R10_reads db alt _domainEq h_buildPath h_byteSize h_callArity h_completeScope h_expects h_exported h_fileIn h_formalArity h_lexical h_memberOf h_optionAt h_parameterType h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_spelling h_targetUnit h_validTarget),
    h_baseClause,
    h_headToken,
    h_sealedType,
    h_typeArgs,
    h_typeDecl]

end TriAI.E2E
