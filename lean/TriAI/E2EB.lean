import TriAI.E2EA
import TriAI.Constraints

namespace TriAI.E2E

set_option maxHeartbeats 3000000


def typeTestB (db : Base) (t : Nat) (a : Constraints.Assignment) : Bool :=
  !(someId db fun x => someId db fun y =>
      (scan db "literalType" [x,y] && !(a x == y)) ||
      (scan db "sameType" [x,y] && !(a x == a y)) ||
      (someId db fun raw => R13B db t x raw && scan db "renderedType" [raw,y] && !(a x == y)))

def typeTestP (db : Base) (t : Nat) (a : Constraints.Assignment) : Prop :=
  ¬ ∃ x ∈ db.ids, ∃ y ∈ db.ids,
      (fact db "literalType" [x,y] ∧ ¬ a x = y) ∨
      (fact db "sameType" [x,y] ∧ ¬ a x = a y) ∨
      (∃ raw ∈ db.ids, R13P db t x raw ∧ fact db "renderedType" [raw,y] ∧ ¬ a x = y)

theorem typeTest_correct (db : Base) (t : Nat) (a : Constraints.Assignment) :
    typeTestB db t a = true ↔ typeTestP db t a := by
  simp only [typeTestB,typeTestP,neg_ok,someId_ok,Bool.and_eq_true,Bool.or_eq_true,
    scan_ok, R13_correct, beq_iff_eq, and_assoc, or_assoc]

def vars (db : Base) := db.ids.filter fun x => scan db "typeVariable" [x]
def types (db : Base) := db.ids.filter fun x => scan db "typeDecl" [x]
def typedB (db : Base) (t x y : Nat) :=
  Constraints.hasType (vars db) (types db) (fun a => typeTestB db t a) x y
def typedP (db : Base) (t x y : Nat) :=
  x ∈ vars db ∧ ∃ a, Constraints.Permitted (vars db) (types db) a ∧ typeTestP db t a ∧ a x = y
theorem typed_correct (db : Base) (t x y : Nat) :
    typedB db t x y = true ↔ typedP db t x y :=
  Constraints.hasType_iff _ _ _ _ (typeTest_correct db t) _ _

-- Changing any other base tables preserves this answer.
theorem typed_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_literalType : scan db "literalType" = scan alt "literalType")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_renderedType : scan db "renderedType" = scan alt "renderedType")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_sameType : scan db "sameType" = scan alt "sameType")
    (h_syntaxChild : scan db "syntaxChild" = scan alt "syntaxChild")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_typeDecl : scan db "typeDecl" = scan alt "typeDecl")
    (h_typeVariable : scan db "typeVariable" = scan alt "typeVariable")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    typedB db = typedB alt := by
  funext t expr typ
  simp only [typedB,
    someId,
    _domainEq,
    typeTestB,
    types,
    vars,
    (R13_reads db alt _domainEq h_buildPath h_byteSize h_fileIn h_lexical h_memberOf h_optionAt h_rangeAt h_requiresFlag h_syntaxChild h_targetUnit h_validTarget),
    h_literalType,
    h_renderedType,
    h_sameType,
    h_typeDecl,
    h_typeVariable]

-- 有限类型域中存在满足显式类型、等式与字面量限制的联合赋值。类型变量编号与实体对齐。
def R17P (db : Base) (t expr typ : Nat) : Prop :=
  (typedP db t expr typ)

def R17B (db : Base) (t expr typ : Nat) : Bool :=
  (typedB db t expr typ)

theorem R17_correct (db : Base) (t expr typ : Nat) :
    R17B db t expr typ = true ↔ R17P db t expr typ := by
  simp only [R17B, R17P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, typed_correct]

-- Changing any other base tables preserves this answer.
theorem R17_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_literalType : scan db "literalType" = scan alt "literalType")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_renderedType : scan db "renderedType" = scan alt "renderedType")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_sameType : scan db "sameType" = scan alt "sameType")
    (h_syntaxChild : scan db "syntaxChild" = scan alt "syntaxChild")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_typeDecl : scan db "typeDecl" = scan alt "typeDecl")
    (h_typeVariable : scan db "typeVariable" = scan alt "typeVariable")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R17B db = R17B alt := by
  funext t expr typ
  simp only [R17B,
    someId,
    _domainEq,
    (typed_reads db alt _domainEq h_buildPath h_byteSize h_fileIn h_lexical h_literalType h_memberOf h_optionAt h_rangeAt h_renderedType h_requiresFlag h_sameType h_syntaxChild h_targetUnit h_typeDecl h_typeVariable h_validTarget)]

-- 直接成员与单层类型参数代换。解析接收者、声明及参数位置，不假设成员结果类型已知。
def R16P (db : Base) (t access typ : Nat) : Prop :=
  (∃ receiver ∈ db.ids, (∃ owner ∈ db.ids, (∃ decl ∈ db.ids, (∃ n ∈ db.ids, (∃ raw ∈ db.ids, (∃ ref ∈ db.ids, ((fact db "memberUse" [access, receiver, ref]) ∧ (R17P db t receiver owner) ∧ (R12P db t owner decl) ∧ (R10P db t ref decl) ∧ (R13P db t decl raw) ∧ (fact db "renderedType" [raw, n]) ∧ (((¬ (∃ i ∈ db.ids, (fact db "typeParameter" [owner, n, i]))) ∧ (n = typ)) ∨ (∃ i ∈ db.ids, ((fact db "typeParameter" [owner, n, i]) ∧ (fact db "instanceArg" [receiver, i, typ])))))))))))

def R16B (db : Base) (t access typ : Nat) : Bool :=
  (someId db (fun receiver => (someId db (fun owner => (someId db (fun decl => (someId db (fun n => (someId db (fun raw => (someId db (fun ref => ((scan db "memberUse" [access, receiver, ref]) && (R17B db t receiver owner) && (R12B db t owner decl) && (R10B db t ref decl) && (R13B db t decl raw) && (scan db "renderedType" [raw, n]) && (((!(someId db (fun i => (scan db "typeParameter" [owner, n, i])))) && (decide (n = typ))) || (someId db (fun i => ((scan db "typeParameter" [owner, n, i]) && (scan db "instanceArg" [receiver, i, typ]))))))))))))))))))

theorem R16_correct (db : Base) (t access typ : Nat) :
    R16B db t access typ = true ↔ R16P db t access typ := by
  simp only [R16B, R16P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R10_correct, R12_correct, R13_correct, R17_correct]

