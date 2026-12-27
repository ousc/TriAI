import TriAI.E2EF

namespace TriAI.E2E

set_option maxHeartbeats 3000000


-- 缺失与否定。固定运行、范围和事件类别，命中为 1，完全覆盖且空为 0，漏采且空为 2。
def R65P (db : Base) (snap runId scope key state : Nat) : Prop :=
  ((∃ inst ∈ db.ids, (∃ attempt ∈ db.ids, (∃ stage ∈ db.ids, (∃ eventId ∈ db.ids, ((fact db "coveredInstance" [scope, inst]) ∧ (fact db "eventRow" [runId, eventId, attempt, inst, stage]) ∧ (fact db "eventKey" [eventId, key]) ∧ (fact db "captured" [snap, eventId]) ∧ (state = 1)))))) ∨ ((¬ (∃ inst ∈ db.ids, (∃ attempt ∈ db.ids, (∃ stage ∈ db.ids, (∃ eventId ∈ db.ids, ((fact db "coveredInstance" [scope, inst]) ∧ (fact db "eventRow" [runId, eventId, attempt, inst, stage]) ∧ (fact db "eventKey" [eventId, key]) ∧ (fact db "captured" [snap, eventId]))))))) ∧ (((state = 0) ∧ (fact db "fullCapture" [snap, runId, scope, key])) ∨ ((state = 2) ∧ (¬ (fact db "fullCapture" [snap, runId, scope, key]))))))

def R65B (db : Base) (snap runId scope key state : Nat) : Bool :=
  ((someId db (fun inst => (someId db (fun attempt => (someId db (fun stage => (someId db (fun eventId => ((scan db "coveredInstance" [scope, inst]) && (scan db "eventRow" [runId, eventId, attempt, inst, stage]) && (scan db "eventKey" [eventId, key]) && (scan db "captured" [snap, eventId]) && (decide (state = 1))))))))))) || ((!(someId db (fun inst => (someId db (fun attempt => (someId db (fun stage => (someId db (fun eventId => ((scan db "coveredInstance" [scope, inst]) && (scan db "eventRow" [runId, eventId, attempt, inst, stage]) && (scan db "eventKey" [eventId, key]) && (scan db "captured" [snap, eventId]))))))))))) && (((decide (state = 0)) && (scan db "fullCapture" [snap, runId, scope, key])) || ((decide (state = 2)) && (!(scan db "fullCapture" [snap, runId, scope, key]))))))

theorem R65_correct (db : Base) (snap runId scope key state : Nat) :
    R65B db snap runId scope key state = true ↔ R65P db snap runId scope key state := by
  simp only [R65B, R65P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq]

-- Changing any other base tables preserves this answer.
theorem R65_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_captured : scan db "captured" = scan alt "captured")
    (h_coveredInstance : scan db "coveredInstance" = scan alt "coveredInstance")
    (h_eventKey : scan db "eventKey" = scan alt "eventKey")
    (h_eventRow : scan db "eventRow" = scan alt "eventRow")
    (h_fullCapture : scan db "fullCapture" = scan alt "fullCapture") :
    R65B db = R65B alt := by
  funext snap runId scope key state
  simp only [R65B,
    someId,
    _domainEq,
    h_captured,
    h_coveredInstance,
    h_eventKey,
    h_eventRow,
    h_fullCapture]

-- 多输入因果组。组非空、已封闭且每个父事件均有同运行关联，才把整组作为联合证据。
def R66P (db : Base) (eventId group : Nat) : Prop :=
  ((∃ parent ∈ db.ids, (∃ role ∈ db.ids, (fact db "parentInput" [eventId, group, role, parent]))) ∧ (fact db "closedGroup" [eventId, group]) ∧ (¬ (∃ p ∈ db.ids, (∃ r ∈ db.ids, ((fact db "parentInput" [eventId, group, r, p]) ∧ (¬ (R34P db eventId 1 p)))))))

def R66B (db : Base) (eventId group : Nat) : Bool :=
  ((someId db (fun parent => (someId db (fun role => (scan db "parentInput" [eventId, group, role, parent]))))) && (scan db "closedGroup" [eventId, group]) && (!(someId db (fun p => (someId db (fun r => ((scan db "parentInput" [eventId, group, r, p]) && (!(R34B db eventId 1 p)))))))))

