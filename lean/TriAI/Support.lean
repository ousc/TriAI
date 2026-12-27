import TriAI.Business
namespace TriAI.Support
open TriAI.E2E TriAI.Business
set_option maxHeartbeats 8000000

def arities : List (String × Nat) := [
  ("accepts", 2),
  ("adjacentStmt", 2),
  ("adopted", 2),
  ("allocation", 2),
  ("annotates", 3),
  ("annotation", 2),
  ("arguesAgainst", 4),
  ("asOf", 3),
  ("assignVar", 3),
  ("attributeAt", 3),
  ("baseClause", 2),
  ("baseline", 2),
  ("bodyScope", 2),
  ("branchArm", 2),
  ("buildPath", 3),
  ("byteSize", 2),
  ("callArity", 2),
  ("calleeName", 2),
  ("candidateAt", 4),
  ("candidateItem", 3),
  ("captured", 2),
  ("category", 2),
  ("childAt", 3),
  ("clauseSpan", 2),
  ("closedGroup", 2),
  ("completeCandidates", 3),
  ("completeDocRefs", 2),
  ("completeDomain", 2),
  ("completeOccurrenceMap", 1),
  ("completeRanges", 1),
  ("completeScope", 2),
  ("concrete", 1),
  ("considered", 2),
  ("contractRow", 4),
  ("correlation", 4),
  ("coveredInstance", 2),
  ("debugOrigin", 3),
  ("decisionObject", 2),
  ("declKind", 3),
  ("dependsOn", 2),
  ("descriptor", 5),
  ("directQuote", 2),
  ("docRange", 3),
  ("emits", 2),
  ("enabledIn", 2),
  ("enclosing", 2),
  ("endpointSpec", 5),
  ("envelope", 5),
  ("eventKey", 2),
  ("eventRow", 5),
  ("exampleSite", 2),
  ("exitOf", 2),
  ("expects", 3),
  ("expectsEffect", 3),
  ("exportSig", 5),
  ("exported", 1),
  ("exposed", 2),
  ("failedTask", 2),
  ("fallsThrough", 1),
  ("feature", 3),
  ("fieldMapping", 4),
  ("fieldSlot", 3),
  ("fileIn", 4),
  ("finished", 2),
  ("foreignSig", 5),
  ("formalArity", 2),
  ("formalAt", 3),
  ("fullCapture", 4),
  ("gateValue", 3),
  ("handler", 3),
  ("headToken", 2),
  ("inDeployment", 2),
  ("inputOf", 2),
  ("instanceArg", 3),
  ("instanceBuild", 2),
  ("judgement", 6),
  ("jumpTo", 2),
  ("labelDef", 2),
  ("lexical", 3),
  ("linkToken", 2),
  ("literalType", 2),
  ("loaded", 3),
  ("manifestAt", 2),
  ("mappingRecord", 4),
  ("memberOf", 2),
  ("memberUse", 3),
  ("migrationAdvice", 5),
  ("normative", 1),
  ("observation", 5),
  ("occurrenceKey", 2),
  ("operand", 4),
  ("operandAt", 2),
  ("optionAt", 3),
  ("outputOf", 2),
  ("packageRepo", 2),
  ("parameterType", 3),
  ("parentAt", 3),
  ("parentInput", 4),
  ("pending", 2),
  ("picked", 3),
  ("postCase", 3),
  ("preCase", 2),
  ("premise", 3),
  ("probe", 3),
  ("proposed", 2),
  ("protocolTag", 3),
  ("published", 2),
  ("pureRole", 1),
  ("queryStep", 2),
  ("quotedAt", 2),
  ("raises", 2),
  ("rangeAt", 4),
  ("rangeAtDoc", 2),
  ("rangeKey", 2),
  ("readRegion", 6),
  ("readsField", 2),
  ("reasonStatement", 5),
  ("receiverAt", 2),
  ("recordBody", 2),
  ("refAt", 4),
  ("regionOwner", 3),
  ("rejected", 2),
  ("releaseNo", 2),
  ("renderedType", 2),
  ("replacement", 3),
  ("requires", 3),
  ("requiresFlag", 3),
  ("returnSlot", 2),
  ("rootModule", 2),
  ("route", 5),
  ("ruleHead", 3),
  ("sameType", 2),
  ("scopeFile", 2),
  ("scopeLink", 3),
  ("scopeOf", 2),
  ("sealedType", 1),
  ("sectionAnchor", 3),
  ("sendsField", 3),
  ("singletonObject", 1),
  ("slotKey", 2),
  ("snapshotBuild", 2),
  ("spelling", 3),
  ("statement", 3),
  ("staticMethod", 1),
  ("subjectOf", 2),
  ("syntaxChild", 3),
  ("tagAt", 2),
  ("targetUnit", 2),
  ("taskInput", 2),
  ("textRef", 2),
  ("tokenRole", 2),
  ("tracks", 2),
  ("treeOf", 2),
  ("typeArgs", 2),
  ("typeDecl", 1),
  ("typeParameter", 3),
  ("typeVariable", 1),
  ("unconditional", 1),
  ("validTarget", 1),
  ("verification", 6),
  ("weights", 5),
  ("writeRegion", 6)]