-- Changing any other base tables preserves this answer.
theorem R16_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_bodyScope : scan db "bodyScope" = scan alt "bodyScope")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_callArity : scan db "callArity" = scan alt "callArity")
    (h_completeScope : scan db "completeScope" = scan alt "completeScope")
    (h_expects : scan db "expects" = scan alt "expects")
    (h_exported : scan db "exported" = scan alt "exported")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_formalArity : scan db "formalArity" = scan alt "formalArity")
    (h_instanceArg : scan db "instanceArg" = scan alt "instanceArg")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_literalType : scan db "literalType" = scan alt "literalType")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_memberUse : scan db "memberUse" = scan alt "memberUse")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_parameterType : scan db "parameterType" = scan alt "parameterType")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_renderedType : scan db "renderedType" = scan alt "renderedType")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_sameType : scan db "sameType" = scan alt "sameType")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_spelling : scan db "spelling" = scan alt "spelling")
    (h_syntaxChild : scan db "syntaxChild" = scan alt "syntaxChild")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_typeDecl : scan db "typeDecl" = scan alt "typeDecl")
    (h_typeParameter : scan db "typeParameter" = scan alt "typeParameter")
    (h_typeVariable : scan db "typeVariable" = scan alt "typeVariable")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R16B db = R16B alt := by
  funext t access typ
  simp only [R16B,
    someId,
    _domainEq,
    (R10_reads db alt _domainEq h_buildPath h_byteSize h_callArity h_completeScope h_expects h_exported h_fileIn h_formalArity h_lexical h_memberOf h_optionAt h_parameterType h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_spelling h_targetUnit h_validTarget),
    (R12_reads db alt _domainEq h_bodyScope h_buildPath h_byteSize h_fileIn h_lexical h_memberOf h_optionAt h_rangeAt h_requiresFlag h_targetUnit h_validTarget),
    (R13_reads db alt _domainEq h_buildPath h_byteSize h_fileIn h_lexical h_memberOf h_optionAt h_rangeAt h_requiresFlag h_syntaxChild h_targetUnit h_validTarget),
    (R17_reads db alt _domainEq h_buildPath h_byteSize h_fileIn h_lexical h_literalType h_memberOf h_optionAt h_rangeAt h_renderedType h_requiresFlag h_sameType h_syntaxChild h_targetUnit h_typeDecl h_typeVariable h_validTarget),
    h_instanceArg,
    h_memberUse,
    h_renderedType,
    h_typeParameter]

-- 投影继承头。
def inheritsP (db : Base) (t x y : Nat) : Prop :=
  (∃ subst ∈ db.ids, (R15P db t x y subst))

def inheritsB (db : Base) (t x y : Nat) : Bool :=
  (someId db (fun subst => (R15B db t x y subst)))

theorem inherits_correct (db : Base) (t x y : Nat) :
    inheritsB db t x y = true ↔ inheritsP db t x y := by
  simp only [inheritsB, inheritsP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R15_correct]

-- Changing any other base tables preserves this answer.
theorem inherits_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_baseClause : scan db "baseClause" = scan alt "baseClause")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_callArity : scan db "callArity" = scan alt "callArity")
    (h_completeScope : scan db "completeScope" = scan alt "completeScope")
    (h_expects : scan db "expects" = scan alt "expects")
    (h_exported : scan db "exported" = scan alt "exported")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_formalArity : scan db "formalArity" = scan alt "formalArity")
    (h_headToken : scan db "headToken" = scan alt "headToken")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_parameterType : scan db "parameterType" = scan alt "parameterType")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_sealedType : scan db "sealedType" = scan alt "sealedType")
    (h_spelling : scan db "spelling" = scan alt "spelling")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_typeArgs : scan db "typeArgs" = scan alt "typeArgs")
    (h_typeDecl : scan db "typeDecl" = scan alt "typeDecl")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    inheritsB db = inheritsB alt := by
  funext t x y
  simp only [inheritsB,
    someId,
    _domainEq,
    (R15_reads db alt _domainEq h_baseClause h_buildPath h_byteSize h_callArity h_completeScope h_expects h_exported h_fileIn h_formalArity h_headToken h_lexical h_memberOf h_optionAt h_parameterType h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_sealedType h_spelling h_targetUnit h_typeArgs h_typeDecl h_validTarget)]

def ancestorPathB (db : Base) (t x y : Nat) := warshall (inheritsB db t) db.ids x y
def ancestorPathP (db : Base) (t x y : Nat) := Via (inheritsP db t) db.ids x y
theorem ancestorPath_correct (db : Base) (t x y : Nat) :
    ancestorPathB db t x y = true ↔ ancestorPathP db t x y :=
  warshall_ok _ _ (inherits_correct db t) _ _ _

-- Changing any other base tables preserves this answer.
theorem ancestorPath_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_baseClause : scan db "baseClause" = scan alt "baseClause")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_callArity : scan db "callArity" = scan alt "callArity")
    (h_completeScope : scan db "completeScope" = scan alt "completeScope")
    (h_expects : scan db "expects" = scan alt "expects")
    (h_exported : scan db "exported" = scan alt "exported")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_formalArity : scan db "formalArity" = scan alt "formalArity")
    (h_headToken : scan db "headToken" = scan alt "headToken")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_parameterType : scan db "parameterType" = scan alt "parameterType")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_sealedType : scan db "sealedType" = scan alt "sealedType")
    (h_spelling : scan db "spelling" = scan alt "spelling")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_typeArgs : scan db "typeArgs" = scan alt "typeArgs")
    (h_typeDecl : scan db "typeDecl" = scan alt "typeDecl")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    ancestorPathB db = ancestorPathB alt := by
  funext t x y
  simp only [ancestorPathB,
    someId,
    _domainEq,
    (inherits_reads db alt _domainEq h_baseClause h_buildPath h_byteSize h_callArity h_completeScope h_expects h_exported h_fileIn h_formalArity h_headToken h_lexical h_memberOf h_optionAt h_parameterType h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_sealedType h_spelling h_targetUnit h_typeArgs h_typeDecl h_validTarget)]

-- 从成员与方法签名槽定位具体实现。
def methodAtP (db : Base) (t owner key impl : Nat) : Prop :=
  ((R12P db t owner impl) ∧ (fact db "slotKey" [impl, key]) ∧ (fact db "concrete" [impl]))

def methodAtB (db : Base) (t owner key impl : Nat) : Bool :=
  ((R12B db t owner impl) && (scan db "slotKey" [impl, key]) && (scan db "concrete" [impl]))

theorem methodAt_correct (db : Base) (t owner key impl : Nat) :
    methodAtB db t owner key impl = true ↔ methodAtP db t owner key impl := by
  simp only [methodAtB, methodAtP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R12_correct]

