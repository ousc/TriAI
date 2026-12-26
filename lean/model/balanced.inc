def balancedB (db : Base) (t x y : Nat) :=
  Balanced.run db.ids (localFlowB db t) (enterCallB db t) (leaveCallB db t)
    ((db.ids.length+2)*(db.ids.length+2)) x y
def balancedP (db : Base) (t x y : Nat) :=
  Balanced.Valid db.ids (localFlowP db t) (enterCallP db t) (leaveCallP db t) x y
theorem balanced_correct (db : Base) (t x y : Nat) :
    balancedB db t x y = true ↔ balancedP db t x y :=
  Balanced.full_ok db.ids _ _ _ _ _ _ (localFlow_correct db t) (enterCall_correct db t)
    (leaveCall_correct db t) x y
