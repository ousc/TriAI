import TriAI.E2EB
import TriAI.Balanced

namespace TriAI.E2E

set_option maxHeartbeats 3000000


-- 控制、到达定义与局部表达式操作数。
def localFlowP (db : Base) (t x y : Nat) : Prop :=
  ((R23P db t x y) ∨ (∃ o ∈ db.ids, (∃ f ∈ db.ids, (R25P db t x y o f))) ∨ (∃ role ∈ db.ids, ((R20P db t y role) ∧ (fact db "operandAt" [y, x]) ∧ (fact db "pureRole" [role]))))

def localFlowB (db : Base) (t x y : Nat) : Bool :=
  ((R23B db t x y) || (someId db (fun o => (someId db (fun f => (R25B db t x y o f))))) || (someId db (fun role => ((R20B db t y role) && (scan db "operandAt" [y, x]) && (scan db "pureRole" [role])))))

theorem localFlow_correct (db : Base) (t x y : Nat) :
    localFlowB db t x y = true ↔ localFlowP db t x y := by
  simp only [localFlowB, localFlowP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R20_correct, R23_correct, R25_correct]

-- Changing any other base tables preserves this answer.
theorem localFlow_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_adjacentStmt : scan db "adjacentStmt" = scan alt "adjacentStmt")
    (h_allocation : scan db "allocation" = scan alt "allocation")
    (h_assignVar : scan db "assignVar" = scan alt "assignVar")
    (h_branchArm : scan db "branchArm" = scan alt "branchArm")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_exitOf : scan db "exitOf" = scan alt "exitOf")
    (h_fallsThrough : scan db "fallsThrough" = scan alt "fallsThrough")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_handler : scan db "handler" = scan alt "handler")
    (h_jumpTo : scan db "jumpTo" = scan alt "jumpTo")
    (h_labelDef : scan db "labelDef" = scan alt "labelDef")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_operand : scan db "operand" = scan alt "operand")
    (h_operandAt : scan db "operandAt" = scan alt "operandAt")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_pureRole : scan db "pureRole" = scan alt "pureRole")
    (h_raises : scan db "raises" = scan alt "raises")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_singletonObject : scan db "singletonObject" = scan alt "singletonObject")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_unconditional : scan db "unconditional" = scan alt "unconditional")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    localFlowB db = localFlowB alt := by
  funext t x y
  simp only [localFlowB,
    someId,
    _domainEq,
    (R20_reads db alt _domainEq h_buildPath h_byteSize h_fileIn h_memberOf h_optionAt h_rangeAt h_requiresFlag h_targetUnit h_tokenRole h_validTarget),
    (R23_reads db alt _domainEq h_adjacentStmt h_branchArm h_buildPath h_byteSize h_exitOf h_fallsThrough h_fileIn h_handler h_jumpTo h_labelDef h_memberOf h_optionAt h_raises h_rangeAt h_requiresFlag h_targetUnit h_tokenRole h_validTarget),
    (R25_reads db alt _domainEq h_adjacentStmt h_allocation h_assignVar h_branchArm h_buildPath h_byteSize h_fallsThrough h_fileIn h_handler h_jumpTo h_labelDef h_memberOf h_operand h_optionAt h_raises h_rangeAt h_requiresFlag h_singletonObject h_targetUnit h_tokenRole h_unconditional h_validTarget),
    h_operandAt,
    h_pureRole]

-- 按调用点进入形参。
def enterCallP (db : Base) (t site x y : Nat) : Prop :=
  (∃ method ∈ db.ids, (R26P db t site x method y))

def enterCallB (db : Base) (t site x y : Nat) : Bool :=
  (someId db (fun method => (R26B db t site x method y)))

theorem enterCall_correct (db : Base) (t site x y : Nat) :
    enterCallB db t site x y = true ↔ enterCallP db t site x y := by
  simp only [enterCallB, enterCallP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R26_correct]

-- Changing any other base tables preserves this answer.
theorem enterCall_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_baseClause : scan db "baseClause" = scan alt "baseClause")
    (h_bodyScope : scan db "bodyScope" = scan alt "bodyScope")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_callArity : scan db "callArity" = scan alt "callArity")
    (h_calleeName : scan db "calleeName" = scan alt "calleeName")
    (h_childAt : scan db "childAt" = scan alt "childAt")
    (h_completeScope : scan db "completeScope" = scan alt "completeScope")
    (h_concrete : scan db "concrete" = scan alt "concrete")
    (h_enclosing : scan db "enclosing" = scan alt "enclosing")
    (h_expects : scan db "expects" = scan alt "expects")
    (h_exported : scan db "exported" = scan alt "exported")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_formalArity : scan db "formalArity" = scan alt "formalArity")
    (h_formalAt : scan db "formalAt" = scan alt "formalAt")
    (h_headToken : scan db "headToken" = scan alt "headToken")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_literalType : scan db "literalType" = scan alt "literalType")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_parameterType : scan db "parameterType" = scan alt "parameterType")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_receiverAt : scan db "receiverAt" = scan alt "receiverAt")
    (h_renderedType : scan db "renderedType" = scan alt "renderedType")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_sameType : scan db "sameType" = scan alt "sameType")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_sealedType : scan db "sealedType" = scan alt "sealedType")
    (h_slotKey : scan db "slotKey" = scan alt "slotKey")
    (h_spelling : scan db "spelling" = scan alt "spelling")
    (h_staticMethod : scan db "staticMethod" = scan alt "staticMethod")
    (h_syntaxChild : scan db "syntaxChild" = scan alt "syntaxChild")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_typeArgs : scan db "typeArgs" = scan alt "typeArgs")
    (h_typeDecl : scan db "typeDecl" = scan alt "typeDecl")
    (h_typeVariable : scan db "typeVariable" = scan alt "typeVariable")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    enterCallB db = enterCallB alt := by
  funext t site x y
  simp only [enterCallB,
    someId,
    _domainEq,
    (R26_reads db alt _domainEq h_baseClause h_bodyScope h_buildPath h_byteSize h_callArity h_calleeName h_childAt h_completeScope h_concrete h_enclosing h_expects h_exported h_fileIn h_formalArity h_formalAt h_headToken h_lexical h_literalType h_memberOf h_optionAt h_parameterType h_rangeAt h_receiverAt h_renderedType h_requiresFlag h_sameType h_scopeFile h_scopeLink h_sealedType h_slotKey h_spelling h_staticMethod h_syntaxChild h_targetUnit h_tokenRole h_typeArgs h_typeDecl h_typeVariable h_validTarget)]