-- Changing any other base tables preserves this answer.
theorem methodAt_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_bodyScope : scan db "bodyScope" = scan alt "bodyScope")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_concrete : scan db "concrete" = scan alt "concrete")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_slotKey : scan db "slotKey" = scan alt "slotKey")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    methodAtB db = methodAtB alt := by
  funext t owner key impl
  simp only [methodAtB,
    someId,
    _domainEq,
    (R12_reads db alt _domainEq h_bodyScope h_buildPath h_byteSize h_fileIn h_lexical h_memberOf h_optionAt h_rangeAt h_requiresFlag h_targetUnit h_validTarget),
    h_concrete,
    h_slotKey]

-- 从接收者及祖先选择没有更近覆盖的实现。前提是合法无环继承图。
def dispatchP (db : Base) (t receiver key impl : Nat) : Prop :=
  (∃ owner ∈ db.ids, (((owner = receiver) ∨ (ancestorPathP db t receiver owner)) ∧ (methodAtP db t owner key impl) ∧ (¬ (∃ mid ∈ db.ids, (∃ other ∈ db.ids, (((mid = receiver) ∨ (ancestorPathP db t receiver mid)) ∧ (ancestorPathP db t mid owner) ∧ (methodAtP db t mid key other)))))))

def dispatchB (db : Base) (t receiver key impl : Nat) : Bool :=
  (someId db (fun owner => (((decide (owner = receiver)) || (ancestorPathB db t receiver owner)) && (methodAtB db t owner key impl) && (!(someId db (fun mid => (someId db (fun other => (((decide (mid = receiver)) || (ancestorPathB db t receiver mid)) && (ancestorPathB db t mid owner) && (methodAtB db t mid key other))))))))))

theorem dispatch_correct (db : Base) (t receiver key impl : Nat) :
    dispatchB db t receiver key impl = true ↔ dispatchP db t receiver key impl := by
  simp only [dispatchB, dispatchP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, ancestorPath_correct, methodAt_correct]

-- Changing any other base tables preserves this answer.
theorem dispatch_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_baseClause : scan db "baseClause" = scan alt "baseClause")
    (h_bodyScope : scan db "bodyScope" = scan alt "bodyScope")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_callArity : scan db "callArity" = scan alt "callArity")
    (h_completeScope : scan db "completeScope" = scan alt "completeScope")
    (h_concrete : scan db "concrete" = scan alt "concrete")
    (h_expects : scan db "expects" = scan alt "expects")
    (h_exported : scan db "exported" = scan alt "exported")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_formalArity : scan db "formalArity" = scan alt "formalArity")
    (h_headToken : scan db "headToken" = scan alt "headToken")
    (h_lexical : scan db "lexical" = scan alt "lexical")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_parameterType : scan db "parameterType" = scan alt "parameterType")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_scopeFile : scan db "scopeFile" = scan alt "scopeFile")
    (h_scopeLink : scan db "scopeLink" = scan alt "scopeLink")
    (h_sealedType : scan db "sealedType" = scan alt "sealedType")
    (h_slotKey : scan db "slotKey" = scan alt "slotKey")
    (h_spelling : scan db "spelling" = scan alt "spelling")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_typeArgs : scan db "typeArgs" = scan alt "typeArgs")
    (h_typeDecl : scan db "typeDecl" = scan alt "typeDecl")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    dispatchB db = dispatchB alt := by
  funext t receiver key impl
  simp only [dispatchB,
    someId,
    _domainEq,
    (ancestorPath_reads db alt _domainEq h_baseClause h_buildPath h_byteSize h_callArity h_completeScope h_expects h_exported h_fileIn h_formalArity h_headToken h_lexical h_memberOf h_optionAt h_parameterType h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_sealedType h_spelling h_targetUnit h_typeArgs h_typeDecl h_validTarget),
    (methodAt_reads db alt _domainEq h_bodyScope h_buildPath h_byteSize h_concrete h_fileIn h_lexical h_memberOf h_optionAt h_rangeAt h_requiresFlag h_slotKey h_targetUnit h_validTarget)]

-- 静态目标直接绑定。动态分派片段按接收者类型与方法槽匹配最近的显式或继承实现，不推测开放世界插件。
def R18P (db : Base) (t site impl : Nat) : Prop :=
  (∃ fn ∈ db.ids, (∃ ref ∈ db.ids, (∃ slot ∈ db.ids, ((R14P db t fn site) ∧ (fact db "calleeName" [site, ref]) ∧ (R10P db t ref slot) ∧ (((fact db "staticMethod" [slot]) ∧ (slot = impl)) ∨ (∃ receiver ∈ db.ids, (∃ owner ∈ db.ids, (∃ key ∈ db.ids, ((fact db "receiverAt" [site, receiver]) ∧ (R17P db t receiver owner) ∧ (fact db "slotKey" [slot, key]) ∧ (dispatchP db t owner key impl))))))))))

def R18B (db : Base) (t site impl : Nat) : Bool :=
  (someId db (fun fn => (someId db (fun ref => (someId db (fun slot => ((R14B db t fn site) && (scan db "calleeName" [site, ref]) && (R10B db t ref slot) && (((scan db "staticMethod" [slot]) && (decide (slot = impl))) || (someId db (fun receiver => (someId db (fun owner => (someId db (fun key => ((scan db "receiverAt" [site, receiver]) && (R17B db t receiver owner) && (scan db "slotKey" [slot, key]) && (dispatchB db t owner key impl))))))))))))))))

theorem R18_correct (db : Base) (t site impl : Nat) :
    R18B db t site impl = true ↔ R18P db t site impl := by
  simp only [R18B, R18P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R10_correct, R14_correct, R17_correct, dispatch_correct]

-- Changing any other base tables preserves this answer.
theorem R18_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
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
    R18B db = R18B alt := by
  funext t site impl
  simp only [R18B,
    someId,
    _domainEq,
    (R10_reads db alt _domainEq h_buildPath h_byteSize h_callArity h_completeScope h_expects h_exported h_fileIn h_formalArity h_lexical h_memberOf h_optionAt h_parameterType h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_spelling h_targetUnit h_validTarget),
    (R14_reads db alt _domainEq h_buildPath h_byteSize h_enclosing h_fileIn h_memberOf h_optionAt h_rangeAt h_requiresFlag h_targetUnit h_tokenRole h_validTarget),
    (R17_reads db alt _domainEq h_buildPath h_byteSize h_fileIn h_lexical h_literalType h_memberOf h_optionAt h_rangeAt h_renderedType h_requiresFlag h_sameType h_syntaxChild h_targetUnit h_typeDecl h_typeVariable h_validTarget),
    (dispatch_reads db alt _domainEq h_baseClause h_bodyScope h_buildPath h_byteSize h_callArity h_completeScope h_concrete h_expects h_exported h_fileIn h_formalArity h_headToken h_lexical h_memberOf h_optionAt h_parameterType h_rangeAt h_requiresFlag h_scopeFile h_scopeLink h_sealedType h_slotKey h_spelling h_targetUnit h_typeArgs h_typeDecl h_validTarget),
    h_calleeName,
    h_receiverAt,
    h_slotKey,
    h_staticMethod]

