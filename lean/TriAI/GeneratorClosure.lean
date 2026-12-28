import Std

/- A generator is a behavior in a fixed semantic domain. Rules specify
   admissible compositions on that domain, independently of the chosen basis.
   A list of premises allows operations of arbitrary finite arity. -/
namespace TriAI.GeneratorClosure

variable {X : Type}

structure Spec (X : Type) where
  free : X → Prop
  rule : List X → X → Prop
  allowed : X → Prop
  target : X → Prop

variable {s : Spec X} {B D : X → Prop} {x : X}

inductive Generated (s : Spec X) (B : X → Prop) : X → Prop where
  | constant {x} : s.free x → Generated s B x
  | chosen {x} : B x → Generated s B x
  | combine {xs x} : s.rule xs x → (∀ y ∈ xs, Generated s B y) → Generated s B x

def Closed (s : Spec X) (C : X → Prop) : Prop :=
  (∀ x, s.free x → C x) ∧
  (∀ xs x, s.rule xs x → (∀ y ∈ xs, C y) → C x)

theorem closed_generated (s : Spec X) (B : X → Prop) : Closed s (Generated s B) :=
  ⟨fun _ h => .constant h, fun _ _ h hs => .combine h hs⟩

theorem least (closed : Closed s D) (sub : ∀ y, B y → D y)
    (h : Generated s B x) : D x := by
  induction h with
  | constant hf => exact closed.1 _ hf
  | chosen hb => exact sub _ hb
  | combine hr _ ih => exact closed.2 _ _ hr ih

theorem monotone (sub : ∀ y, B y → D y) (h : Generated s B x) :
    Generated s D x :=
  least (closed_generated s D) (fun y hy => .chosen (sub y hy)) h

theorem idempotent : Generated s (Generated s B) x ↔ Generated s B x :=
  ⟨least (closed_generated s B) (fun _ h => h), Generated.chosen⟩

def Complete (s : Spec X) (B : X → Prop) : Prop :=
  ∀ x, s.target x → Generated s B x

def Bad (s : Spec X) (C : X → Prop) : Prop :=
  Closed s C ∧ ∃ x, s.target x ∧ ¬ C x

-- The constraint contributed by C is the set of allowed generators outside C.
def Hits (s : Spec X) (B C : X → Prop) : Prop :=
  ∃ x, B x ∧ s.allowed x ∧ ¬ C x

theorem complete_hits (allowed : ∀ y, B y → s.allowed y) (h : Complete s B)
    (bad : Bad s D) : Hits s B D := by
  obtain ⟨closed, x, target, miss⟩ := bad
  apply Classical.byContradiction
  intro avoids
  apply miss
  apply least closed _ (h x target)
  intro y hy
  exact Classical.byContradiction fun hd => avoids ⟨y, hy, allowed y hy, hd⟩

-- A failed attempt supplies a valid separating constraint. This does not
-- require enumeration of all closed sets, or even a finite semantic domain.
theorem separation (target : s.target x) (miss : ¬ Generated s B x) :
    Bad s (Generated s B) ∧ ¬ Hits s B (Generated s B) := by
  refine ⟨⟨closed_generated s B, x, target, miss⟩, ?_⟩
  rintro ⟨_, hb, _, hn⟩
  exact hn (.chosen hb)

theorem complete_iff_hits (allowed : ∀ y, B y → s.allowed y) :
    Complete s B ↔ ∀ C, Bad s C → Hits s B C := by
  refine ⟨fun h _ => complete_hits allowed h, ?_⟩
  intro hits y target
  apply Classical.byContradiction
  intro miss
  have sep := @separation X s B y target miss
  exact sep.2 (hits _ sep.1)

-- An empty cut proves that no subset of the candidate universe can work.
theorem impossible (bad : Bad s D) (empty : ∀ y, s.allowed y → D y)
    (allowed : ∀ y, B y → s.allowed y) : ¬ Complete s B := by
  intro h
  obtain ⟨y, _, a, out⟩ := complete_hits allowed h bad
  exact out (empty y a)