-- 从被调输出回到对应调用点。
def leaveCallP (db : Base) (t site x y : Nat) : Prop :=
  (∃ method ∈ db.ids, ((R18P db t site method) ∧ (fact db "outputOf" [method, x]) ∧ (fact db "returnSlot" [site, y])))

def leaveCallB (db : Base) (t site x y : Nat) : Bool :=
  (someId db (fun method => ((R18B db t site method) && (scan db "outputOf" [method, x]) && (scan db "returnSlot" [site, y]))))

theorem leaveCall_correct (db : Base) (t site x y : Nat) :
    leaveCallB db t site x y = true ↔ leaveCallP db t site x y := by
  simp only [leaveCallB, leaveCallP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R18_correct]

-- Changing any other base tables preserves this answer.
theorem leaveCall_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_baseClause : scan db "baseClause" = scan alt "baseClause")
    (h_bodyScope : scan db "bodyScope" = scan alt "bodyScope")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_callArity : scan db "callArity" = scan alt "callArity")
    (h_calleeName : scan db "calleeName" = scan alt "calleeName")
    (h_completeScope : scan db "completeScope" = scan alt "completeScope")
    (h_concrete : scan db "concrete" = scan alt "concrete")
    (h_enclosing : scan db "enclosing" = scan alt "enclosing")
    (h_expects : scan db "expects" = scan alt "expects")
    (h_exported : scan db "exported" = scan alt "exported")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_formalArity : scan db "formalArity" = scan alt "formalArity")
    (h_headToken : scan db "headToken" = scan alt "headToken")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_literalType : scan db "literalType" = scan alt "literalType")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_outputOf : scan db "outputOf" = scan alt "outputOf")
    (h_parameterType : scan db "parameterType" = scan alt "parameterType")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_receiverAt : scan db "receiverAt" = scan alt "receiverAt")
    (h_renderedType : scan db "renderedType" = scan alt "renderedType")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_returnSlot : scan db "returnSlot" = scan alt "returnSlot")
    (h_sameType : scan db "sameType" = scan alt "sameType")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_sealedType : scan db "sealedType" = scan alt "sealedType")
    (h_slotKey : scan db "slotKey" = scan alt "slotKey")
    (h_spelling : scan db "spelling" = scan alt "spelling")
    (h_staticMethod : scan db "staticMethod" = scan alt "staticMethod")
    (h_syntaxChild : scan db "syntaxChild" = scan alt "syntaxChild")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_typeArgs : scan db "typeArgs" = scan alt "typeArgs")
    (h_typeDecl : scan db "typeDecl" = scan alt "typeDecl")
    (h_typeVariable : scan db "typeVariable" = scan alt "typeVariable")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    leaveCallB db = leaveCallB alt := by
  funext t site x y
  simp only [leaveCallB,
    someId,
    _domainEq,
    (R18_reads db alt _domainEq h_baseClause h_bodyScope h_buildPath h_byteSize h_callArity h_calleeName h_completeScope h_concrete h_enclosing h_expects h_exported h_fileIn h_formalArity h_headToken h_lexical h_literalType h_memberOf h_optionAt h_parameterType h_rangeAt h_receiverAt h_renderedType h_requiresFlag h_sameType h_scopeFile h_scopeLink h_sealedType h_slotKey h_spelling h_staticMethod h_syntaxChild h_targetUnit h_tokenRole h_typeArgs h_typeDecl h_typeVariable h_validTarget),
    h_outputOf,
    h_returnSlot]

def balancedB (db : Base) (t x y : Nat) :=
  Balanced.run db.ids (localFlowB db t) (enterCallB db t) (leaveCallB db t)
    ((db.ids.length+2)*(db.ids.length+2)) x y
def balancedP (db : Base) (t x y : Nat) :=
  Balanced.Valid db.ids (localFlowP db t) (enterCallP db t) (leaveCallP db t) x y
theorem balanced_correct (db : Base) (t x y : Nat) :
    balancedB db t x y = true ↔ balancedP db t x y :=
  Balanced.full_ok db.ids _ _ _ _ _ _ (localFlow_correct db t) (enterCall_correct db t)
    (leaveCall_correct db t) x y

