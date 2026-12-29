import TriAI.System
import TriAI.Incremental

namespace TriAI.History
open TriAI.E2E TriAI.Business TriAI.Support TriAI.System

-- Identity allocation is shared. Row order and multiplicity are not observable.
def Same (x y : Base) : Prop :=
  x.ids = y.ids ∧ ∀ r : Row, r ∈ x.rows ↔ r ∈ y.rows

def diff (x y : Base) : Patch :=
  ⟨y.ids, x.rows.filter (fun r => !y.rows.contains r),
          y.rows.filter (fun r => !x.rows.contains r)⟩

theorem exact_delta (x y : Base) (r : Row) :
    (r ∈ (diff x y).remove ↔ r ∈ x.rows ∧ r ∉ y.rows) ∧
    (r ∈ (diff x y).insert ↔ r ∈ y.rows ∧ r ∉ x.rows) := by
  simp [diff]

-- A previously restored checkpoint may have a different physical row order.
theorem restore {b x : Base} (h : Same b x) (y : Base) :
    Same (applyPatch b (diff x y)) y := by
  refine ⟨rfl, ?_⟩
  intro r
  rw [membership, h.2 r, (exact_delta x y r).1, (exact_delta x y r).2]
  by_cases a : r ∈ x.rows <;> by_cases c : r ∈ y.rows <;> simp [a,c]

theorem scans {x y : Base} (h : Same x y) (k : String) : scan x k = scan y k := by
  funext args
  apply Bool.eq_iff_iff.mpr
  exact (scan_ok ..).trans ((h.2 _).trans (scan_ok ..).symm)

theorem validity {x y : Base} (h : Same x y) : valid x = valid y := by
  have task := R77_reads x y h.1 (scans h _) (scans h _) (scans h _) (scans h _) (scans h _)
  have conf : conforms x = conforms y := by
    funext r
    simp only [conforms, h.1]
  apply Bool.eq_iff_iff.mpr
  simp only [valid, Bool.and_eq_true, List.all_eq_true, Bool.not_eq_true',
    List.any_eq_false, h.1, conf, task, h.2]

theorem answers {x y : Base} (h : Same x y) (q : Question) :
    answer x q = answer y q := by
  induction q with
  | atom a => exact support x y h.1 a (fun k _ => scans h k)
  | both p q hp hq | either p q hp hq => simp only [answer,hp,hq]
  | absent p ih => simp only [answer,ih]
  | witness p ih => simp only [answer,h.1,ih]

variable {q : Question}

theorem jump {x y : Base} (s : Snapshot q) (hs : Same s.db x)
    (hy : valid y = true) : Same (update s (diff x y)).db y := by
  have target := restore hs y
  rw [dbStep, commit, if_pos ((validity target).trans hy)]
  exact target

-- Compare state and query values, without assuming equality of patch logs.
def Equivalent (a b : Snapshot q) : Prop :=
  Same a.db b.db ∧ a.cached = b.cached

def build (q : Question) (x : Base) (hx : valid x = true) : Snapshot q :=
  ⟨x, answer x q, hx, rfl⟩

theorem same_result {a b : Snapshot q} {y : Base}
    (ha : Same a.db y) (hb : Same b.db y) : Equivalent a b := by
  have eq : Same a.db b.db :=
    ⟨ha.1.trans hb.1.symm, fun r => (ha.2 r).trans (hb.2 r).symm⟩
  exact ⟨eq, a.accurate.trans ((answers eq q).trans b.accurate.symm)⟩

theorem direct (q : Question) {x y : Base} (hx : valid x = true) (hy : valid y = true) :
    Equivalent (update (build q x hx) (diff x y)) (build q y hy) :=
  same_result (jump _ ⟨rfl,fun _ => Iff.rfl⟩ hy) ⟨rfl,fun _ => Iff.rfl⟩

theorem via (q : Question) {a b c : Base} (ha : valid a = true)
    (hb : valid b = true) (hc : valid c = true) :
    Equivalent (update (update (build q a ha) (diff a b)) (diff b c))
      (update (build q a ha) (diff a c)) :=
  same_result (jump _ (direct q ha hb).1 hc) (direct q ha hc).1

theorem to_meaning (q : Question) {x y : Base} (hx : valid x = true) (hy : valid y = true) :
    (update (build q x hx) (diff x y)).cached = true ↔ meaning y q := by
  rw [(direct q hx hy).2]
  exact sufficient y q

open TriAI.Incremental
variable {K : Type}

-- Only the checkpoint, its cache, a fixed plan and archived edits are read.
def recoverInput (s : Store K) (d : K → Option Bool) : Store K :=
  fun k => (d k).getD (s k)

def refreshInput (p : Plan K Base) (s : Store K) (d : K → Option Bool)
    (cached : Base × List K) :=
  refresh (recoverInput s d) p (fun k => (d k).isSome) cached

theorem replay_input (p : Plan K Base) (s t : Store K) :
    refreshInput p s (delta s t) (eval s p) = eval t p := by
  have restoreInput : recoverInput s (delta s t) = t := applyDelta s t
  unfold refreshInput
  rw [restoreInput]
  apply refreshCorrect
  intro k ne
  simp [delta, ne]

def sync (p : Plan K Base) (s : Store K) (d : K → Option Bool)
    (cache : Base × List K) (snap : Snapshot q) :=
  let next := refreshInput p s d cache
  (next, update snap (diff cache.1 next.1))

theorem offline_direct (q : Question) (p : Plan K Base) (s t : Store K)
    (hs : valid (eval s p).1 = true) (ht : valid (eval t p).1 = true) :
    Equivalent (sync p s (delta s t) (eval s p) (build q _ hs)).2
      (build q _ ht) := by
  simp only [sync, replay_input]
  exact direct q hs ht

theorem offline_via (q : Question) (p : Plan K Base) (a b c : Store K)
    (ha : valid (eval a p).1 = true) (hb : valid (eval b p).1 = true)
    (hc : valid (eval c p).1 = true) :
    let mid := sync p a (delta a b) (eval a p) (build q _ ha)
    Equivalent (sync p (recoverInput a (delta a b)) (delta b c) mid.1 mid.2).2
      (sync p a (delta a c) (eval a p) (build q _ ha)).2 := by
  have h : recoverInput a (delta a b) = b := applyDelta a b
  simp only [sync, h, replay_input]
  exact via q ha hb hc

-- Ordered transitions of one membership bit along a selected path.
def transitions (start : Bool) : List Bool → List Bool
  | [] => []
  | v :: vs => if start = v then transitions v vs else v :: transitions v vs

theorem endpoints_insufficient :
    ¬ ∃ report : Bool → Bool → List Bool, ∀ a b c : Bool,
      report a c = transitions a [b,c] := by
  rintro ⟨report,h⟩
  have clash := (h false false false).symm.trans (h false true false)
  contradiction

end TriAI.History
