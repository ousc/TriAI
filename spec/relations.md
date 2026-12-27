# 关系目录

[系统规范](README.md) · [基础表](schema.md) · [辅助谓词](predicates.md) · [论文与推导](../lean/README.md#derive)

签名左侧全部为可绑定参数。自由变量由调用者指定，枚举输出时按参数顺序遍历活动域并返回满足公式的元组。ex 的末项为谓词，前面每一项为在活动域内绑定的变量。and 优先于 or。每条规则的正确性定理把布尔判定与下方逻辑规格双向连接。读取定理要求活动域相同及列出的每张表成员关系相同，允许其余表任意变化。清单给出安全上界，不能据此认定每一列都不可删除。

<a id="R01"></a>

## R01　工作区 → 锁定 → 仓库修订

由固定工作区的分支解析记录与修订树确定选中版本。

```text
R01 w repo rev ⇔ ex(branch,tree,refAt(w,branch,repo,rev) and treeOf(rev,tree))
```

[证明 R01_correct 和 R01_reads](../lean/TriAI/E2EA.lean) · [推导与依据](../lean/README.md#rel1)

依赖表　[refAt](schema.md#refAt)、[treeOf](schema.md#treeOf)

<a id="R02"></a>

## R02　模块 → 依赖 → 模块修订

按请求位置连接实际选择，仅返回在工作区中锁定的依赖。并存版本以独立挂载槽区分。

```text
R02 w modId dep rev ⇔ ex(req,repo,requires(modId,req,dep) and packageRepo(dep,repo) and picked(w,req,rev) and R01(w,repo,rev))
```

[证明 R02_correct 和 R02_reads](../lean/TriAI/E2EA.lean) · [推导与依据](../lean/README.md#rel2)

依赖表　[packageRepo](schema.md#packageRepo)、[picked](schema.md#picked)、[refAt](schema.md#refAt)、[requires](schema.md#requires)、[treeOf](schema.md#treeOf)

<a id="R03"></a>

## R03　提交 → 父提交、目录与内容

分别投影父修订、树和内容对象。父序与路径仍在起始记录。

```text
R03 rev kind obj ⇔ ((kind==0 and ex(pos,parentAt(rev,pos,obj))) or (kind==1 and treeOf(rev,obj)) or (kind==2 and ex(tree,file,path,treeOf(rev,tree) and fileIn(tree,file,path,obj))))
```

[证明 R03_correct 和 R03_reads](../lean/TriAI/E2EA.lean) · [推导与依据](../lean/README.md#rel3)

依赖表　[fileIn](schema.md#fileIn)、[parentAt](schema.md#parentAt)、[treeOf](schema.md#treeOf)

<a id="R04"></a>

## R04　文件出现 → 包含 → 源码位置

用文件内容长度验证半开区间。

```text
R04 file pos ⇔ ex(tree,path,blob,size,lo,hi,fileIn(tree,file,path,blob) and byteSize(blob,size) and rangeAt(pos,file,lo,hi) and lo<=hi and hi<=size)
```

[证明 R04_correct 和 R04_reads](../lean/TriAI/E2EA.lean) · [推导与依据](../lean/README.md#rel4)

依赖表　[byteSize](schema.md#byteSize)、[fileIn](schema.md#fileIn)、[rangeAt](schema.md#rangeAt)

<a id="R05"></a>

## R05　文件 → 生效于 → 构建目标

路径按析取范式记录，一条路径全部开关满足才可达。缺值不作否定证据。

```text
R05 t file ⇔ ex(path,unitId,targetUnit(t,unitId) and memberOf(unitId,file) and buildPath(unitId,file,path) and validTarget(t) and not ex(opt,val,requiresFlag(path,opt,val) and not optionAt(t,opt,val)))
```

[证明 R05_correct 和 R05_reads](../lean/TriAI/E2EA.lean) · [推导与依据](../lean/README.md#rel5)

依赖表　[buildPath](schema.md#buildPath)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[requiresFlag](schema.md#requiresFlag)、[targetUnit](schema.md#targetUnit)、[validTarget](schema.md#validTarget)

<a id="R06"></a>

## R06　工作区 → 可见依赖闭包

从工作区根沿公开边求含根闭包，模块身份带解算上下文。

```text
R06 w dep ⇔ ex(root,rootModule(w,root) and (root==dep or depPath(w,root,dep)))
```

[证明 R06_correct 和 R06_reads](../lean/TriAI/E2EA.lean) · [推导与依据](../lean/README.md#rel6)

依赖表　[exposed](schema.md#exposed)、[packageRepo](schema.md#packageRepo)、[picked](schema.md#picked)、[refAt](schema.md#refAt)、[requires](schema.md#requires)、[rootModule](schema.md#rootModule)、[treeOf](schema.md#treeOf)

<a id="R07"></a>

## R07　作用域 → 包含 → 声明或引用

在生效文件内按词法所属和声明、引用角色选择。

```text
R07 t scope occ ⇔ ex(file,role,R05(t,file) and R04(file,occ) and lexical(occ,scope,role) and (role==0 or role==1))
```

[证明 R07_correct 和 R07_reads](../lean/TriAI/E2EA.lean) · [推导与依据](../lean/README.md#rel7)

依赖表　[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[fileIn](schema.md#fileIn)、[lexical](schema.md#lexical)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[rangeAt](schema.md#rangeAt)、[requiresFlag](schema.md#requiresFlag)、[targetUnit](schema.md#targetUnit)、[validTarget](schema.md#validTarget)

<a id="R08"></a>

## R08　作用域 → 父级或显式导入 → 作用域描述

区分父级和导入；受限语言模型只允许这两类边。

```text
R08 t scope outer ⇔ ex(file,kind,scopeFile(scope,file) and R05(t,file) and scopeLink(scope,kind,outer) and (kind==0 or kind==1))
```

[证明 R08_correct 和 R08_reads](../lean/TriAI/E2EA.lean) · [推导与依据](../lean/README.md#rel8)

依赖表　[buildPath](schema.md#buildPath)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[requiresFlag](schema.md#requiresFlag)、[scopeFile](schema.md#scopeFile)、[scopeLink](schema.md#scopeLink)、[targetUnit](schema.md#targetUnit)、[validTarget](schema.md#validTarget)

<a id="R09"></a>

## R09　引用 → 候选 → 声明集合

按词法与导入图的可达偏序排除更远声明，并列保留。语言特有导入优先级不在片段内。

```text
R09 t ref decl ⇔ rawName(t,ref,decl) and not ex(other,rawName(t,ref,other) and nearer(t,ref,other,decl))
```

[证明 R09_correct 和 R09_reads](../lean/TriAI/E2EA.lean) · [推导与依据](../lean/README.md#rel9)

依赖表　[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[exported](schema.md#exported)、[fileIn](schema.md#fileIn)、[lexical](schema.md#lexical)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[rangeAt](schema.md#rangeAt)、[requiresFlag](schema.md#requiresFlag)、[scopeFile](schema.md#scopeFile)、[scopeLink](schema.md#scopeLink)、[spelling](schema.md#spelling)、[targetUnit](schema.md#targetUnit)、[validTarget](schema.md#validTarget)

<a id="R10"></a>

## R10　引用 → 绑定 → 声明

在已封闭查找范围内只确认唯一适用候选。未覆盖隐式转换排名。

```text
R10 t ref decl ⇔ completeScope(t,ref) and viable(t,ref,decl) and not ex(other,viable(t,ref,other) and not other==decl)
```

[证明 R10_correct 和 R10_reads](../lean/TriAI/E2EA.lean) · [推导与依据](../lean/README.md#rel10)

依赖表　[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[callArity](schema.md#callArity)、[completeScope](schema.md#completeScope)、[expects](schema.md#expects)、[exported](schema.md#exported)、[fileIn](schema.md#fileIn)、[formalArity](schema.md#formalArity)、[lexical](schema.md#lexical)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[parameterType](schema.md#parameterType)、[rangeAt](schema.md#rangeAt)、[requiresFlag](schema.md#requiresFlag)、[scopeFile](schema.md#scopeFile)、[scopeLink](schema.md#scopeLink)、[spelling](schema.md#spelling)、[targetUnit](schema.md#targetUnit)、[validTarget](schema.md#validTarget)

<a id="R11"></a>

## R11　声明 → 所有使用点

交换查询参数反查确认使用点。

```text
R11 t decl ref ⇔ R10(t,ref,decl)
```

[证明 R11_correct 和 R11_reads](../lean/TriAI/E2EA.lean) · [推导与依据](../lean/README.md#rel11)

依赖表　[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[callArity](schema.md#callArity)、[completeScope](schema.md#completeScope)、[expects](schema.md#expects)、[exported](schema.md#exported)、[fileIn](schema.md#fileIn)、[formalArity](schema.md#formalArity)、[lexical](schema.md#lexical)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[parameterType](schema.md#parameterType)、[rangeAt](schema.md#rangeAt)、[requiresFlag](schema.md#requiresFlag)、[scopeFile](schema.md#scopeFile)、[scopeLink](schema.md#scopeLink)、[spelling](schema.md#spelling)、[targetUnit](schema.md#targetUnit)、[validTarget](schema.md#validTarget)

<a id="R12"></a>

## R12　类型 → 声明 → 成员

由类型体作用域定位成员。

```text
R12 t owner decl ⇔ ex(scope,bodyScope(owner,scope) and R07(t,scope,decl) and lexical(decl,scope,0))
```

[证明 R12_correct 和 R12_reads](../lean/TriAI/E2EA.lean) · [推导与依据](../lean/README.md#rel12)

依赖表　[bodyScope](schema.md#bodyScope)、[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[fileIn](schema.md#fileIn)、[lexical](schema.md#lexical)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[rangeAt](schema.md#rangeAt)、[requiresFlag](schema.md#requiresFlag)、[targetUnit](schema.md#targetUnit)、[validTarget](schema.md#validTarget)

<a id="R13"></a>

## R13　声明 → 写明 → 类型表达式

子节点角色 2 表示显式类型注记。

```text
R13 t decl expr ⇔ ex(scope,R07(t,scope,decl) and lexical(decl,scope,0) and syntaxChild(decl,2,expr))
```

[证明 R13_correct 和 R13_reads](../lean/TriAI/E2EA.lean) · [推导与依据](../lean/README.md#rel13)

依赖表　[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[fileIn](schema.md#fileIn)、[lexical](schema.md#lexical)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[rangeAt](schema.md#rangeAt)、[requiresFlag](schema.md#requiresFlag)、[syntaxChild](schema.md#syntaxChild)、[targetUnit](schema.md#targetUnit)、[validTarget](schema.md#validTarget)

<a id="R14"></a>

## R14　函数体 → 包含 → 调用点

角色 3 表示调用，按最近函数体归属，保留独立调用位置。

```text
R14 t fn site ⇔ ex(file,R05(t,file) and R04(file,site) and enclosing(site,fn) and tokenRole(site,3))
```

[证明 R14_correct 和 R14_reads](../lean/TriAI/E2EA.lean) · [推导与依据](../lean/README.md#rel14)

依赖表　[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[enclosing](schema.md#enclosing)、[fileIn](schema.md#fileIn)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[rangeAt](schema.md#rangeAt)、[requiresFlag](schema.md#requiresFlag)、[targetUnit](schema.md#targetUnit)、[tokenRole](schema.md#tokenRole)、[validTarget](schema.md#validTarget)

<a id="R15"></a>

## R15　类型 → 直接子类型或实现 → 类型

取显式基类头绑定与泛型实参。合法性片段为类型且非封闭。

```text
R15 t owner parent subst ⇔ ex(expr,ref,baseClause(owner,expr) and headToken(expr,ref) and R10(t,ref,parent) and typeArgs(expr,subst) and typeDecl(parent) and not sealedType(parent))
```

[证明 R15_correct 和 R15_reads](../lean/TriAI/E2EA.lean) · [推导与依据](../lean/README.md#rel15)

依赖表　[baseClause](schema.md#baseClause)、[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[callArity](schema.md#callArity)、[completeScope](schema.md#completeScope)、[expects](schema.md#expects)、[exported](schema.md#exported)、[fileIn](schema.md#fileIn)、[formalArity](schema.md#formalArity)、[headToken](schema.md#headToken)、[lexical](schema.md#lexical)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[parameterType](schema.md#parameterType)、[rangeAt](schema.md#rangeAt)、[requiresFlag](schema.md#requiresFlag)、[scopeFile](schema.md#scopeFile)、[scopeLink](schema.md#scopeLink)、[sealedType](schema.md#sealedType)、[spelling](schema.md#spelling)、[targetUnit](schema.md#targetUnit)、[typeArgs](schema.md#typeArgs)、[typeDecl](schema.md#typeDecl)、[validTarget](schema.md#validTarget)

<a id="R16"></a>

## R16　成员访问 → 类型替换 → 成员类型

直接成员与单层类型参数代换。解析接收者、声明及参数位置，不假设成员结果类型已知。

```text
R16 t access typ ⇔ ex(receiver,owner,decl,n,raw,ref,memberUse(access,receiver,ref) and R17(t,receiver,owner) and R12(t,owner,decl) and R10(t,ref,decl) and R13(t,decl,raw) and renderedType(raw,n) and ((not ex(i,typeParameter(owner,n,i)) and n==typ) or ex(i,typeParameter(owner,n,i) and instanceArg(receiver,i,typ))))
```

[证明 R16_correct 和 R16_reads](../lean/TriAI/E2EB.lean) · [推导与依据](../lean/README.md#rel16)

依赖表　[bodyScope](schema.md#bodyScope)、[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[callArity](schema.md#callArity)、[completeScope](schema.md#completeScope)、[expects](schema.md#expects)、[exported](schema.md#exported)、[fileIn](schema.md#fileIn)、[formalArity](schema.md#formalArity)、[instanceArg](schema.md#instanceArg)、[lexical](schema.md#lexical)、[literalType](schema.md#literalType)、[memberOf](schema.md#memberOf)、[memberUse](schema.md#memberUse)、[optionAt](schema.md#optionAt)、[parameterType](schema.md#parameterType)、[rangeAt](schema.md#rangeAt)、[renderedType](schema.md#renderedType)、[requiresFlag](schema.md#requiresFlag)、[sameType](schema.md#sameType)、[scopeFile](schema.md#scopeFile)、[scopeLink](schema.md#scopeLink)、[spelling](schema.md#spelling)、[syntaxChild](schema.md#syntaxChild)、[targetUnit](schema.md#targetUnit)、[typeDecl](schema.md#typeDecl)、[typeParameter](schema.md#typeParameter)、[typeVariable](schema.md#typeVariable)、[validTarget](schema.md#validTarget)

<a id="R17"></a>

## R17　表达式 → 推断类型 → 类型集合

有限类型域中存在满足显式类型、等式与字面量限制的联合赋值。类型变量编号与实体对齐。

```text
R17 t expr typ ⇔ typed(t,expr,typ)
```

[证明 R17_correct 和 R17_reads](../lean/TriAI/E2EB.lean) · [推导与依据](../lean/README.md#rel17)

依赖表　[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[fileIn](schema.md#fileIn)、[lexical](schema.md#lexical)、[literalType](schema.md#literalType)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[rangeAt](schema.md#rangeAt)、[renderedType](schema.md#renderedType)、[requiresFlag](schema.md#requiresFlag)、[sameType](schema.md#sameType)、[syntaxChild](schema.md#syntaxChild)、[targetUnit](schema.md#targetUnit)、[typeDecl](schema.md#typeDecl)、[typeVariable](schema.md#typeVariable)、[validTarget](schema.md#validTarget)

<a id="R18"></a>

## R18　调用点 → 可能派发到 → 实现集合

静态目标直接绑定。动态分派片段按接收者类型与方法槽匹配最近的显式或继承实现，不推测开放世界插件。

```text
R18 t site impl ⇔ ex(fn,ref,slot,R14(t,fn,site) and calleeName(site,ref) and R10(t,ref,slot) and ((staticMethod(slot) and slot==impl) or ex(receiver,owner,key,receiverAt(site,receiver) and R17(t,receiver,owner) and slotKey(slot,key) and dispatch(t,owner,key,impl))))
```

[证明 R18_correct 和 R18_reads](../lean/TriAI/E2EB.lean) · [推导与依据](../lean/README.md#rel18)

依赖表　[baseClause](schema.md#baseClause)、[bodyScope](schema.md#bodyScope)、[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[callArity](schema.md#callArity)、[calleeName](schema.md#calleeName)、[completeScope](schema.md#completeScope)、[concrete](schema.md#concrete)、[enclosing](schema.md#enclosing)、[expects](schema.md#expects)、[exported](schema.md#exported)、[fileIn](schema.md#fileIn)、[formalArity](schema.md#formalArity)、[headToken](schema.md#headToken)、[lexical](schema.md#lexical)、[literalType](schema.md#literalType)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[parameterType](schema.md#parameterType)、[rangeAt](schema.md#rangeAt)、[receiverAt](schema.md#receiverAt)、[renderedType](schema.md#renderedType)、[requiresFlag](schema.md#requiresFlag)、[sameType](schema.md#sameType)、[scopeFile](schema.md#scopeFile)、[scopeLink](schema.md#scopeLink)、[sealedType](schema.md#sealedType)、[slotKey](schema.md#slotKey)、[spelling](schema.md#spelling)、[staticMethod](schema.md#staticMethod)、[syntaxChild](schema.md#syntaxChild)、[targetUnit](schema.md#targetUnit)、[tokenRole](schema.md#tokenRole)、[typeArgs](schema.md#typeArgs)、[typeDecl](schema.md#typeDecl)、[typeVariable](schema.md#typeVariable)、[validTarget](schema.md#validTarget)

<a id="R19"></a>

## R19　函数 → 直接或间接调用 → 函数

非空调用闭包，递归可返回自身。仅表示抽象可达。

```text
R19 t caller callee ⇔ callPath(t,caller,callee)
```

[证明 R19_correct 和 R19_reads](../lean/TriAI/E2EB.lean) · [推导与依据](../lean/README.md#rel19)

依赖表　[baseClause](schema.md#baseClause)、[bodyScope](schema.md#bodyScope)、[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[callArity](schema.md#callArity)、[calleeName](schema.md#calleeName)、[completeScope](schema.md#completeScope)、[concrete](schema.md#concrete)、[enclosing](schema.md#enclosing)、[expects](schema.md#expects)、[exported](schema.md#exported)、[fileIn](schema.md#fileIn)、[formalArity](schema.md#formalArity)、[headToken](schema.md#headToken)、[lexical](schema.md#lexical)、[literalType](schema.md#literalType)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[parameterType](schema.md#parameterType)、[rangeAt](schema.md#rangeAt)、[receiverAt](schema.md#receiverAt)、[renderedType](schema.md#renderedType)、[requiresFlag](schema.md#requiresFlag)、[sameType](schema.md#sameType)、[scopeFile](schema.md#scopeFile)、[scopeLink](schema.md#scopeLink)、[sealedType](schema.md#sealedType)、[slotKey](schema.md#slotKey)、[spelling](schema.md#spelling)、[staticMethod](schema.md#staticMethod)、[syntaxChild](schema.md#syntaxChild)、[targetUnit](schema.md#targetUnit)、[tokenRole](schema.md#tokenRole)、[typeArgs](schema.md#typeArgs)、[typeDecl](schema.md#typeDecl)、[typeVariable](schema.md#typeVariable)、[validTarget](schema.md#validTarget)

<a id="R20"></a>

## R20　操作 → 具有 → 语法角色

由操作位置和语法角色提取。

```text
R20 t op role ⇔ ex(file,R04(file,op) and R05(t,file) and tokenRole(op,role))
```

[证明 R20_correct 和 R20_reads](../lean/TriAI/E2EB.lean) · [推导与依据](../lean/README.md#rel20)

依赖表　[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[fileIn](schema.md#fileIn)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[rangeAt](schema.md#rangeAt)、[requiresFlag](schema.md#requiresFlag)、[targetUnit](schema.md#targetUnit)、[tokenRole](schema.md#tokenRole)、[validTarget](schema.md#validTarget)

<a id="R21"></a>

## R21　调用点 → 携带 → 实参

按调用子节点位置与实参角色恢复次序。

```text
R21 t site i arg ⇔ ex(fn,R14(t,fn,site) and childAt(site,i,arg) and syntaxChild(site,4,arg))
```

[证明 R21_correct 和 R21_reads](../lean/TriAI/E2EB.lean) · [推导与依据](../lean/README.md#rel21)

依赖表　[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[childAt](schema.md#childAt)、[enclosing](schema.md#enclosing)、[fileIn](schema.md#fileIn)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[rangeAt](schema.md#rangeAt)、[requiresFlag](schema.md#requiresFlag)、[syntaxChild](schema.md#syntaxChild)、[targetUnit](schema.md#targetUnit)、[tokenRole](schema.md#tokenRole)、[validTarget](schema.md#validTarget)

<a id="R22"></a>

## R22　操作 → 后继 → 操作

由语句次序、可落下角色、分支、跳转标签及异常处理表构造后继。

```text
R22 t x y ⇔ ex(kind,R20(t,x,kind) and ((fallsThrough(kind) and adjacentStmt(x,y)) or branchArm(x,y) or ex(label,jumpTo(x,label) and labelDef(label,y)) or ex(err,raises(x,err) and handler(x,err,y))))
```

[证明 R22_correct 和 R22_reads](../lean/TriAI/E2EB.lean) · [推导与依据](../lean/README.md#rel22)

依赖表　[adjacentStmt](schema.md#adjacentStmt)、[branchArm](schema.md#branchArm)、[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[fallsThrough](schema.md#fallsThrough)、[fileIn](schema.md#fileIn)、[handler](schema.md#handler)、[jumpTo](schema.md#jumpTo)、[labelDef](schema.md#labelDef)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[raises](schema.md#raises)、[rangeAt](schema.md#rangeAt)、[requiresFlag](schema.md#requiresFlag)、[targetUnit](schema.md#targetUnit)、[tokenRole](schema.md#tokenRole)、[validTarget](schema.md#validTarget)

<a id="R23"></a>

## R23　条件 → 控制依赖 → 操作

后继被目标后支配，条件自身不被目标严格后支配。假定出口唯一。

```text
R23 t cond op ⇔ ex(succ,R22(t,cond,succ) and postDom(t,succ,op) and (cond==op or not postDom(t,cond,op)))
```

[证明 R23_correct 和 R23_reads](../lean/TriAI/E2EB.lean) · [推导与依据](../lean/README.md#rel23)

依赖表　[adjacentStmt](schema.md#adjacentStmt)、[branchArm](schema.md#branchArm)、[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[exitOf](schema.md#exitOf)、[fallsThrough](schema.md#fallsThrough)、[fileIn](schema.md#fileIn)、[handler](schema.md#handler)、[jumpTo](schema.md#jumpTo)、[labelDef](schema.md#labelDef)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[raises](schema.md#raises)、[rangeAt](schema.md#rangeAt)、[requiresFlag](schema.md#requiresFlag)、[targetUnit](schema.md#targetUnit)、[tokenRole](schema.md#tokenRole)、[validTarget](schema.md#validTarget)

<a id="R24"></a>

## R24　操作 → 读或写 → 存储位置

按分配点、变量拷贝闭包及字段求可能读写。0 读，1 写。未建模任意堆加载。

```text
R24 t op mode obj field ⇔ ex(v,origin,k,R20(t,op,k) and operand(op,mode,v,field) and allocation(origin,obj) and (v==origin or copyPath(t,origin,v)))
```

[证明 R24_correct 和 R24_reads](../lean/TriAI/E2EB.lean) · [推导与依据](../lean/README.md#rel24)

依赖表　[allocation](schema.md#allocation)、[assignVar](schema.md#assignVar)、[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[fileIn](schema.md#fileIn)、[memberOf](schema.md#memberOf)、[operand](schema.md#operand)、[optionAt](schema.md#optionAt)、[rangeAt](schema.md#rangeAt)、[requiresFlag](schema.md#requiresFlag)、[targetUnit](schema.md#targetUnit)、[tokenRole](schema.md#tokenRole)、[validTarget](schema.md#validTarget)

<a id="R25"></a>

## R25　定义点 → 值可到达 → 使用点

源写入后的第一步不杀自身；后续路径不越过确定覆盖。使用发生在目标覆盖前。

```text
R25 t source use obj field ⇔ R24(t,source,1,obj,field) and R24(t,use,0,obj,field) and ex(nextId,R22(t,source,nextId) and (nextId==use or livePath(t,obj,field,nextId,use)))
```

[证明 R25_correct 和 R25_reads](../lean/TriAI/E2EB.lean) · [推导与依据](../lean/README.md#rel25)

依赖表　[adjacentStmt](schema.md#adjacentStmt)、[allocation](schema.md#allocation)、[assignVar](schema.md#assignVar)、[branchArm](schema.md#branchArm)、[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[fallsThrough](schema.md#fallsThrough)、[fileIn](schema.md#fileIn)、[handler](schema.md#handler)、[jumpTo](schema.md#jumpTo)、[labelDef](schema.md#labelDef)、[memberOf](schema.md#memberOf)、[operand](schema.md#operand)、[optionAt](schema.md#optionAt)、[raises](schema.md#raises)、[rangeAt](schema.md#rangeAt)、[requiresFlag](schema.md#requiresFlag)、[singletonObject](schema.md#singletonObject)、[targetUnit](schema.md#targetUnit)、[tokenRole](schema.md#tokenRole)、[unconditional](schema.md#unconditional)、[validTarget](schema.md#validTarget)

<a id="R26"></a>

## R26　实参 → 传入 → 形参

按相同目标与位置连接实参、形参。命名与默认实参需先展开。

```text
R26 t site arg method param ⇔ ex(i,R18(t,site,method) and R21(t,site,i,arg) and formalAt(method,i,param))
```

[证明 R26_correct 和 R26_reads](../lean/TriAI/E2EB.lean) · [推导与依据](../lean/README.md#rel26)

依赖表　[baseClause](schema.md#baseClause)、[bodyScope](schema.md#bodyScope)、[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[callArity](schema.md#callArity)、[calleeName](schema.md#calleeName)、[childAt](schema.md#childAt)、[completeScope](schema.md#completeScope)、[concrete](schema.md#concrete)、[enclosing](schema.md#enclosing)、[expects](schema.md#expects)、[exported](schema.md#exported)、[fileIn](schema.md#fileIn)、[formalArity](schema.md#formalArity)、[formalAt](schema.md#formalAt)、[headToken](schema.md#headToken)、[lexical](schema.md#lexical)、[literalType](schema.md#literalType)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[parameterType](schema.md#parameterType)、[rangeAt](schema.md#rangeAt)、[receiverAt](schema.md#receiverAt)、[renderedType](schema.md#renderedType)、[requiresFlag](schema.md#requiresFlag)、[sameType](schema.md#sameType)、[scopeFile](schema.md#scopeFile)、[scopeLink](schema.md#scopeLink)、[sealedType](schema.md#sealedType)、[slotKey](schema.md#slotKey)、[spelling](schema.md#spelling)、[staticMethod](schema.md#staticMethod)、[syntaxChild](schema.md#syntaxChild)、[targetUnit](schema.md#targetUnit)、[tokenRole](schema.md#tokenRole)、[typeArgs](schema.md#typeArgs)、[typeDecl](schema.md#typeDecl)、[typeVariable](schema.md#typeVariable)、[validTarget](schema.md#validTarget)

<a id="R27"></a>

## R27　过程输入 → 影响摘要 → 输出或效应

过程输入与输出之间的平衡依赖，允许嵌套、递归与零步。调用和返回按调用点配对。

```text
R27 t fn x y ⇔ inputOf(fn,x) and outputOf(fn,y) and balanced(t,x,y)
```

[证明 R27_correct 和 R27_reads](../lean/TriAI/E2EC.lean) · [推导与依据](../lean/README.md#rel27)

依赖表　[adjacentStmt](schema.md#adjacentStmt)、[allocation](schema.md#allocation)、[assignVar](schema.md#assignVar)、[baseClause](schema.md#baseClause)、[bodyScope](schema.md#bodyScope)、[branchArm](schema.md#branchArm)、[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[callArity](schema.md#callArity)、[calleeName](schema.md#calleeName)、[childAt](schema.md#childAt)、[completeScope](schema.md#completeScope)、[concrete](schema.md#concrete)、[enclosing](schema.md#enclosing)、[exitOf](schema.md#exitOf)、[expects](schema.md#expects)、[exported](schema.md#exported)、[fallsThrough](schema.md#fallsThrough)、[fileIn](schema.md#fileIn)、[formalArity](schema.md#formalArity)、[formalAt](schema.md#formalAt)、[handler](schema.md#handler)、[headToken](schema.md#headToken)、[inputOf](schema.md#inputOf)、[jumpTo](schema.md#jumpTo)、[labelDef](schema.md#labelDef)、[lexical](schema.md#lexical)、[literalType](schema.md#literalType)、[memberOf](schema.md#memberOf)、[operand](schema.md#operand)、[operandAt](schema.md#operandAt)、[optionAt](schema.md#optionAt)、[outputOf](schema.md#outputOf)、[parameterType](schema.md#parameterType)、[pureRole](schema.md#pureRole)、[raises](schema.md#raises)、[rangeAt](schema.md#rangeAt)、[receiverAt](schema.md#receiverAt)、[renderedType](schema.md#renderedType)、[requiresFlag](schema.md#requiresFlag)、[returnSlot](schema.md#returnSlot)、[sameType](schema.md#sameType)、[scopeFile](schema.md#scopeFile)、[scopeLink](schema.md#scopeLink)、[sealedType](schema.md#sealedType)、[singletonObject](schema.md#singletonObject)、[slotKey](schema.md#slotKey)、[spelling](schema.md#spelling)、[staticMethod](schema.md#staticMethod)、[syntaxChild](schema.md#syntaxChild)、[targetUnit](schema.md#targetUnit)、[tokenRole](schema.md#tokenRole)、[typeArgs](schema.md#typeArgs)、[typeDecl](schema.md#typeDecl)、[typeVariable](schema.md#typeVariable)、[unconditional](schema.md#unconditional)、[validTarget](schema.md#validTarget)

<a id="R28"></a>

## R28　值或语句 → 前向或后向切片

正反同栈切片。只允许平衡路径，不含任意未返回前缀。

```text
R28 t direction x y ⇔ (direction==0 and balanced(t,x,y)) or (direction==1 and balanced(t,y,x))
```

[证明 R28_correct 和 R28_reads](../lean/TriAI/E2EC.lean) · [推导与依据](../lean/README.md#rel28)

依赖表　[adjacentStmt](schema.md#adjacentStmt)、[allocation](schema.md#allocation)、[assignVar](schema.md#assignVar)、[baseClause](schema.md#baseClause)、[bodyScope](schema.md#bodyScope)、[branchArm](schema.md#branchArm)、[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[callArity](schema.md#callArity)、[calleeName](schema.md#calleeName)、[childAt](schema.md#childAt)、[completeScope](schema.md#completeScope)、[concrete](schema.md#concrete)、[enclosing](schema.md#enclosing)、[exitOf](schema.md#exitOf)、[expects](schema.md#expects)、[exported](schema.md#exported)、[fallsThrough](schema.md#fallsThrough)、[fileIn](schema.md#fileIn)、[formalArity](schema.md#formalArity)、[formalAt](schema.md#formalAt)、[handler](schema.md#handler)、[headToken](schema.md#headToken)、[jumpTo](schema.md#jumpTo)、[labelDef](schema.md#labelDef)、[lexical](schema.md#lexical)、[literalType](schema.md#literalType)、[memberOf](schema.md#memberOf)、[operand](schema.md#operand)、[operandAt](schema.md#operandAt)、[optionAt](schema.md#optionAt)、[outputOf](schema.md#outputOf)、[parameterType](schema.md#parameterType)、[pureRole](schema.md#pureRole)、[raises](schema.md#raises)、[rangeAt](schema.md#rangeAt)、[receiverAt](schema.md#receiverAt)、[renderedType](schema.md#renderedType)、[requiresFlag](schema.md#requiresFlag)、[returnSlot](schema.md#returnSlot)、[sameType](schema.md#sameType)、[scopeFile](schema.md#scopeFile)、[scopeLink](schema.md#scopeLink)、[sealedType](schema.md#sealedType)、[singletonObject](schema.md#singletonObject)、[slotKey](schema.md#slotKey)、[spelling](schema.md#spelling)、[staticMethod](schema.md#staticMethod)、[syntaxChild](schema.md#syntaxChild)、[targetUnit](schema.md#targetUnit)、[tokenRole](schema.md#tokenRole)、[typeArgs](schema.md#typeArgs)、[typeDecl](schema.md#typeDecl)、[typeVariable](schema.md#typeVariable)、[unconditional](schema.md#unconditional)、[validTarget](schema.md#validTarget)

<a id="R29"></a>

## R29　端点 → 声明使用 → 操作或资源

从端点标注提取生产或消费角色。

```text
R29 endpoint op role ⇔ ex(attr,annotation(endpoint,attr) and protocolTag(attr,op,role))
```

[证明 R29_correct 和 R29_reads](../lean/TriAI/E2EC.lean) · [推导与依据](../lean/README.md#rel29)

依赖表　[annotation](schema.md#annotation)、[protocolTag](schema.md#protocolTag)

<a id="R30"></a>

## R30　协议 → 定义 → 字段

按协议记录与字段槽保留稳定字段号。

```text
R30 proto field number ⇔ ex(group,recordBody(proto,group) and fieldSlot(group,number,field))
```

[证明 R30_correct 和 R30_reads](../lean/TriAI/E2EC.lean) · [推导与依据](../lean/README.md#rel30)

依赖表　[fieldSlot](schema.md#fieldSlot)、[recordBody](schema.md#recordBody)

<a id="R31"></a>

## R31　外部声明 → 候选链接 → 导出实现

符号、装载产物、约定、参数和返回布局全部相符，且可定位到实现。缺调试映射时不确认源码目标。

```text
R31 instId decl impl ⇔ ex(lib,symbol,abi,layout,ret,foreignSig(decl,symbol,abi,layout,ret) and loaded(instId,decl,lib) and exportSig(lib,symbol,abi,layout,ret) and debugOrigin(lib,symbol,impl))
```

[证明 R31_correct 和 R31_reads](../lean/TriAI/E2EC.lean) · [推导与依据](../lean/README.md#rel31)

依赖表　[debugOrigin](schema.md#debugOrigin)、[exportSig](schema.md#exportSig)、[foreignSig](schema.md#foreignSig)、[loaded](schema.md#loaded)

<a id="R32"></a>

## R32　调用或处理器 → 对应 → 协议操作

在归一化服务名、方法、路由、版本上做完整匹配。

```text
R32 endpoint op role ⇔ R29(endpoint,op,role) and ex(service,verb,path,version,descriptor(op,service,verb,path,version) and endpointSpec(endpoint,service,verb,path,version))
```

[证明 R32_correct 和 R32_reads](../lean/TriAI/E2EC.lean) · [推导与依据](../lean/README.md#rel32)

依赖表　[annotation](schema.md#annotation)、[descriptor](schema.md#descriptor)、[endpointSpec](schema.md#endpointSpec)、[protocolTag](schema.md#protocolTag)

<a id="R33"></a>

## R33　发送端 → 可能到达 → 接收端

同一部署和环境赋值作可满足性见证。资源分支要求同世代、非空半开区间重叠。候选不能当成执行。

```text
R33 sender receiver ctx ⇔ ex(op,deploy,gate,R32(sender,op,0) and R32(receiver,op,1) and emits(sender,ctx) and inDeployment(ctx,deploy) and route(deploy,op,sender,receiver,gate) and gateValue(gate,ctx,1) and accepts(receiver,ctx)) or ex(obj,gen,l,h,p,q,ex(deploy,inDeployment(ctx,deploy)) and writeRegion(sender,obj,gen,l,h,ctx) and regionOwner(ctx,obj,gen) and readRegion(receiver,obj,gen,p,q,ctx) and l<h and p<q and l<q and p<h)
```

[证明 R33_correct 和 R33_reads](../lean/TriAI/E2EC.lean) · [推导与依据](../lean/README.md#rel33)

依赖表　[accepts](schema.md#accepts)、[annotation](schema.md#annotation)、[descriptor](schema.md#descriptor)、[emits](schema.md#emits)、[endpointSpec](schema.md#endpointSpec)、[gateValue](schema.md#gateValue)、[inDeployment](schema.md#inDeployment)、[protocolTag](schema.md#protocolTag)、[readRegion](schema.md#readRegion)、[regionOwner](schema.md#regionOwner)、[route](schema.md#route)、[writeRegion](schema.md#writeRegion)

<a id="R34"></a>

## R34　事件 → 观测到 → 实例或事件

事件投影到实例或同运行的直接父事件，联合组与角色留在原记录。单条边不代表完整因果链。

```text
R34 eventId kind target ⇔ ex(runId,attempt,inst,stage,eventRow(runId,eventId,attempt,inst,stage) and ((kind==0 and target==inst) or (kind==1 and ex(group,role,attempt2,i,s,parentInput(eventId,group,role,target) and eventRow(runId,target,attempt2,i,s)))))
```

[证明 R34_correct 和 R34_reads](../lean/TriAI/E2EC.lean) · [推导与依据](../lean/README.md#rel34)

依赖表　[eventRow](schema.md#eventRow)、[parentInput](schema.md#parentInput)

<a id="R35"></a>

## R35　字段变化 → 潜在消费者集合

按可能连接、实际配置字段映射与读点寻找潜在消费方。

```text
R35 field receiver ⇔ ex(sender,ctx,proto,num,target,R30(proto,field,num) and R33(sender,receiver,ctx) and sendsField(sender,proto,field) and fieldMapping(sender,receiver,field,target) and readsField(receiver,target))
```

[证明 R35_correct 和 R35_reads](../lean/TriAI/E2EC.lean) · [推导与依据](../lean/README.md#rel35)

依赖表　[accepts](schema.md#accepts)、[annotation](schema.md#annotation)、[descriptor](schema.md#descriptor)、[emits](schema.md#emits)、[endpointSpec](schema.md#endpointSpec)、[fieldMapping](schema.md#fieldMapping)、[fieldSlot](schema.md#fieldSlot)、[gateValue](schema.md#gateValue)、[inDeployment](schema.md#inDeployment)、[protocolTag](schema.md#protocolTag)、[readRegion](schema.md#readRegion)、[readsField](schema.md#readsField)、[recordBody](schema.md#recordBody)、[regionOwner](schema.md#regionOwner)、[route](schema.md#route)、[sendsField](schema.md#sendsField)、[writeRegion](schema.md#writeRegion)

<a id="R36"></a>

## R36　注释或注解 → 描述 → 声明

注释与注解按语言给出的附着位置关联。

```text
R36 frag decl ⇔ ex(doc,kind,rangeAtDoc(frag,doc) and annotates(frag,decl,kind) and (kind==0 or kind==1))
```

[证明 R36_correct 和 R36_reads](../lean/TriAI/E2EC.lean) · [推导与依据](../lean/README.md#rel36)

依赖表　[annotates](schema.md#annotates)、[rangeAtDoc](schema.md#rangeAtDoc)

<a id="R37"></a>

## R37　显式契约 → 约束 → 参数、结果或效应

从显式规范条款投影被约束对象和角色。

```text
R37 clause obj role ⇔ ex(doc,formula,contractRow(doc,clause,role,formula) and subjectOf(clause,obj))
```

[证明 R37_correct 和 R37_reads](../lean/TriAI/E2EC.lean) · [推导与依据](../lean/README.md#rel37)

依赖表　[contractRow](schema.md#contractRow)、[subjectOf](schema.md#subjectOf)

<a id="R38"></a>

## R38　自然语言 → 候选契约

从可追到原文的已发布候选恢复非形式条款，不把模型提议当作契约证明。

```text
R38 frag decl clause ⇔ R36(frag,decl) and ex(task,item,releaseId,taskInput(task,frag) and candidateItem(task,item,clause) and published(releaseId,item) and not rejected(releaseId,item))
```

[证明 R38_correct 和 R38_reads](../lean/TriAI/E2EC.lean) · [推导与依据](../lean/README.md#rel38)

依赖表　[annotates](schema.md#annotates)、[candidateItem](schema.md#candidateItem)、[published](schema.md#published)、[rangeAtDoc](schema.md#rangeAtDoc)、[rejected](schema.md#rejected)、[taskInput](schema.md#taskInput)

<a id="R39"></a>

## R39　验证结果 → 检查 → 条款

从验证报告提取具体条款及判定，保留输入域。

```text
R39 report clause verdict ⇔ ex(build,method,domain,verification(report,build,clause,method,domain,verdict))
```

[证明 R39_correct 和 R39_reads](../lean/TriAI/E2EC.lean) · [推导与依据](../lean/README.md#rel39)

依赖表　[verification](schema.md#verification)

<a id="R40"></a>

## R40　运行事件 → 实际目标或效应

事件与实例一致才关联观测效应。

```text
R40 eventId obj effect ⇔ ex(inst,value,R34(eventId,0,inst) and observation(eventId,inst,obj,effect,value))
```

[证明 R40_correct 和 R40_reads](../lean/TriAI/E2EC.lean) · [推导与依据](../lean/README.md#rel40)

依赖表　[eventRow](schema.md#eventRow)、[observation](schema.md#observation)、[parentInput](schema.md#parentInput)

<a id="R41"></a>

## R41　契约变化 → 兼容性判断

完整有限输入输出真值域上检查旧前提下新保证是否蕴含旧保证。未封闭域不报告通过。

```text
R41 old new ⇔ completeDomain(old,new) and not ex(x,preCase(old,x) and (not preCase(new,x) or ex(y,postCase(new,x,y) and not postCase(old,x,y))))
```

[证明 R41_correct 和 R41_reads](../lean/TriAI/E2EC.lean) · [推导与依据](../lean/README.md#rel41)

依赖表　[completeDomain](schema.md#completeDomain)、[postCase](schema.md#postCase)、[preCase](schema.md#preCase)

<a id="R42"></a>

## R42　证据 → 支持或反驳 → 断言

从原始陈述取正反极性，限定在当时可见的来源。

```text
R42 snap ev claim sign ⇔ ex(valid,known,asOf(snap,valid,known) and visibleAt(ev,valid,known) and statement(ev,claim,sign) and (sign==0 or sign==1))
```

[证明 R42_correct 和 R42_reads](../lean/TriAI/E2ED.lean) · [推导与依据](../lean/README.md#rel42)

依赖表　[asOf](schema.md#asOf)、[envelope](schema.md#envelope)、[statement](schema.md#statement)

<a id="R43"></a>

## R43　断言 → 适用 → 快照和条件

要求存在适用证据。适用域与证据绑定，不从另一条记录借用条件。

```text
R43 snap claim ⇔ ex(ev,sign,ctx,R42(snap,ev,claim,sign) and scopeOf(ev,ctx) and enabledIn(snap,ctx))
```

[证明 R43_correct 和 R43_reads](../lean/TriAI/E2ED.lean) · [推导与依据](../lean/README.md#rel43)

依赖表　[asOf](schema.md#asOf)、[enabledIn](schema.md#enabledIn)、[envelope](schema.md#envelope)、[scopeOf](schema.md#scopeOf)、[statement](schema.md#statement)

<a id="R44"></a>

## R44　规则应用 → 读取 → 查询依赖

从执行日志提取单项、范围和规则读取，包含空探测。完备性取决于记录所有实际读取。

```text
R44 query dep ⇔ ex(step,kind,queryStep(query,step) and probe(step,kind,dep) and (kind==0 or kind==1 or kind==2))
```

[证明 R44_correct 和 R44_reads](../lean/TriAI/E2ED.lean) · [推导与依据](../lean/README.md#rel44)

依赖表　[probe](schema.md#probe)、[queryStep](schema.md#queryStep)

<a id="R45"></a>

## R45　规则应用 → 组合前提 → 结论

规则头及全部前提同时成立。只允许有限正向地面规则，空体为事实。

```text
R45 snap rule claim ⇔ ruleHead(snap,rule,claim) and not ex(atom,premise(snap,rule,atom) and not proved(snap,atom))
```

[证明 R45_correct 和 R45_reads](../lean/TriAI/E2ED.lean) · [推导与依据](../lean/README.md#rel45)

依赖表　[asOf](schema.md#asOf)、[enabledIn](schema.md#enabledIn)、[envelope](schema.md#envelope)、[premise](schema.md#premise)、[ruleHead](schema.md#ruleHead)、[scopeOf](schema.md#scopeOf)、[statement](schema.md#statement)

<a id="R46"></a>

## R46　断言 → 当前证据状态

正向取 1、反向取 2，两位分离，0 为空缺，3 为冲突。这里只统计直接证据。

```text
R46 snap claim state ⇔ ((state==0 or state==2) and not supports(snap,claim,1) or (state==1 or state==3) and supports(snap,claim,1)) and ((state==0 or state==1) and not supports(snap,claim,0) or (state==2 or state==3) and supports(snap,claim,0))
```

[证明 R46_correct 和 R46_reads](../lean/TriAI/E2ED.lean) · [推导与依据](../lean/README.md#rel46)

依赖表　[asOf](schema.md#asOf)、[enabledIn](schema.md#enabledIn)、[envelope](schema.md#envelope)、[scopeOf](schema.md#scopeOf)、[statement](schema.md#statement)

<a id="R47"></a>

## R47　结论 → 可复核解释

判断有无可复核的正向推导，并可用 Horn.explain 输出检查通过的规则轨迹。未承诺最短解释。

```text
R47 snap claim ⇔ certificate(snap,claim)
```

[证明 R47_correct 和 R47_reads](../lean/TriAI/E2ED.lean) · [推导与依据](../lean/README.md#rel47)

依赖表　[asOf](schema.md#asOf)、[enabledIn](schema.md#enabledIn)、[envelope](schema.md#envelope)、[premise](schema.md#premise)、[ruleHead](schema.md#ruleHead)、[scopeOf](schema.md#scopeOf)、[statement](schema.md#statement)

<a id="R48"></a>

## R48　变更集 → 比较 → 两份清单

用指定基线和目标清单解析比较对，合并时不猜测父版本。

```text
R48 change old new ⇔ ex(x,y,baseline(change,old) and proposed(change,new) and manifestAt(old,x) and manifestAt(new,y))
```

[证明 R48_correct 和 R48_reads](../lean/TriAI/E2ED.lean) · [推导与依据](../lean/README.md#rel48)

依赖表　[baseline](schema.md#baseline)、[manifestAt](schema.md#manifestAt)、[proposed](schema.md#proposed)

<a id="R49"></a>

## R49　人工裁定 → 确认或否决 → 延续关系

人工映射按版本对、记录及证据方向筛选。

```text
R49 change leftId rightId sign ⇔ ex(old,new,ev,valid,known,R48(change,old,new) and asOf(new,valid,known) and visibleAt(ev,valid,known) and judgement(ev,old,leftId,new,rightId,sign))
```

[证明 R49_correct 和 R49_reads](../lean/TriAI/E2ED.lean) · [推导与依据](../lean/README.md#rel49)

依赖表　[asOf](schema.md#asOf)、[baseline](schema.md#baseline)、[envelope](schema.md#envelope)、[judgement](schema.md#judgement)、[manifestAt](schema.md#manifestAt)、[proposed](schema.md#proposed)

<a id="R50"></a>

## R50　旧声明 → 可能延续为 → 新声明

整数加权的三项相等特征，仅作候选。确认演化身份仍需裁定。

```text
R50 change leftId rightId ⇔ ex(old,new,k,w1,w2,w3,threshold,a,b,c,R48(change,old,new) and declKind(old,leftId,k) and declKind(new,rightId,k) and weights(change,w1,w2,w3,threshold) and partValue(leftId,rightId,0,a) and partValue(leftId,rightId,1,b) and partValue(leftId,rightId,2,c) and threshold<=w1*a+w2*b+w3*c)
```

[证明 R50_correct 和 R50_reads](../lean/TriAI/E2EE.lean) · [推导与依据](../lean/README.md#rel50)

依赖表　[baseline](schema.md#baseline)、[declKind](schema.md#declKind)、[feature](schema.md#feature)、[manifestAt](schema.md#manifestAt)、[proposed](schema.md#proposed)、[weights](schema.md#weights)

<a id="R51"></a>

## R51　变更集 → 新增、撤回或改变 → 断言

按稳定断言键比较撤回、新增与证据极性改变，不把删除直接解释为反驳。

```text
R51 change claim kind ⇔ ex(old,new,R48(change,old,new) and ((kind==0 and R43(old,claim) and not R43(new,claim)) or (kind==1 and R43(new,claim) and not R43(old,claim)) or (kind==2 and R43(old,claim) and R43(new,claim) and ex(a,b,R46(old,claim,a) and R46(new,claim,b) and not a==b))))
```

[证明 R51_correct 和 R51_reads](../lean/TriAI/E2EE.lean) · [推导与依据](../lean/README.md#rel51)

依赖表　[asOf](schema.md#asOf)、[baseline](schema.md#baseline)、[enabledIn](schema.md#enabledIn)、[envelope](schema.md#envelope)、[manifestAt](schema.md#manifestAt)、[proposed](schema.md#proposed)、[scopeOf](schema.md#scopeOf)、[statement](schema.md#statement)

<a id="R52"></a>

## R52　变化 → 触发复核 → 查询和关系

读取点或订阅范围遇到变化时复核。新增实体也要匹配空范围，范围覆盖性需由接入方保证。

```text
R52 change query ⇔ ex(key,R44(query,key) and (diffKey(change,key) or ex(mode,R51(change,key,mode)) or ex(fresh,rangeKey(key,fresh) and diffKey(change,fresh))))
```

[证明 R52_correct 和 R52_reads](../lean/TriAI/E2EE.lean) · [推导与依据](../lean/README.md#rel52)

依赖表　[asOf](schema.md#asOf)、[attributeAt](schema.md#attributeAt)、[baseline](schema.md#baseline)、[enabledIn](schema.md#enabledIn)、[envelope](schema.md#envelope)、[manifestAt](schema.md#manifestAt)、[probe](schema.md#probe)、[proposed](schema.md#proposed)、[queryStep](schema.md#queryStep)、[rangeKey](schema.md#rangeKey)、[scopeOf](schema.md#scopeOf)、[statement](schema.md#statement)

<a id="R53"></a>

## R53　变化 → 影响 → 具体使用方

从确定调用点与确定迁移目标计算绑定损失。遇到拆分时以使用点裁定选择目标，冲突时禁止确认损失。

```text
R53 change oldUse ⇔ ex(old,new,decl,newUse,mapped,R48(change,old,new) and R11(old,decl,oldUse) and R49(change,oldUse,newUse,1) and chooseMove(change,decl,oldUse,mapped) and completeScope(new,newUse) and not R11(new,mapped,newUse) and not ex(other,R49(change,oldUse,other,1) and not other==newUse) and not R49(change,oldUse,newUse,0))
```

[证明 R53_correct 和 R53_reads](../lean/TriAI/E2EE.lean) · [推导与依据](../lean/README.md#rel53)

依赖表　[asOf](schema.md#asOf)、[baseline](schema.md#baseline)、[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[callArity](schema.md#callArity)、[completeScope](schema.md#completeScope)、[envelope](schema.md#envelope)、[expects](schema.md#expects)、[exported](schema.md#exported)、[fileIn](schema.md#fileIn)、[formalArity](schema.md#formalArity)、[judgement](schema.md#judgement)、[lexical](schema.md#lexical)、[manifestAt](schema.md#manifestAt)、[memberOf](schema.md#memberOf)、[migrationAdvice](schema.md#migrationAdvice)、[optionAt](schema.md#optionAt)、[parameterType](schema.md#parameterType)、[proposed](schema.md#proposed)、[rangeAt](schema.md#rangeAt)、[requiresFlag](schema.md#requiresFlag)、[scopeFile](schema.md#scopeFile)、[scopeLink](schema.md#scopeLink)、[spelling](schema.md#spelling)、[targetUnit](schema.md#targetUnit)、[validTarget](schema.md#validTarget)

<a id="R54"></a>

## R54　快照对 → 差异解释

差异解释的证据分量，返回发生增删或适用条件翻转的来源，不声称唯一因果。

```text
R54 change claim ev ⇔ ex(old,new,mode,sign,R48(change,old,new) and R51(change,claim,mode) and ((R42(old,ev,claim,sign) and not R42(new,ev,claim,sign)) or (R42(new,ev,claim,sign) and not R42(old,ev,claim,sign)) or ex(ctx,scopeOf(ev,ctx) and (R42(old,ev,claim,sign) or R42(new,ev,claim,sign)) and ((enabledIn(old,ctx) and not enabledIn(new,ctx)) or (enabledIn(new,ctx) and not enabledIn(old,ctx))))))
```

[证明 R54_correct 和 R54_reads](../lean/TriAI/E2EE.lean) · [推导与依据](../lean/README.md#rel54)

依赖表　[asOf](schema.md#asOf)、[baseline](schema.md#baseline)、[enabledIn](schema.md#enabledIn)、[envelope](schema.md#envelope)、[manifestAt](schema.md#manifestAt)、[proposed](schema.md#proposed)、[scopeOf](schema.md#scopeOf)、[statement](schema.md#statement)

<a id="R55"></a>

## R55　文档版本 → 适用 → 代码快照

文档适用、已排除、未知分别编码为 1、0、2。没有证据不视为排除。

```text
R55 doc snap state ⇔ (state==1 and docYes(doc,snap)) or (state==0 and completeRanges(doc) and ex(v,releaseNo(snap,v)) and not docYes(doc,snap)) or (state==2 and not docYes(doc,snap) and not (completeRanges(doc) and ex(v,releaseNo(snap,v))))
```

[证明 R55_correct 和 R55_reads](../lean/TriAI/E2EF.lean) · [推导与依据](../lean/README.md#rel55)

依赖表　[completeRanges](schema.md#completeRanges)、[docRange](schema.md#docRange)、[releaseNo](schema.md#releaseNo)

<a id="R56"></a>

## R56　片段 → 引用或提及 → 声明与其他文档

文档版本适用时，解析代码名或唯一章节锚点。

```text
R56 snap frag target ⇔ ex(doc,ref,rangeAtDoc(frag,doc) and R55(doc,snap,1) and textRef(frag,ref) and (R10(snap,ref,target) or ex(anchor,linkToken(ref,anchor) and sectionAnchor(doc,anchor,target) and not ex(other,sectionAnchor(doc,anchor,other) and not other==target))))
```

[证明 R56_correct 和 R56_reads](../lean/TriAI/E2EF.lean) · [推导与依据](../lean/README.md#rel56)

依赖表　[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[callArity](schema.md#callArity)、[completeRanges](schema.md#completeRanges)、[completeScope](schema.md#completeScope)、[docRange](schema.md#docRange)、[expects](schema.md#expects)、[exported](schema.md#exported)、[fileIn](schema.md#fileIn)、[formalArity](schema.md#formalArity)、[lexical](schema.md#lexical)、[linkToken](schema.md#linkToken)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[parameterType](schema.md#parameterType)、[rangeAt](schema.md#rangeAt)、[rangeAtDoc](schema.md#rangeAtDoc)、[releaseNo](schema.md#releaseNo)、[requiresFlag](schema.md#requiresFlag)、[scopeFile](schema.md#scopeFile)、[scopeLink](schema.md#scopeLink)、[sectionAnchor](schema.md#sectionAnchor)、[spelling](schema.md#spelling)、[targetUnit](schema.md#targetUnit)、[textRef](schema.md#textRef)、[validTarget](schema.md#validTarget)

<a id="R57"></a>

## R57　示例 → 展示用法 → 调用点与值流

以示例上下文中登记的嵌入片段为范围，求可能使用的目标。示例文件须作为独立虚拟输入。

```text
R57 snap frag impl ⇔ ex(site,doc,rangeAtDoc(frag,doc) and R55(doc,snap,1) and exampleSite(frag,site) and R18(snap,site,impl))
```

[证明 R57_correct 和 R57_reads](../lean/TriAI/E2EF.lean) · [推导与依据](../lean/README.md#rel57)

依赖表　[baseClause](schema.md#baseClause)、[bodyScope](schema.md#bodyScope)、[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[callArity](schema.md#callArity)、[calleeName](schema.md#calleeName)、[completeRanges](schema.md#completeRanges)、[completeScope](schema.md#completeScope)、[concrete](schema.md#concrete)、[docRange](schema.md#docRange)、[enclosing](schema.md#enclosing)、[exampleSite](schema.md#exampleSite)、[expects](schema.md#expects)、[exported](schema.md#exported)、[fileIn](schema.md#fileIn)、[formalArity](schema.md#formalArity)、[headToken](schema.md#headToken)、[lexical](schema.md#lexical)、[literalType](schema.md#literalType)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[parameterType](schema.md#parameterType)、[rangeAt](schema.md#rangeAt)、[rangeAtDoc](schema.md#rangeAtDoc)、[receiverAt](schema.md#receiverAt)、[releaseNo](schema.md#releaseNo)、[renderedType](schema.md#renderedType)、[requiresFlag](schema.md#requiresFlag)、[sameType](schema.md#sameType)、[scopeFile](schema.md#scopeFile)、[scopeLink](schema.md#scopeLink)、[sealedType](schema.md#sealedType)、[slotKey](schema.md#slotKey)、[spelling](schema.md#spelling)、[staticMethod](schema.md#staticMethod)、[syntaxChild](schema.md#syntaxChild)、[targetUnit](schema.md#targetUnit)、[tokenRole](schema.md#tokenRole)、[typeArgs](schema.md#typeArgs)、[typeDecl](schema.md#typeDecl)、[typeVariable](schema.md#typeVariable)、[validTarget](schema.md#validTarget)

<a id="R58"></a>

## R58　领域概念 → 对应 → 代码或协议实体

只返回有效且未遭明确反对的概念映射。相似度不构成证明。

```text
R58 snap concept obj ⇔ ex(ev,valid,known,asOf(snap,valid,known) and visibleAt(ev,valid,known) and mappingRecord(ev,concept,obj,1) and not ex(denial,visibleAt(denial,valid,known) and mappingRecord(denial,concept,obj,0)))
```

[证明 R58_correct 和 R58_reads](../lean/TriAI/E2EF.lean) · [推导与依据](../lean/README.md#rel58)

依赖表　[asOf](schema.md#asOf)、[envelope](schema.md#envelope)、[mappingRecord](schema.md#mappingRecord)

<a id="R59"></a>

## R59　行为主张 → 对照 → 运行证据

对齐构建与观测对象，匹配原子效应主张。一次见证不证明全称性质。

```text
R59 snap claim eventId ⇔ R43(snap,claim) and ex(obj,effect,inst,build,R34(eventId,0,inst) and instanceBuild(inst,build) and snapshotBuild(snap,build) and expectsEffect(claim,obj,effect) and R40(eventId,obj,effect))
```

[证明 R59_correct 和 R59_reads](../lean/TriAI/E2EF.lean) · [推导与依据](../lean/README.md#rel59)

依赖表　[asOf](schema.md#asOf)、[enabledIn](schema.md#enabledIn)、[envelope](schema.md#envelope)、[eventRow](schema.md#eventRow)、[expectsEffect](schema.md#expectsEffect)、[instanceBuild](schema.md#instanceBuild)、[observation](schema.md#observation)、[parentInput](schema.md#parentInput)、[scopeOf](schema.md#scopeOf)、[snapshotBuild](schema.md#snapshotBuild)、[statement](schema.md#statement)

<a id="R60"></a>

## R60　片段 → 规定或约束 → 接口与需求

连接适用文档、原文范围、规范性和条款主体。

```text
R60 snap frag obj clause ⇔ ex(doc,role,rangeAtDoc(frag,doc) and R55(doc,snap,1) and clauseSpan(clause,frag) and normative(clause) and R37(clause,obj,role))
```

[证明 R60_correct 和 R60_reads](../lean/TriAI/E2EF.lean) · [推导与依据](../lean/README.md#rel60)

依赖表　[clauseSpan](schema.md#clauseSpan)、[completeRanges](schema.md#completeRanges)、[contractRow](schema.md#contractRow)、[docRange](schema.md#docRange)、[normative](schema.md#normative)、[rangeAtDoc](schema.md#rangeAtDoc)、[releaseNo](schema.md#releaseNo)、[subjectOf](schema.md#subjectOf)

<a id="R61"></a>

## R61　片段 → 分类并表达 → 概念、主张与决策

仅投影本次发布清单中的提议。保留未否决的分类，不把它当成已采信的依据。

```text
R61 snap frag label claim ⇔ ex(task,item,doc,rangeAtDoc(frag,doc) and R55(doc,snap,1) and taskInput(task,frag) and candidateItem(task,item,claim) and published(snap,item) and tagAt(item,label) and category(snap,label) and not rejected(snap,item))
```

[证明 R61_correct 和 R61_reads](../lean/TriAI/E2EF.lean) · [推导与依据](../lean/README.md#rel61)

依赖表　[candidateItem](schema.md#candidateItem)、[category](schema.md#category)、[completeRanges](schema.md#completeRanges)、[docRange](schema.md#docRange)、[published](schema.md#published)、[rangeAtDoc](schema.md#rangeAtDoc)、[rejected](schema.md#rejected)、[releaseNo](schema.md#releaseNo)、[tagAt](schema.md#tagAt)、[taskInput](schema.md#taskInput)

<a id="R62"></a>

## R62　理由 → 解释 → 决策 → 作用于 → 实体

只有可定位到同一版本与方案且无反对证据的明确理由可进入答案。单靠模型推断无法满足。

```text
R62 snap obj decision choice reason frag ⇔ ex(ev,R80(snap,obj,decision,choice,reason,frag,ev))
```

[证明 R62_correct 和 R62_reads](../lean/TriAI/E2EF.lean) · [推导与依据](../lean/README.md#rel62)

依赖表　[adopted](schema.md#adopted)、[asOf](schema.md#asOf)、[completeRanges](schema.md#completeRanges)、[decisionObject](schema.md#decisionObject)、[directQuote](schema.md#directQuote)、[docRange](schema.md#docRange)、[enabledIn](schema.md#enabledIn)、[envelope](schema.md#envelope)、[quotedAt](schema.md#quotedAt)、[rangeAtDoc](schema.md#rangeAtDoc)、[reasonStatement](schema.md#reasonStatement)、[releaseNo](schema.md#releaseNo)、[scopeOf](schema.md#scopeOf)、[statement](schema.md#statement)

<a id="R63"></a>

## R63　新规范或决策 → 取代 → 旧版本

检查明确替代记录及新规范适用域。较新时间本身不产生替代关系。

```text
R63 snap newer older ⇔ ex(ev,valid,known,asOf(snap,valid,known) and visibleAt(ev,valid,known) and replacement(ev,newer,older) and R55(newer,snap,1) and not newer==older)
```

[证明 R63_correct 和 R63_reads](../lean/TriAI/E2EF.lean) · [推导与依据](../lean/README.md#rel63)

依赖表　[asOf](schema.md#asOf)、[completeRanges](schema.md#completeRanges)、[docRange](schema.md#docRange)、[envelope](schema.md#envelope)、[releaseNo](schema.md#releaseNo)、[replacement](schema.md#replacement)

<a id="R64"></a>

## R64　代码或文档差异 → 复核 → 关联主张

对比两侧的文档主张，检查读取、范围、片段与证据变化。所有审阅对象需登记跟踪查询。

```text
R64 change frag claim ⇔ ex(old,new,query,label,R48(change,old,new) and (R61(old,frag,label,claim) or R61(new,frag,label,claim)) and tracks(query,frag) and (R52(change,query) or diffKey(change,frag) or ex(kind,R51(change,claim,kind))))
```

[证明 R64_correct 和 R64_reads](../lean/TriAI/E2EF.lean) · [推导与依据](../lean/README.md#rel64)

依赖表　[asOf](schema.md#asOf)、[attributeAt](schema.md#attributeAt)、[baseline](schema.md#baseline)、[candidateItem](schema.md#candidateItem)、[category](schema.md#category)、[completeRanges](schema.md#completeRanges)、[docRange](schema.md#docRange)、[enabledIn](schema.md#enabledIn)、[envelope](schema.md#envelope)、[manifestAt](schema.md#manifestAt)、[probe](schema.md#probe)、[proposed](schema.md#proposed)、[published](schema.md#published)、[queryStep](schema.md#queryStep)、[rangeAtDoc](schema.md#rangeAtDoc)、[rangeKey](schema.md#rangeKey)、[rejected](schema.md#rejected)、[releaseNo](schema.md#releaseNo)、[scopeOf](schema.md#scopeOf)、[statement](schema.md#statement)、[tagAt](schema.md#tagAt)、[taskInput](schema.md#taskInput)、[tracks](schema.md#tracks)

<a id="R65"></a>

## R65　未观测与可证未发生

缺失与否定。固定运行、范围和事件类别，命中为 1，完全覆盖且空为 0，漏采且空为 2。

```text
R65 snap runId scope key state ⇔ ex(inst,attempt,stage,eventId,coveredInstance(scope,inst) and eventRow(runId,eventId,attempt,inst,stage) and eventKey(eventId,key) and captured(snap,eventId) and state==1) or (not ex(inst,attempt,stage,eventId,coveredInstance(scope,inst) and eventRow(runId,eventId,attempt,inst,stage) and eventKey(eventId,key) and captured(snap,eventId)) and ((state==0 and fullCapture(snap,runId,scope,key)) or (state==2 and not fullCapture(snap,runId,scope,key))))
```

[证明 R65_correct 和 R65_reads](../lean/TriAI/E2EG.lean) · [推导与依据](../lean/README.md#rel65)

依赖表　[captured](schema.md#captured)、[coveredInstance](schema.md#coveredInstance)、[eventKey](schema.md#eventKey)、[eventRow](schema.md#eventRow)、[fullCapture](schema.md#fullCapture)

<a id="R66"></a>

## R66　联合父组完整性

多输入因果组。组非空、已封闭且每个父事件均有同运行关联，才把整组作为联合证据。

```text
R66 eventId group ⇔ ex(parent,role,parentInput(eventId,group,role,parent)) and closedGroup(eventId,group) and not ex(p,r,parentInput(eventId,group,r,p) and not R34(eventId,1,p))
```

[证明 R66_correct 和 R66_reads](../lean/TriAI/E2EG.lean) · [推导与依据](../lean/README.md#rel66)

依赖表　[closedGroup](schema.md#closedGroup)、[eventRow](schema.md#eventRow)、[parentInput](schema.md#parentInput)

<a id="R67"></a>

## R67　备选方案的反对依据

弃选理由。保留被反对的具体选项与依据，不从反对意见推出最终否决。

```text
R67 snap decision alternative reason ⇔ ex(ev,v,k,asOf(snap,v,k) and visibleAt(ev,v,k) and considered(decision,alternative) and arguesAgainst(ev,reason,decision,alternative) and R43(snap,decision))
```

[证明 R67_correct 和 R67_reads](../lean/TriAI/E2EG.lean) · [推导与依据](../lean/README.md#rel67)

依赖表　[arguesAgainst](schema.md#arguesAgainst)、[asOf](schema.md#asOf)、[considered](schema.md#considered)、[enabledIn](schema.md#enabledIn)、[envelope](schema.md#envelope)、[scopeOf](schema.md#scopeOf)、[statement](schema.md#statement)

<a id="R68"></a>

## R68　已否决的提议

当前清单有可回溯任务来源的明确否决项，包含直接拒绝与有记录的撤回。

```text
R68 snap item claim ⇔ ex(frag,task,candidateAt(snap,frag,claim,item) and taskInput(task,frag) and candidateItem(task,item,claim) and rejected(snap,item) and not published(snap,item))
```

[证明 R68_correct 和 R68_reads](../lean/TriAI/E2EG.lean) · [推导与依据](../lean/README.md#rel68)

依赖表　[candidateAt](schema.md#candidateAt)、[candidateItem](schema.md#candidateItem)、[published](schema.md#published)、[rejected](schema.md#rejected)、[taskInput](schema.md#taskInput)

<a id="R69"></a>

## R69　同一主张的候选全部排除

文档适用且同片段同主张的清单完整、非空，每个成员均有任务来源并已明确否决。

```text
R69 snap frag claim ⇔ ex(doc,rangeAtDoc(frag,doc) and R55(doc,snap,1)) and completeCandidates(snap,frag,claim) and ex(item,candidateAt(snap,frag,claim,item)) and not ex(item,candidateAt(snap,frag,claim,item) and not (ex(task,taskInput(task,frag) and candidateItem(task,item,claim)) and rejected(snap,item) and not published(snap,item)))
```

[证明 R69_correct 和 R69_reads](../lean/TriAI/E2EG.lean) · [推导与依据](../lean/README.md#rel69)

依赖表　[candidateAt](schema.md#candidateAt)、[candidateItem](schema.md#candidateItem)、[completeCandidates](schema.md#completeCandidates)、[completeRanges](schema.md#completeRanges)、[docRange](schema.md#docRange)、[published](schema.md#published)、[rangeAtDoc](schema.md#rangeAtDoc)、[rejected](schema.md#rejected)、[releaseNo](schema.md#releaseNo)、[taskInput](schema.md#taskInput)

<a id="R70"></a>

## R70　旧使用点消失

旧使用点已消失。只有出现映射完整时，才区分删除与新版本绑定失败。

```text
R70 change ref ⇔ ex(old,new,decl,R48(change,old,new) and R11(old,decl,ref) and occurrenceKey(old,ref) and completeOccurrenceMap(change) and not ex(nextRef,occurrenceKey(new,nextRef) and R49(change,ref,nextRef,1)))
```

[证明 R70_correct 和 R70_reads](../lean/TriAI/E2EG.lean) · [推导与依据](../lean/README.md#rel70)

依赖表　[asOf](schema.md#asOf)、[baseline](schema.md#baseline)、[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[callArity](schema.md#callArity)、[completeOccurrenceMap](schema.md#completeOccurrenceMap)、[completeScope](schema.md#completeScope)、[envelope](schema.md#envelope)、[expects](schema.md#expects)、[exported](schema.md#exported)、[fileIn](schema.md#fileIn)、[formalArity](schema.md#formalArity)、[judgement](schema.md#judgement)、[lexical](schema.md#lexical)、[manifestAt](schema.md#manifestAt)、[memberOf](schema.md#memberOf)、[occurrenceKey](schema.md#occurrenceKey)、[optionAt](schema.md#optionAt)、[parameterType](schema.md#parameterType)、[proposed](schema.md#proposed)、[rangeAt](schema.md#rangeAt)、[requiresFlag](schema.md#requiresFlag)、[scopeFile](schema.md#scopeFile)、[scopeLink](schema.md#scopeLink)、[spelling](schema.md#spelling)、[targetUnit](schema.md#targetUnit)、[validTarget](schema.md#validTarget)

<a id="R71"></a>

## R71　潜在破坏的调用者

契约潜在破坏。选出受不兼容接口影响的旧调用者，不声称存在实际故障。

```text
R71 change oldDecl newDecl use ⇔ ex(old,new,R48(change,old,new) and R49(change,oldDecl,newDecl,1) and R11(old,oldDecl,use) and completeDomain(oldDecl,newDecl) and not R41(oldDecl,newDecl))
```

[证明 R71_correct 和 R71_reads](../lean/TriAI/E2EG.lean) · [推导与依据](../lean/README.md#rel71)

依赖表　[asOf](schema.md#asOf)、[baseline](schema.md#baseline)、[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[callArity](schema.md#callArity)、[completeDomain](schema.md#completeDomain)、[completeScope](schema.md#completeScope)、[envelope](schema.md#envelope)、[expects](schema.md#expects)、[exported](schema.md#exported)、[fileIn](schema.md#fileIn)、[formalArity](schema.md#formalArity)、[judgement](schema.md#judgement)、[lexical](schema.md#lexical)、[manifestAt](schema.md#manifestAt)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[parameterType](schema.md#parameterType)、[postCase](schema.md#postCase)、[preCase](schema.md#preCase)、[proposed](schema.md#proposed)、[rangeAt](schema.md#rangeAt)、[requiresFlag](schema.md#requiresFlag)、[scopeFile](schema.md#scopeFile)、[scopeLink](schema.md#scopeLink)、[spelling](schema.md#spelling)、[targetUnit](schema.md#targetUnit)、[validTarget](schema.md#validTarget)

<a id="R72"></a>

## R72　返回契约反例输入

明确返回契约反例输入。区分输入域收紧和返回保证变弱。

```text
R72 old new x ⇔ preCase(old,x) and (not preCase(new,x) or ex(y,postCase(new,x,y) and not postCase(old,x,y)))
```

[证明 R72_correct 和 R72_reads](../lean/TriAI/E2EG.lean) · [推导与依据](../lean/README.md#rel72)

依赖表　[postCase](schema.md#postCase)、[preCase](schema.md#preCase)

<a id="R73"></a>

## R73　领域概念映射冲突

概念映射冲突，正反裁定同时可见。不能将矛盾简化为没有映射。

```text
R73 snap concept obj ⇔ ex(ev1,ev2,v,k,asOf(snap,v,k) and visibleAt(ev1,v,k) and visibleAt(ev2,v,k) and mappingRecord(ev1,concept,obj,1) and mappingRecord(ev2,concept,obj,0))
```

[证明 R73_correct 和 R73_reads](../lean/TriAI/E2EG.lean) · [推导与依据](../lean/README.md#rel73)

依赖表　[asOf](schema.md#asOf)、[envelope](schema.md#envelope)、[mappingRecord](schema.md#mappingRecord)

<a id="R74"></a>

## R74　假设失效与决策复议

当前假设已被反驳时复议历史决策。保留当时的理由。

```text
R74 snap frag decision obj ⇔ ex(reason,choice,R62(snap,obj,decision,choice,reason,frag) and ex(assumption,dependsOn(decision,assumption) and R46(snap,assumption,2)))
```

[证明 R74_correct 和 R74_reads](../lean/TriAI/E2EG.lean) · [推导与依据](../lean/README.md#rel74)

依赖表　[adopted](schema.md#adopted)、[asOf](schema.md#asOf)、[completeRanges](schema.md#completeRanges)、[decisionObject](schema.md#decisionObject)、[dependsOn](schema.md#dependsOn)、[directQuote](schema.md#directQuote)、[docRange](schema.md#docRange)、[enabledIn](schema.md#enabledIn)、[envelope](schema.md#envelope)、[quotedAt](schema.md#quotedAt)、[rangeAtDoc](schema.md#rangeAtDoc)、[reasonStatement](schema.md#reasonStatement)、[releaseNo](schema.md#releaseNo)、[scopeOf](schema.md#scopeOf)、[statement](schema.md#statement)

<a id="R75"></a>

## R75　迁移后失效的文档引用

在映射与解析完整的范围内寻找迁移后失去对应目标的文档引用。

```text
R75 change frag obj ⇔ ex(old,new,R48(change,old,new) and R56(old,frag,obj) and ex(f2,R49(change,frag,f2,1) and completeDocRefs(new,f2) and not ex(e2,R49(change,obj,e2,1) and R56(new,f2,e2))) and completeOccurrenceMap(change))
```

[证明 R75_correct 和 R75_reads](../lean/TriAI/E2EG.lean) · [推导与依据](../lean/README.md#rel75)

依赖表　[asOf](schema.md#asOf)、[baseline](schema.md#baseline)、[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[callArity](schema.md#callArity)、[completeDocRefs](schema.md#completeDocRefs)、[completeOccurrenceMap](schema.md#completeOccurrenceMap)、[completeRanges](schema.md#completeRanges)、[completeScope](schema.md#completeScope)、[docRange](schema.md#docRange)、[envelope](schema.md#envelope)、[expects](schema.md#expects)、[exported](schema.md#exported)、[fileIn](schema.md#fileIn)、[formalArity](schema.md#formalArity)、[judgement](schema.md#judgement)、[lexical](schema.md#lexical)、[linkToken](schema.md#linkToken)、[manifestAt](schema.md#manifestAt)、[memberOf](schema.md#memberOf)、[optionAt](schema.md#optionAt)、[parameterType](schema.md#parameterType)、[proposed](schema.md#proposed)、[rangeAt](schema.md#rangeAt)、[rangeAtDoc](schema.md#rangeAtDoc)、[releaseNo](schema.md#releaseNo)、[requiresFlag](schema.md#requiresFlag)、[scopeFile](schema.md#scopeFile)、[scopeLink](schema.md#scopeLink)、[sectionAnchor](schema.md#sectionAnchor)、[spelling](schema.md#spelling)、[targetUnit](schema.md#targetUnit)、[textRef](schema.md#textRef)、[validTarget](schema.md#validTarget)

<a id="R76"></a>

## R76　发布任务状态

任务状态区分待处理、完成为空、失败、完成有结果。上游互斥性需按清单检查。

```text
R76 snap task state ⇔ (state==0 and pending(snap,task)) or (state==1 and finished(snap,task) and not ex(item,claim,candidateItem(task,item,claim) and published(snap,item))) or (state==2 and failedTask(snap,task)) or (state==3 and finished(snap,task) and ex(item,claim,candidateItem(task,item,claim) and published(snap,item)))
```

[证明 R76_correct 和 R76_reads](../lean/TriAI/E2EG.lean) · [推导与依据](../lean/README.md#rel76)

依赖表　[candidateItem](schema.md#candidateItem)、[failedTask](schema.md#failedTask)、[finished](schema.md#finished)、[pending](schema.md#pending)、[published](schema.md#published)

<a id="R77"></a>

## R77　清单状态矛盾

直接检查同一清单是否为同一任务发布了冲突状态。

```text
R77 snap task ⇔ ex(x,y,R76(snap,task,x) and R76(snap,task,y) and not x==y)
```

[证明 R77_correct 和 R77_reads](../lean/TriAI/E2EG.lean) · [推导与依据](../lean/README.md#rel77)

依赖表　[candidateItem](schema.md#candidateItem)、[failedTask](schema.md#failedTask)、[finished](schema.md#finished)、[pending](schema.md#pending)、[published](schema.md#published)

<a id="R78"></a>

## R78　推导支持与反证并存

直接支持或可证明支持与明确反证并存，分别保留来源。

```text
R78 snap claim ⇔ R46(snap,claim,3) or (R46(snap,claim,2) and R47(snap,claim))
```

[证明 R78_correct 和 R78_reads](../lean/TriAI/E2EG.lean) · [推导与依据](../lean/README.md#rel78)

依赖表　[asOf](schema.md#asOf)、[enabledIn](schema.md#enabledIn)、[envelope](schema.md#envelope)、[premise](schema.md#premise)、[ruleHead](schema.md#ruleHead)、[scopeOf](schema.md#scopeOf)、[statement](schema.md#statement)

<a id="R79"></a>

## R79　版本化的理由证据

对指定决策选项给出当前版本的理由证据。0 未知、1 支持、2 否定、3 冲突。跨版本的反对记录不会污染本版本。

```text
R79 snap decision choice reason state ⇔ ((state==1 or state==3) and ex(ev,reasonAttestation(snap,decision,choice,reason,ev,1)) or (state==0 or state==2) and not ex(ev,reasonAttestation(snap,decision,choice,reason,ev,1))) and ((state==2 or state==3) and ex(ev,reasonAttestation(snap,decision,choice,reason,ev,0)) or (state==0 or state==1) and not ex(ev,reasonAttestation(snap,decision,choice,reason,ev,0)))
```

[证明 R79_correct 和 R79_reads](../lean/TriAI/E2EF.lean) · [推导与依据](../lean/README.md#rel79)

依赖表　[asOf](schema.md#asOf)、[enabledIn](schema.md#enabledIn)、[envelope](schema.md#envelope)、[reasonStatement](schema.md#reasonStatement)、[scopeOf](schema.md#scopeOf)

<a id="R80"></a>

## R80　为什么当前版本采用这个方案

直接核查证据标识、原句、方案、决定及适用版本，作者陈述可以独立于 Agent 出现。

```text
R80 snap obj decision choice reason frag ev ⇔ ex(doc,rangeAtDoc(frag,doc) and R55(doc,snap,1)) and decisionObject(decision,obj) and adopted(decision,choice) and R46(snap,decision,1) and directQuote(frag,reason) and R79(snap,decision,choice,reason,1) and reasonAttestation(snap,decision,choice,reason,ev,1) and quotedAt(ev,frag)
```

[证明 R80_correct 和 R80_reads](../lean/TriAI/E2EF.lean) · [推导与依据](../lean/README.md#rel80)

依赖表　[adopted](schema.md#adopted)、[asOf](schema.md#asOf)、[completeRanges](schema.md#completeRanges)、[decisionObject](schema.md#decisionObject)、[directQuote](schema.md#directQuote)、[docRange](schema.md#docRange)、[enabledIn](schema.md#enabledIn)、[envelope](schema.md#envelope)、[quotedAt](schema.md#quotedAt)、[rangeAtDoc](schema.md#rangeAtDoc)、[reasonStatement](schema.md#reasonStatement)、[releaseNo](schema.md#releaseNo)、[scopeOf](schema.md#scopeOf)、[statement](schema.md#statement)

<a id="R81"></a>

## R81　发送到写入的观测链

观测到的发送、消费、写入证据链。每跳可复核，不声称反事实因果或唯一来源。

```text
R81 runId send writeId obj ⇔ causalPath(runId,send,writeId) and ex(i,j,a,b,eventRow(runId,send,a,i,0) and eventRow(runId,writeId,b,j,2) and R40(writeId,obj,1))
```

[证明 R81_correct 和 R81_reads](../lean/TriAI/E2EH.lean) · [推导与依据](../lean/README.md#rel81)

依赖表　[closedGroup](schema.md#closedGroup)、[correlation](schema.md#correlation)、[eventRow](schema.md#eventRow)、[observation](schema.md#observation)、[parentInput](schema.md#parentInput)

<a id="R82"></a>

## R82　观察到端点但证据链缺失

发送与写入都存在但链条尚未证实。与 R81 互斥。

```text
R82 runId send writeId obj ⇔ ex(a,b,i,j,eventRow(runId,send,a,i,0) and eventRow(runId,writeId,b,j,2) and R40(writeId,obj,1) and not R81(runId,send,writeId,obj))
```

[证明 R82_correct 和 R82_reads](../lean/TriAI/E2EH.lean) · [推导与依据](../lean/README.md#rel82)

依赖表　[closedGroup](schema.md#closedGroup)、[correlation](schema.md#correlation)、[eventRow](schema.md#eventRow)、[observation](schema.md#observation)、[parentInput](schema.md#parentInput)

<a id="R83"></a>

## R83　逐使用点迁移建议

旧调用点有唯一被支持且未遭否定的目标，并排除声明级冲突。给出建议，不承诺自动修改后行为等价。

```text
R83 change use dest ⇔ moveVote(change,use,dest,1) and not moveVote(change,use,dest,0) and not ex(other,moveVote(change,use,other,1) and not other==dest) and not ex(decl,old,new,R48(change,old,new) and R11(old,decl,use) and R49(change,decl,dest,0))
```

[证明 R83_correct 和 R83_reads](../lean/TriAI/E2EE.lean) · [推导与依据](../lean/README.md#rel83)

依赖表　[asOf](schema.md#asOf)、[baseline](schema.md#baseline)、[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[callArity](schema.md#callArity)、[completeScope](schema.md#completeScope)、[envelope](schema.md#envelope)、[expects](schema.md#expects)、[exported](schema.md#exported)、[fileIn](schema.md#fileIn)、[formalArity](schema.md#formalArity)、[judgement](schema.md#judgement)、[lexical](schema.md#lexical)、[manifestAt](schema.md#manifestAt)、[memberOf](schema.md#memberOf)、[migrationAdvice](schema.md#migrationAdvice)、[optionAt](schema.md#optionAt)、[parameterType](schema.md#parameterType)、[proposed](schema.md#proposed)、[rangeAt](schema.md#rangeAt)、[requiresFlag](schema.md#requiresFlag)、[scopeFile](schema.md#scopeFile)、[scopeLink](schema.md#scopeLink)、[spelling](schema.md#spelling)、[targetUnit](schema.md#targetUnit)、[validTarget](schema.md#validTarget)

<a id="R84"></a>

## R84　迁移意见冲突

提取逐使用点的正反冲突或多个迁移目标。需要裁定时保留所有选项。

```text
R84 change use ⇔ ex(dest,moveVote(change,use,dest,1) and (moveVote(change,use,dest,0) or ex(other,moveVote(change,use,other,1) and not other==dest)))
```

[证明 R84_correct 和 R84_reads](../lean/TriAI/E2EE.lean) · [推导与依据](../lean/README.md#rel84)

依赖表　[asOf](schema.md#asOf)、[baseline](schema.md#baseline)、[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[callArity](schema.md#callArity)、[completeScope](schema.md#completeScope)、[envelope](schema.md#envelope)、[expects](schema.md#expects)、[exported](schema.md#exported)、[fileIn](schema.md#fileIn)、[formalArity](schema.md#formalArity)、[judgement](schema.md#judgement)、[lexical](schema.md#lexical)、[manifestAt](schema.md#manifestAt)、[memberOf](schema.md#memberOf)、[migrationAdvice](schema.md#migrationAdvice)、[optionAt](schema.md#optionAt)、[parameterType](schema.md#parameterType)、[proposed](schema.md#proposed)、[rangeAt](schema.md#rangeAt)、[requiresFlag](schema.md#requiresFlag)、[scopeFile](schema.md#scopeFile)、[scopeLink](schema.md#scopeLink)、[spelling](schema.md#spelling)、[targetUnit](schema.md#targetUnit)、[validTarget](schema.md#validTarget)

<a id="R85"></a>

## R85　拆分后缺少迁移意见

已知接口拆分但没有该使用点的正向迁移意见。不能从同名或相似度猜出该选哪一个。

```text
R85 change use ⇔ ex(old,new,decl,d1,d2,R48(change,old,new) and R11(old,decl,use) and R49(change,decl,d1,1) and R49(change,decl,d2,1) and not d1==d2 and not ex(dest,moveVote(change,use,dest,1)))
```

[证明 R85_correct 和 R85_reads](../lean/TriAI/E2EH.lean) · [推导与依据](../lean/README.md#rel85)

依赖表　[asOf](schema.md#asOf)、[baseline](schema.md#baseline)、[buildPath](schema.md#buildPath)、[byteSize](schema.md#byteSize)、[callArity](schema.md#callArity)、[completeScope](schema.md#completeScope)、[envelope](schema.md#envelope)、[expects](schema.md#expects)、[exported](schema.md#exported)、[fileIn](schema.md#fileIn)、[formalArity](schema.md#formalArity)、[judgement](schema.md#judgement)、[lexical](schema.md#lexical)、[manifestAt](schema.md#manifestAt)、[memberOf](schema.md#memberOf)、[migrationAdvice](schema.md#migrationAdvice)、[optionAt](schema.md#optionAt)、[parameterType](schema.md#parameterType)、[proposed](schema.md#proposed)、[rangeAt](schema.md#rangeAt)、[requiresFlag](schema.md#requiresFlag)、[scopeFile](schema.md#scopeFile)、[scopeLink](schema.md#scopeLink)、[spelling](schema.md#spelling)、[targetUnit](schema.md#targetUnit)、[validTarget](schema.md#validTarget)