def deps : Atom → List String
  | .R01 _ _ _ => ["refAt", "treeOf"]
  | .R02 _ _ _ _ => ["packageRepo", "picked", "refAt", "requires", "treeOf"]
  | .R03 _ _ _ => ["fileIn", "parentAt", "treeOf"]
  | .R04 _ _ => ["byteSize", "fileIn", "rangeAt"]
  | .R05 _ _ => ["buildPath", "memberOf", "optionAt", "requiresFlag", "targetUnit", "validTarget"]
  | .R06 _ _ => ["exposed", "packageRepo", "picked", "refAt", "requires", "rootModule", "treeOf"]
  | .R07 _ _ _ => ["buildPath", "byteSize", "fileIn", "lexical", "memberOf", "optionAt", "rangeAt", "requiresFlag", "targetUnit", "validTarget"]
  | .R08 _ _ _ => ["buildPath", "memberOf", "optionAt", "requiresFlag", "scopeFile", "scopeLink", "targetUnit", "validTarget"]
  | .R09 _ _ _ => ["buildPath", "byteSize", "exported", "fileIn", "lexical", "memberOf", "optionAt", "rangeAt", "requiresFlag", "scopeFile", "scopeLink", "spelling", "targetUnit", "validTarget"]
  | .R10 _ _ _ => ["buildPath", "byteSize", "callArity", "completeScope", "expects", "exported", "fileIn", "formalArity", "lexical", "memberOf", "optionAt", "parameterType", "rangeAt", "requiresFlag", "scopeFile", "scopeLink", "spelling", "targetUnit", "validTarget"]
  | .R11 _ _ _ => ["buildPath", "byteSize", "callArity", "completeScope", "expects", "exported", "fileIn", "formalArity", "lexical", "memberOf", "optionAt", "parameterType", "rangeAt", "requiresFlag", "scopeFile", "scopeLink", "spelling", "targetUnit", "validTarget"]
  | .R12 _ _ _ => ["bodyScope", "buildPath", "byteSize", "fileIn", "lexical", "memberOf", "optionAt", "rangeAt", "requiresFlag", "targetUnit", "validTarget"]
  | .R13 _ _ _ => ["buildPath", "byteSize", "fileIn", "lexical", "memberOf", "optionAt", "rangeAt", "requiresFlag", "syntaxChild", "targetUnit", "validTarget"]
  | .R14 _ _ _ => ["buildPath", "byteSize", "enclosing", "fileIn", "memberOf", "optionAt", "rangeAt", "requiresFlag", "targetUnit", "tokenRole", "validTarget"]
  | .R15 _ _ _ _ => ["baseClause", "buildPath", "byteSize", "callArity", "completeScope", "expects", "exported", "fileIn", "formalArity", "headToken", "lexical", "memberOf", "optionAt", "parameterType", "rangeAt", "requiresFlag", "scopeFile", "scopeLink", "sealedType", "spelling", "targetUnit", "typeArgs", "typeDecl", "validTarget"]
  | .R16 _ _ _ => ["bodyScope", "buildPath", "byteSize", "callArity", "completeScope", "expects", "exported", "fileIn", "formalArity", "instanceArg", "lexical", "literalType", "memberOf", "memberUse", "optionAt", "parameterType", "rangeAt", "renderedType", "requiresFlag", "sameType", "scopeFile", "scopeLink", "spelling", "syntaxChild", "targetUnit", "typeDecl", "typeParameter", "typeVariable", "validTarget"]
  | .R17 _ _ _ => ["buildPath", "byteSize", "fileIn", "lexical", "literalType", "memberOf", "optionAt", "rangeAt", "renderedType", "requiresFlag", "sameType", "syntaxChild", "targetUnit", "typeDecl", "typeVariable", "validTarget"]
  | .R18 _ _ _ => ["baseClause", "bodyScope", "buildPath", "byteSize", "callArity", "calleeName", "completeScope", "concrete", "enclosing", "expects", "exported", "fileIn", "formalArity", "headToken", "lexical", "literalType", "memberOf", "optionAt", "parameterType", "rangeAt", "receiverAt", "renderedType", "requiresFlag", "sameType", "scopeFile", "scopeLink", "sealedType", "slotKey", "spelling", "staticMethod", "syntaxChild", "targetUnit", "tokenRole", "typeArgs", "typeDecl", "typeVariable", "validTarget"]
  | .R19 _ _ _ => ["baseClause", "bodyScope", "buildPath", "byteSize", "callArity", "calleeName", "completeScope", "concrete", "enclosing", "expects", "exported", "fileIn", "formalArity", "headToken", "lexical", "literalType", "memberOf", "optionAt", "parameterType", "rangeAt", "receiverAt", "renderedType", "requiresFlag", "sameType", "scopeFile", "scopeLink", "sealedType", "slotKey", "spelling", "staticMethod", "syntaxChild", "targetUnit", "tokenRole", "typeArgs", "typeDecl", "typeVariable", "validTarget"]
  | .R20 _ _ _ => ["buildPath", "byteSize", "fileIn", "memberOf", "optionAt", "rangeAt", "requiresFlag", "targetUnit", "tokenRole", "validTarget"]
  | .R21 _ _ _ _ => ["buildPath", "byteSize", "childAt", "enclosing", "fileIn", "memberOf", "optionAt", "rangeAt", "requiresFlag", "syntaxChild", "targetUnit", "tokenRole", "validTarget"]
  | .R22 _ _ _ => ["adjacentStmt", "branchArm", "buildPath", "byteSize", "fallsThrough", "fileIn", "handler", "jumpTo", "labelDef", "memberOf", "optionAt", "raises", "rangeAt", "requiresFlag", "targetUnit", "tokenRole", "validTarget"]
  | .R23 _ _ _ => ["adjacentStmt", "branchArm", "buildPath", "byteSize", "exitOf", "fallsThrough", "fileIn", "handler", "jumpTo", "labelDef", "memberOf", "optionAt", "raises", "rangeAt", "requiresFlag", "targetUnit", "tokenRole", "validTarget"]
  | .R24 _ _ _ _ _ => ["allocation", "assignVar", "buildPath", "byteSize", "fileIn", "memberOf", "operand", "optionAt", "rangeAt", "requiresFlag", "targetUnit", "tokenRole", "validTarget"]
  | .R25 _ _ _ _ _ => ["adjacentStmt", "allocation", "assignVar", "branchArm", "buildPath", "byteSize", "fallsThrough", "fileIn", "handler", "jumpTo", "labelDef", "memberOf", "operand", "optionAt", "raises", "rangeAt", "requiresFlag", "singletonObject", "targetUnit", "tokenRole", "unconditional", "validTarget"]
  | .R26 _ _ _ _ _ => ["baseClause", "bodyScope", "buildPath", "byteSize", "callArity", "calleeName", "childAt", "completeScope", "concrete", "enclosing", "expects", "exported", "fileIn", "formalArity", "formalAt", "headToken", "lexical", "literalType", "memberOf", "optionAt", "parameterType", "rangeAt", "receiverAt", "renderedType", "requiresFlag", "sameType", "scopeFile", "scopeLink", "sealedType", "slotKey", "spelling", "staticMethod", "syntaxChild", "targetUnit", "tokenRole", "typeArgs", "typeDecl", "typeVariable", "validTarget"]
  | .R27 _ _ _ _ => ["adjacentStmt", "allocation", "assignVar", "baseClause", "bodyScope", "branchArm", "buildPath", "byteSize", "callArity", "calleeName", "childAt", "completeScope", "concrete", "enclosing", "exitOf", "expects", "exported", "fallsThrough", "fileIn", "formalArity", "formalAt", "handler", "headToken", "inputOf", "jumpTo", "labelDef", "lexical", "literalType", "memberOf", "operand", "operandAt", "optionAt", "outputOf", "parameterType", "pureRole", "raises", "rangeAt", "receiverAt", "renderedType", "requiresFlag", "returnSlot", "sameType", "scopeFile", "scopeLink", "sealedType", "singletonObject", "slotKey", "spelling", "staticMethod", "syntaxChild", "targetUnit", "tokenRole", "typeArgs", "typeDecl", "typeVariable", "unconditional", "validTarget"]
  | .R28 _ _ _ _ => ["adjacentStmt", "allocation", "assignVar", "baseClause", "bodyScope", "branchArm", "buildPath", "byteSize", "callArity", "calleeName", "childAt", "completeScope", "concrete", "enclosing", "exitOf", "expects", "exported", "fallsThrough", "fileIn", "formalArity", "formalAt", "handler", "headToken", "jumpTo", "labelDef", "lexical", "literalType", "memberOf", "operand", "operandAt", "optionAt", "outputOf", "parameterType", "pureRole", "raises", "rangeAt", "receiverAt", "renderedType", "requiresFlag", "returnSlot", "sameType", "scopeFile", "scopeLink", "sealedType", "singletonObject", "slotKey", "spelling", "staticMethod", "syntaxChild", "targetUnit", "tokenRole", "typeArgs", "typeDecl", "typeVariable", "unconditional", "validTarget"]
  | .R29 _ _ _ => ["annotation", "protocolTag"]
  | .R30 _ _ _ => ["fieldSlot", "recordBody"]
  | .R31 _ _ _ => ["debugOrigin", "exportSig", "foreignSig", "loaded"]
  | .R32 _ _ _ => ["annotation", "descriptor", "endpointSpec", "protocolTag"]
  | .R33 _ _ _ => ["accepts", "annotation", "descriptor", "emits", "endpointSpec", "gateValue", "inDeployment", "protocolTag", "readRegion", "regionOwner", "route", "writeRegion"]
  | .R34 _ _ _ => ["eventRow", "parentInput"]
  | .R35 _ _ => ["accepts", "annotation", "descriptor", "emits", "endpointSpec", "fieldMapping", "fieldSlot", "gateValue", "inDeployment", "protocolTag", "readRegion", "readsField", "recordBody", "regionOwner", "route", "sendsField", "writeRegion"]
  | .R36 _ _ => ["annotates", "rangeAtDoc"]
  | .R37 _ _ _ => ["contractRow", "subjectOf"]
  | .R38 _ _ _ => ["annotates", "candidateItem", "published", "rangeAtDoc", "rejected", "taskInput"]
  | .R39 _ _ _ => ["verification"]
  | .R40 _ _ _ => ["eventRow", "observation", "parentInput"]
  | .R41 _ _ => ["completeDomain", "postCase", "preCase"]
  | .R42 _ _ _ _ => ["asOf", "envelope", "statement"]
  | .R43 _ _ => ["asOf", "enabledIn", "envelope", "scopeOf", "statement"]
  | .R44 _ _ => ["probe", "queryStep"]
  | .R45 _ _ _ => ["asOf", "enabledIn", "envelope", "premise", "ruleHead", "scopeOf", "statement"]
  | .R46 _ _ _ => ["asOf", "enabledIn", "envelope", "scopeOf", "statement"]
  | .R47 _ _ => ["asOf", "enabledIn", "envelope", "premise", "ruleHead", "scopeOf", "statement"]
  | .R48 _ _ _ => ["baseline", "manifestAt", "proposed"]
  | .R49 _ _ _ _ => ["asOf", "baseline", "envelope", "judgement", "manifestAt", "proposed"]
  | .R50 _ _ _ => ["baseline", "declKind", "feature", "manifestAt", "proposed", "weights"]
  | .R51 _ _ _ => ["asOf", "baseline", "enabledIn", "envelope", "manifestAt", "proposed", "scopeOf", "statement"]
  | .R52 _ _ => ["asOf", "attributeAt", "baseline", "enabledIn", "envelope", "manifestAt", "probe", "proposed", "queryStep", "rangeKey", "scopeOf", "statement"]
  | .R53 _ _ => ["asOf", "baseline", "buildPath", "byteSize", "callArity", "completeScope", "envelope", "expects", "exported", "fileIn", "formalArity", "judgement", "lexical", "manifestAt", "memberOf", "migrationAdvice", "optionAt", "parameterType", "proposed", "rangeAt", "requiresFlag", "scopeFile", "scopeLink", "spelling", "targetUnit", "validTarget"]
  | .R54 _ _ _ => ["asOf", "baseline", "enabledIn", "envelope", "manifestAt", "proposed", "scopeOf", "statement"]
  | .R55 _ _ _ => ["completeRanges", "docRange", "releaseNo"]
  | .R56 _ _ _ => ["buildPath", "byteSize", "callArity", "completeRanges", "completeScope", "docRange", "expects", "exported", "fileIn", "formalArity", "lexical", "linkToken", "memberOf", "optionAt", "parameterType", "rangeAt", "rangeAtDoc", "releaseNo", "requiresFlag", "scopeFile", "scopeLink", "sectionAnchor", "spelling", "targetUnit", "textRef", "validTarget"]
  | .R57 _ _ _ => ["baseClause", "bodyScope", "buildPath", "byteSize", "callArity", "calleeName", "completeRanges", "completeScope", "concrete", "docRange", "enclosing", "exampleSite", "expects", "exported", "fileIn", "formalArity", "headToken", "lexical", "literalType", "memberOf", "optionAt", "parameterType", "rangeAt", "rangeAtDoc", "receiverAt", "releaseNo", "renderedType", "requiresFlag", "sameType", "scopeFile", "scopeLink", "sealedType", "slotKey", "spelling", "staticMethod", "syntaxChild", "targetUnit", "tokenRole", "typeArgs", "typeDecl", "typeVariable", "validTarget"]
  | .R58 _ _ _ => ["asOf", "envelope", "mappingRecord"]
  | .R59 _ _ _ => ["asOf", "enabledIn", "envelope", "eventRow", "expectsEffect", "instanceBuild", "observation", "parentInput", "scopeOf", "snapshotBuild", "statement"]
  | .R60 _ _ _ _ => ["clauseSpan", "completeRanges", "contractRow", "docRange", "normative", "rangeAtDoc", "releaseNo", "subjectOf"]
  | .R61 _ _ _ _ => ["candidateItem", "category", "completeRanges", "docRange", "published", "rangeAtDoc", "rejected", "releaseNo", "tagAt", "taskInput"]
  | .R62 _ _ _ _ _ _ => ["adopted", "asOf", "completeRanges", "decisionObject", "directQuote", "docRange", "enabledIn", "envelope", "quotedAt", "rangeAtDoc", "reasonStatement", "releaseNo", "scopeOf", "statement"]
  | .R63 _ _ _ => ["asOf", "completeRanges", "docRange", "envelope", "releaseNo", "replacement"]
  | .R64 _ _ _ => ["asOf", "attributeAt", "baseline", "candidateItem", "category", "completeRanges", "docRange", "enabledIn", "envelope", "manifestAt", "probe", "proposed", "published", "queryStep", "rangeAtDoc", "rangeKey", "rejected", "releaseNo", "scopeOf", "statement", "tagAt", "taskInput", "tracks"]
  | .R65 _ _ _ _ _ => ["captured", "coveredInstance", "eventKey", "eventRow", "fullCapture"]
  | .R66 _ _ => ["closedGroup", "eventRow", "parentInput"]
  | .R67 _ _ _ _ => ["arguesAgainst", "asOf", "considered", "enabledIn", "envelope", "scopeOf", "statement"]
  | .R68 _ _ _ => ["candidateAt", "candidateItem", "published", "rejected", "taskInput"]
  | .R69 _ _ _ => ["candidateAt", "candidateItem", "completeCandidates", "completeRanges", "docRange", "published", "rangeAtDoc", "rejected", "releaseNo", "taskInput"]
  | .R70 _ _ => ["asOf", "baseline", "buildPath", "byteSize", "callArity", "completeOccurrenceMap", "completeScope", "envelope", "expects", "exported", "fileIn", "formalArity", "judgement", "lexical", "manifestAt", "memberOf", "occurrenceKey", "optionAt", "parameterType", "proposed", "rangeAt", "requiresFlag", "scopeFile", "scopeLink", "spelling", "targetUnit", "validTarget"]
  | .R71 _ _ _ _ => ["asOf", "baseline", "buildPath", "byteSize", "callArity", "completeDomain", "completeScope", "envelope", "expects", "exported", "fileIn", "formalArity", "judgement", "lexical", "manifestAt", "memberOf", "optionAt", "parameterType", "postCase", "preCase", "proposed", "rangeAt", "requiresFlag", "scopeFile", "scopeLink", "spelling", "targetUnit", "validTarget"]
  | .R72 _ _ _ => ["postCase", "preCase"]
  | .R73 _ _ _ => ["asOf", "envelope", "mappingRecord"]
  | .R74 _ _ _ _ => ["adopted", "asOf", "completeRanges", "decisionObject", "dependsOn", "directQuote", "docRange", "enabledIn", "envelope", "quotedAt", "rangeAtDoc", "reasonStatement", "releaseNo", "scopeOf", "statement"]
  | .R75 _ _ _ => ["asOf", "baseline", "buildPath", "byteSize", "callArity", "completeDocRefs", "completeOccurrenceMap", "completeRanges", "completeScope", "docRange", "envelope", "expects", "exported", "fileIn", "formalArity", "judgement", "lexical", "linkToken", "manifestAt", "memberOf", "optionAt", "parameterType", "proposed", "rangeAt", "rangeAtDoc", "releaseNo", "requiresFlag", "scopeFile", "scopeLink", "sectionAnchor", "spelling", "targetUnit", "textRef", "validTarget"]
  | .R76 _ _ _ => ["candidateItem", "failedTask", "finished", "pending", "published"]
  | .R77 _ _ => ["candidateItem", "failedTask", "finished", "pending", "published"]
  | .R78 _ _ => ["asOf", "enabledIn", "envelope", "premise", "ruleHead", "scopeOf", "statement"]
  | .R79 _ _ _ _ _ => ["asOf", "enabledIn", "envelope", "reasonStatement", "scopeOf"]
  | .R80 _ _ _ _ _ _ _ => ["adopted", "asOf", "completeRanges", "decisionObject", "directQuote", "docRange", "enabledIn", "envelope", "quotedAt", "rangeAtDoc", "reasonStatement", "releaseNo", "scopeOf", "statement"]
  | .R81 _ _ _ _ => ["closedGroup", "correlation", "eventRow", "observation", "parentInput"]
  | .R82 _ _ _ _ => ["closedGroup", "correlation", "eventRow", "observation", "parentInput"]
  | .R83 _ _ _ => ["asOf", "baseline", "buildPath", "byteSize", "callArity", "completeScope", "envelope", "expects", "exported", "fileIn", "formalArity", "judgement", "lexical", "manifestAt", "memberOf", "migrationAdvice", "optionAt", "parameterType", "proposed", "rangeAt", "requiresFlag", "scopeFile", "scopeLink", "spelling", "targetUnit", "validTarget"]
  | .R84 _ _ => ["asOf", "baseline", "buildPath", "byteSize", "callArity", "completeScope", "envelope", "expects", "exported", "fileIn", "formalArity", "judgement", "lexical", "manifestAt", "memberOf", "migrationAdvice", "optionAt", "parameterType", "proposed", "rangeAt", "requiresFlag", "scopeFile", "scopeLink", "spelling", "targetUnit", "validTarget"]
  | .R85 _ _ => ["asOf", "baseline", "buildPath", "byteSize", "callArity", "completeScope", "envelope", "expects", "exported", "fileIn", "formalArity", "judgement", "lexical", "manifestAt", "memberOf", "migrationAdvice", "optionAt", "parameterType", "proposed", "rangeAt", "requiresFlag", "scopeFile", "scopeLink", "spelling", "targetUnit", "validTarget"]

