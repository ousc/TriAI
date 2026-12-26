import Std

namespace TriAI.Incremental

-- Keys include absence tests (e.g. membership in a lookup range).
-- A finite decision tree may choose later reads using earlier results.
inductive Plan (K A : Type) where
  | done (value : A)
  | ask (key : K) (yes no : Plan K A)

variable {K A : Type}
abbrev Store (K : Type) := K → Bool

def eval (s : Store K) : Plan K A → A × List K
  | .done v => (v, [])
  | .ask k y n =>
    let r := if s k then eval s y else eval s n
    (r.1, k :: r.2)

theorem trace (old new : Store K) (p : Plan K A)
    (same : ∀ k ∈ (eval old p).2, old k = new k) :
    eval old p = eval new p := by
  induction p with
  | done => rfl
  | ask k y n hy hn =>
    have eq : old k = new k := same k (by simp [eval])
    cases hk : old k with
    | false =>
      have hn' := hn (by intro i hi; apply same; simp [eval, hk, hi])
      simp [eval, hk, ← eq, hn']
    | true =>
      have hy' := hy (by intro i hi; apply same; simp [eval, hk, hi])
      simp [eval, hk, ← eq, hy']

def refresh (s : Store K) (p : Plan K A) (dirty : K → Bool) (cache : A × List K) :=
  if cache.2.any dirty then eval s p else cache

theorem refreshCorrect (old new : Store K) (p : Plan K A) (dirty : K → Bool)
    (sound : ∀ k, old k ≠ new k → dirty k = true) :
    refresh new p dirty (eval old p) = eval new p := by
  unfold refresh
  split
  · rfl
  · rename_i miss
    apply trace
    intro k hk
    apply Classical.byContradiction
    intro diff
    exact miss (List.any_eq_true.mpr ⟨k,hk,sound k diff⟩)

def many (p : Plan K A) (states : List (Store K)) (s : Store K)
    (cache : A × List K) : A × List K :=
  match states with
  | [] => cache
  | t :: ts => many p ts t (refresh t p (fun k => s k != t k) cache)

theorem replay (p : Plan K A) (states : List (Store K)) (s : Store K) :
    many p states s (eval s p) = eval (states.foldl (fun _ x => x) s) p := by
  induction states generalizing s with
  | nil => rfl
  | cons t ts ih =>
    simp only [many, List.foldl_cons]
    rw [refreshCorrect s t p _ (by intro k h; simp [h])]
    exact ih t

def delta (old new : Store K) (k : K) : Option Bool :=
  if old k == new k then none else some (new k)

theorem applyDelta (old new : Store K) :
    (fun k => (delta old new k).getD (old k)) = new := by
  funext k
  cases a : old k <;> cases b : new k <;> simp [delta,a,b]

-- Subscribing only to positive results misses a new binding.
theorem emptyLookup :
    let p : Plan Unit Bool := .ask () (.done true) (.done false)
    let before := eval (fun _ => false) p
    let after := eval (fun _ => true) p
    before.1 = false ∧ before.2 = [()] ∧ after.1 = true ∧
      refresh (fun _ => true) p (fun _ => false) before ≠ after := by
  decide

end TriAI.Incremental

namespace TriAI.Incremental
variable {K A : Type}

def depth : Plan K A → Nat
  | .done _ => 0
  | .ask _ y n => 1 + max (depth y) (depth n)

theorem readsBound (p : Plan K A) (s : Store K) :
    (eval s p).2.length ≤ depth p := by
  induction p with
  | done => simp [eval,depth]
  | ask k y n hy hn =>
    cases h : s k <;> simp [eval,depth,h] <;> omega

-- Costs count unit key probes, excluding dirty-set construction and output.
def checks (dirty : K → Bool) : List K → Nat
  | [] => 0
  | k :: ks => if dirty k then 1 else 1 + checks dirty ks

theorem checkBound (d : K → Bool) (ks : List K) : checks d ks ≤ ks.length := by
  induction ks with
  | nil => simp [checks]
  | cons k ks ih => cases h : d k <;> simp [checks,h] <;> omega

theorem refreshBound (p : Plan K A) (old new : Store K) (d : K → Bool) :
    checks d (eval old p).2 +
    (if (eval old p).2.any d then (eval new p).2.length else 0) ≤ 2 * depth p := by
  have ho := readsBound p old
  have hn := readsBound p new
  have hc := checkBound d (eval old p).2
  split <;> omega

end TriAI.Incremental