-- Finite bases are lists without repetitions. The objective counts chosen
-- generators only. Both the free constants and the rules stay fixed.
def Admissible (s : Spec X) (b : List X) : Prop :=
  b.Nodup ∧ ∀ y ∈ b, s.allowed y

def Minimum (s : Spec X) (goal : (X → Prop) → Prop) (b : List X) : Prop :=
  Admissible s b ∧ goal (· ∈ b) ∧
  ∀ d : List X, Admissible s d → goal (· ∈ d) → b.length ≤ d.length

def Covers (s : Spec X) (cuts : (X → Prop) → Prop) (B : X → Prop) : Prop :=
  ∀ C, cuts C → Hits s B C

theorem minimum_iff_minimum_hitting_set (s : Spec X) (b : List X) :
    Minimum s (Complete s) b ↔ Minimum s (Covers s (Bad s)) b := by
  constructor
  · rintro ⟨adm, complete, lower⟩
    refine ⟨adm, (complete_iff_hits adm.2).mp complete, ?_⟩
    exact fun d a h => lower d a ((complete_iff_hits a.2).mpr h)
  · rintro ⟨adm, cover, lower⟩
    refine ⟨adm, (complete_iff_hits adm.2).mpr cover, ?_⟩
    exact fun d a h => lower d a ((complete_iff_hits a.2).mp h)

-- A checker only needs the cuts already discovered. The lower bound can
-- come from any verified hitting-set argument over those cuts.
theorem certify_minimum {b : List X} {cuts : (X → Prop) → Prop}
    (valid : ∀ C, cuts C → Bad s C)
    (lower : ∀ d : List X, Admissible s d → Covers s cuts (· ∈ d) → b.length ≤ d.length)
    (adm : Admissible s b) (trees : ∀ y, s.target y → Generated s (· ∈ b) y) :
    Minimum s (Complete s) b := by
  refine ⟨adm, trees, ?_⟩
  exact fun d a h => lower d a (fun C hc => complete_hits a.2 h (valid C hc))

-- If no allowed generator can meet two of these cuts, each cut requires
-- a separate generator. This is sufficient but not required for optimality.
def Separate (s : Spec X) (C D : X → Prop) : Prop :=
  ∀ y, s.allowed y → ¬ C y → ¬ D y → False

theorem packing_lower_bound {cs : List (X → Prop)} {d : List X}
    (disjoint : cs.Pairwise (Separate s)) (hits : Covers s (· ∈ cs) (· ∈ d)) :
    cs.length ≤ d.length := by
  classical
  induction cs generalizing d with
  | nil => exact Nat.zero_le _
  | cons C tail ih =>
    obtain ⟨apart, rest⟩ := List.pairwise_cons.mp disjoint
    obtain ⟨x, mem, a, outside⟩ := hits C (List.mem_cons_self ..)
    have remain : Covers s (· ∈ tail) (· ∈ d.erase x) := by
      intro D hd
      obtain ⟨y, hy, ay, out⟩ := hits D (List.mem_cons_of_mem _ hd)
      have ne : y ≠ x := by
        intro eq
        subst y
        exact apart D hd x a outside out
      exact ⟨y, (List.mem_erase_of_ne ne).mpr hy, ay, out⟩
    have h := ih rest remain
    rw [List.length_erase_of_mem mem] at h
    have pos := List.length_pos_of_mem mem
    rw [List.length_cons]
    omega

theorem certify_by_packing {cs : List (X → Prop)} {b : List X}
    (valid : ∀ C ∈ cs, Bad s C) (disjoint : cs.Pairwise (Separate s))
    (enough : b.length ≤ cs.length) (adm : Admissible s b)
    (trees : ∀ y, s.target y → Generated s (· ∈ b) y) :
    Minimum s (Complete s) b :=
  certify_minimum (cuts := (· ∈ cs)) valid
    (fun _ _ hits => Nat.le_trans enough (packing_lower_bound disjoint hits)) adm trees

end TriAI.GeneratorClosure
