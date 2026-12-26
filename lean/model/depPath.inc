def depPathB (db : Base) (w x y : Nat) := warshall (depEdgeB db w) db.ids x y
def depPathP (db : Base) (w x y : Nat) := Via (depEdgeP db w) db.ids x y
theorem depPath_correct (db : Base) (w x y : Nat) :
    depPathB db w x y = true ↔ depPathP db w x y :=
  warshall_ok _ _ (depEdge_correct db w) _ _ _