theorem R66_correct (db : Base) (eventId group : Nat) :
    R66B db eventId group = true ↔ R66P db eventId group := by
  simp only [R66B, R66P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R34_correct]

-- Changing any other base tables preserves this answer.
theorem R66_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_closedGroup : scan db "closedGroup" = scan alt "closedGroup")
    (h_eventRow : scan db "eventRow" = scan alt "eventRow")
    (h_parentInput : scan db "parentInput" = scan alt "parentInput") :
    R66B db = R66B alt := by
  funext eventId group
  simp only [R66B,
    someId,
    _domainEq,
    (R34_reads db alt _domainEq h_eventRow h_parentInput),
    h_closedGroup,
    h_parentInput]

-- 弃选理由。保留被反对的具体选项与依据，不从反对意见推出最终否决。
def R67P (db : Base) (snap decision alternative reason : Nat) : Prop :=
  (∃ ev ∈ db.ids, (∃ v ∈ db.ids, (∃ k ∈ db.ids, ((fact db "asOf" [snap, v, k]) ∧ (visibleAtP db ev v k) ∧ (fact db "considered" [decision, alternative]) ∧ (fact db "arguesAgainst" [ev, reason, decision, alternative]) ∧ (R43P db snap decision)))))

def R67B (db : Base) (snap decision alternative reason : Nat) : Bool :=
  (someId db (fun ev => (someId db (fun v => (someId db (fun k => ((scan db "asOf" [snap, v, k]) && (visibleAtB db ev v k) && (scan db "considered" [decision, alternative]) && (scan db "arguesAgainst" [ev, reason, decision, alternative]) && (R43B db snap decision))))))))

theorem R67_correct (db : Base) (snap decision alternative reason : Nat) :
    R67B db snap decision alternative reason = true ↔ R67P db snap decision alternative reason := by
  simp only [R67B, R67P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R43_correct, visibleAt_correct]

-- Changing any other base tables preserves this answer.
theorem R67_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_arguesAgainst : scan db "arguesAgainst" = scan alt "arguesAgainst")
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_considered : scan db "considered" = scan alt "considered")
    (h_enabledIn : scan db "enabledIn" = scan alt "enabledIn")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_scopeOf : scan db "scopeOf" = scan alt "scopeOf")
    (h_statement : scan db "statement" = scan alt "statement") :
    R67B db = R67B alt := by
  funext snap decision alternative reason
  simp only [R67B,
    someId,
    _domainEq,
    (R43_reads db alt _domainEq h_asOf h_enabledIn h_envelope h_scopeOf h_statement),
    (visibleAt_reads db alt _domainEq h_envelope),
    h_arguesAgainst,
    h_asOf,
    h_considered]

-- 当前清单有可回溯任务来源的明确否决项，包含直接拒绝与有记录的撤回。
def R68P (db : Base) (snap item claim : Nat) : Prop :=
  (∃ frag ∈ db.ids, (∃ task ∈ db.ids, ((fact db "candidateAt" [snap, frag, claim, item]) ∧ (fact db "taskInput" [task, frag]) ∧ (fact db "candidateItem" [task, item, claim]) ∧ (fact db "rejected" [snap, item]) ∧ (¬ (fact db "published" [snap, item])))))

def R68B (db : Base) (snap item claim : Nat) : Bool :=
  (someId db (fun frag => (someId db (fun task => ((scan db "candidateAt" [snap, frag, claim, item]) && (scan db "taskInput" [task, frag]) && (scan db "candidateItem" [task, item, claim]) && (scan db "rejected" [snap, item]) && (!(scan db "published" [snap, item])))))))

theorem R68_correct (db : Base) (snap item claim : Nat) :
    R68B db snap item claim = true ↔ R68P db snap item claim := by
  simp only [R68B, R68P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq]

-- Changing any other base tables preserves this answer.
theorem R68_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_candidateAt : scan db "candidateAt" = scan alt "candidateAt")
    (h_candidateItem : scan db "candidateItem" = scan alt "candidateItem")
    (h_published : scan db "published" = scan alt "published")
    (h_rejected : scan db "rejected" = scan alt "rejected")
    (h_taskInput : scan db "taskInput" = scan alt "taskInput") :
    R68B db = R68B alt := by
  funext snap item claim
  simp only [R68B,
    someId,
    _domainEq,
    h_candidateAt,
    h_candidateItem,
    h_published,
    h_rejected,
    h_taskInput]