-- Changing any other base tables preserves this answer.
theorem balanced_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_adjacentStmt : scan db "adjacentStmt" = scan alt "adjacentStmt")
    (h_allocation : scan db "allocation" = scan alt "allocation")
    (h_assignVar : scan db "assignVar" = scan alt "assignVar")
    (h_baseClause : scan db "baseClause" = scan alt "baseClause")
    (h_bodyScope : scan db "bodyScope" = scan alt "bodyScope")
    (h_branchArm : scan db "branchArm" = scan alt "branchArm")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_callArity : scan db "callArity" = scan alt "callArity")
    (h_calleeName : scan db "calleeName" = scan alt "calleeName")
    (h_childAt : scan db "childAt" = scan alt "childAt")
    (h_completeScope : scan db "completeScope" = scan alt "completeScope")
    (h_concrete : scan db "concrete" = scan alt "concrete")
    (h_enclosing : scan db "enclosing" = scan alt "enclosing")
    (h_exitOf : scan db "exitOf" = scan alt "exitOf")
    (h_expects : scan db "expects" = scan alt "expects")
    (h_exported : scan db "exported" = scan alt "exported")
    (h_fallsThrough : scan db "fallsThrough" = scan alt "fallsThrough")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_formalArity : scan db "formalArity" = scan alt "formalArity")
    (h_formalAt : scan db "formalAt" = scan alt "formalAt")
    (h_handler : scan db "handler" = scan alt "handler")
    (h_headToken : scan db "headToken" = scan alt "headToken")
    (h_jumpTo : scan db "jumpTo" = scan alt "jumpTo")
    (h_labelDef : scan db "labelDef" = scan alt "labelDef")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_literalType : scan db "literalType" = scan alt "literalType")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_operand : scan db "operand" = scan alt "operand")
    (h_operandAt : scan db "operandAt" = scan alt "operandAt")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_outputOf : scan db "outputOf" = scan alt "outputOf")
    (h_parameterType : scan db "parameterType" = scan alt "parameterType")
    (h_pureRole : scan db "pureRole" = scan alt "pureRole")
    (h_raises : scan db "raises" = scan alt "raises")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_receiverAt : scan db "receiverAt" = scan alt "receiverAt")
    (h_renderedType : scan db "renderedType" = scan alt "renderedType")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_returnSlot : scan db "returnSlot" = scan alt "returnSlot")
    (h_sameType : scan db "sameType" = scan alt "sameType")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_sealedType : scan db "sealedType" = scan alt "sealedType")
    (h_singletonObject : scan db "singletonObject" = scan alt "singletonObject")
    (h_slotKey : scan db "slotKey" = scan alt "slotKey")
    (h_spelling : scan db "spelling" = scan alt "spelling")
    (h_staticMethod : scan db "staticMethod" = scan alt "staticMethod")
    (h_syntaxChild : scan db "syntaxChild" = scan alt "syntaxChild")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_typeArgs : scan db "typeArgs" = scan alt "typeArgs")
    (h_typeDecl : scan db "typeDecl" = scan alt "typeDecl")
    (h_typeVariable : scan db "typeVariable" = scan alt "typeVariable")
    (h_unconditional : scan db "unconditional" = scan alt "unconditional")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    balancedB db = balancedB alt := by
  funext t x y
  simp only [balancedB,
    someId,
    _domainEq,
    (enterCall_reads db alt _domainEq h_baseClause h_bodyScope h_buildPath h_byteSize h_callArity h_calleeName h_childAt h_completeScope h_concrete h_enclosing h_expects h_exported h_fileIn h_formalArity h_formalAt h_headToken h_lexical h_literalType h_memberOf h_optionAt h_parameterType h_rangeAt h_receiverAt h_renderedType h_requiresFlag h_sameType h_scopeFile h_scopeLink h_sealedType h_slotKey h_spelling h_staticMethod h_syntaxChild h_targetUnit h_tokenRole h_typeArgs h_typeDecl h_typeVariable h_validTarget),
    (leaveCall_reads db alt _domainEq h_baseClause h_bodyScope h_buildPath h_byteSize h_callArity h_calleeName h_completeScope h_concrete h_enclosing h_expects h_exported h_fileIn h_formalArity h_headToken h_lexical h_literalType h_memberOf h_optionAt h_outputOf h_parameterType h_rangeAt h_receiverAt h_renderedType h_requiresFlag h_returnSlot h_sameType h_scopeFile h_scopeLink h_sealedType h_slotKey h_spelling h_staticMethod h_syntaxChild h_targetUnit h_tokenRole h_typeArgs h_typeDecl h_typeVariable h_validTarget),
    (localFlow_reads db alt _domainEq h_adjacentStmt h_allocation h_assignVar h_branchArm h_buildPath h_byteSize h_exitOf h_fallsThrough h_fileIn h_handler h_jumpTo h_labelDef h_memberOf h_operand h_operandAt h_optionAt h_pureRole h_raises h_rangeAt h_requiresFlag h_singletonObject h_targetUnit h_tokenRole h_unconditional h_validTarget)]

-- 过程输入与输出之间的平衡依赖，允许嵌套、递归与零步。调用和返回按调用点配对。
def R27P (db : Base) (t fn x y : Nat) : Prop :=
  ((fact db "inputOf" [fn, x]) ∧ (fact db "outputOf" [fn, y]) ∧ (balancedP db t x y))

def R27B (db : Base) (t fn x y : Nat) : Bool :=
  ((scan db "inputOf" [fn, x]) && (scan db "outputOf" [fn, y]) && (balancedB db t x y))

theorem R27_correct (db : Base) (t fn x y : Nat) :
    R27B db t fn x y = true ↔ R27P db t fn x y := by
  simp only [R27B, R27P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, balanced_correct]

