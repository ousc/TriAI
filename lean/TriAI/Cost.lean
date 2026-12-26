import TriAI.Incremental

/-! An executable, instrumented linear scan of subscriptions. A tick denotes
one scheduled cache entry, one dirty-membership probe, or one store read.
Old answers and dependency traces are supplied, not computed by the scheduler.
No charge for constructing the dirty oracle, allocation, output serialization,
or time spent inside one oracle call. No reverse-index assumption. -/
namespace TriAI.Cost
open TriAI.Incremental
variable {K A : Type}

abbrev Entry (K A : Type) := Plan K A × (A × List K)

-- Early exit after the first dirty key.
def probe (d : K → Bool) : List K → Bool × Nat
  | [] => (false,0)
  | k :: ks =>
    if d k then (true,1) else
      let t := probe d ks
      (t.1,1+t.2)

def run (s : Store K) : Plan K A → (A × List K) × Nat
  | .done a => ((a,[]),0)
  | .ask k y n =>
    let t := if s k then run s y else run s n
    ((t.1.1,k :: t.1.2),1+t.2)

def schedule (s : Store K) (d : K → Bool) :
    List (Entry K A) → List (A × List K) × Nat
  | [] => ([],0)
  | (p,c) :: rest =>
    let test := probe d c.2
    let job := if test.1 then run s p else (c,0)
    let tail := schedule s d rest
    (job.1 :: tail.1,1 + test.2 + job.2 + tail.2)

-- Initialization is a precondition, never charged as incremental work.
def prepared (s : Store K) (ps : List (Plan K A)) : List (Entry K A) :=
  ps.map fun p => (p,eval s p)

theorem probeCost (d : K → Bool) (ks : List K) :
    probe d ks = (ks.any d, checks d ks) := by
  induction ks with
  | nil => rfl
  | cons k ks ih => cases h : d k <;> simp [probe, checks, h, ih]

theorem runCost (s : Store K) (p : Plan K A) :
    run s p = (eval s p, (eval s p).2.length) := by
  induction p with
  | done => rfl
  | ask k y n hy hn => cases h : s k <;> simp [run, eval, h, hy, hn, Nat.add_comm]

theorem schedulerCorrect (old new : Store K) (d : K → Bool)
    (sound : ∀ k, old k ≠ new k → d k = true) (ps : List (Plan K A)) :
    (schedule new d (prepared old ps)).1 = ps.map (eval new) := by
  induction ps with
  | nil => rfl
  | cons p ps ih =>
    change (schedule new d ((p,eval old p) :: prepared old ps)).1 = _
    rw [schedule,probeCost]
    simp only [ih,List.map_cons]
    congr 1
    rw [runCost]
    have h := refreshCorrect old new p d sound
    unfold refresh at h
    split <;> simp_all

-- The recomputation term counts reads on the NEW path only for invalidations.
def extra (old new : Store K) (d : K → Bool) (p : Plan K A) : Nat :=
  checks d (eval old p).2 +
    (if (eval old p).2.any d then (eval new p).2.length else 0)

theorem exactCost (old new : Store K) (d : K → Bool) (ps : List (Plan K A)) :
    (schedule new d (prepared old ps)).2 =
      ps.length + (ps.map (extra old new d)).sum := by
  induction ps with
  | nil => rfl
  | cons p ps ih =>
    change (schedule new d ((p,eval old p) :: prepared old ps)).2 = _
    rw [schedule,probeCost]
    cases h : (eval old p).2.any d <;>
      simp [extra, runCost, h, ih] <;> omega

theorem scanBounds (old new : Store K) (d : K → Bool) (ps : List (Plan K A)) :
    ps.length ≤ (schedule new d (prepared old ps)).2 ∧
    (schedule new d (prepared old ps)).2 ≤ ps.length + 2 * (ps.map depth).sum := by
  rw [exactCost]
  have h : (ps.map (extra old new d)).sum ≤ 2 * (ps.map depth).sum := by
    induction ps with
    | nil => simp
    | cons p ps ih =>
      have step : extra old new d p ≤ 2 * depth p := refreshBound p old new d
      simp only [List.map_cons,List.sum_cons]
      omega
  omega

theorem cleanTrace (ks : List K) : checks (fun _ => false) ks = ks.length := by
  induction ks with
  | nil => rfl
  | cons k ks ih => simp [checks, ih, Nat.add_comm]

theorem allHits (old new : Store K) (ps : List (Plan K A)) :
    (schedule new (fun _ => false) (prepared old ps)).2 =
      ps.length + (ps.map fun p => (eval old p).2.length).sum := by
  rw [exactCost]
  have e : extra old new (fun _ => false) = fun (p : Plan K A) => (eval old p).2.length := by
    funext p
    simp [extra,cleanTrace]
  rw [e]

-- Keys n,...,1, false follows the full path. The final key changes.
def chain : Nat → Plan Nat Bool
  | 0 => .done false
  | n+1 => .ask (n+1) (.done true) (chain n)

theorem chainDepth (n : Nat) : depth (chain n) = n := by
  induction n with
  | zero => rfl
  | succ n ih => simp [chain,depth,ih,Nat.add_comm]

theorem lastKey (n : Nat) :
    let d := fun k : Nat => k == 1
    let keys := (eval (fun _ => false) (chain (n+1))).2
    checks d keys = n+1 ∧ keys.any d = true ∧
    (eval d (chain (n+1))).2.length = n+1 := by
  induction n with
  | zero => decide
  | succ n ih =>
    dsimp only at ih ⊢
    have h : (n + 1 + 1 == 1) = false := by simp
    simp only [chain,eval, Bool.false_eq_true, ↓reduceIte, checks, h, List.any_cons,
      Bool.false_or, List.length_cons] at ih ⊢
    exact ⟨by omega, ih.2.1, by omega⟩

theorem tight (count n : Nat) :
    let d := fun k : Nat => k == 1
    let jobs := List.replicate count (chain (n+1))
    (schedule d d (prepared (fun _ => false) jobs)).2 =
      jobs.length + 2 * (jobs.map depth).sum := by
  dsimp only
  rw [exactCost]
  have ⟨a,b,c⟩ := lastKey n
  have e : extra (fun _ => false) (fun k : Nat => k == 1)
      (fun k => k == 1) (chain (n+1)) = 2 * (n+1) := by
    simp only [extra, a, b, c, ↓reduceIte]
    omega
  induction count with
  | zero => simp
  | succ count ih =>
    simp only [List.replicate_succ, List.map_cons, List.sum_cons, List.length_cons,
      chainDepth, e]
    omega

end TriAI.Cost
