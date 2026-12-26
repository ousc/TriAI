import TriAI.E2ED

namespace TriAI.E2E

set_option maxHeartbeats 3000000


-- 规范化签名、函数体和上下文分别按内容等价比较。
def samePartP (db : Base) (leftId rightId part : Nat) : Prop :=
  (∃ content ∈ db.ids, ((fact db "feature" [leftId, part, content]) ∧ (fact db "feature" [rightId, part, content])))

def samePartB (db : Base) (leftId rightId part : Nat) : Bool :=
  (someId db (fun content => ((scan db "feature" [leftId, part, content]) && (scan db "feature" [rightId, part, content]))))

theorem samePart_correct (db : Base) (leftId rightId part : Nat) :
    samePartB db leftId rightId part = true ↔ samePartP db leftId rightId part := by
  simp only [samePartB, samePartP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq]

-- Changing any other base tables preserves this answer.
theorem samePart_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_feature : scan db "feature" = scan alt "feature") :
    samePartB db = samePartB alt := by
  funext leftId rightId part
  simp only [samePartB,
    someId,
    _domainEq,
    h_feature]

-- 特征相等计 1，否则 0。布尔常量 0 和 1 均属于活动域。
def partValueP (db : Base) (leftId rightId part value : Nat) : Prop :=
  (((value = 1) ∧ (samePartP db leftId rightId part)) ∨ ((value = 0) ∧ (¬ (samePartP db leftId rightId part))))

def partValueB (db : Base) (leftId rightId part value : Nat) : Bool :=
  (((decide (value = 1)) && (samePartB db leftId rightId part)) || ((decide (value = 0)) && (!(samePartB db leftId rightId part))))

theorem partValue_correct (db : Base) (leftId rightId part value : Nat) :
    partValueB db leftId rightId part value = true ↔ partValueP db leftId rightId part value := by
  simp only [partValueB, partValueP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, samePart_correct]

-- Changing any other base tables preserves this answer.
theorem partValue_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_feature : scan db "feature" = scan alt "feature") :
    partValueB db = partValueB alt := by
  funext leftId rightId part value
  simp only [partValueB,
    someId,
    _domainEq,
    (samePart_reads db alt _domainEq h_feature)]

-- 整数加权的三项相等特征，仅作候选。确认演化身份仍需裁定。
def R50P (db : Base) (change leftId rightId : Nat) : Prop :=
  (∃ old ∈ db.ids, (∃ new ∈ db.ids, (∃ k ∈ db.ids, (∃ w1 ∈ db.ids, (∃ w2 ∈ db.ids, (∃ w3 ∈ db.ids, (∃ threshold ∈ db.ids, (∃ a ∈ db.ids, (∃ b ∈ db.ids, (∃ c ∈ db.ids, ((R48P db change old new) ∧ (fact db "declKind" [old, leftId, k]) ∧ (fact db "declKind" [new, rightId, k]) ∧ (fact db "weights" [change, w1, w2, w3, threshold]) ∧ (partValueP db leftId rightId 0 a) ∧ (partValueP db leftId rightId 1 b) ∧ (partValueP db leftId rightId 2 c) ∧ (threshold ≤ (((w1 * a) + (w2 * b)) + (w3 * c))))))))))))))

def R50B (db : Base) (change leftId rightId : Nat) : Bool :=
  (someId db (fun old => (someId db (fun new => (someId db (fun k => (someId db (fun w1 => (someId db (fun w2 => (someId db (fun w3 => (someId db (fun threshold => (someId db (fun a => (someId db (fun b => (someId db (fun c => ((R48B db change old new) && (scan db "declKind" [old, leftId, k]) && (scan db "declKind" [new, rightId, k]) && (scan db "weights" [change, w1, w2, w3, threshold]) && (partValueB db leftId rightId 0 a) && (partValueB db leftId rightId 1 b) && (partValueB db leftId rightId 2 c) && (decide (threshold ≤ (((w1 * a) + (w2 * b)) + (w3 * c)))))))))))))))))))))))))

theorem R50_correct (db : Base) (change leftId rightId : Nat) :
    R50B db change leftId rightId = true ↔ R50P db change leftId rightId := by
  simp only [R50B, R50P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R48_correct, partValue_correct]

