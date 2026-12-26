import Std

/- R27/R28: balanced (same-stack) dependence paths.
   A return is matched by call-site ID, not by callee name. The caller supplies
   a finite active domain containing internal vertices and call-site IDs.
   Fuel bounds derivation height, not the number of edges in the path. -/
namespace TriAI.Balanced

inductive Path (ids : List Nat) (L : Nat → Nat → Prop)
    (P R : Nat → Nat → Nat → Prop) : Nat → Nat → Nat → Prop where
  | stay {x} : Path ids L P R 0 x x
  | edge {x y} : L x y → Path ids L P R 0 x y
  | lift {n x y} : Path ids L P R n x y → Path ids L P R (n+1) x y
  | join {n x m y} : m ∈ ids →
      Path ids L P R n x m → Path ids L P R n m y → Path ids L P R (n+1) x y
  | call {n x s a b y} : s ∈ ids → a ∈ ids → b ∈ ids →
      P s x a → Path ids L P R n a b → R s b y → Path ids L P R (n+1) x y

def run (ids : List Nat) (localE : Nat → Nat → Bool)
    (push pop : Nat → Nat → Nat → Bool) : Nat → Nat → Nat → Bool
  | 0, x, y => x == y || localE x y
  | n+1, x, y =>
    let prev := run ids localE push pop n
    prev x y ||
      ids.any (fun m => prev x m && prev m y) ||
      ids.any (fun s => ids.any (fun a => push s x a &&
        ids.any (fun b => pop s b y && prev a b)))

theorem run_ok (ids : List Nat) (localE : Nat → Nat → Bool)
    (push pop : Nat → Nat → Nat → Bool)
    (L : Nat → Nat → Prop) (P R : Nat → Nat → Nat → Prop)
    (hl : ∀ a b, localE a b = true ↔ L a b)
    (hp : ∀ s a b, push s a b = true ↔ P s a b)
    (hr : ∀ s a b, pop s a b = true ↔ R s a b) (fuel x y : Nat) :
    run ids localE push pop fuel x y = true ↔ Path ids L P R fuel x y := by
  induction fuel generalizing x y with
  | zero =>
    simp only [run, Bool.or_eq_true, beq_iff_eq, hl]
    constructor
    · rintro (rfl | h)
      · exact .stay
      · exact .edge h
    · intro h
      cases h with
      | stay => exact .inl rfl
      | edge he => exact .inr he
  | succ n ih =>
    simp only [run, Bool.or_eq_true, List.any_eq_true, Bool.and_eq_true, ih, hp, hr]
    constructor
    · rintro ((h | ⟨m,hm,hx,hy⟩) | ⟨s,hs,a,ha,p,b,hb,r,h⟩)
      · exact .lift h
      · exact .join hm hx hy
      · exact .call hs ha hb p h r
    · intro h
      cases h with
      | lift prev => exact .inl (.inl prev)
      | join hm hx hy => exact .inl (.inr ⟨_,hm,hx,hy⟩)
      | call hs ha hb p prev r => exact .inr ⟨_,hs,_,ha,p,_,hb,r,prev⟩

-- Height-free semantics, independent of the executable enumeration.
inductive Valid (ids : List Nat) (L : Nat → Nat → Prop)
    (P R : Nat → Nat → Nat → Prop) : Nat → Nat → Prop where
  | stay {x} : Valid ids L P R x x
  | edge {x y} : L x y → Valid ids L P R x y
  | join {x m y} : m ∈ ids →
      Valid ids L P R x m → Valid ids L P R m y → Valid ids L P R x y
  | call {x s a b y} : s ∈ ids → a ∈ ids → b ∈ ids →
      P s x a → Valid ids L P R a b → R s b y → Valid ids L P R x y

variable {ids : List Nat} {L : Nat → Nat → Prop} {P R : Nat → Nat → Nat → Prop}
  {n m x y : Nat}

theorem monotone (le : n ≤ m) (h : Path ids L P R n x y) :
    Path ids L P R m x y := by
  induction le with
  | refl => exact h
  | step _ ih => exact .lift ih