-- Changing any other base tables preserves this answer.
theorem R27_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_adjacentStmt : scan db "adjacentStmt" = scan alt "adjacentStmt")
    (h_allocation : scan db "allocation" = scan alt "allocation")
    (h_assignVar : scan db "assignVar" = scan alt "assignVar")
    (h_baseClause : scan db "baseClause" = scan alt "baseClause")
    (h_bodyScope : scan db "bodyScope" = scan alt "bodyScope")
    (h_branchArm : scan db "branchArm" = scan alt "branchArm")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_callArity : scan db "callArity" = scan alt "callArity")
    (h_calleeName : scan db "calleeName" = scan alt "calleeName")
    (h_childAt : scan db "childAt" = scan alt "childAt")
    (h_completeScope : scan db "completeScope" = scan alt "completeScope")
    (h_concrete : scan db "concrete" = scan alt "concrete")
    (h_enclosing : scan db "enclosing" = scan alt "enclosing")
    (h_exitOf : scan db "exitOf" = scan alt "exitOf")
    (h_expects : scan db "expects" = scan alt "expects")
    (h_exported : scan db "exported" = scan alt "exported")
    (h_fallsThrough : scan db "fallsThrough" = scan alt "fallsThrough")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_formalArity : scan db "formalArity" = scan alt "formalArity")
    (h_formalAt : scan db "formalAt" = scan alt "formalAt")
    (h_handler : scan db "handler" = scan alt "handler")
    (h_headToken : scan db "headToken" = scan alt "headToken")
    (h_inputOf : scan db "inputOf" = scan alt "inputOf")
    (h_jumpTo : scan db "jumpTo" = scan alt "jumpTo")
    (h_labelDef : scan db "labelDef" = scan alt "labelDef")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_literalType : scan db "literalType" = scan alt "literalType")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_operand : scan db "operand" = scan alt "operand")
    (h_operandAt : scan db "operandAt" = scan alt "operandAt")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_outputOf : scan db "outputOf" = scan alt "outputOf")
    (h_parameterType : scan db "parameterType" = scan alt "parameterType")
    (h_pureRole : scan db "pureRole" = scan alt "pureRole")
    (h_raises : scan db "raises" = scan alt "raises")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_receiverAt : scan db "receiverAt" = scan alt "receiverAt")
    (h_renderedType : scan db "renderedType" = scan alt "renderedType")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_returnSlot : scan db "returnSlot" = scan alt "returnSlot")
    (h_sameType : scan db "sameType" = scan alt "sameType")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_sealedType : scan db "sealedType" = scan alt "sealedType")
    (h_singletonObject : scan db "singletonObject" = scan alt "singletonObject")
    (h_slotKey : scan db "slotKey" = scan alt "slotKey")
    (h_spelling : scan db "spelling" = scan alt "spelling")
    (h_staticMethod : scan db "staticMethod" = scan alt "staticMethod")
    (h_syntaxChild : scan db "syntaxChild" = scan alt "syntaxChild")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_typeArgs : scan db "typeArgs" = scan alt "typeArgs")
    (h_typeDecl : scan db "typeDecl" = scan alt "typeDecl")
    (h_typeVariable : scan db "typeVariable" = scan alt "typeVariable")
    (h_unconditional : scan db "unconditional" = scan alt "unconditional")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R27B db = R27B alt := by
  funext t fn x y
  simp only [R27B,
    someId,
    _domainEq,
    (balanced_reads db alt _domainEq h_adjacentStmt h_allocation h_assignVar h_baseClause h_bodyScope h_branchArm h_buildPath h_byteSize h_callArity h_calleeName h_childAt h_completeScope h_concrete h_enclosing h_exitOf h_expects h_exported h_fallsThrough h_fileIn h_formalArity h_formalAt h_handler h_headToken h_jumpTo h_labelDef h_lexical h_literalType h_memberOf h_operand h_operandAt h_optionAt h_outputOf h_parameterType h_pureRole h_raises h_rangeAt h_receiverAt h_renderedType h_requiresFlag h_returnSlot h_sameType h_scopeFile h_scopeLink h_sealedType h_singletonObject h_slotKey h_spelling h_staticMethod h_syntaxChild h_targetUnit h_tokenRole h_typeArgs h_typeDecl h_typeVariable h_unconditional h_validTarget),
    h_inputOf,
    h_outputOf]

-- 正反同栈切片。只允许平衡路径，不含任意未返回前缀。
def R28P (db : Base) (t direction x y : Nat) : Prop :=
  (((direction = 0) ∧ (balancedP db t x y)) ∨ ((direction = 1) ∧ (balancedP db t y x)))

def R28B (db : Base) (t direction x y : Nat) : Bool :=
  (((decide (direction = 0)) && (balancedB db t x y)) || ((decide (direction = 1)) && (balancedB db t y x)))

theorem R28_correct (db : Base) (t direction x y : Nat) :
    R28B db t direction x y = true ↔ R28P db t direction x y := by
  simp only [R28B, R28P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, balanced_correct]

-- Changing any other base tables preserves this answer.
theorem R28_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_adjacentStmt : scan db "adjacentStmt" = scan alt "adjacentStmt")
    (h_allocation : scan db "allocation" = scan alt "allocation")
    (h_assignVar : scan db "assignVar" = scan alt "assignVar")
    (h_baseClause : scan db "baseClause" = scan alt "baseClause")
    (h_bodyScope : scan db "bodyScope" = scan alt "bodyScope")
    (h_branchArm : scan db "branchArm" = scan alt "branchArm")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_callArity : scan db "callArity" = scan alt "callArity")
    (h_calleeName : scan db "calleeName" = scan alt "calleeName")
    (h_childAt : scan db "childAt" = scan alt "childAt")
    (h_completeScope : scan db "completeScope" = scan alt "completeScope")
    (h_concrete : scan db "concrete" = scan alt "concrete")
    (h_enclosing : scan db "enclosing" = scan alt "enclosing")
    (h_exitOf : scan db "exitOf" = scan alt "exitOf")
    (h_expects : scan db "expects" = scan alt "expects")
    (h_exported : scan db "exported" = scan alt "exported")
    (h_fallsThrough : scan db "fallsThrough" = scan alt "fallsThrough")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_formalArity : scan db "formalArity" = scan alt "formalArity")
    (h_formalAt : scan db "formalAt" = scan alt "formalAt")
    (h_handler : scan db "handler" = scan alt "handler")
    (h_headToken : scan db "headToken" = scan alt "headToken")
    (h_jumpTo : scan db "jumpTo" = scan alt "jumpTo")
    (h_labelDef : scan db "labelDef" = scan alt "labelDef")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_literalType : scan db "literalType" = scan alt "literalType")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_operand : scan db "operand" = scan alt "operand")
    (h_operandAt : scan db "operandAt" = scan alt "operandAt")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_outputOf : scan db "outputOf" = scan alt "outputOf")
    (h_parameterType : scan db "parameterType" = scan alt "parameterType")
    (h_pureRole : scan db "pureRole" = scan alt "pureRole")
    (h_raises : scan db "raises" = scan alt "raises")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_receiverAt : scan db "receiverAt" = scan alt "receiverAt")
    (h_renderedType : scan db "renderedType" = scan alt "renderedType")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_returnSlot : scan db "returnSlot" = scan alt "returnSlot")
    (h_sameType : scan db "sameType" = scan alt "sameType")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_sealedType : scan db "sealedType" = scan alt "sealedType")
    (h_singletonObject : scan db "singletonObject" = scan alt "singletonObject")
    (h_slotKey : scan db "slotKey" = scan alt "slotKey")
    (h_spelling : scan db "spelling" = scan alt "spelling")
    (h_staticMethod : scan db "staticMethod" = scan alt "staticMethod")
    (h_syntaxChild : scan db "syntaxChild" = scan alt "syntaxChild")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_typeArgs : scan db "typeArgs" = scan alt "typeArgs")
    (h_typeDecl : scan db "typeDecl" = scan alt "typeDecl")
    (h_typeVariable : scan db "typeVariable" = scan alt "typeVariable")
    (h_unconditional : scan db "unconditional" = scan alt "unconditional")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R28B db = R28B alt := by
  funext t direction x y
  simp only [R28B,
    someId,
    _domainEq,
    (balanced_reads db alt _domainEq h_adjacentStmt h_allocation h_assignVar h_baseClause h_bodyScope h_branchArm h_buildPath h_byteSize h_callArity h_calleeName h_childAt h_completeScope h_concrete h_enclosing h_exitOf h_expects h_exported h_fallsThrough h_fileIn h_formalArity h_formalAt h_handler h_headToken h_jumpTo h_labelDef h_lexical h_literalType h_memberOf h_operand h_operandAt h_optionAt h_outputOf h_parameterType h_pureRole h_raises h_rangeAt h_receiverAt h_renderedType h_requiresFlag h_returnSlot h_sameType h_scopeFile h_scopeLink h_sealedType h_singletonObject h_slotKey h_spelling h_staticMethod h_syntaxChild h_targetUnit h_tokenRole h_typeArgs h_typeDecl h_typeVariable h_unconditional h_validTarget)]

