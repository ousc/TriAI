import Std

namespace TriAI.Closure

variable {X : Type}
abbrev PredSet (X : Type) := X → Prop
def Sub (P Q : PredSet X) := ∀ x, P x → Q x
def Mono (F : PredSet X → PredSet X) :=
  ∀ P Q, Sub P Q → Sub (F P) (F Q)
def least (F : PredSet X → PredSet X) (x : X) :=
  ∀ P, Sub (F P) P → P x

theorem minimal (F : PredSet X → PredSet X) (P : PredSet X)
    (h : Sub (F P) P) : Sub (least F) P :=
  fun _ hx => hx P h

theorem closed {F : PredSet X → PredSet X} (m : Mono F) :
    Sub (F (least F)) (least F) := by
  intro x hx P hP
  exact hP x (m _ _ (minimal _ _ hP) x hx)

theorem fixed {F : PredSet X → PredSet X} (m : Mono F) :
    F (least F) = least F := by
  funext x
  exact propext ⟨closed m x, minimal _ _ (m _ _ (closed m)) x⟩

def iter (F : PredSet X → PredSet X) : Nat → PredSet X
  | 0 => fun _ => False
  | n+1 => F (iter F n)

theorem iterSound {F : PredSet X → PredSet X} (m : Mono F) (n : Nat) :
    Sub (iter F n) (least F) := by
  induction n with
  | zero => exact fun _ hx => False.elim hx
  | succ n ih => exact fun x h => closed m x (m _ _ ih x h)

theorem whenStable {F : PredSet X → PredSet X} (m : Mono F) (n : Nat)
    (h : iter F (n+1) = iter F n) : iter F n = least F := by
  have pre : Sub (F (iter F n)) (iter F n) := by
    change Sub (iter F (n+1)) _
    rw [h]
    exact fun _ hx => hx
  funext x
  exact propext ⟨iterSound m n x, minimal F _ pre x⟩

inductive Path (edge : X → X → Prop) (root : X) : X → Prop
  | base : Path edge root root
  | step {a b} : Path edge root a → edge a b → Path edge root b

def expand (edge : X → X → Prop) (root : X) (P : PredSet X) (x : X) :=
  x = root ∨ ∃ y, P y ∧ edge y x

theorem expandMono (e : X → X → Prop) (r : X) : Mono (expand e r) := by
  intro P Q le x h
  rcases h with hr | ⟨y,hy,he⟩
  · exact Or.inl hr
  · exact Or.inr ⟨y,le y hy,he⟩

theorem reach (e : X → X → Prop) (r x : X) :
    least (expand e r) x ↔ Path e r x := by
  constructor
  · intro h
    apply h (Path e r)
    intro y hy
    rcases hy with eq | ⟨z,hz,he⟩
    · subst y
      exact .base
    · exact .step hz he
  · intro h P hp
    induction h with
    | base => exact hp _ (Or.inl rfl)
    | step _ he ih => exact hp _ (Or.inr ⟨_,ih,he⟩)

-- A recursive self-supporting rule without a seed derives nothing.
theorem noSelfSupport (x : X) : ¬ least (fun P => P) x :=
  fun h => h (fun _ => False) (fun _ hx => hx)

end TriAI.Closure
