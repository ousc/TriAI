import TriAI.E2EC
import TriAI.Horn

namespace TriAI.E2E

set_option maxHeartbeats 3000000


-- 半开双时间窗口。
def visibleAtP (db : Base) (ev valid known : Nat) : Prop :=
  (∃ lo ∈ db.ids, (∃ hi ∈ db.ids, (∃ arrived ∈ db.ids, (∃ withdrawn ∈ db.ids, ((fact db "envelope" [ev, lo, hi, arrived, withdrawn]) ∧ (lo ≤ valid) ∧ (valid < hi) ∧ (arrived ≤ known) ∧ (known < withdrawn))))))

def visibleAtB (db : Base) (ev valid known : Nat) : Bool :=
  (someId db (fun lo => (someId db (fun hi => (someId db (fun arrived => (someId db (fun withdrawn => ((scan db "envelope" [ev, lo, hi, arrived, withdrawn]) && (decide (lo ≤ valid)) && (decide (valid < hi)) && (decide (arrived ≤ known)) && (decide (known < withdrawn)))))))))))

theorem visibleAt_correct (db : Base) (ev valid known : Nat) :
    visibleAtB db ev valid known = true ↔ visibleAtP db ev valid known := by
  simp only [visibleAtB, visibleAtP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq]

-- Changing any other base tables preserves this answer.
theorem visibleAt_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_envelope : scan db "envelope" = scan alt "envelope") :
    visibleAtB db = visibleAtB alt := by
  funext ev valid known
  simp only [visibleAtB,
    someId,
    _domainEq,
    h_envelope]

-- 从原始陈述取正反极性，限定在当时可见的来源。
def R42P (db : Base) (snap ev claim sign : Nat) : Prop :=
  (∃ valid ∈ db.ids, (∃ known ∈ db.ids, ((fact db "asOf" [snap, valid, known]) ∧ (visibleAtP db ev valid known) ∧ (fact db "statement" [ev, claim, sign]) ∧ ((sign = 0) ∨ (sign = 1)))))

def R42B (db : Base) (snap ev claim sign : Nat) : Bool :=
  (someId db (fun valid => (someId db (fun known => ((scan db "asOf" [snap, valid, known]) && (visibleAtB db ev valid known) && (scan db "statement" [ev, claim, sign]) && ((decide (sign = 0)) || (decide (sign = 1))))))))

theorem R42_correct (db : Base) (snap ev claim sign : Nat) :
    R42B db snap ev claim sign = true ↔ R42P db snap ev claim sign := by
  simp only [R42B, R42P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, visibleAt_correct]

-- Changing any other base tables preserves this answer.
theorem R42_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_statement : scan db "statement" = scan alt "statement") :
    R42B db = R42B alt := by
  funext snap ev claim sign
  simp only [R42B,
    someId,
    _domainEq,
    (visibleAt_reads db alt _domainEq h_envelope),
    h_asOf,
    h_statement]

-- 要求存在适用证据。适用域与证据绑定，不从另一条记录借用条件。
def R43P (db : Base) (snap claim : Nat) : Prop :=
  (∃ ev ∈ db.ids, (∃ sign ∈ db.ids, (∃ ctx ∈ db.ids, ((R42P db snap ev claim sign) ∧ (fact db "scopeOf" [ev, ctx]) ∧ (fact db "enabledIn" [snap, ctx])))))

def R43B (db : Base) (snap claim : Nat) : Bool :=
  (someId db (fun ev => (someId db (fun sign => (someId db (fun ctx => ((R42B db snap ev claim sign) && (scan db "scopeOf" [ev, ctx]) && (scan db "enabledIn" [snap, ctx]))))))))

theorem R43_correct (db : Base) (snap claim : Nat) :
    R43B db snap claim = true ↔ R43P db snap claim := by
  simp only [R43B, R43P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R42_correct]

-- Changing any other base tables preserves this answer.
theorem R43_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_enabledIn : scan db "enabledIn" = scan alt "enabledIn")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_scopeOf : scan db "scopeOf" = scan alt "scopeOf")
    (h_statement : scan db "statement" = scan alt "statement") :
    R43B db = R43B alt := by
  funext snap claim
  simp only [R43B,
    someId,
    _domainEq,
    (R42_reads db alt _domainEq h_asOf h_envelope h_statement),
    h_enabledIn,
    h_scopeOf]

-- 从执行日志提取单项、范围和规则读取，包含空探测。完备性取决于记录所有实际读取。
def R44P (db : Base) (query dep : Nat) : Prop :=
  (∃ step ∈ db.ids, (∃ kind ∈ db.ids, ((fact db "queryStep" [query, step]) ∧ (fact db "probe" [step, kind, dep]) ∧ ((kind = 0) ∨ (kind = 1) ∨ (kind = 2)))))

