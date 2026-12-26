def scopePathB (db : Base) (t x y : Nat) := warshall (R08B db t) db.ids x y
def scopePathP (db : Base) (t x y : Nat) := Via (R08P db t) db.ids x y
theorem scopePath_correct (db : Base) (t x y : Nat) :
    scopePathB db t x y = true ↔ scopePathP db t x y :=
  warshall_ok _ _ (R08_correct db t) _ _ _
