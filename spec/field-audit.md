# 162 个输入关系的字段审计

[系统规范](README.md) · [存储设计](storage.md) · [反向依赖](schema.md) · [三个局部化简的 Lean 证明](../lean/Projection.lean)

**162 是当前规则的叶谓词数量。425 个列位中，18 个有具体的 Lean 删列反例，其余 407 个不能称为已经证明必需。** 这 18 个见证只在各自的 Base 模型中成立。它们没有证明两份输入同时满足完整的发布包约束，更没有排除从原文、字典或其他编码取得相同信息的可能性。

## 1　怎样判断一列是否必需

固定允许的历史集合 H、观察问题 Q、发布包中保留的所有其他信息和更新合同。令 P 为删除某个列位的投影。若存在两个合法历史 h、k，满足 P(h) = P(k)，但某个问题在相同合法更新序列后给出不同答案，则保留的信息不足。反之，若能从投影恢复所有观察答案及其后续变化，才可以全局消去该列。仅证明读过某张表，推不出必须永久保存这张表。

以 refAt 的修订列为例。两个工作区的其他输入相同，两份修订都有树，只改变选定修订。删除修订后两个输入不可区分，而 R01 对修订 0 的答案不同。[refRevision](../lean/TriAI/FieldWitness.lean) 给出了具体见证。如果同一选择还被完整写在发布清单中，删除物理副本时仍能查清单，该反例就不足以证明需要两份副本。

## 2　已经发现的可化简输入

| 输入 | 可以怎么改 | 仍须满足的业务要求 |
|---|---|---|
| byteSize(blob,size) | R04 可直接读取归档字节数。lengthView 从同一份字节构造视图并证明与直接读取等价 | 以字节计数，保留活动域。已有独立长度行先清除。发布时校验对象身份与长度，拒绝矛盾副本 |
| refAt 的 branch | branchProjection 证明 R01 只需按工作区、仓库、修订投影，且有树见证 | 分支追溯与后续按分支更新仍需原始引用选择 |
| manifestAt 的第二列 | manifestProjection 证明 R48 只需两侧清单存在 | 恢复、审计和版本定位仍需真实清单身份 |
| lexical、syntaxChild、enclosing | 有完整原文、语法版本和确定的适配器时，可生成语法视图 | 不能从不完整的 syntaxChild 子集臆造完整父链。位置、宏来源与生成输入必须可重放 |
| callArity、formalArity | 有完整、有序且无空洞的槽位清单时可计数 | 默认参数、可变参数和隐式接收者需要适配器规定的口径。没有完备保证时不能把空列表当零参数 |
| singletonObject、sameType、gateValue | 对象唯一性、类型约束、门控求值均可能来自上游分析 | 必须有可验证的分析依据或冻结的外部报告。当前规则只消费这些输入，未证明上游分析正确 |
| completeScope、fullCapture | 必须由覆盖报告给出，不能由当前候选集或事件集自行产生 | 没找到声明或事件不等于已查全范围 |

前三行对应独立的 Lean 检查。其余是确定重放时的设计选择。v1 保留可独立查询的发布包，禁止以未验证的重建能力为由删除唯一副本。对于能从原文恢复的视图，保留物化结果只为加速，物化值与重算不一致时拒绝发布。

```sh
cd lean
lake build
lake env lean -DwarningAsError=true Projection.lean
```

## 3　列位清单

来源列给出该关系在 v1 的生产责任，不代表必要性证明。字节与语法视图由归档和版本化适配器提供。分析输出必须带生产者、输入和报告。维护轨迹记录实际读取，包括空探测。其余类别均按发布清单归档来源。完整性声明必须有独立覆盖证据。

列号从 0 开始。链接是具体删列反例。破折号表示未提供该列的专门证明，不能据此保留或删除。名称沿用生成器的局部参数，角色以关系签名及公式为准。

