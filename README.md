<p align="center">
  <a href="spec/README.md"><img src="assets/triai.svg" alt="TriAI — Even prophets need honey." width="100%"></a>
</p>

<h1 align="center">TriAI</h1>

<p align="center">
  A versioned knowledge base for code, documents, and design decisions<br>
  Trace a call, check a change, or read the evidence behind a decision. Offline.
</p>

<p align="center">
  <a href="spec/README.md">Specification</a> &ensp;·&ensp;
  <a href="spec/storage.md">Storage</a> &ensp;·&ensp;
  <a href="spec/field-audit.md">Field audit</a> &ensp;·&ensp;
  <a href="lean/README.md">Lean proofs</a> &ensp;·&ensp;
  <a href="README.zh-CN.md">简体中文</a>
</p>

```lean
import TriAI.System
open TriAI.System

-- Does workspace 0 select revision 1 of repository 0?
#eval execute demoDB demoQ []                            -- some false
#eval execute demoDB demoQ [attach]                      -- some true
#eval execute demoDB demoQ [attach, malformed]           -- some true
#eval execute demoDB demoQ [attach, dropRef]             -- some false
```

The first update attaches a branch reference. The next example tries to remove it and insert a malformed replacement in one batch. The whole batch fails, so readers still see the reference. A valid removal changes the answer.

## Why TriAI?

- **Follow a call across repositories.** Start from the revision selected for a particular workspace. Follow the declaration, possible dispatch targets, and protocol bindings. Check which path a recorded run actually took.
- **Ask why an API looks this way.** Follow a symbol to a decision, the chosen option, and the passage that explains it. Review conflicting evidence alongside the original text.
- **Review a change in context.** Compare two pinned releases. Find affected callers and documentation links, including cases where a declaration split and a caller needs a migration decision.
- **Replay a release offline.** Keep source bytes, documents, build inputs, and reviewed Agent outputs together. A historical query never regenerates an answer by asking a model again.

## Try the reference model

The repository contains the v1 design and an executable Lean model. The production indexer and database service are outside this release. With Git and Lean 4.19.0 installed, run the example from a checkout.

```sh
cd lean
lake build
lake env lean --run Demo.lean
```

The demo prints six results. The last one, `none`, means the initial database failed validation. A valid database can return `some false` when a tuple is absent.

## What has been checked?

[System.fromInput](lean/TriAI/System.lean) connects initialization, an arbitrary finite update sequence, and the final query. [System.rebuild](lean/TriAI/System.lean) proves the cached answer agrees with recomputation from the committed facts. Each of the [85 relations](spec/relations.md) has a query equivalence proof and a proof of which inputs suffice for reuse.

The proofs start with supplied facts. They do not establish the fidelity of a language adapter, the truth of an extracted claim, or the durability of a storage engine. The [release protocol](spec/protocol.md) defines acceptance tests for implementations. The linked technical specifications are in Chinese.

```sh
# From lean/
bash check.sh
lake env lean -DwarningAsError=true Projection.lean
```

## Why the honey?

In the *Homeric Hymn to Hermes*, Apollo describes three winged sisters on Parnassus. Fed honey, they speak the truth. The hymn leaves them unnamed. They may be the Thriai, the inspiration for our name.

Many cast the stones. Few can interpret them. TriAI keeps the evidence behind each answer.

[Apache License 2.0](LICENSE)
