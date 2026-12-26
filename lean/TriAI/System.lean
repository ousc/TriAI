import TriAI.Support
import TriAI.Binding
import TriAI.Routing

namespace TriAI.System
open TriAI.E2E TriAI.Support TriAI.Business

abbrev Row := String × List Nat

-- Keyed tables whose identifiers must be single-valued within a release.
def keyed : List String :=
  ["inDeployment","descriptor","callArity","formalArity","asOf","releaseNo",
    "manifestAt","treeOf","byteSize","baseline","proposed","exitOf"]

def conforms (b : Base) (row : Row) :=
  arities.contains (row.1,row.2.length) && row.2.all b.ids.contains

def compatible (x y : Row) : Bool :=
  !(keyed.contains x.1 && x.1 == y.1 && x.2.head? == y.2.head?) || x.2 == y.2

def valid (b : Base) : Bool :=
  b.ids.contains 0 && b.ids.contains 1 &&
  b.rows.all (conforms b) &&
  b.rows.all (fun x => b.rows.all (compatible x)) &&
  !(b.rows.any fun row => match row with
    | ("pending", [s,t]) | ("finished",[s,t]) | ("failedTask",[s,t]) =>
        R77B b s t
    | _ => false)

theorem keyLaw {b : Base} (ok : valid b = true) {k : String} {i : Nat}
    {x y : List Nat} (hk : k ∈ keyed) (hx : fact b k (i::x))
    (hy : fact b k (i::y)) : x = y := by
  simp only [valid,Bool.and_eq_true,List.all_eq_true] at ok
  have h := ok.1.2 _ hx _ hy
  simpa [compatible,hk] using h

theorem deployment {b : Base} (ok : valid b = true) : Routing.DeploymentKey b := by
  intro c d e hd he
  have eq := keyLaw ok (k:="inDeployment") (by decide) hd he
  simpa using eq

theorem descriptor {b : Base} (ok : valid b = true) : Routing.DescriptorKey b := by
  intro op s v p n s' v' p' n' h h'
  have eq := keyLaw ok (k:="descriptor") (by decide) h h'
  simpa using eq

theorem closedDecls {b : Base} (ok : valid b = true) : Binding.ClosedDecls b := by
  intro id scope h
  simp only [valid,Bool.and_eq_true,List.all_eq_true] at ok
  have r := ok.1.1.2 _ h
  simp only [conforms,Bool.and_eq_true,List.all_eq_true] at r
  exact List.contains_iff_mem.mp (r.2 id (by simp))

structure Patch where
  ids : List Nat
  remove : List Row
  insert : List Row

def applyPatch (b : Base) (d : Patch) : Base :=
  ⟨d.ids, (b.rows.filter fun r => !d.remove.contains r) ++ d.insert⟩

def dirty (d : Patch) := (d.remove ++ d.insert).map Prod.fst

theorem membership (b : Base) (d : Patch) (r : Row) :
    r ∈ (applyPatch b d).rows ↔ (r ∈ b.rows ∧ r ∉ d.remove) ∨ r ∈ d.insert := by
  simp [applyPatch]

theorem untouched (b : Base) (d : Patch) {k : String} (h : k ∉ dirty d) :
    scan b k = scan (applyPatch b d) k := by
  have gone (xs : List Nat) : (k,xs) ∉ d.remove := by
    intro hr
    exact h (List.mem_map.mpr ⟨(k,xs),List.mem_append_left _ hr,rfl⟩)
  have added (xs : List Nat) : (k,xs) ∉ d.insert := by
    intro hr
    exact h (List.mem_map.mpr ⟨(k,xs),List.mem_append_right _ hr,rfl⟩)
  funext xs
  apply Bool.eq_iff_iff.mpr
  simp [scan_ok,fact,membership,gone,added]

def footprint (ids : List Nat) : Question → List String
  | .atom a => deps a
  | .both p q | .either p q => footprint ids p ++ footprint ids q
  | .absent p => footprint ids p
  | .witness p => ids.flatMap fun i => footprint ids (p i)

