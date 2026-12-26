def certificateB (db : Base) (s a : Nat) := provedB db s a
def certificateP (db : Base) (s a : Nat) :=
  ∃ trace, Horn.check (ground db s) (seeds db s) trace = true ∧
    a ∈ Horn.replay (seeds db s) trace
theorem certificate_correct (db : Base) (s a : Nat) :
    certificateB db s a = true ↔ certificateP db s a :=
  (proved_correct db s a).trans (Horn.certificateIff _ _ _).symm
