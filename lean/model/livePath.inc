def livePathB (db : Base) (t obj field x y : Nat) := warshall (liveStepB db t obj field) db.ids x y
def livePathP (db : Base) (t obj field x y : Nat) := Via (liveStepP db t obj field) db.ids x y
theorem livePath_correct (db : Base) (t obj field x y : Nat) :
    livePathB db t obj field x y = true ↔ livePathP db t obj field x y :=
  warshall_ok _ _ (liveStep_correct db t obj field) _ _ _
