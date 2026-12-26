import TriAI.E2EE

namespace TriAI.E2E

set_option maxHeartbeats 3000000


-- 在声明的半开版本范围内。
def docYesP (db : Base) (doc snap : Nat) : Prop :=
  (∃ v ∈ db.ids, (∃ lo ∈ db.ids, (∃ hi ∈ db.ids, ((fact db "releaseNo" [snap, v]) ∧ (fact db "docRange" [doc, lo, hi]) ∧ (lo ≤ v) ∧ (v < hi)))))

def docYesB (db : Base) (doc snap : Nat) : Bool :=
  (someId db (fun v => (someId db (fun lo => (someId db (fun hi => ((scan db "releaseNo" [snap, v]) && (scan db "docRange" [doc, lo, hi]) && (decide (lo ≤ v)) && (decide (v < hi)))))))))

theorem docYes_correct (db : Base) (doc snap : Nat) :
    docYesB db doc snap = true ↔ docYesP db doc snap := by
  simp only [docYesB, docYesP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq]

-- Changing any other base tables preserves this answer.
theorem docYes_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_docRange : scan db "docRange" = scan alt "docRange")
    (h_releaseNo : scan db "releaseNo" = scan alt "releaseNo") :
    docYesB db = docYesB alt := by
  funext doc snap
  simp only [docYesB,
    someId,
    _domainEq,
    h_docRange,
    h_releaseNo]

-- 文档适用、已排除、未知分别编码为 1、0、2。没有证据不视为排除。
def R55P (db : Base) (doc snap state : Nat) : Prop :=
  (((state = 1) ∧ (docYesP db doc snap)) ∨ ((state = 0) ∧ (fact db "completeRanges" [doc]) ∧ (∃ v ∈ db.ids, (fact db "releaseNo" [snap, v])) ∧ (¬ (docYesP db doc snap))) ∨ ((state = 2) ∧ (¬ (docYesP db doc snap)) ∧ (¬ ((fact db "completeRanges" [doc]) ∧ (∃ v ∈ db.ids, (fact db "releaseNo" [snap, v]))))))

def R55B (db : Base) (doc snap state : Nat) : Bool :=
  (((decide (state = 1)) && (docYesB db doc snap)) || ((decide (state = 0)) && (scan db "completeRanges" [doc]) && (someId db (fun v => (scan db "releaseNo" [snap, v]))) && (!(docYesB db doc snap))) || ((decide (state = 2)) && (!(docYesB db doc snap)) && (!((scan db "completeRanges" [doc]) && (someId db (fun v => (scan db "releaseNo" [snap, v])))))))

theorem R55_correct (db : Base) (doc snap state : Nat) :
    R55B db doc snap state = true ↔ R55P db doc snap state := by
  simp only [R55B, R55P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, docYes_correct]

-- Changing any other base tables preserves this answer.
theorem R55_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_completeRanges : scan db "completeRanges" = scan alt "completeRanges")
    (h_docRange : scan db "docRange" = scan alt "docRange")
    (h_releaseNo : scan db "releaseNo" = scan alt "releaseNo") :
    R55B db = R55B alt := by
  funext doc snap state
  simp only [R55B,
    someId,
    _domainEq,
    (docYes_reads db alt _domainEq h_docRange h_releaseNo),
    h_completeRanges,
    h_releaseNo]

-- 文档版本适用时，解析代码名或唯一章节锚点。
def R56P (db : Base) (snap frag target : Nat) : Prop :=
  (∃ doc ∈ db.ids, (∃ ref ∈ db.ids, ((fact db "rangeAtDoc" [frag, doc]) ∧ (R55P db doc snap 1) ∧ (fact db "textRef" [frag, ref]) ∧ ((R10P db snap ref target) ∨ (∃ anchor ∈ db.ids, ((fact db "linkToken" [ref, anchor]) ∧ (fact db "sectionAnchor" [doc, anchor, target]) ∧ (¬ (∃ other ∈ db.ids, ((fact db "sectionAnchor" [doc, anchor, other]) ∧ (¬ (other = target)))))))))))

def R56B (db : Base) (snap frag target : Nat) : Bool :=
  (someId db (fun doc => (someId db (fun ref => ((scan db "rangeAtDoc" [frag, doc]) && (R55B db doc snap 1) && (scan db "textRef" [frag, ref]) && ((R10B db snap ref target) || (someId db (fun anchor => ((scan db "linkToken" [ref, anchor]) && (scan db "sectionAnchor" [doc, anchor, target]) && (!(someId db (fun other => ((scan db "sectionAnchor" [doc, anchor, other]) && (!(decide (other = target))))))))))))))))

