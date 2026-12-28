import TriAI.Composition

namespace TriAI.ListenerComposition
open TriAI.Composition

-- One Worker event type, callable listeners, no reentrancy or other writes.
-- Each event records the entire ordered batch of callback IDs.
abbrev Entry := Nat × Bool  -- true for a persistent listener
abbrev State := List Entry
def ids (s : State) := s.map Prod.fst
def keep (s : State) := s.filter Prod.snd
def dispatch : Rel State (List Nat) := compose (emit ids) (update keep)

theorem dispatch_iff (s t : State) (w : List (List Nat)) :
    dispatch s w t ↔ w = [ids s] ∧ t = keep s := by
  constructor
  · rintro ⟨_, _, _, ⟨rfl,rfl⟩, ⟨rfl,rfl⟩, rfl⟩
    exact ⟨rfl,rfl⟩
  · rintro ⟨rfl,rfl⟩
    exact ⟨s,[ids s],[],⟨rfl,rfl⟩,⟨rfl,rfl⟩,rfl⟩

theorem twice (s t : State) (w : List (List Nat)) :
    compose dispatch dispatch s w t ↔
      w = [ids s, ids (keep s)] ∧ t = keep (keep s) := by
  unfold compose
  simp only [dispatch_iff]
  constructor
  · rintro ⟨_, _, _, ⟨rfl,rfl⟩, ⟨rfl,rfl⟩, rfl⟩
    exact ⟨rfl,rfl⟩
  · rintro ⟨rfl,rfl⟩
    exact ⟨keep s,[ids s],[ids (keep s)],⟨rfl,rfl⟩,⟨rfl,rfl⟩,rfl⟩

-- Model the successful AddListenerInner branch. Duplicate IDs retain the first mode.
def add (s : State) (x : Entry) : State :=
  if x.1 ∈ ids s then s else s ++ [x]

theorem first_mode (s : State) (i : Nat) (a b : Bool) :
    add (add s (i,a)) (i,b) = add s (i,a) := by
  simp only [add]
  split <;> simp_all [ids]

theorem add_unique (s : State) (x : Entry) (h : (ids s).Nodup) :
    (ids (add s x)).Nodup := by
  unfold add
  split
  · exact h
  · rename_i fresh
    rw [ids, List.map_append, List.map_singleton, List.Nodup, List.pairwise_append]
    refine ⟨h, by simp, ?_⟩
    intro a ha b hb
    obtain rfl := List.mem_singleton.mp hb
    exact fun e => fresh (e ▸ ha)

theorem unique_id {s : State} (h : (ids s).Nodup) {x y : Entry}
    (hx : x ∈ s) (hy : y ∈ s) (eq : x.1 = y.1) : x = y := by
  induction s with
  | nil => contradiction
  | cons z zs ih =>
    obtain ⟨fresh, tail⟩ := List.nodup_cons.mp h
    rcases List.mem_cons.mp hx with rfl | ax <;> rcases List.mem_cons.mp hy with rfl | ay
    · rfl
    · exact False.elim (fresh (List.mem_map.mpr ⟨y, ay, eq.symm⟩))
    · exact False.elim (fresh (List.mem_map.mpr ⟨x, ax, eq⟩))
    · exact ih tail ax ay

def decode (first second : List Nat) : State :=
  first.map fun i => (i, decide (i ∈ second))

theorem recover (s : State) (h : (ids s).Nodup) :
    decode (ids s) (ids (keep s)) = s := by
  unfold decode
  unfold ids at *
  rw [List.map_map]
  conv => rhs; rw [← List.map_id s]
  apply List.map_congr_left
  intro x hx
  simp only [Function.comp_apply, id_eq, Prod.mk.injEq, true_and]
  refine Prod.ext rfl ?_
  apply Bool.eq_iff_iff.mpr
  simp only [decide_eq_true_eq, keep, List.mem_map, List.mem_filter]
  constructor
  · rintro ⟨y, ⟨hy, hp⟩, he⟩
    exact unique_id h hy hx he ▸ hp
  · intro hp
    exact ⟨x, ⟨hx, hp⟩, rfl⟩

theorem distinguish (s t u v : State) (w : List (List Nat))
    (hs : (ids s).Nodup) (ht : (ids t).Nodup)
    (a : compose dispatch dispatch s w u) (b : compose dispatch dispatch t w v) :
    s = t := by
  have eq := ((twice _ _ _).mp a).1.symm.trans ((twice _ _ _).mp b).1
  simp only [List.cons.injEq] at eq
  exact (recover _ hs).symm.trans (by rw [eq.1, eq.2.1, recover t ht])

end TriAI.ListenerComposition