-- Changing any other base tables preserves this answer.
theorem R50_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_baseline : scan db "baseline" = scan alt "baseline")
    (h_declKind : scan db "declKind" = scan alt "declKind")
    (h_feature : scan db "feature" = scan alt "feature")
    (h_manifestAt : scan db "manifestAt" = scan alt "manifestAt")
    (h_proposed : scan db "proposed" = scan alt "proposed")
    (h_weights : scan db "weights" = scan alt "weights") :
    R50B db = R50B alt := by
  funext change leftId rightId
  simp only [R50B,
    someId,
    _domainEq,
    (R48_reads db alt _domainEq h_baseline h_manifestAt h_proposed),
    (partValue_reads db alt _domainEq h_feature),
    h_declKind,
    h_weights]

-- 按稳定断言键比较撤回、新增与证据极性改变，不把删除直接解释为反驳。
def R51P (db : Base) (change claim kind : Nat) : Prop :=
  (∃ old ∈ db.ids, (∃ new ∈ db.ids, ((R48P db change old new) ∧ (((kind = 0) ∧ (R43P db old claim) ∧ (¬ (R43P db new claim))) ∨ ((kind = 1) ∧ (R43P db new claim) ∧ (¬ (R43P db old claim))) ∨ ((kind = 2) ∧ (R43P db old claim) ∧ (R43P db new claim) ∧ (∃ a ∈ db.ids, (∃ b ∈ db.ids, ((R46P db old claim a) ∧ (R46P db new claim b) ∧ (¬ (a = b))))))))))

def R51B (db : Base) (change claim kind : Nat) : Bool :=
  (someId db (fun old => (someId db (fun new => ((R48B db change old new) && (((decide (kind = 0)) && (R43B db old claim) && (!(R43B db new claim))) || ((decide (kind = 1)) && (R43B db new claim) && (!(R43B db old claim))) || ((decide (kind = 2)) && (R43B db old claim) && (R43B db new claim) && (someId db (fun a => (someId db (fun b => ((R46B db old claim a) && (R46B db new claim b) && (!(decide (a = b)))))))))))))))

theorem R51_correct (db : Base) (change claim kind : Nat) :
    R51B db change claim kind = true ↔ R51P db change claim kind := by
  simp only [R51B, R51P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R43_correct, R46_correct, R48_correct]

-- Changing any other base tables preserves this answer.
theorem R51_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_baseline : scan db "baseline" = scan alt "baseline")
    (h_enabledIn : scan db "enabledIn" = scan alt "enabledIn")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_manifestAt : scan db "manifestAt" = scan alt "manifestAt")
    (h_proposed : scan db "proposed" = scan alt "proposed")
    (h_scopeOf : scan db "scopeOf" = scan alt "scopeOf")
    (h_statement : scan db "statement" = scan alt "statement") :
    R51B db = R51B alt := by
  funext change claim kind
  simp only [R51B,
    someId,
    _domainEq,
    (R43_reads db alt _domainEq h_asOf h_enabledIn h_envelope h_scopeOf h_statement),
    (R46_reads db alt _domainEq h_asOf h_enabledIn h_envelope h_scopeOf h_statement),
    (R48_reads db alt _domainEq h_baseline h_manifestAt h_proposed)]

-- 对基础键值及规则版本取对称差。
def diffKeyP (db : Base) (change key : Nat) : Prop :=
  (∃ old ∈ db.ids, (∃ new ∈ db.ids, ((R48P db change old new) ∧ (∃ v ∈ db.ids, (((fact db "attributeAt" [old, key, v]) ∧ (¬ (fact db "attributeAt" [new, key, v]))) ∨ ((fact db "attributeAt" [new, key, v]) ∧ (¬ (fact db "attributeAt" [old, key, v]))))))))

def diffKeyB (db : Base) (change key : Nat) : Bool :=
  (someId db (fun old => (someId db (fun new => ((R48B db change old new) && (someId db (fun v => (((scan db "attributeAt" [old, key, v]) && (!(scan db "attributeAt" [new, key, v]))) || ((scan db "attributeAt" [new, key, v]) && (!(scan db "attributeAt" [old, key, v])))))))))))

theorem diffKey_correct (db : Base) (change key : Nat) :
    diffKeyB db change key = true ↔ diffKeyP db change key := by
  simp only [diffKeyB, diffKeyP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R48_correct]

