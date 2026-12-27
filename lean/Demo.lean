import TriAI.System
import TriAI.Review
open TriAI.System TriAI.E2E

private def checkCase (name : String) (rows : List Row) (r68 r69 r61 : Bool) : IO Unit := do
  let db : Base := ⟨[0,1,2,3], rows⟩
  unless execute db (.atom (.R68 0 0 0)) [] == some r68 &&
      execute db (.atom (.R69 0 0 0)) [] == some r69 &&
      execute db (.atom (.R61 0 0 0 0)) [] == some r61 do
    throw (IO.userError s!"Review regression: {name}")

-- Core projections only. Source authenticity and approval logs belong to
-- package validation. A withdrawal keeps the original snapshot unchanged.
private def reviewCases : IO Unit := do
  let doc : List Row := [("rangeAtDoc",[0,0]), ("releaseNo",[0,0]), ("docRange",[0,1,2])]
  let current := doc ++ [("docRange",[0,0,1])]
  let coverageRow : Row := ("completeCandidates",[0,0,0])
  let firstItem : List Row := [("taskInput",[0,0]), ("candidateItem",[0,0,0]),
    ("candidateAt",[0,0,0,0]), ("rejected",[0,0])]
  let secondItem : List Row := [("taskInput",[1,0]), ("candidateItem",[1,1,0]),
    ("candidateAt",[0,0,0,1])]
  let active : List Row := [("published",[0,1]), ("tagAt",[1,0]), ("category",[0,0])]
  let reviewRows := current ++ [coverageRow] ++ firstItem
  let withdraw := reviewRows ++ [("candidateAt",[1,0,0,0]), ("published",[1,0])]
  checkCase "empty" (current ++ [coverageRow]) false false false
  checkCase "direct rejection" reviewRows true true false
  checkCase "another task pending" (reviewRows ++ secondItem) true false false
  checkCase "withdrawn" withdraw true true false
  checkCase "withdrawn with pending alternative" (withdraw ++ secondItem) true false false
  checkCase "other item published" (withdraw ++ secondItem ++ active) true false true
  checkCase "all explicitly rejected" (withdraw ++ secondItem ++ [("rejected",[0,1])]) true true false
  checkCase "coverage missing" (current ++ firstItem) true false false
  checkCase "expired document" (doc ++ [coverageRow, ("taskInput",[0,0]),
    ("candidateItem",[0,0,0]), ("candidateAt",[0,0,0,0]), ("published",[0,0]),
    ("tagAt",[0,0]), ("category",[0,0])]) false false false
  checkCase "other fragment" (reviewRows ++ [("taskInput",[1,1]), ("candidateItem",[1,1,0]),
    ("candidateAt",[0,1,0,1])] ++ active) true true false
  checkCase "other snapshot" (reviewRows ++ [("taskInput",[1,0]), ("candidateItem",[1,1,0]),
    ("candidateAt",[1,0,0,1]), ("published",[1,1])]) true true false
  checkCase "other claim" (reviewRows ++ [("taskInput",[1,0]), ("candidateItem",[1,1,1]),
    ("candidateAt",[0,0,1,1])] ++ active) true true false
  let db : Base := ⟨[0,1,2,3], reviewRows⟩
  let pending : Patch := ⟨db.ids, [], secondItem⟩
  let rejectPatch : Patch := ⟨db.ids, [], [("rejected",[0,1])]⟩
  let reopen : Patch := ⟨db.ids, [coverageRow], []⟩
  let restore : Patch := ⟨db.ids, [], [coverageRow]⟩
  let revoke : Patch := ⟨db.ids, [("rejected",[0,1])], []⟩
  let elsewhere : Patch := ⟨db.ids, [], [("taskInput",[1,0]),
    ("candidateItem",[1,1,0]), ("candidateAt",[1,0,0,1]), ("published",[1,1])]⟩
  let publish : Patch := ⟨db.ids, [("rejected",[0,0])], [("published",[0,0])]⟩
  let q : TriAI.Business.Question := .atom (.R69 0 0 0)
  unless execute db q [elsewhere] == some true &&
      execute db q [pending] == some false &&
      execute db q [pending,rejectPatch] == some true &&
      execute db q [pending,rejectPatch,reopen] == some false &&
      execute db q [pending,rejectPatch,reopen,restore] == some true &&
      execute db q [pending,rejectPatch,reopen,restore,revoke] == some false &&
      execute db q [publish] == some false &&
      execute db (.atom (.R68 0 0 0)) [publish] == some false do
    throw (IO.userError "Review regression: cached R69 after membership or coverage change")

def main : IO Unit := do
  reviewCases
  for ds in [[],[attach],[attach,unrelated],[attach,malformed],[attach,expandDomain,dropRef]] do
    IO.println (repr (execute demoDB demoQ ds))
  IO.println (repr (execute ⟨[],[]⟩ demoQ []))
