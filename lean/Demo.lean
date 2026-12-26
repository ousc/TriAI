import TriAI.System
open TriAI.System
def main : IO Unit := do
  for ds in [[],[attach],[attach,unrelated],[attach,malformed],[attach,expandDomain,dropRef]] do
    IO.println (repr (execute demoDB demoQ ds))
  IO.println (repr (execute ⟨[],[]⟩ demoQ []))