theorem support (a b : Base) (dom : a.ids = b.ids) (q : Atom)
    (same : ∀ k ∈ deps q, scan a k = scan b k) :
    answerB a q = answerB b q := by
  cases q with
  | R01 x0 x1 x2 =>
    simp only [deps] at same
    have e := R01_reads a b dom
      (same "refAt" (by decide))
      (same "treeOf" (by decide))
    change R01B a x0 x1 x2 = R01B b x0 x1 x2
    rw [e]
  | R02 x0 x1 x2 x3 =>
    simp only [deps] at same
    have e := R02_reads a b dom
      (same "packageRepo" (by decide))
      (same "picked" (by decide))
      (same "refAt" (by decide))
      (same "requires" (by decide))
      (same "treeOf" (by decide))
    change R02B a x0 x1 x2 x3 = R02B b x0 x1 x2 x3
    rw [e]
  | R03 x0 x1 x2 =>
    simp only [deps] at same
    have e := R03_reads a b dom
      (same "fileIn" (by decide))
      (same "parentAt" (by decide))
      (same "treeOf" (by decide))
    change R03B a x0 x1 x2 = R03B b x0 x1 x2
    rw [e]
  | R04 x0 x1 =>
    simp only [deps] at same
    have e := R04_reads a b dom
      (same "byteSize" (by decide))
      (same "fileIn" (by decide))
      (same "rangeAt" (by decide))
    change R04B a x0 x1 = R04B b x0 x1
    rw [e]
  | R05 x0 x1 =>
    simp only [deps] at same
    have e := R05_reads a b dom
      (same "buildPath" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "targetUnit" (by decide))
      (same "validTarget" (by decide))
    change R05B a x0 x1 = R05B b x0 x1
    rw [e]
  | R06 x0 x1 =>
    simp only [deps] at same
    have e := R06_reads a b dom
      (same "exposed" (by decide))
      (same "packageRepo" (by decide))
      (same "picked" (by decide))
      (same "refAt" (by decide))
      (same "requires" (by decide))
      (same "rootModule" (by decide))
      (same "treeOf" (by decide))
    change R06B a x0 x1 = R06B b x0 x1
    rw [e]
  | R07 x0 x1 x2 =>
    simp only [deps] at same
    have e := R07_reads a b dom
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "fileIn" (by decide))
      (same "lexical" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "rangeAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "targetUnit" (by decide))
      (same "validTarget" (by decide))
    change R07B a x0 x1 x2 = R07B b x0 x1 x2
    rw [e]
  | R08 x0 x1 x2 =>
    simp only [deps] at same
    have e := R08_reads a b dom
      (same "buildPath" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "scopeFile" (by decide))
      (same "scopeLink" (by decide))
      (same "targetUnit" (by decide))
      (same "validTarget" (by decide))
    change R08B a x0 x1 x2 = R08B b x0 x1 x2
    rw [e]
  | R09 x0 x1 x2 =>
    simp only [deps] at same
    have e := R09_reads a b dom
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "exported" (by decide))
      (same "fileIn" (by decide))
      (same "lexical" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "rangeAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "scopeFile" (by decide))
      (same "scopeLink" (by decide))
      (same "spelling" (by decide))
      (same "targetUnit" (by decide))
      (same "validTarget" (by decide))
    change R09B a x0 x1 x2 = R09B b x0 x1 x2
    rw [e]
  | R10 x0 x1 x2 =>
    simp only [deps] at same
    have e := R10_reads a b dom
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "callArity" (by decide))
      (same "completeScope" (by decide))
      (same "expects" (by decide))
      (same "exported" (by decide))
      (same "fileIn" (by decide))
      (same "formalArity" (by decide))
      (same "lexical" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "parameterType" (by decide))
      (same "rangeAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "scopeFile" (by decide))
      (same "scopeLink" (by decide))
      (same "spelling" (by decide))
      (same "targetUnit" (by decide))
      (same "validTarget" (by decide))
    change R10B a x0 x1 x2 = R10B b x0 x1 x2
    rw [e]
  | R11 x0 x1 x2 =>
    simp only [deps] at same
    have e := R11_reads a b dom
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "callArity" (by decide))
      (same "completeScope" (by decide))
      (same "expects" (by decide))
      (same "exported" (by decide))
      (same "fileIn" (by decide))
      (same "formalArity" (by decide))
      (same "lexical" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "parameterType" (by decide))
      (same "rangeAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "scopeFile" (by decide))
      (same "scopeLink" (by decide))
      (same "spelling" (by decide))
      (same "targetUnit" (by decide))
      (same "validTarget" (by decide))
    change R11B a x0 x1 x2 = R11B b x0 x1 x2
    rw [e]
  | R12 x0 x1 x2 =>
    simp only [deps] at same
    have e := R12_reads a b dom
      (same "bodyScope" (by decide))
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "fileIn" (by decide))
      (same "lexical" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "rangeAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "targetUnit" (by decide))
      (same "validTarget" (by decide))
    change R12B a x0 x1 x2 = R12B b x0 x1 x2
    rw [e]
  | R13 x0 x1 x2 =>
    simp only [deps] at same
    have e := R13_reads a b dom
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "fileIn" (by decide))
      (same "lexical" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "rangeAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "syntaxChild" (by decide))
      (same "targetUnit" (by decide))
      (same "validTarget" (by decide))
    change R13B a x0 x1 x2 = R13B b x0 x1 x2
    rw [e]
  | R14 x0 x1 x2 =>
    simp only [deps] at same
    have e := R14_reads a b dom
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "enclosing" (by decide))
      (same "fileIn" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "rangeAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "targetUnit" (by decide))
      (same "tokenRole" (by decide))
      (same "validTarget" (by decide))
    change R14B a x0 x1 x2 = R14B b x0 x1 x2
    rw [e]
  | R15 x0 x1 x2 x3 =>
    simp only [deps] at same
    have e := R15_reads a b dom
      (same "baseClause" (by decide))
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "callArity" (by decide))
      (same "completeScope" (by decide))
      (same "expects" (by decide))
      (same "exported" (by decide))
      (same "fileIn" (by decide))
      (same "formalArity" (by decide))
      (same "headToken" (by decide))
      (same "lexical" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "parameterType" (by decide))
      (same "rangeAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "scopeFile" (by decide))
      (same "scopeLink" (by decide))
      (same "sealedType" (by decide))
      (same "spelling" (by decide))
      (same "targetUnit" (by decide))
      (same "typeArgs" (by decide))
      (same "typeDecl" (by decide))
      (same "validTarget" (by decide))
    change R15B a x0 x1 x2 x3 = R15B b x0 x1 x2 x3
    rw [e]
  | R16 x0 x1 x2 =>
    simp only [deps] at same
    have e := R16_reads a b dom
      (same "bodyScope" (by decide))
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "callArity" (by decide))
      (same "completeScope" (by decide))
      (same "expects" (by decide))
      (same "exported" (by decide))
      (same "fileIn" (by decide))
      (same "formalArity" (by decide))
      (same "instanceArg" (by decide))
      (same "lexical" (by decide))
      (same "literalType" (by decide))
      (same "memberOf" (by decide))
      (same "memberUse" (by decide))
      (same "optionAt" (by decide))
      (same "parameterType" (by decide))
      (same "rangeAt" (by decide))
      (same "renderedType" (by decide))
      (same "requiresFlag" (by decide))
      (same "sameType" (by decide))
      (same "scopeFile" (by decide))
      (same "scopeLink" (by decide))
      (same "spelling" (by decide))
      (same "syntaxChild" (by decide))
      (same "targetUnit" (by decide))
      (same "typeDecl" (by decide))
      (same "typeParameter" (by decide))
      (same "typeVariable" (by decide))
      (same "validTarget" (by decide))
    change R16B a x0 x1 x2 = R16B b x0 x1 x2
    rw [e]
  | R17 x0 x1 x2 =>
    simp only [deps] at same
    have e := R17_reads a b dom
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "fileIn" (by decide))
      (same "lexical" (by decide))
      (same "literalType" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "rangeAt" (by decide))
      (same "renderedType" (by decide))
      (same "requiresFlag" (by decide))
      (same "sameType" (by decide))
      (same "syntaxChild" (by decide))
      (same "targetUnit" (by decide))
      (same "typeDecl" (by decide))
      (same "typeVariable" (by decide))
      (same "validTarget" (by decide))
    change R17B a x0 x1 x2 = R17B b x0 x1 x2
    rw [e]
  | R18 x0 x1 x2 =>
    simp only [deps] at same
    have e := R18_reads a b dom
      (same "baseClause" (by decide))
      (same "bodyScope" (by decide))
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "callArity" (by decide))
      (same "calleeName" (by decide))
      (same "completeScope" (by decide))
      (same "concrete" (by decide))
      (same "enclosing" (by decide))
      (same "expects" (by decide))
      (same "exported" (by decide))
      (same "fileIn" (by decide))
      (same "formalArity" (by decide))
      (same "headToken" (by decide))
      (same "lexical" (by decide))
      (same "literalType" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "parameterType" (by decide))
      (same "rangeAt" (by decide))
      (same "receiverAt" (by decide))
      (same "renderedType" (by decide))
      (same "requiresFlag" (by decide))
      (same "sameType" (by decide))
      (same "scopeFile" (by decide))
      (same "scopeLink" (by decide))
      (same "sealedType" (by decide))
      (same "slotKey" (by decide))
      (same "spelling" (by decide))
      (same "staticMethod" (by decide))
      (same "syntaxChild" (by decide))
      (same "targetUnit" (by decide))
      (same "tokenRole" (by decide))
      (same "typeArgs" (by decide))
      (same "typeDecl" (by decide))
      (same "typeVariable" (by decide))
      (same "validTarget" (by decide))
    change R18B a x0 x1 x2 = R18B b x0 x1 x2
    rw [e]
  | R19 x0 x1 x2 =>
    simp only [deps] at same
    have e := R19_reads a b dom
      (same "baseClause" (by decide))
      (same "bodyScope" (by decide))
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "callArity" (by decide))
      (same "calleeName" (by decide))
      (same "completeScope" (by decide))
      (same "concrete" (by decide))
      (same "enclosing" (by decide))
      (same "expects" (by decide))
      (same "exported" (by decide))
      (same "fileIn" (by decide))
      (same "formalArity" (by decide))
      (same "headToken" (by decide))
      (same "lexical" (by decide))
      (same "literalType" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "parameterType" (by decide))
      (same "rangeAt" (by decide))
      (same "receiverAt" (by decide))
      (same "renderedType" (by decide))
      (same "requiresFlag" (by decide))
      (same "sameType" (by decide))
      (same "scopeFile" (by decide))
      (same "scopeLink" (by decide))
      (same "sealedType" (by decide))
      (same "slotKey" (by decide))
      (same "spelling" (by decide))
      (same "staticMethod" (by decide))
      (same "syntaxChild" (by decide))
      (same "targetUnit" (by decide))
      (same "tokenRole" (by decide))
      (same "typeArgs" (by decide))
      (same "typeDecl" (by decide))
      (same "typeVariable" (by decide))
      (same "validTarget" (by decide))
    change R19B a x0 x1 x2 = R19B b x0 x1 x2
    rw [e]
  | R20 x0 x1 x2 =>
    simp only [deps] at same
    have e := R20_reads a b dom
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "fileIn" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "rangeAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "targetUnit" (by decide))
      (same "tokenRole" (by decide))
      (same "validTarget" (by decide))
    change R20B a x0 x1 x2 = R20B b x0 x1 x2
    rw [e]
  | R21 x0 x1 x2 x3 =>
    simp only [deps] at same
    have e := R21_reads a b dom
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "childAt" (by decide))
      (same "enclosing" (by decide))
      (same "fileIn" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "rangeAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "syntaxChild" (by decide))
      (same "targetUnit" (by decide))
      (same "tokenRole" (by decide))
      (same "validTarget" (by decide))
    change R21B a x0 x1 x2 x3 = R21B b x0 x1 x2 x3
    rw [e]
  | R22 x0 x1 x2 =>
    simp only [deps] at same
    have e := R22_reads a b dom
      (same "adjacentStmt" (by decide))
      (same "branchArm" (by decide))
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "fallsThrough" (by decide))
      (same "fileIn" (by decide))
      (same "handler" (by decide))
      (same "jumpTo" (by decide))
      (same "labelDef" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "raises" (by decide))
      (same "rangeAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "targetUnit" (by decide))
      (same "tokenRole" (by decide))
      (same "validTarget" (by decide))
    change R22B a x0 x1 x2 = R22B b x0 x1 x2
    rw [e]
  | R23 x0 x1 x2 =>
    simp only [deps] at same
    have e := R23_reads a b dom
      (same "adjacentStmt" (by decide))
      (same "branchArm" (by decide))
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "exitOf" (by decide))
      (same "fallsThrough" (by decide))
      (same "fileIn" (by decide))
      (same "handler" (by decide))
      (same "jumpTo" (by decide))
      (same "labelDef" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "raises" (by decide))
      (same "rangeAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "targetUnit" (by decide))
      (same "tokenRole" (by decide))
      (same "validTarget" (by decide))
    change R23B a x0 x1 x2 = R23B b x0 x1 x2
    rw [e]
  | R24 x0 x1 x2 x3 x4 =>
    simp only [deps] at same
    have e := R24_reads a b dom
      (same "allocation" (by decide))
      (same "assignVar" (by decide))
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "fileIn" (by decide))
      (same "memberOf" (by decide))
      (same "operand" (by decide))
      (same "optionAt" (by decide))
      (same "rangeAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "targetUnit" (by decide))
      (same "tokenRole" (by decide))
      (same "validTarget" (by decide))
    change R24B a x0 x1 x2 x3 x4 = R24B b x0 x1 x2 x3 x4
    rw [e]
  | R25 x0 x1 x2 x3 x4 =>
    simp only [deps] at same
    have e := R25_reads a b dom
      (same "adjacentStmt" (by decide))
      (same "allocation" (by decide))
      (same "assignVar" (by decide))
      (same "branchArm" (by decide))
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "fallsThrough" (by decide))
      (same "fileIn" (by decide))
      (same "handler" (by decide))
      (same "jumpTo" (by decide))
      (same "labelDef" (by decide))
      (same "memberOf" (by decide))
      (same "operand" (by decide))
      (same "optionAt" (by decide))
      (same "raises" (by decide))
      (same "rangeAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "singletonObject" (by decide))
      (same "targetUnit" (by decide))
      (same "tokenRole" (by decide))
      (same "unconditional" (by decide))
      (same "validTarget" (by decide))
    change R25B a x0 x1 x2 x3 x4 = R25B b x0 x1 x2 x3 x4
    rw [e]
  | R26 x0 x1 x2 x3 x4 =>
    simp only [deps] at same
    have e := R26_reads a b dom
      (same "baseClause" (by decide))
      (same "bodyScope" (by decide))
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "callArity" (by decide))
      (same "calleeName" (by decide))
      (same "childAt" (by decide))
      (same "completeScope" (by decide))
      (same "concrete" (by decide))
      (same "enclosing" (by decide))
      (same "expects" (by decide))
      (same "exported" (by decide))
      (same "fileIn" (by decide))
      (same "formalArity" (by decide))
      (same "formalAt" (by decide))
      (same "headToken" (by decide))
      (same "lexical" (by decide))
      (same "literalType" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "parameterType" (by decide))
      (same "rangeAt" (by decide))
      (same "receiverAt" (by decide))
      (same "renderedType" (by decide))
      (same "requiresFlag" (by decide))
      (same "sameType" (by decide))
      (same "scopeFile" (by decide))
      (same "scopeLink" (by decide))
      (same "sealedType" (by decide))
      (same "slotKey" (by decide))
      (same "spelling" (by decide))
      (same "staticMethod" (by decide))
      (same "syntaxChild" (by decide))
      (same "targetUnit" (by decide))
      (same "tokenRole" (by decide))
      (same "typeArgs" (by decide))
      (same "typeDecl" (by decide))
      (same "typeVariable" (by decide))
      (same "validTarget" (by decide))
    change R26B a x0 x1 x2 x3 x4 = R26B b x0 x1 x2 x3 x4
    rw [e]
  | R27 x0 x1 x2 x3 =>
    simp only [deps] at same
    have e := R27_reads a b dom
      (same "adjacentStmt" (by decide))
      (same "allocation" (by decide))
      (same "assignVar" (by decide))
      (same "baseClause" (by decide))
      (same "bodyScope" (by decide))
      (same "branchArm" (by decide))
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "callArity" (by decide))
      (same "calleeName" (by decide))
      (same "childAt" (by decide))
      (same "completeScope" (by decide))
      (same "concrete" (by decide))
      (same "enclosing" (by decide))
      (same "exitOf" (by decide))
      (same "expects" (by decide))
      (same "exported" (by decide))
      (same "fallsThrough" (by decide))
      (same "fileIn" (by decide))
      (same "formalArity" (by decide))
      (same "formalAt" (by decide))
      (same "handler" (by decide))
      (same "headToken" (by decide))
      (same "inputOf" (by decide))
      (same "jumpTo" (by decide))
      (same "labelDef" (by decide))
      (same "lexical" (by decide))
      (same "literalType" (by decide))
      (same "memberOf" (by decide))
      (same "operand" (by decide))
      (same "operandAt" (by decide))
      (same "optionAt" (by decide))
      (same "outputOf" (by decide))
      (same "parameterType" (by decide))
      (same "pureRole" (by decide))
      (same "raises" (by decide))
      (same "rangeAt" (by decide))
      (same "receiverAt" (by decide))
      (same "renderedType" (by decide))
      (same "requiresFlag" (by decide))
      (same "returnSlot" (by decide))
      (same "sameType" (by decide))
      (same "scopeFile" (by decide))
      (same "scopeLink" (by decide))
      (same "sealedType" (by decide))
      (same "singletonObject" (by decide))
      (same "slotKey" (by decide))
      (same "spelling" (by decide))
      (same "staticMethod" (by decide))
      (same "syntaxChild" (by decide))
      (same "targetUnit" (by decide))
      (same "tokenRole" (by decide))
      (same "typeArgs" (by decide))
      (same "typeDecl" (by decide))
      (same "typeVariable" (by decide))
      (same "unconditional" (by decide))
      (same "validTarget" (by decide))
    change R27B a x0 x1 x2 x3 = R27B b x0 x1 x2 x3
    rw [e]
  | R28 x0 x1 x2 x3 =>
    simp only [deps] at same
    have e := R28_reads a b dom
      (same "adjacentStmt" (by decide))
      (same "allocation" (by decide))
      (same "assignVar" (by decide))
      (same "baseClause" (by decide))
      (same "bodyScope" (by decide))
      (same "branchArm" (by decide))
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "callArity" (by decide))
      (same "calleeName" (by decide))
      (same "childAt" (by decide))
      (same "completeScope" (by decide))
      (same "concrete" (by decide))
      (same "enclosing" (by decide))
      (same "exitOf" (by decide))
      (same "expects" (by decide))
      (same "exported" (by decide))
      (same "fallsThrough" (by decide))
      (same "fileIn" (by decide))
      (same "formalArity" (by decide))
      (same "formalAt" (by decide))
      (same "handler" (by decide))
      (same "headToken" (by decide))
      (same "jumpTo" (by decide))
      (same "labelDef" (by decide))
      (same "lexical" (by decide))
      (same "literalType" (by decide))
      (same "memberOf" (by decide))
      (same "operand" (by decide))
      (same "operandAt" (by decide))
      (same "optionAt" (by decide))
      (same "outputOf" (by decide))
      (same "parameterType" (by decide))
      (same "pureRole" (by decide))
      (same "raises" (by decide))
      (same "rangeAt" (by decide))
      (same "receiverAt" (by decide))
      (same "renderedType" (by decide))
      (same "requiresFlag" (by decide))
      (same "returnSlot" (by decide))
      (same "sameType" (by decide))
      (same "scopeFile" (by decide))
      (same "scopeLink" (by decide))
      (same "sealedType" (by decide))
      (same "singletonObject" (by decide))
      (same "slotKey" (by decide))
      (same "spelling" (by decide))
      (same "staticMethod" (by decide))
      (same "syntaxChild" (by decide))
      (same "targetUnit" (by decide))
      (same "tokenRole" (by decide))
      (same "typeArgs" (by decide))
      (same "typeDecl" (by decide))
      (same "typeVariable" (by decide))
      (same "unconditional" (by decide))
      (same "validTarget" (by decide))
    change R28B a x0 x1 x2 x3 = R28B b x0 x1 x2 x3
    rw [e]
  | R29 x0 x1 x2 =>
    simp only [deps] at same
    have e := R29_reads a b dom
      (same "annotation" (by decide))
      (same "protocolTag" (by decide))
    change R29B a x0 x1 x2 = R29B b x0 x1 x2
    rw [e]
  | R30 x0 x1 x2 =>
    simp only [deps] at same
    have e := R30_reads a b dom
      (same "fieldSlot" (by decide))
      (same "recordBody" (by decide))
    change R30B a x0 x1 x2 = R30B b x0 x1 x2
    rw [e]
  | R31 x0 x1 x2 =>
    simp only [deps] at same
    have e := R31_reads a b dom
      (same "debugOrigin" (by decide))
      (same "exportSig" (by decide))
      (same "foreignSig" (by decide))
      (same "loaded" (by decide))
    change R31B a x0 x1 x2 = R31B b x0 x1 x2
    rw [e]
  | R32 x0 x1 x2 =>
    simp only [deps] at same
    have e := R32_reads a b dom
      (same "annotation" (by decide))
      (same "descriptor" (by decide))
      (same "endpointSpec" (by decide))
      (same "protocolTag" (by decide))
    change R32B a x0 x1 x2 = R32B b x0 x1 x2
    rw [e]
  | R33 x0 x1 x2 =>
    simp only [deps] at same
    have e := R33_reads a b dom
      (same "accepts" (by decide))
      (same "annotation" (by decide))
      (same "descriptor" (by decide))
      (same "emits" (by decide))
      (same "endpointSpec" (by decide))
      (same "gateValue" (by decide))
      (same "inDeployment" (by decide))
      (same "protocolTag" (by decide))
      (same "readRegion" (by decide))
      (same "regionOwner" (by decide))
      (same "route" (by decide))
      (same "writeRegion" (by decide))
    change R33B a x0 x1 x2 = R33B b x0 x1 x2
    rw [e]
  | R34 x0 x1 x2 =>
    simp only [deps] at same
    have e := R34_reads a b dom
      (same "eventRow" (by decide))
      (same "parentInput" (by decide))
    change R34B a x0 x1 x2 = R34B b x0 x1 x2
    rw [e]
  | R35 x0 x1 =>
    simp only [deps] at same
    have e := R35_reads a b dom
      (same "accepts" (by decide))
      (same "annotation" (by decide))
      (same "descriptor" (by decide))
      (same "emits" (by decide))
      (same "endpointSpec" (by decide))
      (same "fieldMapping" (by decide))
      (same "fieldSlot" (by decide))
      (same "gateValue" (by decide))
      (same "inDeployment" (by decide))
      (same "protocolTag" (by decide))
      (same "readRegion" (by decide))
      (same "readsField" (by decide))
      (same "recordBody" (by decide))
      (same "regionOwner" (by decide))
      (same "route" (by decide))
      (same "sendsField" (by decide))
      (same "writeRegion" (by decide))
    change R35B a x0 x1 = R35B b x0 x1
    rw [e]
  | R36 x0 x1 =>
    simp only [deps] at same
    have e := R36_reads a b dom
      (same "annotates" (by decide))
      (same "rangeAtDoc" (by decide))
    change R36B a x0 x1 = R36B b x0 x1
    rw [e]
  | R37 x0 x1 x2 =>
    simp only [deps] at same
    have e := R37_reads a b dom
      (same "contractRow" (by decide))
      (same "subjectOf" (by decide))
    change R37B a x0 x1 x2 = R37B b x0 x1 x2
    rw [e]
  | R38 x0 x1 x2 =>
    simp only [deps] at same
    have e := R38_reads a b dom
      (same "annotates" (by decide))
      (same "candidateItem" (by decide))
      (same "published" (by decide))
      (same "rangeAtDoc" (by decide))
      (same "rejected" (by decide))
      (same "taskInput" (by decide))
    change R38B a x0 x1 x2 = R38B b x0 x1 x2
    rw [e]
  | R39 x0 x1 x2 =>
    simp only [deps] at same
    have e := R39_reads a b dom
      (same "verification" (by decide))
    change R39B a x0 x1 x2 = R39B b x0 x1 x2
    rw [e]
  | R40 x0 x1 x2 =>
    simp only [deps] at same
    have e := R40_reads a b dom
      (same "eventRow" (by decide))
      (same "observation" (by decide))
      (same "parentInput" (by decide))
    change R40B a x0 x1 x2 = R40B b x0 x1 x2
    rw [e]
  | R41 x0 x1 =>
    simp only [deps] at same
    have e := R41_reads a b dom
      (same "completeDomain" (by decide))
      (same "postCase" (by decide))
      (same "preCase" (by decide))
    change R41B a x0 x1 = R41B b x0 x1
    rw [e]
  | R42 x0 x1 x2 x3 =>
    simp only [deps] at same
    have e := R42_reads a b dom
      (same "asOf" (by decide))
      (same "envelope" (by decide))
      (same "statement" (by decide))
    change R42B a x0 x1 x2 x3 = R42B b x0 x1 x2 x3
    rw [e]
  | R43 x0 x1 =>
    simp only [deps] at same
    have e := R43_reads a b dom
      (same "asOf" (by decide))
      (same "enabledIn" (by decide))
      (same "envelope" (by decide))
      (same "scopeOf" (by decide))
      (same "statement" (by decide))
    change R43B a x0 x1 = R43B b x0 x1
    rw [e]
  | R44 x0 x1 =>
    simp only [deps] at same
    have e := R44_reads a b dom
      (same "probe" (by decide))
      (same "queryStep" (by decide))
    change R44B a x0 x1 = R44B b x0 x1
    rw [e]
  | R45 x0 x1 x2 =>
    simp only [deps] at same
    have e := R45_reads a b dom
      (same "asOf" (by decide))
      (same "enabledIn" (by decide))
      (same "envelope" (by decide))
      (same "premise" (by decide))
      (same "ruleHead" (by decide))
      (same "scopeOf" (by decide))
      (same "statement" (by decide))
    change R45B a x0 x1 x2 = R45B b x0 x1 x2
    rw [e]
  | R46 x0 x1 x2 =>
    simp only [deps] at same
    have e := R46_reads a b dom
      (same "asOf" (by decide))
      (same "enabledIn" (by decide))
      (same "envelope" (by decide))
      (same "scopeOf" (by decide))
      (same "statement" (by decide))
    change R46B a x0 x1 x2 = R46B b x0 x1 x2
    rw [e]
  | R47 x0 x1 =>
    simp only [deps] at same
    have e := R47_reads a b dom
      (same "asOf" (by decide))
      (same "enabledIn" (by decide))
      (same "envelope" (by decide))
      (same "premise" (by decide))
      (same "ruleHead" (by decide))
      (same "scopeOf" (by decide))
      (same "statement" (by decide))
    change R47B a x0 x1 = R47B b x0 x1
    rw [e]
  | R48 x0 x1 x2 =>
    simp only [deps] at same
    have e := R48_reads a b dom
      (same "baseline" (by decide))
      (same "manifestAt" (by decide))
      (same "proposed" (by decide))
    change R48B a x0 x1 x2 = R48B b x0 x1 x2
    rw [e]
  | R49 x0 x1 x2 x3 =>
    simp only [deps] at same
    have e := R49_reads a b dom
      (same "asOf" (by decide))
      (same "baseline" (by decide))
      (same "envelope" (by decide))
      (same "judgement" (by decide))
      (same "manifestAt" (by decide))
      (same "proposed" (by decide))
    change R49B a x0 x1 x2 x3 = R49B b x0 x1 x2 x3
    rw [e]
  | R50 x0 x1 x2 =>
    simp only [deps] at same
    have e := R50_reads a b dom
      (same "baseline" (by decide))
      (same "declKind" (by decide))
      (same "feature" (by decide))
      (same "manifestAt" (by decide))
      (same "proposed" (by decide))
      (same "weights" (by decide))
    change R50B a x0 x1 x2 = R50B b x0 x1 x2
    rw [e]
  | R51 x0 x1 x2 =>
    simp only [deps] at same
    have e := R51_reads a b dom
      (same "asOf" (by decide))
      (same "baseline" (by decide))
      (same "enabledIn" (by decide))
      (same "envelope" (by decide))
      (same "manifestAt" (by decide))
      (same "proposed" (by decide))
      (same "scopeOf" (by decide))
      (same "statement" (by decide))
    change R51B a x0 x1 x2 = R51B b x0 x1 x2
    rw [e]
  | R52 x0 x1 =>
    simp only [deps] at same
    have e := R52_reads a b dom
      (same "asOf" (by decide))
      (same "attributeAt" (by decide))
      (same "baseline" (by decide))
      (same "enabledIn" (by decide))
      (same "envelope" (by decide))
      (same "manifestAt" (by decide))
      (same "probe" (by decide))
      (same "proposed" (by decide))
      (same "queryStep" (by decide))
      (same "rangeKey" (by decide))
      (same "scopeOf" (by decide))
      (same "statement" (by decide))
    change R52B a x0 x1 = R52B b x0 x1
    rw [e]
  | R53 x0 x1 =>
    simp only [deps] at same
    have e := R53_reads a b dom
      (same "asOf" (by decide))
      (same "baseline" (by decide))
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "callArity" (by decide))
      (same "completeScope" (by decide))
      (same "envelope" (by decide))
      (same "expects" (by decide))
      (same "exported" (by decide))
      (same "fileIn" (by decide))
      (same "formalArity" (by decide))
      (same "judgement" (by decide))
      (same "lexical" (by decide))
      (same "manifestAt" (by decide))
      (same "memberOf" (by decide))
      (same "migrationAdvice" (by decide))
      (same "optionAt" (by decide))
      (same "parameterType" (by decide))
      (same "proposed" (by decide))
      (same "rangeAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "scopeFile" (by decide))
      (same "scopeLink" (by decide))
      (same "spelling" (by decide))
      (same "targetUnit" (by decide))
      (same "validTarget" (by decide))
    change R53B a x0 x1 = R53B b x0 x1
    rw [e]
  | R54 x0 x1 x2 =>
    simp only [deps] at same
    have e := R54_reads a b dom
      (same "asOf" (by decide))
      (same "baseline" (by decide))
      (same "enabledIn" (by decide))
      (same "envelope" (by decide))
      (same "manifestAt" (by decide))
      (same "proposed" (by decide))
      (same "scopeOf" (by decide))
      (same "statement" (by decide))
    change R54B a x0 x1 x2 = R54B b x0 x1 x2
    rw [e]
  | R55 x0 x1 x2 =>
    simp only [deps] at same
    have e := R55_reads a b dom
      (same "completeRanges" (by decide))
      (same "docRange" (by decide))
      (same "releaseNo" (by decide))
    change R55B a x0 x1 x2 = R55B b x0 x1 x2
    rw [e]
  | R56 x0 x1 x2 =>
    simp only [deps] at same
    have e := R56_reads a b dom
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "callArity" (by decide))
      (same "completeRanges" (by decide))
      (same "completeScope" (by decide))
      (same "docRange" (by decide))
      (same "expects" (by decide))
      (same "exported" (by decide))
      (same "fileIn" (by decide))
      (same "formalArity" (by decide))
      (same "lexical" (by decide))
      (same "linkToken" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "parameterType" (by decide))
      (same "rangeAt" (by decide))
      (same "rangeAtDoc" (by decide))
      (same "releaseNo" (by decide))
      (same "requiresFlag" (by decide))
      (same "scopeFile" (by decide))
      (same "scopeLink" (by decide))
      (same "sectionAnchor" (by decide))
      (same "spelling" (by decide))
      (same "targetUnit" (by decide))
      (same "textRef" (by decide))
      (same "validTarget" (by decide))
    change R56B a x0 x1 x2 = R56B b x0 x1 x2
    rw [e]
  | R57 x0 x1 x2 =>
    simp only [deps] at same
    have e := R57_reads a b dom
      (same "baseClause" (by decide))
      (same "bodyScope" (by decide))
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "callArity" (by decide))
      (same "calleeName" (by decide))
      (same "completeRanges" (by decide))
      (same "completeScope" (by decide))
      (same "concrete" (by decide))
      (same "docRange" (by decide))
      (same "enclosing" (by decide))
      (same "exampleSite" (by decide))
      (same "expects" (by decide))
      (same "exported" (by decide))
      (same "fileIn" (by decide))
      (same "formalArity" (by decide))
      (same "headToken" (by decide))
      (same "lexical" (by decide))
      (same "literalType" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "parameterType" (by decide))
      (same "rangeAt" (by decide))
      (same "rangeAtDoc" (by decide))
      (same "receiverAt" (by decide))
      (same "releaseNo" (by decide))
      (same "renderedType" (by decide))
      (same "requiresFlag" (by decide))
      (same "sameType" (by decide))
      (same "scopeFile" (by decide))
      (same "scopeLink" (by decide))
      (same "sealedType" (by decide))
      (same "slotKey" (by decide))
      (same "spelling" (by decide))
      (same "staticMethod" (by decide))
      (same "syntaxChild" (by decide))
      (same "targetUnit" (by decide))
      (same "tokenRole" (by decide))
      (same "typeArgs" (by decide))
      (same "typeDecl" (by decide))
      (same "typeVariable" (by decide))
      (same "validTarget" (by decide))
    change R57B a x0 x1 x2 = R57B b x0 x1 x2
    rw [e]
  | R58 x0 x1 x2 =>
    simp only [deps] at same
    have e := R58_reads a b dom
      (same "asOf" (by decide))
      (same "envelope" (by decide))
      (same "mappingRecord" (by decide))
    change R58B a x0 x1 x2 = R58B b x0 x1 x2
    rw [e]
  | R59 x0 x1 x2 =>
    simp only [deps] at same
    have e := R59_reads a b dom
      (same "asOf" (by decide))
      (same "enabledIn" (by decide))
      (same "envelope" (by decide))
      (same "eventRow" (by decide))
      (same "expectsEffect" (by decide))
      (same "instanceBuild" (by decide))
      (same "observation" (by decide))
      (same "parentInput" (by decide))
      (same "scopeOf" (by decide))
      (same "snapshotBuild" (by decide))
      (same "statement" (by decide))
    change R59B a x0 x1 x2 = R59B b x0 x1 x2
    rw [e]
  | R60 x0 x1 x2 x3 =>
    simp only [deps] at same
    have e := R60_reads a b dom
      (same "clauseSpan" (by decide))
      (same "completeRanges" (by decide))
      (same "contractRow" (by decide))
      (same "docRange" (by decide))
      (same "normative" (by decide))
      (same "rangeAtDoc" (by decide))
      (same "releaseNo" (by decide))
      (same "subjectOf" (by decide))
    change R60B a x0 x1 x2 x3 = R60B b x0 x1 x2 x3
    rw [e]
  | R61 x0 x1 x2 x3 =>
    simp only [deps] at same
    have e := R61_reads a b dom
      (same "candidateItem" (by decide))
      (same "category" (by decide))
      (same "completeRanges" (by decide))
      (same "docRange" (by decide))
      (same "published" (by decide))
      (same "rangeAtDoc" (by decide))
      (same "rejected" (by decide))
      (same "releaseNo" (by decide))
      (same "tagAt" (by decide))
      (same "taskInput" (by decide))
    change R61B a x0 x1 x2 x3 = R61B b x0 x1 x2 x3
    rw [e]
  | R62 x0 x1 x2 x3 x4 x5 =>
    simp only [deps] at same
    have e := R62_reads a b dom
      (same "adopted" (by decide))
      (same "asOf" (by decide))
      (same "completeRanges" (by decide))
      (same "decisionObject" (by decide))
      (same "directQuote" (by decide))
      (same "docRange" (by decide))
      (same "enabledIn" (by decide))
      (same "envelope" (by decide))
      (same "quotedAt" (by decide))
      (same "rangeAtDoc" (by decide))
      (same "reasonStatement" (by decide))
      (same "releaseNo" (by decide))
      (same "scopeOf" (by decide))
      (same "statement" (by decide))
    change R62B a x0 x1 x2 x3 x4 x5 = R62B b x0 x1 x2 x3 x4 x5
    rw [e]
  | R63 x0 x1 x2 =>
    simp only [deps] at same
    have e := R63_reads a b dom
      (same "asOf" (by decide))
      (same "completeRanges" (by decide))
      (same "docRange" (by decide))
      (same "envelope" (by decide))
      (same "releaseNo" (by decide))
      (same "replacement" (by decide))
    change R63B a x0 x1 x2 = R63B b x0 x1 x2
    rw [e]
  | R64 x0 x1 x2 =>
    simp only [deps] at same
    have e := R64_reads a b dom
      (same "asOf" (by decide))
      (same "attributeAt" (by decide))
      (same "baseline" (by decide))
      (same "candidateItem" (by decide))
      (same "category" (by decide))
      (same "completeRanges" (by decide))
      (same "docRange" (by decide))
      (same "enabledIn" (by decide))
      (same "envelope" (by decide))
      (same "manifestAt" (by decide))
      (same "probe" (by decide))
      (same "proposed" (by decide))
      (same "published" (by decide))
      (same "queryStep" (by decide))
      (same "rangeAtDoc" (by decide))
      (same "rangeKey" (by decide))
      (same "rejected" (by decide))
      (same "releaseNo" (by decide))
      (same "scopeOf" (by decide))
      (same "statement" (by decide))
      (same "tagAt" (by decide))
      (same "taskInput" (by decide))
      (same "tracks" (by decide))
    change R64B a x0 x1 x2 = R64B b x0 x1 x2
    rw [e]
  | R65 x0 x1 x2 x3 x4 =>
    simp only [deps] at same
    have e := R65_reads a b dom
      (same "captured" (by decide))
      (same "coveredInstance" (by decide))
      (same "eventKey" (by decide))
      (same "eventRow" (by decide))
      (same "fullCapture" (by decide))
    change R65B a x0 x1 x2 x3 x4 = R65B b x0 x1 x2 x3 x4
    rw [e]
  | R66 x0 x1 =>
    simp only [deps] at same
    have e := R66_reads a b dom
      (same "closedGroup" (by decide))
      (same "eventRow" (by decide))
      (same "parentInput" (by decide))
    change R66B a x0 x1 = R66B b x0 x1
    rw [e]
  | R67 x0 x1 x2 x3 =>
    simp only [deps] at same
    have e := R67_reads a b dom
      (same "arguesAgainst" (by decide))
      (same "asOf" (by decide))
      (same "considered" (by decide))
      (same "enabledIn" (by decide))
      (same "envelope" (by decide))
      (same "scopeOf" (by decide))
      (same "statement" (by decide))
    change R67B a x0 x1 x2 x3 = R67B b x0 x1 x2 x3
    rw [e]
  | R68 x0 x1 x2 =>
    simp only [deps] at same
    have e := R68_reads a b dom
      (same "candidateAt" (by decide))
      (same "candidateItem" (by decide))
      (same "published" (by decide))
      (same "rejected" (by decide))
      (same "taskInput" (by decide))
    change R68B a x0 x1 x2 = R68B b x0 x1 x2
    rw [e]
  | R69 x0 x1 x2 =>
    simp only [deps] at same
    have e := R69_reads a b dom
      (same "candidateAt" (by decide))
      (same "candidateItem" (by decide))
      (same "completeCandidates" (by decide))
      (same "completeRanges" (by decide))
      (same "docRange" (by decide))
      (same "published" (by decide))
      (same "rangeAtDoc" (by decide))
      (same "rejected" (by decide))
      (same "releaseNo" (by decide))
      (same "taskInput" (by decide))
    change R69B a x0 x1 x2 = R69B b x0 x1 x2
    rw [e]
  | R70 x0 x1 =>
    simp only [deps] at same
    have e := R70_reads a b dom
      (same "asOf" (by decide))
      (same "baseline" (by decide))
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "callArity" (by decide))
      (same "completeOccurrenceMap" (by decide))
      (same "completeScope" (by decide))
      (same "envelope" (by decide))
      (same "expects" (by decide))
      (same "exported" (by decide))
      (same "fileIn" (by decide))
      (same "formalArity" (by decide))
      (same "judgement" (by decide))
      (same "lexical" (by decide))
      (same "manifestAt" (by decide))
      (same "memberOf" (by decide))
      (same "occurrenceKey" (by decide))
      (same "optionAt" (by decide))
      (same "parameterType" (by decide))
      (same "proposed" (by decide))
      (same "rangeAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "scopeFile" (by decide))
      (same "scopeLink" (by decide))
      (same "spelling" (by decide))
      (same "targetUnit" (by decide))
      (same "validTarget" (by decide))
    change R70B a x0 x1 = R70B b x0 x1
    rw [e]
  | R71 x0 x1 x2 x3 =>
    simp only [deps] at same
    have e := R71_reads a b dom
      (same "asOf" (by decide))
      (same "baseline" (by decide))
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "callArity" (by decide))
      (same "completeDomain" (by decide))
      (same "completeScope" (by decide))
      (same "envelope" (by decide))
      (same "expects" (by decide))
      (same "exported" (by decide))
      (same "fileIn" (by decide))
      (same "formalArity" (by decide))
      (same "judgement" (by decide))
      (same "lexical" (by decide))
      (same "manifestAt" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "parameterType" (by decide))
      (same "postCase" (by decide))
      (same "preCase" (by decide))
      (same "proposed" (by decide))
      (same "rangeAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "scopeFile" (by decide))
      (same "scopeLink" (by decide))
      (same "spelling" (by decide))
      (same "targetUnit" (by decide))
      (same "validTarget" (by decide))
    change R71B a x0 x1 x2 x3 = R71B b x0 x1 x2 x3
    rw [e]
  | R72 x0 x1 x2 =>
    simp only [deps] at same
    have e := R72_reads a b dom
      (same "postCase" (by decide))
      (same "preCase" (by decide))
    change R72B a x0 x1 x2 = R72B b x0 x1 x2
    rw [e]
  | R73 x0 x1 x2 =>
    simp only [deps] at same
    have e := R73_reads a b dom
      (same "asOf" (by decide))
      (same "envelope" (by decide))
      (same "mappingRecord" (by decide))
    change R73B a x0 x1 x2 = R73B b x0 x1 x2
    rw [e]
  | R74 x0 x1 x2 x3 =>
    simp only [deps] at same
    have e := R74_reads a b dom
      (same "adopted" (by decide))
      (same "asOf" (by decide))
      (same "completeRanges" (by decide))
      (same "decisionObject" (by decide))
      (same "dependsOn" (by decide))
      (same "directQuote" (by decide))
      (same "docRange" (by decide))
      (same "enabledIn" (by decide))
      (same "envelope" (by decide))
      (same "quotedAt" (by decide))
      (same "rangeAtDoc" (by decide))
      (same "reasonStatement" (by decide))
      (same "releaseNo" (by decide))
      (same "scopeOf" (by decide))
      (same "statement" (by decide))
    change R74B a x0 x1 x2 x3 = R74B b x0 x1 x2 x3
    rw [e]
  | R75 x0 x1 x2 =>
    simp only [deps] at same
    have e := R75_reads a b dom
      (same "asOf" (by decide))
      (same "baseline" (by decide))
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "callArity" (by decide))
      (same "completeDocRefs" (by decide))
      (same "completeOccurrenceMap" (by decide))
      (same "completeRanges" (by decide))
      (same "completeScope" (by decide))
      (same "docRange" (by decide))
      (same "envelope" (by decide))
      (same "expects" (by decide))
      (same "exported" (by decide))
      (same "fileIn" (by decide))
      (same "formalArity" (by decide))
      (same "judgement" (by decide))
      (same "lexical" (by decide))
      (same "linkToken" (by decide))
      (same "manifestAt" (by decide))
      (same "memberOf" (by decide))
      (same "optionAt" (by decide))
      (same "parameterType" (by decide))
      (same "proposed" (by decide))
      (same "rangeAt" (by decide))
      (same "rangeAtDoc" (by decide))
      (same "releaseNo" (by decide))
      (same "requiresFlag" (by decide))
      (same "scopeFile" (by decide))
      (same "scopeLink" (by decide))
      (same "sectionAnchor" (by decide))
      (same "spelling" (by decide))
      (same "targetUnit" (by decide))
      (same "textRef" (by decide))
      (same "validTarget" (by decide))
    change R75B a x0 x1 x2 = R75B b x0 x1 x2
    rw [e]
  | R76 x0 x1 x2 =>
    simp only [deps] at same
    have e := R76_reads a b dom
      (same "candidateItem" (by decide))
      (same "failedTask" (by decide))
      (same "finished" (by decide))
      (same "pending" (by decide))
      (same "published" (by decide))
    change R76B a x0 x1 x2 = R76B b x0 x1 x2
    rw [e]
  | R77 x0 x1 =>
    simp only [deps] at same
    have e := R77_reads a b dom
      (same "candidateItem" (by decide))
      (same "failedTask" (by decide))
      (same "finished" (by decide))
      (same "pending" (by decide))
      (same "published" (by decide))
    change R77B a x0 x1 = R77B b x0 x1
    rw [e]
  | R78 x0 x1 =>
    simp only [deps] at same
    have e := R78_reads a b dom
      (same "asOf" (by decide))
      (same "enabledIn" (by decide))
      (same "envelope" (by decide))
      (same "premise" (by decide))
      (same "ruleHead" (by decide))
      (same "scopeOf" (by decide))
      (same "statement" (by decide))
    change R78B a x0 x1 = R78B b x0 x1
    rw [e]
  | R79 x0 x1 x2 x3 x4 =>
    simp only [deps] at same
    have e := R79_reads a b dom
      (same "asOf" (by decide))
      (same "enabledIn" (by decide))
      (same "envelope" (by decide))
      (same "reasonStatement" (by decide))
      (same "scopeOf" (by decide))
    change R79B a x0 x1 x2 x3 x4 = R79B b x0 x1 x2 x3 x4
    rw [e]
  | R80 x0 x1 x2 x3 x4 x5 x6 =>
    simp only [deps] at same
    have e := R80_reads a b dom
      (same "adopted" (by decide))
      (same "asOf" (by decide))
      (same "completeRanges" (by decide))
      (same "decisionObject" (by decide))
      (same "directQuote" (by decide))
      (same "docRange" (by decide))
      (same "enabledIn" (by decide))
      (same "envelope" (by decide))
      (same "quotedAt" (by decide))
      (same "rangeAtDoc" (by decide))
      (same "reasonStatement" (by decide))
      (same "releaseNo" (by decide))
      (same "scopeOf" (by decide))
      (same "statement" (by decide))
    change R80B a x0 x1 x2 x3 x4 x5 x6 = R80B b x0 x1 x2 x3 x4 x5 x6
    rw [e]
  | R81 x0 x1 x2 x3 =>
    simp only [deps] at same
    have e := R81_reads a b dom
      (same "closedGroup" (by decide))
      (same "correlation" (by decide))
      (same "eventRow" (by decide))
      (same "observation" (by decide))
      (same "parentInput" (by decide))
    change R81B a x0 x1 x2 x3 = R81B b x0 x1 x2 x3
    rw [e]
  | R82 x0 x1 x2 x3 =>
    simp only [deps] at same
    have e := R82_reads a b dom
      (same "closedGroup" (by decide))
      (same "correlation" (by decide))
      (same "eventRow" (by decide))
      (same "observation" (by decide))
      (same "parentInput" (by decide))
    change R82B a x0 x1 x2 x3 = R82B b x0 x1 x2 x3
    rw [e]
  | R83 x0 x1 x2 =>
    simp only [deps] at same
    have e := R83_reads a b dom
      (same "asOf" (by decide))
      (same "baseline" (by decide))
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "callArity" (by decide))
      (same "completeScope" (by decide))
      (same "envelope" (by decide))
      (same "expects" (by decide))
      (same "exported" (by decide))
      (same "fileIn" (by decide))
      (same "formalArity" (by decide))
      (same "judgement" (by decide))
      (same "lexical" (by decide))
      (same "manifestAt" (by decide))
      (same "memberOf" (by decide))
      (same "migrationAdvice" (by decide))
      (same "optionAt" (by decide))
      (same "parameterType" (by decide))
      (same "proposed" (by decide))
      (same "rangeAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "scopeFile" (by decide))
      (same "scopeLink" (by decide))
      (same "spelling" (by decide))
      (same "targetUnit" (by decide))
      (same "validTarget" (by decide))
    change R83B a x0 x1 x2 = R83B b x0 x1 x2
    rw [e]
  | R84 x0 x1 =>
    simp only [deps] at same
    have e := R84_reads a b dom
      (same "asOf" (by decide))
      (same "baseline" (by decide))
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "callArity" (by decide))
      (same "completeScope" (by decide))
      (same "envelope" (by decide))
      (same "expects" (by decide))
      (same "exported" (by decide))
      (same "fileIn" (by decide))
      (same "formalArity" (by decide))
      (same "judgement" (by decide))
      (same "lexical" (by decide))
      (same "manifestAt" (by decide))
      (same "memberOf" (by decide))
      (same "migrationAdvice" (by decide))
      (same "optionAt" (by decide))
      (same "parameterType" (by decide))
      (same "proposed" (by decide))
      (same "rangeAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "scopeFile" (by decide))
      (same "scopeLink" (by decide))
      (same "spelling" (by decide))
      (same "targetUnit" (by decide))
      (same "validTarget" (by decide))
    change R84B a x0 x1 = R84B b x0 x1
    rw [e]
  | R85 x0 x1 =>
    simp only [deps] at same
    have e := R85_reads a b dom
      (same "asOf" (by decide))
      (same "baseline" (by decide))
      (same "buildPath" (by decide))
      (same "byteSize" (by decide))
      (same "callArity" (by decide))
      (same "completeScope" (by decide))
      (same "envelope" (by decide))
      (same "expects" (by decide))
      (same "exported" (by decide))
      (same "fileIn" (by decide))
      (same "formalArity" (by decide))
      (same "judgement" (by decide))
      (same "lexical" (by decide))
      (same "manifestAt" (by decide))
      (same "memberOf" (by decide))
      (same "migrationAdvice" (by decide))
      (same "optionAt" (by decide))
      (same "parameterType" (by decide))
      (same "proposed" (by decide))
      (same "rangeAt" (by decide))
      (same "requiresFlag" (by decide))
      (same "scopeFile" (by decide))
      (same "scopeLink" (by decide))
      (same "spelling" (by decide))
      (same "targetUnit" (by decide))
      (same "validTarget" (by decide))
    change R85B a x0 x1 = R85B b x0 x1
    rw [e]

end TriAI.Support