-- 文档适用且同片段同主张的清单完整、非空，每个成员均有任务来源并已明确否决。
def R69P (db : Base) (snap frag claim : Nat) : Prop :=
  ((∃ doc ∈ db.ids, ((fact db "rangeAtDoc" [frag, doc]) ∧ (R55P db doc snap 1))) ∧ (fact db "completeCandidates" [snap, frag, claim]) ∧ (∃ item ∈ db.ids, (fact db "candidateAt" [snap, frag, claim, item])) ∧ (¬ (∃ item ∈ db.ids, ((fact db "candidateAt" [snap, frag, claim, item]) ∧ (¬ ((∃ task ∈ db.ids, ((fact db "taskInput" [task, frag]) ∧ (fact db "candidateItem" [task, item, claim]))) ∧ (fact db "rejected" [snap, item]) ∧ (¬ (fact db "published" [snap, item]))))))))

def R69B (db : Base) (snap frag claim : Nat) : Bool :=
  ((someId db (fun doc => ((scan db "rangeAtDoc" [frag, doc]) && (R55B db doc snap 1)))) && (scan db "completeCandidates" [snap, frag, claim]) && (someId db (fun item => (scan db "candidateAt" [snap, frag, claim, item]))) && (!(someId db (fun item => ((scan db "candidateAt" [snap, frag, claim, item]) && (!((someId db (fun task => ((scan db "taskInput" [task, frag]) && (scan db "candidateItem" [task, item, claim])))) && (scan db "rejected" [snap, item]) && (!(scan db "published" [snap, item])))))))))

theorem R69_correct (db : Base) (snap frag claim : Nat) :
    R69B db snap frag claim = true ↔ R69P db snap frag claim := by
  simp only [R69B, R69P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R55_correct]

-- Changing any other base tables preserves this answer.
theorem R69_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_candidateAt : scan db "candidateAt" = scan alt "candidateAt")
    (h_candidateItem : scan db "candidateItem" = scan alt "candidateItem")
    (h_completeCandidates : scan db "completeCandidates" = scan alt "completeCandidates")
    (h_completeRanges : scan db "completeRanges" = scan alt "completeRanges")
    (h_docRange : scan db "docRange" = scan alt "docRange")
    (h_published : scan db "published" = scan alt "published")
    (h_rangeAtDoc : scan db "rangeAtDoc" = scan alt "rangeAtDoc")
    (h_rejected : scan db "rejected" = scan alt "rejected")
    (h_releaseNo : scan db "releaseNo" = scan alt "releaseNo")
    (h_taskInput : scan db "taskInput" = scan alt "taskInput") :
    R69B db = R69B alt := by
  funext snap frag claim
  simp only [R69B,
    someId,
    _domainEq,
    (R55_reads db alt _domainEq h_completeRanges h_docRange h_releaseNo),
    h_candidateAt,
    h_candidateItem,
    h_completeCandidates,
    h_published,
    h_rangeAtDoc,
    h_rejected,
    h_taskInput]

-- 旧使用点已消失。只有出现映射完整时，才区分删除与新版本绑定失败。
def R70P (db : Base) (change ref : Nat) : Prop :=
  (∃ old ∈ db.ids, (∃ new ∈ db.ids, (∃ decl ∈ db.ids, ((R48P db change old new) ∧ (R11P db old decl ref) ∧ (fact db "occurrenceKey" [old, ref]) ∧ (fact db "completeOccurrenceMap" [change]) ∧ (¬ (∃ nextRef ∈ db.ids, ((fact db "occurrenceKey" [new, nextRef]) ∧ (R49P db change ref nextRef 1))))))))

def R70B (db : Base) (change ref : Nat) : Bool :=
  (someId db (fun old => (someId db (fun new => (someId db (fun decl => ((R48B db change old new) && (R11B db old decl ref) && (scan db "occurrenceKey" [old, ref]) && (scan db "completeOccurrenceMap" [change]) && (!(someId db (fun nextRef => ((scan db "occurrenceKey" [new, nextRef]) && (R49B db change ref nextRef 1))))))))))))

theorem R70_correct (db : Base) (change ref : Nat) :
    R70B db change ref = true ↔ R70P db change ref := by
  simp only [R70B, R70P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R11_correct, R48_correct, R49_correct]