def R44B (db : Base) (query dep : Nat) : Bool :=
  (someId db (fun step => (someId db (fun kind => ((scan db "queryStep" [query, step]) && (scan db "probe" [step, kind, dep]) && ((decide (kind = 0)) || (decide (kind = 1)) || (decide (kind = 2))))))))

theorem R44_correct (db : Base) (query dep : Nat) :
    R44B db query dep = true ↔ R44P db query dep := by
  simp only [R44B, R44P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq]

-- Changing any other base tables preserves this answer.
theorem R44_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_probe : scan db "probe" = scan alt "probe")
    (h_queryStep : scan db "queryStep" = scan alt "queryStep") :
    R44B db = R44B alt := by
  funext query dep
  simp only [R44B,
    someId,
    _domainEq,
    h_probe,
    h_queryStep]

-- 极性与上下文必须来自同一证据。
def supportsP (db : Base) (snap claim sign : Nat) : Prop :=
  (∃ ev ∈ db.ids, (∃ ctx ∈ db.ids, ((R42P db snap ev claim sign) ∧ (fact db "scopeOf" [ev, ctx]) ∧ (fact db "enabledIn" [snap, ctx]))))

def supportsB (db : Base) (snap claim sign : Nat) : Bool :=
  (someId db (fun ev => (someId db (fun ctx => ((R42B db snap ev claim sign) && (scan db "scopeOf" [ev, ctx]) && (scan db "enabledIn" [snap, ctx]))))))

theorem supports_correct (db : Base) (snap claim sign : Nat) :
    supportsB db snap claim sign = true ↔ supportsP db snap claim sign := by
  simp only [supportsB, supportsP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R42_correct]

-- Changing any other base tables preserves this answer.
theorem supports_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_enabledIn : scan db "enabledIn" = scan alt "enabledIn")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_scopeOf : scan db "scopeOf" = scan alt "scopeOf")
    (h_statement : scan db "statement" = scan alt "statement") :
    supportsB db = supportsB alt := by
  funext snap claim sign
  simp only [supportsB,
    someId,
    _domainEq,
    (R42_reads db alt _domainEq h_asOf h_envelope h_statement),
    h_enabledIn,
    h_scopeOf]

def seeds (db : Base) (s : Nat) :=
  db.ids.filter fun a => supportsB db s a 1

theorem seedIff (db : Base) (s a : Nat) :
    a ∈ seeds db s ↔ a ∈ db.ids ∧ supportsP db s a 1 := by
  simp only [seeds,List.mem_filter,supports_correct]

def ground (db : Base) (s : Nat) : List Horn.Rule :=
  db.ids.flatMap fun r =>
    (db.ids.filter fun h => scan db "ruleHead" [s,r,h]).map fun h =>
      ⟨db.ids.filter (fun a => scan db "premise" [s,r,a]), h⟩

theorem ruleIff (db : Base) (s : Nat) (rule : Horn.Rule) :
    rule ∈ ground db s ↔ ∃ r ∈ db.ids, rule.head ∈ db.ids ∧
      fact db "ruleHead" [s,r,rule.head] ∧
      rule.body = db.ids.filter (fun a => scan db "premise" [s,r,a]) := by
  cases rule with
  | mk body head =>
    simp only [ground,List.mem_flatMap,List.mem_map,List.mem_filter,scan_ok]
    constructor
    · rintro ⟨r,hr,h,⟨hi,hf⟩,eq⟩
      cases eq
      exact ⟨r,hr,hi,hf,rfl⟩
    · rintro ⟨r,hr,hi,hf,eq⟩
      subst body
      exact ⟨r,hr,head,⟨hi,hf⟩,rfl⟩

def provedB (db : Base) (s a : Nat) :=
  (Horn.saturate (seeds db s) (ground db s)).contains a
def provedP (db : Base) (s a : Nat) := Horn.Derives (seeds db s) (ground db s) a

theorem proved_correct (db : Base) (s a : Nat) :
    provedB db s a = true ↔ provedP db s a := by
  simp only [provedB, provedP, List.contains_iff_mem, Horn.saturationIff]

-- Changing any other base tables preserves this answer.
theorem proved_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_enabledIn : scan db "enabledIn" = scan alt "enabledIn")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_premise : scan db "premise" = scan alt "premise")
    (h_ruleHead : scan db "ruleHead" = scan alt "ruleHead")
    (h_scopeOf : scan db "scopeOf" = scan alt "scopeOf")
    (h_statement : scan db "statement" = scan alt "statement") :
    provedB db = provedB alt := by
  funext snap claim
  simp only [provedB,
    someId,
    _domainEq,
    seeds,
    ground,
    (supports_reads db alt _domainEq h_asOf h_enabledIn h_envelope h_scopeOf h_statement),
    h_premise,
    h_ruleHead]

