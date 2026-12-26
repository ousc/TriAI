import Std

/-! Ground positive Horn rules over version-qualified atom identifiers.
One alternative justification per rule, one conjunction per body. The only
inputs are the seed facts and the rules. An empty body gives a fact. -/
namespace TriAI.Horn

structure Rule where
  body : List Nat
  head : Nat
  deriving Repr, DecidableEq

inductive Derives (seeds : List Nat) (rules : List Rule) : Nat → Prop where
  | seed {x} (hs : x ∈ seeds) : Derives seeds rules x
  | fire {r} (hr : r ∈ rules)
      (hp : ∀ p ∈ r.body, Derives seeds rules p) : Derives seeds rules r.head

def ready (facts : List Nat) (r : Rule) : Bool :=
  !(facts.contains r.head) && r.body.all facts.contains

theorem readyIff (facts : List Nat) (r : Rule) :
    ready facts r = true ↔ r.head ∉ facts ∧ ∀ p ∈ r.body, p ∈ facts := by
  simp [ready, List.all_eq_true]

-- This is an execution trace, not a set of simultaneous inferences.
def plan (rs : List Rule) (facts : List Nat) : Nat → List Rule
  | 0 => []
  | n+1 =>
    match rs.find? (ready facts) with
    | none => []
    | some r => r :: plan rs (r.head :: facts) n

def explain (seeds : List Nat) (rules : List Rule) : List Rule :=
  plan rules seeds rules.length

def replay (facts : List Nat) : List Rule → List Nat
  | [] => facts
  | r :: more => replay (r.head :: facts) more

def saturate (seeds : List Nat) (rules : List Rule) : List Nat :=
  replay seeds (explain seeds rules)

-- A certificate cannot use a missing premise, an invented rule or a cycle
-- as its own justification. Check steps against earlier heads only.
def check (rules : List Rule) (facts : List Nat) : List Rule → Bool
  | [] => true
  | r :: more => rules.contains r && ready facts r && check rules (r.head :: facts) more

theorem planChecks (rs : List Rule) (facts : List Nat) (n : Nat) :
    check rs facts (plan rs facts n) = true := by
  induction n generalizing facts with
  | zero => rfl
  | succ n ih =>
    rw [plan]
    cases e : rs.find? (ready facts) with
    | none => rfl
    | some r =>
      have present := List.mem_of_find?_eq_some e
      have enabled := List.find?_some e
      simp [check, present, enabled, ih]

theorem explainChecks (seeds : List Nat) (rules : List Rule) :
    check rules seeds (explain seeds rules) = true :=
  planChecks rules seeds rules.length

theorem checkedSound (seeds facts : List Nat) (rs proof : List Rule)
    (known : ∀ p ∈ facts, Derives seeds rs p)
    (valid : check rs facts proof = true) :
    ∀ p ∈ replay facts proof, Derives seeds rs p := by
  induction proof generalizing facts with
  | nil => exact known
  | cons r more ih =>
    simp only [check, Bool.and_eq_true, List.contains_iff_mem, readyIff] at valid
    apply ih (r.head :: facts) _ valid.2
    intro p hp
    rcases List.mem_cons.mp hp with eq | mem
    · subst p
      exact .fire valid.1.1 (fun a ha => known a (valid.1.2.2 a ha))
    · exact known p mem

theorem replayIncludes (facts : List Nat) (proof : List Rule) :
    ∀ p ∈ facts, p ∈ replay facts proof := by
  induction proof generalizing facts with
  | nil => exact fun _ h => h
  | cons r more ih =>
    intro p hp
    exact ih _ p (List.mem_cons_of_mem _ hp)

def missing (rs : List Rule) (facts : List Nat) : List Rule :=
  rs.filter fun r => !(facts.contains r.head)

