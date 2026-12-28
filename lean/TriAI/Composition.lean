import Std

/- Finite executions of compositional summaries. A procedure name indexes a
   simultaneous equation. A loop is a reference back to an equation. Only
   positive recursion is available. The primitive semantics is supplied by
   the frontend, independently of any proposed summary. -/
namespace TriAI.Composition

abbrev Rel (S E : Type) := S → List E → S → Prop
abbrev Env (P S E : Type) := P → Rel S E

variable {S E A P : Type}

def Sub (r t : Rel S E) : Prop := ∀ {s w u}, r s w u → t s w u
def Below (r t : Env P S E) : Prop := ∀ p, Sub (r p) (t p)

def test (p : S → Prop) : Rel S E := fun s w t => p s ∧ w = [] ∧ t = s
def update (f : S → S) : Rel S E := fun s w t => w = [] ∧ t = f s
def emit (e : S → E) : Rel S E := fun s w t => w = [e s] ∧ t = s

def choice (r t : Rel S E) : Rel S E := fun s w u => r s w u ∨ t s w u

-- The intermediate state is shared by both steps. Concatenation preserves
-- event order and multiplicity, even if the two steps emit equal events.
def compose (r t : Rel S E) : Rel S E :=
  fun s w u => ∃ m a b, r s a m ∧ t m b u ∧ w = a ++ b

inductive Expr (A P : Type) where
  | skip
  | atom (a : A)
  | call (p : P)
  | alt (l r : Expr A P)
  | seq (l r : Expr A P)

abbrev Program (A P : Type) := P → Expr A P

def eval (prim : Env A S E) (env : Env P S E) : Expr A P → Rel S E
  | .skip => test (fun _ => True)
  | .atom a => prim a
  | .call p => env p
  | .alt l r => choice (eval prim env l) (eval prim env r)
  | .seq l r => compose (eval prim env l) (eval prim env r)

def unfoldBody (prog : Program A P) (prim : Env A S E) (env : Env P S E) :
    Env P S E := fun p => eval prim env (prog p)

theorem eval_mono {src dst : Env A S E} {x y : Env P S E}
    (atoms : Below src dst) (calls : Below x y) (e : Expr A P) :
    Sub (eval src x e) (eval dst y e) := by
  induction e with
  | skip => exact fun h => h
  | atom a => exact atoms a
  | call p => exact calls p
  | alt _ _ l r =>
    intro s w u h
    exact Or.imp (fun a => l a) (fun b => r b) h
  | seq _ _ l r =>
    intro s w u h
    obtain ⟨m,a,b,hl,hr,eq⟩ := h
    exact ⟨m,a,b,l hl,r hr,eq⟩

-- Big-step semantics independent of the algebraic evaluator. Every derivation
-- is finite. A call needs an actual derivation of its own body.
inductive Run (prog : Program A P) (prim : Env A S E) : Expr A P → Rel S E where
  | skip {s} : Run prog prim .skip s [] s
  | atom {a s w u} : prim a s w u → Run prog prim (.atom a) s w u
  | call {p s w u} : Run prog prim (prog p) s w u → Run prog prim (.call p) s w u
  | left {l r s w u} : Run prog prim l s w u → Run prog prim (.alt l r) s w u
  | right {l r s w u} : Run prog prim r s w u → Run prog prim (.alt l r) s w u
  | seq {l r s m u a b} : Run prog prim l s a m → Run prog prim r m b u →
      Run prog prim (.seq l r) s (a ++ b) u

def meaning (prog : Program A P) (prim : Env A S E) : Env P S E :=
  fun p => Run prog prim (.call p)

variable {prog : Program A P} {prim : Env A S E}

theorem eval_run (e : Expr A P) (s : S) (w : List E) (u : S) :
    eval prim (meaning prog prim) e s w u ↔ Run prog prim e s w u := by
  induction e generalizing s w u with
  | skip =>
    constructor
    · rintro ⟨_,rfl,rfl⟩
      exact .skip
    · intro h
      cases h
      exact ⟨trivial,rfl,rfl⟩
  | atom a =>
    constructor
    · exact fun h => .atom h
    · intro h
      cases h with
      | atom a => exact a
  | call p => exact Iff.rfl
  | alt l r il ir =>
    constructor
    · rintro (h | h)
      · exact .left ((il _ _ _).mp h)
      · exact .right ((ir _ _ _).mp h)
    · intro h
      cases h with
      | left hl => exact Or.inl ((il _ _ _).mpr hl)
      | right hr => exact Or.inr ((ir _ _ _).mpr hr)
  | seq l r il ir =>
    constructor
    · rintro ⟨m,a,b,hl,hr,rfl⟩
      exact .seq ((il _ _ _).mp hl) ((ir _ _ _).mp hr)
    · intro h
      cases h with
      | seq hl hr => exact ⟨_,_,_,(il _ _ _).mpr hl,(ir _ _ _).mpr hr,rfl⟩

