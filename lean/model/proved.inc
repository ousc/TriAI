def seeds (db : Base) (s : Nat) :=
  db.ids.filter fun a => supportsB db s a 1

theorem seedIff (db : Base) (s a : Nat) :
    a ∈ seeds db s ↔ a ∈ db.ids ∧ supportsP db s a 1 := by
  simp only [seeds,List.mem_filter,supports_correct]

def ground (db : Base) (s : Nat) : List Horn.Rule :=
  db.ids.flatMap fun r =>
    (db.ids.filter fun h => scan db "ruleHead" [s,r,h]).map fun h =>
      ⟨db.ids.filter (fun a => scan db "premise" [s,r,a]), h⟩

theorem ruleIff (db : Base) (s : Nat) (rule : Horn.Rule) :
    rule ∈ ground db s ↔ ∃ r ∈ db.ids, rule.head ∈ db.ids ∧
      fact db "ruleHead" [s,r,rule.head] ∧
      rule.body = db.ids.filter (fun a => scan db "premise" [s,r,a]) := by
  cases rule with
  | mk body head =>
    simp only [ground,List.mem_flatMap,List.mem_map,List.mem_filter,scan_ok]
    constructor
    · rintro ⟨r,hr,h,⟨hi,hf⟩,eq⟩
      cases eq
      exact ⟨r,hr,hi,hf,rfl⟩
    · rintro ⟨r,hr,hi,hf,eq⟩
      subst body
      exact ⟨r,hr,head,⟨hi,hf⟩,rfl⟩

def provedB (db : Base) (s a : Nat) :=
  (Horn.saturate (seeds db s) (ground db s)).contains a
def provedP (db : Base) (s a : Nat) := Horn.Derives (seeds db s) (ground db s) a

theorem proved_correct (db : Base) (s a : Nat) :
    provedB db s a = true ↔ provedP db s a := by
  simp only [provedB, provedP, List.contains_iff_mem, Horn.saturationIff]
