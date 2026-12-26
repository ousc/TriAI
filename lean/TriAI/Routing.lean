import TriAI.E2EC

namespace TriAI.Routing

open TriAI.E2E

/- Independent safety consequences of a positive R33 answer. A context belongs
   to a single deployment, and an operation ID denotes one versioned descriptor.
   Neither condition follows from storing arbitrary untyped tuples. -/
def DeploymentKey (b : Base) :=
  ∀ c d e, fact b "inDeployment" [c,d] → fact b "inDeployment" [c,e] → d = e

def DescriptorKey (b : Base) :=
  ∀ op s v p n s' v' p' n', fact b "descriptor" [op,s,v,p,n] →
    fact b "descriptor" [op,s',v',p',n'] → s = s' ∧ v = v' ∧ p = p' ∧ n = n'

def Protocol (b : Base) (src dst ctx dep : Nat) :=
  ∃ op gate s v p n,
    fact b "route" [dep,op,src,dst,gate] ∧ fact b "gateValue" [gate,ctx,1] ∧
    fact b "emits" [src,ctx] ∧ fact b "accepts" [dst,ctx] ∧
    fact b "descriptor" [op,s,v,p,n] ∧ fact b "endpointSpec" [src,s,v,p,n] ∧
    fact b "endpointSpec" [dst,s,v,p,n]

def SharedByte (b : Base) (src dst ctx : Nat) :=
  ∃ obj gen l h p q addr,
    fact b "regionOwner" [ctx,obj,gen] ∧
    fact b "writeRegion" [src,obj,gen,l,h,ctx] ∧
    fact b "readRegion" [dst,obj,gen,p,q,ctx] ∧
    l ≤ addr ∧ addr < h ∧ p ≤ addr ∧ addr < q

theorem overlap (l h p q : Nat) :
    (l < h ∧ p < q ∧ l < q ∧ p < h) ↔
      ∃ addr, l ≤ addr ∧ addr < h ∧ p ≤ addr ∧ addr < q := by
  constructor
  · intro h1
    exact ⟨max l p, by omega⟩
  · rintro ⟨addr,ha⟩
    omega

theorem adjacentExcluded (l h q : Nat) :
    ¬ ∃ addr, l ≤ addr ∧ addr < h ∧ h ≤ addr ∧ addr < q := by
  rintro ⟨addr,ha⟩
  omega

variable {db : Base} {src dst ctx dep : Nat}

theorem necessary (desc : DescriptorKey db) (ok : R33B db src dst ctx = true) :
    ∃ d ∈ db.ids, fact db "inDeployment" [ctx,d] ∧
      (Protocol db src dst ctx d ∨ SharedByte db src dst ctx) := by
  rcases (R33_correct db src dst ctx).mp ok with
    ⟨op,_,d,hd,g,_,sender,receiver,em,deploy,route,gate,acc⟩ |
    ⟨o,_,gen,_,l,_,h,_,p,_,q,_,⟨d,hd,deploy⟩,w,owner,r,ov⟩
  · obtain ⟨_,s,_,v,_,p,_,n,_,spec,left⟩ := sender
    obtain ⟨_,s',_,v',_,p',_,n',_,spec',right⟩ := receiver
    obtain ⟨rfl,rfl,rfl,rfl⟩ := desc _ _ _ _ _ _ _ _ _ spec spec'
    exact ⟨d,hd,deploy,.inl ⟨op,g,s,v,p,n,route,gate,em,acc,spec,left,right⟩⟩
  · obtain ⟨addr,hit⟩ := (overlap l h p q).mp ov
    exact ⟨d,hd,deploy,.inr ⟨o,gen,l,h,p,q,addr,owner,w,r,hit⟩⟩

theorem sameContext (key : DeploymentKey db) (desc : DescriptorKey db)
    (active : fact db "inDeployment" [ctx,dep]) (ok : R33B db src dst ctx = true) :
    Protocol db src dst ctx dep ∨ SharedByte db src dst ctx := by
  obtain ⟨d,_,h,alt⟩ := necessary desc ok
  exact key ctx d dep h active ▸ alt

-- A deployment mismatch rules out the protocol branch, but there could
-- still be a genuine memory witness. Keep that disjunction explicit.
theorem wrongDeployment (key : DeploymentKey db) (desc : DescriptorKey db)
    (active : fact db "inDeployment" [ctx,dep])
    (other : ∀ d op gate, fact db "route" [d,op,src,dst,gate] → d ≠ dep)
    (ok : R33B db src dst ctx = true) : SharedByte db src dst ctx := by
  rcases sameContext key desc active ok with ⟨op,g,_,_,_,_,route,_⟩ | mem
  · exact False.elim (other _ _ _ route rfl)
  · exact mem

theorem resourceScoped (key : DeploymentKey db) (desc : DescriptorKey db)
    (active : fact db "inDeployment" [ctx,dep])
    (noRoute : ¬ Protocol db src dst ctx dep)
    (ok : R33B db src dst ctx = true) :
    ∃ obj gen l h p q, fact db "writeRegion" [src,obj,gen,l,h,ctx] ∧
      fact db "readRegion" [dst,obj,gen,p,q,ctx] ∧ fact db "regionOwner" [ctx,obj,gen] ∧
      (∀ other, fact db "inDeployment" [ctx,other] → other = dep) ∧ l < q ∧ p < h := by
  obtain ⟨o,g,l,h,p,q,addr,owner,w,r,hit⟩ := (sameContext key desc active ok).resolve_left noRoute
  exact ⟨o,g,l,h,p,q,w,r,owner,fun _ hdep => key _ _ _ hdep active,by omega⟩

theorem wrongResourceContext (key : DeploymentKey db) (desc : DescriptorKey db)
    (active : fact db "inDeployment" [ctx,dep])
    (other : ∀ o g p q c, fact db "readRegion" [dst,o,g,p,q,c] →
      ∃ d, fact db "inDeployment" [c,d] ∧ d ≠ dep)
    (ok : R33B db src dst ctx = true) : Protocol db src dst ctx dep := by
  rcases sameContext key desc active ok with protocol | ⟨_,_,_,_,_,_,_,_,_,r,_⟩
  · exact protocol
  · obtain ⟨d,hd,ne⟩ := other _ _ _ _ _ r
    exact False.elim (ne (key _ _ _ hd active))

end TriAI.Routing
