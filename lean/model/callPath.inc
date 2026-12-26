def callPathB (db : Base) (t x y : Nat) := warshall (callEdgeB db t) db.ids x y
def callPathP (db : Base) (t x y : Nat) := Via (callEdgeP db t) db.ids x y
theorem callPath_correct (db : Base) (t x y : Nat) :
    callPathB db t x y = true ↔ callPathP db t x y :=
  warshall_ok _ _ (callEdge_correct db t) _ _ _
