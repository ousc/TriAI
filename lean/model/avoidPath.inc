def avoidPathB (db : Base) (t stop x y : Nat) := warshall (avoidB db t stop) db.ids x y
def avoidPathP (db : Base) (t stop x y : Nat) := Via (avoidP db t stop) db.ids x y
theorem avoidPath_correct (db : Base) (t stop x y : Nat) :
    avoidPathB db t stop x y = true ↔ avoidPathP db t stop x y :=
  warshall_ok _ _ (avoid_correct db t stop) _ _ _
