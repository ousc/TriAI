def ancestorPathB (db : Base) (t x y : Nat) := warshall (inheritsB db t) db.ids x y
def ancestorPathP (db : Base) (t x y : Nat) := Via (inheritsP db t) db.ids x y
theorem ancestorPath_correct (db : Base) (t x y : Nat) :
    ancestorPathB db t x y = true ↔ ancestorPathP db t x y :=
  warshall_ok _ _ (inherits_correct db t) _ _ _