theorem R56_correct (db : Base) (snap frag target : Nat) :
    R56B db snap frag target = true ↔ R56P db snap frag target := by
  simp only [R56B, R56P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R10_correct, R55_correct]

-- Changing any other base tables preserves this answer.
theorem R56_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_callArity : scan db "callArity" = scan alt "callArity")
    (h_completeRanges : scan db "completeRanges" = scan alt "completeRanges")
    (h_completeScope : scan db "completeScope" = scan alt "completeScope")
    (h_docRange : scan db "docRange" = scan alt "docRange")
    (h_expects : scan db "expects" = scan alt "expects")
    (h_exported : scan db "exported" = scan alt "exported")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_formalArity : scan db "formalArity" = scan alt "formalArity")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_linkToken : scan db "linkToken" = scan alt "linkToken")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_parameterType : scan db "parameterType" = scan alt "parameterType")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_rangeAtDoc : scan db "rangeAtDoc" = scan alt "rangeAtDoc")
    (h_releaseNo : scan db "releaseNo" = scan alt "releaseNo")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_sectionAnchor : scan db "sectionAnchor" = scan alt "sectionAnchor")
    (h_spelling : scan db "spelling" = scan alt "spelling")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_textRef : scan db "textRef" = scan alt "textRef")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R56B db = R56B alt := by
  funext snap frag target
  simp only [R56B,
    someId,
    _domainEq,
    (R10_reads db alt _domainEq h_buildPath h_byteSize h_callArity h_completeScope h_expects h_exported h_fileIn h_formalArity h_lexical h_memberOf h_optionAt h_parameterType h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_spelling h_targetUnit h_validTarget),
    (R55_reads db alt _domainEq h_completeRanges h_docRange h_releaseNo),
    h_linkToken,
    h_rangeAtDoc,
    h_sectionAnchor,
    h_textRef]

-- 以示例上下文中登记的嵌入片段为范围，求可能使用的目标。示例文件须作为独立虚拟输入。
def R57P (db : Base) (snap frag impl : Nat) : Prop :=
  (∃ site ∈ db.ids, (∃ doc ∈ db.ids, ((fact db "rangeAtDoc" [frag, doc]) ∧ (R55P db doc snap 1) ∧ (fact db "exampleSite" [frag, site]) ∧ (R18P db snap site impl))))

def R57B (db : Base) (snap frag impl : Nat) : Bool :=
  (someId db (fun site => (someId db (fun doc => ((scan db "rangeAtDoc" [frag, doc]) && (R55B db doc snap 1) && (scan db "exampleSite" [frag, site]) && (R18B db snap site impl))))))

theorem R57_correct (db : Base) (snap frag impl : Nat) :
    R57B db snap frag impl = true ↔ R57P db snap frag impl := by
  simp only [R57B, R57P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R18_correct, R55_correct]