-- 在同一调用点连接所属函数和派发。
def callEdgeP (db : Base) (t x y : Nat) : Prop :=
  (∃ site ∈ db.ids, ((R14P db t x site) ∧ (R18P db t site y)))

def callEdgeB (db : Base) (t x y : Nat) : Bool :=
  (someId db (fun site => ((R14B db t x site) && (R18B db t site y))))

theorem callEdge_correct (db : Base) (t x y : Nat) :
    callEdgeB db t x y = true ↔ callEdgeP db t x y := by
  simp only [callEdgeB, callEdgeP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R14_correct, R18_correct]

-- Changing any other base tables preserves this answer.
theorem callEdge_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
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
    callEdgeB db = callEdgeB alt := by
  funext t x y
  simp only [callEdgeB,
    someId,
    _domainEq,
    (R14_reads db alt _domainEq h_buildPath h_byteSize h_enclosing h_fileIn h_memberOf h_optionAt h_rangeAt h_requiresFlag h_targetUnit h_tokenRole h_validTarget),
    (R18_reads db alt _domainEq h_baseClause h_bodyScope h_buildPath h_byteSize h_callArity h_calleeName h_completeScope h_concrete h_enclosing h_expects h_exported h_fileIn h_formalArity h_headToken h_lexical h_literalType h_memberOf h_optionAt h_parameterType h_rangeAt h_receiverAt h_renderedType h_requiresFlag h_sameType h_scopeFile h_scopeLink h_sealedType h_slotKey h_spelling h_staticMethod h_syntaxChild h_targetUnit h_tokenRole h_typeArgs h_typeDecl h_typeVariable h_validTarget)]

def callPathB (db : Base) (t x y : Nat) := warshall (callEdgeB db t) db.ids x y
def callPathP (db : Base) (t x y : Nat) := Via (callEdgeP db t) db.ids x y
theorem callPath_correct (db : Base) (t x y : Nat) :
    callPathB db t x y = true ↔ callPathP db t x y :=
  warshall_ok _ _ (callEdge_correct db t) _ _ _

-- Changing any other base tables preserves this answer.
theorem callPath_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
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
    callPathB db = callPathB alt := by
  funext t x y
  simp only [callPathB,
    someId,
    _domainEq,
    (callEdge_reads db alt _domainEq h_baseClause h_bodyScope h_buildPath h_byteSize h_callArity h_calleeName h_completeScope h_concrete h_enclosing h_expects h_exported h_fileIn h_formalArity h_headToken h_lexical h_literalType h_memberOf h_optionAt h_parameterType h_rangeAt h_receiverAt h_renderedType h_requiresFlag h_sameType h_scopeFile h_scopeLink h_sealedType h_slotKey h_spelling h_staticMethod h_syntaxChild h_targetUnit h_tokenRole h_typeArgs h_typeDecl h_typeVariable h_validTarget)]

-- 非空调用闭包，递归可返回自身。仅表示抽象可达。
def R19P (db : Base) (t caller callee : Nat) : Prop :=
  (callPathP db t caller callee)

def R19B (db : Base) (t caller callee : Nat) : Bool :=
  (callPathB db t caller callee)

theorem R19_correct (db : Base) (t caller callee : Nat) :
    R19B db t caller callee = true ↔ R19P db t caller callee := by
  simp only [R19B, R19P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, callPath_correct]

-- Changing any other base tables preserves this answer.
theorem R19_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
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
    R19B db = R19B alt := by
  funext t caller callee
  simp only [R19B,
    someId,
    _domainEq,
    (callPath_reads db alt _domainEq h_baseClause h_bodyScope h_buildPath h_byteSize h_callArity h_calleeName h_completeScope h_concrete h_enclosing h_expects h_exported h_fileIn h_formalArity h_headToken h_lexical h_literalType h_memberOf h_optionAt h_parameterType h_rangeAt h_receiverAt h_renderedType h_requiresFlag h_sameType h_scopeFile h_scopeLink h_sealedType h_slotKey h_spelling h_staticMethod h_syntaxChild h_targetUnit h_tokenRole h_typeArgs h_typeDecl h_typeVariable h_validTarget)]

-- 由操作位置和语法角色提取。
def R20P (db : Base) (t op role : Nat) : Prop :=
  (∃ file ∈ db.ids, ((R04P db file op) ∧ (R05P db t file) ∧ (fact db "tokenRole" [op, role])))

def R20B (db : Base) (t op role : Nat) : Bool :=
  (someId db (fun file => ((R04B db file op) && (R05B db t file) && (scan db "tokenRole" [op, role]))))

theorem R20_correct (db : Base) (t op role : Nat) :
    R20B db t op role = true ↔ R20P db t op role := by
  simp only [R20B, R20P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R04_correct, R05_correct]

-- Changing any other base tables preserves this answer.
theorem R20_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R20B db = R20B alt := by
  funext t op role
  simp only [R20B,
    someId,
    _domainEq,
    (R04_reads db alt _domainEq h_byteSize h_fileIn h_rangeAt),
    (R05_reads db alt _domainEq h_buildPath h_memberOf h_optionAt h_requiresFlag h_targetUnit h_validTarget),
    h_tokenRole]

-- 按调用子节点位置与实参角色恢复次序。
def R21P (db : Base) (t site i arg : Nat) : Prop :=
  (∃ fn ∈ db.ids, ((R14P db t fn site) ∧ (fact db "childAt" [site, i, arg]) ∧ (fact db "syntaxChild" [site, 4, arg])))

def R21B (db : Base) (t site i arg : Nat) : Bool :=
  (someId db (fun fn => ((R14B db t fn site) && (scan db "childAt" [site, i, arg]) && (scan db "syntaxChild" [site, 4, arg]))))

theorem R21_correct (db : Base) (t site i arg : Nat) :
    R21B db t site i arg = true ↔ R21P db t site i arg := by
  simp only [R21B, R21P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R14_correct]

