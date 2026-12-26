import Std

/-! Exact finite cost minimization. The attribute catalogue fixes canonical
order. Use a duplicate-free catalogue for one representation per subset.
A world can be a complete project history and its answer a whole vector
of query results, including outputs after any fixed finite set of updates.
The objective may charge joint storage, maintenance and indexing non-additively.
No extrapolation from a sample to unseen histories is made. -/
namespace TriAI.Optimizer
variable {I H V A : Type}

def subsets : List I → List (List I)
  | [] => [[]]
  | i :: rest =>
    let ss := subsets rest
    ss ++ ss.map (i :: ·)

theorem enumerates (catalogue selection : List I) :
    selection ∈ subsets catalogue ↔ selection.Sublist catalogue := by
  induction catalogue generalizing selection with
  | nil => simp [subsets, List.sublist_nil]
  | cons i rest ih =>
    simp only [subsets, List.mem_append, List.mem_map, List.sublist_cons_iff, ih]
    constructor
    · rintro (h | ⟨r,hr,eq⟩)
      · exact .inl h
      · exact .inr ⟨r,eq.symm,hr⟩
    · rintro (h | ⟨r,eq,hr⟩)
      · exact .inl h
      · exact .inr ⟨r,hr,eq.symm⟩

theorem enumerateCount (catalogue : List I) :
    (subsets catalogue).length = 2 ^ catalogue.length := by
  induction catalogue with
  | nil => rfl
  | cons i rest ih => simp [subsets,ih,Nat.pow_succ,Nat.mul_two]

def DeterminesOn (worlds : List H) (key : I → H → V) (ans : H → A) (s : List I) :=
  ∀ x ∈ worlds, ∀ y ∈ worlds, (∀ i ∈ s, key i x = key i y) → ans x = ans y

-- Ties keep the first minimum in the enumeration.
def best (cost : I → Nat) : List I → Option I
  | [] => none
  | x :: xs =>
    match best cost xs with
    | none => some x
    | some y => if cost x ≤ cost y then some x else some y

theorem bestCorrect (cost : I → Nat) (xs : List I) :
    match best cost xs with
    | none => xs = []
    | some x => x ∈ xs ∧ ∀ y ∈ xs, cost x ≤ cost y := by
  induction xs with
  | nil => rfl
  | cons x xs ih =>
    rw [best]
    cases e : best cost xs with
    | none =>
      rw [e] at ih
      change xs = [] at ih
      simp [ih]
    | some z =>
      rw [e] at ih
      change z ∈ xs ∧ ∀ y ∈ xs, cost z ≤ cost y at ih
      by_cases h : cost x ≤ cost z
      · simp only [if_pos h]
        refine ⟨List.mem_cons_self, ?_⟩
        intro y hy
        rcases List.mem_cons.mp hy with eq | mem
        · subst y; exact Nat.le_refl _
        · exact Nat.le_trans h (ih.2 y mem)
      · simp only [if_neg h]
        refine ⟨List.mem_cons_of_mem x ih.1, ?_⟩
        intro y hy
        rcases List.mem_cons.mp hy with eq | mem
        · subst y; omega
        · exact ih.2 y mem

variable [DecidableEq V] [DecidableEq A]
variable (catalogue : List I) (worlds : List H) (key : I → H → V)
  (ans : H → A) (cost : List I → Nat)

def passes (ws : List H) (k : I → H → V) (a : H → A) (s : List I) :=
  ws.all fun x => ws.all fun y =>
    if s.all (fun i => decide (k i x = k i y)) then decide (a x = a y) else true

theorem passesIff (s : List I) :
    passes worlds key ans s = true ↔ DeterminesOn worlds key ans s := by
  simp only [passes,DeterminesOn,List.all_eq_true,decide_eq_true_eq]
  refine forall_congr' fun x => forall_congr' fun _ => forall_congr' fun y => forall_congr' fun _ => ?_
  split
  · rename_i h
    simp only [decide_eq_true_eq]; exact ⟨fun e _ => e, fun f => f h⟩
  · rename_i h
    simp only [h, false_implies, iff_self]

def feasible (is : List I) (ws : List H) (k : I → H → V) (a : H → A) :=
  (subsets is).filter (passes ws k a)