-- Changing any other base tables preserves this answer.
theorem R57_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_baseClause : scan db "baseClause" = scan alt "baseClause")
    (h_bodyScope : scan db "bodyScope" = scan alt "bodyScope")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_callArity : scan db "callArity" = scan alt "callArity")
    (h_calleeName : scan db "calleeName" = scan alt "calleeName")
    (h_completeRanges : scan db "completeRanges" = scan alt "completeRanges")
    (h_completeScope : scan db "completeScope" = scan alt "completeScope")
    (h_concrete : scan db "concrete" = scan alt "concrete")
    (h_docRange : scan db "docRange" = scan alt "docRange")
    (h_enclosing : scan db "enclosing" = scan alt "enclosing")
    (h_exampleSite : scan db "exampleSite" = scan alt "exampleSite")
    (h_expects : scan db "expects" = scan alt "expects")
    (h_exported : scan db "exported" = scan alt "exported")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_formalArity : scan db "formalArity" = scan alt "formalArity")
    (h_headToken : scan db "headToken" = scan alt "headToken")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_literalType : scan db "literalType" = scan alt "literalType")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_parameterType : scan db "parameterType" = scan alt "parameterType")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_rangeAtDoc : scan db "rangeAtDoc" = scan alt "rangeAtDoc")
    (h_receiverAt : scan db "receiverAt" = scan alt "receiverAt")
    (h_releaseNo : scan db "releaseNo" = scan alt "releaseNo")
    (h_renderedType : scan db "renderedType" = scan alt "renderedType")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_sameType : scan db "sameType" = scan alt "sameType")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_sealedType : scan db "sealedType" = scan alt "sealedType")
    (h_slotKey : scan db "slotKey" = scan alt "slotKey")
    (h_spelling : scan db "spelling" = scan alt "spelling")
    (h_staticMethod : scan db "staticMethod" = scan alt "staticMethod")
    (h_syntaxChild : scan db "syntaxChild" = scan alt "syntaxChild")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_typeArgs : scan db "typeArgs" = scan alt "typeArgs")
    (h_typeDecl : scan db "typeDecl" = scan alt "typeDecl")
    (h_typeVariable : scan db "typeVariable" = scan alt "typeVariable")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R57B db = R57B alt := by
  funext snap frag impl
  simp only [R57B,
    someId,
    _domainEq,
    (R18_reads db alt _domainEq h_baseClause h_bodyScope h_buildPath h_byteSize h_callArity h_calleeName h_completeScope h_concrete h_enclosing h_expects h_exported h_fileIn h_formalArity h_headToken h_lexical h_literalType h_memberOf h_optionAt h_parameterType h_rangeAt h_receiverAt h_renderedType h_requiresFlag h_sameType h_scopeFile h_scopeLink h_sealedType h_slotKey h_spelling h_staticMethod h_syntaxChild h_targetUnit h_tokenRole h_typeArgs h_typeDecl h_typeVariable h_validTarget),
    (R55_reads db alt _domainEq h_completeRanges h_docRange h_releaseNo),
    h_exampleSite,
    h_rangeAtDoc]

-- 只返回有效且未遭明确反对的概念映射。相似度不构成证明。
def R58P (db : Base) (snap concept obj : Nat) : Prop :=
  (∃ ev ∈ db.ids, (∃ valid ∈ db.ids, (∃ known ∈ db.ids, ((fact db "asOf" [snap, valid, known]) ∧ (visibleAtP db ev valid known) ∧ (fact db "mappingRecord" [ev, concept, obj, 1]) ∧ (¬ (∃ denial ∈ db.ids, ((visibleAtP db denial valid known) ∧ (fact db "mappingRecord" [denial, concept, obj, 0]))))))))

def R58B (db : Base) (snap concept obj : Nat) : Bool :=
  (someId db (fun ev => (someId db (fun valid => (someId db (fun known => ((scan db "asOf" [snap, valid, known]) && (visibleAtB db ev valid known) && (scan db "mappingRecord" [ev, concept, obj, 1]) && (!(someId db (fun denial => ((visibleAtB db denial valid known) && (scan db "mappingRecord" [denial, concept, obj, 0]))))))))))))

theorem R58_correct (db : Base) (snap concept obj : Nat) :
    R58B db snap concept obj = true ↔ R58P db snap concept obj := by
  simp only [R58B, R58P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, visibleAt_correct]

-- Changing any other base tables preserves this answer.
theorem R58_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_mappingRecord : scan db "mappingRecord" = scan alt "mappingRecord") :
    R58B db = R58B alt := by
  funext snap concept obj
  simp only [R58B,
    someId,
    _domainEq,
    (visibleAt_reads db alt _domainEq h_envelope),
    h_asOf,
    h_mappingRecord]

-- 对齐构建与观测对象，匹配原子效应主张。一次见证不证明全称性质。
def R59P (db : Base) (snap claim eventId : Nat) : Prop :=
  ((R43P db snap claim) ∧ (∃ obj ∈ db.ids, (∃ effect ∈ db.ids, (∃ inst ∈ db.ids, (∃ build ∈ db.ids, ((R34P db eventId 0 inst) ∧ (fact db "instanceBuild" [inst, build]) ∧ (fact db "snapshotBuild" [snap, build]) ∧ (fact db "expectsEffect" [claim, obj, effect]) ∧ (R40P db eventId obj effect)))))))

def R59B (db : Base) (snap claim eventId : Nat) : Bool :=
  ((R43B db snap claim) && (someId db (fun obj => (someId db (fun effect => (someId db (fun inst => (someId db (fun build => ((R34B db eventId 0 inst) && (scan db "instanceBuild" [inst, build]) && (scan db "snapshotBuild" [snap, build]) && (scan db "expectsEffect" [claim, obj, effect]) && (R40B db eventId obj effect)))))))))))

