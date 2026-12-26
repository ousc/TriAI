import TriAI.E2EG

namespace TriAI.E2E

set_option maxHeartbeats 3000000


-- 阶段 0 发送、1 消费、2 效应。要求相同运行、可靠关联与封闭的联合父集。
def causalEdgeP (db : Base) (runId parent child : Nat) : Prop :=
  ((∃ a ∈ db.ids, (∃ b ∈ db.ids, (∃ i ∈ db.ids, (∃ j ∈ db.ids, (∃ g ∈ db.ids, (∃ r ∈ db.ids, ((fact db "eventRow" [runId, parent, a, i, 0]) ∧ (fact db "eventRow" [runId, child, b, j, 1]) ∧ (fact db "parentInput" [child, g, r, parent]) ∧ (R66P db child g) ∧ (fact db "correlation" [runId, parent, child, r])))))))) ∨ (∃ a ∈ db.ids, (∃ b ∈ db.ids, (∃ i ∈ db.ids, (∃ j ∈ db.ids, (∃ g ∈ db.ids, (∃ r ∈ db.ids, ((fact db "eventRow" [runId, parent, a, i, 1]) ∧ (fact db "eventRow" [runId, child, b, j, 2]) ∧ (fact db "parentInput" [child, g, r, parent]) ∧ (R66P db child g) ∧ (fact db "correlation" [runId, parent, child, r])))))))))

def causalEdgeB (db : Base) (runId parent child : Nat) : Bool :=
  ((someId db (fun a => (someId db (fun b => (someId db (fun i => (someId db (fun j => (someId db (fun g => (someId db (fun r => ((scan db "eventRow" [runId, parent, a, i, 0]) && (scan db "eventRow" [runId, child, b, j, 1]) && (scan db "parentInput" [child, g, r, parent]) && (R66B db child g) && (scan db "correlation" [runId, parent, child, r])))))))))))))) || (someId db (fun a => (someId db (fun b => (someId db (fun i => (someId db (fun j => (someId db (fun g => (someId db (fun r => ((scan db "eventRow" [runId, parent, a, i, 1]) && (scan db "eventRow" [runId, child, b, j, 2]) && (scan db "parentInput" [child, g, r, parent]) && (R66B db child g) && (scan db "correlation" [runId, parent, child, r])))))))))))))))

theorem causalEdge_correct (db : Base) (runId parent child : Nat) :
    causalEdgeB db runId parent child = true ↔ causalEdgeP db runId parent child := by
  simp only [causalEdgeB, causalEdgeP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R66_correct]

-- Changing any other base tables preserves this answer.
theorem causalEdge_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_closedGroup : scan db "closedGroup" = scan alt "closedGroup")
    (h_correlation : scan db "correlation" = scan alt "correlation")
    (h_eventRow : scan db "eventRow" = scan alt "eventRow")
    (h_parentInput : scan db "parentInput" = scan alt "parentInput") :
    causalEdgeB db = causalEdgeB alt := by
  funext runId parent child
  simp only [causalEdgeB,
    someId,
    _domainEq,
    (R66_reads db alt _domainEq h_closedGroup h_eventRow h_parentInput),
    h_correlation,
    h_eventRow,
    h_parentInput]

def causalPathB (db : Base) (runId x y : Nat) := warshall (causalEdgeB db runId) db.ids x y
def causalPathP (db : Base) (runId x y : Nat) := Via (causalEdgeP db runId) db.ids x y
theorem causalPath_correct (db : Base) (runId x y : Nat) :
    causalPathB db runId x y = true ↔ causalPathP db runId x y :=
  warshall_ok _ _ (causalEdge_correct db runId) _ _ _

-- Changing any other base tables preserves this answer.
theorem causalPath_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_closedGroup : scan db "closedGroup" = scan alt "closedGroup")
    (h_correlation : scan db "correlation" = scan alt "correlation")
    (h_eventRow : scan db "eventRow" = scan alt "eventRow")
    (h_parentInput : scan db "parentInput" = scan alt "parentInput") :
    causalPathB db = causalPathB alt := by
  funext runId x y
  simp only [causalPathB,
    someId,
    _domainEq,
    (causalEdge_reads db alt _domainEq h_closedGroup h_correlation h_eventRow h_parentInput)]

-- 观测到的发送、消费、写入证据链。每跳可复核，不声称反事实因果或唯一来源。
def R81P (db : Base) (runId send writeId obj : Nat) : Prop :=
  ((causalPathP db runId send writeId) ∧ (∃ i ∈ db.ids, (∃ j ∈ db.ids, (∃ a ∈ db.ids, (∃ b ∈ db.ids, ((fact db "eventRow" [runId, send, a, i, 0]) ∧ (fact db "eventRow" [runId, writeId, b, j, 2]) ∧ (R40P db writeId obj 1)))))))

def R81B (db : Base) (runId send writeId obj : Nat) : Bool :=
  ((causalPathB db runId send writeId) && (someId db (fun i => (someId db (fun j => (someId db (fun a => (someId db (fun b => ((scan db "eventRow" [runId, send, a, i, 0]) && (scan db "eventRow" [runId, writeId, b, j, 2]) && (R40B db writeId obj 1)))))))))))

theorem R81_correct (db : Base) (runId send writeId obj : Nat) :
    R81B db runId send writeId obj = true ↔ R81P db runId send writeId obj := by
  simp only [R81B, R81P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R40_correct, causalPath_correct]