-- 规则头及全部前提同时成立。只允许有限正向地面规则，空体为事实。
def R45P (db : Base) (snap rule claim : Nat) : Prop :=
  ((fact db "ruleHead" [snap, rule, claim]) ∧ (¬ (∃ atom ∈ db.ids, ((fact db "premise" [snap, rule, atom]) ∧ (¬ (provedP db snap atom))))))

def R45B (db : Base) (snap rule claim : Nat) : Bool :=
  ((scan db "ruleHead" [snap, rule, claim]) && (!(someId db (fun atom => ((scan db "premise" [snap, rule, atom]) && (!(provedB db snap atom)))))))

theorem R45_correct (db : Base) (snap rule claim : Nat) :
    R45B db snap rule claim = true ↔ R45P db snap rule claim := by
  simp only [R45B, R45P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, proved_correct]

-- Changing any other base tables preserves this answer.
theorem R45_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_enabledIn : scan db "enabledIn" = scan alt "enabledIn")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_premise : scan db "premise" = scan alt "premise")
    (h_ruleHead : scan db "ruleHead" = scan alt "ruleHead")
    (h_scopeOf : scan db "scopeOf" = scan alt "scopeOf")
    (h_statement : scan db "statement" = scan alt "statement") :
    R45B db = R45B alt := by
  funext snap rule claim
  simp only [R45B,
    someId,
    _domainEq,
    (proved_reads db alt _domainEq h_asOf h_enabledIn h_envelope h_premise h_ruleHead h_scopeOf h_statement),
    h_premise,
    h_ruleHead]

-- 正向取 1、反向取 2，两位分离，0 为空缺，3 为冲突。这里只统计直接证据。
def R46P (db : Base) (snap claim state : Nat) : Prop :=
  (((((state = 0) ∨ (state = 2)) ∧ (¬ (supportsP db snap claim 1))) ∨ (((state = 1) ∨ (state = 3)) ∧ (supportsP db snap claim 1))) ∧ ((((state = 0) ∨ (state = 1)) ∧ (¬ (supportsP db snap claim 0))) ∨ (((state = 2) ∨ (state = 3)) ∧ (supportsP db snap claim 0))))

def R46B (db : Base) (snap claim state : Nat) : Bool :=
  (((((decide (state = 0)) || (decide (state = 2))) && (!(supportsB db snap claim 1))) || (((decide (state = 1)) || (decide (state = 3))) && (supportsB db snap claim 1))) && ((((decide (state = 0)) || (decide (state = 1))) && (!(supportsB db snap claim 0))) || (((decide (state = 2)) || (decide (state = 3))) && (supportsB db snap claim 0))))

theorem R46_correct (db : Base) (snap claim state : Nat) :
    R46B db snap claim state = true ↔ R46P db snap claim state := by
  simp only [R46B, R46P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, supports_correct]

-- Changing any other base tables preserves this answer.
theorem R46_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_enabledIn : scan db "enabledIn" = scan alt "enabledIn")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_scopeOf : scan db "scopeOf" = scan alt "scopeOf")
    (h_statement : scan db "statement" = scan alt "statement") :
    R46B db = R46B alt := by
  funext snap claim state
  simp only [R46B,
    someId,
    _domainEq,
    (supports_reads db alt _domainEq h_asOf h_enabledIn h_envelope h_scopeOf h_statement)]

def certificateB (db : Base) (s a : Nat) := provedB db s a
def certificateP (db : Base) (s a : Nat) :=
  ∃ trace, Horn.check (ground db s) (seeds db s) trace = true ∧
    a ∈ Horn.replay (seeds db s) trace
theorem certificate_correct (db : Base) (s a : Nat) :
    certificateB db s a = true ↔ certificateP db s a :=
  (proved_correct db s a).trans (Horn.certificateIff _ _ _).symm

-- Changing any other base tables preserves this answer.
theorem certificate_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_enabledIn : scan db "enabledIn" = scan alt "enabledIn")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_premise : scan db "premise" = scan alt "premise")
    (h_ruleHead : scan db "ruleHead" = scan alt "ruleHead")
    (h_scopeOf : scan db "scopeOf" = scan alt "scopeOf")
    (h_statement : scan db "statement" = scan alt "statement") :
    certificateB db = certificateB alt := by
  funext snap claim
  simp only [certificateB,
    someId,
    _domainEq,
    (proved_reads db alt _domainEq h_asOf h_enabledIn h_envelope h_premise h_ruleHead h_scopeOf h_statement)]