theorem R59_correct (db : Base) (snap claim eventId : Nat) :
    R59B db snap claim eventId = true ↔ R59P db snap claim eventId := by
  simp only [R59B, R59P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R34_correct, R40_correct, R43_correct]

-- Changing any other base tables preserves this answer.
theorem R59_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_enabledIn : scan db "enabledIn" = scan alt "enabledIn")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_eventRow : scan db "eventRow" = scan alt "eventRow")
    (h_expectsEffect : scan db "expectsEffect" = scan alt "expectsEffect")
    (h_instanceBuild : scan db "instanceBuild" = scan alt "instanceBuild")
    (h_observation : scan db "observation" = scan alt "observation")
    (h_parentInput : scan db "parentInput" = scan alt "parentInput")
    (h_scopeOf : scan db "scopeOf" = scan alt "scopeOf")
    (h_snapshotBuild : scan db "snapshotBuild" = scan alt "snapshotBuild")
    (h_statement : scan db "statement" = scan alt "statement") :
    R59B db = R59B alt := by
  funext snap claim eventId
  simp only [R59B,
    someId,
    _domainEq,
    (R34_reads db alt _domainEq h_eventRow h_parentInput),
    (R40_reads db alt _domainEq h_eventRow h_observation h_parentInput),
    (R43_reads db alt _domainEq h_asOf h_enabledIn h_envelope h_scopeOf h_statement),
    h_expectsEffect,
    h_instanceBuild,
    h_snapshotBuild]

-- 连接适用文档、原文范围、规范性和条款主体。
def R60P (db : Base) (snap frag obj clause : Nat) : Prop :=
  (∃ doc ∈ db.ids, (∃ role ∈ db.ids, ((fact db "rangeAtDoc" [frag, doc]) ∧ (R55P db doc snap 1) ∧ (fact db "clauseSpan" [clause, frag]) ∧ (fact db "normative" [clause]) ∧ (R37P db clause obj role))))

def R60B (db : Base) (snap frag obj clause : Nat) : Bool :=
  (someId db (fun doc => (someId db (fun role => ((scan db "rangeAtDoc" [frag, doc]) && (R55B db doc snap 1) && (scan db "clauseSpan" [clause, frag]) && (scan db "normative" [clause]) && (R37B db clause obj role))))))

theorem R60_correct (db : Base) (snap frag obj clause : Nat) :
    R60B db snap frag obj clause = true ↔ R60P db snap frag obj clause := by
  simp only [R60B, R60P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R37_correct, R55_correct]

-- Changing any other base tables preserves this answer.
theorem R60_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_clauseSpan : scan db "clauseSpan" = scan alt "clauseSpan")
    (h_completeRanges : scan db "completeRanges" = scan alt "completeRanges")
    (h_contractRow : scan db "contractRow" = scan alt "contractRow")
    (h_docRange : scan db "docRange" = scan alt "docRange")
    (h_normative : scan db "normative" = scan alt "normative")
    (h_rangeAtDoc : scan db "rangeAtDoc" = scan alt "rangeAtDoc")
    (h_releaseNo : scan db "releaseNo" = scan alt "releaseNo")
    (h_subjectOf : scan db "subjectOf" = scan alt "subjectOf") :
    R60B db = R60B alt := by
  funext snap frag obj clause
  simp only [R60B,
    someId,
    _domainEq,
    (R37_reads db alt _domainEq h_contractRow h_subjectOf),
    (R55_reads db alt _domainEq h_completeRanges h_docRange h_releaseNo),
    h_clauseSpan,
    h_normative,
    h_rangeAtDoc]

-- 仅投影本次发布清单中的提议。保留未否决的分类，不把它当成已采信的依据。
def R61P (db : Base) (snap frag label claim : Nat) : Prop :=
  (∃ task ∈ db.ids, (∃ item ∈ db.ids, (∃ doc ∈ db.ids, ((fact db "rangeAtDoc" [frag, doc]) ∧ (R55P db doc snap 1) ∧ (fact db "taskInput" [task, frag]) ∧ (fact db "candidateItem" [task, item, claim]) ∧ (fact db "published" [snap, item]) ∧ (fact db "tagAt" [item, label]) ∧ (fact db "category" [snap, label]) ∧ (¬ (fact db "rejected" [snap, item]))))))