theorem eraseHeight (h : Path ids L P R n x y) : Valid ids L P R x y := by
  induction h with
  | stay => exact .stay
  | edge he => exact .edge he
  | lift _ ih => exact ih
  | join hm _ _ l r => exact .join hm l r
  | call hs ha hb p _ r ih => exact .call hs ha hb p ih r

theorem finiteWitness (h : Valid ids L P R x y) : ∃ n, Path ids L P R n x y := by
  induction h with
  | stay => exact ⟨0,.stay⟩
  | edge he => exact ⟨0,.edge he⟩
  | join hm _ _ l r =>
    obtain ⟨i,li⟩ := l
    obtain ⟨j,rj⟩ := r
    exact ⟨max i j + 1,.join hm (monotone (Nat.le_max_left i j) li)
      (monotone (Nat.le_max_right i j) rj)⟩
  | call hs ha hb p _ r ih =>
    obtain ⟨i,hi⟩ := ih
    exact ⟨i+1,.call hs ha hb p hi r⟩

-- Once a full round introduces no pairs, all valid paths have been found.
theorem stableComplete
    (stable : ∀ a b, Path ids L P R (n+1) a b → Path ids L P R n a b) :
    Path ids L P R n x y ↔ Valid ids L P R x y := by
  refine ⟨eraseHeight, ?_⟩
  intro h
  induction h with
  | stay => exact monotone (Nat.zero_le n) .stay
  | edge he => exact monotone (Nat.zero_le n) (.edge he)
  | join hm _ _ l r => exact stable _ _ (.join hm l r)
  | call hs ha hb p _ r ih => exact stable _ _ (.call hs ha hb p ih r)

theorem noMismatchedReturn
    (localOnly : ∀ a b, L a b → a = b)
    (mismatch : ∀ s a b c d, P s a b → ¬ R s c d)
    (h : Valid ids L P R x y) : x = y := by
  induction h with
  | stay => rfl
  | edge he => exact localOnly _ _ he
  | join _ _ _ l r => exact l.trans r
  | call _ _ _ p _ r _ => exact False.elim (mismatch _ _ _ _ _ p r)

-- Same entry/exit, two callers. The unmatched cross-return is unreachable.
theorem separateCallers :
    let push := fun s x a : Nat => (s == 1 && x == 10 || s == 2 && x == 20) && a == 3
    let pop := fun s b y : Nat => b == 4 && (s == 1 && y == 11 || s == 2 && y == 21)
    let check := run [1,2,3,4] (fun x y => x == 3 && y == 4) push pop 1
    check 10 11 = true ∧ check 10 21 = false ∧ check 20 21 = true := by
  decide


-- No unchecked fuel assumption is required for a single query. Include its
-- endpoints in the counting domain even if they are absent from ids.
def pairList (d : List Nat) := d.flatMap fun a => d.map fun b => (a,b)

theorem pairList_mem (d : List Nat) (hx : x ∈ d) (hy : y ∈ d) :
    (x,y) ∈ pairList d := by
  exact List.mem_flatMap.mpr ⟨x,hx,List.mem_map.mpr ⟨y,hy,rfl⟩⟩

theorem pairedLength (d : List Nat) : (pairList d).length = d.length * d.length := by
  suffices ∀ l : List Nat, (l.flatMap fun a => d.map fun b => (a,b)).length =
      l.length * d.length from this d
  intro l
  induction l with
  | nil => simp
  | cons a l ih =>
    simp only [List.flatMap_cons, List.length_append, List.length_map,
      List.length_cons, ih, Nat.add_mul, Nat.one_mul, Nat.add_comm]

theorem countEq {α : Type} (p q : α → Bool) (le : ∀ a, p a = true → q a = true)
    (l : List α) (eq : l.countP p = l.countP q) (a : α) (ha : a ∈ l) :
    q a = true → p a = true := by
  induction l with
  | nil => cases ha
  | cons b l ih =>
    have aux := List.countP_mono_left (l := l) (fun z _ => le z)
    rw [List.countP_cons,List.countP_cons] at eq
    have same : p b = q b := by
      cases hp : p b with
      | true => exact (le b hp).symm
      | false =>
        cases hq : q b with
        | false => rfl
        | true => simp [hp,hq] at eq; omega
    rw [same] at eq
    rcases List.mem_cons.mp ha with rfl | mem
    · rw [same]; exact id
    · exact ih (Nat.add_right_cancel eq) mem

