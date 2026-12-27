import TriAI.System

/- The CI adapter appends validated data literals and a main function to
   this file in a temporary directory. No external answers enter this code. -/
open TriAI.Business TriAI.System TriAI.E2E

private def tuples (ids : List Nat) : Nat → List (List Nat)
  | 0 => [[]]
  | n + 1 =>
    let tails := tuples ids n
    ids.flatMap fun x => tails.map fun xs => x :: xs

private def renderRow (xs : List Nat) : String :=
  "[" ++ String.intercalate "," (xs.map toString) ++ "]"

private def collectOracle (digest : String) (db : Base) (query : Atom)
    (arity : Nat) (matchesRow : List Nat → Bool) : IO Unit := do
  match execute db (.atom query) [] with
  | none => IO.println (digest ++ " INVALID_BASE")
  | some value =>
    let rows := (tuples db.ids arity).filter matchesRow
    IO.println (digest ++ " " ++ toString value ++ " [" ++
      String.intercalate "," (rows.map renderRow) ++ "]")