def R61B (db : Base) (snap frag label claim : Nat) : Bool :=
  (someId db (fun task => (someId db (fun item => (someId db (fun doc => ((scan db "rangeAtDoc" [frag, doc]) && (R55B db doc snap 1) && (scan db "taskInput" [task, frag]) && (scan db "candidateItem" [task, item, claim]) && (scan db "published" [snap, item]) && (scan db "tagAt" [item, label]) && (scan db "category" [snap, label]) && (!(scan db "rejected" [snap, item])))))))))

theorem R61_correct (db : Base) (snap frag label claim : Nat) :
    R61B db snap frag label claim = true ↔ R61P db snap frag label claim := by
  simp only [R61B, R61P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R55_correct]

-- Changing any other base tables preserves this answer.
theorem R61_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_candidateItem : scan db "candidateItem" = scan alt "candidateItem")
    (h_category : scan db "category" = scan alt "category")
    (h_completeRanges : scan db "completeRanges" = scan alt "completeRanges")
    (h_docRange : scan db "docRange" = scan alt "docRange")
    (h_published : scan db "published" = scan alt "published")
    (h_rangeAtDoc : scan db "rangeAtDoc" = scan alt "rangeAtDoc")
    (h_rejected : scan db "rejected" = scan alt "rejected")
    (h_releaseNo : scan db "releaseNo" = scan alt "releaseNo")
    (h_tagAt : scan db "tagAt" = scan alt "tagAt")
    (h_taskInput : scan db "taskInput" = scan alt "taskInput") :
    R61B db = R61B alt := by
  funext snap frag label claim
  simp only [R61B,
    someId,
    _domainEq,
    (R55_reads db alt _domainEq h_completeRanges h_docRange h_releaseNo),
    h_candidateItem,
    h_category,
    h_published,
    h_rangeAtDoc,
    h_rejected,
    h_tagAt,
    h_taskInput]

-- 限定到同一条证据的来源、决策、选项、版本作用域与窗口。
def reasonAttestationP (db : Base) (snap decision choice reason ev sign : Nat) : Prop :=
  (∃ valid ∈ db.ids, (∃ known ∈ db.ids, (∃ scope ∈ db.ids, ((fact db "asOf" [snap, valid, known]) ∧ (visibleAtP db ev valid known) ∧ (fact db "scopeOf" [ev, scope]) ∧ (fact db "enabledIn" [snap, scope]) ∧ (fact db "reasonStatement" [ev, decision, choice, reason, sign])))))

def reasonAttestationB (db : Base) (snap decision choice reason ev sign : Nat) : Bool :=
  (someId db (fun valid => (someId db (fun known => (someId db (fun scope => ((scan db "asOf" [snap, valid, known]) && (visibleAtB db ev valid known) && (scan db "scopeOf" [ev, scope]) && (scan db "enabledIn" [snap, scope]) && (scan db "reasonStatement" [ev, decision, choice, reason, sign]))))))))

theorem reasonAttestation_correct (db : Base) (snap decision choice reason ev sign : Nat) :
    reasonAttestationB db snap decision choice reason ev sign = true ↔ reasonAttestationP db snap decision choice reason ev sign := by
  simp only [reasonAttestationB, reasonAttestationP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, visibleAt_correct]

-- Changing any other base tables preserves this answer.
theorem reasonAttestation_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_enabledIn : scan db "enabledIn" = scan alt "enabledIn")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_reasonStatement : scan db "reasonStatement" = scan alt "reasonStatement")
    (h_scopeOf : scan db "scopeOf" = scan alt "scopeOf") :
    reasonAttestationB db = reasonAttestationB alt := by
  funext snap decision choice reason ev sign
  simp only [reasonAttestationB,
    someId,
    _domainEq,
    (visibleAt_reads db alt _domainEq h_envelope),
    h_asOf,
    h_enabledIn,
    h_reasonStatement,
    h_scopeOf]