-- Changing any other base tables preserves this answer.
theorem diffKey_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_attributeAt : scan db "attributeAt" = scan alt "attributeAt")
    (h_baseline : scan db "baseline" = scan alt "baseline")
    (h_manifestAt : scan db "manifestAt" = scan alt "manifestAt")
    (h_proposed : scan db "proposed" = scan alt "proposed") :
    diffKeyB db = diffKeyB alt := by
  funext change key
  simp only [diffKeyB,
    someId,
    _domainEq,
    (R48_reads db alt _domainEq h_baseline h_manifestAt h_proposed),
    h_attributeAt]

-- 读取点或订阅范围遇到变化时复核。新增实体也要匹配空范围，范围覆盖性需由接入方保证。
def R52P (db : Base) (change query : Nat) : Prop :=
  (∃ key ∈ db.ids, ((R44P db query key) ∧ ((diffKeyP db change key) ∨ (∃ mode ∈ db.ids, (R51P db change key mode)) ∨ (∃ fresh ∈ db.ids, ((fact db "rangeKey" [key, fresh]) ∧ (diffKeyP db change fresh))))))

def R52B (db : Base) (change query : Nat) : Bool :=
  (someId db (fun key => ((R44B db query key) && ((diffKeyB db change key) || (someId db (fun mode => (R51B db change key mode))) || (someId db (fun fresh => ((scan db "rangeKey" [key, fresh]) && (diffKeyB db change fresh))))))))

theorem R52_correct (db : Base) (change query : Nat) :
    R52B db change query = true ↔ R52P db change query := by
  simp only [R52B, R52P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R44_correct, R51_correct, diffKey_correct]

-- Changing any other base tables preserves this answer.
theorem R52_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_attributeAt : scan db "attributeAt" = scan alt "attributeAt")
    (h_baseline : scan db "baseline" = scan alt "baseline")
    (h_enabledIn : scan db "enabledIn" = scan alt "enabledIn")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_manifestAt : scan db "manifestAt" = scan alt "manifestAt")
    (h_probe : scan db "probe" = scan alt "probe")
    (h_proposed : scan db "proposed" = scan alt "proposed")
    (h_queryStep : scan db "queryStep" = scan alt "queryStep")
    (h_rangeKey : scan db "rangeKey" = scan alt "rangeKey")
    (h_scopeOf : scan db "scopeOf" = scan alt "scopeOf")
    (h_statement : scan db "statement" = scan alt "statement") :
    R52B db = R52B alt := by
  funext change query
  simp only [R52B,
    someId,
    _domainEq,
    (R44_reads db alt _domainEq h_probe h_queryStep),
    (R51_reads db alt _domainEq h_asOf h_baseline h_enabledIn h_envelope h_manifestAt h_proposed h_scopeOf h_statement),
    (diffKey_reads db alt _domainEq h_attributeAt h_baseline h_manifestAt h_proposed),
    h_rangeKey]

-- 在旧调用点与拆分后的具体目标之间加入带来源的迁移意见。
def moveVoteP (db : Base) (change use dest sign : Nat) : Prop :=
  (∃ old ∈ db.ids, (∃ new ∈ db.ids, (∃ decl ∈ db.ids, (∃ ev ∈ db.ids, (∃ v ∈ db.ids, (∃ k ∈ db.ids, ((R48P db change old new) ∧ (R11P db old decl use) ∧ (R49P db change decl dest 1) ∧ (fact db "asOf" [new, v, k]) ∧ (visibleAtP db ev v k) ∧ (fact db "migrationAdvice" [ev, change, use, dest, sign]))))))))

def moveVoteB (db : Base) (change use dest sign : Nat) : Bool :=
  (someId db (fun old => (someId db (fun new => (someId db (fun decl => (someId db (fun ev => (someId db (fun v => (someId db (fun k => ((R48B db change old new) && (R11B db old decl use) && (R49B db change decl dest 1) && (scan db "asOf" [new, v, k]) && (visibleAtB db ev v k) && (scan db "migrationAdvice" [ev, change, use, dest, sign]))))))))))))))

theorem moveVote_correct (db : Base) (change use dest sign : Nat) :
    moveVoteB db change use dest sign = true ↔ moveVoteP db change use dest sign := by
  simp only [moveVoteB, moveVoteP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R11_correct, R48_correct, R49_correct, visibleAt_correct]

