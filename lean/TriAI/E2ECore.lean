import Std

/- Finite offline query kernel. The database contains typed-by-tag tuples, not
   the 64 answers. Codes for entities, values, environments and scopes are
   snapshot-qualified naturals. Quantification uses the explicit active domain.
   Completeness is relative to that domain. -/
namespace TriAI.E2E

structure Base where
  ids : List Nat
  rows : List (String × List Nat)

def scan (b : Base) (key : String) (xs : List Nat) : Bool :=
  b.rows.contains (key,xs)

def fact (b : Base) (key : String) (xs : List Nat) : Prop :=
  (key,xs) ∈ b.rows

theorem scan_ok (b : Base) (k : String) (xs : List Nat) :
    scan b k xs = true ↔ fact b k xs := by simp [scan, fact]

def someId (b : Base) (f : Nat → Bool) := b.ids.any f

theorem someId_ok (b : Base) (f : Nat → Bool) :
    someId b f = true ↔ ∃ i ∈ b.ids, f i = true := List.any_eq_true

theorem neg_ok (x : Bool) : (!x) = true ↔ ¬ x = true := by cases x <;> decide

-- Nonempty paths. Only internal vertices have to belong to vs.
inductive Via (e : Nat → Nat → Prop) (vs : List Nat) : Nat → Nat → Prop where
  | edge {x y} : e x y → Via e vs x y
  | glue {x y z} : y ∈ vs → Via e vs x y → Via e vs y z → Via e vs x z

def warshall (e : Nat → Nat → Bool) : List Nat → Nat → Nat → Bool
  | [], x,y => e x y
  | k :: ks,x,y =>
    warshall e ks x y || (warshall e ks x k && warshall e ks k y)

variable {e : Nat → Nat → Prop} {vs : List Nat} {x y z k : Nat}

theorem weaken (h : Via e vs x y) : Via e (k::vs) x y := by
  induction h with
  | edge he => exact .edge he
  | glue m _ _ l r => exact .glue (List.mem_cons_of_mem _ m) l r

def splitAt (e : Nat → Nat → Prop) (vs : List Nat) (k x y : Nat) :=
  Via e vs x y ∨ (Via e vs x k ∧ Via e vs k y)

theorem splitGlue (m : y ∈ k::vs) (l : splitAt e vs k x y)
    (r : splitAt e vs k y z) : splitAt e vs k x z := by
  rcases List.mem_cons.mp m with eq | mem
  · subst y
    exact .inr ⟨l.elim id And.left, r.elim id And.right⟩
  · rcases l with a | ⟨a,b⟩ <;> rcases r with c | ⟨c,d⟩
    · exact .inl (.glue mem a c)
    · exact .inr ⟨.glue mem a c,d⟩
    · exact .inr ⟨a,.glue mem b c⟩
    · exact .inr ⟨a,d⟩

theorem splitIff : Via e (k::vs) x y ↔ splitAt e vs k x y := by
  constructor
  · intro h
    induction h with
    | edge he => exact .inl (.edge he)
    | glue m _ _ l r => exact splitGlue m l r
  · rintro (a | ⟨l,r⟩)
    · exact weaken a
    · exact .glue (by simp) (weaken l) (weaken r)

theorem warshall_ok (f : Nat → Nat → Bool) (s : Nat → Nat → Prop)
    (h : ∀ x y, f x y = true ↔ s x y) (xs : List Nat) (a b : Nat) :
    warshall f xs a b = true ↔ Via s xs a b := by
  induction xs generalizing a b with
  | nil =>
    rw [warshall,h]
    constructor
    · exact Via.edge
    · intro p
      cases p with
      | edge he => exact he
      | glue m _ _ => cases m
  | cons k ks ih =>
    rw [warshall, Bool.or_eq_true, Bool.and_eq_true, ih, ih, ih, splitIff]
    rfl

end TriAI.E2E