-- 从端点标注提取生产或消费角色。
def R29P (db : Base) (endpoint op role : Nat) : Prop :=
  (∃ attr ∈ db.ids, ((fact db "annotation" [endpoint, attr]) ∧ (fact db "protocolTag" [attr, op, role])))

def R29B (db : Base) (endpoint op role : Nat) : Bool :=
  (someId db (fun attr => ((scan db "annotation" [endpoint, attr]) && (scan db "protocolTag" [attr, op, role]))))

theorem R29_correct (db : Base) (endpoint op role : Nat) :
    R29B db endpoint op role = true ↔ R29P db endpoint op role := by
  simp only [R29B, R29P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq]

-- Changing any other base tables preserves this answer.
theorem R29_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_annotation : scan db "annotation" = scan alt "annotation")
    (h_protocolTag : scan db "protocolTag" = scan alt "protocolTag") :
    R29B db = R29B alt := by
  funext endpoint op role
  simp only [R29B,
    someId,
    _domainEq,
    h_annotation,
    h_protocolTag]

-- 按协议记录与字段槽保留稳定字段号。
def R30P (db : Base) (proto field number : Nat) : Prop :=
  (∃ group ∈ db.ids, ((fact db "recordBody" [proto, group]) ∧ (fact db "fieldSlot" [group, number, field])))

def R30B (db : Base) (proto field number : Nat) : Bool :=
  (someId db (fun group => ((scan db "recordBody" [proto, group]) && (scan db "fieldSlot" [group, number, field]))))

theorem R30_correct (db : Base) (proto field number : Nat) :
    R30B db proto field number = true ↔ R30P db proto field number := by
  simp only [R30B, R30P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq]

-- Changing any other base tables preserves this answer.
theorem R30_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_fieldSlot : scan db "fieldSlot" = scan alt "fieldSlot")
    (h_recordBody : scan db "recordBody" = scan alt "recordBody") :
    R30B db = R30B alt := by
  funext proto field number
  simp only [R30B,
    someId,
    _domainEq,
    h_fieldSlot,
    h_recordBody]

-- 符号、装载产物、约定、参数和返回布局全部相符，且可定位到实现。缺调试映射时不确认源码目标。
def R31P (db : Base) (instId decl impl : Nat) : Prop :=
  (∃ lib ∈ db.ids, (∃ symbol ∈ db.ids, (∃ abi ∈ db.ids, (∃ layout ∈ db.ids, (∃ ret ∈ db.ids, ((fact db "foreignSig" [decl, symbol, abi, layout, ret]) ∧ (fact db "loaded" [instId, decl, lib]) ∧ (fact db "exportSig" [lib, symbol, abi, layout, ret]) ∧ (fact db "debugOrigin" [lib, symbol, impl])))))))

def R31B (db : Base) (instId decl impl : Nat) : Bool :=
  (someId db (fun lib => (someId db (fun symbol => (someId db (fun abi => (someId db (fun layout => (someId db (fun ret => ((scan db "foreignSig" [decl, symbol, abi, layout, ret]) && (scan db "loaded" [instId, decl, lib]) && (scan db "exportSig" [lib, symbol, abi, layout, ret]) && (scan db "debugOrigin" [lib, symbol, impl]))))))))))))

theorem R31_correct (db : Base) (instId decl impl : Nat) :
    R31B db instId decl impl = true ↔ R31P db instId decl impl := by
  simp only [R31B, R31P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq]

-- Changing any other base tables preserves this answer.
theorem R31_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_debugOrigin : scan db "debugOrigin" = scan alt "debugOrigin")
    (h_exportSig : scan db "exportSig" = scan alt "exportSig")
    (h_foreignSig : scan db "foreignSig" = scan alt "foreignSig")
    (h_loaded : scan db "loaded" = scan alt "loaded") :
    R31B db = R31B alt := by
  funext instId decl impl
  simp only [R31B,
    someId,
    _domainEq,
    h_debugOrigin,
    h_exportSig,
    h_foreignSig,
    h_loaded]

-- 在归一化服务名、方法、路由、版本上做完整匹配。
def R32P (db : Base) (endpoint op role : Nat) : Prop :=
  ((R29P db endpoint op role) ∧ (∃ service ∈ db.ids, (∃ verb ∈ db.ids, (∃ path ∈ db.ids, (∃ version ∈ db.ids, ((fact db "descriptor" [op, service, verb, path, version]) ∧ (fact db "endpointSpec" [endpoint, service, verb, path, version])))))))

