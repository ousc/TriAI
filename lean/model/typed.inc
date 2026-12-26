def typeTestB (db : Base) (t : Nat) (a : Constraints.Assignment) : Bool :=
  !(someId db fun x => someId db fun y =>
      (scan db "literalType" [x,y] && !(a x == y)) ||
      (scan db "sameType" [x,y] && !(a x == a y)) ||
      (someId db fun raw => R13B db t x raw && scan db "renderedType" [raw,y] && !(a x == y)))

def typeTestP (db : Base) (t : Nat) (a : Constraints.Assignment) : Prop :=
  ¬ ∃ x ∈ db.ids, ∃ y ∈ db.ids,
      (fact db "literalType" [x,y] ∧ ¬ a x = y) ∨
      (fact db "sameType" [x,y] ∧ ¬ a x = a y) ∨
      (∃ raw ∈ db.ids, R13P db t x raw ∧ fact db "renderedType" [raw,y] ∧ ¬ a x = y)

theorem typeTest_correct (db : Base) (t : Nat) (a : Constraints.Assignment) :
    typeTestB db t a = true ↔ typeTestP db t a := by
  simp only [typeTestB,typeTestP,neg_ok,someId_ok,Bool.and_eq_true,Bool.or_eq_true,
    scan_ok, R13_correct, beq_iff_eq, and_assoc, or_assoc]

def vars (db : Base) := db.ids.filter fun x => scan db "typeVariable" [x]
def types (db : Base) := db.ids.filter fun x => scan db "typeDecl" [x]
def typedB (db : Base) (t x y : Nat) :=
  Constraints.hasType (vars db) (types db) (fun a => typeTestB db t a) x y
def typedP (db : Base) (t x y : Nat) :=
  x ∈ vars db ∧ ∃ a, Constraints.Permitted (vars db) (types db) a ∧ typeTestP db t a ∧ a x = y
theorem typed_correct (db : Base) (t x y : Nat) :
    typedB db t x y = true ↔ typedP db t x y :=
  Constraints.hasType_iff _ _ _ _ (typeTest_correct db t) _ _
