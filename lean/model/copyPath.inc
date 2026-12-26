def copyPathB (db : Base) (t x y : Nat) := warshall (copiesB db t) db.ids x y
def copyPathP (db : Base) (t x y : Nat) := Via (copiesP db t) db.ids x y
theorem copyPath_correct (db : Base) (t x y : Nat) :
    copyPathB db t x y = true ↔ copyPathP db t x y :=
  warshall_ok _ _ (copies_correct db t) _ _ _
