import Std

namespace TriAI.Agent

-- One immutable task revision. A claim ID includes its evidence and scope.
inductive Sign where | support | refute
  deriving DecidableEq
abbrev Entry := Nat × Sign
abbrev Log := List Entry
def status (xs : Log) (q : Nat) : Bool × Bool :=
  (xs.contains (q,.support), xs.contains (q,.refute))

theorem extensional {xs ys : Log} (same : ∀ e, e ∈ xs ↔ e ∈ ys) :
    status xs = status ys := by
  funext q
  unfold status
  apply Prod.ext <;> apply Bool.eq_iff_iff.mpr <;> simp [same]

theorem order {xs ys : Log} (p : xs.Perm ys) :
    status xs = status ys := extensional (fun _ => p.mem_iff)

theorem duplicate (xs : Log) (e : Entry) :
    status (e :: e :: xs) = status (e :: xs) := by
  apply extensional
  intro x
  simp [or_assoc]

theorem conflict (xs : Log) (q : Nat) :
    status ((q,.support) :: (q,.refute) :: xs) q = (true,true) := by
  simp [status]

structure Snapshot where
  proposals : Log
  rulings : Log

-- Candidates are visible separately. Only rulings determine accepted status.
def answer (s : Snapshot) (q : Nat) := (status s.proposals q, status s.rulings q)

theorem frozen (x y : Snapshot)
    (p : ∀ e, e ∈ x.proposals ↔ e ∈ y.proposals)
    (r : ∀ e, e ∈ x.rulings ↔ e ∈ y.rulings) : answer x = answer y := by
  funext q
  simp only [answer, extensional p, extensional r]

theorem proposalNotRuling (x : Snapshot) (p : Log) (q : Nat) :
    (answer {x with proposals := p} q).2 = (answer x q).2 := rfl

theorem noSourceOnlyReplay {B : Type} (b : B)
    (x y : Snapshot) (diff : answer x ≠ answer y) :
    ¬ ∃ f : B → Nat → (Bool × Bool) × (Bool × Bool),
        f b = answer x ∧ f b = answer y := by
  rintro ⟨_,hx,hy⟩
  exact diff (hx.symm.trans hy)

theorem distinctLabels :
    answer ⟨[(1,.support)],[]⟩ ≠ answer ⟨[(2,.support)],[]⟩ := by
  intro eq
  have h := congrFun eq 1
  simp [answer,status] at h

theorem firstWinsFails (q : Nat) :
    ([(q,Sign.support),(q,.refute)] : Log).head? ≠
    ([(q,Sign.refute),(q,.support)] : Log).head? := by
  simp

end TriAI.Agent
