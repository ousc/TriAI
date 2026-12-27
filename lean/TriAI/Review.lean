import TriAI.E2EG

namespace TriAI.Review
open TriAI.E2E

-- A published item cannot be reported as rejected in the same snapshot.
theorem rejectionExclusive {db : Base} {s i c : Nat}
    (h : R68B db s i c = true) :
    fact db "rejected" [s,i] ∧ ¬ fact db "published" [s,i] := by
  obtain ⟨_, _, _, _, _, _, _, rejected, unpublished⟩ := (R68_correct ..).mp h
  exact ⟨rejected, unpublished⟩

-- Absence of an R61 answer alone establishes none of these obligations.
theorem allRejected {db : Base} {s f c : Nat}
    (h : R69B db s f c = true) :
    fact db "completeCandidates" [s,f,c] ∧
    (∃ i ∈ db.ids, fact db "candidateAt" [s,f,c,i]) ∧
    ∀ i ∈ db.ids, fact db "candidateAt" [s,f,c,i] →
      fact db "rejected" [s,i] ∧ ¬ fact db "published" [s,i] := by
  obtain ⟨_, coverage, nonempty, noCounterexample⟩ := (R69_correct ..).mp h
  refine ⟨coverage, nonempty, ?_⟩
  intro i hi member
  apply Classical.byContradiction
  intro missing
  exact noCounterexample ⟨i, hi, member, fun decision => missing decision.2⟩

end TriAI.Review