-- 判断有无可复核的正向推导，并可用 Horn.explain 输出检查通过的规则轨迹。未承诺最短解释。
def R47P (db : Base) (snap claim : Nat) : Prop :=
  (certificateP db snap claim)

def R47B (db : Base) (snap claim : Nat) : Bool :=
  (certificateB db snap claim)

theorem R47_correct (db : Base) (snap claim : Nat) :
    R47B db snap claim = true ↔ R47P db snap claim := by
  simp only [R47B, R47P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, certificate_correct]

-- Changing any other base tables preserves this answer.
theorem R47_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_enabledIn : scan db "enabledIn" = scan alt "enabledIn")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_premise : scan db "premise" = scan alt "premise")
    (h_ruleHead : scan db "ruleHead" = scan alt "ruleHead")
    (h_scopeOf : scan db "scopeOf" = scan alt "scopeOf")
    (h_statement : scan db "statement" = scan alt "statement") :
    R47B db = R47B alt := by
  funext snap claim
  simp only [R47B,
    someId,
    _domainEq,
    (certificate_reads db alt _domainEq h_asOf h_enabledIn h_envelope h_premise h_ruleHead h_scopeOf h_statement)]

-- 用指定基线和目标清单解析比较对，合并时不猜测父版本。
def R48P (db : Base) (change old new : Nat) : Prop :=
  (∃ x ∈ db.ids, (∃ y ∈ db.ids, ((fact db "baseline" [change, old]) ∧ (fact db "proposed" [change, new]) ∧ (fact db "manifestAt" [old, x]) ∧ (fact db "manifestAt" [new, y]))))

def R48B (db : Base) (change old new : Nat) : Bool :=
  (someId db (fun x => (someId db (fun y => ((scan db "baseline" [change, old]) && (scan db "proposed" [change, new]) && (scan db "manifestAt" [old, x]) && (scan db "manifestAt" [new, y]))))))

theorem R48_correct (db : Base) (change old new : Nat) :
    R48B db change old new = true ↔ R48P db change old new := by
  simp only [R48B, R48P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq]

-- Changing any other base tables preserves this answer.
theorem R48_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_baseline : scan db "baseline" = scan alt "baseline")
    (h_manifestAt : scan db "manifestAt" = scan alt "manifestAt")
    (h_proposed : scan db "proposed" = scan alt "proposed") :
    R48B db = R48B alt := by
  funext change old new
  simp only [R48B,
    someId,
    _domainEq,
    h_baseline,
    h_manifestAt,
    h_proposed]

-- 人工映射按版本对、记录及证据方向筛选。
def R49P (db : Base) (change leftId rightId sign : Nat) : Prop :=
  (∃ old ∈ db.ids, (∃ new ∈ db.ids, (∃ ev ∈ db.ids, (∃ valid ∈ db.ids, (∃ known ∈ db.ids, ((R48P db change old new) ∧ (fact db "asOf" [new, valid, known]) ∧ (visibleAtP db ev valid known) ∧ (fact db "judgement" [ev, old, leftId, new, rightId, sign])))))))

def R49B (db : Base) (change leftId rightId sign : Nat) : Bool :=
  (someId db (fun old => (someId db (fun new => (someId db (fun ev => (someId db (fun valid => (someId db (fun known => ((R48B db change old new) && (scan db "asOf" [new, valid, known]) && (visibleAtB db ev valid known) && (scan db "judgement" [ev, old, leftId, new, rightId, sign]))))))))))))

theorem R49_correct (db : Base) (change leftId rightId sign : Nat) :
    R49B db change leftId rightId sign = true ↔ R49P db change leftId rightId sign := by
  simp only [R49B, R49P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R48_correct, visibleAt_correct]

-- Changing any other base tables preserves this answer.
theorem R49_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_asOf : scan db "asOf" = scan alt "asOf")
    (h_baseline : scan db "baseline" = scan alt "baseline")
    (h_envelope : scan db "envelope" = scan alt "envelope")
    (h_judgement : scan db "judgement" = scan alt "judgement")
    (h_manifestAt : scan db "manifestAt" = scan alt "manifestAt")
    (h_proposed : scan db "proposed" = scan alt "proposed") :
    R49B db = R49B alt := by
  funext change leftId rightId sign
  simp only [R49B,
    someId,
    _domainEq,
    (R48_reads db alt _domainEq h_baseline h_manifestAt h_proposed),
    (visibleAt_reads db alt _domainEq h_envelope),
    h_asOf,
    h_judgement]

end TriAI.E2E
