import Std

/- Finite joint type constraints (R17). Values outside the variable domain
   are canonical padding. They are never reported as inferred types.
   Neither the variables nor the type codes need to be duplicate-free.
   Assignment enumeration is an executable reference semantics, not a
   suggested production solver. -/
namespace TriAI.Constraints

abbrev Assignment := Nat → Nat

def Permitted (vars types : List Nat) (a : Assignment) : Prop :=
  (∀ i ∈ vars, a i ∈ types) ∧ ∀ i, i ∉ vars → a i = 0

def write (a : Assignment) (v t : Nat) : Assignment :=
  fun i => if i = v then t else a i

def enumerate (types : List Nat) : List Nat → List Assignment
  | [] => [fun _ => 0]
  | v :: vs =>
    (enumerate types vs).flatMap fun a => types.map fun t => write a v t

theorem enumerate_iff (vars types : List Nat) (a : Assignment) :
    a ∈ enumerate types vars ↔ Permitted vars types a := by
  induction vars generalizing a with
  | nil =>
    simp only [enumerate, List.mem_singleton]
    constructor
    · rintro rfl
      exact ⟨(fun _ h => by cases h), fun _ _ => rfl⟩
    · intro h
      exact funext fun i => h.2 i (by simp)
  | cons v vs ih =>
    simp only [enumerate, List.mem_flatMap, List.mem_map]
    constructor
    · rintro ⟨b,hb,t,ht,rfl⟩
      have valid := (ih b).mp hb
      constructor
      · intro i hi
        by_cases e : i = v
        · simpa [write, e] using ht
        · have imem : i ∈ vs := (List.mem_cons.mp hi).resolve_left e
          simpa [write, e] using valid.1 i imem
      · intro i hi
        have e : i ≠ v := fun h => hi (List.mem_cons.mpr (.inl h))
        have imiss : i ∉ vs := fun h => hi (List.mem_cons.mpr (.inr h))
        simpa [write, e] using valid.2 i imiss
    · intro valid
      let b : Assignment := fun i => if i ∈ vs then a i else 0
      have hb : Permitted vs types b := by
        constructor
        · intro i hi
          simpa [b, hi] using valid.1 i (List.mem_cons.mpr (.inr hi))
        · intro i hi
          simp [b, hi]
      refine ⟨b, (ih b).mpr hb, a v, valid.1 v (by simp), ?_⟩
      funext i
      by_cases e : i = v
      · simp [write, e]
      · by_cases m : i ∈ vs
        · simp [write, b, e, m]
        · have z := valid.2 i (by simp [e, m])
          simp [write, b, e, m, z]

def solutions (vars types : List Nat) (test : Assignment → Bool) :=
  (enumerate types vars).filter test

theorem solutions_iff (vars types : List Nat) (test : Assignment → Bool)
    (sat : Assignment → Prop) (h : ∀ a, test a = true ↔ sat a) (a : Assignment) :
    a ∈ solutions vars types test ↔ Permitted vars types a ∧ sat a := by
  simp only [solutions, List.mem_filter, enumerate_iff, h]

def hasType (vars types : List Nat) (test : Assignment → Bool) (v t : Nat) : Bool :=
  vars.contains v && (solutions vars types test).any (fun a => a v == t)

theorem hasType_iff (vars types : List Nat) (test : Assignment → Bool)
    (sat : Assignment → Prop) (h : ∀ a, test a = true ↔ sat a) (v t : Nat) :
    hasType vars types test v t = true ↔
    v ∈ vars ∧ ∃ a, Permitted vars types a ∧ sat a ∧ a v = t := by
  simp only [hasType, Bool.and_eq_true, List.contains_iff_mem, List.any_eq_true,
    solutions_iff vars types test sat h, beq_iff_eq, and_assoc]

-- The type of variable 3 is constrained indirectly via variable 1.
example : hasType [1,3] [4,7] (fun a => a 1 == 4 && a 1 == a 3) 3 4 = true := by decide
example : hasType [1,3] [4,7] (fun a => a 1 == 4 && a 1 == a 3) 3 7 = false := by decide
example : hasType [1] [0] (fun _ => true) 2 0 = false := by decide
example : hasType [1,1] [] (fun _ => true) 1 0 = false := by decide

end TriAI.Constraints
