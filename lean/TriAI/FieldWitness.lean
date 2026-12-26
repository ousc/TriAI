import TriAI.E2EA

/- Concrete countermodels for literal column deletion. Tables have the same
   vocabulary as E2EA. Numbers are scoped by their column role. The projections
   even retain row order, multiplicity and the full active domain. No other
   table, key, or external oracle is available to the proposed decoder. -/
namespace TriAI.FieldWitness
open TriAI.E2E

abbrev Image := List Nat × List (String × List Nat)

-- Zero-based offset; out-of-bounds deletion has no effect.
def project (table : String) (col : Nat) (db : Base) : Image :=
  (db.ids, db.rows.map fun (name,xs) =>
    (name, if name = table then xs.take col ++ xs.drop (col + 1) else xs))

-- A witness fixes the same query parameters on both sides. The two snapshots
-- have an identical image after deletion and opposite observable answers.
structure Witness (table : String) (col : Nat) (a b : Base)
    (query : Base → Bool) : Prop where
  same : project table col a = project table col b
  yes : query a = true
  no : query b = false

theorem noDecoder {table : String} {col : Nat} {a b : Base} {q : Base → Bool}
    (h : Witness table col a b q) :
    ¬ ∃ f : Image → Bool, ∀ db, f (project table col db) = q db := by
  rintro ⟨f, hf⟩
  have bad : true = false :=
    h.yes.symm.trans ((hf a).symm.trans
      ((congrArg f h.same).trans ((hf b).trans h.no)))
  contradiction

-- R01. Both revisions have trees, regardless of which one was selected.
def selected (workspace repo rev : Nat) : Base :=
  ⟨[0,1], [("refAt",[workspace,0,repo,rev]),
           ("treeOf",[0,0]), ("treeOf",[1,1])]⟩

theorem refWorkspace : Witness "refAt" 0 (selected 0 0 0) (selected 1 0 0)
    (fun db => R01B db 0 0 0) := by constructor <;> decide

theorem refRepo : Witness "refAt" 2 (selected 0 0 0) (selected 0 1 0)
    (fun db => R01B db 0 0 0) := by constructor <;> decide

theorem refRevision : Witness "refAt" 3 (selected 0 0 0) (selected 0 0 1)
    (fun db => R01B db 0 0 0) := by constructor <;> decide

-- R02. Keep the package origin and the selected revision unchanged.
def request (client : Nat) : Base :=
  ⟨[0,1,2], [("requires",[client,0,2]), ("packageRepo",[2,0]),
             ("picked",[0,0,0]), ("treeOf",[0,0]), ("refAt",[0,0,0,0])]⟩

theorem requestClient : Witness "requires" 0 (request 0) (request 1)
    (fun db => R02B db 0 0 2 0) := by constructor <;> decide

-- The two clients have distinct requests. Only one has a known selection.
def resolution (req : Nat) : Base :=
  ⟨[0,1,2], [("requires",[0,0,2]), ("requires",[1,1,2]),
             ("packageRepo",[2,0]), ("picked",[0,req,0]),
             ("treeOf",[0,0]), ("refAt",[0,0,0,0])]⟩

theorem pickedRequest : Witness "picked" 1 (resolution 0) (resolution 1)
    (fun db => R02B db 0 0 2 0) := by constructor <;> decide

-- R03. Both parent histories are acyclic.
def history (child parent : Nat) : Base :=
  ⟨[0,1,2], [("parentAt",[child,0,parent]), ("treeOf",[0,0]),
             ("treeOf",[1,0]), ("treeOf",[2,0])]⟩

theorem parentChild : Witness "parentAt" 0 (history 2 0) (history 1 0)
    (fun db => R03B db 2 0 0) := by constructor <;> decide

theorem parentRevision : Witness "parentAt" 2 (history 2 0) (history 2 1)
    (fun db => R03B db 2 0 0) := by constructor <;> decide

def content (blob : Nat) : Base :=
  ⟨[0,1,2], [("treeOf",[0,0]), ("fileIn",[0,0,0,blob]),
             ("byteSize",[0,1]), ("byteSize",[1,1])]⟩

theorem fileBlob : Witness "fileIn" 3 (content 0) (content 1)
    (fun db => R03B db 0 2 0) := by constructor <;> decide

-- R04. Two files share bytes at different paths. The half-open range [0,1)
-- is legal in either file, so no witness needs a malformed span.
def location (pos file : Nat) : Base :=
  ⟨[0,1], [("fileIn",[0,0,0,0]), ("fileIn",[0,1,1,0]),
           ("byteSize",[0,1]), ("rangeAt",[pos,file,0,1])]⟩

theorem positionId : Witness "rangeAt" 0 (location 0 0) (location 1 0)
    (fun db => R04B db 0 0) := by constructor <;> decide

theorem positionFile : Witness "rangeAt" 1 (location 0 0) (location 0 1)
    (fun db => R04B db 0 0) := by constructor <;> decide

-- R05. Only one configuration key, explicitly supplied on both sides.
def configured (required actual : Nat) : Base :=
  ⟨[0,1], [("targetUnit",[0,0]), ("validTarget",[0]), ("memberOf",[0,0]),
           ("buildPath",[0,0,0]), ("requiresFlag",[0,0,required]),
           ("optionAt",[0,0,actual])]⟩

theorem requiredFlagValue : Witness "requiresFlag" 2 (configured 0 0) (configured 1 0)
    (fun db => R05B db 0 0) := by constructor <;> decide

theorem suppliedFlagValue : Witness "optionAt" 2 (configured 0 0) (configured 0 1)
    (fun db => R05B db 0 0) := by constructor <;> decide

end TriAI.FieldWitness
