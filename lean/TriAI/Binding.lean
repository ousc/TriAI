import TriAI.E2EA

/- Search is relative to the supplied lexical graph, role and coverage
   records. This file is about the restricted R09–R11 rules. A coverage
   certificate is an input, not a proof of a language frontend's correctness. -/
namespace TriAI.Binding
open TriAI.E2E

variable {db : Base} {t ref decl other : Nat}

-- Closure is needed only for declaration occurrences, not all tuple fields.
def ClosedDecls (db : Base) : Prop :=
  ∀ d scope, fact db "lexical" [d,scope,0] → d ∈ db.ids

theorem candidateInDomain (closed : ClosedDecls db) (h : R09P db t ref decl) :
    decl ∈ db.ids := by
  obtain ⟨_,_,scope,_,_,_,_,_,_,_,_,lex,_⟩ := h.1
  exact closed decl scope lex

-- A nearer *visible same-name* declaration suffices to disqualify the farther
-- one. Neither signature compatibility nor a unique winner is assumed.
theorem shadowed (dom : other ∈ db.ids) (raw : rawNameP db t ref other)
    (near : nearerP db t ref other decl) : R09B db t ref decl = false := by
  by_cases h : R09B db t ref decl = true
  · exact False.elim (((R09_correct ..).mp h).2 ⟨other,dom,raw,near⟩)
  · simpa using h

theorem boundCandidate (h : R10B db t ref decl = true) :
    R09B db t ref decl = true :=
  (R09_correct ..).mpr ((R10_correct ..).mp h).2.1.1

theorem missingCoverage (missing : ¬ fact db "completeScope" [t,ref]) :
    R10B db t ref decl = false := by
  by_cases h : R10B db t ref decl = true
  · exact False.elim (missing ((R10_correct ..).mp h).1)
  · simpa using h

theorem compatibleAt (h : R10B db t ref decl = true) {i typ : Nat}
    (hi : i ∈ db.ids) (ht : typ ∈ db.ids) (arg : fact db "expects" [ref,i,typ]) :
    fact db "parameterType" [decl,i,typ] := by
  apply Classical.byContradiction
  intro missing
  exact ((R10_correct ..).mp h).2.1.2.1 ⟨i,hi,typ,ht,arg,missing⟩

-- At a call with one known arity, a confirmed declaration has this arity.
-- No arity fact is required of a bare name reference.
theorem arityExact (h : R10B db t ref decl = true) {n : Nat} (hn : n ∈ db.ids)
    (recorded : fact db "callArity" [ref,n])
    (functional : ∀ m ∈ db.ids, fact db "callArity" [ref,m] → m = n) :
    fact db "formalArity" [decl,n] := by
  rcases ((R10_correct ..).mp h).2.1.2.2 with absent | ⟨m,hm,call,formal⟩
  · exact False.elim (absent ⟨n,hn,recorded⟩)
  · rw [functional m hm call] at formal
    exact formal

theorem singletonIff : R10B db t ref decl = true ↔
    fact db "completeScope" [t,ref] ∧ viableP db t ref decl ∧
      ∀ d ∈ db.ids, viableP db t ref d → d = decl := by
  rw [R10_correct]
  constructor
  · rintro ⟨covered,v,no⟩
    exact ⟨covered,v,fun d hd ok => Classical.byContradiction
      (fun ne => no ⟨d,hd,ok,ne⟩)⟩
  · rintro ⟨covered,v,unique⟩
    refine ⟨covered,v,?_⟩
    rintro ⟨d,hd,ok,ne⟩
    exact ne (unique d hd ok)

theorem uniqueOnDomain (dom : other ∈ db.ids) (h : R10B db t ref decl = true)
    (g : R10B db t ref other = true) : decl = other :=
  ((singletonIff.mp h).2.2 other dom (singletonIff.mp g).2.1).symm

theorem unique (closed : ClosedDecls db) (h : R10B db t ref decl = true)
    (g : R10B db t ref other = true) : decl = other :=
  uniqueOnDomain (candidateInDomain closed (singletonIff.mp g).2.1.1) h g

-- Two distinct viable declarations prohibit any confirmed answer, even if
-- the proposed answer itself happens to be outside the enumerated domain.
theorem ambiguous {a b : Nat} (ha : a ∈ db.ids) (hb : b ∈ db.ids) (ne : a ≠ b)
    (va : viableP db t ref a) (vb : viableP db t ref b) :
    R10B db t ref decl = false := by
  by_cases h : R10B db t ref decl = true
  · have one := (singletonIff.mp h).2.2
    exact False.elim (ne ((one a ha va).trans (one b hb vb).symm))
  · simpa using h

theorem usesIff : R11B db t decl ref = true ↔ R10P db t ref decl :=
  R10_correct db t ref decl

theorem disjointUses (closed : ClosedDecls db) (ne : decl ≠ other)
    (h : R11B db t decl ref = true) : R11B db t other ref = false := by
  by_cases g : R11B db t other ref = true
  · exact False.elim (ne (unique closed h g))
  · simpa using g

-- Reconstruct the forward relation from the reverse one, up to ordering
-- and repeated records. No second copy of the binding relation is needed.
theorem recoverForward (a b : Base) (target : Nat) :
    R11B a target = R11B b target ↔ R10B a target = R10B b target := by
  constructor
  · intro h
    funext r d
    exact congrFun (congrFun h d) r
  · intro h
    funext d r
    exact congrFun (congrFun h r) d

end TriAI.Binding