-- Changing any other base tables preserves this answer.
theorem R21_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_childAt : scan db "childAt" = scan alt "childAt")
    (h_enclosing : scan db "enclosing" = scan alt "enclosing")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_syntaxChild : scan db "syntaxChild" = scan alt "syntaxChild")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R21B db = R21B alt := by
  funext t site i arg
  simp only [R21B,
    someId,
    _domainEq,
    (R14_reads db alt _domainEq h_buildPath h_byteSize h_enclosing h_fileIn h_memberOf h_optionAt h_rangeAt h_requiresFlag h_targetUnit h_tokenRole h_validTarget),
    h_childAt,
    h_syntaxChild]

-- 由语句次序、可落下角色、分支、跳转标签及异常处理表构造后继。
def R22P (db : Base) (t x y : Nat) : Prop :=
  (∃ kind ∈ db.ids, ((R20P db t x kind) ∧ (((fact db "fallsThrough" [kind]) ∧ (fact db "adjacentStmt" [x, y])) ∨ (fact db "branchArm" [x, y]) ∨ (∃ label ∈ db.ids, ((fact db "jumpTo" [x, label]) ∧ (fact db "labelDef" [label, y]))) ∨ (∃ err ∈ db.ids, ((fact db "raises" [x, err]) ∧ (fact db "handler" [x, err, y]))))))

def R22B (db : Base) (t x y : Nat) : Bool :=
  (someId db (fun kind => ((R20B db t x kind) && (((scan db "fallsThrough" [kind]) && (scan db "adjacentStmt" [x, y])) || (scan db "branchArm" [x, y]) || (someId db (fun label => ((scan db "jumpTo" [x, label]) && (scan db "labelDef" [label, y])))) || (someId db (fun err => ((scan db "raises" [x, err]) && (scan db "handler" [x, err, y]))))))))

theorem R22_correct (db : Base) (t x y : Nat) :
    R22B db t x y = true ↔ R22P db t x y := by
  simp only [R22B, R22P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R20_correct]

-- Changing any other base tables preserves this answer.
theorem R22_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_adjacentStmt : scan db "adjacentStmt" = scan alt "adjacentStmt")
    (h_branchArm : scan db "branchArm" = scan alt "branchArm")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_fallsThrough : scan db "fallsThrough" = scan alt "fallsThrough")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_handler : scan db "handler" = scan alt "handler")
    (h_jumpTo : scan db "jumpTo" = scan alt "jumpTo")
    (h_labelDef : scan db "labelDef" = scan alt "labelDef")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_raises : scan db "raises" = scan alt "raises")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R22B db = R22B alt := by
  funext t x y
  simp only [R22B,
    someId,
    _domainEq,
    (R20_reads db alt _domainEq h_buildPath h_byteSize h_fileIn h_memberOf h_optionAt h_rangeAt h_requiresFlag h_targetUnit h_tokenRole h_validTarget),
    h_adjacentStmt,
    h_branchArm,
    h_fallsThrough,
    h_handler,
    h_jumpTo,
    h_labelDef,
    h_raises]

-- 删除指定结点的控制流。
def avoidP (db : Base) (t stop x y : Nat) : Prop :=
  ((R22P db t x y) ∧ (¬ (x = stop)) ∧ (¬ (y = stop)))

def avoidB (db : Base) (t stop x y : Nat) : Bool :=
  ((R22B db t x y) && (!(decide (x = stop))) && (!(decide (y = stop))))

theorem avoid_correct (db : Base) (t stop x y : Nat) :
    avoidB db t stop x y = true ↔ avoidP db t stop x y := by
  simp only [avoidB, avoidP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R22_correct]

-- Changing any other base tables preserves this answer.
theorem avoid_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_adjacentStmt : scan db "adjacentStmt" = scan alt "adjacentStmt")
    (h_branchArm : scan db "branchArm" = scan alt "branchArm")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_fallsThrough : scan db "fallsThrough" = scan alt "fallsThrough")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_handler : scan db "handler" = scan alt "handler")
    (h_jumpTo : scan db "jumpTo" = scan alt "jumpTo")
    (h_labelDef : scan db "labelDef" = scan alt "labelDef")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_raises : scan db "raises" = scan alt "raises")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    avoidB db = avoidB alt := by
  funext t stop x y
  simp only [avoidB,
    someId,
    _domainEq,
    (R22_reads db alt _domainEq h_adjacentStmt h_branchArm h_buildPath h_byteSize h_fallsThrough h_fileIn h_handler h_jumpTo h_labelDef h_memberOf h_optionAt h_raises h_rangeAt h_requiresFlag h_targetUnit h_tokenRole h_validTarget)]

def avoidPathB (db : Base) (t stop x y : Nat) := warshall (avoidB db t stop) db.ids x y
def avoidPathP (db : Base) (t stop x y : Nat) := Via (avoidP db t stop) db.ids x y
theorem avoidPath_correct (db : Base) (t stop x y : Nat) :
    avoidPathB db t stop x y = true ↔ avoidPathP db t stop x y :=
  warshall_ok _ _ (avoid_correct db t stop) _ _ _

-- Changing any other base tables preserves this answer.
theorem avoidPath_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_adjacentStmt : scan db "adjacentStmt" = scan alt "adjacentStmt")
    (h_branchArm : scan db "branchArm" = scan alt "branchArm")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_fallsThrough : scan db "fallsThrough" = scan alt "fallsThrough")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_handler : scan db "handler" = scan alt "handler")
    (h_jumpTo : scan db "jumpTo" = scan alt "jumpTo")
    (h_labelDef : scan db "labelDef" = scan alt "labelDef")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_raises : scan db "raises" = scan alt "raises")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    avoidPathB db = avoidPathB alt := by
  funext t stop x y
  simp only [avoidPathB,
    someId,
    _domainEq,
    (avoid_reads db alt _domainEq h_adjacentStmt h_branchArm h_buildPath h_byteSize h_fallsThrough h_fileIn h_handler h_jumpTo h_labelDef h_memberOf h_optionAt h_raises h_rangeAt h_requiresFlag h_targetUnit h_tokenRole h_validTarget)]

def controlPathB (db : Base) (t x y : Nat) := warshall (R22B db t) db.ids x y
def controlPathP (db : Base) (t x y : Nat) := Via (R22P db t) db.ids x y
theorem controlPath_correct (db : Base) (t x y : Nat) :
    controlPathB db t x y = true ↔ controlPathP db t x y :=
  warshall_ok _ _ (R22_correct db t) _ _ _