-- 对指定决策选项给出当前版本的理由证据。0 未知、1 支持、2 否定、3 冲突。跨版本的反对记录不会污染本版本。
def R79P (db : Base) (snap decision choice reason state : Nat) : Prop :=
  (((((state = 1) ∨ (state = 3)) ∧ (∃ ev ∈ db.ids, (reasonAttestationP db snap decision choice reason ev 1))) ∨ (((state = 0) ∨ (state = 2)) ∧ (¬ (∃ ev ∈ db.ids, (reasonAttestationP db snap decision choice reason ev 1))))) ∧ ((((state = 2) ∨ (state = 3)) ∧ (∃ ev ∈ db.ids, (reasonAttestationP db snap decision choice reason ev 0))) ∨ (((state = 0) ∨ (state = 1)) ∧ (¬ (∃ ev ∈ db.ids, (reasonAttestationP db snap decision choice reason ev 0))))))

def R79B (db : Base) (snap decision choice reason state : Nat) : Bool :=
  (((((decide (state = 1)) || (decide (state = 3))) && (someId db (fun ev => (reasonAttestationB db snap decision choice reason ev 1)))) || (((decide (state = 0)) || (decide (state = 2))) && (!(someId db (fun ev => (reasonAttestationB db snap decision choice reason ev 1)))))) && ((((decide (state = 2)) || (decide (state = 3))) && (someId db (fun ev => (reasonAttestationB db snap decision choice reason ev 0)))) || (((decide (state = 0)) || (decide (state = 1))) && (!(someId db (fun ev => (reasonAttestationB db snap decision choice reason ev 0)))))))

theorem R79_correct (db : Base) (snap decision choice reason state : Nat) :
    R79B db snap decision choice reason state = true ↔ R79P db snap decision choice reason state := by
  simp only [R79B, R79P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, reasonAttestation_correct]

-- Changing any other base tables preserves this answer.
theorem R79_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_enabledIn : scan db "enabledIn" = scan alt "enabledIn")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_reasonStatement : scan db "reasonStatement" = scan alt "reasonStatement")
    (h_scopeOf : scan db "scopeOf" = scan alt "scopeOf") :
    R79B db = R79B alt := by
  funext snap decision choice reason state
  simp only [R79B,
    someId,
    _domainEq,
    (reasonAttestation_reads db alt _domainEq h_asOf h_enabledIn h_envelope h_reasonStatement h_scopeOf)]

-- 直接核查证据标识、原句、方案、决定及适用版本，作者陈述可以独立于 Agent 出现。
def R80P (db : Base) (snap obj decision choice reason frag ev : Nat) : Prop :=
  ((∃ doc ∈ db.ids, ((fact db "rangeAtDoc" [frag, doc]) ∧ (R55P db doc snap 1))) ∧ (fact db "decisionObject" [decision, obj]) ∧ (fact db "adopted" [decision, choice]) ∧ (R46P db snap decision 1) ∧ (fact db "directQuote" [frag, reason]) ∧ (R79P db snap decision choice reason 1) ∧ (reasonAttestationP db snap decision choice reason ev 1) ∧ (fact db "quotedAt" [ev, frag]))

def R80B (db : Base) (snap obj decision choice reason frag ev : Nat) : Bool :=
  ((someId db (fun doc => ((scan db "rangeAtDoc" [frag, doc]) && (R55B db doc snap 1)))) && (scan db "decisionObject" [decision, obj]) && (scan db "adopted" [decision, choice]) && (R46B db snap decision 1) && (scan db "directQuote" [frag, reason]) && (R79B db snap decision choice reason 1) && (reasonAttestationB db snap decision choice reason ev 1) && (scan db "quotedAt" [ev, frag]))

theorem R80_correct (db : Base) (snap obj decision choice reason frag ev : Nat) :
    R80B db snap obj decision choice reason frag ev = true ↔ R80P db snap obj decision choice reason frag ev := by
  simp only [R80B, R80P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R46_correct, R55_correct, R79_correct, reasonAttestation_correct]

