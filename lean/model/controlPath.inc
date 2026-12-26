def controlPathB (db : Base) (t x y : Nat) := warshall (R22B db t) db.ids x y
def controlPathP (db : Base) (t x y : Nat) := Via (R22P db t) db.ids x y
theorem controlPath_correct (db : Base) (t x y : Nat) :
    controlPathB db t x y = true ↔ controlPathP db t x y :=
  warshall_ok _ _ (R22_correct db t) _ _ _