-- Changing any other base tables preserves this answer.
theorem controlPath_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_adjacentStmt : scan db "adjacentStmt" = scan alt "adjacentStmt")
    (h_branchArm : scan db "branchArm" = scan alt "branchArm")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_fallsThrough : scan db "fallsThrough" = scan alt "fallsThrough")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_handler : scan db "handler" = scan alt "handler")
    (h_jumpTo : scan db "jumpTo" = scan alt "jumpTo")
    (h_labelDef : scan db "labelDef" = scan alt "labelDef")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_raises : scan db "raises" = scan alt "raises")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    controlPathB db = controlPathB alt := by
  funext t x y
  simp only [controlPathB,
    someId,
    _domainEq,
    (R22_reads db alt _domainEq h_adjacentStmt h_branchArm h_buildPath h_byteSize h_fallsThrough h_fileIn h_handler h_jumpTo h_labelDef h_memberOf h_optionAt h_raises h_rangeAt h_requiresFlag h_targetUnit h_tokenRole h_validTarget)]

-- 仅针对到唯一出口的有限路径，排除根本到不了出口的结点。
def postDomP (db : Base) (t x y : Nat) : Prop :=
  (∃ exitId ∈ db.ids, ((fact db "exitOf" [t, exitId]) ∧ ((x = exitId) ∨ (controlPathP db t x exitId)) ∧ ((x = y) ∨ ((¬ (x = exitId)) ∧ (¬ (avoidPathP db t y x exitId))))))

def postDomB (db : Base) (t x y : Nat) : Bool :=
  (someId db (fun exitId => ((scan db "exitOf" [t, exitId]) && ((decide (x = exitId)) || (controlPathB db t x exitId)) && ((decide (x = y)) || ((!(decide (x = exitId))) && (!(avoidPathB db t y x exitId)))))))

theorem postDom_correct (db : Base) (t x y : Nat) :
    postDomB db t x y = true ↔ postDomP db t x y := by
  simp only [postDomB, postDomP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, avoidPath_correct, controlPath_correct]

-- Changing any other base tables preserves this answer.
theorem postDom_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_adjacentStmt : scan db "adjacentStmt" = scan alt "adjacentStmt")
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
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_raises : scan db "raises" = scan alt "raises")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    postDomB db = postDomB alt := by
  funext t x y
  simp only [postDomB,
    someId,
    _domainEq,
    (avoidPath_reads db alt _domainEq h_adjacentStmt h_branchArm h_buildPath h_byteSize h_fallsThrough h_fileIn h_handler h_jumpTo h_labelDef h_memberOf h_optionAt h_raises h_rangeAt h_requiresFlag h_targetUnit h_tokenRole h_validTarget),
    (controlPath_reads db alt _domainEq h_adjacentStmt h_branchArm h_buildPath h_byteSize h_fallsThrough h_fileIn h_handler h_jumpTo h_labelDef h_memberOf h_optionAt h_raises h_rangeAt h_requiresFlag h_targetUnit h_tokenRole h_validTarget),
    h_exitOf]

-- 后继被目标后支配，条件自身不被目标严格后支配。假定出口唯一。
def R23P (db : Base) (t cond op : Nat) : Prop :=
  (∃ succ ∈ db.ids, ((R22P db t cond succ) ∧ (postDomP db t succ op) ∧ ((cond = op) ∨ (¬ (postDomP db t cond op)))))

def R23B (db : Base) (t cond op : Nat) : Bool :=
  (someId db (fun succ => ((R22B db t cond succ) && (postDomB db t succ op) && ((decide (cond = op)) || (!(postDomB db t cond op))))))

theorem R23_correct (db : Base) (t cond op : Nat) :
    R23B db t cond op = true ↔ R23P db t cond op := by
  simp only [R23B, R23P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R22_correct, postDom_correct]

-- Changing any other base tables preserves this answer.
theorem R23_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_adjacentStmt : scan db "adjacentStmt" = scan alt "adjacentStmt")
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
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_raises : scan db "raises" = scan alt "raises")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R23B db = R23B alt := by
  funext t cond op
  simp only [R23B,
    someId,
    _domainEq,
    (R22_reads db alt _domainEq h_adjacentStmt h_branchArm h_buildPath h_byteSize h_fallsThrough h_fileIn h_handler h_jumpTo h_labelDef h_memberOf h_optionAt h_raises h_rangeAt h_requiresFlag h_targetUnit h_tokenRole h_validTarget),
    (postDom_reads db alt _domainEq h_adjacentStmt h_branchArm h_buildPath h_byteSize h_exitOf h_fallsThrough h_fileIn h_handler h_jumpTo h_labelDef h_memberOf h_optionAt h_raises h_rangeAt h_requiresFlag h_targetUnit h_tokenRole h_validTarget)]

-- 赋值传播边从值来源指向接收变量。
def copiesP (db : Base) (t x y : Nat) : Prop :=
  (∃ op ∈ db.ids, (∃ k ∈ db.ids, ((R20P db t op k) ∧ (fact db "assignVar" [op, x, y]))))

def copiesB (db : Base) (t x y : Nat) : Bool :=
  (someId db (fun op => (someId db (fun k => ((R20B db t op k) && (scan db "assignVar" [op, x, y]))))))

theorem copies_correct (db : Base) (t x y : Nat) :
    copiesB db t x y = true ↔ copiesP db t x y := by
  simp only [copiesB, copiesP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R20_correct]

-- Changing any other base tables preserves this answer.
theorem copies_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_assignVar : scan db "assignVar" = scan alt "assignVar")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    copiesB db = copiesB alt := by
  funext t x y
  simp only [copiesB,
    someId,
    _domainEq,
    (R20_reads db alt _domainEq h_buildPath h_byteSize h_fileIn h_memberOf h_optionAt h_rangeAt h_requiresFlag h_targetUnit h_tokenRole h_validTarget),
    h_assignVar]

def copyPathB (db : Base) (t x y : Nat) := warshall (copiesB db t) db.ids x y
def copyPathP (db : Base) (t x y : Nat) := Via (copiesP db t) db.ids x y
theorem copyPath_correct (db : Base) (t x y : Nat) :
    copyPathB db t x y = true ↔ copyPathP db t x y :=
  warshall_ok _ _ (copies_correct db t) _ _ _

-- Changing any other base tables preserves this answer.
theorem copyPath_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_assignVar : scan db "assignVar" = scan alt "assignVar")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    copyPathB db = copyPathB alt := by
  funext t x y
  simp only [copyPathB,
    someId,
    _domainEq,
    (copies_reads db alt _domainEq h_assignVar h_buildPath h_byteSize h_fileIn h_memberOf h_optionAt h_rangeAt h_requiresFlag h_targetUnit h_tokenRole h_validTarget)]