def R32B (db : Base) (endpoint op role : Nat) : Bool :=
  ((R29B db endpoint op role) && (someId db (fun service => (someId db (fun verb => (someId db (fun path => (someId db (fun version => ((scan db "descriptor" [op, service, verb, path, version]) && (scan db "endpointSpec" [endpoint, service, verb, path, version])))))))))))

theorem R32_correct (db : Base) (endpoint op role : Nat) :
    R32B db endpoint op role = true ↔ R32P db endpoint op role := by
  simp only [R32B, R32P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R29_correct]

-- Changing any other base tables preserves this answer.
theorem R32_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_annotation : scan db "annotation" = scan alt "annotation")
    (h_descriptor : scan db "descriptor" = scan alt "descriptor")
    (h_endpointSpec : scan db "endpointSpec" = scan alt "endpointSpec")
    (h_protocolTag : scan db "protocolTag" = scan alt "protocolTag") :
    R32B db = R32B alt := by
  funext endpoint op role
  simp only [R32B,
    someId,
    _domainEq,
    (R29_reads db alt _domainEq h_annotation h_protocolTag),
    h_descriptor,
    h_endpointSpec]

-- 同一部署和环境赋值作可满足性见证。资源分支要求同世代、非空半开区间重叠。候选不能当成执行。
def R33P (db : Base) (sender receiver ctx : Nat) : Prop :=
  ((∃ op ∈ db.ids, (∃ deploy ∈ db.ids, (∃ gate ∈ db.ids, ((R32P db sender op 0) ∧ (R32P db receiver op 1) ∧ (fact db "emits" [sender, ctx]) ∧ (fact db "inDeployment" [ctx, deploy]) ∧ (fact db "route" [deploy, op, sender, receiver, gate]) ∧ (fact db "gateValue" [gate, ctx, 1]) ∧ (fact db "accepts" [receiver, ctx]))))) ∨ (∃ obj ∈ db.ids, (∃ gen ∈ db.ids, (∃ l ∈ db.ids, (∃ h ∈ db.ids, (∃ p ∈ db.ids, (∃ q ∈ db.ids, ((∃ deploy ∈ db.ids, (fact db "inDeployment" [ctx, deploy])) ∧ (fact db "writeRegion" [sender, obj, gen, l, h, ctx]) ∧ (fact db "regionOwner" [ctx, obj, gen]) ∧ (fact db "readRegion" [receiver, obj, gen, p, q, ctx]) ∧ (l < h) ∧ (p < q) ∧ (l < q) ∧ (p < h)))))))))

def R33B (db : Base) (sender receiver ctx : Nat) : Bool :=
  ((someId db (fun op => (someId db (fun deploy => (someId db (fun gate => ((R32B db sender op 0) && (R32B db receiver op 1) && (scan db "emits" [sender, ctx]) && (scan db "inDeployment" [ctx, deploy]) && (scan db "route" [deploy, op, sender, receiver, gate]) && (scan db "gateValue" [gate, ctx, 1]) && (scan db "accepts" [receiver, ctx])))))))) || (someId db (fun obj => (someId db (fun gen => (someId db (fun l => (someId db (fun h => (someId db (fun p => (someId db (fun q => ((someId db (fun deploy => (scan db "inDeployment" [ctx, deploy]))) && (scan db "writeRegion" [sender, obj, gen, l, h, ctx]) && (scan db "regionOwner" [ctx, obj, gen]) && (scan db "readRegion" [receiver, obj, gen, p, q, ctx]) && (decide (l < h)) && (decide (p < q)) && (decide (l < q)) && (decide (p < h))))))))))))))))

theorem R33_correct (db : Base) (sender receiver ctx : Nat) :
    R33B db sender receiver ctx = true ↔ R33P db sender receiver ctx := by
  simp only [R33B, R33P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R32_correct]

-- Changing any other base tables preserves this answer.
theorem R33_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_accepts : scan db "accepts" = scan alt "accepts")
    (h_annotation : scan db "annotation" = scan alt "annotation")
    (h_descriptor : scan db "descriptor" = scan alt "descriptor")
    (h_emits : scan db "emits" = scan alt "emits")
    (h_endpointSpec : scan db "endpointSpec" = scan alt "endpointSpec")
    (h_gateValue : scan db "gateValue" = scan alt "gateValue")
    (h_inDeployment : scan db "inDeployment" = scan alt "inDeployment")
    (h_protocolTag : scan db "protocolTag" = scan alt "protocolTag")
    (h_readRegion : scan db "readRegion" = scan alt "readRegion")
    (h_regionOwner : scan db "regionOwner" = scan alt "regionOwner")
    (h_route : scan db "route" = scan alt "route")
    (h_writeRegion : scan db "writeRegion" = scan alt "writeRegion") :
    R33B db = R33B alt := by
  funext sender receiver ctx
  simp only [R33B,
    someId,
    _domainEq,
    (R32_reads db alt _domainEq h_annotation h_descriptor h_endpointSpec h_protocolTag),
    h_accepts,
    h_emits,
    h_gateValue,
    h_inDeployment,
    h_readRegion,
    h_regionOwner,
    h_route,
    h_writeRegion]

-- 事件投影到实例或同运行的直接父事件，联合组与角色留在原记录。单条边不代表完整因果链。
def R34P (db : Base) (eventId kind target : Nat) : Prop :=
  (∃ runId ∈ db.ids, (∃ attempt ∈ db.ids, (∃ inst ∈ db.ids, (∃ stage ∈ db.ids, ((fact db "eventRow" [runId, eventId, attempt, inst, stage]) ∧ (((kind = 0) ∧ (target = inst)) ∨ ((kind = 1) ∧ (∃ group ∈ db.ids, (∃ role ∈ db.ids, (∃ attempt2 ∈ db.ids, (∃ i ∈ db.ids, (∃ s ∈ db.ids, ((fact db "parentInput" [eventId, group, role, target]) ∧ (fact db "eventRow" [runId, target, attempt2, i, s]))))))))))))))