-- Changing any other base tables preserves this answer.
theorem R70_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_baseline : scan db "baseline" = scan alt "baseline")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_callArity : scan db "callArity" = scan alt "callArity")
    (h_completeOccurrenceMap : scan db "completeOccurrenceMap" = scan alt "completeOccurrenceMap")
    (h_completeScope : scan db "completeScope" = scan alt "completeScope")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_expects : scan db "expects" = scan alt "expects")
    (h_exported : scan db "exported" = scan alt "exported")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_formalArity : scan db "formalArity" = scan alt "formalArity")
    (h_judgement : scan db "judgement" = scan alt "judgement")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_manifestAt : scan db "manifestAt" = scan alt "manifestAt")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_occurrenceKey : scan db "occurrenceKey" = scan alt "occurrenceKey")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_parameterType : scan db "parameterType" = scan alt "parameterType")
    (h_proposed : scan db "proposed" = scan alt "proposed")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_spelling : scan db "spelling" = scan alt "spelling")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R70B db = R70B alt := by
  funext change ref
  simp only [R70B,
    someId,
    _domainEq,
    (R11_reads db alt _domainEq h_buildPath h_byteSize h_callArity h_completeScope h_expects h_exported h_fileIn h_formalArity h_lexical h_memberOf h_optionAt h_parameterType h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_spelling h_targetUnit h_validTarget),
    (R48_reads db alt _domainEq h_baseline h_manifestAt h_proposed),
    (R49_reads db alt _domainEq h_asOf h_baseline h_envelope h_judgement h_manifestAt h_proposed),
    h_completeOccurrenceMap,
    h_occurrenceKey]

-- 契约潜在破坏。选出受不兼容接口影响的旧调用者，不声称存在实际故障。
def R71P (db : Base) (change oldDecl newDecl use : Nat) : Prop :=
  (∃ old ∈ db.ids, (∃ new ∈ db.ids, ((R48P db change old new) ∧ (R49P db change oldDecl newDecl 1) ∧ (R11P db old oldDecl use) ∧ (fact db "completeDomain" [oldDecl, newDecl]) ∧ (¬ (R41P db oldDecl newDecl)))))

def R71B (db : Base) (change oldDecl newDecl use : Nat) : Bool :=
  (someId db (fun old => (someId db (fun new => ((R48B db change old new) && (R49B db change oldDecl newDecl 1) && (R11B db old oldDecl use) && (scan db "completeDomain" [oldDecl, newDecl]) && (!(R41B db oldDecl newDecl)))))))

theorem R71_correct (db : Base) (change oldDecl newDecl use : Nat) :
    R71B db change oldDecl newDecl use = true ↔ R71P db change oldDecl newDecl use := by
  simp only [R71B, R71P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R11_correct, R41_correct, R48_correct, R49_correct]

-- Changing any other base tables preserves this answer.
theorem R71_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_baseline : scan db "baseline" = scan alt "baseline")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_callArity : scan db "callArity" = scan alt "callArity")
    (h_completeDomain : scan db "completeDomain" = scan alt "completeDomain")
    (h_completeScope : scan db "completeScope" = scan alt "completeScope")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_expects : scan db "expects" = scan alt "expects")
    (h_exported : scan db "exported" = scan alt "exported")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_formalArity : scan db "formalArity" = scan alt "formalArity")
    (h_judgement : scan db "judgement" = scan alt "judgement")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_manifestAt : scan db "manifestAt" = scan alt "manifestAt")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_parameterType : scan db "parameterType" = scan alt "parameterType")
    (h_postCase : scan db "postCase" = scan alt "postCase")
    (h_preCase : scan db "preCase" = scan alt "preCase")
    (h_proposed : scan db "proposed" = scan alt "proposed")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_spelling : scan db "spelling" = scan alt "spelling")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R71B db = R71B alt := by
  funext change oldDecl newDecl use
  simp only [R71B,
    someId,
    _domainEq,
    (R11_reads db alt _domainEq h_buildPath h_byteSize h_callArity h_completeScope h_expects h_exported h_fileIn h_formalArity h_lexical h_memberOf h_optionAt h_parameterType h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_spelling h_targetUnit h_validTarget),
    (R41_reads db alt _domainEq h_completeDomain h_postCase h_preCase),
    (R48_reads db alt _domainEq h_baseline h_manifestAt h_proposed),
    (R49_reads db alt _domainEq h_asOf h_baseline h_envelope h_judgement h_manifestAt h_proposed),
    h_completeDomain]