theorem missingDrops (rs : List Rule) (facts : List Nat) (r : Rule)
    (present : r ∈ rs) (absent : r.head ∉ facts) :
    (missing rs (r.head :: facts)).length < (missing rs facts).length := by
  have eq : missing rs (r.head :: facts) =
      (missing rs facts).filter (fun t => !decide (t.head = r.head)) := by
    simp [missing, List.filter_filter, Bool.and_comm, Bool.not_or]
  rw [eq]
  apply List.length_filter_lt_length_iff_exists.mpr
  exact ⟨r, by simp [missing, present, absent], by simp⟩

def Closed (rs : List Rule) (facts : List Nat) : Prop :=
  ∀ r ∈ rs, (∀ p ∈ r.body, p ∈ facts) → r.head ∈ facts

theorem planClosed (rs : List Rule) (facts : List Nat) (n : Nat)
    (bound : (missing rs facts).length ≤ n) :
    Closed rs (replay facts (plan rs facts n)) := by
  induction n generalizing facts with
  | zero =>
    intro r hr _
    change r.head ∈ facts
    apply Classical.byContradiction
    intro absent
    have drop := missingDrops rs facts r hr absent
    omega
  | succ n ih =>
    rw [plan]
    cases e : rs.find? (ready facts) with
    | none =>
      intro r hr hp
      apply Classical.byContradiction
      intro absent
      exact List.find?_eq_none.mp e r hr ((readyIff facts r).mpr ⟨absent, hp⟩)
    | some r =>
      have drop := missingDrops rs facts r (List.mem_of_find?_eq_some e)
        (((readyIff facts r).mp (List.find?_some e)).1)
      exact ih (r.head :: facts) (by omega)

theorem saturationClosed (seeds : List Nat) (rules : List Rule) :
    Closed rules (saturate seeds rules) :=
  planClosed rules seeds rules.length (List.length_filter_le _ _)

theorem saturationIff (seeds : List Nat) (rules : List Rule) (x : Nat) :
    x ∈ saturate seeds rules ↔ Derives seeds rules x := by
  constructor
  · exact checkedSound seeds seeds rules (explain seeds rules) (fun _ h => .seed h)
      (explainChecks seeds rules) x
  · intro h
    induction h with
    | seed hs => exact replayIncludes seeds (explain seeds rules) _ hs
    | fire hr _ ih => exact saturationClosed seeds rules _ hr ih

-- Every provable atom admits independently checkable provenance, and vice versa.
-- The trace may contain unrelated steps. No shortest-proof claim is made.
theorem certificateIff (seeds : List Nat) (rules : List Rule) (x : Nat) :
    (∃ proof, check rules seeds proof = true ∧ x ∈ replay seeds proof) ↔
      Derives seeds rules x := by
  constructor
  · rintro ⟨proof,hp,hx⟩
    exact checkedSound seeds seeds rules proof (fun _ h => .seed h) hp x hx
  · intro hx
    exact ⟨explain seeds rules, explainChecks seeds rules,
      (saturationIff seeds rules x).mpr hx⟩

theorem planBound (rs : List Rule) (facts : List Nat) (n : Nat) :
    (plan rs facts n).length ≤ n := by
  induction n generalizing facts with
  | zero => exact Nat.le_refl _
  | succ n ih =>
    rw [plan]
    cases rs.find? (ready facts) with
    | none => exact Nat.zero_le _
    | some r => exact Nat.succ_le_succ (ih (r.head :: facts))

-- Two required premises for 3. The cycle 3 ↔ 4 has no independent force.
example : saturate [1,2] [⟨[3],4⟩, ⟨[4],3⟩, ⟨[1,2],3⟩] = [4,3,1,2] := by decide
example : saturate [1] [⟨[3],4⟩, ⟨[4],3⟩, ⟨[1,2],3⟩] = [1] := by decide
example : check [⟨[3],4⟩, ⟨[4],3⟩] [] [⟨[3],4⟩, ⟨[4],3⟩] = false := by decide

end TriAI.Horn