-- Changing any other base tables preserves this answer.
theorem moveVote_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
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
    moveVoteB db = moveVoteB alt := by
  funext change use dest sign
  simp only [moveVoteB,
    someId,
    _domainEq,
    (R11_reads db alt _domainEq h_buildPath h_byteSize h_callArity h_completeScope h_expects h_exported h_fileIn h_formalArity h_lexical h_memberOf h_optionAt h_parameterType h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_spelling h_targetUnit h_validTarget),
    (R48_reads db alt _domainEq h_baseline h_manifestAt h_proposed),
    (R49_reads db alt _domainEq h_asOf h_baseline h_envelope h_judgement h_manifestAt h_proposed),
    (visibleAt_reads db alt _domainEq h_envelope),
    h_asOf,
    h_migrationAdvice]

-- 旧调用点有唯一被支持且未遭否定的目标，并排除声明级冲突。给出建议，不承诺自动修改后行为等价。
def R83P (db : Base) (change use dest : Nat) : Prop :=
  ((moveVoteP db change use dest 1) ∧ (¬ (moveVoteP db change use dest 0)) ∧ (¬ (∃ other ∈ db.ids, ((moveVoteP db change use other 1) ∧ (¬ (other = dest))))) ∧ (¬ (∃ decl ∈ db.ids, (∃ old ∈ db.ids, (∃ new ∈ db.ids, ((R48P db change old new) ∧ (R11P db old decl use) ∧ (R49P db change decl dest 0)))))))

def R83B (db : Base) (change use dest : Nat) : Bool :=
  ((moveVoteB db change use dest 1) && (!(moveVoteB db change use dest 0)) && (!(someId db (fun other => ((moveVoteB db change use other 1) && (!(decide (other = dest))))))) && (!(someId db (fun decl => (someId db (fun old => (someId db (fun new => ((R48B db change old new) && (R11B db old decl use) && (R49B db change decl dest 0))))))))))

theorem R83_correct (db : Base) (change use dest : Nat) :
    R83B db change use dest = true ↔ R83P db change use dest := by
  simp only [R83B, R83P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R11_correct, R48_correct, R49_correct, moveVote_correct]

-- Changing any other base tables preserves this answer.
theorem R83_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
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
    R83B db = R83B alt := by
  funext change use dest
  simp only [R83B,
    someId,
    _domainEq,
    (R11_reads db alt _domainEq h_buildPath h_byteSize h_callArity h_completeScope h_expects h_exported h_fileIn h_formalArity h_lexical h_memberOf h_optionAt h_parameterType h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_spelling h_targetUnit h_validTarget),
    (R48_reads db alt _domainEq h_baseline h_manifestAt h_proposed),
    (R49_reads db alt _domainEq h_asOf h_baseline h_envelope h_judgement h_manifestAt h_proposed),
    (moveVote_reads db alt _domainEq h_asOf h_baseline h_buildPath h_byteSize h_callArity h_completeScope h_envelope h_expects h_exported h_fileIn h_formalArity h_judgement h_lexical h_manifestAt h_memberOf h_migrationAdvice h_optionAt h_parameterType h_proposed h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_spelling h_targetUnit h_validTarget)]

-- 提取逐使用点的正反冲突或多个迁移目标。需要裁定时保留所有选项。
def R84P (db : Base) (change use : Nat) : Prop :=
  (∃ dest ∈ db.ids, ((moveVoteP db change use dest 1) ∧ ((moveVoteP db change use dest 0) ∨ (∃ other ∈ db.ids, ((moveVoteP db change use other 1) ∧ (¬ (other = dest)))))))

def R84B (db : Base) (change use : Nat) : Bool :=
  (someId db (fun dest => ((moveVoteB db change use dest 1) && ((moveVoteB db change use dest 0) || (someId db (fun other => ((moveVoteB db change use other 1) && (!(decide (other = dest))))))))))

theorem R84_correct (db : Base) (change use : Nat) :
    R84B db change use = true ↔ R84P db change use := by
  simp only [R84B, R84P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, moveVote_correct]

-- Changing any other base tables preserves this answer.
theorem R84_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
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
    R84B db = R84B alt := by
  funext change use
  simp only [R84B,
    someId,
    _domainEq,
    (moveVote_reads db alt _domainEq h_asOf h_baseline h_buildPath h_byteSize h_callArity h_completeScope h_envelope h_expects h_exported h_fileIn h_formalArity h_judgement h_lexical h_manifestAt h_memberOf h_migrationAdvice h_optionAt h_parameterType h_proposed h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_spelling h_targetUnit h_validTarget)]

