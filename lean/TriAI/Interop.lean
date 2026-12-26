import TriAI.E2EC

namespace TriAI.Interop
open TriAI.E2E

/- R31 at the extraction boundary. A bridge is an ABI-compatible candidate,
   not proof that execution reached the implementation. The model assumes
   version-qualified IDs with all information needed for symbol resolution. -/
structure Signature where
  symbol : Nat
  abi : Nat
  arguments : Nat
  result : Nat

structure NativeView where
  requiresSig : Nat → Signature → Prop
  loader : Nat → Nat → Nat → Prop
  provides : Nat → Signature → Prop
  origin : Nat → Nat → Nat → Prop

def Candidate (w : NativeView) (process decl impl : Nat) : Prop :=
  ∃ (lib : Nat) (sig : Signature), w.loader process decl lib ∧
    w.requiresSig decl sig ∧ w.provides lib sig ∧ w.origin lib sig.symbol impl

-- Each contract concerns a single kind of base record.
structure Faithful (b : Base) (w : NativeView) : Prop where
  req : ∀ d s a p r, fact b "foreignSig" [d,s,a,p,r] → w.requiresSig d ⟨s,a,p,r⟩
  load : ∀ i d l, fact b "loaded" [i,d,l] → w.loader i d l
  exp : ∀ l s a p r, fact b "exportSig" [l,s,a,p,r] → w.provides l ⟨s,a,p,r⟩
  dbg : ∀ l s m, fact b "debugOrigin" [l,s,m] → w.origin l s m

structure Covered (b : Base) (w : NativeView) : Prop where
  req : ∀ d sig, w.requiresSig d sig →
    sig.symbol ∈ b.ids ∧ sig.abi ∈ b.ids ∧ sig.arguments ∈ b.ids ∧ sig.result ∈ b.ids ∧
    fact b "foreignSig" [d,sig.symbol,sig.abi,sig.arguments,sig.result]
  load : ∀ i d l, w.loader i d l → l ∈ b.ids ∧ fact b "loaded" [i,d,l]
  exp : ∀ l sig, w.provides l sig →
    fact b "exportSig" [l,sig.symbol,sig.abi,sig.arguments,sig.result]
  dbg : ∀ l s m, w.origin l s m → fact b "debugOrigin" [l,s,m]

variable {db : Base} {w : NativeView} {i d m : Nat}

theorem nativeSound (h : Faithful db w) (ok : R31B db i d m = true) :
    Candidate w i d m := by
  obtain ⟨l,_,s,_,a,_,p,_,r,_,req,load,exp,dbg⟩ := (R31_correct db i d m).mp ok
  exact ⟨l, ⟨s,a,p,r⟩, h.load _ _ _ load, h.req _ _ _ _ _ req, h.exp _ _ _ _ _ exp,
    h.dbg _ _ _ dbg⟩

theorem nativeComplete (h : Covered db w) (ok : Candidate w i d m) :
    R31B db i d m = true := by
  obtain ⟨l,sig,load,req,exp,dbg⟩ := ok
  obtain ⟨hl,fl⟩ := h.load _ _ _ load
  obtain ⟨hs,ha,hp,hr,fr⟩ := h.req _ _ req
  exact (R31_correct db i d m).mpr ⟨l,hl,sig.symbol,hs,sig.abi,ha,sig.arguments,hp,
    sig.result,hr,fr,fl,h.exp _ _ exp,h.dbg _ _ _ dbg⟩

theorem nativeAdequacy (hs : Faithful db w) (hc : Covered db w) :
    R31B db i d m = true ↔ Candidate w i d m :=
  ⟨nativeSound hs, nativeComplete hc⟩

-- Zero-based column deletion. The active domain and every other tuple survive.
def project (key : String) (col : Nat) (b : Base) : List Nat × List (String × List Nat) :=
  (b.ids,b.rows.map fun (k,xs) => (k,if k == key then xs.eraseIdx col else xs))

def ffi (abi : Nat) : Base :=
  ⟨[0,1], [("foreignSig",[0,1,0,1,0]), ("loaded",[1,0,0]),
    ("exportSig",[0,1,abi,1,0]), ("debugOrigin",[0,1,0])]⟩

def service (version : Nat) : Base :=
  ⟨[0,1], [("annotation",[0,0]), ("protocolTag",[0,1,1]),
    ("descriptor",[1,1,0,1,0]), ("endpointSpec",[0,1,0,1,version])]⟩

def buffer (generation : Nat) : Base :=
  ⟨[0,1], [("inDeployment",[0,0]), ("regionOwner",[0,0,0]), ("regionOwner",[0,0,1]),
    ("writeRegion",[0,0,0,0,1,0]), ("readRegion",[1,0,generation,0,1,0])]⟩

def routing (deploy : Nat) : Base :=
  ⟨[0,1], [("annotation",[0,0]), ("annotation",[1,1]),
    ("protocolTag",[0,0,0]), ("protocolTag",[1,0,1]),
    ("descriptor",[0,0,0,0,0]), ("endpointSpec",[0,0,0,0,0]),
    ("endpointSpec",[1,0,0,0,0]), ("emits",[0,0]), ("accepts",[1,0]),
    ("inDeployment",[0,deploy]), ("route",[0,0,0,1,0]), ("gateValue",[0,0,1])]⟩

def events (parentId : Nat) : Base :=
  ⟨[0,1,2], [("eventRow",[0,0,0,1,1]), ("eventRow",[0,1,0,0,0]),
    ("eventRow",[0,2,1,0,0]), ("parentInput",[0,1,0,parentId])]⟩

def consumer (target : Nat) : Base :=
  ⟨[0,1], [("recordBody",[0,0]), ("fieldSlot",[0,1,0]),
    ("inDeployment",[1,0]), ("regionOwner",[1,0,0]), ("writeRegion",[0,0,0,0,1,1]), ("readRegion",[1,0,0,0,1,1]),
    ("sendsField",[0,0,0]), ("fieldMapping",[0,1,0,target]), ("readsField",[1,1])]⟩

set_option maxRecDepth 8192
set_option maxHeartbeats 3000000

theorem R31_abiWitness :
    project "exportSig" 2 (ffi 0) = project "exportSig" 2 (ffi 1) ∧
    R31B (ffi 0) 1 0 0 = true ∧ R31B (ffi 1) 1 0 0 = false := by decide

theorem R32_versionWitness :
    project "endpointSpec" 4 (service 0) = project "endpointSpec" 4 (service 1) ∧
    R32B (service 0) 0 1 1 = true ∧ R32B (service 1) 0 1 1 = false := by decide

theorem R33_generationWitness :
    project "readRegion" 2 (buffer 0) = project "readRegion" 2 (buffer 1) ∧
    R33B (buffer 0) 0 1 0 = true ∧ R33B (buffer 1) 0 1 0 = false := by decide

theorem R33_deploymentWitness :
    project "inDeployment" 1 (routing 0) = project "inDeployment" 1 (routing 1) ∧
    R33B (routing 0) 0 1 0 = true ∧ R33B (routing 1) 0 1 0 = false := by decide

theorem R34_parentWitness :
    project "parentInput" 3 (events 1) = project "parentInput" 3 (events 2) ∧
    R34B (events 1) 0 1 1 = true ∧ R34B (events 2) 0 1 1 = false := by decide

theorem R35_mappingWitness :
    project "fieldMapping" 3 (consumer 1) = project "fieldMapping" 3 (consumer 0) ∧
    R35B (consumer 1) 0 1 = true ∧ R35B (consumer 0) 0 1 = false := by decide

end TriAI.Interop