theorem plateau (f : Nat → Nat) (limit : Nat)
    (mono : ∀ i, f i ≤ f (i+1)) (bound : ∀ i, f i ≤ limit) :
    ∃ n, n ≤ limit ∧ f n = f (n+1) := by
  apply Classical.byContradiction
  intro h
  have growth : ∀ i, i ≤ limit+1 → i ≤ f i := by
    intro i hi
    induction i with
    | zero => exact Nat.zero_le _
    | succ j ih =>
      have ne : f j ≠ f (j+1) := fun eq => h ⟨j, by omega, eq⟩
      have := mono j
      have := ih (by omega)
      omega
  have := growth (limit+1) (by omega)
  have := bound (limit+1)
  omega

theorem stableOnDomain (d : List Nat) (sub : ∀ i ∈ ids, i ∈ d)
    (stable : ∀ a ∈ d, ∀ b ∈ d, Path ids L P R (n+1) a b → Path ids L P R n a b)
    (hx : x ∈ d) (hy : y ∈ d) (h : Valid ids L P R x y) : Path ids L P R n x y := by
  induction h with
  | stay => exact monotone (Nat.zero_le n) .stay
  | edge he => exact monotone (Nat.zero_le n) (.edge he)
  | join hm _ _ l r =>
    exact stable _ hx _ hy (.join hm (l hx (sub _ hm)) (r (sub _ hm) hy))
  | call hs ha hb p _ r ih =>
    exact stable _ hx _ hy (.call hs ha hb p (ih (sub _ ha) (sub _ hb)) r)

theorem fullHeight (ids : List Nat) (L : Nat → Nat → Prop)
    (P R : Nat → Nat → Nat → Prop) (x y : Nat) :
    Path ids L P R ((ids.length+2)*(ids.length+2)) x y ↔ Valid ids L P R x y := by
  classical
  let d := x :: y :: ids
  let l := pairList d
  let p (n : Nat) (ab : Nat × Nat) := decide (Path ids L P R n ab.1 ab.2)
  have le : ∀ n ab, p n ab = true → p (n+1) ab = true := by
    intro n ab ht
    exact decide_eq_true (Path.lift (of_decide_eq_true ht))
  obtain ⟨n,hn,he⟩ := plateau (fun i => l.countP (p i)) l.length
    (fun i => List.countP_mono_left (fun a _ => le i a)) (fun _ => List.countP_le_length)
  have stable : ∀ a ∈ d, ∀ b ∈ d, Path ids L P R (n+1) a b → Path ids L P R n a b := by
    intro a ha b hb h
    exact of_decide_eq_true (countEq _ _ (le n) l he (a,b) (pairList_mem d ha hb)
      (decide_eq_true h))
  change n ≤ (pairList d).length at hn
  rw [pairedLength] at hn
  refine ⟨eraseHeight, fun h => monotone hn ?_⟩
  exact stableOnDomain d (by intro i hi; simp [d,hi]) stable (by simp [d]) (by simp [d]) h

theorem full_ok (ids : List Nat) (localE : Nat → Nat → Bool)
    (push pop : Nat → Nat → Nat → Bool)
    (L : Nat → Nat → Prop) (P R : Nat → Nat → Nat → Prop)
    (hl : ∀ a b, localE a b = true ↔ L a b)
    (hp : ∀ s a b, push s a b = true ↔ P s a b)
    (hr : ∀ s a b, pop s a b = true ↔ R s a b) (x y : Nat) :
    run ids localE push pop ((ids.length+2)*(ids.length+2)) x y = true ↔
      Valid ids L P R x y :=
  (run_ok ids localE push pop L P R hl hp hr _ x y).trans (fullHeight ids L P R x y)

end TriAI.Balanced