-- 明确返回契约反例输入。区分输入域收紧和返回保证变弱。
def R72P (db : Base) (old new x : Nat) : Prop :=
  ((fact db "preCase" [old, x]) ∧ ((¬ (fact db "preCase" [new, x])) ∨ (∃ y ∈ db.ids, ((fact db "postCase" [new, x, y]) ∧ (¬ (fact db "postCase" [old, x, y]))))))

def R72B (db : Base) (old new x : Nat) : Bool :=
  ((scan db "preCase" [old, x]) && ((!(scan db "preCase" [new, x])) || (someId db (fun y => ((scan db "postCase" [new, x, y]) && (!(scan db "postCase" [old, x, y])))))))

theorem R72_correct (db : Base) (old new x : Nat) :
    R72B db old new x = true ↔ R72P db old new x := by
  simp only [R72B, R72P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq]

-- Changing any other base tables preserves this answer.
theorem R72_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_postCase : scan db "postCase" = scan alt "postCase")
    (h_preCase : scan db "preCase" = scan alt "preCase") :
    R72B db = R72B alt := by
  funext old new x
  simp only [R72B,
    someId,
    _domainEq,
    h_postCase,
    h_preCase]

-- 概念映射冲突，正反裁定同时可见。不能将矛盾简化为没有映射。
def R73P (db : Base) (snap concept obj : Nat) : Prop :=
  (∃ ev1 ∈ db.ids, (∃ ev2 ∈ db.ids, (∃ v ∈ db.ids, (∃ k ∈ db.ids, ((fact db "asOf" [snap, v, k]) ∧ (visibleAtP db ev1 v k) ∧ (visibleAtP db ev2 v k) ∧ (fact db "mappingRecord" [ev1, concept, obj, 1]) ∧ (fact db "mappingRecord" [ev2, concept, obj, 0]))))))

def R73B (db : Base) (snap concept obj : Nat) : Bool :=
  (someId db (fun ev1 => (someId db (fun ev2 => (someId db (fun v => (someId db (fun k => ((scan db "asOf" [snap, v, k]) && (visibleAtB db ev1 v k) && (visibleAtB db ev2 v k) && (scan db "mappingRecord" [ev1, concept, obj, 1]) && (scan db "mappingRecord" [ev2, concept, obj, 0]))))))))))

theorem R73_correct (db : Base) (snap concept obj : Nat) :
    R73B db snap concept obj = true ↔ R73P db snap concept obj := by
  simp only [R73B, R73P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, visibleAt_correct]

-- Changing any other base tables preserves this answer.
theorem R73_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_mappingRecord : scan db "mappingRecord" = scan alt "mappingRecord") :
    R73B db = R73B alt := by
  funext snap concept obj
  simp only [R73B,
    someId,
    _domainEq,
    (visibleAt_reads db alt _domainEq h_envelope),
    h_asOf,
    h_mappingRecord]

-- 当前假设已被反驳时复议历史决策。保留当时的理由。
def R74P (db : Base) (snap frag decision obj : Nat) : Prop :=
  (∃ reason ∈ db.ids, (∃ choice ∈ db.ids, ((R62P db snap obj decision choice reason frag) ∧ (∃ assumption ∈ db.ids, ((fact db "dependsOn" [decision, assumption]) ∧ (R46P db snap assumption 2))))))

def R74B (db : Base) (snap frag decision obj : Nat) : Bool :=
  (someId db (fun reason => (someId db (fun choice => ((R62B db snap obj decision choice reason frag) && (someId db (fun assumption => ((scan db "dependsOn" [decision, assumption]) && (R46B db snap assumption 2)))))))))

theorem R74_correct (db : Base) (snap frag decision obj : Nat) :
    R74B db snap frag decision obj = true ↔ R74P db snap frag decision obj := by
  simp only [R74B, R74P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R46_correct, R62_correct]

-- Changing any other base tables preserves this answer.
theorem R74_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_adopted : scan db "adopted" = scan alt "adopted")
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_completeRanges : scan db "completeRanges" = scan alt "completeRanges")
    (h_decisionObject : scan db "decisionObject" = scan alt "decisionObject")
    (h_dependsOn : scan db "dependsOn" = scan alt "dependsOn")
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
    R74B db = R74B alt := by
  funext snap frag decision obj
  simp only [R74B,
    someId,
    _domainEq,
    (R46_reads db alt _domainEq h_asOf h_enabledIn h_envelope h_scopeOf h_statement),
    (R62_reads db alt _domainEq h_adopted h_asOf h_completeRanges h_decisionObject h_directQuote h_docRange h_enabledIn h_envelope h_quotedAt h_rangeAtDoc h_reasonStatement h_releaseNo h_scopeOf h_statement),
    h_dependsOn]