-- Changing any other base tables preserves this answer.
theorem R80_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_adopted : scan db "adopted" = scan alt "adopted")
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_completeRanges : scan db "completeRanges" = scan alt "completeRanges")
    (h_decisionObject : scan db "decisionObject" = scan alt "decisionObject")
    (h_directQuote : scan db "directQuote" = scan alt "directQuote")
    (h_docRange : scan db "docRange" = scan alt "docRange")
    (h_enabledIn : scan db "enabledIn" = scan alt "enabledIn")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_quotedAt : scan db "quotedAt" = scan alt "quotedAt")
    (h_rangeAtDoc : scan db "rangeAtDoc" = scan alt "rangeAtDoc")
    (h_reasonStatement : scan db "reasonStatement" = scan alt "reasonStatement")
    (h_releaseNo : scan db "releaseNo" = scan alt "releaseNo")
    (h_scopeOf : scan db "scopeOf" = scan alt "scopeOf")
    (h_statement : scan db "statement" = scan alt "statement") :
    R80B db = R80B alt := by
  funext snap obj decision choice reason frag ev
  simp only [R80B,
    someId,
    _domainEq,
    (R46_reads db alt _domainEq h_asOf h_enabledIn h_envelope h_scopeOf h_statement),
    (R55_reads db alt _domainEq h_completeRanges h_docRange h_releaseNo),
    (R79_reads db alt _domainEq h_asOf h_enabledIn h_envelope h_reasonStatement h_scopeOf),
    (reasonAttestation_reads db alt _domainEq h_asOf h_enabledIn h_envelope h_reasonStatement h_scopeOf),
    h_adopted,
    h_decisionObject,
    h_directQuote,
    h_quotedAt,
    h_rangeAtDoc]

-- 只有可定位到同一版本与方案且无反对证据的明确理由可进入答案。单靠模型推断无法满足。
def R62P (db : Base) (snap obj decision choice reason frag : Nat) : Prop :=
  (∃ ev ∈ db.ids, (R80P db snap obj decision choice reason frag ev))

def R62B (db : Base) (snap obj decision choice reason frag : Nat) : Bool :=
  (someId db (fun ev => (R80B db snap obj decision choice reason frag ev)))

theorem R62_correct (db : Base) (snap obj decision choice reason frag : Nat) :
    R62B db snap obj decision choice reason frag = true ↔ R62P db snap obj decision choice reason frag := by
  simp only [R62B, R62P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R80_correct]

-- Changing any other base tables preserves this answer.
theorem R62_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_adopted : scan db "adopted" = scan alt "adopted")
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_completeRanges : scan db "completeRanges" = scan alt "completeRanges")
    (h_decisionObject : scan db "decisionObject" = scan alt "decisionObject")
    (h_directQuote : scan db "directQuote" = scan alt "directQuote")
    (h_docRange : scan db "docRange" = scan alt "docRange")
    (h_enabledIn : scan db "enabledIn" = scan alt "enabledIn")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_quotedAt : scan db "quotedAt" = scan alt "quotedAt")
    (h_rangeAtDoc : scan db "rangeAtDoc" = scan alt "rangeAtDoc")
    (h_reasonStatement : scan db "reasonStatement" = scan alt "reasonStatement")
    (h_releaseNo : scan db "releaseNo" = scan alt "releaseNo")
    (h_scopeOf : scan db "scopeOf" = scan alt "scopeOf")
    (h_statement : scan db "statement" = scan alt "statement") :
    R62B db = R62B alt := by
  funext snap obj decision choice reason frag
  simp only [R62B,
    someId,
    _domainEq,
    (R80_reads db alt _domainEq h_adopted h_asOf h_completeRanges h_decisionObject h_directQuote h_docRange h_enabledIn h_envelope h_quotedAt h_rangeAtDoc h_reasonStatement h_releaseNo h_scopeOf h_statement)]

-- 检查明确替代记录及新规范适用域。较新时间本身不产生替代关系。
def R63P (db : Base) (snap newer older : Nat) : Prop :=
  (∃ ev ∈ db.ids, (∃ valid ∈ db.ids, (∃ known ∈ db.ids, ((fact db "asOf" [snap, valid, known]) ∧ (visibleAtP db ev valid known) ∧ (fact db "replacement" [ev, newer, older]) ∧ (R55P db newer snap 1) ∧ (¬ (newer = older))))))

def R63B (db : Base) (snap newer older : Nat) : Bool :=
  (someId db (fun ev => (someId db (fun valid => (someId db (fun known => ((scan db "asOf" [snap, valid, known]) && (visibleAtB db ev valid known) && (scan db "replacement" [ev, newer, older]) && (R55B db newer snap 1) && (!(decide (newer = older))))))))))

theorem R63_correct (db : Base) (snap newer older : Nat) :
    R63B db snap newer older = true ↔ R63P db snap newer older := by
  simp only [R63B, R63P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R55_correct, visibleAt_correct]