-- 唯一目标可以直接延续；多个目标必须有无冲突的逐调用点意见。
def chooseMoveP (db : Base) (change decl use dest : Nat) : Prop :=
  ((R49P db change decl dest 1) ∧ (¬ (R49P db change decl dest 0)) ∧ (¬ (R84P db change use)) ∧ ((R83P db change use dest) ∨ ((¬ (∃ other ∈ db.ids, ((R49P db change decl other 1) ∧ (¬ (other = dest))))) ∧ (¬ (moveVoteP db change use dest 0)))))

def chooseMoveB (db : Base) (change decl use dest : Nat) : Bool :=
  ((R49B db change decl dest 1) && (!(R49B db change decl dest 0)) && (!(R84B db change use)) && ((R83B db change use dest) || ((!(someId db (fun other => ((R49B db change decl other 1) && (!(decide (other = dest))))))) && (!(moveVoteB db change use dest 0)))))

theorem chooseMove_correct (db : Base) (change decl use dest : Nat) :
    chooseMoveB db change decl use dest = true ↔ chooseMoveP db change decl use dest := by
  simp only [chooseMoveB, chooseMoveP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R49_correct, R83_correct, R84_correct, moveVote_correct]

-- Changing any other base tables preserves this answer.
theorem chooseMove_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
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
    chooseMoveB db = chooseMoveB alt := by
  funext change decl use dest
  simp only [chooseMoveB,
    someId,
    _domainEq,
    (R49_reads db alt _domainEq h_asOf h_baseline h_envelope h_judgement h_manifestAt h_proposed),
    (R83_reads db alt _domainEq h_asOf h_baseline h_buildPath h_byteSize h_callArity h_completeScope h_envelope h_expects h_exported h_fileIn h_formalArity h_judgement h_lexical h_manifestAt h_memberOf h_migrationAdvice h_optionAt h_parameterType h_proposed h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_spelling h_targetUnit h_validTarget),
    (R84_reads db alt _domainEq h_asOf h_baseline h_buildPath h_byteSize h_callArity h_completeScope h_envelope h_expects h_exported h_fileIn h_formalArity h_judgement h_lexical h_manifestAt h_memberOf h_migrationAdvice h_optionAt h_parameterType h_proposed h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_spelling h_targetUnit h_validTarget),
    (moveVote_reads db alt _domainEq h_asOf h_baseline h_buildPath h_byteSize h_callArity h_completeScope h_envelope h_expects h_exported h_fileIn h_formalArity h_judgement h_lexical h_manifestAt h_memberOf h_migrationAdvice h_optionAt h_parameterType h_proposed h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_spelling h_targetUnit h_validTarget)]

-- 从确定调用点与确定迁移目标计算绑定损失。遇到拆分时以使用点裁定选择目标，冲突时禁止确认损失。
def R53P (db : Base) (change oldUse : Nat) : Prop :=
  (∃ old ∈ db.ids, (∃ new ∈ db.ids, (∃ decl ∈ db.ids, (∃ newUse ∈ db.ids, (∃ mapped ∈ db.ids, ((R48P db change old new) ∧ (R11P db old decl oldUse) ∧ (R49P db change oldUse newUse 1) ∧ (chooseMoveP db change decl oldUse mapped) ∧ (fact db "completeScope" [new, newUse]) ∧ (¬ (R11P db new mapped newUse)) ∧ (¬ (∃ other ∈ db.ids, ((R49P db change oldUse other 1) ∧ (¬ (other = newUse))))) ∧ (¬ (R49P db change oldUse newUse 0))))))))

def R53B (db : Base) (change oldUse : Nat) : Bool :=
  (someId db (fun old => (someId db (fun new => (someId db (fun decl => (someId db (fun newUse => (someId db (fun mapped => ((R48B db change old new) && (R11B db old decl oldUse) && (R49B db change oldUse newUse 1) && (chooseMoveB db change decl oldUse mapped) && (scan db "completeScope" [new, newUse]) && (!(R11B db new mapped newUse)) && (!(someId db (fun other => ((R49B db change oldUse other 1) && (!(decide (other = newUse))))))) && (!(R49B db change oldUse newUse 0)))))))))))))