theorem reuse (b : Base) (d : Patch) (q : Question) (dom : b.ids = d.ids)
    (clean : ∀ k ∈ footprint b.ids q, k ∉ dirty d) :
    answer b q = answer (applyPatch b d) q := by
  induction q with
  | atom a => exact support b _ dom a (fun k m => untouched b d (clean k m))
  | both p q hp hq | either p q hp hq =>
    have l := hp (fun k m => clean k (by simp [footprint,m]))
    have r := hq (fun k m => clean k (by simp [footprint,m]))
    simp only [answer,l,r]
  | absent p ih => simp only [answer,ih clean]
  | witness p ih =>
    apply Bool.eq_iff_iff.mpr
    have ed : (applyPatch b d).ids = b.ids := dom.symm
    simp only [answer,List.any_eq_true,ed]
    have eq (i : Nat) (m : i ∈ b.ids) :=
      ih i (fun k hk => clean k (List.mem_flatMap.mpr ⟨i,m,hk⟩))
    constructor
    · rintro ⟨i,m,h⟩
      exact ⟨i,m,(eq i m).symm.trans h⟩
    · rintro ⟨i,m,h⟩
      exact ⟨i,m,(eq i m).trans h⟩

-- A checked subscription is an executable cached answer plus erased proofs.
structure Snapshot (q : Question) where
  db : Base
  cached : Bool
  accepted : valid db = true
  accurate : cached = answer db q

def start (q : Question) (db : Base) : Option (Snapshot q) :=
  if h : valid db then some ⟨db,answer db q,h,rfl⟩ else none

variable {q : Question}

def update (s : Snapshot q) (d : Patch) : Snapshot q :=
  if ok : valid (applyPatch s.db d) then
    if hd : s.db.ids == d.ids && !(footprint s.db.ids q).any (dirty d).contains then
      have h := (by simpa only [Bool.and_eq_true] using hd : (s.db.ids == d.ids) = true ∧ (!(footprint s.db.ids q).any (dirty d).contains) = true)
      have clean : ∀ k ∈ footprint s.db.ids q, k ∉ dirty d := by
        intro k m hit
        exact (neg_ok _).mp h.2 (List.any_eq_true.mpr ⟨k,m,List.contains_iff_mem.mpr hit⟩)
      ⟨applyPatch s.db d,s.cached,ok,s.accurate.trans (reuse _ d q (eq_of_beq h.1) clean)⟩
    else ⟨applyPatch s.db d,answer (applyPatch s.db d) q,ok,rfl⟩
  else s

def commit (b : Base) (d : Patch) :=
  if valid (applyPatch b d) then applyPatch b d else b

theorem dbStep (s : Snapshot q) (d : Patch) :
    (update s d).db = commit s.db d := by
  unfold update commit
  by_cases h : valid (applyPatch s.db d) = true
  · rw [dif_pos h, if_pos h]
    split <;> rfl
  · rw [dif_neg h, if_neg h]

theorem reject (s : Snapshot q) (d : Patch) (h : valid (applyPatch s.db d) = false) :
    update s d = s := by simp [update,h]

theorem replayDB (s : Snapshot q) (ds : List Patch) :
    (ds.foldl update s).db = ds.foldl commit s.db := by
  induction ds generalizing s with
  | nil => rfl
  | cons d ds ih => simp only [List.foldl_cons,ih,dbStep]

theorem rebuild (s : Snapshot q) (ds : List Patch) :
    (ds.foldl update s).cached = answer (ds.foldl commit s.db) q := by
  rw [(ds.foldl update s).accurate,replayDB]

theorem endToEnd (s : Snapshot q) (ds : List Patch) :
    (ds.foldl update s).cached = true ↔ meaning (ds.foldl commit s.db) q := by
  rw [rebuild,sufficient]

end TriAI.System

namespace TriAI.System
open TriAI.E2E TriAI.Business

theorem bindingSafe {q : Question} (s : Snapshot q) {t r a b : Nat}
    (x : R10B s.db t r a = true) (y : R10B s.db t r b = true) : a = b :=
  Binding.unique (closedDecls s.accepted) x y