-- 按分配点、变量拷贝闭包及字段求可能读写。0 读，1 写。未建模任意堆加载。
def R24P (db : Base) (t op mode obj field : Nat) : Prop :=
  (∃ v ∈ db.ids, (∃ origin ∈ db.ids, (∃ k ∈ db.ids, ((R20P db t op k) ∧ (fact db "operand" [op, mode, v, field]) ∧ (fact db "allocation" [origin, obj]) ∧ ((v = origin) ∨ (copyPathP db t origin v))))))

def R24B (db : Base) (t op mode obj field : Nat) : Bool :=
  (someId db (fun v => (someId db (fun origin => (someId db (fun k => ((R20B db t op k) && (scan db "operand" [op, mode, v, field]) && (scan db "allocation" [origin, obj]) && ((decide (v = origin)) || (copyPathB db t origin v)))))))))

theorem R24_correct (db : Base) (t op mode obj field : Nat) :
    R24B db t op mode obj field = true ↔ R24P db t op mode obj field := by
  simp only [R24B, R24P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R20_correct, copyPath_correct]

-- Changing any other base tables preserves this answer.
theorem R24_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_allocation : scan db "allocation" = scan alt "allocation")
    (h_assignVar : scan db "assignVar" = scan alt "assignVar")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_operand : scan db "operand" = scan alt "operand")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R24B db = R24B alt := by
  funext t op mode obj field
  simp only [R24B,
    someId,
    _domainEq,
    (R20_reads db alt _domainEq h_buildPath h_byteSize h_fileIn h_memberOf h_optionAt h_rangeAt h_requiresFlag h_targetUnit h_tokenRole h_validTarget),
    (copyPath_reads db alt _domainEq h_assignVar h_buildPath h_byteSize h_fileIn h_memberOf h_optionAt h_rangeAt h_requiresFlag h_targetUnit h_tokenRole h_validTarget),
    h_allocation,
    h_operand]

-- 仅唯一且无条件覆盖同一具体位置才强杀。
def killsP (db : Base) (t node obj field : Nat) : Prop :=
  ((R24P db t node 1 obj field) ∧ (fact db "singletonObject" [obj]) ∧ (fact db "unconditional" [node]) ∧ (¬ (∃ o ∈ db.ids, ((R24P db t node 1 o field) ∧ (¬ (o = obj))))))

def killsB (db : Base) (t node obj field : Nat) : Bool :=
  ((R24B db t node 1 obj field) && (scan db "singletonObject" [obj]) && (scan db "unconditional" [node]) && (!(someId db (fun o => ((R24B db t node 1 o field) && (!(decide (o = obj))))))))

theorem kills_correct (db : Base) (t node obj field : Nat) :
    killsB db t node obj field = true ↔ killsP db t node obj field := by
  simp only [killsB, killsP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R24_correct]

-- Changing any other base tables preserves this answer.
theorem kills_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_allocation : scan db "allocation" = scan alt "allocation")
    (h_assignVar : scan db "assignVar" = scan alt "assignVar")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_operand : scan db "operand" = scan alt "operand")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_singletonObject : scan db "singletonObject" = scan alt "singletonObject")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_unconditional : scan db "unconditional" = scan alt "unconditional")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    killsB db = killsB alt := by
  funext t node obj field
  simp only [killsB,
    someId,
    _domainEq,
    (R24_reads db alt _domainEq h_allocation h_assignVar h_buildPath h_byteSize h_fileIn h_memberOf h_operand h_optionAt h_rangeAt h_requiresFlag h_targetUnit h_tokenRole h_validTarget),
    h_singletonObject,
    h_unconditional]

-- 从源节点离开前检查覆盖。
def liveStepP (db : Base) (t obj field x y : Nat) : Prop :=
  ((R22P db t x y) ∧ (¬ (killsP db t x obj field)))

def liveStepB (db : Base) (t obj field x y : Nat) : Bool :=
  ((R22B db t x y) && (!(killsB db t x obj field)))

theorem liveStep_correct (db : Base) (t obj field x y : Nat) :
    liveStepB db t obj field x y = true ↔ liveStepP db t obj field x y := by
  simp only [liveStepB, liveStepP,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R22_correct, kills_correct]

-- Changing any other base tables preserves this answer.
theorem liveStep_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_adjacentStmt : scan db "adjacentStmt" = scan alt "adjacentStmt")
    (h_allocation : scan db "allocation" = scan alt "allocation")
    (h_assignVar : scan db "assignVar" = scan alt "assignVar")
    (h_branchArm : scan db "branchArm" = scan alt "branchArm")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_fallsThrough : scan db "fallsThrough" = scan alt "fallsThrough")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_handler : scan db "handler" = scan alt "handler")
    (h_jumpTo : scan db "jumpTo" = scan alt "jumpTo")
    (h_labelDef : scan db "labelDef" = scan alt "labelDef")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_operand : scan db "operand" = scan alt "operand")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_raises : scan db "raises" = scan alt "raises")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_singletonObject : scan db "singletonObject" = scan alt "singletonObject")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_unconditional : scan db "unconditional" = scan alt "unconditional")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    liveStepB db = liveStepB alt := by
  funext t obj field x y
  simp only [liveStepB,
    someId,
    _domainEq,
    (R22_reads db alt _domainEq h_adjacentStmt h_branchArm h_buildPath h_byteSize h_fallsThrough h_fileIn h_handler h_jumpTo h_labelDef h_memberOf h_optionAt h_raises h_rangeAt h_requiresFlag h_targetUnit h_tokenRole h_validTarget),
    (kills_reads db alt _domainEq h_allocation h_assignVar h_buildPath h_byteSize h_fileIn h_memberOf h_operand h_optionAt h_rangeAt h_requiresFlag h_singletonObject h_targetUnit h_tokenRole h_unconditional h_validTarget)]

def livePathB (db : Base) (t obj field x y : Nat) := warshall (liveStepB db t obj field) db.ids x y
def livePathP (db : Base) (t obj field x y : Nat) := Via (liveStepP db t obj field) db.ids x y
theorem livePath_correct (db : Base) (t obj field x y : Nat) :
    livePathB db t obj field x y = true ↔ livePathP db t obj field x y :=
  warshall_ok _ _ (liveStep_correct db t obj field) _ _ _

