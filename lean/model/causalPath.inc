def causalPathB (db : Base) (runId x y : Nat) := warshall (causalEdgeB db runId) db.ids x y
def causalPathP (db : Base) (runId x y : Nat) := Via (causalEdgeP db runId) db.ids x y
theorem causalPath_correct (db : Base) (runId x y : Nat) :
    causalPathB db runId x y = true ↔ causalPathP db runId x y :=
  warshall_ok _ _ (causalEdge_correct db runId) _ _ _