-- Changing any other base tables preserves this answer.
theorem R63_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_completeRanges : scan db "completeRanges" = scan alt "completeRanges")
    (h_docRange : scan db "docRange" = scan alt "docRange")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_releaseNo : scan db "releaseNo" = scan alt "releaseNo")
    (h_replacement : scan db "replacement" = scan alt "replacement") :
    R63B db = R63B alt := by
  funext snap newer older
  simp only [R63B,
    someId,
    _domainEq,
    (R55_reads db alt _domainEq h_completeRanges h_docRange h_releaseNo),
    (visibleAt_reads db alt _domainEq h_envelope),
    h_asOf,
    h_replacement]

-- 对比两侧的文档主张，检查读取、范围、片段与证据变化。所有审阅对象需登记跟踪查询。
def R64P (db : Base) (change frag claim : Nat) : Prop :=
  (∃ old ∈ db.ids, (∃ new ∈ db.ids, (∃ query ∈ db.ids, (∃ label ∈ db.ids, ((R48P db change old new) ∧ ((R61P db old frag label claim) ∨ (R61P db new frag label claim)) ∧ (fact db "tracks" [query, frag]) ∧ ((R52P db change query) ∨ (diffKeyP db change frag) ∨ (∃ kind ∈ db.ids, (R51P db change claim kind))))))))

def R64B (db : Base) (change frag claim : Nat) : Bool :=
  (someId db (fun old => (someId db (fun new => (someId db (fun query => (someId db (fun label => ((R48B db change old new) && ((R61B db old frag label claim) || (R61B db new frag label claim)) && (scan db "tracks" [query, frag]) && ((R52B db change query) || (diffKeyB db change frag) || (someId db (fun kind => (R51B db change claim kind)))))))))))))

theorem R64_correct (db : Base) (change frag claim : Nat) :
    R64B db change frag claim = true ↔ R64P db change frag claim := by
  simp only [R64B, R64P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R48_correct, R51_correct, R52_correct, R61_correct, diffKey_correct]

-- Changing any other base tables preserves this answer.
theorem R64_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_attributeAt : scan db "attributeAt" = scan alt "attributeAt")
    (h_baseline : scan db "baseline" = scan alt "baseline")
    (h_candidateItem : scan db "candidateItem" = scan alt "candidateItem")
    (h_category : scan db "category" = scan alt "category")
    (h_completeRanges : scan db "completeRanges" = scan alt "completeRanges")
    (h_docRange : scan db "docRange" = scan alt "docRange")
    (h_enabledIn : scan db "enabledIn" = scan alt "enabledIn")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_manifestAt : scan db "manifestAt" = scan alt "manifestAt")
    (h_probe : scan db "probe" = scan alt "probe")
    (h_proposed : scan db "proposed" = scan alt "proposed")
    (h_published : scan db "published" = scan alt "published")
    (h_queryStep : scan db "queryStep" = scan alt "queryStep")
    (h_rangeAtDoc : scan db "rangeAtDoc" = scan alt "rangeAtDoc")
    (h_rangeKey : scan db "rangeKey" = scan alt "rangeKey")
    (h_rejected : scan db "rejected" = scan alt "rejected")
    (h_releaseNo : scan db "releaseNo" = scan alt "releaseNo")
    (h_scopeOf : scan db "scopeOf" = scan alt "scopeOf")
    (h_statement : scan db "statement" = scan alt "statement")
    (h_tagAt : scan db "tagAt" = scan alt "tagAt")
    (h_taskInput : scan db "taskInput" = scan alt "taskInput")
    (h_tracks : scan db "tracks" = scan alt "tracks") :
    R64B db = R64B alt := by
  funext change frag claim
  simp only [R64B,
    someId,
    _domainEq,
    (R48_reads db alt _domainEq h_baseline h_manifestAt h_proposed),
    (R51_reads db alt _domainEq h_asOf h_baseline h_enabledIn h_envelope h_manifestAt h_proposed h_scopeOf h_statement),
    (R52_reads db alt _domainEq h_asOf h_attributeAt h_baseline h_enabledIn h_envelope h_manifestAt h_probe h_proposed h_queryStep h_rangeKey h_scopeOf h_statement),
    (R61_reads db alt _domainEq h_candidateItem h_category h_completeRanges h_docRange h_published h_rangeAtDoc h_rejected h_releaseNo h_tagAt h_taskInput),
    (diffKey_reads db alt _domainEq h_attributeAt h_baseline h_manifestAt h_proposed),
    h_tracks]

end TriAI.E2E