-- 在映射与解析完整的范围内寻找迁移后失去对应目标的文档引用。
def R75P (db : Base) (change frag obj : Nat) : Prop :=
  (∃ old ∈ db.ids, (∃ new ∈ db.ids, ((R48P db change old new) ∧ (R56P db old frag obj) ∧ (∃ f2 ∈ db.ids, ((R49P db change frag f2 1) ∧ (fact db "completeDocRefs" [new, f2]) ∧ (¬ (∃ e2 ∈ db.ids, ((R49P db change obj e2 1) ∧ (R56P db new f2 e2)))))) ∧ (fact db "completeOccurrenceMap" [change]))))

def R75B (db : Base) (change frag obj : Nat) : Bool :=
  (someId db (fun old => (someId db (fun new => ((R48B db change old new) && (R56B db old frag obj) && (someId db (fun f2 => ((R49B db change frag f2 1) && (scan db "completeDocRefs" [new, f2]) && (!(someId db (fun e2 => ((R49B db change obj e2 1) && (R56B db new f2 e2)))))))) && (scan db "completeOccurrenceMap" [change]))))))

theorem R75_correct (db : Base) (change frag obj : Nat) :
    R75B db change frag obj = true ↔ R75P db change frag obj := by
  simp only [R75B, R75P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R48_correct, R49_correct, R56_correct]

-- Changing any other base tables preserves this answer.
theorem R75_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_baseline : scan db "baseline" = scan alt "baseline")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_callArity : scan db "callArity" = scan alt "callArity")
    (h_completeDocRefs : scan db "completeDocRefs" = scan alt "completeDocRefs")
    (h_completeOccurrenceMap : scan db "completeOccurrenceMap" = scan alt "completeOccurrenceMap")
    (h_completeRanges : scan db "completeRanges" = scan alt "completeRanges")
    (h_completeScope : scan db "completeScope" = scan alt "completeScope")
    (h_docRange : scan db "docRange" = scan alt "docRange")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_expects : scan db "expects" = scan alt "expects")
    (h_exported : scan db "exported" = scan alt "exported")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_formalArity : scan db "formalArity" = scan alt "formalArity")
    (h_judgement : scan db "judgement" = scan alt "judgement")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_linkToken : scan db "linkToken" = scan alt "linkToken")
    (h_manifestAt : scan db "manifestAt" = scan alt "manifestAt")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_parameterType : scan db "parameterType" = scan alt "parameterType")
    (h_proposed : scan db "proposed" = scan alt "proposed")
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
    R75B db = R75B alt := by
  funext change frag obj
  simp only [R75B,
    someId,
    _domainEq,
    (R48_reads db alt _domainEq h_baseline h_manifestAt h_proposed),
    (R49_reads db alt _domainEq h_asOf h_baseline h_envelope h_judgement h_manifestAt h_proposed),
    (R56_reads db alt _domainEq h_buildPath h_byteSize h_callArity h_completeRanges h_completeScope h_docRange h_expects h_exported h_fileIn h_formalArity h_lexical h_linkToken h_memberOf h_optionAt h_parameterType h_rangeAt h_rangeAtDoc h_releaseNo h_requiresFlag h_scopeFile h_scopeLink h_sectionAnchor h_spelling h_targetUnit h_textRef h_validTarget),
    h_completeDocRefs,
    h_completeOccurrenceMap]

-- 任务状态区分待处理、完成为空、失败、完成有结果。上游互斥性需按清单检查。
def R76P (db : Base) (snap task state : Nat) : Prop :=
  (((state = 0) ∧ (fact db "pending" [snap, task])) ∨ ((state = 1) ∧ (fact db "finished" [snap, task]) ∧ (¬ (∃ item ∈ db.ids, (∃ claim ∈ db.ids, ((fact db "candidateItem" [task, item, claim]) ∧ (fact db "published" [snap, item])))))) ∨ ((state = 2) ∧ (fact db "failedTask" [snap, task])) ∨ ((state = 3) ∧ (fact db "finished" [snap, task]) ∧ (∃ item ∈ db.ids, (∃ claim ∈ db.ids, ((fact db "candidateItem" [task, item, claim]) ∧ (fact db "published" [snap, item]))))))

