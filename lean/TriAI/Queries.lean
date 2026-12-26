import Std

namespace TriAI.Queries

-- Each endpoint is a version-qualified ID. Reify a compound event or
-- decision as a node before linking it. All rows are already scope-filtered.
abbrev Id := Nat
abbrev Tag := Fin 64
abbrev Row := Id × Id
abbrev DB := Tag → List Row

inductive Expr where
  | atom (r : Tag)
  | rev (p : Expr)
  | either (p q : Expr)
  | chain (p q : Expr)
  | minus (p q : Expr)

def compose (xs ys : List Row) : List Row :=
  xs.flatMap fun x =>
    ((ys.filter fun y => x.2 == y.1).map fun y => (x.1, y.2))

theorem joinCorrect (xs ys : List Row) (a b : Id) :
    (a,b) ∈ compose xs ys ↔ ∃ m, (a,m) ∈ xs ∧ (m,b) ∈ ys := by
  simp only [compose, List.mem_flatMap, List.mem_map, List.mem_filter,
    beq_iff_eq, Prod.mk.injEq]
  constructor
  · rintro ⟨⟨x,m⟩,hx,⟨n,y⟩,⟨hy,e⟩,ea,eb⟩
    dsimp at e ea eb
    subst x y n
    exact ⟨m,hx,hy⟩
  · rintro ⟨m,hx,hy⟩
    exact ⟨(a,m),hx,(m,b),⟨hy,rfl⟩,rfl,rfl⟩

def run (db : DB) : Expr → List Row
  | .atom r => db r
  | .rev p => (run db p).map Prod.swap
  | .either p q => run db p ++ run db q
  | .chain p q => compose (run db p) (run db q)
  | .minus p q => (run db p).filter fun x => !(run db q).contains x

-- Semantics independent of the list algorithm. Difference concerns known rows,
-- not a closed-world assertion about absent runtime behavior.
def holds (db : DB) : Expr → Id → Id → Prop
  | .atom r, a,b => (a,b) ∈ db r
  | .rev p, a,b => holds db p b a
  | .either p q, a,b => holds db p a b ∨ holds db q a b
  | .chain p q, a,b => ∃ m, holds db p a m ∧ holds db q m b
  | .minus p q, a,b => holds db p a b ∧ ¬ holds db q a b

theorem correct (db : DB) (e : Expr) (a b : Id) :
    (a,b) ∈ run db e ↔ holds db e a b := by
  induction e generalizing a b with
  | atom r => rfl
  | rev p ih =>
    simp only [run, holds, List.mem_map, ← ih]
    constructor
    · rintro ⟨⟨x,y⟩,h,e⟩
      cases e
      exact h
    · exact fun h => ⟨(b,a),h,rfl⟩
  | either p q hp hq => simp only [run, holds, List.mem_append, hp, hq]
  | chain p q hp hq => simp only [run, holds, joinCorrect, hp, hq]
  | minus p q hp hq => simp [run, holds, hp, hq]

-- One observable per family, not every natural-language query.
-- R05 file → target, R10 ref → declaration, R14 owner → site,
-- R18 site → implementation, R33 sender → receiver, R40 event → effect,
-- R39 report → clause, R42 evidence → claim, R43 claim → scope.
def plans : Fin 8 → Expr
  | 0 => .rev (.atom 4)
  | 1 => .rev (.atom 9)
  | 2 => .chain (.atom 13) (.atom 17)
  | 3 => .rev (.atom 32)
  | 4 => .atom 39
  | 5 => .rev (.atom 38)
  | 6 => .chain (.atom 41) (.atom 42)
  | _ => .rev (.atom 52) -- R53 affected consumer → change

-- Explicit comparison on already aligned IDs.
def removed (old new : DB) (r : Tag) :=
  (old r).filter fun x => !(new r).contains x