theorem R53_correct (db : Base) (change oldUse : Nat) :
    R53B db change oldUse = true ↔ R53P db change oldUse := by
  simp only [R53B, R53P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R11_correct, R48_correct, R49_correct, chooseMove_correct]

-- Changing any other base tables preserves this answer.
theorem R53_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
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
    R53B db = R53B alt := by
  funext change oldUse
  simp only [R53B,
    someId,
    _domainEq,
    (R11_reads db alt _domainEq h_buildPath h_byteSize h_callArity h_completeScope h_expects h_exported h_fileIn h_formalArity h_lexical h_memberOf h_optionAt h_parameterType h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_spelling h_targetUnit h_validTarget),
    (R48_reads db alt _domainEq h_baseline h_manifestAt h_proposed),
    (R49_reads db alt _domainEq h_asOf h_baseline h_envelope h_judgement h_manifestAt h_proposed),
    (chooseMove_reads db alt _domainEq h_asOf h_baseline h_buildPath h_byteSize h_callArity h_completeScope h_envelope h_expects h_exported h_fileIn h_formalArity h_judgement h_lexical h_manifestAt h_memberOf h_migrationAdvice h_optionAt h_parameterType h_proposed h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_spelling h_targetUnit h_validTarget),
    h_completeScope]

-- 差异解释的证据分量，返回发生增删或适用条件翻转的来源，不声称唯一因果。
def R54P (db : Base) (change claim ev : Nat) : Prop :=
  (∃ old ∈ db.ids, (∃ new ∈ db.ids, (∃ mode ∈ db.ids, (∃ sign ∈ db.ids, ((R48P db change old new) ∧ (R51P db change claim mode) ∧ (((R42P db old ev claim sign) ∧ (¬ (R42P db new ev claim sign))) ∨ ((R42P db new ev claim sign) ∧ (¬ (R42P db old ev claim sign))) ∨ (∃ ctx ∈ db.ids, ((fact db "scopeOf" [ev, ctx]) ∧ ((R42P db old ev claim sign) ∨ (R42P db new ev claim sign)) ∧ (((fact db "enabledIn" [old, ctx]) ∧ (¬ (fact db "enabledIn" [new, ctx]))) ∨ ((fact db "enabledIn" [new, ctx]) ∧ (¬ (fact db "enabledIn" [old, ctx]))))))))))))

def R54B (db : Base) (change claim ev : Nat) : Bool :=
  (someId db (fun old => (someId db (fun new => (someId db (fun mode => (someId db (fun sign => ((R48B db change old new) && (R51B db change claim mode) && (((R42B db old ev claim sign) && (!(R42B db new ev claim sign))) || ((R42B db new ev claim sign) && (!(R42B db old ev claim sign))) || (someId db (fun ctx => ((scan db "scopeOf" [ev, ctx]) && ((R42B db old ev claim sign) || (R42B db new ev claim sign)) && (((scan db "enabledIn" [old, ctx]) && (!(scan db "enabledIn" [new, ctx]))) || ((scan db "enabledIn" [new, ctx]) && (!(scan db "enabledIn" [old, ctx])))))))))))))))))

theorem R54_correct (db : Base) (change claim ev : Nat) :
    R54B db change claim ev = true ↔ R54P db change claim ev := by
  simp only [R54B, R54P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R42_correct, R48_correct, R51_correct]

-- Changing any other base tables preserves this answer.
theorem R54_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_baseline : scan db "baseline" = scan alt "baseline")
    (h_enabledIn : scan db "enabledIn" = scan alt "enabledIn")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_manifestAt : scan db "manifestAt" = scan alt "manifestAt")
    (h_proposed : scan db "proposed" = scan alt "proposed")
    (h_scopeOf : scan db "scopeOf" = scan alt "scopeOf")
    (h_statement : scan db "statement" = scan alt "statement") :
    R54B db = R54B alt := by
  funext change claim ev
  simp only [R54B,
    someId,
    _domainEq,
    (R42_reads db alt _domainEq h_asOf h_envelope h_statement),
    (R48_reads db alt _domainEq h_baseline h_manifestAt h_proposed),
    (R51_reads db alt _domainEq h_asOf h_baseline h_enabledIn h_envelope h_manifestAt h_proposed h_scopeOf h_statement),
    h_enabledIn,
    h_scopeOf]

end TriAI.E2E