def R76B (db : Base) (snap task state : Nat) : Bool :=
  (((decide (state = 0)) && (scan db "pending" [snap, task])) || ((decide (state = 1)) && (scan db "finished" [snap, task]) && (!(someId db (fun item => (someId db (fun claim => ((scan db "candidateItem" [task, item, claim]) && (scan db "published" [snap, item])))))))) || ((decide (state = 2)) && (scan db "failedTask" [snap, task])) || ((decide (state = 3)) && (scan db "finished" [snap, task]) && (someId db (fun item => (someId db (fun claim => ((scan db "candidateItem" [task, item, claim]) && (scan db "published" [snap, item]))))))))

theorem R76_correct (db : Base) (snap task state : Nat) :
    R76B db snap task state = true ↔ R76P db snap task state := by
  simp only [R76B, R76P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq]

-- Changing any other base tables preserves this answer.
theorem R76_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_candidateItem : scan db "candidateItem" = scan alt "candidateItem")
    (h_failedTask : scan db "failedTask" = scan alt "failedTask")
    (h_finished : scan db "finished" = scan alt "finished")
    (h_pending : scan db "pending" = scan alt "pending")
    (h_published : scan db "published" = scan alt "published") :
    R76B db = R76B alt := by
  funext snap task state
  simp only [R76B,
    someId,
    _domainEq,
    h_candidateItem,
    h_failedTask,
    h_finished,
    h_pending,
    h_published]

-- 直接检查同一清单是否为同一任务发布了冲突状态。
def R77P (db : Base) (snap task : Nat) : Prop :=
  (∃ x ∈ db.ids, (∃ y ∈ db.ids, ((R76P db snap task x) ∧ (R76P db snap task y) ∧ (¬ (x = y)))))

def R77B (db : Base) (snap task : Nat) : Bool :=
  (someId db (fun x => (someId db (fun y => ((R76B db snap task x) && (R76B db snap task y) && (!(decide (x = y))))))))

theorem R77_correct (db : Base) (snap task : Nat) :
    R77B db snap task = true ↔ R77P db snap task := by
  simp only [R77B, R77P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R76_correct]

-- Changing any other base tables preserves this answer.
theorem R77_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_candidateItem : scan db "candidateItem" = scan alt "candidateItem")
    (h_failedTask : scan db "failedTask" = scan alt "failedTask")
    (h_finished : scan db "finished" = scan alt "finished")
    (h_pending : scan db "pending" = scan alt "pending")
    (h_published : scan db "published" = scan alt "published") :
    R77B db = R77B alt := by
  funext snap task
  simp only [R77B,
    someId,
    _domainEq,
    (R76_reads db alt _domainEq h_candidateItem h_failedTask h_finished h_pending h_published)]

-- 直接支持或可证明支持与明确反证并存，分别保留来源。
def R78P (db : Base) (snap claim : Nat) : Prop :=
  ((R46P db snap claim 3) ∨ ((R46P db snap claim 2) ∧ (R47P db snap claim)))

def R78B (db : Base) (snap claim : Nat) : Bool :=
  ((R46B db snap claim 3) || ((R46B db snap claim 2) && (R47B db snap claim)))

theorem R78_correct (db : Base) (snap claim : Nat) :
    R78B db snap claim = true ↔ R78P db snap claim := by
  simp only [R78B, R78P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R46_correct, R47_correct]

-- Changing any other base tables preserves this answer.
theorem R78_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_enabledIn : scan db "enabledIn" = scan alt "enabledIn")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_premise : scan db "premise" = scan alt "premise")
    (h_ruleHead : scan db "ruleHead" = scan alt "ruleHead")
    (h_scopeOf : scan db "scopeOf" = scan alt "scopeOf")
    (h_statement : scan db "statement" = scan alt "statement") :
    R78B db = R78B alt := by
  funext snap claim
  simp only [R78B,
    someId,
    _domainEq,
    (R46_reads db alt _domainEq h_asOf h_enabledIn h_envelope h_scopeOf h_statement),
    (R47_reads db alt _domainEq h_asOf h_enabledIn h_envelope h_premise h_ruleHead h_scopeOf h_statement)]

end TriAI.E2E
