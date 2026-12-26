<p align="center">
  <img src="assets/triai.svg" width="100%" alt="The three winged sisters of Parnassus and a drop of honey">
</p>

<h1 align="center">TriAI</h1>

<p align="center">
  A versioned knowledge base for code and the decisions behind it.<br>
  <a href="README.zh-CN.md">简体中文</a> &ensp;·&ensp; <a href="spec/README.md">Design</a>
</p>

## Even prophets need honey

Three nymphs of Parnassus, the Thriai, taught mortals to cast stones—yet many cast, few interpret.

In the *Homeric Hymn to Hermes*, Apollo describes three winged sisters with grain-dust in their hair: fed honey, they speak truth; without it, they lie. Unnamed, they may be the Thriai.

Hence our name, and a drop of honey.

## Why TriAI?

A comment says, “Keep this field for older clients.” Two years later, nobody remembers which clients, whether they still ship, or where the decision was made.

The answer might be scattered across a release branch, a schema in another repository, and a design note that predates both. An AI assistant looking at today’s code can offer a plausible explanation. What a maintainer needs is the original decision and a way to check whether it still applies.

We’re building TriAI to keep that context with the code. Each release brings together the source, its dependencies, the documents that explain it, and observations from running systems. Developers and their AI tools can ask questions about the same snapshot, even offline.

## What can you ask?

- **Who still reads this field?** Follow it from a declaration through a protocol to consumers in other languages and repositories. Check which consumers were observed in a particular deployment.
- **Why did we keep it?** Find the passage that records the decision, the alternatives considered, and the versions it covers. When the reason was never written down, an AI suggestion stays a suggestion.
- **What would break if we removed it?** Compare two revisions and trace affected callers, contracts, examples, and documentation back to their sources.

A repository supplies the changes. TriAI keeps the context you need to interpret them.