| 逻辑关系 | 来源 | 列位与现有证据 |
|---|---|---|
| [accepts](schema.md#accepts) | 运行与协议 | `0 receiver` — · `1 ctx` — |
| [adjacentStmt](schema.md#adjacentStmt) | 语法视图 | `0 x` — · `1 y` — |
| [adopted](schema.md#adopted) | 文档与裁定 | `0 decision` — · `1 choice` — |
| [allocation](schema.md#allocation) | 分析输出 | `0 origin` — · `1 obj` — |
| [annotates](schema.md#annotates) | 文档与裁定 | `0 frag` — · `1 decl` — · `2 kind` — |
| [annotation](schema.md#annotation) | 语法视图 | `0 endpoint` — · `1 attr` — |
| [arguesAgainst](schema.md#arguesAgainst) | 文档与裁定 | `0 ev` — · `1 reason` — · `2 decision` — · `3 alternative` — |
| [asOf](schema.md#asOf) | 发布与构建 | `0 snap` — · `1 valid` — · `2 known` — |
| [assignVar](schema.md#assignVar) | 语法视图 | `0 op` — · `1 x` — · `2 y` — |
| [attributeAt](schema.md#attributeAt) | 发布与构建 | `0 old` — · `1 key` — · `2 v` — |
| [baseClause](schema.md#baseClause) | 语法视图 | `0 owner` — · `1 expr` — |
| [baseline](schema.md#baseline) | 发布与构建 | `0 change` — · `1 old` — |
| [bodyScope](schema.md#bodyScope) | 语法视图 | `0 owner` — · `1 scope` — |
| [branchArm](schema.md#branchArm) | 语法视图 | `0 x` — · `1 y` — |
| [buildPath](schema.md#buildPath) | 发布与构建 | `0 unitId` — · `1 file` — · `2 path` — |
| [byteSize](schema.md#byteSize) | 字节视图 | `0 blob` — · `1 size` 字节长度视图 |
| [callArity](schema.md#callArity) | 语法视图 | `0 ref` — · `1 n` — |
| [calleeName](schema.md#calleeName) | 语法视图 | `0 site` — · `1 ref` — |
| [candidateAt](schema.md#candidateAt) | 任务归档 | `0 snap` — · `1 frag` — · `2 claim` — · `3 item` — |
| [candidateItem](schema.md#candidateItem) | 任务归档 | `0 task` — · `1 item` — · `2 clause` — |
| [captured](schema.md#captured) | 运行与协议 | `0 snap` — · `1 eventId` — |
| [category](schema.md#category) | 发布与构建 | `0 snap` — · `1 label` — |
| [childAt](schema.md#childAt) | 语法视图 | `0 site` — · `1 i` — · `2 arg` — |
| [clauseSpan](schema.md#clauseSpan) | 文档与裁定 | `0 clause` — · `1 frag` — |
| [closedGroup](schema.md#closedGroup) | 覆盖证书 | `0 eventId` — · `1 group` — |
| [completeCandidates](schema.md#completeCandidates) | 覆盖证书 | `0 snap` — · `1 frag` — · `2 claim` — |
| [completeDocRefs](schema.md#completeDocRefs) | 覆盖证书 | `0 new` — · `1 f2` — |
| [completeDomain](schema.md#completeDomain) | 覆盖证书 | `0 old` — · `1 new` — |
| [completeOccurrenceMap](schema.md#completeOccurrenceMap) | 覆盖证书 | `0 change` — |
| [completeRanges](schema.md#completeRanges) | 覆盖证书 | `0 doc` — |
| [completeScope](schema.md#completeScope) | 覆盖证书 | `0 t` — · `1 ref` — |
| [concrete](schema.md#concrete) | 分析输出 | `0 impl` — |
| [considered](schema.md#considered) | 文档与裁定 | `0 decision` — · `1 alternative` — |
| [contractRow](schema.md#contractRow) | 文档与裁定 | `0 doc` — · `1 clause` — · `2 role` — · `3 formula` — |
| [correlation](schema.md#correlation) | 运行与协议 | `0 runId` — · `1 parent` — · `2 child` — · `3 r` — |
| [coveredInstance](schema.md#coveredInstance) | 运行与协议 | `0 scope` — · `1 inst` — |
| [debugOrigin](schema.md#debugOrigin) | 运行与协议 | `0 lib` — · `1 symbol` — · `2 impl` — |
| [decisionObject](schema.md#decisionObject) | 文档与裁定 | `0 decision` — · `1 obj` — |
| [declKind](schema.md#declKind) | 语法视图 | `0 old` — · `1 leftId` — · `2 k` — |
| [dependsOn](schema.md#dependsOn) | 文档与裁定 | `0 decision` — · `1 assumption` — |
| [descriptor](schema.md#descriptor) | 运行与协议 | `0 op` — · `1 service` — · `2 verb` — · `3 path` — · `4 version` — |
| [directQuote](schema.md#directQuote) | 文档与裁定 | `0 frag` — · `1 reason` — |
| [docRange](schema.md#docRange) | 文档与裁定 | `0 doc` — · `1 lo` — · `2 hi` — |
| [emits](schema.md#emits) | 运行与协议 | `0 sender` — · `1 ctx` — |
| [enabledIn](schema.md#enabledIn) | 发布与构建 | `0 snap` — · `1 ctx` — |
| [enclosing](schema.md#enclosing) | 语法视图 | `0 site` — · `1 fn` — |
| [endpointSpec](schema.md#endpointSpec) | 运行与协议 | `0 endpoint` — · `1 service` — · `2 verb` — · `3 path` — · `4 version` [R32_versionWitness](../lean/TriAI/Interop.lean) |
| [envelope](schema.md#envelope) | 文档与裁定 | `0 ev` — · `1 lo` — · `2 hi` — · `3 arrived` — · `4 withdrawn` — |
| [eventKey](schema.md#eventKey) | 运行与协议 | `0 eventId` — · `1 key` — |
| [eventRow](schema.md#eventRow) | 运行与协议 | `0 runId` — · `1 eventId` — · `2 attempt` — · `3 inst` — · `4 stage` — |
| [exampleSite](schema.md#exampleSite) | 语法视图 | `0 frag` — · `1 site` — |
| [exitOf](schema.md#exitOf) | 分析输出 | `0 t` — · `1 exitId` — |
| [expects](schema.md#expects) | 分析输出 | `0 ref` — · `1 i` — · `2 typ` — |
| [expectsEffect](schema.md#expectsEffect) | 文档与裁定 | `0 claim` — · `1 obj` — · `2 effect` — |
| [exportSig](schema.md#exportSig) | 运行与协议 | `0 lib` — · `1 symbol` — · `2 abi` [R31_abiWitness](../lean/TriAI/Interop.lean) · `3 layout` — · `4 ret` — |
| [exported](schema.md#exported) | 分析输出 | `0 decl` — |
| [exposed](schema.md#exposed) | 分析输出 | `0 x` — · `1 y` — |
| [failedTask](schema.md#failedTask) | 任务归档 | `0 snap` — · `1 task` — |
| [fallsThrough](schema.md#fallsThrough) | 分析输出 | `0 kind` — |
| [feature](schema.md#feature) | 语法视图 | `0 leftId` — · `1 part` — · `2 content` — |
| [fieldMapping](schema.md#fieldMapping) | 运行与协议 | `0 sender` — · `1 receiver` — · `2 field` — · `3 target` [R35_mappingWitness](../lean/TriAI/Interop.lean) |
| [fieldSlot](schema.md#fieldSlot) | 运行与协议 | `0 group` — · `1 number` — · `2 field` — |
| [fileIn](schema.md#fileIn) | 发布与构建 | `0 tree` — · `1 file` — · `2 path` — · `3 obj` [fileBlob](../lean/TriAI/FieldWitness.lean) |
| [finished](schema.md#finished) | 任务归档 | `0 snap` — · `1 task` — |
| [foreignSig](schema.md#foreignSig) | 分析输出 | `0 decl` — · `1 symbol` — · `2 abi` — · `3 layout` — · `4 ret` — |
| [formalArity](schema.md#formalArity) | 语法视图 | `0 decl` — · `1 n` — |
| [formalAt](schema.md#formalAt) | 语法视图 | `0 method` — · `1 i` — · `2 param` — |
| [fullCapture](schema.md#fullCapture) | 覆盖证书 | `0 snap` — · `1 runId` — · `2 scope` — · `3 key` — |
| [gateValue](schema.md#gateValue) | 运行与协议 | `0 gate` — · `1 ctx` — · `2 value` — |
| [handler](schema.md#handler) | 语法视图 | `0 x` — · `1 err` — · `2 y` — |
| [headToken](schema.md#headToken) | 语法视图 | `0 expr` — · `1 ref` — |
| [inDeployment](schema.md#inDeployment) | 运行与协议 | `0 ctx` — · `1 deploy` [R33_deploymentWitness](../lean/TriAI/Interop.lean) |
| [inputOf](schema.md#inputOf) | 分析输出 | `0 fn` — · `1 x` — |
| [instanceArg](schema.md#instanceArg) | 分析输出 | `0 receiver` — · `1 i` — · `2 typ` — |
| [instanceBuild](schema.md#instanceBuild) | 运行与协议 | `0 inst` — · `1 build` — |
| [judgement](schema.md#judgement) | 文档与裁定 | `0 ev` — · `1 old` — · `2 leftId` — · `3 new` — · `4 rightId` — · `5 sign` — |
| [jumpTo](schema.md#jumpTo) | 语法视图 | `0 x` — · `1 label` — |
| [labelDef](schema.md#labelDef) | 语法视图 | `0 label` — · `1 y` — |
| [lexical](schema.md#lexical) | 语法视图 | `0 occ` — · `1 scope` — · `2 role` — |
| [linkToken](schema.md#linkToken) | 语法视图 | `0 ref` — · `1 anchor` — |
| [literalType](schema.md#literalType) | 分析输出 | `0 expr` — · `1 typ` — |
| [loaded](schema.md#loaded) | 运行与协议 | `0 instId` — · `1 decl` — · `2 lib` — |
| [manifestAt](schema.md#manifestAt) | 发布与构建 | `0 old` — · `1 x` 局部可投影 |
| [mappingRecord](schema.md#mappingRecord) | 文档与裁定 | `0 ev` — · `1 concept` — · `2 obj` — · `3 sign` — |
| [memberOf](schema.md#memberOf) | 发布与构建 | `0 unitId` — · `1 file` — |
| [memberUse](schema.md#memberUse) | 语法视图 | `0 access` — · `1 receiver` — · `2 ref` — |
| [migrationAdvice](schema.md#migrationAdvice) | 文档与裁定 | `0 ev` — · `1 change` — · `2 use` — · `3 dest` — · `4 sign` — |
| [normative](schema.md#normative) | 文档与裁定 | `0 clause` — |
| [observation](schema.md#observation) | 运行与协议 | `0 eventId` — · `1 inst` — · `2 obj` — · `3 effect` — · `4 value` — |
| [occurrenceKey](schema.md#occurrenceKey) | 分析输出 | `0 old` — · `1 ref` — |
| [operand](schema.md#operand) | 分析输出 | `0 op` — · `1 mode` — · `2 v` — · `3 field` — |
| [operandAt](schema.md#operandAt) | 语法视图 | `0 y` — · `1 x` — |
| [optionAt](schema.md#optionAt) | 发布与构建 | `0 t` — · `1 opt` — · `2 val` [suppliedFlagValue](../lean/TriAI/FieldWitness.lean) |
| [outputOf](schema.md#outputOf) | 分析输出 | `0 method` — · `1 x` — |
| [packageRepo](schema.md#packageRepo) | 发布与构建 | `0 dep` — · `1 repo` — |
| [parameterType](schema.md#parameterType) | 分析输出 | `0 decl` — · `1 i` — · `2 typ` — |
| [parentAt](schema.md#parentAt) | 发布与构建 | `0 rev` [parentChild](../lean/TriAI/FieldWitness.lean) · `1 pos` — · `2 obj` [parentRevision](../lean/TriAI/FieldWitness.lean) |
| [parentInput](schema.md#parentInput) | 运行与协议 | `0 eventId` — · `1 group` — · `2 role` — · `3 target` [R34_parentWitness](../lean/TriAI/Interop.lean) |
| [pending](schema.md#pending) | 任务归档 | `0 snap` — · `1 task` — |
| [picked](schema.md#picked) | 发布与构建 | `0 w` — · `1 req` [pickedRequest](../lean/TriAI/FieldWitness.lean) · `2 rev` — |
| [postCase](schema.md#postCase) | 文档与裁定 | `0 new` — · `1 x` — · `2 y` — |
| [preCase](schema.md#preCase) | 文档与裁定 | `0 old` — · `1 x` — |
| [premise](schema.md#premise) | 文档与裁定 | `0 snap` — · `1 rule` — · `2 atom` — |
| [probe](schema.md#probe) | 维护轨迹 | `0 step` — · `1 kind` — · `2 dep` — |
| [proposed](schema.md#proposed) | 发布与构建 | `0 change` — · `1 new` — |
| [protocolTag](schema.md#protocolTag) | 运行与协议 | `0 attr` — · `1 op` — · `2 role` — |
| [published](schema.md#published) | 任务归档 | `0 releaseId` — · `1 item` — |
| [pureRole](schema.md#pureRole) | 分析输出 | `0 role` — |
| [queryStep](schema.md#queryStep) | 维护轨迹 | `0 query` — · `1 step` — |
| [quotedAt](schema.md#quotedAt) | 文档与裁定 | `0 ev` — · `1 frag` — |
| [raises](schema.md#raises) | 分析输出 | `0 x` — · `1 err` — |
| [rangeAt](schema.md#rangeAt) | 语法视图 | `0 pos` [positionId](../lean/TriAI/FieldWitness.lean) · `1 file` [positionFile](../lean/TriAI/FieldWitness.lean) · `2 lo` — · `3 hi` — |
| [rangeAtDoc](schema.md#rangeAtDoc) | 语法视图 | `0 frag` — · `1 doc` — |
| [rangeKey](schema.md#rangeKey) | 维护轨迹 | `0 key` — · `1 fresh` — |
| [readRegion](schema.md#readRegion) | 运行与协议 | `0 receiver` — · `1 obj` — · `2 gen` [R33_generationWitness](../lean/TriAI/Interop.lean) · `3 p` — · `4 q` — · `5 ctx` — |
| [readsField](schema.md#readsField) | 分析输出 | `0 receiver` — · `1 target` — |
| [reasonStatement](schema.md#reasonStatement) | 文档与裁定 | `0 ev` — · `1 decision` — · `2 choice` — · `3 reason` — · `4 sign` — |
| [receiverAt](schema.md#receiverAt) | 语法视图 | `0 site` — · `1 receiver` — |
| [recordBody](schema.md#recordBody) | 运行与协议 | `0 proto` — · `1 group` — |
| [refAt](schema.md#refAt) | 发布与构建 | `0 w` [refWorkspace](../lean/TriAI/FieldWitness.lean) · `1 branch` 局部可投影 · `2 repo` [refRepo](../lean/TriAI/FieldWitness.lean) · `3 rev` [refRevision](../lean/TriAI/FieldWitness.lean) |
| [regionOwner](schema.md#regionOwner) | 运行与协议 | `0 ctx` — · `1 obj` — · `2 gen` — |
| [rejected](schema.md#rejected) | 任务归档 | `0 releaseId` — · `1 item` — |
| [releaseNo](schema.md#releaseNo) | 发布与构建 | `0 snap` — · `1 v` — |
| [renderedType](schema.md#renderedType) | 分析输出 | `0 raw` — · `1 n` — |
| [replacement](schema.md#replacement) | 文档与裁定 | `0 ev` — · `1 newer` — · `2 older` — |
| [requires](schema.md#requires) | 发布与构建 | `0 modId` [requestClient](../lean/TriAI/FieldWitness.lean) · `1 req` — · `2 dep` — |
| [requiresFlag](schema.md#requiresFlag) | 发布与构建 | `0 path` — · `1 opt` — · `2 val` [requiredFlagValue](../lean/TriAI/FieldWitness.lean) |
| [returnSlot](schema.md#returnSlot) | 语法视图 | `0 site` — · `1 y` — |
| [rootModule](schema.md#rootModule) | 发布与构建 | `0 w` — · `1 root` — |
| [route](schema.md#route) | 运行与协议 | `0 deploy` — · `1 op` — · `2 sender` — · `3 receiver` — · `4 gate` — |
| [ruleHead](schema.md#ruleHead) | 文档与裁定 | `0 snap` — · `1 rule` — · `2 claim` — |
| [sameType](schema.md#sameType) | 分析输出 | `0 expr` — · `1 other` — |
| [scopeFile](schema.md#scopeFile) | 语法视图 | `0 scope` — · `1 file` — |
| [scopeLink](schema.md#scopeLink) | 分析输出 | `0 scope` — · `1 kind` — · `2 outer` — |
| [scopeOf](schema.md#scopeOf) | 文档与裁定 | `0 ev` — · `1 ctx` — |
| [sealedType](schema.md#sealedType) | 分析输出 | `0 parent` — |
| [sectionAnchor](schema.md#sectionAnchor) | 语法视图 | `0 doc` — · `1 anchor` — · `2 target` — |
| [sendsField](schema.md#sendsField) | 分析输出 | `0 sender` — · `1 proto` — · `2 field` — |
| [singletonObject](schema.md#singletonObject) | 分析输出 | `0 obj` — |
| [slotKey](schema.md#slotKey) | 分析输出 | `0 impl` — · `1 key` — |
| [snapshotBuild](schema.md#snapshotBuild) | 发布与构建 | `0 snap` — · `1 build` — |
| [spelling](schema.md#spelling) | 语法视图 | `0 ref` — · `1 n` — · `2 ns` — |
| [statement](schema.md#statement) | 文档与裁定 | `0 ev` — · `1 claim` — · `2 sign` — |
| [staticMethod](schema.md#staticMethod) | 分析输出 | `0 slot` — |
| [subjectOf](schema.md#subjectOf) | 文档与裁定 | `0 clause` — · `1 obj` — |
| [syntaxChild](schema.md#syntaxChild) | 语法视图 | `0 decl` — · `1 role` — · `2 expr` — |
| [tagAt](schema.md#tagAt) | 任务归档 | `0 item` — · `1 label` — |
| [targetUnit](schema.md#targetUnit) | 发布与构建 | `0 t` — · `1 unitId` — |
| [taskInput](schema.md#taskInput) | 任务归档 | `0 task` — · `1 frag` — |
| [textRef](schema.md#textRef) | 语法视图 | `0 frag` — · `1 ref` — |
| [tokenRole](schema.md#tokenRole) | 语法视图 | `0 site` — · `1 role` — |
| [tracks](schema.md#tracks) | 维护轨迹 | `0 query` — · `1 frag` — |
| [treeOf](schema.md#treeOf) | 发布与构建 | `0 rev` — · `1 tree` — |
| [typeArgs](schema.md#typeArgs) | 语法视图 | `0 expr` — · `1 subst` — |
| [typeDecl](schema.md#typeDecl) | 分析输出 | `0 parent` — |
| [typeParameter](schema.md#typeParameter) | 语法视图 | `0 owner` — · `1 n` — · `2 i` — |
| [typeVariable](schema.md#typeVariable) | 分析输出 | `0 expr` — |
| [unconditional](schema.md#unconditional) | 分析输出 | `0 node` — |
| [validTarget](schema.md#validTarget) | 发布与构建 | `0 t` — |
| [verification](schema.md#verification) | 文档与裁定 | `0 report` — · `1 build` — · `2 clause` — · `3 method` — · `4 domain` — · `5 verdict` — |
| [weights](schema.md#weights) | 发布与构建 | `0 change` — · `1 w1` — · `2 w2` — · `3 w3` — · `4 threshold` — |
| [writeRegion](schema.md#writeRegion) | 运行与协议 | `0 sender` — · `1 obj` — · `2 gen` — · `3 l` — · `4 h` — · `5 ctx` — |
