import TriAI.E2EB

namespace TriAI.Architecture
open TriAI.E2E

-- One target at a time. Membership is a scoped, many-to-many input.
abbrev Own := Nat → Nat → Bool

def flow (db : Base) (own : Own) (t a b : Nat) : Bool :=
  someId db fun f => own a f && someId db fun g => own b g &&
    someId db fun s => R14B db t f s && someId db fun x =>
      someId db fun y => R26B db t s x g y

theorem flow_correct (db : Base) (own : Own) (t a b : Nat) :
    flow db own t a b = true ↔
    ∃ f ∈ db.ids, own a f = true ∧ ∃ g ∈ db.ids, own b g = true ∧
      ∃ s ∈ db.ids, R14P db t f s ∧ ∃ x ∈ db.ids, ∃ y ∈ db.ids,
        R26P db t s x g y := by
  simp only [flow, someId_ok, Bool.and_eq_true, R14_correct, R26_correct]

theorem flow_reads (d e : Base) (u v : Own) (t a b : Nat)
    (ids : d.ids = e.ids) (ua : u a = v a) (ub : u b = v b)
    (h : R14B d t = R14B e t) (j : R26B d t = R26B e t) :
    flow d u t a b = flow e v t a b := by
  simp only [flow, someId, ids, ua, ub, h, j]

-- Co-location of two endpoints in an intermediate component is insufficient.
def adjacent (owner : Nat → Nat) (r : Nat → Nat → Prop) (a b : Nat) :=
  ∃ x y, owner x = a ∧ owner y = b ∧ r x y

def splitOwner (i : Nat) := if i = 2 then 1 else i
def splitEdge (i j : Nat) := (i = 0 ∧ j = 1) ∨ (i = 2 ∧ j = 3)

theorem no_stitch :
    adjacent splitOwner splitEdge 0 1 ∧ adjacent splitOwner splitEdge 1 3 ∧
    ¬ ∃ x y z, splitEdge x y ∧ splitEdge y z := by
  refine ⟨⟨0,1,rfl,rfl,Or.inl ⟨rfl,rfl⟩⟩, ⟨2,3,rfl,rfl,Or.inr ⟨rfl,rfl⟩⟩, ?_⟩
  rintro ⟨x,y,z,h,k⟩
  unfold splitEdge at h k
  omega

-- All conjuncts must hold in one configuration, including resource identity.
structure Port where
  key : Nat
  enabled : Nat → Bool

def pair (cfg : List Nat) (ok : Nat → Bool) (p q : Port) :=
  p.key == q.key && cfg.any (fun c => p.enabled c && q.enabled c && ok c)

theorem pair_correct (cs : List Nat) (ok : Nat → Bool) (p q : Port) :
    pair cs ok p q = true ↔ p.key = q.key ∧
      ∃ c ∈ cs, (p.enabled c = true ∧ q.enabled c = true) ∧ ok c = true := by
  simp [pair, List.any_eq_true]

theorem split_config :
    let p : Port := ⟨7, fun c => c == 0⟩
    let q : Port := ⟨7, fun c => c == 1⟩
    p.enabled 0 = true ∧ q.enabled 1 = true ∧
    pair [0,1] (fun _ => true) p q = false := by decide

-- Without observations, no classifier of a declaration alone can recover use.
theorem declaration_insufficient :
    ¬ ∃ classify : Bool → Bool, ∀ declared used : Bool,
      (used = true → declared = true) → classify declared = used := by
  rintro ⟨f,h⟩
  have a := h true false (by simp)
  have b := h true true (by simp)
  simp [a] at b

-- One record per complete witness, including the claim's exact scope and kind.
structure ProofRow where
  bucket : Nat
  support : Nat
  deriving DecidableEq

def bucketRows (rows : List ProofRow) (k : Nat) :=
  rows.filter fun w => w.bucket == k

def present (rows : List ProofRow) (k : Nat) := rows.any fun w => w.bucket == k

theorem drilldown (rows : List ProofRow) (k : Nat) :
    present rows k = true ↔ ∃ w, w ∈ bucketRows rows k := by
  simp [present, bucketRows, List.any_eq_true]

theorem withdraw (rows : List ProofRow) (k id : Nat) :
    present (rows.filter fun w => w.support != id) k = true ↔
      ∃ w ∈ rows, w.support ≠ id ∧ w.bucket = k := by
  simp [present, List.any_eq_true, and_assoc]

-- Dirty old AND new buckets, including keys losing their last witness.
def dirty (old new : List ProofRow) (k : Nat) :=
  (old.any fun w => w.bucket == k && !new.contains w) ||
  (new.any fun w => w.bucket == k && !old.contains w)

def refresh (old new : List ProofRow) (k : Nat) :=
  if dirty old new k then bucketRows new k else bucketRows old k

theorem clean_membership (old new : List ProofRow) (k : Nat)
    (h : dirty old new k = false) (w : ProofRow) (hw : w.bucket = k) :
    w ∈ old ↔ w ∈ new := by
  constructor
  · intro m
    apply Classical.byContradiction
    intro n
    have bad : dirty old new k = true :=
      by simp [dirty, List.any_eq_true]; exact Or.inl ⟨w,m,hw,n⟩
    simp [h] at bad
  · intro m
    apply Classical.byContradiction
    intro n
    have bad : dirty old new k = true :=
      by simp [dirty, List.any_eq_true]; exact Or.inr ⟨w,m,hw,n⟩
    simp [h] at bad

theorem refresh_exact (old new : List ProofRow) (k : Nat) (w : ProofRow) :
    w ∈ refresh old new k ↔ w ∈ bucketRows new k := by
  cases h : dirty old new k with
  | true => simp [refresh,h]
  | false =>
    by_cases e : w.bucket = k
    · simp [refresh,h,bucketRows,e,clean_membership old new k h w e]
    · simp [refresh,h,bucketRows,e]

-- Ordered events for one resolved packaging context. None means delete.
structure Action where
  path : Nat
  writer : Option Nat

def replay (start : Option Nat) (path : Nat) (xs : List Action) :=
  xs.foldl (fun acc e => if e.path = path then e.writer else acc) start

theorem last_effect (s : Option Nat) (p : Nat) (xs : List Action)
    (e : Action) (ys : List Action) (hit : e.path = p)
    (later : ∀ y ∈ ys, y.path ≠ p) :
    replay s p (xs ++ e :: ys) = e.writer := by
  simp only [replay, List.foldl_append, List.foldl_cons, hit, if_true]
  induction ys with
  | nil => rfl
  | cons a rest ih =>
    simp only [List.foldl_cons, if_neg (later a (by simp))]
    exact ih (fun y hy => later y (by simp [hy]))

-- A closed inventory is necessary for interpreting missing observations.
def missing (required closed seen : Bool) := required && closed && !seen

theorem missing_correct (r c s : Bool) :
    missing r c s = true ↔ r = true ∧ c = true ∧ s = false := by
  simp [missing, and_assoc]

-- A necessary resource must appear in every feasible plan; avoid vacuity.
def necessary (plans : List (List Nat)) (r : Nat) :=
  !plans.isEmpty && plans.all fun p => p.contains r

theorem necessary_correct (plans : List (List Nat)) (r : Nat) :
    necessary plans r = true ↔ plans ≠ [] ∧ ∀ p ∈ plans, r ∈ p := by
  cases plans <;> simp [necessary]

theorem alternative :
    present [⟨1,10⟩] 1 = true ∧ necessary [[1],[2]] 1 = false := by decide

end TriAI.Architecture