theorem fixed (p : P) (s : S) (w : List E) (u : S) :
    unfoldBody prog prim (meaning prog prim) p s w u ↔ meaning prog prim p s w u := by
  constructor
  · exact fun h => Run.call ((eval_run _ _ _ _).mp h)
  · intro h
    cases h with
    | call hb => exact (eval_run _ _ _ _).mpr hb

-- A summary is checked against every body, including unselected branches and
-- recursive calls. This one-sided obligation certifies coverage only.
def Covers (prog : Program A P) (prim : Env A S E) (x : Env P S E) : Prop :=
  Below (unfoldBody prog prim x) x

theorem summary_sound {x : Env P S E} (ok : Covers prog prim x) (e : Expr A P) :
    Sub (Run prog prim e) (eval prim x e) := by
  intro s w u h
  induction h with
  | skip => exact ⟨trivial,rfl,rfl⟩
  | atom ha => exact ha
  | call _ ih => exact ok _ ih
  | left _ ih => exact Or.inl ih
  | right _ ih => exact Or.inr ih
  | seq _ _ il ir => exact ⟨_,_,_,il,ir,rfl⟩

-- fixed + least characterize the simultaneous least fixed point without
-- requiring a bound on the state domain or derivation height.
theorem least {x : Env P S E} (ok : Covers prog prim x) :
    Below (meaning prog prim) x :=
  fun p => summary_sound ok (.call p)

theorem lift_sound {src dst : Env A S E} (h : Below src dst)
    (code : Program A P) (e : Expr A P) : Sub (Run code src e) (Run code dst e) := by
  intro s w u run
  induction run with
  | skip => exact .skip
  | atom ha => exact .atom (h _ ha)
  | call _ ih => exact .call ih
  | left _ ih => exact .left ih
  | right _ ih => exact .right ih
  | seq _ _ il ir => exact .seq il ir

theorem lift_exact {src dst : Env A S E}
    (h : ∀ a s w u, src a s w u ↔ dst a s w u)
    (code : Program A P) (e : Expr A P) (s : S) (w : List E) (u : S) :
    Run code src e s w u ↔ Run code dst e s w u :=
  ⟨fun r => lift_sound (fun a => fun hy => (h a _ _ _).mp hy) code e r,
   fun r => lift_sound (fun a => fun hy => (h a _ _ _).mpr hy) code e r⟩

-- Reverse inclusion needs grounded finite witnesses. Merely checking an
-- arbitrary fixed point in both directions would admit unsupported cycles.
theorem exact_of_witness {x : Env P S E} (ok : Covers prog prim x)
    (witness : Below x (meaning prog prim)) (e : Expr A P) (s : S) (w : List E) (u : S) :
    eval prim x e s w u ↔ Run prog prim e s w u := by
  constructor
  · intro h
    exact (eval_run _ _ _ _).mp (eval_mono (fun _ => fun a => a) witness e h)
  · exact fun h => summary_sound ok e h

abbrev Rank (P S E : Type) := P → S → List E → S → Nat

def smaller (x : Env P S E) (rank : Rank P S E) (n : Nat) : Env P S E :=
  fun p s w u => x p s w u ∧ rank p s w u < n

-- For each claimed row, check just its defining body. Every call used in
-- that explanation must be a strictly lower-ranked row in the same snapshot.
def Grounded (prog : Program A P) (prim : Env A S E)
    (x : Env P S E) (rank : Rank P S E) : Prop :=
  ∀ p s w u, x p s w u →
    unfoldBody prog prim (smaller x rank (rank p s w u)) p s w u

theorem grounded_sound {x : Env P S E} {rank : Rank P S E}
    (ok : Grounded prog prim x rank) : Below x (meaning prog prim) := by
  have allRanks (n : Nat) : Below (smaller x rank n) (meaning prog prim) := by
    induction n with
    | zero =>
      intro p s w u h
      exact False.elim (Nat.not_lt_zero _ h.2)
    | succ n ih =>
      intro p s w u h
      have less : Below (smaller x rank (rank p s w u)) (meaning prog prim) := by
        intro q a t b prev
        exact ih q ⟨prev.1, Nat.lt_of_lt_of_le prev.2 (Nat.le_of_lt_succ h.2)⟩
      exact (fixed _ _ _ _).mp
        (eval_mono (fun _ => fun z => z) less (prog p) (ok p s w u h.1))
  intro p s w u h
  exact allRanks (rank p s w u + 1) p ⟨h, Nat.lt_succ_self _⟩

theorem summary_exact {x : Env P S E} {rank : Rank P S E}
    (cover : Covers prog prim x) (evidence : Grounded prog prim x rank)
    (e : Expr A P) (s : S) (w : List E) (u : S) :
    eval prim x e s w u ↔ Run prog prim e s w u :=
  exact_of_witness cover (grounded_sound evidence) e s w u

theorem noSelfSupport (p : P) (s : S) (w : List E) (u : S) :
    ¬ meaning (fun q : P => .call q) prim p s w u := by
  let empty : Env P S E := fun _ _ _ _ => False
  have ok : Covers (fun q : P => .call q) prim empty := fun _ => fun h => h
  exact fun h => least ok p h

end TriAI.Composition