-- Changing any other base tables preserves this answer.
theorem livePath_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_adjacentStmt : scan db "adjacentStmt" = scan alt "adjacentStmt")
    (h_allocation : scan db "allocation" = scan alt "allocation")
    (h_assignVar : scan db "assignVar" = scan alt "assignVar")
    (h_branchArm : scan db "branchArm" = scan alt "branchArm")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_fallsThrough : scan db "fallsThrough" = scan alt "fallsThrough")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_handler : scan db "handler" = scan alt "handler")
    (h_jumpTo : scan db "jumpTo" = scan alt "jumpTo")
    (h_labelDef : scan db "labelDef" = scan alt "labelDef")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_operand : scan db "operand" = scan alt "operand")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_raises : scan db "raises" = scan alt "raises")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_singletonObject : scan db "singletonObject" = scan alt "singletonObject")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_unconditional : scan db "unconditional" = scan alt "unconditional")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    livePathB db = livePathB alt := by
  funext t obj field x y
  simp only [livePathB,
    someId,
    _domainEq,
    (liveStep_reads db alt _domainEq h_adjacentStmt h_allocation h_assignVar h_branchArm h_buildPath h_byteSize h_fallsThrough h_fileIn h_handler h_jumpTo h_labelDef h_memberOf h_operand h_optionAt h_raises h_rangeAt h_requiresFlag h_singletonObject h_targetUnit h_tokenRole h_unconditional h_validTarget)]

-- 源写入后的第一步不杀自身；后续路径不越过确定覆盖。使用发生在目标覆盖前。
def R25P (db : Base) (t source use obj field : Nat) : Prop :=
  ((R24P db t source 1 obj field) ∧ (R24P db t use 0 obj field) ∧ (∃ nextId ∈ db.ids, ((R22P db t source nextId) ∧ ((nextId = use) ∨ (livePathP db t obj field nextId use)))))

def R25B (db : Base) (t source use obj field : Nat) : Bool :=
  ((R24B db t source 1 obj field) && (R24B db t use 0 obj field) && (someId db (fun nextId => ((R22B db t source nextId) && ((decide (nextId = use)) || (livePathB db t obj field nextId use))))))

theorem R25_correct (db : Base) (t source use obj field : Nat) :
    R25B db t source use obj field = true ↔ R25P db t source use obj field := by
  simp only [R25B, R25P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R22_correct, R24_correct, livePath_correct]

-- Changing any other base tables preserves this answer.
theorem R25_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
    (h_adjacentStmt : scan db "adjacentStmt" = scan alt "adjacentStmt")
    (h_allocation : scan db "allocation" = scan alt "allocation")
    (h_assignVar : scan db "assignVar" = scan alt "assignVar")
    (h_branchArm : scan db "branchArm" = scan alt "branchArm")
    (h_buildPath : scan db "buildPath" = scan alt "buildPath")
    (h_byteSize : scan db "byteSize" = scan alt "byteSize")
    (h_fallsThrough : scan db "fallsThrough" = scan alt "fallsThrough")
    (h_fileIn : scan db "fileIn" = scan alt "fileIn")
    (h_handler : scan db "handler" = scan alt "handler")
    (h_jumpTo : scan db "jumpTo" = scan alt "jumpTo")
    (h_labelDef : scan db "labelDef" = scan alt "labelDef")
    (h_memberOf : scan db "memberOf" = scan alt "memberOf")
    (h_operand : scan db "operand" = scan alt "operand")
    (h_optionAt : scan db "optionAt" = scan alt "optionAt")
    (h_raises : scan db "raises" = scan alt "raises")
    (h_rangeAt : scan db "rangeAt" = scan alt "rangeAt")
    (h_requiresFlag : scan db "requiresFlag" = scan alt "requiresFlag")
    (h_singletonObject : scan db "singletonObject" = scan alt "singletonObject")
    (h_targetUnit : scan db "targetUnit" = scan alt "targetUnit")
    (h_tokenRole : scan db "tokenRole" = scan alt "tokenRole")
    (h_unconditional : scan db "unconditional" = scan alt "unconditional")
    (h_validTarget : scan db "validTarget" = scan alt "validTarget") :
    R25B db = R25B alt := by
  funext t source use obj field
  simp only [R25B,
    someId,
    _domainEq,
    (R22_reads db alt _domainEq h_adjacentStmt h_branchArm h_buildPath h_byteSize h_fallsThrough h_fileIn h_handler h_jumpTo h_labelDef h_memberOf h_optionAt h_raises h_rangeAt h_requiresFlag h_targetUnit h_tokenRole h_validTarget),
    (R24_reads db alt _domainEq h_allocation h_assignVar h_buildPath h_byteSize h_fileIn h_memberOf h_operand h_optionAt h_rangeAt h_requiresFlag h_targetUnit h_tokenRole h_validTarget),
    (livePath_reads db alt _domainEq h_adjacentStmt h_allocation h_assignVar h_branchArm h_buildPath h_byteSize h_fallsThrough h_fileIn h_handler h_jumpTo h_labelDef h_memberOf h_operand h_optionAt h_raises h_rangeAt h_requiresFlag h_singletonObject h_targetUnit h_tokenRole h_unconditional h_validTarget)]

-- 按相同目标与位置连接实参、形参。命名与默认实参需先展开。
def R26P (db : Base) (t site arg method param : Nat) : Prop :=
  (∃ i ∈ db.ids, ((R18P db t site method) ∧ (R21P db t site i arg) ∧ (fact db "formalAt" [method, i, param])))

def R26B (db : Base) (t site arg method param : Nat) : Bool :=
  (someId db (fun i => ((R18B db t site method) && (R21B db t site i arg) && (scan db "formalAt" [method, i, param]))))

theorem R26_correct (db : Base) (t site arg method param : Nat) :
    R26B db t site arg method param = true ↔ R26P db t site arg method param := by
  simp only [R26B, R26P,
    and_assoc, or_assoc, scan_ok, someId_ok, Bool.and_eq_true, Bool.or_eq_true, neg_ok, decide_eq_true_eq, R18_correct, R21_correct]

-- Changing any other base tables preserves this answer.
theorem R26_reads (db alt : Base) (_domainEq : db.ids = alt.ids)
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
    R26B db = R26B alt := by
  funext t site arg method param
  simp only [R26B,
    someId,
    _domainEq,
    (R18_reads db alt _domainEq h_baseClause h_bodyScope h_buildPath h_byteSize h_callArity h_calleeName h_completeScope h_concrete h_enclosing h_expects h_exported h_fileIn h_formalArity h_headToken h_lexical h_literalType h_memberOf h_optionAt h_parameterType h_rangeAt h_receiverAt h_renderedType h_requiresFlag h_sameType h_scopeFile h_scopeLink h_sealedType h_slotKey h_spelling h_staticMethod h_syntaxChild h_targetUnit h_tokenRole h_typeArgs h_typeDecl h_typeVariable h_validTarget),
    (R21_reads db alt _domainEq h_buildPath h_byteSize h_childAt h_enclosing h_fileIn h_memberOf h_optionAt h_rangeAt h_requiresFlag h_syntaxChild h_targetUnit h_tokenRole h_validTarget),
    h_formalAt]

end TriAI.E2E
