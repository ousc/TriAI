import TriAI.E2ED

/- Standalone audit of three local rewrites. These concern query answers,
   not provenance, branch history, or reconstructing a release package. -/
namespace TriAI.Projection
open TriAI.E2E

def selected (db : Base) (w repo rev : Nat) :=
  ∃ b ∈ db.ids, fact db "refAt" [w,b,repo,rev]

theorem branchProjection (db : Base) (w repo rev : Nat) :
    R01B db w repo rev = true ↔
    selected db w repo rev ∧ ∃ t ∈ db.ids, fact db "treeOf" [rev,t] := by
  rw [R01_correct]
  constructor
  · rintro ⟨b,hb,t,ht,h,k⟩
    exact ⟨⟨b,hb,h⟩,t,ht,k⟩
  · rintro ⟨⟨b,hb,h⟩,t,ht,k⟩
    exact ⟨b,hb,t,ht,h,k⟩

def present (db : Base) (v : Nat) :=
  ∃ x ∈ db.ids, fact db "manifestAt" [v,x]

theorem manifestProjection (db : Base) (c a b : Nat) :
    R48B db c a b = true ↔ fact db "baseline" [c,a] ∧
    fact db "proposed" [c,b] ∧ present db a ∧ present db b := by
  rw [R48_correct]
  constructor
  · rintro ⟨x,hx,y,hy,h,k,m,n⟩
    exact ⟨h,k,⟨x,hx,m⟩,y,hy,n⟩
  · rintro ⟨h,k,⟨x,hx,m⟩,y,hy,n⟩
    exact ⟨x,hx,y,hy,h,k,m,n⟩

-- Derive both representations from the same immutable byte archive.
abbrev Archive := List (Nat × List UInt8)

def sizes (a : Archive) :=
  a.map fun p => ("byteSize", [p.1,p.2.length])

theorem lengthView (a : Archive) (ids : List Nat) (rows : List (String × List Nat))
    (clean : ∀ b n, ("byteSize",[b,n]) ∉ rows) (file pos : Nat) :
    R04B ⟨ids, rows ++ sizes a⟩ file pos = true ↔
    ∃ t ∈ ids, ∃ p ∈ ids, ∃ b ∈ ids, ∃ bytes : List UInt8,
      (b,bytes) ∈ a ∧ bytes.length ∈ ids ∧
      ∃ l ∈ ids, ∃ h ∈ ids, ("fileIn",[t,file,p,b]) ∈ rows ∧
        ("rangeAt",[pos,file,l,h]) ∈ rows ∧ l ≤ h ∧ h ≤ bytes.length := by
  rw [R04_correct]
  simp [R04P, fact, sizes, clean]
  constructor
  · rintro ⟨t,ht,p,hp,b,hb,n,hn,l,hl,h,hh,f,⟨_,bs,mem,rfl,rfl⟩,r,u,v⟩
    exact ⟨t,ht,p,hp,_,hb,bs,mem,hn,l,hl,h,hh,f,r,u,v⟩
  · rintro ⟨t,ht,p,hp,b,hb,bs,mem,hn,l,hl,h,hh,f,r,u,v⟩
    exact ⟨t,ht,p,hp,b,hb,_,hn,l,hl,h,hh,f,⟨b,bs,mem,rfl,rfl⟩,r,u,v⟩
end TriAI.Projection
#print axioms TriAI.Projection.branchProjection
#print axioms TriAI.Projection.manifestProjection
#print axioms TriAI.Projection.lengthView
