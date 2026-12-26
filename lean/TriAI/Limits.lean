import Std

namespace TriAI.Limits

-- A toy ABI bridge. No assumption that a name uniquely selects an artifact.
structure Export where
  lib : Nat
  symbol : Nat
  abi : Nat
  implementation : Nat
  deriving DecidableEq

def bridge (exports : List Export) (lib sym abi : Nat) :=
  (exports.filter fun e => e.lib == lib && e.symbol == sym && e.abi == abi).map
    Export.implementation

theorem bridgeIff (xs : List Export) (l s a i : Nat) :
    i ∈ bridge xs l s a ↔
    ∃ e ∈ xs, ((e.lib = l ∧ e.symbol = s) ∧ e.abi = a) ∧ e.implementation = i := by
  simp [bridge, and_assoc]

def libs : List Export := [⟨0,7,8,10⟩,⟨1,7,8,11⟩,⟨0,7,4,12⟩]

theorem needLibrary : bridge libs 0 7 8 ≠ bridge libs 1 7 8 := by decide
theorem needABI : bridge libs 0 7 8 ≠ bridge libs 0 7 4 := by decide
theorem needSymbol : bridge libs 0 7 8 ≠ bridge libs 0 6 8 := by decide

def visible (start stop learned withdrawn valid known : Nat) : Prop :=
  start ≤ valid ∧ valid < stop ∧ learned ≤ known ∧ known < withdrawn

theorem needKnownTime : visible 0 10 2 9 4 5 ∧ ¬visible 0 10 6 9 4 5 := by
  unfold visible
  decide

-- Same current answer, changed answer after activating a hidden file.
def lookup (enabled body : Bool) := if enabled then some body else none

theorem currentInsufficient :
    lookup false true = lookup false false ∧ lookup true true ≠ lookup true false := by
  decide

-- n independent callers share one switch. Explicitly listing all changes needs
-- at least n output slots, independent of the storage format of the input.
def changed (n : Nat) (old new : Bool) : List Nat :=
  (List.range n).filter fun _ => old != new

theorem fanout (n : Nat) : (changed n false true).length = n := by
  simp [changed, List.filter_eq_self.mpr]

theorem noConstantOutputBound (bound : Nat) :
    ∃ n, bound < (changed n false true).length :=
  ⟨bound+1, by rw [fanout]; exact Nat.lt_succ_self _⟩

-- Candidate A stores both bits, B and C each store one.
def covers (a b c : Bool) :=
  ∀ x y x' y' : Bool, (a = true → (x,y) = (x',y')) →
    (b = true → x = x') → (c = true → y = y') → (x,y) = (x',y')

theorem coverIff (a b c : Bool) : covers a b c ↔ a = true ∨ (b = true ∧ c = true) := by
  constructor
  · intro h
    cases ha : a with
    | true => exact Or.inl rfl
    | false =>
      right
      constructor
      · cases hb : b with
        | true => rfl
        | false =>
          have bad := h true false false false (by simp [ha]) (by simp [hb]) (fun _ => rfl)
          contradiction
      · cases hc : c with
        | true => rfl
        | false =>
          have bad := h false true false false (by simp [ha]) (fun _ => rfl) (by simp [hc])
          contradiction
  · intro h x y x' y' p q r
    rcases h with e | ⟨e,f⟩
    · exact p e
    · exact Prod.ext (q e) (r f)

theorem cheaperPair : covers false true true ∧ covers true false false ∧
    (1 + 2 : Nat) < 5 := by
  simp [coverIff]

end TriAI.Limits