theorem routeSafe {q : Question} (s : Snapshot q) {c d a b : Nat}
    (ctx : fact s.db "inDeployment" [c,d]) (h : R33B s.db a b c = true) :
    Routing.Protocol s.db a b c d ∨ Routing.SharedByte s.db a b c :=
  Routing.sameContext (deployment s.accepted) (descriptor s.accepted) ctx h

theorem witnessOfReason {db : Base} {s obj d o r f : Nat}
    (yes : R62B db s obj d o r f = true) :
    ∃ e ∈ db.ids, fact db "quotedAt" [e,f] ∧
      reasonAttestationP db s d o r e 1 ∧
      ¬ ∃ ev ∈ db.ids, reasonAttestationP db s d o r ev 0 := by
  obtain ⟨e,he,_,_,_,_,_,state,pos,quote⟩ := (R62_correct ..).mp yes
  refine ⟨e,he,quote,pos,?_⟩
  rcases state.2 with impossible | good
  · rcases impossible.1 with eq | eq <;> contradiction
  · exact good.2

theorem chainExclusive {db : Base} {runId src dst obj : Nat}
    (yes : R81B db runId src dst obj = true) :
    R82B db runId src dst obj ≠ true := by
  intro h
  obtain ⟨_,_,_,_,_,_,_,_,_,_,_,no⟩ := (R82_correct ..).mp h
  exact no ((R81_correct ..).mp yes)

theorem migrationUnique {db : Base} {c u a b : Nat} (mb : b ∈ db.ids)
    (ha : R83B db c u a = true) (hb : R83B db c u b = true) : b = a := by
  apply Classical.byContradiction
  intro neq
  exact ((R83_correct ..).mp ha).2.2.1 ⟨b,mb,((R83_correct ..).mp hb).1,neq⟩

theorem transfer {q : Question} (s : Snapshot q) (ds : List Patch)
    (v : Base) (eq : ds.foldl commit s.db = v) :
    (ds.foldl update s).cached = answer v q := by rw [rebuild,eq]

-- Two different schedules can share a result whenever they commit the same base.
theorem scheduleIndependent {q : Question} (s : Snapshot q) (xs ys : List Patch)
    (eq : xs.foldl commit s.db = ys.foldl commit s.db) :
    (xs.foldl update s).cached = (ys.foldl update s).cached := by
  rw [rebuild,rebuild,eq]

def execute (db : Base) (q : Question) (ds : List Patch) : Option Bool :=
  (start q db).map fun s => (ds.foldl update s).cached

theorem fromInput (db : Base) (q : Question) (ds : List Patch) :
    execute db q ds = some true ↔ valid db = true ∧ meaning (ds.foldl commit db) q := by
  unfold execute start
  split
  · rename_i h
    rw [and_iff_right h]
    exact Option.some.injEq _ _ |>.to_iff |>.trans (endToEnd _ ds)
  · rename_i h
    simp [h]

-- Executable end-to-end regression: empty, insert, unrelated write,
-- rejected malformed write, deletion, and an active-domain change.
def demoDB : Base := ⟨[0,1],[("treeOf",[1,0])]⟩
def demoQ : Question := .atom (.R01 0 0 1)
def attach : Patch := ⟨[0,1],[],[("refAt",[0,0,0,1])]⟩
def dropRef : Patch := ⟨[0,1],attach.insert,[]⟩
def unrelated : Patch := ⟨[0,1],[],[("typeDecl",[0])]⟩
def malformed : Patch := ⟨[0,1],attach.insert,[("refAt",[0])]⟩
def expandDomain : Patch := ⟨[0,1,2],[],[]⟩

example : execute demoDB demoQ [] = some false := by decide
example : execute demoDB demoQ [attach] = some true := by decide
example : execute demoDB demoQ [attach,unrelated,malformed] = some true := by decide
example : execute demoDB demoQ [attach,expandDomain,dropRef] = some false := by decide

end TriAI.System