theorem feasibleIff (s : List I) :
    s ∈ feasible catalogue worlds key ans ↔
      s.Sublist catalogue ∧ DeterminesOn worlds key ans s := by
  simp only [feasible,List.mem_filter,enumerates,passesIff]

def optimize (is : List I) (ws : List H) (k : I → H → V) (a : H → A)
    (price : List I → Nat) := best price (feasible is ws k a)

theorem globalMinimum {s : List I} (h : optimize catalogue worlds key ans cost = some s) :
    s.Sublist catalogue ∧ DeterminesOn worlds key ans s ∧
    ∀ t, t.Sublist catalogue → DeterminesOn worlds key ans t → cost s ≤ cost t := by
  have b := bestCorrect cost (feasible catalogue worlds key ans)
  unfold optimize at h
  rw [h] at b
  have hs := (feasibleIff catalogue worlds key ans s).mp b.1
  exact ⟨hs.1,hs.2,fun t sub det =>
    b.2 t ((feasibleIff catalogue worlds key ans t).mpr ⟨sub,det⟩)⟩

theorem noSolutionIff :
    optimize catalogue worlds key ans cost = none ↔
      ¬ ∃ t, t.Sublist catalogue ∧ DeterminesOn worlds key ans t := by
  constructor
  · intro h
    have b := bestCorrect cost (feasible catalogue worlds key ans)
    unfold optimize at h
    rw [h] at b
    change feasible catalogue worlds key ans = [] at b
    rintro ⟨t,sub,det⟩
    have mem := (feasibleIff catalogue worlds key ans t).mpr ⟨sub,det⟩
    simp [b] at mem
  · intro no
    cases e : optimize catalogue worlds key ans cost with
    | none => rfl
    | some s =>
      obtain ⟨sub,det,_⟩ := globalMinimum catalogue worlds key ans cost e
      exact False.elim (no ⟨s,sub,det⟩)

-- When the universe actually IS exhausted, local sufficiency becomes global.
theorem exhaustive {s : List I} (full : ∀ x, x ∈ worlds)
    (h : optimize catalogue worlds key ans cost = some s) :
    ∀ x y, (∀ i ∈ s, key i x = key i y) → ans x = ans y :=
  fun x y => (globalMinimum catalogue worlds key ans cost h).2.1 x (full x) y (full y)

-- For any candidate, answers factor through the retained values on observed worlds.
-- This logical decoder uses choice and need not be efficient.
theorem decoder {s : List I} (h : optimize catalogue worlds key ans cost = some s) :
    ∃ decode : (List V → Option A), ∀ x ∈ worlds,
      decode (s.map (fun i => key i x)) = some (ans x) := by
  classical
  let Witness := fun (vs : List V) (x : H) =>
    x ∈ worlds ∧ s.map (fun i => key i x) = vs
  refine ⟨fun vs =>
    if e : ∃ x, Witness vs x then some (ans (Classical.choose e)) else none, ?_⟩
  intro x hx
  have e : ∃ y, Witness (s.map (fun i => key i x)) y := ⟨x,hx,rfl⟩
  dsimp only
  rw [dif_pos e]
  have he := Classical.choose_spec e
  apply congrArg some
  apply (globalMinimum catalogue worlds key ans cost h).2.1 _ he.1 x hx
  exact List.map_inj_left.mp he.2

-- A single field encodes both bits (cost 5), or two partial fields together
-- recover exactly the same observation (total cost 3).
def bits : List (Bool × Bool) :=
  [(false,false),(false,true),(true,false),(true,true)]

def readBits (i : Nat) (x : Bool × Bool) : Bool × Bool :=
  if i = 0 then x else if i = 1 then (x.1,false) else (false,x.2)

def priceBits (xs : List Nat) : Nat :=
  (xs.map (fun i => if i = 0 then 5 else if i = 1 then 1 else 2)).sum

example : optimize [0,1,2] bits readBits id priceBits = some [1,2] := by decide
example : optimize [0,1,2] bits readBits id List.length = some [0] := by decide
example : optimize [1] bits readBits id priceBits = none := by decide

end TriAI.Optimizer