theorem removedCorrect (old new : DB) (r : Tag) (x : Row) :
    x ∈ removed old new r ↔ x ∈ old r ∧ x ∉ new r := by
  simp [removed]

theorem directCall (db : DB) (f g : Id) :
    (f,g) ∈ run db (plans 2) ↔ ∃ c, (f,c) ∈ db 13 ∧ (c,g) ∈ db 17 :=
  joinCorrect _ _ _ _

theorem offline {World : Type} (snapshot : World → DB)
    {x y : World} (eq : ∀ r z, z ∈ snapshot x r ↔ z ∈ snapshot y r)
    (p : Expr) (a b : Id) :
    (a,b) ∈ run (snapshot x) p ↔ (a,b) ∈ run (snapshot y) p := by
  rw [correct, correct]
  induction p generalizing a b with
  | atom r => exact eq r _
  | rev p ih => exact ih b a
  | either p q hp hq => simp only [holds, hp, hq]
  | chain p q hp hq => simp only [holds, hp, hq]
  | minus p q hp hq => simp only [holds, hp, hq]

theorem allPlans (db : DB) (i : Fin 8) (a b : Id) :
    (a,b) ∈ run db (plans i) ↔ holds db (plans i) a b :=
  correct _ _ _ _

end TriAI.Queries

namespace TriAI.Queries

def reads : Expr → List Tag
  | .atom r => [r]
  | .rev p => reads p
  | .chain p q | .minus p q | .either p q => reads p ++ reads q

theorem sufficientReads (old new : DB) (p : Expr)
    (same : ∀ r ∈ reads p, old r = new r) :
    run old p = run new p := by
  induction p with
  | atom r => exact same r (by simp [reads])
  | rev p ih => simp only [run, ih same]
  | chain p q hp hq | either p q hp hq | minus p q hp hq =>
    have l := hp (fun r hr => same r (by simp [reads, hr]))
    have r := hq (fun r hr => same r (by simp [reads, hr]))
    simp only [run, l, r]

-- Recompute dirty leaves and join results. Entire clean subtrees may be reused.
def inc (old new : DB) (dirty : Tag → Bool) (p : Expr) :=
  if (reads p).any dirty then run new p else run old p

theorem incCorrect (old new : DB) (dirty : Tag → Bool)
    (sound : ∀ r, old r ≠ new r → dirty r = true)
    (p : Expr) : inc old new dirty p = run new p := by
  unfold inc
  split
  · rfl
  · rename_i h
    apply sufficientReads
    intro r hr
    apply Classical.byContradiction
    exact fun ne => h (List.any_eq_true.mpr ⟨r,hr,sound r ne⟩)

theorem incAnswers (old new : DB) (dirty : Tag → Bool)
    (sound : ∀ r, old r ≠ new r → dirty r = true)
    (p : Expr) (a b : Id) :
    (a,b) ∈ inc old new dirty p ↔ holds new p a b := by
  rw [incCorrect old new dirty sound, correct]

-- Contract compatibility on all inputs admitted by the old precondition.
def Compatible (pre0 pre1 : Id → Prop) (post0 post1 : Id → Id → Prop) :=
  ∀ x, pre0 x → pre1 x ∧ ∀ y, post1 x y → post0 x y

theorem compatibilityIff (p q : Id → Prop) (r s : Id → Id → Prop) :
    Compatible p q r s ↔ ¬ ∃ x, p x ∧ (¬q x ∨ ∃ y, s x y ∧ ¬r x y) := by
  classical
  constructor
  · rintro h ⟨x,hx,bad⟩
    rcases bad with hn | ⟨y,hy,no⟩
    · exact hn (h x hx).1
    · exact no ((h x hx).2 y hy)
  · intro h x hx
    constructor
    · exact Classical.byContradiction fun no => h ⟨x,hx,Or.inl no⟩
    · intro y hy
      exact Classical.byContradiction fun no => h ⟨x,hx,Or.inr ⟨y,hy,no⟩⟩

end TriAI.Queries