def R34B (db : Base) (eventId kind target : Nat) : Bool :=
  (someId db (fun runId => (someId db (fun attempt => (someId db (fun inst => (someId db (fun stage => ((scan db "eventRow" [runId, eventId, attempt, inst, stage]) && (((decide (kind = 0)) && (decide (target = inst))) || ((decide (kind = 1)) && (someId db (fun group => (someId db (fun role => (someId db (fun attempt2 => (someId db (fun i => (someId db (fun s => ((scan db "parentInput" [eventId, group, role, target]) && (scan db "eventRow" [runId, target, attempt2, i, s])))))))))))))))))))))))

theorem R34_correct (db : Base) (eventId kind target : Nat) :
    R34B db eventId kind target = true ↔ R34P db eventId kind target := by
  simp only [R34B, R34P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq]

-- Changing any other base tables preserves this answer.
theorem R34_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_eventRow : scan db "eventRow" = scan alt "eventRow")
    (h_parentInput : scan db "parentInput" = scan alt "parentInput") :
    R34B db = R34B alt := by
  funext eventId kind target
  simp only [R34B,
    someId,
    _domainEq,
    h_eventRow,
    h_parentInput]

-- 按可能连接、实际配置字段映射与读点寻找潜在消费方。
def R35P (db : Base) (field receiver : Nat) : Prop :=
  (∃ sender ∈ db.ids, (∃ ctx ∈ db.ids, (∃ proto ∈ db.ids, (∃ num ∈ db.ids, (∃ target ∈ db.ids, ((R30P db proto field num) ∧ (R33P db sender receiver ctx) ∧ (fact db "sendsField" [sender, proto, field]) ∧ (fact db "fieldMapping" [sender, receiver, field, target]) ∧ (fact db "readsField" [receiver, target])))))))

def R35B (db : Base) (field receiver : Nat) : Bool :=
  (someId db (fun sender => (someId db (fun ctx => (someId db (fun proto => (someId db (fun num => (someId db (fun target => ((R30B db proto field num) && (R33B db sender receiver ctx) && (scan db "sendsField" [sender, proto, field]) && (scan db "fieldMapping" [sender, receiver, field, target]) && (scan db "readsField" [receiver, target]))))))))))))

theorem R35_correct (db : Base) (field receiver : Nat) :
    R35B db field receiver = true ↔ R35P db field receiver := by
  simp only [R35B, R35P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R30_correct, R33_correct]

-- Changing any other base tables preserves this answer.
theorem R35_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_accepts : scan db "accepts" = scan alt "accepts")
    (h_annotation : scan db "annotation" = scan alt "annotation")
    (h_descriptor : scan db "descriptor" = scan alt "descriptor")
    (h_emits : scan db "emits" = scan alt "emits")
    (h_endpointSpec : scan db "endpointSpec" = scan alt "endpointSpec")
    (h_fieldMapping : scan db "fieldMapping" = scan alt "fieldMapping")
    (h_fieldSlot : scan db "fieldSlot" = scan alt "fieldSlot")
    (h_gateValue : scan db "gateValue" = scan alt "gateValue")
    (h_inDeployment : scan db "inDeployment" = scan alt "inDeployment")
    (h_protocolTag : scan db "protocolTag" = scan alt "protocolTag")
    (h_readRegion : scan db "readRegion" = scan alt "readRegion")
    (h_readsField : scan db "readsField" = scan alt "readsField")
    (h_recordBody : scan db "recordBody" = scan alt "recordBody")
    (h_regionOwner : scan db "regionOwner" = scan alt "regionOwner")
    (h_route : scan db "route" = scan alt "route")
    (h_sendsField : scan db "sendsField" = scan alt "sendsField")
    (h_writeRegion : scan db "writeRegion" = scan alt "writeRegion") :
    R35B db = R35B alt := by
  funext field receiver
  simp only [R35B,
    someId,
    _domainEq,
    (R30_reads db alt _domainEq h_fieldSlot h_recordBody),
    (R33_reads db alt _domainEq h_accepts h_annotation h_descriptor h_emits h_endpointSpec h_gateValue h_inDeployment h_protocolTag h_readRegion h_regionOwner h_route h_writeRegion),
    h_fieldMapping,
    h_readsField,
    h_sendsField]

-- 注释与注解按语言给出的附着位置关联。
def R36P (db : Base) (frag decl : Nat) : Prop :=
  (∃ doc ∈ db.ids, (∃ kind ∈ db.ids, ((fact db "rangeAtDoc" [frag, doc]) ∧ (fact db "annotates" [frag, decl, kind]) ∧ ((kind = 0) ∨ (kind = 1)))))

def R36B (db : Base) (frag decl : Nat) : Bool :=
  (someId db (fun doc => (someId db (fun kind => ((scan db "rangeAtDoc" [frag, doc]) && (scan db "annotates" [frag, decl, kind]) && ((decide (kind = 0)) || (decide (kind = 1))))))))

theorem R36_correct (db : Base) (frag decl : Nat) :
    R36B db frag decl = true ↔ R36P db frag decl := by
  simp only [R36B, R36P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq]

-- Changing any other base tables preserves this answer.
theorem R36_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_annotates : scan db "annotates" = scan alt "annotates")
    (h_rangeAtDoc : scan db "rangeAtDoc" = scan alt "rangeAtDoc") :
    R36B db = R36B alt := by
  funext frag decl
  simp only [R36B,
    someId,
    _domainEq,
    h_annotates,
    h_rangeAtDoc]

-- 从显式规范条款投影被约束对象和角色。
def R37P (db : Base) (clause obj role : Nat) : Prop :=
  (∃ doc ∈ db.ids, (∃ formula ∈ db.ids, ((fact db "contractRow" [doc, clause, role, formula]) ∧ (fact db "subjectOf" [clause, obj]))))

def R37B (db : Base) (clause obj role : Nat) : Bool :=
  (someId db (fun doc => (someId db (fun formula => ((scan db "contractRow" [doc, clause, role, formula]) && (scan db "subjectOf" [clause, obj]))))))

theorem R37_correct (db : Base) (clause obj role : Nat) :
    R37B db clause obj role = true ↔ R37P db clause obj role := by
  simp only [R37B, R37P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq]