-- Changing any other base tables preserves this answer.
theorem R81_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_closedGroup : scan db "closedGroup" = scan alt "closedGroup")
    (h_correlation : scan db "correlation" = scan alt "correlation")
    (h_eventRow : scan db "eventRow" = scan alt "eventRow")
    (h_observation : scan db "observation" = scan alt "observation")
    (h_parentInput : scan db "parentInput" = scan alt "parentInput") :
    R81B db = R81B alt := by
  funext runId send writeId obj
  simp only [R81B,
    someId,
    _domainEq,
    (R40_reads db alt _domainEq h_eventRow h_observation h_parentInput),
    (causalPath_reads db alt _domainEq h_closedGroup h_correlation h_eventRow h_parentInput),
    h_eventRow]

-- 发送与写入都存在但链条尚未证实。与 R81 互斥。
def R82P (db : Base) (runId send writeId obj : Nat) : Prop :=
  (∃ a ∈ db.ids, (∃ b ∈ db.ids, (∃ i ∈ db.ids, (∃ j ∈ db.ids, ((fact db "eventRow" [runId, send, a, i, 0]) ∧ (fact db "eventRow" [runId, writeId, b, j, 2]) ∧ (R40P db writeId obj 1) ∧ (¬ (R81P db runId send writeId obj)))))))

def R82B (db : Base) (runId send writeId obj : Nat) : Bool :=
  (someId db (fun a => (someId db (fun b => (someId db (fun i => (someId db (fun j => ((scan db "eventRow" [runId, send, a, i, 0]) && (scan db "eventRow" [runId, writeId, b, j, 2]) && (R40B db writeId obj 1) && (!(R81B db runId send writeId obj)))))))))))

theorem R82_correct (db : Base) (runId send writeId obj : Nat) :
    R82B db runId send writeId obj = true ↔ R82P db runId send writeId obj := by
  simp only [R82B, R82P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R40_correct, R81_correct]

-- Changing any other base tables preserves this answer.
theorem R82_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_closedGroup : scan db "closedGroup" = scan alt "closedGroup")
    (h_correlation : scan db "correlation" = scan alt "correlation")
    (h_eventRow : scan db "eventRow" = scan alt "eventRow")
    (h_observation : scan db "observation" = scan alt "observation")
    (h_parentInput : scan db "parentInput" = scan alt "parentInput") :
    R82B db = R82B alt := by
  funext runId send writeId obj
  simp only [R82B,
    someId,
    _domainEq,
    (R40_reads db alt _domainEq h_eventRow h_observation h_parentInput),
    (R81_reads db alt _domainEq h_closedGroup h_correlation h_eventRow h_observation h_parentInput),
    h_eventRow]

-- 已知接口拆分但没有该使用点的正向迁移意见。不能从同名或相似度猜出该选哪一个。
def R85P (db : Base) (change use : Nat) : Prop :=
  (∃ old ∈ db.ids, (∃ new ∈ db.ids, (∃ decl ∈ db.ids, (∃ d1 ∈ db.ids, (∃ d2 ∈ db.ids, ((R48P db change old new) ∧ (R11P db old decl use) ∧ (R49P db change decl d1 1) ∧ (R49P db change decl d2 1) ∧ (¬ (d1 = d2)) ∧ (¬ (∃ dest ∈ db.ids, (moveVoteP db change use dest 1)))))))))

def R85B (db : Base) (change use : Nat) : Bool :=
  (someId db (fun old => (someId db (fun new => (someId db (fun decl => (someId db (fun d1 => (someId db (fun d2 => ((R48B db change old new) && (R11B db old decl use) && (R49B db change decl d1 1) && (R49B db change decl d2 1) && (!(decide (d1 = d2))) && (!(someId db (fun dest => (moveVoteB db change use dest 1)))))))))))))))

theorem R85_correct (db : Base) (change use : Nat) :
    R85B db change use = true ↔ R85P db change use := by
  simp only [R85B, R85P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R11_correct, R48_correct, R49_correct, moveVote_correct]

-- Changing any other base tables preserves this answer.
theorem R85_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_baseline : scan db "baseline" = scan alt "baseline")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_callArity : scan db "callArity" = scan alt "callArity")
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
    (h_migrationAdvice : scan db "migrationAdvice" = scan alt "migrationAdvice")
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
    R85B db = R85B alt := by
  funext change use
  simp only [R85B,
    someId,
    _domainEq,
    (R11_reads db alt _domainEq h_buildPath h_byteSize h_callArity h_completeScope h_expects h_exported h_fileIn h_formalArity h_lexical h_memberOf h_optionAt h_parameterType h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_spelling h_targetUnit h_validTarget),
    (R48_reads db alt _domainEq h_baseline h_manifestAt h_proposed),
    (R49_reads db alt _domainEq h_asOf h_baseline h_envelope h_judgement h_manifestAt h_proposed),
    (moveVote_reads db alt _domainEq h_asOf h_baseline h_buildPath h_byteSize h_callArity h_completeScope h_envelope h_expects h_exported h_fileIn h_formalArity h_judgement h_lexical h_manifestAt h_memberOf h_migrationAdvice h_optionAt h_parameterType h_proposed h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_spelling h_targetUnit h_validTarget)]

end TriAI.E2E
