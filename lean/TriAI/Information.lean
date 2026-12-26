import Std

namespace TriAI.Info

variable {H K A Q U I V : Type}
def Determines (k : H → K) (a : H → A) :=
  ∀ x y, k x = k y → a x = a y

-- Only reachable representations require decoding.
theorem factor (k : H → K) (a : H → A) :
    Determines k a ↔ ∃ f : {v : K // ∃ h, k h = v} → A,
      ∀ h, f ⟨k h, h, rfl⟩ = a h := by
  constructor
  · intro d
    refine ⟨fun v => a (Classical.choose v.property), ?_⟩
    intro h
    exact d _ h (Classical.choose_spec (show ∃ x, k x = k h from ⟨h,rfl⟩))
  · rintro ⟨f,hf⟩ x y e
    rw [← hf x, ← hf y]
    exact congrArg f (Subtype.ext e)

def observations (step : H → U → H) (ans : H → Q → A) (h : H) :=
  fun (us : List U) => ans (us.foldl step h)

theorem current (s : H → U → H) (a : H → Q → A) :
    Determines (observations s a) a :=
  fun _ _ e => congrFun e []

theorem stable (s : H → U → H) (a : H → Q → A) (u : U) {x y : H}
    (e : observations s a x = observations s a y) :
    observations s a (s x u) = observations s a (s y u) := by
  funext us
  exact congrFun e (u :: us)

theorem lowerBound (s : H → U → H) (a : H → Q → A)
    (k : H → K) (next : K → U → K) (read : K → Q → A)
    (update : ∀ x u, k (s x u) = next (k x) u)
    (query : ∀ x, read (k x) = a x) :
    Determines k (observations s a) := by
  intro x y eq
  funext us
  induction us generalizing x y with
  | nil => exact (query x).symm.trans ((congrArg read eq).trans (query y))
  | cons u us ih =>
    apply ih (s x u) (s y u)
    rw [update, update, eq]

theorem hit (p : I → H → V) (keep : I → Prop) (a : H → A) :
    Determines (fun x (i : {i // keep i}) => p i.val x) a ↔
    ∀ x y, a x ≠ a y → ∃ i, keep i ∧ p i x ≠ p i y := by
  classical
  constructor
  · intro d x y ne
    apply Classical.byContradiction
    intro no
    apply ne
    apply d
    funext i
    apply Classical.byContradiction
    intro bad
    exact no ⟨i.val,i.property,bad⟩
  · intro hitAll x y e
    apply Classical.byContradiction
    intro ne
    obtain ⟨i,ki,di⟩ := hitAll x y ne
    exact di (congrFun e ⟨i,ki⟩)

theorem deletion {k : H → K} {a : H → A} {x y : H}
    (same : k x = k y) (diff : a x ≠ a y) : ¬ Determines k a :=
  fun d => diff (d x y same)

theorem recover (k : H → K) (g : K → A) :
    Determines k (fun h => g (k h)) :=
  fun _ _ e => congrArg g e

end TriAI.Info

namespace TriAI.Info
variable {H K Q A U : Type}

-- Direct construction of the observational state, no choice of decoder.
def advance (v : List U → Q → A) (u : U) := fun us => v (u :: us)

theorem obsUpdate (s : H → U → H) (a : H → Q → A) (h : H) (u : U) :
    observations s a (s h u) = advance (observations s a h) u := rfl

theorem obsRead (s : H → U → H) (a : H → Q → A) (h : H) :
    observations s a h [] = a h := rfl

theorem coarserFails {k : H → K} {a : H → A} {x y : H}
    (same : k x = k y) (diff : a x ≠ a y) (f : K → Q) :
    ¬ Determines (fun h => f (k h)) a :=
  deletion (x := x) (y := y) (congrArg f same) diff

end TriAI.Info