-- Changing any other base tables preserves this answer.
theorem R37_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_contractRow : scan db "contractRow" = scan alt "contractRow")
    (h_subjectOf : scan db "subjectOf" = scan alt "subjectOf") :
    R37B db = R37B alt := by
  funext clause obj role
  simp only [R37B,
    someId,
    _domainEq,
    h_contractRow,
    h_subjectOf]

-- 从可追到原文的已发布候选恢复非形式条款，不把模型提议当作契约证明。
def R38P (db : Base) (frag decl clause : Nat) : Prop :=
  ((R36P db frag decl) ∧ (∃ task ∈ db.ids, (∃ item ∈ db.ids, (∃ releaseId ∈ db.ids, ((fact db "taskInput" [task, frag]) ∧ (fact db "candidateItem" [task, item, clause]) ∧ (fact db "published" [releaseId, item]) ∧ (¬ (fact db "rejected" [releaseId, item])))))))

def R38B (db : Base) (frag decl clause : Nat) : Bool :=
  ((R36B db frag decl) && (someId db (fun task => (someId db (fun item => (someId db (fun releaseId => ((scan db "taskInput" [task, frag]) && (scan db "candidateItem" [task, item, clause]) && (scan db "published" [releaseId, item]) && (!(scan db "rejected" [releaseId, item]))))))))))

theorem R38_correct (db : Base) (frag decl clause : Nat) :
    R38B db frag decl clause = true ↔ R38P db frag decl clause := by
  simp only [R38B, R38P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R36_correct]

-- Changing any other base tables preserves this answer.
theorem R38_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_annotates : scan db "annotates" = scan alt "annotates")
    (h_candidateItem : scan db "candidateItem" = scan alt "candidateItem")
    (h_published : scan db "published" = scan alt "published")
    (h_rangeAtDoc : scan db "rangeAtDoc" = scan alt "rangeAtDoc")
    (h_rejected : scan db "rejected" = scan alt "rejected")
    (h_taskInput : scan db "taskInput" = scan alt "taskInput") :
    R38B db = R38B alt := by
  funext frag decl clause
  simp only [R38B,
    someId,
    _domainEq,
    (R36_reads db alt _domainEq h_annotates h_rangeAtDoc),
    h_candidateItem,
    h_published,
    h_rejected,
    h_taskInput]

-- 从验证报告提取具体条款及判定，保留输入域。
def R39P (db : Base) (report clause verdict : Nat) : Prop :=
  (∃ build ∈ db.ids, (∃ method ∈ db.ids, (∃ domain ∈ db.ids, (fact db "verification" [report, build, clause, method, domain, verdict]))))

def R39B (db : Base) (report clause verdict : Nat) : Bool :=
  (someId db (fun build => (someId db (fun method => (someId db (fun domain => (scan db "verification" [report, build, clause, method, domain, verdict])))))))

theorem R39_correct (db : Base) (report clause verdict : Nat) :
    R39B db report clause verdict = true ↔ R39P db report clause verdict := by
  simp only [R39B, R39P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq]

-- Changing any other base tables preserves this answer.
theorem R39_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_verification : scan db "verification" = scan alt "verification") :
    R39B db = R39B alt := by
  funext report clause verdict
  simp only [R39B,
    someId,
    _domainEq,
    h_verification]

-- 事件与实例一致才关联观测效应。
def R40P (db : Base) (eventId obj effect : Nat) : Prop :=
  (∃ inst ∈ db.ids, (∃ value ∈ db.ids, ((R34P db eventId 0 inst) ∧ (fact db "observation" [eventId, inst, obj, effect, value]))))

def R40B (db : Base) (eventId obj effect : Nat) : Bool :=
  (someId db (fun inst => (someId db (fun value => ((R34B db eventId 0 inst) && (scan db "observation" [eventId, inst, obj, effect, value]))))))

theorem R40_correct (db : Base) (eventId obj effect : Nat) :
    R40B db eventId obj effect = true ↔ R40P db eventId obj effect := by
  simp only [R40B, R40P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R34_correct]

-- Changing any other base tables preserves this answer.
theorem R40_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_eventRow : scan db "eventRow" = scan alt "eventRow")
    (h_observation : scan db "observation" = scan alt "observation")
    (h_parentInput : scan db "parentInput" = scan alt "parentInput") :
    R40B db = R40B alt := by
  funext eventId obj effect
  simp only [R40B,
    someId,
    _domainEq,
    (R34_reads db alt _domainEq h_eventRow h_parentInput),
    h_observation]

-- 完整有限输入输出真值域上检查旧前提下新保证是否蕴含旧保证。未封闭域不报告通过。
def R41P (db : Base) (old new : Nat) : Prop :=
  ((fact db "completeDomain" [old, new]) ∧ (¬ (∃ x ∈ db.ids, ((fact db "preCase" [old, x]) ∧ ((¬ (fact db "preCase" [new, x])) ∨ (∃ y ∈ db.ids, ((fact db "postCase" [new, x, y]) ∧ (¬ (fact db "postCase" [old, x, y])))))))))

def R41B (db : Base) (old new : Nat) : Bool :=
  ((scan db "completeDomain" [old, new]) && (!(someId db (fun x => ((scan db "preCase" [old, x]) && ((!(scan db "preCase" [new, x])) || (someId db (fun y => ((scan db "postCase" [new, x, y]) && (!(scan db "postCase" [old, x, y])))))))))))

theorem R41_correct (db : Base) (old new : Nat) :
    R41B db old new = true ↔ R41P db old new := by
  simp only [R41B, R41P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq]

-- Changing any other base tables preserves this answer.
theorem R41_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_completeDomain : scan db "completeDomain" = scan alt "completeDomain")
    (h_postCase : scan db "postCase" = scan alt "postCase")
    (h_preCase : scan db "preCase" = scan alt "preCase") :
    R41B db = R41B alt := by
  funext old new
  simp only [R41B,
    someId,
    _domainEq,
    h_completeDomain,
    h_postCase,
    h_preCase]

end TriAI.E2E
