# TriAI · Lean 形式化证明与知识库设计

[在线设计与证明进度](https://triai-code-knowledge-atlas.toasty-hippo-0960.chatgpt.site/#proofs) · [证明边界](#scopeLean) · [知识库正文](#map) · [Agent 与增量更新](#agent)

以 [v1 系统规范](../spec/README.md) 为实现入口。当前源码含 162 个基础签名、425 个参数位置与 487 条定理声明。其中 429 条涉及 85 项关系的求值和读取范围、组合查询、更新与离线回答，另有 30 条检验[行为组合与生成集](../spec/composition.md)，包括 Worker 监听器的两轮观测。14 条覆盖[版本直达、路径无关与离线重放](../spec/history.md)，含端点无法恢复演化的反证。另有 14 条检验[架构投影、配对、产物与增量边界](../spec/architecture.md)，见 [Architecture.lean](TriAI/Architecture.lean)。组合定理从给定单步语义开始，System.fromInput 从规范化事实开始。每项开头的 Lean 公式规定 v1 语义，后续文字提供设计背景。

## 如何复查

在仓库根目录执行以下命令。需要 Lean 4.19.0 与 Lake，无第三方包依赖。

```bash
cd lean
lake clean
python3 model/generate.py
bash check.sh
lake env lean --run Demo.lean
```

[TriAI.lean](TriAI.lean) 导入全部模块。[check.sh](check.sh) 逐文件将警告视为错误，并逐项执行 `#print axioms`。[audit.txt](audit.txt) 保留主分支的 485 条历史审计记录，其中 30 条涉及行为组合与生成集。本分支修改了 R68、R69 及读取范围，新增两条审核不变量，尚未重新审计。[Demo.lean](Demo.lean) 会先检查 12 组审核样本和一组增量序列，失败时抛出错误，成功后沿用原有六行输出。新规则、证明及示例需在 Lean 4.19.0 下重新执行上述检查。部分定理使用经典选择、命题外延和商类型公理。无占位证明。

## 证明索引

| 模块 | 范围 | 定理数 |
| --- | --- | --- |
| [Agent.lean](TriAI/Agent.lean) | 冻结提议 | 9 |
| [Architecture.lean](TriAI/Architecture.lean) | 架构投影、配对、产物与增量边界 | 14 |
| [Balanced.lean](TriAI/Balanced.lean) | 配对调用与返回 | 14 |
| [Binding.lean](TriAI/Binding.lean) | 候选、唯一绑定与参数 | 13 |
| [Business.lean](TriAI/Business.lean) | 原子与组合查询 | 4 |
| [Closure.lean](TriAI/Closure.lean) | 递归闭包 | 8 |
| [Composition.lean](TriAI/Composition.lean) | 有限执行、互递归、摘要覆盖和降秩见证 | 11 |
| [Constraints.lean](TriAI/Constraints.lean) | 有限类型约束 | 3 |
| [Cost.lean](TriAI/Cost.lean) | 调度探测次数 | 10 |
| [E2EA.lean](TriAI/E2EA.lean) | R01、R02、R03、R04、R05、R06、R07、R08、R09、R10、R11、R12、R13、R14、R15 | 42 |
| [E2EB.lean](TriAI/E2EB.lean) | R17、R16、R18、R19、R20、R21、R22、R23、R24、R25、R26 | 55 |
| [E2EC.lean](TriAI/E2EC.lean) | R27、R28、R29、R30、R31、R32、R33、R34、R35、R36、R37、R38、R39、R40、R41 | 38 |
| [E2ECore.lean](TriAI/E2ECore.lean) | 有限事实与路径语义 | 7 |
| [E2ED.lean](TriAI/E2ED.lean) | R42、R43、R44、R45、R46、R47、R48、R49 | 26 |
| [E2EE.lean](TriAI/E2EE.lean) | R50、R51、R52、R83、R84、R53、R54 | 24 |
| [E2EF.lean](TriAI/E2EF.lean) | R55、R56、R57、R58、R59、R60、R61、R79、R80、R62、R63、R64 | 28 |
| [E2EG.lean](TriAI/E2EG.lean) | R65、R66、R67、R68、R69、R70、R71、R72、R73、R74、R75、R76、R77、R78 | 28 |
| [E2EH.lean](TriAI/E2EH.lean) | R81、R82、R85 | 10 |
| [FieldWitness.lean](TriAI/FieldWitness.lean) | 基础列删除见证 | 13 |
| [GeneratorClosure.lean](TriAI/GeneratorClosure.lean) | 组合闭包、最小击中集与下界证书 | 12 |
| [History.lean](TriAI/History.lean) | 跨版本更新、离线重放与演化限制 | 14 |
| [Horn.lean](TriAI/Horn.lean) | 多前提推导与证书 | 11 |
| [Incremental.lean](TriAI/Incremental.lean) | 增量一致性 | 8 |
| [Information.lean](TriAI/Information.lean) | 信息可恢复性 | 10 |
| [Interop.lean](TriAI/Interop.lean) | 跨语言接口和字段反例 | 9 |
| [Limits.lean](TriAI/Limits.lean) | 信息边界 | 10 |
| [ListenerComposition.lean](TriAI/ListenerComposition.lean) | 监听器身份去重、顺序组合与两轮状态恢复 | 7 |
| [Optimizer.lean](TriAI/Optimizer.lean) | 有限候选的全局最优性 | 9 |
| [Queries.lean](TriAI/Queries.lean) | 关系代数基础模型 | 10 |
| [Review.lean](TriAI/Review.lean) | 否决互斥、清单完整与逐项拒绝 | 2 |
| [Routing.lean](TriAI/Routing.lean) | 部署上下文与资源重叠 | 7 |
| [Support.lean](TriAI/Support.lean) | 原子查询的充分读取范围 | 1 |
| [System.lean](TriAI/System.lean) | 合法性、提交、拒绝、离线复用与端到端等价 | 20 |

**Agent**　`extensional`、`order`、`duplicate`、`conflict`、`frozen`、`proposalNotRuling`、`noSourceOnlyReplay`、`distinctLabels`、`firstWinsFails`

**Balanced**　`run_ok`、`monotone`、`eraseHeight`、`finiteWitness`、`stableComplete`、`noMismatchedReturn`、`separateCallers`、`pairList_mem`、`pairedLength`、`countEq`、`plateau`、`stableOnDomain`、`fullHeight`、`full_ok`

**Binding**　`candidateInDomain`、`shadowed`、`boundCandidate`、`missingCoverage`、`compatibleAt`、`arityExact`、`singletonIff`、`uniqueOnDomain`、`unique`、`ambiguous`、`usesIff`、`disjointUses`、`recoverForward`

**Business**　`atoms`、`sufficient`、`allAnswers`、`reviewCorrect`

**Closure**　`minimal`、`closed`、`fixed`、`iterSound`、`whenStable`、`expandMono`、`reach`、`noSelfSupport`

**Composition**　`eval_mono`、`eval_run`、`fixed`、`summary_sound`、`least`、`lift_sound`、`lift_exact`、`exact_of_witness`、`grounded_sound`、`summary_exact`、`noSelfSupport`

**Constraints**　`enumerate_iff`、`solutions_iff`、`hasType_iff`

**Cost**　`probeCost`、`runCost`、`schedulerCorrect`、`exactCost`、`scanBounds`、`cleanTrace`、`allHits`、`chainDepth`、`lastKey`、`tight`

**E2EA**　`R01_correct`、`R01_reads`、`R02_correct`、`R02_reads`、`R03_correct`、`R03_reads`、`R04_correct`、`R04_reads`、`R05_correct`、`R05_reads`、`depEdge_correct`、`depEdge_reads`、`depPath_correct`、`depPath_reads`、`R06_correct`、`R06_reads`、`R07_correct`、`R07_reads`、`R08_correct`、`R08_reads`、`scopePath_correct`、`scopePath_reads`、`rawName_correct`、`rawName_reads`、`nearer_correct`、`nearer_reads`、`R09_correct`、`R09_reads`、`viable_correct`、`viable_reads`、`R10_correct`、`R10_reads`、`R11_correct`、`R11_reads`、`R12_correct`、`R12_reads`、`R13_correct`、`R13_reads`、`R14_correct`、`R14_reads`、`R15_correct`、`R15_reads`

**E2EB**　`typeTest_correct`、`typed_correct`、`typed_reads`、`R17_correct`、`R17_reads`、`R16_correct`、`R16_reads`、`inherits_correct`、`inherits_reads`、`ancestorPath_correct`、`ancestorPath_reads`、`methodAt_correct`、`methodAt_reads`、`dispatch_correct`、`dispatch_reads`、`R18_correct`、`R18_reads`、`callEdge_correct`、`callEdge_reads`、`callPath_correct`、`callPath_reads`、`R19_correct`、`R19_reads`、`R20_correct`、`R20_reads`、`R21_correct`、`R21_reads`、`R22_correct`、`R22_reads`、`avoid_correct`、`avoid_reads`、`avoidPath_correct`、`avoidPath_reads`、`controlPath_correct`、`controlPath_reads`、`postDom_correct`、`postDom_reads`、`R23_correct`、`R23_reads`、`copies_correct`、`copies_reads`、`copyPath_correct`、`copyPath_reads`、`R24_correct`、`R24_reads`、`kills_correct`、`kills_reads`、`liveStep_correct`、`liveStep_reads`、`livePath_correct`、`livePath_reads`、`R25_correct`、`R25_reads`、`R26_correct`、`R26_reads`

**E2EC**　`localFlow_correct`、`localFlow_reads`、`enterCall_correct`、`enterCall_reads`、`leaveCall_correct`、`leaveCall_reads`、`balanced_correct`、`balanced_reads`、`R27_correct`、`R27_reads`、`R28_correct`、`R28_reads`、`R29_correct`、`R29_reads`、`R30_correct`、`R30_reads`、`R31_correct`、`R31_reads`、`R32_correct`、`R32_reads`、`R33_correct`、`R33_reads`、`R34_correct`、`R34_reads`、`R35_correct`、`R35_reads`、`R36_correct`、`R36_reads`、`R37_correct`、`R37_reads`、`R38_correct`、`R38_reads`、`R39_correct`、`R39_reads`、`R40_correct`、`R40_reads`、`R41_correct`、`R41_reads`

**E2ECore**　`scan_ok`、`someId_ok`、`neg_ok`、`weaken`、`splitGlue`、`splitIff`、`warshall_ok`

**E2ED**　`visibleAt_correct`、`visibleAt_reads`、`R42_correct`、`R42_reads`、`R43_correct`、`R43_reads`、`R44_correct`、`R44_reads`、`supports_correct`、`supports_reads`、`seedIff`、`ruleIff`、`proved_correct`、`proved_reads`、`R45_correct`、`R45_reads`、`R46_correct`、`R46_reads`、`certificate_correct`、`certificate_reads`、`R47_correct`、`R47_reads`、`R48_correct`、`R48_reads`、`R49_correct`、`R49_reads`

**E2EE**　`samePart_correct`、`samePart_reads`、`partValue_correct`、`partValue_reads`、`R50_correct`、`R50_reads`、`R51_correct`、`R51_reads`、`diffKey_correct`、`diffKey_reads`、`R52_correct`、`R52_reads`、`moveVote_correct`、`moveVote_reads`、`R83_correct`、`R83_reads`、`R84_correct`、`R84_reads`、`chooseMove_correct`、`chooseMove_reads`、`R53_correct`、`R53_reads`、`R54_correct`、`R54_reads`

**E2EF**　`docYes_correct`、`docYes_reads`、`R55_correct`、`R55_reads`、`R56_correct`、`R56_reads`、`R57_correct`、`R57_reads`、`R58_correct`、`R58_reads`、`R59_correct`、`R59_reads`、`R60_correct`、`R60_reads`、`R61_correct`、`R61_reads`、`reasonAttestation_correct`、`reasonAttestation_reads`、`R79_correct`、`R79_reads`、`R80_correct`、`R80_reads`、`R62_correct`、`R62_reads`、`R63_correct`、`R63_reads`、`R64_correct`、`R64_reads`

**E2EG**　`R65_correct`、`R65_reads`、`R66_correct`、`R66_reads`、`R67_correct`、`R67_reads`、`R68_correct`、`R68_reads`、`R69_correct`、`R69_reads`、`R70_correct`、`R70_reads`、`R71_correct`、`R71_reads`、`R72_correct`、`R72_reads`、`R73_correct`、`R73_reads`、`R74_correct`、`R74_reads`、`R75_correct`、`R75_reads`、`R76_correct`、`R76_reads`、`R77_correct`、`R77_reads`、`R78_correct`、`R78_reads`

**E2EH**　`causalEdge_correct`、`causalEdge_reads`、`causalPath_correct`、`causalPath_reads`、`R81_correct`、`R81_reads`、`R82_correct`、`R82_reads`、`R85_correct`、`R85_reads`

**FieldWitness**　`noDecoder`、`refWorkspace`、`refRepo`、`refRevision`、`requestClient`、`pickedRequest`、`parentChild`、`parentRevision`、`fileBlob`、`positionId`、`positionFile`、`requiredFlagValue`、`suppliedFlagValue`

**GeneratorClosure**　`closed_generated`、`least`、`monotone`、`idempotent`、`complete_hits`、`separation`、`complete_iff_hits`、`impossible`、`minimum_iff_minimum_hitting_set`、`certify_minimum`、`packing_lower_bound`、`certify_by_packing`

**History**　`exact_delta`、`restore`、`scans`、`validity`、`answers`、`jump`、`same_result`、`direct`、`via`、`to_meaning`、`replay_input`、`offline_direct`、`offline_via`、`endpoints_insufficient`

**Horn**　`readyIff`、`planChecks`、`explainChecks`、`checkedSound`、`replayIncludes`、`missingDrops`、`planClosed`、`saturationClosed`、`saturationIff`、`certificateIff`、`planBound`

**Incremental**　`trace`、`refreshCorrect`、`replay`、`applyDelta`、`emptyLookup`、`readsBound`、`checkBound`、`refreshBound`

**Information**　`factor`、`current`、`stable`、`lowerBound`、`hit`、`deletion`、`recover`、`obsUpdate`、`obsRead`、`coarserFails`

**Interop**　`nativeSound`、`nativeComplete`、`nativeAdequacy`、`R31_abiWitness`、`R32_versionWitness`、`R33_generationWitness`、`R33_deploymentWitness`、`R34_parentWitness`、`R35_mappingWitness`

**Limits**　`bridgeIff`、`needLibrary`、`needABI`、`needSymbol`、`needKnownTime`、`currentInsufficient`、`fanout`、`noConstantOutputBound`、`coverIff`、`cheaperPair`

**ListenerComposition**　`dispatch_iff`、`twice`、`first_mode`、`add_unique`、`unique_id`、`recover`、`distinguish`

**Optimizer**　`enumerates`、`enumerateCount`、`bestCorrect`、`passesIff`、`feasibleIff`、`globalMinimum`、`noSolutionIff`、`exhaustive`、`decoder`

**Queries**　`joinCorrect`、`correct`、`removedCorrect`、`directCall`、`offline`、`allPlans`、`sufficientReads`、`incCorrect`、`incAnswers`、`compatibilityIff`

**Review**　`rejectionExclusive`、`allRejected`

**Routing**　`overlap`、`adjacentExcluded`、`necessary`、`sameContext`、`wrongDeployment`、`resourceScoped`、`wrongResourceContext`

**Support**　`support`

**System**　`keyLaw`、`deployment`、`descriptor`、`closedDecls`、`membership`、`untouched`、`reuse`、`dbStep`、`reject`、`replayDB`、`rebuild`、`endToEnd`、`bindingSafe`、`routeSafe`、`witnessOfReason`、`chainExclusive`、`migrationUnique`、`transfer`、`scheduleIndependent`、`fromInput`

<a id="map"></a>

# 代码知识库需要什么？

TriAI 把代码、文档、设计决策与运行证据组织成可独立查询的版本化知识库。代码仓用于初始化、更新和恢复。查一次 API、追一条跨库调用链或解释历史决策，都只读取已发布的知识快照。

[知识库保存什么](#offline) 　 /　 [Agent 结果如何重放](#agent) 　 /　 [逐项查看字段与依据](#fields)

| 来源 | 关系 | 中间对象 | 关系 | 关联内容 | 关系 | 目标 |
| --- | --- | --- | --- | --- | --- | --- |
| 分支 · 工作区 | 选定 | 修订 · 依赖选择 | 限定 | 目标 · 代码与文档 | 汇总 | ① 有效快照 |
| 位置 · 作用域 | 声明 | 声明 · 成员 | 解析 | 类型 · 引用 | 反查 | ② 绑定与使用 |
| 函数 · 调用点 | 传入 | 实参 · 形参 | 影响 | 读写 · 控制条件 | 追溯 | ③ 调用与切片 |
| 外部声明 · 端点 | 匹配 | 产物 · 协议字段 | 连接 | 导出 · 路由实例 | 筛选 | ④ 跨界候选 |
| 运行 · 事件 | 关联 | 尝试 · 父事件组 | 观测 | 消费 · 效应 | 还原 | ⑤ 已证实路径 |
| 注释 · 文档规范 | 约束 | 条款 · 验证报告 | 检查 | 前提 · 结果保证 | 比较 | ⑥ 兼容性 |
| 来源 · 时间范围 | 限定 | 断言 · 适用域 | 支持 | 决策 · 正反依据 | 解释 | ⑦ 可复核解释 |
| 基线 · 目标 | 对齐 | 旧新实体 · 裁定 | 比较 | 差异 · 文档与使用方 | 传播 | ⑧ 变更影响 |

图中每行是一个问题的主关系。① 限定②③④的可见范围，② 为③④⑥提供声明身份，④ 给⑤提供候选定位。⑦ 能解释前六类结论，⑧ 比较两侧的①至⑦。箭头表示关系用途，多个输入共同决定的结论见逐题公式。

<a id="docs"></a>

### 文档如何进入这八类问题

源码、注释、独立文档和已归档的讨论共用一次版本选择。文档里的引用沿代码路径解析，承诺沿契约路径验证，设计理由可以直接进入决策记录。参见下文八类问题。

```mermaid
flowchart TD
 A["版本与适用范围"] --> B["引用与定义"]
 B --> C["示例与调用"]
 C --> D["跨语言对应"]
 D --> E["运行见证"]
 B --> F["规范与契约"]
 C --> F
 E --> F
 A --> G["设计理由与证据"]
 F --> G
 G --> H["双向影响"]
 E --> H
```

从代码查文档时沿关联反查。从文档查实现时，分别返回提到的符号、对应的领域概念、被约束的对象和可核实的行为。变更后的复核结果回到对应步骤，不覆盖旧快照。

<a id="offline"></a>

## 脱离代码仓，仍然能查到什么？

**代码仓只在初始化、更新和恢复时接入。**  每次发布都形成一份可独立查询的知识快照。查询时断开 Git、源码工作区、外部文档站点及模型服务，仍要能追踪调用、查看定义和文档原文、解释设计选择、比较历史版本，并定位到当时的证据。

**版本与原文** 　保存已纳入范围的修订、父关系、路径、依赖选择、构建上下文，以及对应的源码、文档、协议和生成内容。按内容去重，不同出现位置分别关联。库内锚点直接打开相应版本的字节范围，仓库链接仅供跳转。无需复制 .git 目录或未纳入的分支。

**可导航的代码知识** 　发布时写入文件、包、作用域、声明、引用、类型、调用点及它们的绑定、派发和实参关系。记录候选、未解析原因、控制与数据依赖、跨语言桥接和过程摘要。查询可以直接遍历和组合这些关系。

**文档与设计知识** 　保存章节与片段、术语定义、文档引用、示例、主张、方案、理由及其适用对象。原文、Agent 建议与人工决定分开。每条解释都能回到库内证据，缺失理由时明确报告。

**运行与验证知识** 　保留已接入的部署映射、事件关联、观测效应、契约、测试、反例和覆盖范围。证据来自独立系统时，入库其可查询内容与来源版本。源码恢复不了这些历史事实。

**可追溯的构建记录** 　保存快照清单、规则与模型配置的版本化定义、实际采用的 Agent 结果、裁定及适用区间。记录每个结果依赖的实体、候选搜索域和空结果。缺少维护索引时允许从库内事实恢复。

**查询时组合** 　长调用链、指定起点的切片、某一版本对的影响集和解释路径按需计算。热点结果可缓存。删掉这些缓存后，八类查询仍须在库内完成，不触发仓库下载、编译器联网或模型再生成。

> 发布快照 Kᵥ = 版本清单 + 库内内容 + 实体与关系 + 证据与裁定 + 已冻结的分析输入<br>
> Answer(v,q) = Query(Kᵥ,q)　　 ReadSet(Query) ⊆ Kᵥ ∪ 固定查询规则

这里的“库内”包括知识库自行管理、随快照一起备份的内容对象。只要旧版本仍在服务范围内，就保留它可达的内容。commit、摘要与 URL 用来核对身份，不能替代内容。查询“最新”时先固定已发布的快照号，再执行整次查询。

### 代码仓只参与三个阶段

**初始化** 　选定仓库、版本与覆盖范围，导入内容，解析代码和文档，接入外部证据，生成并校验快照。清单记录未纳入的范围。

**更新** 　比较仓库与上次入库清单，补入变更内容。文档、Agent 结果或人工裁定也能单独触发同一套更新流程。新快照验收前，读者始终查询旧快照。

**恢复** 　优先恢复知识库备份。代码仓可按固定修订补回遗失的受版本控制内容。未提交差量、外部报告、决策与 Agent 结果须从独立备份恢复。缺失时标注不可完整恢复，不用今天的生成结果冒充旧结果。

> **存储决策先看查询承诺。**  能从原文推导的调用关系和文档关联也值得保存，以便直接查询。后面的删除证明只检验信息能否恢复，不决定哪些数据必须在每次查询时重新计算。

<a id="basis"></a>

## 知识范围、实体与属性

设 h 是一份合法历史，包含代码、外部环境和截至各时点可取得的证据。问题 q 给出仓库范围、版本或分支、目标、位置或主体，以及有效时刻 v 和获知截止时刻 k。也可以指定两个快照、部署或运行。以下均在相同授权范围内比较。

> A(h) = ⟨ Ans(h, q) ⟩<sub>q ∈ Q</sub><br>
> Ans = ⟨结果集，成立条件，确定程度，证据锚点，覆盖与缺口⟩

Q 包含图中八类问题的所有合法实例。调用观测允许按运行、尝试与角色过滤，返回被观察的效应值。跨界问题可问 ABI 分量是否匹配、资源区间是否相交。证据问题可追问具体反例、摘录范围与当时的覆盖。文档查询还可按文档版本、片段标签或领域概念追问设计选择、理由、弃选方案、证据类别和适用对象。既有决策与后来推断分别返回。对不存在的对象返回“范围外”。结果按集合或带角色的元组比较，忽略行顺序、内部编号和页面排序。位置保留修订、路径和范围，解释可追到原文或事件。历史问题默认复现当时的规则，也允许固定同一规则重新比较。

参照答案由**完整输入上的规则** 定义，先于存储选择。可解析的绑定必须返回，合法候选不能随意省略，只有输入不全、语义超出模型或既定求解界限耗尽时才能返回具体的未知原因。删掉资料再回答“未知”会改变答案。静态可能性、运行见证、外部承诺分别比较。

> 本设计不要求恢复任意文件字节、每一次内部求值或向量排序，也不承诺枚举真实世界的全部未来执行。若要支持这些问题，必须扩大 Q 并重新验证最小性。

### 问题与输入的依赖矩阵

这里先按来源分组导航，详细取舍见字段证明。圆点表示常规输入，菱形表示追查文档适用范围、人工映射或分类来源时还需读取的输入。A 表示每次查询都固定发布版本，仅涉及 Agent 的结论才读取具体提议。

| 最终问题 | V 版本 | S 源内 | E 构建 | L 解释 | B 产物 | D 部署 | T 运行 | C 外部 | W 验证 | H 证据 | A 发布 |
| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 1　版本与有效范围 | ● | ● | ● | ● | · | · | · | ◇ | · | ◇ | ● |
| 2　名称、类型与使用点 | ● | ● | ● | ● | · | · | · | ◇ | · | ◇ | ● |
| 3　可能调用与值影响 | ● | ● | ● | ● | · | · | · | ◇ | · | ◇ | ● |
| 4　跨语言与跨服务连接 | ● | ● | ● | ● | ● | ● | · | ◇ | · | ◇ | ● |
| 5　已观测的执行 | ● | ● | ● | ● | ● | ● | ● | ◇ | · | ● | ● |
| 6　契约与兼容性 | ● | ● | ● | ● | · | · | · | ● | ● | ● | ● |
| 7　证据与历史解释 | ● | ● | ● | ● | ● | ● | ● | ● | ● | ● | ● |
| 8　演化与下游影响 | ● | ● | ● | ● | ● | ● | ● | ● | ● | ● | ● |



常规①至④使用已按时间筛出的快照。追问“当时已知什么”时加选⑦。选项只改变阅读范围，所有问题共用同一知识库。

<a id="entities"></a>

### 实体身份与可消去的属性

本设计只列举查询可达的实体。只要出现就能从关系端点或解析结果取回，故不另存实体清单。物理主键可任意一致改名。下表逐项给出重建方法。

**文档、章节与示例** 　**文档修订 × 路径 × 范围 × 片段角色** <br>文档以可重放的内容版本为准。章节树及链接从原文重建，示例位置与生产代码分开。

**领域概念与术语** 　**命名空间与定义锚点，或独立词表标识** <br>同名只产生候选。概念连接定义、别名、代码实体和协议字段。一个概念允许多个实现。

**决策、选项与理由** 　**决策记录锚点 × 局部选项或理由身份** <br>由原文及独立裁定恢复。选项作用域限定在该决策，不能把一句反对理由串到其他决策。[查看 Agent 分类](#why)

**工作区、分支、仓库** 　**Select 前三列与 Build 的仓库位** <br>从参与选择的键取并集。空工作区若也要列举，必须补存在关系。

**修订、构建、内容树** 　**Parent 两端、Select 修订、Build 构建与树** <br>版本以仓库限定。不可从父列表推断没有边的孤立修订，须由选择或构建锚定。

**文件与生成文件** 　**File(树,路径) 与 Input(构建,挂载路径)** <br>内容相同可共用字节，出现位置不同。文件大小按字节计数，行号按固定换行规则计算。

**位置与语法出现** 　**文件出现 × 半开字节区间 × 语法角色** <br>解析得范围与角色。相同范围多个隐式节点用规则内的稳定序号区分，外部标注见 Span。

**作用域、声明、引用** 　**语法出现与语言规则** <br>名称、限定符、可见性、所属作用域、导入、别名、注解和文本顺序由源树提取。绑定另求解。

**类型、成员、函数** 　**声明位置与类型参数替换** <br>签名、形参顺序、默认值、基类表达式取自声明。实际类型、覆盖与重载胜者依赖上下文。

**调用、实参、读写位置** 　**操作出现与参数位** <br>接收者、命名参数和控制条件按语法提取。目标、别名与依赖按模型计算，实际执行需 Event。

**协议、操作、字段、端点** 　**协议文本内声明位置或外部 Route 引用** <br>编号、编码、单位、默认值与路径从协议取出。运行转换来自 FieldMap，不能由字段相似度确定。

**产物、导出、实例、资源** 　**Load、Export、Deploy、Resource 的端点** <br>从限定引用取实体域。资源身份需带世代，产物的语义位置不能仅由文件名推断。

**事件、运行、尝试** 　**Event 的运行与局部事件号** <br>尝试归属取事件记录。因果父集从 Cause 分组，实际写值从 Effect 读取。

**条款、报告、证据** 　**Clause、Check、Statement 与来源锚点** <br>来源可定位到独立报告或条款出现。仅凭主客体相同不能合并证据。

**断言、证明与变更集** 　**规范化命题、规则与前提组、查询给出的快照对** <br>断言身份由内容及语义范围构成。规则应用按有限推导重建，差异按对齐后的两侧答案计算。

<a id="fields"></a>

### 关系需要哪些字段

业务事实与共用限定结构之外，还要保存任务、提议、裁定和发布清单。这里逐项说明信息的用途。下方逐列检验是设计论证，Lean 仅验证通用删列判据和明确列出的具体反例。列位按出现位置计数，同名列在不同关系中分别检验。每张表头列出完整关系签名，所有替代项都必须位于知识库的独立恢复边界内。查询时不可依赖外部仓库、模型调用或第三方服务。字段允许以库内等价来源替代，最后一段给出具体恢复条件。

**读法。** 选择被测关系的一条记录，其余关系、其余列和查询不变。箭头两侧是两份独立的合法历史，相关端点预先存在，无替代证据。投影掉这一列，两份输入逐行相同，右列所示答案却不同。发布记录中的引用可由其他列编码，此处检验其语义，不要求重复存一份编号。反例相互独立，无需在同一个项目里同时成立。

选择、构建和运行均以带命名空间的外部标识关联。修订对应可读取的内容树，工作树允许独立覆盖。内容树键用逻辑槽位表示，不假设摘要可以反求内容。涉及源码变化的反例使用未提交树。外部资料可以不完整，缺项回答未知。没有另存既能解码被测值又保持不变的冗余标识。

<a id="aV"></a>

### V　版本选择

<a id="fSelect"></a>

#### 分支选择　Select（工作区，分支，仓库，修订）

[问题 01](#q1) 　查询工作区 w 的 main 在时刻 t 选中的依赖。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 工作区 | w→w′ | w 不再包含该选择 |
| 分支 | main→dev | main 失去该选择 |
| 仓库 | 甲库→乙库 | 锁定来源变为乙库 |
| 修订 | r1→r2 | 所选内容版本改变 |

**可替代条件** 历史分支日志按工作区、仓库、分支和有效区间取值。当前分支头不能替代历史。

相关推导　[R01](#rel1) [R48](#rel48) [R55](#rel55)

<a id="fParent"></a>

#### 修订谱系　Parent（子修订，父序，父修订）

[问题 08](#q8) 　外部谱系允许缺边，沿 m 的第一父链比较。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 子修订 | m→n | m 失去这条父边 |
| 父序 | 第一→第二 | 第一父比较基线变化 |
| 父修订 | p→q | 比较对象变化 |

**可替代条件** 完整提交对象按父列表下标展开。若仅问无序祖先，父序可删。

相关推导　[R03](#rel3)

<a id="fBuild"></a>

#### 构建所用源码　Build（构建，仓库，内容树）

[问题 01](#q1) 　查询目标构建 t 在甲库采用的实际工作树，允许偏离分支。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 构建 | t→u | t 少一项实际输入 |
| 仓库 | 甲→乙 | 挂载模块不同 |
| 内容树 | r1→r2 | 有效代码改变 |

**可替代条件** 构建总是读取选定修订且无覆盖时，按 Select 投影。存在未提交覆盖时，保留实际树或基树及差量。

相关推导　[R01](#rel1) [R02](#rel2) [R04](#rel4) [R05](#rel5) [R48](#rel48)

<a id="aS"></a>

### S　源内容

<a id="fFile"></a>

#### 文件出现　File（内容树，路径，原文字节）

[问题 02](#q2) 　查询快照 s 内 a.c 的调用绑定与位置。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 内容树 | s→s′ | s 中不再有该文件 |
| 路径 | a.c→b.c | 原位置消失 |
| 原文字节 | 调用 f→调用 g | 被调声明改变 |

**可替代条件** 对保留的内容树逐路径展开，由对象归档取回字节。可由生成器精确重生的文件保留生成输入即可。路径与内容不能互推。

相关推导　[R02](#rel2) [R03](#rel3) [R04](#rel4) [R05](#rel5) [R07](#rel7) [R08](#rel8) [R12](#rel12) [R13](#rel13) [R14](#rel14) [R15](#rel15) [R20](#rel20) [R21](#rel21) [R29](#rel29) [R30](#rel30) [R36](#rel36) [R37](#rel37) [R38](#rel38) [R50](#rel50) [R55](#rel55) [R56](#rel56) [R57](#rel57) [R58](#rel58) [R60](#rel60) [R61](#rel61) [R62](#rel62) [R64](#rel64)

<a id="fSpan"></a>

#### 外部给出的定位　Span（标注项，文件出现，起始字节，结束字节）

[问题 07](#q7) 　报告 a 的标注位置不可从正文推断，两份文件含重复片段。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 标注项 | a→b | a 失去依据 |
| 文件出现 | f→g | 转到另一文件 |
| 起始字节 | 2→3 | 少引用第 2 字节 |
| 结束字节 | 9→8 | 少引用第 8 字节 |

**可替代条件** 确定的语法锚点由 File 解析。外部标注没有定位规则时才保留。结束位置也可由起点和长度恢复。

相关推导　[R04](#rel4) [R36](#rel36) [R47](#rel47) [R56](#rel56) [R58](#rel58) [R61](#rel61) [R62](#rel62)

<a id="aE"></a>

### E　构建选择

<a id="fOption"></a>

#### 外部构建取值　Option（构建上下文，选项名，取值）

[问题 01](#q1) 　目标 t 只有选项 x 为真时才纳入文件。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 构建上下文 | t→u | t 缺少选项 |
| 选项名 | x→y | x 的条件不再可判真 |
| 取值 | 真→假 | 文件不再参与 |

**可替代条件** 构建描述中的常量从 File 读取。只保留外部覆盖，未声明、显式假与缺失须按语言语义区分。

相关推导　[R01](#rel1) [R02](#rel2) [R05](#rel5) [R57](#rel57)

<a id="fResolve"></a>

#### 外部解算　Resolve（构建上下文，请求位置，实际修订）

[问题 02](#q2) 　在目标 t 中解析依赖请求 p 的导入。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 构建上下文 | t→u | t 的旧选择消失 |
| 请求位置 | p→q | p 无确切解算 |
| 实际修订 | r1→r2 | 绑定到另一个库版本 |

**可替代条件** 完整锁文件与环境唯一决定选择时，按请求定位实际修订。请求范围本身不能决定解析结果。

相关推导　[R02](#rel2) [R06](#rel6) [R10](#rel10) [R53](#rel53) [R57](#rel57)

<a id="fSearch"></a>

#### 外部查找序　Search（构建上下文，优先位，搜索根）

[问题 02](#q2) 　允许稀疏优先位，两个目录都提供同名项，另一目录排第 2。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 构建上下文 | t→u | t 只剩另一目录 |
| 优先位 | 1→3 | 另一目录获胜 |
| 搜索根 | 目录甲→目录乙 | 胜出的文件位置改变 |

**可替代条件** 固定规则给出顺序时按 Policy 重建。仅相对顺序有效时可保存有序列表，删除优先数字间距。

相关推导　[R06](#rel6) [R08](#rel8) [R09](#rel9) [R56](#rel56)

<a id="fInput"></a>

#### 生成物注入　Input（构建上下文，挂载路径，内容树）

[问题 01](#q1) 　生成内容已归档，查询目标 t 的生成路径 a。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 构建上下文 | t→u | t 失去生成文件 |
| 挂载路径 | a→b | 可见文件名改变 |
| 内容树 | g1→g2 | 内容来源不同 |

**可替代条件** 以固定生成器、选项和输入重放生成清单。若输出已并入 Build 的最终树且不问生成归属，整行消除。

相关推导　[R05](#rel5)

<a id="aL"></a>

### L　解释规则

<a id="fPolicy"></a>

#### 分析语义选择　Policy（分析上下文，规则槽，定义引用）

[问题 03](#q3) 　同一调用在开放与封闭层次下分析。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 分析上下文 | t→u | t 失去历史规则选择 |
| 规则槽 | 派发→外部摘要 | 派发规则回到默认 |
| 定义引用 | 开放版→封闭版 | 未知子类候选消失 |

**可替代条件** 全局固定语义时删除选择。版本引用须能取回精确的定义、外部模型和求解边界。定义正文若已在 File 中不再复制。

相关推导　[R01](#rel1) [R07](#rel7) [R08](#rel8) [R09](#rel9) [R10](#rel10) [R11](#rel11) [R12](#rel12) [R13](#rel13) [R14](#rel14) [R15](#rel15) [R16](#rel16) [R17](#rel17) [R18](#rel18) [R19](#rel19) [R20](#rel20) [R21](#rel21) [R22](#rel22) [R23](#rel23) [R24](#rel24) [R25](#rel25) [R26](#rel26) [R27](#rel27) [R28](#rel28) [R38](#rel38) [R41](#rel41) [R44](#rel44) [R45](#rel45) [R50](#rel50) [R52](#rel52) [R56](#rel56) [R57](#rel57) [R61](#rel61) [R64](#rel64)

<a id="aB"></a>

### B　产物绑定

<a id="fLoad"></a>

#### 装载选择　Load（实例，加载请求，产物）

[问题 04](#q4) 　实例 i 的加载请求 d 有两个候选产物。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 实例 | i→j | i 无装载见证 |
| 加载请求 | d→e | d 无已选产物 |
| 产物 | b1→b2 | 实际提供者改变 |

**可替代条件** 封闭静态链接按唯一解算结果恢复。仅存在候选库清单时不成立。

相关推导　[R31](#rel31)

<a id="fExport"></a>

#### 外部导出　Export（产物，链接名，调用约定，参数布局，返回布局）

[问题 04](#q4) 　缺少可读二进制，查产物 b 对符号 f 的 ABI 匹配，调用方要求 C、32 位参数及整数返回。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 产物 | b→c | b 无对应导出 |
| 链接名 | f→g | f 不再匹配 |
| 调用约定 | C→另一约定 | 调用不兼容 |
| 参数布局 | 32 位→64 位 | 参数宽度不匹配 |
| 返回布局 | 整数→结构体 | 返回值传递不匹配 |

**可替代条件** 完整产物及 ABI 描述可读时解析导出。缺少类型元数据的裸符号表无法恢复参数和结果布局。

相关推导　[R31](#rel31)

<a id="fOrigin"></a>

#### 符号来源　Origin（导出项，源码锚点）

[问题 04](#q4) 　调试映射是唯一源码线索，查 b 的导出 f。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 导出项 | b.f→b.g | f 无源码依据 |
| 源码锚点 | 声明甲→声明乙 | 原生实现定位改变 |

**可替代条件** 有调试表或可确定的生成映射时按符号取回。名称相同不能证明对应关系。

相关推导　[R31](#rel31)

<a id="aD"></a>

### D　部署绑定

<a id="fDeploy"></a>

#### 实例归属　Deploy（部署，实例，服务，构建）

[问题 04](#q4) 　查询部署 d 对服务 a 可用的实例与构建。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 部署 | d→e | d 失去实例 |
| 实例 | i→j | 接收者身份改变 |
| 服务 | a→b | a 失去提供者 |
| 构建 | t→u | 处理器版本改变 |

**可替代条件** 已归档的有效部署清单可逐实例展开。计划部署与实际部署允许偏离。

相关推导　[R29](#rel29) [R32](#rel32) [R33](#rel33)

<a id="fRoute"></a>

#### 运行路由　Route（部署，发端，操作，收端，协议版本，准入条件）

[问题 04](#q4) 　部署 d 内发送端 s 发操作 o，接收端 r 支持两个版本。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 部署 | d→e | d 无此通路 |
| 发端 | s→s′ | s 不再可达 |
| 操作 | o→p | o 不再转发 |
| 收端 | r→r′ | 可能接收者改变 |
| 协议版本 | v1→v2 | 可解码的字段集合改变 |
| 准入条件 | 要求 x→要求 y | 仅满足 x 的请求失去通路 |

**可替代条件** 有效代理配置和协商记录能重放时重建。只要允许集，等价的谓词可合并。

相关推导　[R29](#rel29) [R32](#rel32) [R33](#rel33) [R35](#rel35)

<a id="fResource"></a>

#### 资源绑定　Resource（部署，端点，资源名，世代，起点，终点，权限）

[问题 04](#q4) 　分别固定另一个端点，被测端 s 原区间 [4,6) 与它只重叠一个字节，s 为写端。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 部署 | d→e | 部署内配对消失 |
| 端点 | s→s′ | 通信发端改变 |
| 资源名 | a→b | 不再同一资源 |
| 世代 | 1→2 | 同名对象不再相同 |
| 起点 | 4→5 | 与区间 [3,5) 的重叠消失 |
| 终点 | 6→5 | 与区间 [5,7) 的重叠消失 |
| 权限 | 可写→只读 | 失去生产者角色 |

**可替代条件** 唯一绑定由完整运行配置还原。区间终点可换为长度。世代从未复用时可删除。

相关推导　[R29](#rel29) [R33](#rel33) [R35](#rel35)

<a id="fFieldMap"></a>

#### 运行字段转换　FieldMap（路由项，源字段号，目标字段号）

[问题 04](#q4) 　网关在操作 o 的 v1 到 v2 之间配置了字段映射。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 路由项 | r→r′ | 原路由失去转换 |
| 源字段号 | 1→2 | 字段 1 无消费者映射 |
| 目标字段号 | 3→4 | 消费读点改变 |

**可替代条件** 协议强制字段号恒等且无转换时使用恒等映射。仅同名不足以消去。

相关推导　[R35](#rel35) [R58](#rel58)

<a id="aT"></a>

### T　运行观测

<a id="fEvent"></a>

#### 事件出现　Event（运行，局部事件号，实例，操作位置，尝试号，阶段）

[问题 05](#q5) 　查运行 n 中实例 i 的第 2 次尝试。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 运行 | n→m | n 中少一次观察 |
| 局部事件号 | a→b | 可引用的事件锚点改变 |
| 实例 | i→j | 执行实例改变 |
| 操作位置 | p→q | 调用点改变 |
| 尝试号 | 2→3 | 重试归属改变 |
| 阶段 | 收到→消费 | 从到达变成实际使用 |

**可替代条件** 有完整可读追踪时按记录投影。若事件号全局唯一且编码运行和尝试，直接解码对应列。

相关推导　[R34](#rel34) [R40](#rel40) [R59](#rel59)

<a id="fCause"></a>

#### 因果输入　Cause（子事件，联合组，输入角色，父事件）

[问题 05](#q5) 　子事件 c 有一组父集，另有固定父项 z。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 子事件 | c→d | c 的输入减少 |
| 联合组 | 与 z 同组→另组 | 共同前提变为替代路径 |
| 输入角色 | 控制→数据 | 值依赖改变 |
| 父事件 | a→b | 上游事件链改变 |

**可替代条件** 完整追踪明确父集及角色时投影。组名可任意重命名，只保留分组。时间先后不能替代。

相关推导　[R34](#rel34) [R59](#rel59)

<a id="fEffect"></a>

#### 观测效应　Effect（事件，作用对象，效应种类，观测值）

[问题 05](#q5) 　查询事件 a 的写入结果。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 事件 | a→b | a 无该效应 |
| 作用对象 | x→y | 被改资源改变 |
| 效应种类 | 写→删除 | 效应类别改变 |
| 观测值 | 0→1 | 写入值改变 |

**可替代条件** 事件体可重放且含足够状态时由其解码。只查是否写过时去掉写入值。

相关推导　[R40](#rel40) [R59](#rel59)

<a id="aC"></a>

### C　外部主张

<a id="fClause"></a>

#### 外部条款　Clause（约束对象，条款角色，逻辑式）

[问题 06](#q6) 　对比同一接口的外部承诺。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 约束对象 | f→g | f 失去承诺 |
| 条款角色 | 前置→后置 | 蕴含方向改变 |
| 逻辑式 | x≥0→x大于0 | 零值调用不再被保证 |

**可替代条件** 源码注解按语法唯一给出条款时提取。外部规范原文可确定解析时也可替代。歧义文本不能恢复人工确认的含义。

相关推导　[R37](#rel37) [R41](#rel41) [R60](#rel60)

<a id="fLineage"></a>

#### 人工延续裁定　Lineage（旧声明，新声明，立场）

[问题 08](#q8) 　检查旧声明 a 是否延续为 b。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 旧声明 | a→c | a 不再有该裁定 |
| 新声明 | b→d | 对应目标改变 |
| 立场 | 确认→否决 | 从延续变为排除 |

**可替代条件** 权威迁移清单可投影。相似度只能生成候选。用两个方向的边表示拆分或合并时无需另存类别。

相关推导　[R49](#rel49) [R53](#rel53) [R63](#rel63)

<a id="fStatement"></a>

#### 外部支持与反驳　Statement（主体，谓词，客体，证据极性）

[问题 07](#q7) 　来源明确评价一个原子断言，未提供可再分析原文。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 主体 | f→g | 被评价对象改变 |
| 谓词 | 读取→写入 | 被评价行为改变 |
| 客体 | x→y | 资源不同 |
| 证据极性 | 支持→反驳 | 证据状态翻转 |

**可替代条件** 固定格式声明可恢复带极性的断言。由验证器自动推出的支持或反驳直接重算。

相关推导　[R42](#rel42) [R46](#rel46) [R55](#rel55) [R58](#rel58) [R59](#rel59) [R60](#rel60) [R61](#rel61) [R62](#rel62) [R63](#rel63) [R64](#rel64)

<a id="aW"></a>

### W　验证记录

<a id="fCheck"></a>

#### 独立验证　Check（构建，条款，方法，输入域，结论）

[问题 06](#q6) 　查询构建 t 对条款 k 的验证结果。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 构建 | t→u | t 无报告 |
| 条款 | k→l | k 无报告 |
| 方法 | 抽样→穷举 | 相同通过结果的证明范围改变 |
| 输入域 | 0 到 9→1 到 9 | 零值是否覆盖改变 |
| 结论 | 通过→超时 | 支持状态改变 |

**可替代条件** 不可变报告按构建与条款解析。只问当前确定验证结果时可重跑。历史超时记录不能靠今天重跑还原。

相关推导　[R39](#rel39) [R42](#rel42) [R60](#rel60)

<a id="fCounter"></a>

#### 报告反例　Counter（报告锚点，输入，实际结果）

[问题 06](#q6) 　两个失败报告均存在，查报告 a 的具体反例。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 报告锚点 | a→b | 反例归属改变 |
| 输入 | 0→1 | 可复核输入改变 |
| 实际结果 | 异常甲→异常乙 | 违背的异常保证改变 |

**可替代条件** 完整失败日志可恢复。确定性可重放时实际结果由输入与当时环境计算。

相关推导　[R39](#rel39) [R60](#rel60)

<a id="aH"></a>

### H　证据边界

<a id="fCoverage"></a>

#### 覆盖声明　Coverage（采集范围，覆盖结论）

[问题 07](#q7) 　无事件时判断范围 s 内能否排除发生。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 采集范围 | s→s′ | s 失去完整性证明 |
| 覆盖结论 | 完整→部分 | 可排除变为未知 |

**可替代条件** 已知完整采集域及缺口清单时用集合差。无记录本身不能证明覆盖。

相关推导　[R42](#rel42) [R46](#rel46) [R47](#rel47) [R59](#rel59) [R64](#rel64)

<a id="fEnvelope"></a>

#### 每条外部记录的限定列　Envelope（来源锚点，有效起点，有效终点，获知时刻，撤回时刻）

[问题 07](#q7) 　固定一条带独立来源的外部断言，在 v=5、k=8 追问当时依据。

| 删去的列 | 仅改变该列 | 可区分的答案 |
| --- | --- | --- |
| 来源锚点 | 报告甲→报告乙 | 所引用的证据改变 |
| 有效起点 | 4→6 | 断言尚未适用 |
| 有效终点 | 7→5 | 断言已失效 |
| 获知时刻 | 7→9 | 当时尚不可引用 |
| 撤回时刻 | 9→8 | 当时已撤回 |

**可替代条件** 来源由唯一归档位置给出时省去独立来源列。时间边界可从生效、失效、入库和撤回事件恢复。常量边界无需存。

相关推导　[R42](#rel42) [R43](#rel43) [R46](#rel46) [R47](#rel47) [R51](#rel51) [R54](#rel54) [R55](#rel55) [R61](#rel61) [R62](#rel62) [R63](#rel63)

<a id="aA"></a>

### A　Agent 与发布记录

<a id="fTask"></a>

#### 任务与输入　Task（任务位置，任务类型，输入清单，策略引用）

固定两个任务和全部库内材料，追问一次分类依据。

| 检查的列 | 改变的值 | 受影响的结果 |
| --- | --- | --- |
| 任务位置 | 片段甲→片段乙 | 待分类目标改变 |
| 任务类型 | 分类→提取理由 | 产出解释不同 |
| 输入清单 | 术语表 v1→v2 | 依赖与复用范围改变 |
| 策略引用 | 分类体系甲→乙 | 标签解释改变 |

任务身份可从这些分量联合计算。输入清单逐项保存所读对象的版本、用途、顺序及搜索范围。改变其中任一项可能改变候选或失效判定。

[发布语义](#agent) 　[R61](#rel61) 　[R64](#rel64)

<a id="fProposal"></a>

#### 实际提议　Proposal（任务引用，产出项，目标，原文范围，性质）

同一任务有多次输出，其他证据固定。

| 检查的列 | 改变的值 | 受影响的结果 |
| --- | --- | --- |
| 任务引用 | 甲→乙 | 提议适用的输入改变 |
| 产出项 | 设计理由→约束 | 按标签查询不同 |
| 目标 | 方案甲→方案乙 | 解释对象改变 |
| 原文范围 | 段落一→段落二 | 引用的依据改变 |
| 性质 | 原文提取→推测 | 可否作为直接陈述不同 |

一次输出可有多条记录，按独立来源锚点分组。空结果和运行失败由发布记录区分。若已保存可无损解析的实际输出，可按规则投影。

[发布语义](#agent) 　[R61](#rel61) 　[R64](#rel64)

<a id="fRuling"></a>

#### 提议裁定　Ruling（提议项，处置，作用范围）

两项提议均存在，查询被裁定的关联。

| 检查的列 | 改变的值 | 受影响的结果 |
| --- | --- | --- |
| 提议项 | 甲→乙 | 被复核对象改变 |
| 处置 | 接受→否决 | 可使用的关联改变 |
| 作用范围 | v1→v2 | 原版本不再适用 |

来源、裁定人和时间由可定位的 Envelope 给出。可用带类型的 Statement 表达，保留对具体提议的引用。

[发布语义](#agent) 　[R61](#rel61) 　[R64](#rel64)

<a id="fPublication"></a>

#### 快照发布清单　Publication（知识版本，输入版本集，任务引用，提议集合，裁定集合，处理状态）

代码版本相同，查询该次发布时的知识。

| 检查的列 | 改变的值 | 受影响的结果 |
| --- | --- | --- |
| 知识版本 | k1→k2 | 记录归属不同 |
| 输入版本集 | 规则甲→规则乙 | 编译与解释依据变化 |
| 任务引用 | 分类甲→分类乙 | 应交付的任务改变 |
| 提议集合 | 仅甲→甲乙 | 候选冲突与解释改变 |
| 裁定集合 | 无→含否决 | 旧提议能否复用改变 |
| 处理状态 | 尚未运行→已完成且为空 | 缺口含义改变 |

每个快照按任务登记集合，包含待处理、冲突、失败与空结果。知识版本可以从完整的不可变清单求出。若采用发布事件日志，须能唯一还原这些成员。

[发布语义](#agent) 　[R61](#rel61) 　[R64](#rel64)

<a id="derive"></a>

## 八类问题如何使用已入库的关系

每节从最终问题回到输入，再给出正向求解式。每个 R 项列出关联的来源表，沿关系输入继续追溯上游。来源表按适用情况读取，并非每个问题都需要整表。R 编号仅用于交叉引用，展开可看关系的含义、前提与缓存理由。以下公式解释构建时如何得到关系，以及查询时如何组合关系。核心实体、关系与证据随快照持久化。缓存取舍指额外索引与可选预计算。公式是 TriAI 的设计推论，论文原结论在旁边单列。

<a id="q1"></a>

### 01　版本与有效范围

给定分支、时点和目标，哪些文件与依赖版本生效？

[Lean · plans 0](TriAI/Queries.lean) 　R05 的逆关系给出构建目标内已知的有效文件。 这是本类问题的一个子查询。

[V 版本选择](#aV) [S 源内容](#aS) [E 构建选择](#aE) [L 解释规则](#aL)

先解析选择事件，再把依赖请求与实际选择连接。沿每条构建路径合取条件，在路径之间取并。

> Scope = μX.(ActiveRoots ∪ ActiveVisibleStep(X, E, L))

闭包状态携带版本、可见性上下文与路径条件。对固定有限状态，按路径长度归纳，每轮恰增加一步可见后继。先过滤不生效的边，再投影文件。缺失生成清单时返回缺口。

> **研究依据** [The Software Heritage Graph Dataset: Large-scale Analysis of Public Software Development History ↗](https://arxiv.org/pdf/2011.07824#page=2) 　Pietri、Spinellis & Zacchiroli，2020 · 图 2<br>用内容寻址的有向无环图共享相同文件、目录与历史节点。 **TriAI 取舍** 共享相同内容，保留路径、构建及跨仓选择的区别。<br>
><br>
><br>
><br>
> **研究依据** [Package Managers à la Carte: A Formal Model of Dependency Resolution ↗](https://arxiv.org/pdf/2602.18602#page=13) 　Gibb 等，2026 预印本 · §3.1、§4.2 定义 4.2.2<br>允许多版本共存时，解中除了包版本的集合，还需要父子关系，表示请求方实际选择了哪个依赖。 **TriAI 取舍** 两个工作区即便装了同样的包，也不能仅凭包清单断言调用绑定相同。

**文档如何参与** 在同一工作区中选定源树与文档修订。构建过滤只限制可执行文件，未参与编译的 README、规范和决策记录仍可进入知识库。保留文档自身版本与它声称适用的版本，二者可以不同。

<a id="rel55"></a>

#### 文档关联　R55　文档版本 → 适用 → 代码快照

**Lean 已验证** [R55_correct 与 R55_reads](TriAI/E2EF.lean) 　文档适用、已排除、未知分别编码为 1、0、2。没有证据不视为排除。

充分输入表（另需相同活动域）　completeRanges · docRange · releaseNo

> R55 doc snap state ⇔ (state==1 and docYes(doc,snap)) or (state==0 and completeRanges(doc) and ex(v,releaseNo(snap,v)) and not docYes(doc,snap)) or (state==2 and not docYes(doc,snap) and not (completeRanges(doc) and ex(v,releaseNo(snap,v))))

关联的外部字段　[File](#fFile) [Select](#fSelect) [Statement](#fStatement) [Envelope](#fEnvelope)

> Scope(d,s) = Eval(VersionRule(d), s) ∈ {适用，不适用，待定}

同仓文件随修订选取。独立文档库、Wiki、设计决策记录按不可变版本取回，版本声明、发布清单或人工指定负责关联代码快照。没有映射就保留待定。文档发布时间、决策生效时间和入库时间分别处理。

**缓存与维护** 按文档修订和目标范围复用。分支移动、适用声明撤回或版本规则变更时重算。

<a id="rel1"></a>

#### 来源投影 · V E　R01　工作区 → 锁定 → 仓库修订

**Lean 已验证** [R01_correct 与 R01_reads](TriAI/E2EA.lean) 　由固定工作区的分支解析记录与修订树确定选中版本。

充分输入表（另需相同活动域）　refAt · treeOf

> R01 w repo rev ⇔ ex(branch,tree,refAt(w,branch,repo,rev) and treeOf(rev,tree))

关联的外部字段　[Select](#fSelect) [Build](#fBuild) [Option](#fOption) [Policy](#fPolicy)

一个快照选定多个仓库及各自提交。分支保存选择意图，同时记录解析结果、目标平台、条件开关、规则集与未提交差量。

在库内保存可查询的事实与来源锚点，重用已入库的内容对象，关联时带回版本与适用条件。

<a id="rel2"></a>

#### 来源投影 · S E　R02　模块 → 依赖 → 模块修订

**Lean 已验证** [R02_correct 与 R02_reads](TriAI/E2EA.lean) 　按请求位置连接实际选择，仅返回在工作区中锁定的依赖。并存版本以独立挂载槽区分。

充分输入表（另需相同活动域）　packageRepo · picked · refAt · requires · treeOf

> R02 w modId dep rev ⇔ ex(req,repo,requires(modId,req,dep) and packageRepo(dep,repo) and picked(w,req,rev) and R01(w,repo,rev))

关联的外部字段　[Resolve](#fResolve) [File](#fFile) [Option](#fOption) [Build](#fBuild)

按依赖声明保存请求范围、实际选中版本与选择来源。同一包的两个版本分别标识。手动覆盖记录为独立组合。

在库内保存可查询的事实与来源锚点，重用已入库的内容对象，关联时带回版本与适用条件。

<a id="rel3"></a>

#### 来源投影 · V S　R03　提交 → 父提交、目录与内容

**Lean 已验证** [R03_correct 与 R03_reads](TriAI/E2EA.lean) 　分别投影父修订、树和内容对象。父序与路径仍在起始记录。

充分输入表（另需相同活动域）　fileIn · parentAt · treeOf

> R03 rev kind obj ⇔ ((kind==0 and ex(pos,parentAt(rev,pos,obj))) or (kind==1 and treeOf(rev,obj)) or (kind==2 and ex(tree,file,path,treeOf(rev,tree) and fileIn(tree,file,path,obj))))

关联的外部字段　[Parent](#fParent) [File](#fFile)

合并提交可有多个父节点。相同内容共享一份，路径由 File 决定。影响生效的外部权限及生成参数按 Option 读取，生成挂载由 Input 定位。

在库内保存可查询的事实与来源锚点，重用已入库的内容对象，关联时带回版本与适用条件。

<a id="rel4"></a>

#### 来源投影 · S　R04　文件出现 → 包含 → 源码位置

**Lean 已验证** [R04_correct 与 R04_reads](TriAI/E2EA.lean) 　用文件内容长度验证半开区间。

充分输入表（另需相同活动域）　byteSize · fileIn · rangeAt

> R04 file pos ⇔ ex(tree,path,blob,size,lo,hi,fileIn(tree,file,path,blob) and byteSize(blob,size) and rangeAt(pos,file,lo,hi) and lo<=hi and hi<=size)

关联的外部字段　[Build](#fBuild) [File](#fFile) [Span](#fSpan)

声明、引用、条件与注释都要能回到具体版本和范围。行号用来定位，不能单独识别同一个语义对象。

在库内保存可查询的事实与来源锚点，重用已入库的内容对象，关联时带回版本与适用条件。

<a id="rel5"></a>

#### 可重算 · 公式与代价　R05　文件 → 生效于 → 构建目标

**Lean 已验证** [R05_correct 与 R05_reads](TriAI/E2EA.lean) 　路径按析取范式记录，一条路径全部开关满足才可达。缺值不作否定证据。

充分输入表（另需相同活动域）　buildPath · memberOf · optionAt · requiresFlag · targetUnit · validTarget

> R05 t file ⇔ ex(path,unitId,targetUnit(t,unitId) and memberOf(unitId,file) and buildPath(unitId,file,path) and validTarget(t) and not ex(opt,val,requiresFlag(path,opt,val) and not optionAt(t,opt,val)))

关联的外部字段　[Build](#fBuild) [File](#fFile) [Option](#fOption) [Input](#fInput)

由条件编译、模块清单和选项求得。未知宏条件保留条件表达式，不能默认所有分支同时生效。

关系输入　[R01](#rel1) [R02](#rel2) [R03](#rel3) [R04](#rel4)

> Active(f,t) = Member(f,t) ∧ Valid(t) ∧ ⋁<sub>p∈Paths(t,f)</sub> ⋀<sub>e∈p</sub> Guard(e,t)

固定目标 t 与文件 f。先判定模块成员资格和配置是否合法。沿一条构建路径的条件取“且”，多条可选路径取“或”。已知有一条成立即可生效。只有范围完整且所有路径均被排除，才判定不生效。

**还需要什么** 构建清单、生成文件清单、宏与目标选项。宏值不全时保留残余条件，不能把未知当假。

**缓存取舍** 名称查找、类型分析和差异比较都要筛选文件。按目标复用存在条件，可跳过无关配置变化。监视构建规则、目录成员和所读取的选项。

> [Kmax: Analyzing the Linux Build System](https://cs.nyu.edu/media/publications/TR2015-976.pdf#page=5)  · PDF 第 5 页　Kmax 在发现编译单元时记录控制它出现的布尔条件。路径合并是这里的抽象。

<a id="rel6"></a>

#### 查询与维护　R06　工作区 → 可见依赖闭包

**Lean 已验证** [R06_correct 与 R06_reads](TriAI/E2EA.lean) 　从工作区根沿公开边求含根闭包，模块身份带解算上下文。

充分输入表（另需相同活动域）　exposed · packageRepo · picked · refAt · requires · rootModule · treeOf

> R06 w dep ⇔ ex(root,rootModule(w,root) and (root==dep or depPath(w,root,dep)))

关联的外部字段　[Resolve](#fResolve) [Search](#fSearch)

从指定模块沿生效的依赖边遍历，遵守可见性和版本选择。只对当前查询的仓库集合展开。

在每个目标内按需展开，反复跨库查询时可缓存可见集合。

<a id="q2"></a>

### 02　名称、类型与使用点

一个位置指向哪个声明，类型是什么，谁引用它？

[Lean · plans 1](TriAI/Queries.lean) 　R10 的逆关系给出已确认绑定的使用点。 这是本类问题的一个子查询。

[V 版本选择](#aV) [S 源内容](#aS) [E 构建选择](#aE) [L 解释规则](#aL)

在有效范围提取作用域、声明、引用、成员与类型约束。跨文件查找和类型求解共同收敛。

> Solutions = Solveᴸ(Scope, names, types, visibility)<br>
> Uses(d) = { r | Bind(r) = d }

语言允许的完整解先投影到该引用，所有可行解一致且非空才确认唯一。多个解保留歧义，未搜索完单列。反向使用点由同一绑定表转置即可。空解与查询超时必须分开。

> **研究依据** [A Theory of Name Resolution ↗](https://tudelft-cs4200-2020.github.io/publications/2015/NeronTVW15.pdf#page=19) 　Néron 等，2015 · §2.2–2.3、§5 图 18<br>将引用、声明和作用域分开。解析算法在直接、导入和外层环境之间处理遮蔽，论文明确指出其优先规则有适用范围。 **TriAI 取舍** 保留路径类别与语言规则，不能把某一种查找优先级套用到所有语言。<br>
><br>
><br>
><br>
> **研究依据** [Scopes as Types ↗](https://eelcovisser.org/publications/2018/AntwerpenPRV18.pdf#page=17) 　van Antwerpen 等，2018 · §2.5 图 11<br>不同泛型实例可以共享成员声明，访问时再应用各自的类型替换。 **TriAI 取舍** 记录使用点的替换环境。只保留声明目标会丢失实际类型。

**文档如何参与** 对注释、章节链接、API 限定名和示例分别建立引用。文档定位复用源码的文件与范围，引用解析复用语言作用域。反查时分列实际使用点、文档提及和示例，避免把三者一起计入调用量。

<a id="rel56"></a>

#### 文档关联　R56　片段 → 引用或提及 → 声明与其他文档

**Lean 已验证** [R56_correct 与 R56_reads](TriAI/E2EF.lean) 　文档版本适用时，解析代码名或唯一章节锚点。

充分输入表（另需相同活动域）　buildPath · byteSize · callArity · completeRanges · completeScope · docRange · expects · exported · fileIn · formalArity · lexical · linkToken · memberOf · optionAt · parameterType · rangeAt · rangeAtDoc · releaseNo · requiresFlag · scopeFile · scopeLink · sectionAnchor · spelling · targetUnit · textRef · validTarget

> R56 snap frag target ⇔ ex(doc,ref,rangeAtDoc(frag,doc) and R55(doc,snap,1) and textRef(frag,ref) and (R10(snap,ref,target) or ex(anchor,linkToken(ref,anchor) and sectionAnchor(doc,anchor,target) and not ex(other,sectionAnchor(doc,anchor,other) and not other==target))))

关联的外部字段　[File](#fFile) [Span](#fSpan) [Policy](#fPolicy) [Search](#fSearch)

> Mentions(f,e) ⇔ ∃r ∈ Refs(f). Resolve(r, Context(f)) = {e} ∧ Complete(r)

从标题、链接、限定名、注释归属和片段内的引用提取 r。文档内链接解析到对应版本的章节。代码引用复用 R09、R10。重载或导入上下文缺失时列候选。纯文本相似只能推荐，禁止把未明确引用的名称当作唯一绑定。

**缓存与维护** 缓存片段的解析范围和候选，包括空结果。链接目标、重导出、限定名或同名重载变化均触发重验。

> **R56 研究依据** [Antoniol 等 · Information Retrieval Models for Recovering Traceability Links between Code and Documentation](https://www.sdml.cs.kent.edu/library/Antoniol00b.pdf#page=1) ，摘要与引言。研究比较向量空间和概率模型对相关文档排序。TriAI 用它召回可能遗漏的关联，排名不赋予绑定资格。

<a id="rel7"></a>

#### 可从 S 按 L 提取　R07　作用域 → 包含 → 声明或引用

**Lean 已验证** [R07_correct 与 R07_reads](TriAI/E2EA.lean) 　在生效文件内按词法所属和声明、引用角色选择。

充分输入表（另需相同活动域）　buildPath · byteSize · fileIn · lexical · memberOf · optionAt · rangeAt · requiresFlag · targetUnit · validTarget

> R07 t scope occ ⇔ ex(file,role,R05(t,file) and R04(file,occ) and lexical(occ,scope,role) and (role==0 or role==1))

关联的外部字段　[File](#fFile) [Policy](#fPolicy)

记录所属范围、名称空间、名称、可见性、声明顺序和位置。一个声明可对应任意多个引用，引用在绑定前独立存在。

固定文本、位置与语言规则后可以再提取。重复解析成本高时可物化，删除索引不丢失原始信息。

<a id="rel8"></a>

#### 可从 S 按 L 提取　R08　作用域 → 父级或显式导入 → 作用域描述

**Lean 已验证** [R08_correct 与 R08_reads](TriAI/E2EA.lean) 　区分父级和导入；受限语言模型只允许这两类边。

充分输入表（另需相同活动域）　buildPath · memberOf · optionAt · requiresFlag · scopeFile · scopeLink · targetUnit · validTarget

> R08 t scope outer ⇔ ex(file,kind,scopeFile(scope,file) and R05(t,file) and scopeLink(scope,kind,outer) and (kind==0 or kind==1))

关联的外部字段　[File](#fFile) [Policy](#fPolicy) [Search](#fSearch)

保存词法父级、导入路径、通配、别名、重导出和限定符。导入文本与它最终指向的模块分开。

固定文本、位置与语言规则后可以再提取。重复解析成本高时可物化，删除索引不丢失原始信息。

<a id="rel9"></a>

#### 可重算 · 公式与代价　R09　引用 → 候选 → 声明集合

**Lean 已验证** [R09_correct 与 R09_reads](TriAI/E2EA.lean) 　按词法与导入图的可达偏序排除更远声明，并列保留。语言特有导入优先级不在片段内。

充分输入表（另需相同活动域）　buildPath · byteSize · exported · fileIn · lexical · memberOf · optionAt · rangeAt · requiresFlag · scopeFile · scopeLink · spelling · targetUnit · validTarget

> R09 t ref decl ⇔ rawName(t,ref,decl) and not ex(other,rawName(t,ref,other) and nearer(t,ref,other,decl))

关联的外部字段　[Search](#fSearch) [Policy](#fPolicy)

按可见路径、遮蔽和优先级收集候选。登记查过的名称和范围，即使返回空集。区分确实未找到与外部库未覆盖。

关系输入　[R07](#rel7) [R08](#rel8) [R05](#rel5)

> Cand(r) = { d ∣ ∃ p : scope(r) ↝ d，Legal(p,r) ∧ Visible(d,r) ∧ ¬Shadowed(p,r) }

从引用 r 的作用域沿父级、导入和别名找同名、同命名空间的声明 d。剔除不合法路径与被遮蔽的候选，保留并列重载。遮蔽按该语言对路径的优先规则判定。

**还需要什么** 成员访问还需 R17 的接收者类型和 R15 的继承环境。作用域仍可能增加声明时返回未决，区分完整空集。

**缓存取舍** 同作用域内大量引用共享查找路径。可复用到导入边界的片段。名称、可见性、导入或空集所依赖的范围变化时复核。

> [A Theory of Name Resolution](https://tudelft-cs4200-2020.github.io/publications/2015/NeronTVW15.pdf#page=19)  · §2.2–2.3、§5 图 18　可见环境由声明、导入与外层作用域按遮蔽规则组合。<br>
><br>
><br>
><br>
> [Stack Graphs: Name Resolution at Scale](https://arxiv.org/pdf/2211.01224#page=9)  · §4 图 6　部分路径携带可拼接的前置、后置条件。

<a id="rel10"></a>

#### 可重算 · 公式与代价　R10　引用 → 绑定 → 声明

**Lean 已验证** [R10_correct 与 R10_reads](TriAI/E2EA.lean) 　在已封闭查找范围内只确认唯一适用候选。未覆盖隐式转换排名。

充分输入表（另需相同活动域）　buildPath · byteSize · callArity · completeScope · expects · exported · fileIn · formalArity · lexical · memberOf · optionAt · parameterType · rangeAt · requiresFlag · scopeFile · scopeLink · spelling · targetUnit · validTarget

> R10 t ref decl ⇔ completeScope(t,ref) and viable(t,ref,decl) and not ex(other,viable(t,ref,other) and not other==decl)

关联的外部字段　[Resolve](#fResolve) [Policy](#fPolicy)

根据语言规则、实参类型和泛型约束筛选。唯一、歧义、未解析、动态未知分别记录。保存候选被淘汰的理由。

关系输入　[R13](#rel13) [R09](#rel9)

> Best(r) = Max<sub>≻</sub>{ d ∈ Cand(r) ∣ Applicable(d,r) }<br>
> Bind(r) = d　若 Best(r) = {d} 且相关搜索已完备

在候选集中检验可用性，再按语言定义的优先关系 ≻ 取所有未被更优解压过的候选。一个最优声明才产生唯一绑定。多个互不优于对方的最优解保留歧义。普通名称可省去参数检查。

**还需要什么** 重载调用另读 R14、R21 和 R17，并使用转换及泛型约束规则。类型未解时应延迟或联合求解，不能按遍历先后选一个。

**缓存取舍** 每次跳转、反查、重命名和调用分析都会重用绑定。候选发生变化先重判优先级。胜者未变时只更新候选解释与读取依赖。

> [A Theory of Name Resolution](https://tudelft-cs4200-2020.github.io/publications/2015/NeronTVW15.pdf#page=19)  · §5 图 18　解析结果为声明集合，遮蔽影响可见性。这里的重载择优需另用语言规则。<br>
><br>
><br>
><br>
> [A Constraint Language for Static Semantic Analysis Based on Scope Graphs](https://tudelft-cs4200-2020.github.io/publications/2016/AntwerpenNTVW16.pdf#page=5)  · §2.4 图 4　字段绑定可以依赖接收者类型。

<a id="rel11"></a>

#### 查询与维护　R11　声明 → 所有使用点

**Lean 已验证** [R11_correct 与 R11_reads](TriAI/E2EA.lean) 　交换查询参数反查确认使用点。

充分输入表（另需相同活动域）　buildPath · byteSize · callArity · completeScope · expects · exported · fileIn · formalArity · lexical · memberOf · optionAt · parameterType · rangeAt · requiresFlag · scopeFile · scopeLink · spelling · targetUnit · validTarget

> R11 t decl ref ⇔ R10(t,ref,decl)

关联的外部字段　[Policy](#fPolicy)

从绑定关系反向查询，按读、写、类型引用与调用分组。候选引用单列，不能混入确定引用。

只需反向索引。保留绑定与引用角色即可恢复。

<a id="rel12"></a>

#### 可从 S 按 L 提取　R12　类型 → 声明 → 成员

**Lean 已验证** [R12_correct 与 R12_reads](TriAI/E2EA.lean) 　由类型体作用域定位成员。

充分输入表（另需相同活动域）　bodyScope · buildPath · byteSize · fileIn · lexical · memberOf · optionAt · rangeAt · requiresFlag · targetUnit · validTarget

> R12 t owner decl ⇔ ex(scope,bodyScope(owner,scope) and R07(t,scope,decl) and lexical(decl,scope,0))

关联的外部字段　[File](#fFile) [Policy](#fPolicy)

保存字段、方法、属性、枚举成员、扩展与签名。区分声明位置和逻辑成员，允许多个声明片段贡献同一类型。

固定文本、位置与语言规则后可以再提取。重复解析成本高时可物化，删除索引不丢失原始信息。

<a id="rel13"></a>

#### 可从 S 按 L 提取　R13　声明 → 写明 → 类型表达式

**Lean 已验证** [R13_correct 与 R13_reads](TriAI/E2EA.lean) 　子节点角色 2 表示显式类型注记。

充分输入表（另需相同活动域）　buildPath · byteSize · fileIn · lexical · memberOf · optionAt · rangeAt · requiresFlag · syntaxChild · targetUnit · validTarget

> R13 t decl expr ⇔ ex(scope,R07(t,scope,decl) and lexical(decl,scope,0) and syntaxChild(decl,2,expr))

关联的外部字段　[File](#fFile) [Policy](#fPolicy)

保存继承、实现、别名、泛型上下界、参数和返回类型的原文结构。目标类型仍需按作用域绑定。

固定文本、位置与语言规则后可以再提取。重复解析成本高时可物化，删除索引不丢失原始信息。

<a id="rel15"></a>

#### 可重算 · 公式与代价　R15　类型 → 直接子类型或实现 → 类型

**Lean 已验证** [R15_correct 与 R15_reads](TriAI/E2EA.lean) 　取显式基类头绑定与泛型实参。合法性片段为类型且非封闭。

充分输入表（另需相同活动域）　baseClause · buildPath · byteSize · callArity · completeScope · expects · exported · fileIn · formalArity · headToken · lexical · memberOf · optionAt · parameterType · rangeAt · requiresFlag · scopeFile · scopeLink · sealedType · spelling · targetUnit · typeArgs · typeDecl · validTarget

> R15 t owner parent subst ⇔ ex(expr,ref,baseClause(owner,expr) and headToken(expr,ref) and R10(t,ref,parent) and typeArgs(expr,subst) and typeDecl(parent) and not sealedType(parent))

关联的外部字段　[File](#fFile) [Policy](#fPolicy)

解析继承目标并替换类型参数。方法覆盖需核对签名、可见性与语言规则，同名不足以证明覆盖。

关系输入　[R12](#rel12) [R13](#rel13) [R10](#rel10)

> Direct(T,U[θ]) ⇐ BaseExpr(T,b) ∧ Bind(head(b)) = U ∧ θ = Args(b) ∧ LegalBase(T,U,θ)

读类型 T 的直接基类或接口表达式 b，将名称绑定到 U，把实参映射到 U 的类型参数，校验约束，再区分继承和实现。这里只求显式直接边，不求传递闭包。

**还需要什么** 需要类型参数表、基类合法性规则和依赖类型的可见声明。结构化子类型、隐式实现与条件一致性需额外规则，不能从缺少声明推出不存在。

**缓存取舍** 子类型检查、成员查找、覆盖判定和派发都反复访问直接邻居。基类签名、条件或类型实参变化时重建相邻边，避免长期展开全部祖先对。

> [Scopes as Types](https://eelcovisser.org/publications/2018/AntwerpenPRV18.pdf#page=13)  · §2 图 9、图 11　用作用域表达继承与实例化。<br>
><br>
><br>
><br>
> [Optimization of Object-Oriented Programs Using Static Class Hierarchy Analysis](https://projectsweb.cs.washington.edu/research/projects/cecil/pubs/hierarchy.html)  · 作者页摘要　完整的继承关系有助于改进静态类型信息。

<a id="rel16"></a>

#### 可重算 · 公式与代价　R16　成员访问 → 类型替换 → 成员类型

**Lean 已验证** [R16_correct 与 R16_reads](TriAI/E2EB.lean) 　直接成员与单层类型参数代换。解析接收者、声明及参数位置，不假设成员结果类型已知。

充分输入表（另需相同活动域）　bodyScope · buildPath · byteSize · callArity · completeScope · expects · exported · fileIn · formalArity · instanceArg · lexical · literalType · memberOf · memberUse · optionAt · parameterType · rangeAt · renderedType · requiresFlag · sameType · scopeFile · scopeLink · spelling · syntaxChild · targetUnit · typeDecl · typeParameter · typeVariable · validTarget

> R16 t access typ ⇔ ex(receiver,owner,decl,n,raw,ref,memberUse(access,receiver,ref) and R17(t,receiver,owner) and R12(t,owner,decl) and R10(t,ref,decl) and R13(t,decl,raw) and renderedType(raw,n) and ((not ex(i,typeParameter(owner,n,i)) and n==typ) or ex(i,typeParameter(owner,n,i) and instanceArg(receiver,i,typ))))

关联的外部字段　[Policy](#fPolicy)

从接收者的实例化环境取得类型形参到实参的映射，再作用于声明类型。不同访问可以绑定同一成员却得到不同结果。

关系输入　[R12](#rel12) [R13](#rel13) [R10](#rel10) [R15](#rel15) [R17](#rel17)

> Type(e.m) = { θ<sub>p</sub>(DeclaredType(d)) ∣ T ∈ Types(e)，(p,d) ∈ Lookup(T,m) }

按接收者 e 的可能类型 T 查找成员 m。对每条合法继承路径 p，将实参沿途代入父类型，再应用于成员声明 d 的类型。返回使用处的类型及对应替换，保留同一声明的不同实例。

**还需要什么** 需要接收者的实例化类型、继承路径、类型变量的绑定范围及避免变量捕获的代换规则。递归依赖的 R17 只读取当前已知约束。

**缓存取舍** 同一实例上的多次成员访问可共享代换。按声明、接收者实例与路径环境复用。只用成员名会混用不同实例。

> [Scopes as Types](https://eelcovisser.org/publications/2018/AntwerpenPRV18.pdf#page=17)  · §2.5 图 11　泛型实例共享类作用域，在成员访问时应用延迟替换。

<a id="rel17"></a>

#### 可重算 · 公式与代价　R17　表达式 → 推断类型 → 类型集合

**Lean 已验证** [R17_correct 与 R17_reads](TriAI/E2EB.lean) 　有限类型域中存在满足显式类型、等式与字面量限制的联合赋值。类型变量编号与实体对齐。

充分输入表（另需相同活动域）　buildPath · byteSize · fileIn · lexical · literalType · memberOf · optionAt · rangeAt · renderedType · requiresFlag · sameType · syntaxChild · targetUnit · typeDecl · typeVariable · validTarget

> R17 t expr typ ⇔ typed(t,expr,typ)

关联的外部字段　[Policy](#fPolicy)

按已知约束求解。保存推断依据、外部类型缺口及精度范围，避免把缺失信息当成空集合。

关系输入　[R13](#rel13) [R20](#rel20) [R09](#rel9)

> Types(e) = { θ(τ<sub>e</sub>) ∣ θ ∈ Solutions(Constraints(e,Γ)) }

给表达式分配类型变量 τ，收集作用域环境 Γ 下的声明、运算、参数和期望类型约束，求满足约束的替换 θ，再投影到 e。式子定义结果含义。无限解集用符号约束表示，无需求枚举。

**还需要什么** 需要表达式的子结构、字面量、运算符与语言类型规则。涉及成员和重载时联合 R10、R15、R16、R21 求解。无解、待解和分析不支持须分开。

**缓存取舍** 同一表达式的类型同时服务重载、补全、引用与调用。复用局部约束解和未决条件。约束分量或外部类型结果变化才重新求解。

> [A Constraint Language for Static Semantic Analysis Based on Scope Graphs](https://tudelft-cs4200-2020.github.io/publications/2016/AntwerpenNTVW16.pdf#page=5)  · §2.4 图 4、§4.5 引理 4　名称与类型约束可相互依赖，成功求解的正确性有形式条件。<br>
><br>
><br>
><br>
> [Scopes as Types](https://eelcovisser.org/publications/2018/AntwerpenPRV18.pdf)  · §4.3–4.4　作用域未完备时过早解析可能产生错误结果。

<a id="q3"></a>

### 03　可能调用与值影响

从 API 出发可能经过哪些调用，哪些值、条件和效应相关？

[Lean · plans 2](TriAI/Queries.lean) 　R14 与 R18 连接得到直接调用。directCall 证明每条边都对应一个调用点见证。 这是本类问题的一个子查询。

[V 版本选择](#aV) [S 源内容](#aS) [E 构建选择](#aE) [L 解释规则](#aL)

限定为语言内静态模型，外部过程止于带标记的边界。用调用点连接目标、实形参与返回，沿控制和数据依赖追溯。

> Call(f,g) ⇔ ∃c. Owner(c,f) ∧ g ∈ Targets(c)<br>
> Slice(x) = Reach<sub>valid</sub>(x, Data ∪ Control ∪ Pass ∪ Return)

两个调用点可以共享被调函数。进入点 a 后从 b 返回会制造假依赖，因此摘要复用须匹配调用上下文。有限域上的单调传递从空集迭代，每次只加入有规则支持的事实，稳定时包含全部有限推导。此证明仅对所选抽象成立。

> **研究依据** [The Program Dependence Graph and Its Use in Optimization ↗](https://www.csa.iisc.ac.in/~raghavan/CleanedPav2011/ferrante-pdg-1987.pdf#page=5) 　Ferrante、Ottenstein & Warren，1987 · §3.1 定义 2–3<br>控制依赖需要后支配条件。从两个分支都必经的汇合点可见，图上可达并不等于执行受该条件控制。 **TriAI 取舍** 记录控制依赖的分支极性，并把控制流后继与数据来源分开。<br>
><br>
><br>
><br>
> **研究依据** [Interprocedural Slicing Using Dependence Graphs ↗](https://research.cs.wisc.edu/wpis/papers/toplas90.pdf#page=13) 　Horwitz、Reps & Binkley，1990 · §3.2 图 4 后的反例、§4.1 图 9<br>普通路径可以由一个调用点进入共享过程，却从另一个调用点返回。文中用跨过程摘要和受限遍历避免这类错误。 **TriAI 取舍** 调用点级的输入与输出配对是跨过程值流查询的必要条件。<br>
><br>
><br>
><br>
> **研究依据** [A Framework for Call Graph Construction Algorithms ↗](https://projectsweb.cs.washington.edu/research/projects/cecil/pubs/cgc-toplas.pdf#page=15) 　Grove & Chambers，2001 · §4.2、§11 图 19–23<br>上下文选择策略会改变分析实例和调用图精度。论文对比的是 Cecil、Java 的编译收益和建图代价。 **TriAI 取舍** 记录接收者和上下文，避免把同一函数的不同分析实例混为一个。实验无法预测知识检索延迟。

**文档如何参与** 同一套分析规则也处理可解析的示例。文档里声称的调用顺序可以和静态路径逐段对照。设计要求、示例路径和程序可能路径分别标明来源。

<a id="rel57"></a>

#### 文档关联　R57　示例 → 展示用法 → 调用点与值流

**Lean 已验证** [R57_correct 与 R57_reads](TriAI/E2EF.lean) 　以示例上下文中登记的嵌入片段为范围，求可能使用的目标。示例文件须作为独立虚拟输入。

充分输入表（另需相同活动域）　baseClause · bodyScope · buildPath · byteSize · callArity · calleeName · completeRanges · completeScope · concrete · docRange · enclosing · exampleSite · expects · exported · fileIn · formalArity · headToken · lexical · literalType · memberOf · optionAt · parameterType · rangeAt · rangeAtDoc · receiverAt · releaseNo · renderedType · requiresFlag · sameType · scopeFile · scopeLink · sealedType · slotKey · spelling · staticMethod · syntaxChild · targetUnit · tokenRole · typeArgs · typeDecl · typeVariable · validTarget

> R57 snap frag impl ⇔ ex(site,doc,rangeAtDoc(frag,doc) and R55(doc,snap,1) and exampleSite(frag,site) and R18(snap,site,impl))

关联的外部字段　[File](#fFile) [Option](#fOption) [Resolve](#fResolve) [Policy](#fPolicy)

> ExampleUses(f,e) ⇔ ∃c ∈ Snippet(f). e ∈ Targets(c, Context(f))

代码围栏与内联片段复用 R14、R18、R21 和 R26。语言、版本、依赖和缺失上下文随结果返回。示例中的调用只表明用法，不进入生产调用图。片段不完整时仍能保留原文、候选和缺口。

**缓存与维护** 按示例内容和解析环境共享分析。若真实测试运行了示例，另通过 R39、R40 连接验证报告与运行。

<a id="rel14"></a>

#### 可从 S 按 L 提取　R14　函数体 → 包含 → 调用点

**Lean 已验证** [R14_correct 与 R14_reads](TriAI/E2EA.lean) 　角色 3 表示调用，按最近函数体归属，保留独立调用位置。

充分输入表（另需相同活动域）　buildPath · byteSize · enclosing · fileIn · memberOf · optionAt · rangeAt · requiresFlag · targetUnit · tokenRole · validTarget

> R14 t fn site ⇔ ex(file,R05(t,file) and R04(file,site) and enclosing(site,fn) and tokenRole(site,3))

关联的外部字段　[File](#fFile) [Policy](#fPolicy)

每次调用独立记下接收者、被调表达式、实参顺序、命名参数与调用形式。保留同一函数内的重复调用。

固定文本、位置与语言规则后可以再提取。重复解析成本高时可物化，删除索引不丢失原始信息。

<a id="rel18"></a>

#### 可重算 · 公式与代价　R18　调用点 → 可能派发到 → 实现集合

**Lean 已验证** [R18_correct 与 R18_reads](TriAI/E2EB.lean) 　静态目标直接绑定。动态分派片段按接收者类型与方法槽匹配最近的显式或继承实现，不推测开放世界插件。

充分输入表（另需相同活动域）　baseClause · bodyScope · buildPath · byteSize · callArity · calleeName · completeScope · concrete · enclosing · expects · exported · fileIn · formalArity · headToken · lexical · literalType · memberOf · optionAt · parameterType · rangeAt · receiverAt · renderedType · requiresFlag · sameType · scopeFile · scopeLink · sealedType · slotKey · spelling · staticMethod · syntaxChild · targetUnit · tokenRole · typeArgs · typeDecl · typeVariable · validTarget

> R18 t site impl ⇔ ex(fn,ref,slot,R14(t,fn,site) and calleeName(site,ref) and R10(t,ref,slot) and ((staticMethod(slot) and slot==impl) or ex(receiver,owner,key,receiverAt(site,receiver) and R17(t,receiver,owner) and slotKey(slot,key) and dispatch(t,owner,key,impl))))

关联的外部字段　[Policy](#fPolicy)

先求静态目标，再结合接收者类型、可达实现和派发规则筛选。反射、插件加载及外部实现未覆盖时标为开放集合。

关系输入　[R14](#rel14) [R12](#rel12) [R10](#rel10) [R15](#rel15) [R17](#rel17)

> Targets(c,κ) = ⋃<sub>T∈Receivers(c,κ)</sub> Dispatch(T,slot(c),κ)

先由静态绑定确定方法槽 slot，再对上下文 κ 中各个可能的具体接收者 T 执行覆盖查找，取并集。静态直调直接取已绑定的实现。外部缺口另记未知目标。

**还需要什么** 接收者集合需层次闭包或指向分析，覆盖规则、动态加载与反射模型也不可省。若仅有声明类型，不能当作唯一运行类型。

**缓存取舍** 调用树、反向影响分析、过程摘要都要枚举同一组目标。按上下文与分析精度隔离。增加实现、改变覆盖关系或缩小接收者集合时失效。

> [A Framework for Call Graph Construction Algorithms](https://projectsweb.cs.washington.edu/research/projects/cecil/pubs/cgc-toplas.pdf#page=15)  · §4.2、§11 图 19　上下文策略改变调用图的精度和代价。<br>
><br>
><br>
><br>
> [Understanding and Analyzing Java Reflection](https://arxiv.org/pdf/1706.04567.pdf)  · 摘要　静态未知的反射信息可能造成遗漏。

<a id="rel19"></a>

#### 查询与维护　R19　函数 → 直接或间接调用 → 函数

**Lean 已验证** [R19_correct 与 R19_reads](TriAI/E2EB.lean) 　非空调用闭包，递归可返回自身。仅表示抽象可达。

充分输入表（另需相同活动域）　baseClause · bodyScope · buildPath · byteSize · callArity · calleeName · completeScope · concrete · enclosing · expects · exported · fileIn · formalArity · headToken · lexical · literalType · memberOf · optionAt · parameterType · rangeAt · receiverAt · renderedType · requiresFlag · sameType · scopeFile · scopeLink · sealedType · slotKey · spelling · staticMethod · syntaxChild · targetUnit · tokenRole · typeArgs · typeDecl · typeVariable · validTarget

> R19 t caller callee ⇔ callPath(t,caller,callee)

关联的外部字段　[Policy](#fPolicy)

把调用点按所属函数投影成直接调用图，再按深度求可达路径。保留原调用点用于解释。路径可达无法证明实际执行。

只需调用点归属与目标。投影可能丢失重数，追溯时回到调用点。

<a id="rel20"></a>

#### 可从 S 按 L 提取　R20　操作 → 具有 → 语法角色

**Lean 已验证** [R20_correct 与 R20_reads](TriAI/E2EB.lean) 　由操作位置和语法角色提取。

充分输入表（另需相同活动域）　buildPath · byteSize · fileIn · memberOf · optionAt · rangeAt · requiresFlag · targetUnit · tokenRole · validTarget

> R20 t op role ⇔ ex(file,R04(file,op) and R05(t,file) and tokenRole(op,role))

关联的外部字段　[File](#fFile) [Policy](#fPolicy)

保存赋值左右侧、取址、解引用、分支、调用、抛出、捕获和返回的定位信息。局部语法细节可以从固定源码重新提取。

固定文本、位置与语言规则后可以再提取。重复解析成本高时可物化，删除索引不丢失原始信息。

<a id="rel21"></a>

#### 可从 S 按 L 提取　R21　调用点 → 携带 → 实参

**Lean 已验证** [R21_correct 与 R21_reads](TriAI/E2EB.lean) 　按调用子节点位置与实参角色恢复次序。

充分输入表（另需相同活动域）　buildPath · byteSize · childAt · enclosing · fileIn · memberOf · optionAt · rangeAt · requiresFlag · syntaxChild · targetUnit · tokenRole · validTarget

> R21 t site i arg ⇔ ex(fn,R14(t,fn,site) and childAt(site,i,arg) and syntaxChild(site,4,arg))

关联的外部字段　[File](#fFile) [Policy](#fPolicy)

保留参数顺序、名称、展开与默认参数声明。形参和返回位置属于被调用声明。跨过程匹配前两侧独立。

固定文本、位置与语言规则后可以再提取。重复解析成本高时可物化，删除索引不丢失原始信息。

<a id="rel22"></a>

#### 可重算 · 公式与代价　R22　操作 → 后继 → 操作

**Lean 已验证** [R22_correct 与 R22_reads](TriAI/E2EB.lean) 　由语句次序、可落下角色、分支、跳转标签及异常处理表构造后继。

充分输入表（另需相同活动域）　adjacentStmt · branchArm · buildPath · byteSize · fallsThrough · fileIn · handler · jumpTo · labelDef · memberOf · optionAt · raises · rangeAt · requiresFlag · targetUnit · tokenRole · validTarget

> R22 t x y ⇔ ex(kind,R20(t,x,kind) and ((fallsThrough(kind) and adjacentStmt(x,y)) or branchArm(x,y) or ex(label,jumpTo(x,label) and labelDef(label,y)) or ex(err,raises(x,err) and handler(x,err,y))))

关联的外部字段　[Policy](#fPolicy)

由语言的跳转、短路、异常与清理规则求得直接控制流，记录分支极性。单纯源码先后不足以确定后继。

关系输入　[R04](#rel4) [R14](#rel14) [R20](#rel20) [R05](#rel5)

> Succ(n) = Normal(n) ∪ Branch(n) ∪ Jump(n) ∪ Exceptional(n)

对生效函数构造入口、正常和异常出口。按语法结构接顺序与分支，再按跳转、短路和异常规则修正。四项均指修正后的合法下一步。无条件跳转不保留顺序落下边，清理块必须先经过。

**还需要什么** 源码位置和角色标签不能还原全部嵌套。还需语句层次、求值顺序、标签、捕获与清理范围，以及外部调用可能抛出的异常。

**缓存取舍** 到达定义、后支配、不可达检查都共享控制流。以函数为单位复用。出口、跳转、异常摘要改变才需重连相关路径。

> [Modeling and Discovering Vulnerabilities with Code Property Graphs](https://fabianyamaguchi.com/files/2014-ieeesp.pdf#page=2)  · §II-B、§IV-B　先按结构化语句构图，再处理非结构化跳转。异常与清理由具体语言补充。

<a id="rel23"></a>

#### 可重算 · 公式与代价　R23　条件 → 控制依赖 → 操作

**Lean 已验证** [R23_correct 与 R23_reads](TriAI/E2EB.lean) 　后继被目标后支配，条件自身不被目标严格后支配。假定出口唯一。

充分输入表（另需相同活动域）　adjacentStmt · branchArm · buildPath · byteSize · exitOf · fallsThrough · fileIn · handler · jumpTo · labelDef · memberOf · optionAt · raises · rangeAt · requiresFlag · targetUnit · tokenRole · validTarget

> R23 t cond op ⇔ ex(succ,R22(t,cond,succ) and postDom(t,succ,op) and (cond==op or not postDom(t,cond,op)))

关联的外部字段　[Policy](#fPolicy)

根据控制流和后支配关系求出哪些操作的执行取决于该分支。区分条件控制与值传递。

关系输入　[R22](#rel22)

> CD(x,y) ⇔ ∃ s ∈ Succ(x) : y ∈ PD(s) ∧ y ∉ StrictPD(x)

在有统一出口且各节点能到达出口的控制流图中，PD(s) 含 s 自身及所有从 s 到出口都必经的节点。StrictPD(x) 去掉 x 自身。沿某个后继必经 y，而 y 并非 x 的严格后支配点时，记录 x 控制 y 及对应分支。允许循环自依赖。

**还需要什么** 需要统一的出口和不可终止路径约定。异常退出、无限循环若未建模，不能直接沿用上述等价式。

**缓存取舍** 同一分支可能控制许多操作。复用后支配树与直接控制边可以服务大量切片。控制流不变时，单纯改常量通常只更新条件内容。

> [The Program Dependence Graph and Its Use in Optimization](https://www.csa.iisc.ac.in/~raghavan/CleanedPav2011/ferrante-pdg-1987.pdf#page=5)  · §3.1 定义 2–3　原文用路径与后支配定义控制依赖。此处换用含自身的 PD 与严格后支配区分。

<a id="rel24"></a>

#### 可重算 · 公式与代价　R24　操作 → 读或写 → 存储位置

**Lean 已验证** [R24_correct 与 R24_reads](TriAI/E2EB.lean) 　按分配点、变量拷贝闭包及字段求可能读写。0 读，1 写。未建模任意堆加载。

充分输入表（另需相同活动域）　allocation · assignVar · buildPath · byteSize · fileIn · memberOf · operand · optionAt · rangeAt · requiresFlag · targetUnit · tokenRole · validTarget

> R24 t op mode obj field ⇔ ex(v,origin,k,R20(t,op,k) and operand(op,mode,v,field) and allocation(origin,obj) and (v==origin or copyPath(t,origin,v)))

关联的外部字段　[Policy](#fPolicy)

从访问形式与名称绑定求目标。间接访问按可能别名扩展，区分一定写入和可能写入。未知对象单独表示。

关系输入　[R20](#rel20) [R12](#rel12) [R10](#rel10) [R17](#rel17)

> Loc(x.f,κ) = { (o,f) ∣ o ∈ Pt(x,κ) }<br>
> MayRead(n) = ⋃<sub>e∈ReadExpr(n)</sub> Loc(e,κ)

直接变量用其绑定位置。对字段访问，把接收者可能指向的每个抽象对象 o 与字段 f 配对。对读取表达式取并得到可能读集，对写入同理。复合赋值两者都算。

**还需要什么** 还需分配点、赋值传递、字段访问结构与指向集合 Pt。过程调用要引入 R27 的效应摘要。可能写不等于一定覆盖，抽象对象也可能代表多个具体对象。

**缓存取舍** 别名传播的代价由读写、到达定义和效应分析共同承担。按上下文与堆抽象复用，指向集或外部效应改变时重新映射。

> [Precise Complexity Guarantees for Pointer Analysis via Datalog with Extensions](https://www3.cs.stonybrook.edu/~liu/papers/PointerAnal-TPLP16.pdf#page=6)  · 图 1，规则 R1–R4　从分配、赋值、加载和存储事实推导变量与字段的指向关系。

<a id="rel25"></a>

#### 可重算 · 公式与代价　R25　定义点 → 值可到达 → 使用点

**Lean 已验证** [R25_correct 与 R25_reads](TriAI/E2EB.lean) 　源写入后的第一步不杀自身；后续路径不越过确定覆盖。使用发生在目标覆盖前。

充分输入表（另需相同活动域）　adjacentStmt · allocation · assignVar · branchArm · buildPath · byteSize · fallsThrough · fileIn · handler · jumpTo · labelDef · memberOf · operand · optionAt · raises · rangeAt · requiresFlag · singletonObject · targetUnit · tokenRole · unconditional · validTarget

> R25 t source use obj field ⇔ R24(t,source,1,obj,field) and R24(t,use,0,obj,field) and ex(nextId,R22(t,source,nextId) and (nextId==use or livePath(t,obj,field,nextId,use)))

关联的外部字段　[Policy](#fPolicy)

要求存在未被确定覆盖的可行候选路径，并匹配相同位置。遇到可能别名，保留多个来源并注明近似性。

关系输入　[R22](#rel22) [R24](#rel24)

> IN(n) = ⋃<sub>p∈Pred(n)</sub> OUT(p)<br>
> OUT(n) = GEN(n) ∪ (IN(n) ∖ KILL(n))

入口放入参数与外部初始定义。每个点合并前驱结果，删除本次一定覆盖的旧定义，再加入新定义。循环反复更新到最小稳定解。读点 u 与 IN(u) 中可能指向同一位置的定义相连。

**还需要什么** GEN 与 KILL 需要按位置区分。可能别名只能弱更新，不能删掉所有旧来源。控制流可达是保守近似，未证明具体输入能沿该路径执行。

**缓存取舍** 反复追踪值的来源都需同一不动点。优先缓存定义到使用的边和块边界集。函数过大时可重算块内细节。控制流、别名或确定覆盖改变时复核。

> [The Program Dependence Graph and Its Use in Optimization](https://www.csa.iisc.ac.in/~raghavan/CleanedPav2011/ferrante-pdg-1987.pdf#page=7)  · §3.2　数据依赖涉及到达定义与别名、副作用。<br>
><br>
><br>
><br>
> [Imperial College · Reaching Definitions（讲义）](https://www.doc.ic.ac.uk/~phjk/Compilers/Lectures/pdfs/Ch7-part1-ReachingDefinitions.pdf#page=7)  · 讲义第 7 页　给出经典到达定义的前驱并集和 GEN/KILL 方程。此处扩展到可能别名。

<a id="rel26"></a>

#### 可重算 · 公式与代价　R26　实参 → 传入 → 形参

**Lean 已验证** [R26_correct 与 R26_reads](TriAI/E2EB.lean) 　按相同目标与位置连接实参、形参。命名与默认实参需先展开。

充分输入表（另需相同活动域）　baseClause · bodyScope · buildPath · byteSize · callArity · calleeName · childAt · completeScope · concrete · enclosing · expects · exported · fileIn · formalArity · formalAt · headToken · lexical · literalType · memberOf · optionAt · parameterType · rangeAt · receiverAt · renderedType · requiresFlag · sameType · scopeFile · scopeLink · sealedType · slotKey · spelling · staticMethod · syntaxChild · targetUnit · tokenRole · typeArgs · typeDecl · typeVariable · validTarget

> R26 t site arg method param ⇔ ex(i,R18(t,site,method) and R21(t,site,i,arg) and formalAt(method,i,param))

关联的外部字段　[Policy](#fPolicy)

按具体调用点、候选实现、参数映射和隐式接收者关联。返回值连接同一调用点的结果，异常连接匹配的处理出口。

关系输入　[R14](#rel14) [R21](#rel21) [R13](#rel13) [R10](#rel10) [R18](#rel18)

> Pass(c,a,m,p) ⇔ m ∈ Targets(c) ∧ (a,p) ∈ Match<sub>L</sub>(Args(c),Params(m))

对调用点 c 的每个目标 m，按语言 L 的位置、名称与接收者规则，将实参 a 配给形参 p。默认值记录为独立来源，变长与展开参数保留分组。返回值只接回同一调用点。

**还需要什么** 需要正式参数顺序、参数模式、隐式接收者和展开规则。展开长度未知时保留候选映射。对按引用传参，还要结合 R24 的别名信息。

**缓存取舍** 跨过程切片、参数追踪与契约检查共用映射。按调用点和签名缓存，函数体局部变化且派发和参数规则未变时仍可复用。

> [Interprocedural Slicing Using Dependence Graphs](https://research.cs.wisc.edu/wpis/papers/toplas90.pdf#page=10)  · PDF 第 10–11 页　以实际输入、形式输入、形式输出和实际输出节点连接调用边界。

<a id="rel27"></a>

#### 可重算 · 公式与代价　R27　过程输入 → 影响摘要 → 输出或效应

**Lean 已验证** [R27_correct 与 R27_reads](TriAI/E2EC.lean) 　过程输入与输出之间的平衡依赖，允许嵌套、递归与零步。调用和返回按调用点配对。

充分输入表（另需相同活动域）　adjacentStmt · allocation · assignVar · baseClause · bodyScope · branchArm · buildPath · byteSize · callArity · calleeName · childAt · completeScope · concrete · enclosing · exitOf · expects · exported · fallsThrough · fileIn · formalArity · formalAt · handler · headToken · inputOf · jumpTo · labelDef · lexical · literalType · memberOf · operand · operandAt · optionAt · outputOf · parameterType · pureRole · raises · rangeAt · receiverAt · renderedType · requiresFlag · returnSlot · sameType · scopeFile · scopeLink · sealedType · singletonObject · slotKey · spelling · staticMethod · syntaxChild · targetUnit · tokenRole · typeArgs · typeDecl · typeVariable · unconditional · validTarget

> R27 t fn x y ⇔ inputOf(fn,x) and outputOf(fn,y) and balanced(t,x,y)

关联的外部字段　[Policy](#fPolicy)

保存参数、返回值、外部写入和异常之间的边界依赖，注明上下文精度。递归过程共同求稳定结果，完整语句路径不常驻。

关系输入　[R18](#rel18) [R23](#rel23) [R24](#rel24) [R25](#rel25) [R26](#rel26)

> S<sub>0</sub> = ∅　　S<sub>i+1</sub> = S<sub>i</sub> ∪ Φ(S<sub>i</sub>)<br>
> Summary(f) = { (a,b) ∣ a ∈ Inputs(f)，b ∈ Outputs(f)，a ↝ b 于稳定解 }

Φ 沿过程内值流与所选控制依赖传播，并通过实参与形参映射套用当前被调摘要。输入含外部读，输出含返回、写入与异常。先把递归组作为整体求解，再把内部路径投影到边界。

**还需要什么** 需要效应边界、调用返回匹配及未知库的保守摘要。R24 与本项在处理调用效应时互相依赖。有限域、单调传播时上述迭代收敛。更丰富的域需另证终止性。

**缓存取舍** 同一被调过程常被许多调用者使用。摘要稳定时内部编辑无需扩散到仅使用摘要的调用者。撤回输入时需重新求受影响分量，单调追加不够。

> [Interprocedural Slicing Using Dependence Graphs](https://research.cs.wisc.edu/wpis/papers/toplas90.pdf#page=20)  · §4.1 图 9　过程摘要让跨过程切片保留调用点约束。<br>
><br>
><br>
><br>
> [Interprocedural Dataflow Analysis via Graph Reachability](https://research.cs.wisc.edu/wpis/papers/diku-tr94-14.pdf#page=13)  · 定理 3.10　有限、分配性数据流模型下可实现路径有严格保证，不能无条件推广。

<a id="rel28"></a>

#### 查询与维护　R28　值或语句 → 前向或后向切片

**Lean 已验证** [R28_correct 与 R28_reads](TriAI/E2EC.lean) 　正反同栈切片。只允许平衡路径，不含任意未返回前缀。

充分输入表（另需相同活动域）　adjacentStmt · allocation · assignVar · baseClause · bodyScope · branchArm · buildPath · byteSize · callArity · calleeName · childAt · completeScope · concrete · enclosing · exitOf · expects · exported · fallsThrough · fileIn · formalArity · formalAt · handler · headToken · jumpTo · labelDef · lexical · literalType · memberOf · operand · operandAt · optionAt · outputOf · parameterType · pureRole · raises · rangeAt · receiverAt · renderedType · requiresFlag · returnSlot · sameType · scopeFile · scopeLink · sealedType · singletonObject · slotKey · spelling · staticMethod · syntaxChild · targetUnit · tokenRole · typeArgs · typeDecl · typeVariable · unconditional · validTarget

> R28 t direction x y ⇔ (direction==0 and balanced(t,x,y)) or (direction==1 and balanced(t,y,x))

关联的外部字段　[Policy](#fPolicy)

沿数据与控制依赖展开，按调用点匹配进入和返回。结果带路径、条件与截断说明，不能把不同调用的入参与返回任意相接。

由依赖边与调用返回匹配求解。缓存热点起点，避免展开全部路径。

<a id="q4"></a>

### 04　跨语言与跨服务连接

外部声明链接到谁，哪些协议操作、字段和接收者可能相接？

[Lean · plans 3](TriAI/Queries.lean) 　反查 R33 取得一个接收端的可能发端。产物选择的独立抽象见 Limits.bridgeIff。 这是本类问题的一个子查询。

[V 版本选择](#aV) [S 源内容](#aS) [E 构建选择](#aE) [L 解释规则](#aL) [B 产物绑定](#aB) [D 部署绑定](#aD)

原生分支把调用约定、导出与已选产物相连。消息分支把生产者、操作、字段与部署实例相连。两条分支各自保留匹配依据。

> Native = Declaration ⋈ ABI ⋈ SelectedExport<br>
> Consumer(k) = πᵣ { (s,r) | MayReach(s,r) ∧ Reads(r, Map(k)) }

连接键要包含产物版本或协议空间。同名同路径只能产生候选。跨分支组合时检查同一部署和全路径条件共同可满足。字段映射不明时保留未解析的消费者，不把匹配失败当作无人使用。

> **研究依据** [PyXray: Practical Cross-Language Call Graph Construction through Object Layout Analysis ↗](https://www.research-collection.ethz.ch/server/api/core/bitstreams/9bd5936e-9e51-4535-aa96-002d2a0c73c3/content#page=4) 　Alexopoulos 等，2026 · §3.2 图 4、§5.1 表 2、§5.5<br>将 Python 限定名、原生符号、二进制三者关联。10 个包中 7 个全面人工核验，3 个部分核验。 **TriAI 取舍** 桥接证据要绑定具体构建。已核验的符号桥不能代表所有端到端运行路径。<br>
><br>
><br>
><br>
> **研究依据** [Message Flow Analysis with Complex Causal Links for Distributed ROS 2 Systems ↗](https://arxiv.org/pdf/2204.10208#page=5) 　Bédard 等，2022 · §IV-A/B、§VI-B 图 11<br>区分运输链与回调内部的因果关联。作者受接口限制，使用主题与时间戳降低冲突概率，未消除冲突。 **TriAI 取舍** 保存匹配方式和冲突候选。传输关联不能替代消费证据。

**文档如何参与** 用领域概念连接不同语言里的同一业务对象。先由定义找到概念，再定位服务、接口和字段，最后查实际桥接。概念关联可以导航，跨界可达性仍由产物与部署决定。

<a id="rel58"></a>

#### 文档关联　R58　领域概念 → 对应 → 代码或协议实体

**Lean 已验证** [R58_correct 与 R58_reads](TriAI/E2EF.lean) 　只返回有效且未遭明确反对的概念映射。相似度不构成证明。

充分输入表（另需相同活动域）　asOf · envelope · mappingRecord

> R58 snap concept obj ⇔ ex(ev,valid,known,asOf(snap,valid,known) and visibleAt(ev,valid,known) and mappingRecord(ev,concept,obj,1) and not ex(denial,visibleAt(denial,valid,known) and mappingRecord(denial,concept,obj,0)))

关联的外部字段　[File](#fFile) [Statement](#fStatement) [Span](#fSpan) [FieldMap](#fFieldMap)

> Candidates(k) = Lex(k) ∪ Semantic(k) ∪ Neighbours(k)<br>
> Confirmed(k,e) ⇐ Accepted(k, mapsTo, e) ∧ Applies(k,e)

从术语表、架构文档与接口规范提取定义。独立命名空间的同名词分别保留。一个概念可横跨多个语言的声明、一个服务及多个字段。明确映射或确认记录才产生已确认对应。映射到同一概念不能推出两个函数互相调用或两个字段可互换。

**缓存与维护** 向量及结构邻居用于召回。术语定义、协议版本或裁定改变时失效。以映射反查 R31–R35 的具体桥接证据。

<a id="rel29"></a>

#### 来源投影 · S D　R29　端点 → 声明使用 → 操作或资源

**Lean 已验证** [R29_correct 与 R29_reads](TriAI/E2EC.lean) 　从端点标注提取生产或消费角色。

充分输入表（另需相同活动域）　annotation · protocolTag

> R29 endpoint op role ⇔ ex(attr,annotation(endpoint,attr) and protocolTag(attr,op,role))

关联的外部字段　[File](#fFile) [Deploy](#fDeploy) [Route](#fRoute) [Resource](#fResource)

保存提供方和消费方角色、命名空间、方向、路由、协议版本及配置来源。区分端点声明、部署绑定与运行实例。

在库内保存可查询的事实与来源锚点，重用已入库的内容对象，关联时带回版本与适用条件。

<a id="rel30"></a>

#### 来源投影 · S C　R30　协议 → 定义 → 字段

**Lean 已验证** [R30_correct 与 R30_reads](TriAI/E2EC.lean) 　按协议记录与字段槽保留稳定字段号。

充分输入表（另需相同活动域）　fieldSlot · recordBody

> R30 proto field number ⇔ ex(group,recordBody(proto,group) and fieldSlot(group,number,field))

关联的外部字段　[File](#fFile)

保存稳定字段号或路径、编码、单位、可选性、默认值和兼容规则。内存协议另记布局、偏移、长度、字节序与对齐。

在库内保存可查询的事实与来源锚点，重用已入库的内容对象，关联时带回版本与适用条件。

<a id="rel31"></a>

#### 可重算 · 公式与代价　R31　外部声明 → 候选链接 → 导出实现

**Lean 已验证** [R31_correct 与 R31_reads](TriAI/E2EC.lean) 　符号、装载产物、约定、参数和返回布局全部相符，且可定位到实现。缺调试映射时不确认源码目标。

充分输入表（另需相同活动域）　debugOrigin · exportSig · foreignSig · loaded

> R31 instId decl impl ⇔ ex(lib,symbol,abi,layout,ret,foreignSig(decl,symbol,abi,layout,ret) and loaded(instId,decl,lib) and exportSig(lib,symbol,abi,layout,ret) and debugOrigin(lib,symbol,impl))

关联的外部字段　[Load](#fLoad) [Export](#fExport) [Origin](#fOrigin)

核对目标库、符号别名、调用约定、平台及 ABI。只匹配名称时保留候选。链接成功与数据布局兼容分别判定。

关系输入　[R01](#rel1) [R02](#rel2) [R13](#rel13) [R14](#rel14)

> Bridge(d) = { (b,s) ∣ b ∈ Loaded(d)，s ∈ Exports(b)，Maps(d,b,s) }

在目标构建可能加载的二进制 b 中枚举导出符号 s。先确定名称、别名或地址映射 Maps，再独立比较调用约定和参数布局。符号已找到但 ABI 不一致时保留风险，不能静默过滤。

**还需要什么** 还需产物标识、导出表、链接映射、装载顺序或经授权采集的对象绑定。源码只能产生候选，不能唯一恢复运行时动态桥。已观测记录可另引 R40。

**缓存取舍** 同一个导出表可供许多外部声明复用。按二进制标识和平台缓存映射，库替换或装载顺序改变后复核，即使调用源码未变。

> [PyXray: Practical Cross-Language Call Graph Construction through Object Layout Analysis](https://www.research-collection.ethz.ch/server/api/core/bitstreams/9bd5936e-9e51-4535-aa96-002d2a0c73c3/content#page=4)  · §3.2 图 4、算法 1–2　PyXray 关联 Python 限定名、原生符号与二进制。通用 ABI 核对属于本文扩展。

<a id="rel32"></a>

#### 可重算 · 公式与代价　R32　调用或处理器 → 对应 → 协议操作

**Lean 已验证** [R32_correct 与 R32_reads](TriAI/E2EC.lean) 　在归一化服务名、方法、路由、版本上做完整匹配。

充分输入表（另需相同活动域）　annotation · descriptor · endpointSpec · protocolTag

> R32 endpoint op role ⇔ R29(endpoint,op,role) and ex(service,verb,path,version,descriptor(op,service,verb,path,version) and endpointSpec(endpoint,service,verb,path,version))

关联的外部字段　[Route](#fRoute) [Deploy](#fDeploy)

RPC 与 HTTP 按服务、方法、路由模板、部署映射及版本协商关联。请求参数、响应字段和错误分支分别映射。

关系输入　[R01](#rel1) [R29](#rel29) [R30](#rel30)

> Ops(e) = { o ∣ Service(e,o) ∧ Method(e,o) ∧ Route(e,o) ∧ Version(e,o) }

端点 e 和协议操作 o 先按服务身份、请求方向分区，再对齐方法、规范化路由模板及可接受版本。式子给出全部已核实匹配。无冲突但信息不足的记录另列候选。RPC 可用服务与操作标识替代路由。

**还需要什么** 需要网关重写、部署别名、协商版本和路由优先级。源码调用还要用 R14 与 R10 定位请求端。动态拼接路径不能按字面判为无匹配。

**缓存取舍** 接口调用者查询和字段迁移都重复匹配端点。按服务与路由前缀复用。同域新增更优路由时要复核旧匹配和空结果。

> [Software Architecture Reconstruction for Microservice Systems using Static Analysis via GraalVM Native Image](https://d-kozak.github.io/assets/pdf/saner24.pdf#page=4)  · PDF 第 4 页，第二阶段　原文使用部分签名将 REST 调用绑定到端点。版本及部署条件是 TriAI 额外要求。

<a id="rel33"></a>

#### 可重算 · 公式与代价　R33　发送端 → 可能到达 → 接收端

**Lean 已验证** [R33_correct 与 R33_reads](TriAI/E2EC.lean) 　同一部署和环境赋值作可满足性见证。资源分支要求同世代、非空半开区间重叠。候选不能当成执行。

充分输入表（另需相同活动域）　accepts · annotation · descriptor · emits · endpointSpec · gateValue · inDeployment · protocolTag · readRegion · regionOwner · route · writeRegion

> R33 sender receiver ctx ⇔ ex(op,deploy,gate,R32(sender,op,0) and R32(receiver,op,1) and emits(sender,ctx) and inDeployment(ctx,deploy) and route(deploy,op,sender,receiver,gate) and gateValue(gate,ctx,1) and accepts(receiver,ctx)) or ex(obj,gen,l,h,p,q,ex(deploy,inDeployment(ctx,deploy)) and writeRegion(sender,obj,gen,l,h,ctx) and regionOwner(ctx,obj,gen) and readRegion(receiver,obj,gen,p,q,ctx) and l<h and p<q and l<q and p<h)

关联的外部字段　[Route](#fRoute) [Deploy](#fDeploy) [Resource](#fResource)

消息按主题、命名空间、订阅条件与格式匹配。文件或共享内存按资源身份与范围匹配。静态匹配只表示可能交互。

关系输入　[R01](#rel1) [R29](#rel29) [R30](#rel30)

> MayReach(s,r) ⇔ SAT(Emit<sub>s</sub> ∧ Route<sub>s,r</sub> ∧ Accept<sub>r</sub>)

询问是否至少存在一组允许的消息与配置，使发送条件、通道路由和订阅过滤同时满足。约束已知且求解完备时用上述判定。区分消息能送达与载荷能被正确解释。

**还需要什么** 需要命名空间、订阅条件和实际路由。协议型消息可读 R32。共享资源另需同一对象与范围重叠。信息不全或求解中断记为未知，实际消费需 R34、R40。

**缓存取舍** 同一主题的拓扑被发布者查询和反向影响分析反复访问。缓存匹配条件与范围，避免逐条事件重复配对。不预存所有消息实例的笛卡尔积。

> [Message Flow Analysis with Complex Causal Links for Distributed ROS 2 Systems](https://arxiv.org/pdf/2204.10208#page=5)  · §IV-A/B　论文区分消息传输和回调内部因果关系。本式是对静态候选的约束抽象。

<a id="rel35"></a>

#### 查询与维护　R35　字段变化 → 潜在消费者集合

**Lean 已验证** [R35_correct 与 R35_reads](TriAI/E2EC.lean) 　按可能连接、实际配置字段映射与读点寻找潜在消费方。

充分输入表（另需相同活动域）　accepts · annotation · descriptor · emits · endpointSpec · fieldMapping · fieldSlot · gateValue · inDeployment · protocolTag · readRegion · readsField · recordBody · regionOwner · route · sendsField · writeRegion

> R35 field receiver ⇔ ex(sender,ctx,proto,num,target,R30(proto,field,num) and R33(sender,receiver,ctx) and sendsField(sender,proto,field) and fieldMapping(sender,receiver,field,target) and readsField(receiver,target))

关联的外部字段　[FieldMap](#fFieldMap) [Route](#fRoute) [Resource](#fResource)

从变化字段反向匹配读点及处理器，再沿值流展开。实际消费路径还需同一运行内连续的因果证据。

由字段映射、端点可达与读点联结。对协议变更频繁的服务可建反查索引。

<a id="rel73"></a>

#### R73　领域概念映射冲突

**Lean 已验证** [R73_correct 与 R73_reads](TriAI/E2EG.lean) 　概念映射冲突，正反裁定同时可见。不能将矛盾简化为没有映射。

充分输入表（另需相同活动域）　asOf · envelope · mappingRecord

> R73 snap concept obj ⇔ ex(ev1,ev2,v,k,asOf(snap,v,k) and visibleAt(ev1,v,k) and visibleAt(ev2,v,k) and mappingRecord(ev1,concept,obj,1) and mappingRecord(ev2,concept,obj,0))

<a id="q5"></a>

### 05　已观测的执行

哪一次调用或消息确实到达哪个实例，产生什么效应？

[Lean · plans 4](TriAI/Queries.lean) 　读取 R40 返回已观测的事件和效应。这里没有从时间先后推断因果。 这是本类问题的一个子查询。

[V 版本选择](#aV) [S 源内容](#aS) [E 构建选择](#aE) [L 解释规则](#aL) [B 产物绑定](#aB) [D 部署绑定](#aD) [T 运行观测](#aT) [H 证据边界](#aH)

用构建和部署把事件定位回调用点。仅沿有可靠关联的事件边回溯，依赖多个输入时保留整个父集。

> Observed = μX.(Seeds ∪ { e | ∃P. Link(P,e) ∧ P ⊆ X ∧ Valid(P,e) })

种子是该次查询认可的起始事件，父集非空。按证明高度归纳即可恢复有证据的链。部分父事件可列为局部观察，不能冒充完整链。采样缺失时只能说未观察到。此处查询完整因果链，单个父事件的贡献另行投影。

> **研究依据** [Time, Clocks, and the Ordering of Events in a Distributed System ↗](https://lamport.azurewebsites.net/pubs/time-clocks.pdf) 　Lamport，1978 · 事件偏序定义<br>消息和进程内顺序可建立事件的先发生关系。 **TriAI 取舍** 时间顺序不足以证明消费了哪条数据，关联必须保留实例身份。<br>
><br>
><br>
><br>
> **研究依据** [Message Flow Analysis with Complex Causal Links for Distributed ROS 2 Systems ↗](https://arxiv.org/pdf/2204.10208#page=5) 　Bédard 等，2022 · §IV-A/B、§VI-B 图 11<br>区分运输链与回调内部的因果关联。作者受接口限制，使用主题与时间戳降低冲突概率，未消除冲突。 **TriAI 取舍** 保存匹配方式和冲突候选。传输关联不能替代消费证据。

**文档如何参与** 把文档中的可观测承诺绑定到具体运行和输入范围。用户可从条款查看反例，也可从一条运行事件回到相关条款。观测不承担解释作者动机的职责。

<a id="rel59"></a>

#### 文档关联　R59　行为主张 → 对照 → 运行证据

**Lean 已验证** [R59_correct 与 R59_reads](TriAI/E2EF.lean) 　对齐构建与观测对象，匹配原子效应主张。一次见证不证明全称性质。

充分输入表（另需相同活动域）　asOf · enabledIn · envelope · eventRow · expectsEffect · instanceBuild · observation · parentInput · scopeOf · snapshotBuild · statement

> R59 snap claim eventId ⇔ R43(snap,claim) and ex(obj,effect,inst,build,R34(eventId,0,inst) and instanceBuild(inst,build) and snapshotBuild(snap,build) and expectsEffect(claim,obj,effect) and R40(eventId,obj,effect))

关联的外部字段　[Statement](#fStatement) [Event](#fEvent) [Cause](#fCause) [Effect](#fEffect) [Coverage](#fCoverage)

> Witness(a) = { e | InScope(e,a) ∧ Observed(e) ∧ Matches(e,a) }

只有构建、前置条件、事件角色和因果链一致时，观测才能支持具体行为。一次可复核违例可反驳全称行为主张。未执行到不等于行为不存在。运行事实无法独立证明设计动机。

**缓存与维护** 按条款和运行范围维护见证索引。采集覆盖变化也会改变结论。

<a id="rel34"></a>

#### 来源投影 · T H　R34　事件 → 观测到 → 实例或事件

**Lean 已验证** [R34_correct 与 R34_reads](TriAI/E2EC.lean) 　事件投影到实例或同运行的直接父事件，联合组与角色留在原记录。单条边不代表完整因果链。

充分输入表（另需相同活动域）　eventRow · parentInput

> R34 eventId kind target ⇔ ex(runId,attempt,inst,stage,eventRow(runId,eventId,attempt,inst,stage) and ((kind==0 and target==inst) or (kind==1 and ex(group,role,attempt2,i,s,parentInput(eventId,group,role,target) and eventRow(runId,target,attempt2,i,s)))))

关联的外部字段　[Event](#fEvent) [Cause](#fCause)

带有可靠关联记录时保存构建、运行、尝试号、对象世代、消息标识与输入角色。多输入聚合保留同一组父事件。

在库内保存可查询的事实与来源锚点，重用已入库的内容对象，关联时带回版本与适用条件。

<a id="rel40"></a>

#### 来源投影 · T B H　R40　运行事件 → 实际目标或效应

**Lean 已验证** [R40_correct 与 R40_reads](TriAI/E2EC.lean) 　事件与实例一致才关联观测效应。

充分输入表（另需相同活动域）　eventRow · observation · parentInput

> R40 eventId obj effect ⇔ ex(inst,value,R34(eventId,0,inst) and observation(eventId,inst,obj,effect,value))

关联的外部字段　[Event](#fEvent) [Effect](#fEffect)

保存可定位到构建与调用点的事件、父事件和采样范围。未被采样的路径保持未知。

在库内保存可查询的事实与来源锚点，重用已入库的内容对象，关联时带回版本与适用条件。

<a id="rel65"></a>

#### R65　未观测与可证未发生

**Lean 已验证** [R65_correct 与 R65_reads](TriAI/E2EG.lean) 　缺失与否定。固定运行、范围和事件类别，命中为 1，完全覆盖且空为 0，漏采且空为 2。

充分输入表（另需相同活动域）　captured · coveredInstance · eventKey · eventRow · fullCapture

> R65 snap runId scope key state ⇔ ex(inst,attempt,stage,eventId,coveredInstance(scope,inst) and eventRow(runId,eventId,attempt,inst,stage) and eventKey(eventId,key) and captured(snap,eventId) and state==1) or (not ex(inst,attempt,stage,eventId,coveredInstance(scope,inst) and eventRow(runId,eventId,attempt,inst,stage) and eventKey(eventId,key) and captured(snap,eventId)) and ((state==0 and fullCapture(snap,runId,scope,key)) or (state==2 and not fullCapture(snap,runId,scope,key))))

<a id="rel66"></a>

#### R66　联合父组完整性

**Lean 已验证** [R66_correct 与 R66_reads](TriAI/E2EG.lean) 　多输入因果组。组非空、已封闭且每个父事件均有同运行关联，才把整组作为联合证据。

充分输入表（另需相同活动域）　closedGroup · eventRow · parentInput

> R66 eventId group ⇔ ex(parent,role,parentInput(eventId,group,role,parent)) and closedGroup(eventId,group) and not ex(p,r,parentInput(eventId,group,r,p) and not R34(eventId,1,p))

<a id="rel81"></a>

#### R81　发送到写入的观测链

**Lean 已验证** [R81_correct 与 R81_reads](TriAI/E2EH.lean) 　观测到的发送、消费、写入证据链。每跳可复核，不声称反事实因果或唯一来源。

充分输入表（另需相同活动域）　closedGroup · correlation · eventRow · observation · parentInput

> R81 runId send writeId obj ⇔ causalPath(runId,send,writeId) and ex(i,j,a,b,eventRow(runId,send,a,i,0) and eventRow(runId,writeId,b,j,2) and R40(writeId,obj,1))

<a id="rel82"></a>

#### R82　观察到端点但证据链缺失

**Lean 已验证** [R82_correct 与 R82_reads](TriAI/E2EH.lean) 　发送与写入都存在但链条尚未证实。与 R81 互斥。

充分输入表（另需相同活动域）　closedGroup · correlation · eventRow · observation · parentInput

> R82 runId send writeId obj ⇔ ex(a,b,i,j,eventRow(runId,send,a,i,0) and eventRow(runId,writeId,b,j,2) and R40(writeId,obj,1) and not R81(runId,send,writeId,obj))

<a id="q6"></a>

### 06　契约与兼容性

公开承诺是什么，是否有反例，替换后哪些调用会失去保证？

[Lean · plans 5](TriAI/Queries.lean) 　反查 R39 得到条款对应的验证结果。compatibilityIff 另证前后条件中的反例判据。 这是本类问题的一个子查询。

[V 版本选择](#aV) [S 源内容](#aS) [E 构建选择](#aE) [L 解释规则](#aL) [C 外部主张](#aC) [W 验证记录](#aW) [H 证据边界](#aH)

抽取源码中的显式条件，连接外部规范和验证报告。对给定版本对及接口对应，比较输入域、允许结果和效应。

> ∀x. Pre₀(x) ⇒ Pre₁(x)<br>
> ∀x,y. Pre₀(x) ∧ Post₁(x,y) ⇒ Post₀(x,y)

旧调用方可提交的输入必须仍被接受，新实现允许的每个结果仍应满足旧保证。若蕴含失败，反模型证明规范之间缺乏保证，实际实现是否违约仍看证据。y 含异常及副作用，终止性另列。自然语言只产候选。

> **研究依据** [Translating Code Comments to Procedure Specifications ↗](https://homes.cs.washington.edu/~mernst/pubs/comments-specs-issta2018.pdf#page=7) 　Blasi 等，2018 · §5.2 表 2、§5.3、§7<br>Jdoctor 对正常后置条件的精确率与召回率为 0.71 和 0.69。作者还发现翻译正确的条款之间仍会矛盾。 **TriAI 取舍** 区分抽取是否忠实、条款是否一致、实现是否满足，分别保留证据。<br>
><br>
><br>
><br>
> **研究依据** [Breaking Bad? Semantic Versioning and Impact of Breaking Changes in Maven Central ↗](https://arxiv.org/abs/2110.07889) 　Ochoa 等，2021 · 摘要，Maracas<br>分别识别库的破坏性变化和客户端中受影响的位置。 **TriAI 取舍** 分开存 API 变化与具体使用点，查询时计算真实受影响范围。

**文档如何参与** 把 API 注释、需求和协议中的约束统一到条款，保留原文语气和适用条件。接口文档里的设计理由沿[决策关系](#why) 查找，不能自动转成行为保证。

<a id="rel60"></a>

#### 文档关联　R60　片段 → 规定或约束 → 接口与需求

**Lean 已验证** [R60_correct 与 R60_reads](TriAI/E2EF.lean) 　连接适用文档、原文范围、规范性和条款主体。

充分输入表（另需相同活动域）　clauseSpan · completeRanges · contractRow · docRange · normative · rangeAtDoc · releaseNo · subjectOf

> R60 snap frag obj clause ⇔ ex(doc,role,rangeAtDoc(frag,doc) and R55(doc,snap,1) and clauseSpan(clause,frag) and normative(clause) and R37(clause,obj,role))

关联的外部字段　[File](#fFile) [Clause](#fClause) [Statement](#fStatement) [Check](#fCheck) [Counter](#fCounter)

> Applies(a,e,s) ∧ Spec(a,e) ⇒ Obligation(e,s,a)

把描述现状、要求未来行为、建议用法分开。规范中的必须、禁止等要求先绑定到参数、结果、异常、效应或协议字段，进入 R37–R41。需求与实现的追踪边说明对应范围，是否满足仍看验证。

**缓存与维护** 缓存规范化条款及使用方反查。文档单独修改也要比较约束强弱，不能只等签名变化。

> **R60 研究依据** [Blasi 等 · Translating Code Comments to Procedure Specifications](https://homes.cs.washington.edu/~mernst/pubs/comments-specs-issta2018.pdf#page=4)  §4。Jdoctor 从 Javadoc 的参数、返回和异常条目中提取规范。扩展至独立设计文档时，需重新验证对象绑定和语气。

<a id="rel36"></a>

#### 来源投影 · S C　R36　注释或注解 → 描述 → 声明

**Lean 已验证** [R36_correct 与 R36_reads](TriAI/E2EC.lean) 　注释与注解按语言给出的附着位置关联。

充分输入表（另需相同活动域）　annotates · rangeAtDoc

> R36 frag decl ⇔ ex(doc,kind,rangeAtDoc(frag,doc) and annotates(frag,decl,kind) and (kind==0 or kind==1))

关联的外部字段　[File](#fFile) [Span](#fSpan)

保留原文、作者或生成来源、语言、作用范围与位置。文档存在只能证明曾有该声明，无法证明实现满足它。

在库内保存可查询的事实与来源锚点，重用已入库的内容对象，关联时带回版本与适用条件。

<a id="rel37"></a>

#### 来源投影 · S C　R37　显式契约 → 约束 → 参数、结果或效应

**Lean 已验证** [R37_correct 与 R37_reads](TriAI/E2EC.lean) 　从显式规范条款投影被约束对象和角色。

充分输入表（另需相同活动域）　contractRow · subjectOf

> R37 clause obj role ⇔ ex(doc,formula,contractRow(doc,clause,role,formula) and subjectOf(clause,obj))

关联的外部字段　[Clause](#fClause) [File](#fFile)

保存量词、前置条件、正常与异常后置条件、空值、顺序和副作用。可执行断言与非形式化文字分开。

在库内保存可查询的事实与来源锚点，重用已入库的内容对象，关联时带回版本与适用条件。

<a id="rel38"></a>

#### 可重算 · 公式与代价　R38　自然语言 → 候选契约

**Lean 已验证** [R38_correct 与 R38_reads](TriAI/E2EC.lean) 　从可追到原文的已发布候选恢复非形式条款，不把模型提议当作契约证明。

充分输入表（另需相同活动域）　annotates · candidateItem · published · rangeAtDoc · rejected · taskInput

> R38 frag decl clause ⇔ R36(frag,decl) and ex(task,item,releaseId,taskInput(task,frag) and candidateItem(task,item,clause) and published(releaseId,item) and not rejected(releaseId,item))

关联的外部字段　[File](#fFile) [Policy](#fPolicy)

提取目标、条件与结果，并连接原文。非确定性模型产生的原始提案需要作为外部资料固定。人工确认是新的证据。

关系输入　[R36](#rel36) [R13](#rel13)

> Candidates(d) = { (role, φ, span) ∣ span ∈ Docs(d)，(role, φ) ∈ Parse<sub>L,v</sub>(span, Sig(d)) }

先把注释片段锚定到声明，再按参数、返回值、异常标签确定条款角色。固定抽取规则 v，绑定签名中的参数和结果，把可表达的谓词 φ 与原文范围一起返回。不支持的句子保留未解析状态。

**还需要什么** 规则抽取只确定候选。模型、提示或采样结果未固定时，无法恢复某次生成，更无法由注释证明实现满足条款。R37 与 R39 可用于对照和验证，不是抽取的必要输入。

**缓存取舍** 条款检索、文档检查和兼容性比较共享抽取结果。按原文、签名、语言与抽取规则版本复用。模型历史输出作为外部材料另存。

> [Translating Code Comments to Procedure Specifications](https://homes.cs.washington.edu/~mernst/pubs/comments-specs-issta2018.pdf#page=5)  · 算法 1、§5.2 表 2、§5.3　Jdoctor 将注释转成规约。正常后置条件精确率 0.71、召回率 0.69。忠实翻译仍可能互相冲突。

<a id="rel39"></a>

#### 来源投影 · W H　R39　验证结果 → 检查 → 条款

**Lean 已验证** [R39_correct 与 R39_reads](TriAI/E2EC.lean) 　从验证报告提取具体条款及判定，保留输入域。

充分输入表（另需相同活动域）　verification

> R39 report clause verdict ⇔ ex(build,method,domain,verification(report,build,clause,method,domain,verdict))

关联的外部字段　[Check](#fCheck) [Counter](#fCounter)

记录输入、覆盖范围、验证方式、环境、构建、通过或失败及反例。一次测试通过只支持对应输入，适用反例可反驳全称断言。

在库内保存可查询的事实与来源锚点，重用已入库的内容对象，关联时带回版本与适用条件。

<a id="rel41"></a>

#### 查询与维护　R41　契约变化 → 兼容性判断

**Lean 已验证** [R41_correct 与 R41_reads](TriAI/E2EC.lean) 　完整有限输入输出真值域上检查旧前提下新保证是否蕴含旧保证。未封闭域不报告通过。

充分输入表（另需相同活动域）　completeDomain · postCase · preCase

> R41 old new ⇔ completeDomain(old,new) and not ex(x,preCase(old,x) and (not preCase(new,x) or ex(y,postCase(new,x,y) and not postCase(old,x,y))))

关联的外部字段　[Clause](#fClause) [Policy](#fPolicy)

分别比较调用前提是否变强、返回保证是否减弱、异常和副作用是否扩大。再检查消费者是否依赖变化条款。无法比较的条件标为待确认。

比较可判定片段的逻辑蕴含。缓存需包含条款版本、对应关系和求解边界。

<a id="rel72"></a>

#### R72　返回契约反例输入

**Lean 已验证** [R72_correct 与 R72_reads](TriAI/E2EG.lean) 　明确返回契约反例输入。区分输入域收紧和返回保证变弱。

充分输入表（另需相同活动域）　postCase · preCase

> R72 old new x ⇔ preCase(old,x) and (not preCase(new,x) or ex(y,postCase(new,x,y) and not postCase(old,x,y)))

<a id="q7"></a>

### 07　证据与历史解释

在当时已知范围内，为什么支持、反对或无法判断某项结论？

[Lean · plans 6](TriAI/Queries.lean) 　连接 R42 和 R43 得到证据所指断言的适用范围。两位证据模型见 Agent.frozen。 这是本类问题的一个子查询。

[V 版本选择](#aV) [S 源内容](#aS) [E 构建选择](#aE) [L 解释规则](#aL) [B 产物绑定](#aB) [D 部署绑定](#aD) [T 运行观测](#aT) [C 外部主张](#aC) [W 验证记录](#aW) [H 证据边界](#aH)

按有效时间和获知时间过滤，重放该规则版本，将正反依据分组。输出能回到来源的证明或缺口。

> Visible(e,v,k) ⇔ v ∈ ValidTime(e) ∧ k ∈ KnownTime(e)<br>
> Explain(a) = (support, refute, gaps, witness)

两位分别记录支持和反驳。00 是证据空缺，11 是冲突。取最短有限证明，再按稳定来源键破同分。解释关注可复核依据，不要求恢复当时的求值顺序。若需要完整执行审计，须另纳入执行日志。

> **研究依据** [Provenance Semirings ↗](https://web.cs.ucdavis.edu/~green/papers/pods07.pdf#page=4) 　Green、Karvounarakis & Tannen，2007 · 定义 3.2、4.1，§7<br>正关系代数把连接的来源相乘、备选来源相加。递归情形可能涉及无限多推导。 **TriAI 取舍** 共享规则应用与前提，不能把多项式直接用于任意否定或冲突。<br>
><br>
><br>
><br>
> **研究依据** [Revisiting Semiring Provenance for Datalog ↗](https://arxiv.org/pdf/2202.10766#page=9) 　Bourgaux 等，2022 · §4.5 性质 13，§5.1 例 9、表 1<br>仅保留最浅证明时，删除旧依据可能让表达式归零，即使还有更深的证明。 **TriAI 取舍** 短解释只能服务阅读，撤回需要完整依赖或重新推导。

**文档如何参与** 从代码追问为什么时，按版本反查作用于该对象的决策、选项、依据和备选。每个回答同时列出明确原文、人工裁定、Agent 推测及未找到的依据。

<a id="why"></a>

### 为什么这样设计？从代码追到决策原文

同一实现可能源于兼容性、延迟或部署限制。给定完全相同的代码，两个团队可以留下不同的选择理由。只看代码无法区分这两段历史。保留能区分它们的原始陈述，就无需把推测写成历史事实。

**文档分类由 Agent 补充。**  文件保留载体类型，如 README、API 参考、架构决策记录、需求、迁移指南和讨论记录。按段落、列表项、表格行和相邻上下文给出可多选的内容标签。没有“为什么”标题的段落也可识别为设计理由。

**定义与职责** 　概念定义、模块边界、术语别名。连接定义片段与已有概念，保留歧义。

**行为与用法** 　现状描述、操作步骤、示例。分别走引用解析、示例分析与运行核对。

**规范与验收** 　需求、前提、保证、禁用行为、验收条件。进入条款与测试链。

**决策与理由** 　问题、目标、约束、候选方案、采纳、弃选、依据、代价、假设、复议条件。识别的是段落作用，不要求原文具备所有项。

**演化与迁移** 　废弃说明、版本替代、兼容承诺与迁移步骤。连接旧新对象和生效范围。

### 怎样把一句理由接到具体代码上

> AFFECTS(d,e) ∧ CHOSE(d,o) ∧ MOTIVATES(r,(d,o)) ∧ EXPRESSES(f,r)<br>
> CONSIDERED(d,b) ∧ ARGUES_AGAINST(r′,(d,b))

以上关系用 [Statement](#fStatement)  表达。选项取决策范围内的身份，理由也可指向具体的“决策、选项”组合。决策状态分为提议、采纳、否决、被取代。被讨论过不代表被否决，缺少记录时保留未知。一个决策可作用于多个模块，一段文字也可表达多个理由。

> **只补分类，不虚构理由。**  例如“为兼容旧客户端，响应继续保留字段 x”可以同时标为兼容约束、采纳方案和选择理由。若原文仅有“继续保留字段 x”，可识别决策，但应回答“未找到明确理由”。即使 Agent 猜测出兼容性动机，也只显示为待核实假设。

**写入与复核。**  Agent 输出片段范围、标签、目标候选、提取的命题和支持它的原句。标签与原文分离。可定位的原文证明作者作出过陈述，Agent 对句意与对象的解析仍可被纠正。缺少直接证据的推断默认不进入已确认的 Why 结果。人工确认或否决作为新证据写入，保留原始输出。对同一片段版本、命题和目标，已否决的关联不因重跑自动恢复。新证据出现时重新开放复核。

**证据冲突。**  若两份记录说明了不同且相容的动机，列出两项。若一份明确否定另一份的理由，沿 R46 保留双方。历史动机与当前是否继续满足假设分别回答。评估时分开统计片段分类、代码目标绑定、理由与选项配对、无依据补写四类错误。

<a id="rel61"></a>

#### 文档关联　R61　片段 → 分类并表达 → 概念、主张与决策

**Lean 已验证** [R61_correct 与 R61_reads](TriAI/E2EF.lean) 　仅投影本次发布清单中的提议。保留未否决的分类，不把它当成已采信的依据。

充分输入表（另需相同活动域）　candidateItem · category · completeRanges · docRange · published · rangeAtDoc · rejected · releaseNo · tagAt · taskInput

> R61 snap frag label claim ⇔ ex(task,item,doc,rangeAtDoc(frag,doc) and R55(doc,snap,1) and taskInput(task,frag) and candidateItem(task,item,claim) and published(snap,item) and tagAt(item,label) and category(snap,label) and not rejected(snap,item))

关联的外部字段　[File](#fFile) [Span](#fSpan) [Policy](#fPolicy) [Statement](#fStatement) [Envelope](#fEnvelope)

> Labels(f) ⊆ Taxonomy　　Extract(f) = { (主体, 谓词, 客体, 限定, 证据范围) }

一段可同时分类为设计决策、设计理由和风险。标签只决定如何查找，具体断言各自保留原文锚点。原文写明的原因与 Agent 补充的推测分别投影。人工否决精确指向被否决的映射或主张。

**缓存与维护** 确定规则的标签可重算。Agent 标签与提取结果随快照保存实际产出，详见[Proposal](#fProposal)  和 [Publication](#fPublication) 。

> **R61 研究依据** [Alkadhi 等 · How Do Developers Discuss Rationale?](https://ase.in.tum.de/lehrstuhl_1/research/paper/alkadhi2017irc.pdf#page=1) ，SANER 2018，摘要。对三个开源项目的 7,500 条 IRC 消息，识别有无理由的精确率、召回率为 0.76、0.79，细分类平均为 0.45、0.43。由此把识别与分类分开评估。该实验不衡量当代 Agent 在 TriAI 文档上的表现。

<a id="rel62"></a>

#### 文档关联　R62　理由 → 解释 → 决策 → 作用于 → 实体

**Lean 已验证** [R62_correct 与 R62_reads](TriAI/E2EF.lean) 　只有可定位到同一版本与方案且无反对证据的明确理由可进入答案。单靠模型推断无法满足。

充分输入表（另需相同活动域）　adopted · asOf · completeRanges · decisionObject · directQuote · docRange · enabledIn · envelope · quotedAt · rangeAtDoc · reasonStatement · releaseNo · scopeOf · statement

> R62 snap obj decision choice reason frag ⇔ ex(ev,R80(snap,obj,decision,choice,reason,frag,ev))

关联的外部字段　[Statement](#fStatement) [Span](#fSpan) [File](#fFile) [Envelope](#fEnvelope)

> Why(e,s) = { (d,o,r,f) | Affects(d,e) ∧ Chose(d,o) ∧ ReasonFor(r,d,o) ∧ Evidence(f,r) ∧ InScope(d,s) }

经直接裁定，或经已确认概念映射连接到目标。理由绑定到某次决策及具体选项。反对某个备选方案的理由不能改写为选择另一方案的原因。缺失任何一个关联，仍显示能查到的决策与缺口。

**缓存与维护** 缓存决策到受影响对象、假设和依赖决策的反向索引。每条理由单独保留来源，替代决策只结束旧决定的适用范围。

> **R62 研究依据** [Tyree 与 Akerman · Architecture Decisions: Demystifying Architecture](https://personal.utdallas.edu/~chung/SA/zz-Impreso-architecture_decisions-tyree-05.pdf) ，表 1 的 Positions、Argument、Implications 分列备选、选择依据与影响。<br>[Al Safwan 与 Servant · Decomposing the Rationale of Code Commits](https://people.cs.vt.edu/~khsaf/public/papers/fse19.pdf#page=1) ，摘要列出 15 项成分，包括目标、需要、约束、选项、验证和副作用。本文将其中与追问决策有关的成分转为有来源的关系，未把所有成分设成必填字段。

<a id="rel42"></a>

#### 来源投影 · C W T H　R42　证据 → 支持或反驳 → 断言

**Lean 已验证** [R42_correct 与 R42_reads](TriAI/E2ED.lean) 　从原始陈述取正反极性，限定在当时可见的来源。

充分输入表（另需相同活动域）　asOf · envelope · statement

> R42 snap ev claim sign ⇔ ex(valid,known,asOf(snap,valid,known) and visibleAt(ev,valid,known) and statement(ev,claim,sign) and (sign==0 or sign==1))

关联的外部字段　[Statement](#fStatement) [Check](#fCheck) [Envelope](#fEnvelope) [Coverage](#fCoverage)

保留原始来源、位置、版本、方向、来源锚点与覆盖边界。这里直接保存的是来源给出的陈述或观测，自动推导的支持关系归入缓存。

在库内保存可查询的事实与来源锚点，重用已入库的内容对象，关联时带回版本与适用条件。

<a id="rel43"></a>

#### 来源投影 · V H　R43　断言 → 适用 → 快照和条件

**Lean 已验证** [R43_correct 与 R43_reads](TriAI/E2ED.lean) 　要求存在适用证据。适用域与证据绑定，不从另一条记录借用条件。

充分输入表（另需相同活动域）　asOf · enabledIn · envelope · scopeOf · statement

> R43 snap claim ⇔ ex(ev,sign,ctx,R42(snap,ev,claim,sign) and scopeOf(ev,ctx) and enabledIn(snap,ctx))

关联的外部字段　[Envelope](#fEnvelope)

由主体、谓词、客体及限定条件识别语义内容。适用记录单独连接快照、部署或运行。基础断言随来源保存，派生断言的适用记录可以重建。

在库内保存可查询的事实与来源锚点，重用已入库的内容对象，关联时带回版本与适用条件。

<a id="rel45"></a>

#### 可重算 · 公式与代价　R45　规则应用 → 组合前提 → 结论

**Lean 已验证** [R45_correct 与 R45_reads](TriAI/E2ED.lean) 　规则头及全部前提同时成立。只允许有限正向地面规则，空体为事实。

充分输入表（另需相同活动域）　asOf · enabledIn · envelope · premise · ruleHead · scopeOf · statement

> R45 snap rule claim ⇔ ruleHead(snap,rule,claim) and not ex(atom,premise(snap,rule,atom) and not proved(snap,atom))

关联的外部字段　[Policy](#fPolicy)

一次应用连接一组同时需要的前提。同一结论可以由多次应用独立推出。记录前提角色与规则版本，避免只保留一个置信度。

关系输入　[R42](#rel42) [R43](#rel43)

> F₀ = Basis　　Fᵢ₊₁ = Fᵢ ∪ { head(r)θ ∣ r ∈ Π，body(r)θ ⊆ Fᵢ }<br>
> Proof(r,θ) = (body(r)θ, head(r)θ)

先只取有原始出处、条件成立且规则允许采纳的基础陈述。对正向规则集 Π，用同一变量赋值 θ 匹配全部前提。每次匹配产生一条推导，多个匹配可支持同一结论。有限、无函数符号的正向规则可迭代到不再增长。

**还需要什么** R42 给证据方向，R43 给条件，二者均未规定采信策略、规则正文和事实编码。须另行固定 Π 与输入事实到断言的映射。R44 记录读取过程，不能反过来充当证明前提。

**缓存取舍** 共享子证明可供解释和撤回使用。保留规则实例和直接支持集合，避免展开所有证明树。删除前提须复核其他支持，递归时仅计数不够。

> [Provenance Semirings](https://web.cs.ucdavis.edu/~green/papers/pods07.pdf#page=4)  · 定义 3.2、4.1　正关系代数将共同来源与替代来源分开表示。这里采用集合语义的正向规则。<br>
><br>
><br>
><br>
> [Optimised Maintenance of Datalog Materialisations](https://arxiv.org/pdf/1711.03987#page=6)  · §4.2 定理 1　固定分层规则与相容计数是增量维护保证的前提。

<a id="rel46"></a>

#### 可重算 · 公式与代价　R46　断言 → 当前证据状态

**Lean 已验证** [R46_correct 与 R46_reads](TriAI/E2ED.lean) 　正向取 1、反向取 2，两位分离，0 为空缺，3 为冲突。这里只统计直接证据。

充分输入表（另需相同活动域）　asOf · enabledIn · envelope · scopeOf · statement

> R46 snap claim state ⇔ ((state==0 or state==2) and not supports(snap,claim,1) or (state==1 or state==3) and supports(snap,claim,1)) and ((state==0 or state==1) and not supports(snap,claim,0) or (state==2 or state==3) and supports(snap,claim,0))

关联的外部字段　[Statement](#fStatement) [Envelope](#fEnvelope) [Coverage](#fCoverage)

同一适用范围内分别判断是否存在支持与反驳，得到仅支持、仅反驳、冲突或未知。重复转述通过共同来源去重。

关系输入　[R42](#rel42) [R43](#rel43)

> E<sup>±</sup>(a,s) = { e ∣ Evidence(e,a,±) ∧ Applies(e,a,s) }<br>
> Status(a,s) = (𝟙[E⁺ ≠ ∅], 𝟙[E⁻ ≠ ∅])

固定断言 a 与适用范围 s。对已登记且适用的记录分别做支持和反驳两次存在性检查。00 为未知，10 为仅支持，01 为仅反驳，11 为冲突。同源重复出现不增加状态权重。

**还需要什么** 这里只计算已知证据的状态。适用条件未定的条目另列待定。若还要纳入派生证据，必须明确 R45 的结论如何生成带极性的证据。状态不表示客观真伪。

**缓存取舍** 按断言聚合可节省每次查询的全量证据扫描。保留两侧不同来源集合或可撤回计数。只有最后一项支持或反驳消失时，对应位才归零。

> [Probabilities with Gaps and Gluts](https://arxiv.org/pdf/2003.07408#page=5)  · PDF 第 4–5 页，双重赋值　支持证据和反对证据分开处理，允许空缺与冲突。这里的两位编码是应用层定义。

<a id="rel47"></a>

#### 查询与维护　R47　结论 → 可复核解释

**Lean 已验证** [R47_correct 与 R47_reads](TriAI/E2ED.lean) 　判断有无可复核的正向推导，并可用 Horn.explain 输出检查通过的规则轨迹。未承诺最短解释。

充分输入表（另需相同活动域）　asOf · enabledIn · envelope · premise · ruleHead · scopeOf · statement

> R47 snap claim ⇔ certificate(snap,claim)

关联的外部字段　[Envelope](#fEnvelope) [Span](#fSpan) [Coverage](#fCoverage)

按问题展开必要的证明、反例与缺口。递归引用回到已访问节点时停止展开，必须能追到外部依据。

从规则应用与来源重建。只有要求还原原始求值日志时才需要独立留档。

<a id="rel67"></a>

#### R67　备选方案的反对依据

**Lean 已验证** [R67_correct 与 R67_reads](TriAI/E2EG.lean) 　弃选理由。保留被反对的具体选项与依据，不从反对意见推出最终否决。

充分输入表（另需相同活动域）　arguesAgainst · asOf · considered · enabledIn · envelope · scopeOf · statement

> R67 snap decision alternative reason ⇔ ex(ev,v,k,asOf(snap,v,k) and visibleAt(ev,v,k) and considered(decision,alternative) and arguesAgainst(ev,reason,decision,alternative) and R43(snap,decision))

<a id="rel68"></a>

#### R68　已否决的提议

**待复验** [R68_correct 与 R68_reads](TriAI/E2EG.lean) 　当前清单有可回溯任务来源的明确否决项，包含直接拒绝与有记录的撤回。

充分输入表（另需相同活动域）　candidateAt · candidateItem · published · rejected · taskInput

> R68 snap item claim ⇔ ex(frag,task,candidateAt(snap,frag,claim,item) and taskInput(task,frag) and candidateItem(task,item,claim) and rejected(snap,item) and not published(snap,item))

<a id="rel69"></a>

#### R69　同一主张的候选全部排除

**待复验** [R69_correct 与 R69_reads](TriAI/E2EG.lean) 　文档适用且同片段同主张的清单完整、非空，每个成员均有任务来源并已明确否决。

充分输入表（另需相同活动域）　candidateAt · candidateItem · completeCandidates · completeRanges · docRange · published · rangeAtDoc · rejected · releaseNo · taskInput

> R69 snap frag claim ⇔ ex(doc,rangeAtDoc(frag,doc) and R55(doc,snap,1)) and completeCandidates(snap,frag,claim) and ex(item,candidateAt(snap,frag,claim,item)) and not ex(item,candidateAt(snap,frag,claim,item) and not (ex(task,taskInput(task,frag) and candidateItem(task,item,claim)) and rejected(snap,item) and not published(snap,item)))

[审核不变量](TriAI/Review.lean)约束同一快照内的发布和否决结果。任务和候选可跨快照复用，`candidateAt` 只枚举当前快照中指定片段与主张的成员。完整性见证 `completeCandidates` 需由发布外围核对冻结清单和来源。待审项或仅缺少 R61 都不能证明全部否决。直接拒绝和有明确决定的撤回均投影为当前否决，具体原因从审核归档回放。

<a id="rel74"></a>

#### R74　假设失效与决策复议

**Lean 已验证** [R74_correct 与 R74_reads](TriAI/E2EG.lean) 　当前假设已被反驳时复议历史决策。保留当时的理由。

充分输入表（另需相同活动域）　adopted · asOf · completeRanges · decisionObject · dependsOn · directQuote · docRange · enabledIn · envelope · quotedAt · rangeAtDoc · reasonStatement · releaseNo · scopeOf · statement

> R74 snap frag decision obj ⇔ ex(reason,choice,R62(snap,obj,decision,choice,reason,frag) and ex(assumption,dependsOn(decision,assumption) and R46(snap,assumption,2)))

<a id="rel76"></a>

#### R76　发布任务状态

**Lean 已验证** [R76_correct 与 R76_reads](TriAI/E2EG.lean) 　任务状态区分待处理、完成为空、失败、完成有结果。上游互斥性需按清单检查。

充分输入表（另需相同活动域）　candidateItem · failedTask · finished · pending · published

> R76 snap task state ⇔ (state==0 and pending(snap,task)) or (state==1 and finished(snap,task) and not ex(item,claim,candidateItem(task,item,claim) and published(snap,item))) or (state==2 and failedTask(snap,task)) or (state==3 and finished(snap,task) and ex(item,claim,candidateItem(task,item,claim) and published(snap,item)))

<a id="rel77"></a>

#### R77　清单状态矛盾

**Lean 已验证** [R77_correct 与 R77_reads](TriAI/E2EG.lean) 　直接检查同一清单是否为同一任务发布了冲突状态。

充分输入表（另需相同活动域）　candidateItem · failedTask · finished · pending · published

> R77 snap task ⇔ ex(x,y,R76(snap,task,x) and R76(snap,task,y) and not x==y)

<a id="rel78"></a>

#### R78　推导支持与反证并存

**Lean 已验证** [R78_correct 与 R78_reads](TriAI/E2EG.lean) 　直接支持或可证明支持与明确反证并存，分别保留来源。

充分输入表（另需相同活动域）　asOf · enabledIn · envelope · premise · ruleHead · scopeOf · statement

> R78 snap claim ⇔ R46(snap,claim,3) or (R46(snap,claim,2) and R47(snap,claim))

<a id="rel79"></a>

#### R79　版本化的理由证据

**Lean 已验证** [R79_correct 与 R79_reads](TriAI/E2EF.lean) 　对指定决策选项给出当前版本的理由证据。0 未知、1 支持、2 否定、3 冲突。跨版本的反对记录不会污染本版本。

充分输入表（另需相同活动域）　asOf · enabledIn · envelope · reasonStatement · scopeOf

> R79 snap decision choice reason state ⇔ ((state==1 or state==3) and ex(ev,reasonAttestation(snap,decision,choice,reason,ev,1)) or (state==0 or state==2) and not ex(ev,reasonAttestation(snap,decision,choice,reason,ev,1))) and ((state==2 or state==3) and ex(ev,reasonAttestation(snap,decision,choice,reason,ev,0)) or (state==0 or state==1) and not ex(ev,reasonAttestation(snap,decision,choice,reason,ev,0)))

<a id="rel80"></a>

#### R80　为什么当前版本采用这个方案

**Lean 已验证** [R80_correct 与 R80_reads](TriAI/E2EF.lean) 　直接核查证据标识、原句、方案、决定及适用版本，作者陈述可以独立于 Agent 出现。

充分输入表（另需相同活动域）　adopted · asOf · completeRanges · decisionObject · directQuote · docRange · enabledIn · envelope · quotedAt · rangeAtDoc · reasonStatement · releaseNo · scopeOf · statement

> R80 snap obj decision choice reason frag ev ⇔ ex(doc,rangeAtDoc(frag,doc) and R55(doc,snap,1)) and decisionObject(decision,obj) and adopted(decision,choice) and R46(snap,decision,1) and directQuote(frag,reason) and R79(snap,decision,choice,reason,1) and reasonAttestation(snap,decision,choice,reason,ev,1) and quotedAt(ev,frag)

<a id="q8"></a>

### 08　演化与下游影响

两份工作区之间改变了什么，哪些旧使用点受影响，为什么？

[Lean · plans 7](TriAI/Queries.lean) 　反查 R53 得到使用方对应的变更。removedCorrect 另证在已对齐版本间如何求已消失的关系。 这是本类问题的一个子查询。

[V 版本选择](#aV) [S 源内容](#aS) [E 构建选择](#aE) [L 解释规则](#aL) [B 产物绑定](#aB) [D 部署绑定](#aD) [T 运行观测](#aT) [C 外部主张](#aC) [W 验证记录](#aW) [H 证据边界](#aH)

分别计算前七类答案。按确定映射对齐声明，待定匹配保留多候选。以旧调用和新调用的并集为比较域。

> Lost = { u ∈ Uses₀(d) | Survives(u) ∧ ¬Resolves₁(u,Map(d)) }<br>
> Impact = ChangedAnswers ∩ RelevantConsumers

只在新查找完整、位置已对齐、对应确定时判定丢失。删除的使用点单列。潜在影响按反向可达筛选，确认影响须给出绑定变化、契约反例或观测差异。固定规则重放两侧可以隔离规则升级，缺少交叉重放时只报告共同变化。

> **研究依据** [A Novel Refactoring and Semantic Aware Abstract Syntax Tree Differencing Tool and a Benchmark for Evaluating the Accuracy of Diff Tools ↗](https://arxiv.org/pdf/2403.05939#page=34) 　Alikhanifard & Tsantalis，2024 · §2.1、§5.1 表 5<br>重构可能产生一对多与多对一映射。多重映射子集的节点匹配精确率为 99.7%，召回率为 98.4%。 **TriAI 取舍** 这些数字衡量语法节点映射，不能证明跨历史身份或行为等价。<br>
><br>
><br>
><br>
> **研究依据** [Incremental Type-Checking for Free ↗](https://aronzwaan.github.io/assets/oopsla22-extended.pdf#page=14) 　Zwaan、van Antwerpen & Visser，2022 · §4.1、§6.2 图 15、§8.1 图 18<br>会被外部扩充的作用域需要确认查询。图 15 展示间接确认可能漏掉失效，图 18 展示同名重载误匹配。 **TriAI 取舍** 保留跨单元查找的实际范围和类型信息，不能只记上次选中的目标。

**文档如何参与** 比较前七类答案时同时比较文档版本、决策状态和外部裁定。一个 API 更名要找回旧引用，规范单独收紧也要找到代码使用方。

<a id="rel63"></a>

#### 文档关联　R63　新规范或决策 → 取代 → 旧版本

**Lean 已验证** [R63_correct 与 R63_reads](TriAI/E2EF.lean) 　检查明确替代记录及新规范适用域。较新时间本身不产生替代关系。

充分输入表（另需相同活动域）　asOf · completeRanges · docRange · envelope · releaseNo · replacement

> R63 snap newer older ⇔ ex(ev,valid,known,asOf(snap,valid,known) and visibleAt(ev,valid,known) and replacement(ev,newer,older) and R55(newer,snap,1) and not newer==older)

关联的外部字段　[Statement](#fStatement) [Lineage](#fLineage) [Envelope](#fEnvelope)

> Supersedes(n,o) ⇐ ExplicitReplacement(n,o) ∧ ValidScope(n,o)

要求明确的替代声明、发布规则或人工裁定。仅有较晚时间戳不足以判定替代。版本范围重叠且条款不相容时保留冲突和两侧证据。实体更名复用 R49、R50，旧文档原始目标不被改写。

**缓存与维护** 按版本范围缓存有效链。拆分、合并或撤回后重算受影响区间，同时保留当时为何采用旧方案的历史解释。

> **R63 研究依据** [Active Documentation: Helping Developers Follow Design Decisions](https://saharmehrpour.github.io/files/ActiveDocumentation_VLHCC_2019.pdf#page=2) ，图 1 及第 2 页。把设计规则与代码位置和示例关联，帮助查找规则及其实现。版本替代与历史作用域由 TriAI 额外定义。

<a id="rel64"></a>

#### 文档关联　R64　代码或文档差异 → 复核 → 关联主张

**Lean 已验证** [R64_correct 与 R64_reads](TriAI/E2EF.lean) 　对比两侧的文档主张，检查读取、范围、片段与证据变化。所有审阅对象需登记跟踪查询。

充分输入表（另需相同活动域）　asOf · attributeAt · baseline · candidateItem · category · completeRanges · docRange · enabledIn · envelope · manifestAt · probe · proposed · published · queryStep · rangeAtDoc · rangeKey · rejected · releaseNo · scopeOf · statement · tagAt · taskInput · tracks

> R64 change frag claim ⇔ ex(old,new,query,label,R48(change,old,new) and (R61(old,frag,label,claim) or R61(new,frag,label,claim)) and tracks(query,frag) and (R52(change,query) or diffKey(change,frag) or ex(kind,R51(change,claim,kind))))

关联的外部字段　[File](#fFile) [Statement](#fStatement) [Coverage](#fCoverage) [Policy](#fPolicy)

> Review = ReverseReads(Δ⁻) ∪ MatchScopes(Δ⁺) ∪ ChangedRules ∪ DirectEdits

沿 R44、R51、R52 双向检查。代码侧变化复核文档目标、示例、承诺和假设。文档侧变化复核绑定、实现范围、使用方及测试。原有未绑定引用也订阅候选范围，避免漏掉新声明。

**缓存与维护** 复核队列可丢弃。证据变化即使未改结论也更新解释。发现冲突时先指明冲突双方，不能自动断言文档错误。

> **R64 研究依据** [Panthaplackel 等 · Deep Just-In-Time Inconsistency Detection Between Comments and Source Code](https://arxiv.org/abs/2010.01625) ，摘要。研究依据代码变化检测相关注释的不一致。本文扩展到文档侧变化、设计假设与跨库引用，尚需单独评估。

<a id="rel48"></a>

#### 查询与维护　R48　变更集 → 比较 → 两份清单

**Lean 已验证** [R48_correct 与 R48_reads](TriAI/E2ED.lean) 　用指定基线和目标清单解析比较对，合并时不猜测父版本。

充分输入表（另需相同活动域）　baseline · manifestAt · proposed

> R48 change old new ⇔ ex(x,y,baseline(change,old) and proposed(change,new) and manifestAt(old,x) and manifestAt(new,y))

关联的外部字段　[Select](#fSelect) [Build](#fBuild) [Build](#fBuild)

固定基线和目标。除了文本，还比较依赖锁、生成输入、部署、外部证据与规则。合并时明确比较的父版本。

用户指定的版本对是查询参数。需要保存已发布报告时保留其选择。

<a id="rel49"></a>

#### 来源投影 · C H　R49　人工裁定 → 确认或否决 → 延续关系

**Lean 已验证** [R49_correct 与 R49_reads](TriAI/E2ED.lean) 　人工映射按版本对、记录及证据方向筛选。

充分输入表（另需相同活动域）　asOf · baseline · envelope · judgement · manifestAt · proposed

> R49 change leftId rightId sign ⇔ ex(old,new,ev,valid,known,R48(change,old,new) and asOf(new,valid,known) and visibleAt(ev,valid,known) and judgement(ev,old,leftId,new,rightId,sign))

关联的外部字段　[Lineage](#fLineage)

人工映射和迁移声明有独立来源及适用范围，允许一对多拆分和多对一合并。不得覆写旧符号身份。

在库内保存可查询的事实与来源锚点，重用已入库的内容对象，关联时带回版本与适用条件。

<a id="rel50"></a>

#### 可重算 · 公式与代价　R50　旧声明 → 可能延续为 → 新声明

**Lean 已验证** [R50_correct 与 R50_reads](TriAI/E2EE.lean) 　整数加权的三项相等特征，仅作候选。确认演化身份仍需裁定。

充分输入表（另需相同活动域）　baseline · declKind · feature · manifestAt · proposed · weights

> R50 change leftId rightId ⇔ ex(old,new,k,w1,w2,w3,threshold,a,b,c,R48(change,old,new) and declKind(old,leftId,k) and declKind(new,rightId,k) and weights(change,w1,w2,w3,threshold) and partValue(leftId,rightId,0,a) and partValue(leftId,rightId,1,b) and partValue(leftId,rightId,2,c) and threshold<=w1*a+w2*b+w3*c)

关联的外部字段　[Policy](#fPolicy) [File](#fFile)

联合声明结构、上下文、调用者及移动信息建立候选。对匹配不确定的对象先撤回旧关系并新增新关系，保持两份历史。

关系输入　[R03](#rel3) [R04](#rel4) [R07](#rel7) [R12](#rel12) [R13](#rel13) [R48](#rel48)

> Pairs = { (x,y) ∈ Old × New ∣ Comparable(x,y) ∧ Score(x,y) ≥ τ }<br>
> Score = w₁·SigSim + w₂·BodySim + w₃·ContextSim

根据版本对定位旧新声明，以可比较的角色缩小候选，再分别计算签名、声明体与作用域的相等分值。v1 固定三个权重均为 1。签名原文、声明体原文和限定作用域序列逐项比较，有共同值记 1，否则记 0。允许多对多，保留各项分值而非只取最高项。

**还需要什么** 同类声明至少两项一致才进入候选。相同代码既可能是移动也可能是复制，不能由得分证明历史身份。R49 是独立裁定。

**缓存取舍** 对同一版本对，演化追踪和接口比较可复用候选。跨提交改名或复制会改变匹配范围。仅一次比较时可只留结构特征，避免保存全部对象对。

> [A Novel Refactoring and Semantic Aware Abstract Syntax Tree Differencing Tool and a Benchmark for Evaluating the Accuracy of Diff Tools](https://arxiv.org/pdf/2403.05939#page=34)  · §2.1、§5.1 表 5　重构映射存在拆分与合并。加权公式是 TriAI 提出的候选基线，并非原文算法。

<a id="rel51"></a>

#### 可重算 · 公式与代价　R51　变更集 → 新增、撤回或改变 → 断言

**Lean 已验证** [R51_correct 与 R51_reads](TriAI/E2EE.lean) 　按稳定断言键比较撤回、新增与证据极性改变，不把删除直接解释为反驳。

充分输入表（另需相同活动域）　asOf · baseline · enabledIn · envelope · manifestAt · proposed · scopeOf · statement

> R51 change claim kind ⇔ ex(old,new,R48(change,old,new) and ((kind==0 and R43(old,claim) and not R43(new,claim)) or (kind==1 and R43(new,claim) and not R43(old,claim)) or (kind==2 and R43(old,claim) and R43(new,claim) and ex(a,b,R46(old,claim,a) and R46(new,claim,b) and not a==b))))

关联的外部字段　[Envelope](#fEnvelope)

对比规范化语义内容。源码位置改变需更新证据锚点。只有影响语义或证据状态的变化才向相应依赖者传播。

关系输入　[R43](#rel43) [R48](#rel48)

> Aᵢ = { Canon(a) ∣ Applies(a,Sᵢ) }<br>
> Δ⁺ = A₁ ∖ A₀　　 Δ⁻ = A₀ ∖ A₁

由比较清单选定 S₀ 和 S₁。对附着在断言上的适用记录做选择，再投影出语义内容。规范化键保留主体、谓词、客体和有效限定项，剔除仅用于标记快照的编号。两次反向差集分别给出新增与撤回。

**还需要什么** 只对已登记、身份可比较且覆盖一致的断言成立。R43 缺失不能直接当作否定。若无稳定逻辑键，只能报告一删一增。将其解释为修改需要额外的身份映射或 R49。证据变化另比较 R42。

**缓存取舍** 同一基线上的影响分析、审查和复核会复用差量。按快照对、规则与规范化版本缓存。临时比较可直接计算，不必永久保存每对快照。

> [DBSP: Automatic Incremental View Maintenance for Rich Query Languages](https://arxiv.org/pdf/2203.16684#page=5)  · §4.1，定义 4.1–4.3　带符号变化可表示插入与撤回。这里仅取集合差，未把来源次数当作新断言。

<a id="rel52"></a>

#### 可重算 · 公式与代价　R52　变化 → 触发复核 → 查询和关系

**Lean 已验证** [R52_correct 与 R52_reads](TriAI/E2EE.lean) 　读取点或订阅范围遇到变化时复核。新增实体也要匹配空范围，范围覆盖性需由接入方保证。

充分输入表（另需相同活动域）　asOf · attributeAt · baseline · enabledIn · envelope · manifestAt · probe · proposed · queryStep · rangeKey · scopeOf · statement

> R52 change query ⇔ ex(key,R44(query,key) and (diffKey(change,key) or ex(mode,R51(change,key,mode)) or ex(fresh,rangeKey(key,fresh) and diffKey(change,fresh))))

关联的外部字段　[Policy](#fPolicy)

既查旧推导的反向依赖，也查变更可能新命中的作用域、候选集合与规则。删除最后一个目标与新增首个目标同等重要。

关系输入　[R44](#rel44) [R51](#rel51)

> Check = { q ∣ Read(q) ∩ Δ⁻ ≠ ∅ ∨ ∃ x ∈ Δ⁺ : MayMatch(q,x) } ∪ ChangedRules<br>
> Propagate = { q ∈ Check ∣ Answer₀(q) ≠ Answer₁(q) }

删除按旧读取记录反查。新增按查找范围、索引键和过滤条件匹配，包括曾返回空集的查询。将规则变化影响的查询并入复核集合。重算后，只向依赖变化输出的下游传播，读取集合即使答案不变也要更新。

**还需要什么** 上述简式要求删除已覆盖所有被检查的事实，新增有完整的范围订阅。R44 若只剩结果摘要就不够。否定、聚合、优先级以及新建查询须登记相应域变化。R51 没捕捉到的原始输入变化还需独立处理。

**缓存取舍** 反向依赖和范围索引跨次编辑复用价值高。一次更新的复核队列通常只活到该次发布。长久保存它的收益很低。订阅不全时扩大重验。

> [Incremental Type-Checking for Free](https://aronzwaan.github.io/assets/oopsla22-extended.pdf#page=14)  · §4.1、§6.2 图 15　非本地查询需确认，缺少传递查询记录可能错误复用。这里的集合式仅描述触发条件。<br>
><br>
><br>
><br>
> [Maintaining Views Incrementally](https://www.kirusa.com/inderpal/papers/sigmod93PubViewMaint930322.pdf#page=9)  · §7　递归删除需要重新推导，触发集合不能替代求解本身。

<a id="rel53"></a>

#### 查询与维护　R53　变化 → 影响 → 具体使用方

**Lean 已验证** [R53_correct 与 R53_reads](TriAI/E2EE.lean) 　从确定调用点与确定迁移目标计算绑定损失。遇到拆分时以使用点裁定选择目标，冲突时禁止确认损失。

充分输入表（另需相同活动域）　asOf · baseline · buildPath · byteSize · callArity · completeScope · envelope · expects · exported · fileIn · formalArity · judgement · lexical · manifestAt · memberOf · migrationAdvice · optionAt · parameterType · proposed · rangeAt · requiresFlag · scopeFile · scopeLink · spelling · targetUnit · validTarget

> R53 change oldUse ⇔ ex(old,new,decl,newUse,mapped,R48(change,old,new) and R11(old,decl,oldUse) and R49(change,oldUse,newUse,1) and chooseMove(change,decl,oldUse,mapped) and completeScope(new,newUse) and not R11(new,mapped,newUse) and not ex(other,R49(change,oldUse,other,1) and not other==newUse) and not R49(change,oldUse,newUse,0))

关联的外部字段　[Resolve](#fResolve) [Lineage](#fLineage)

先列公开接口的潜在破坏，再按目标工作区的实际版本及旧使用点筛选。新版本中已经解析失败的旧调用仍要出现在报告中。

从变化、旧新使用点、可见版本及对应关系恢复，失配的旧引用也须保留在比较域。

<a id="rel54"></a>

#### 查询与维护　R54　快照对 → 差异解释

**Lean 已验证** [R54_correct 与 R54_reads](TriAI/E2EE.lean) 　差异解释的证据分量，返回发生增删或适用条件翻转的来源，不声称唯一因果。

充分输入表（另需相同活动域）　asOf · baseline · enabledIn · envelope · manifestAt · proposed · scopeOf · statement

> R54 change claim ev ⇔ ex(old,new,mode,sign,R48(change,old,new) and R51(change,claim,mode) and ((R42(old,ev,claim,sign) and not R42(new,ev,claim,sign)) or (R42(new,ev,claim,sign) and not R42(old,ev,claim,sign)) or ex(ctx,scopeOf(ev,ctx) and (R42(old,ev,claim,sign) or R42(new,ev,claim,sign)) and ((enabledIn(old,ctx) and not enabledIn(new,ctx)) or (enabledIn(new,ctx) and not enabledIn(old,ctx))))))

关联的外部字段　[Envelope](#fEnvelope)

分开呈现程序变动、分析规则变化与新增观测。用相同规则重放旧输入可隔离知识库升级造成的差异。

差异与两侧解释联合产生。相同文本并不保证相同环境。

<a id="rel44"></a>

#### 查询与维护　R44　规则应用 → 读取 → 查询依赖

**Lean 已验证** [R44_correct 与 R44_reads](TriAI/E2ED.lean) 　从执行日志提取单项、范围和规则读取，包含空探测。完备性取决于记录所有实际读取。

充分输入表（另需相同活动域）　probe · queryStep

> R44 query dep ⇔ ex(step,kind,queryStep(query,step) and probe(step,kind,dep) and (kind==0 or kind==1 or kind==2))

关联的外部字段　[Policy](#fPolicy)

为了安全复用，随活跃推导保留规则版本、查询范围、依赖项和结果摘要，必须能表示空结果。丢失依赖记录就放弃对应缓存。

只影响复用效率。丢失时使对应缓存失效并重新读取。

<a id="rel70"></a>

#### R70　旧使用点消失

**Lean 已验证** [R70_correct 与 R70_reads](TriAI/E2EG.lean) 　旧使用点已消失。只有出现映射完整时，才区分删除与新版本绑定失败。

充分输入表（另需相同活动域）　asOf · baseline · buildPath · byteSize · callArity · completeOccurrenceMap · completeScope · envelope · expects · exported · fileIn · formalArity · judgement · lexical · manifestAt · memberOf · occurrenceKey · optionAt · parameterType · proposed · rangeAt · requiresFlag · scopeFile · scopeLink · spelling · targetUnit · validTarget

> R70 change ref ⇔ ex(old,new,decl,R48(change,old,new) and R11(old,decl,ref) and occurrenceKey(old,ref) and completeOccurrenceMap(change) and not ex(nextRef,occurrenceKey(new,nextRef) and R49(change,ref,nextRef,1)))

<a id="rel71"></a>

#### R71　潜在破坏的调用者

**Lean 已验证** [R71_correct 与 R71_reads](TriAI/E2EG.lean) 　契约潜在破坏。选出受不兼容接口影响的旧调用者，不声称存在实际故障。

充分输入表（另需相同活动域）　asOf · baseline · buildPath · byteSize · callArity · completeDomain · completeScope · envelope · expects · exported · fileIn · formalArity · judgement · lexical · manifestAt · memberOf · optionAt · parameterType · postCase · preCase · proposed · rangeAt · requiresFlag · scopeFile · scopeLink · spelling · targetUnit · validTarget

> R71 change oldDecl newDecl use ⇔ ex(old,new,R48(change,old,new) and R49(change,oldDecl,newDecl,1) and R11(old,oldDecl,use) and completeDomain(oldDecl,newDecl) and not R41(oldDecl,newDecl))

<a id="rel75"></a>

#### R75　迁移后失效的文档引用

**Lean 已验证** [R75_correct 与 R75_reads](TriAI/E2EG.lean) 　在映射与解析完整的范围内寻找迁移后失去对应目标的文档引用。

充分输入表（另需相同活动域）　asOf · baseline · buildPath · byteSize · callArity · completeDocRefs · completeOccurrenceMap · completeRanges · completeScope · docRange · envelope · expects · exported · fileIn · formalArity · judgement · lexical · linkToken · manifestAt · memberOf · optionAt · parameterType · proposed · rangeAt · rangeAtDoc · releaseNo · requiresFlag · scopeFile · scopeLink · sectionAnchor · spelling · targetUnit · textRef · validTarget

> R75 change frag obj ⇔ ex(old,new,R48(change,old,new) and R56(old,frag,obj) and ex(f2,R49(change,frag,f2,1) and completeDocRefs(new,f2) and not ex(e2,R49(change,obj,e2,1) and R56(new,f2,e2))) and completeOccurrenceMap(change))

<a id="rel83"></a>

#### R83　逐使用点迁移建议

**Lean 已验证** [R83_correct 与 R83_reads](TriAI/E2EE.lean) 　旧调用点有唯一被支持且未遭否定的目标，并排除声明级冲突。给出建议，不承诺自动修改后行为等价。

充分输入表（另需相同活动域）　asOf · baseline · buildPath · byteSize · callArity · completeScope · envelope · expects · exported · fileIn · formalArity · judgement · lexical · manifestAt · memberOf · migrationAdvice · optionAt · parameterType · proposed · rangeAt · requiresFlag · scopeFile · scopeLink · spelling · targetUnit · validTarget

> R83 change use dest ⇔ moveVote(change,use,dest,1) and not moveVote(change,use,dest,0) and not ex(other,moveVote(change,use,other,1) and not other==dest) and not ex(decl,old,new,R48(change,old,new) and R11(old,decl,use) and R49(change,decl,dest,0))

<a id="rel84"></a>

#### R84　迁移意见冲突

**Lean 已验证** [R84_correct 与 R84_reads](TriAI/E2EE.lean) 　提取逐使用点的正反冲突或多个迁移目标。需要裁定时保留所有选项。

充分输入表（另需相同活动域）　asOf · baseline · buildPath · byteSize · callArity · completeScope · envelope · expects · exported · fileIn · formalArity · judgement · lexical · manifestAt · memberOf · migrationAdvice · optionAt · parameterType · proposed · rangeAt · requiresFlag · scopeFile · scopeLink · spelling · targetUnit · validTarget

> R84 change use ⇔ ex(dest,moveVote(change,use,dest,1) and (moveVote(change,use,dest,0) or ex(other,moveVote(change,use,other,1) and not other==dest)))

<a id="rel85"></a>

#### R85　拆分后缺少迁移意见

**Lean 已验证** [R85_correct 与 R85_reads](TriAI/E2EH.lean) 　已知接口拆分但没有该使用点的正向迁移意见。不能从同名或相似度猜出该选哪一个。

充分输入表（另需相同活动域）　asOf · baseline · buildPath · byteSize · callArity · completeScope · envelope · expects · exported · fileIn · formalArity · judgement · lexical · manifestAt · memberOf · migrationAdvice · optionAt · parameterType · proposed · rangeAt · requiresFlag · scopeFile · scopeLink · spelling · targetUnit · validTarget

> R85 change use ⇔ ex(old,new,decl,d1,d2,R48(change,old,new) and R11(old,decl,use) and R49(change,decl,d1,1) and R49(change,decl,d2,1) and not d1==d2 and not ex(dest,moveVote(change,use,dest,1)))

<a id="agent"></a>

## 同一段文档分类不同，怎样保证结果可重放？

同一段文字第一次被提取为“设计理由”，第二次被提取为“兼容性约束”。若两次都只记录文档版本、提示词和模型名，库里看到的输入完全相同，按标签搜索和追问设计依据却可能得到不同结果。这个反例推翻了**旧字段在未固定 Agent 产出时仍然充分** 的结论。按答案区分历史的证明方法仍然成立。

> B = 版本化代码、文档、环境与外部事实　　P = 固定规则<br>
> Z₁,Z₂ ∈ Agent(B,P)　　 Z₁ ≠ Z₂<br>
> 若 ∃q. Answer(B,P,Z₁,q) ≠ Answer(B,P,Z₂,q)，则仅保存 (B,P) 不完备。

TriAI 将 Agent 的实际产出当作外部证据。Agent 可以提出新知识，确定性构建只消费已封存的记录。首次独立生成无法承诺一致。若只给相同 Git 提交就要求两次独立初始化完全相同，必须同时提供同一份结果清单，或让未冻结的建议留在正式答案之外。

### 生成、采纳与发布怎样衔接

1. **确定任务依赖。**  由任务类型、片段版本、上下文片段、检索命中的具体材料及顺序、符号候选、分类体系、提示模板、模型配置、工具结果和输出格式确定任务键。另登记检索范围，包括空集。不能只以文件名或文本摘要作为复用条件。

1. **复用已选结果。**  输入及范围未发生相关变化，沿用上个快照指定的结果，禁止重新抽样。依赖改变时旧标签仍属旧版，新版登记待分类。未冻结的运行不能改变已发布答案。

1. **独立记录每次提议。**  固定实际消费的结构化条目、原句范围、目标、推测标记及失败状态。重复提交按事件身份去重。相同任务的不同输出分别保留，不按完成时间选胜者。若结果冲突且没有明确选择，列为待裁定。

1. **冻结知识版本。**  清单明确列出参与本次发布的提议集合、采用项、否决项和待处理项。采用某次输出表示选定提议版本，不能把推测自动升级为作者原意。人工裁定也要带来源。晚到的结果通过新的证据差量进入下一份清单。

1. **统一增量求值。**  对比前后清单，把旧产出撤回和新产出加入同一次差量。重算依赖它们的分类、主张、决策、索引与解释。按稳定身份去重，规范化集合顺序，冲突并列。检查引用闭合后原子发布。整条流程只有一套构建语义。

### 确定性保证的边界

> Iᵥ = (Bᵥ, Pᵥ, 冻结提议集, 采纳与否决, 覆盖与时间边界)<br>
> Kᵥ = Canon(Eval(Iᵥ))<br>
> Canon(Inc(Kᵤ, Diff(Iᵤ,Iᵥ))) = Kᵥ

**条件与证明。**  上一快照正确，输入可完整恢复，规则不读取未登记的时钟、随机值或在线结果，失效范围涵盖所有可能变化。先固定本次清单，再按依赖分量归纳。未失效分量的全部输入相同，复用不改变结果。失效分量读取相同的新前提，并按同一确定规则求解，递归部分取同一个规定的不动点。最终按稳定键规范化，因此合法调度顺序不影响逻辑答案及其证据。证明不要求缓存布局或运行耗时相同。

**反例。**  若由最先完成的任务决定标签，调换两个工作线程的返回顺序就能改变答案。即使最终结果排序固定，也无法补回丢失的另一个标签。因此发布输入必须显式确定，超时、缺项与裁定变化都应进入清单。

> [Elnozahy 等 · A Survey of Rollback-Recovery Protocols in Message-Passing Systems](https://www.cs.utexas.edu/~lorenzo/papers/SurveyFinal.pdf) ，摘要与日志恢复部分。论文讨论记录足以重现非确定事件的信息。这里借用该思想冻结实际产出，论文没有证明语言模型本身可复现。<br>[Mokhov 等 · Build Systems à la Carte](https://www.microsoft.com/en-us/research/wp-content/uploads/2018/03/build-systems-final.pdf) ，第 1–2 节。借用任务依赖与重建策略的区分。以上任务键和发布语义为 TriAI 的设计选择。

[查看发布记录字段](#fPublication) 　 ·　 [查看双向失效与恢复验收](#diff)

<a id="diff"></a>

## 增量更新、查询与恢复

### 一份事实如何连接多种知识

版本选择指向文件出现，文件出现指向源范围。同一份内容在不同模块下可以绑定不同声明。声明、调用点、协议字段、运行事件拥有各自的局部身份。跨版本延续用有来源的关系连接，避免以改名覆盖旧身份。

> Claim = (主体，谓词，客体，条件，语义版本)<br>
> Evidence = (来源，锚点，方向，适用范围，有效区间，获知区间)<br>
> Application = (规则，带角色的前提组，结论，适用上下文)

一次规则应用中的前提必须共同成立，不同应用可以各自支持同一结论。删除证据时沿应用组撤回，不能把一组联合前提拆成独立支持。多输入调用、消息聚合、冲突证据均按这个方式关联。派生证明可以重建，外部来源及其适用性必须可恢复。

### 同一份 diff 如何穿过文档、代码与决策

从版本清单同时取出源码、文档、外部裁定和已固定的 Agent 输出。按变更的片段、符号和条件查读取记录，重新运行对应的分析，再按相同发布条件提交。分类任务没有返回时保留“未分类”。后续补标作为新的证据差量进入同一流程，不能悄悄改写旧快照。

> AffectedDocs = DirectEdits ∪ ReverseReads(删除或改变的对象) ∪ MayMatch(新增对象) ∪ PolicyChanges<br>
> AffectedCode = Targets(旧主张 ∪ 新主张) ∪ Consumers(变化的约束)

**API 更名，文档没改** 　R49–R50 对齐新旧声明 → R56 找回旧版引用并重新解析 → R57 检查示例 → R64 标记失效链接。原设计理由仍跟随原始决策，新对象的适用性另行判断。

**只改规范或需求** 　R55 选择适用版本 → R60 比较前后义务 → R41 检查是否削弱保证 → R53 反查使用点、测试和迁移文档。仅纠错字且规范化含义相同时，只更新证据位置。

**设计假设变化** 　R62 从假设反查选择和关联实现 → R63 检查是否有替代决策 → R64 发起复议。原来选择它的理由仍属历史记录，当前继续采用的依据可能不足。

**Agent 补标或人工纠正** 　R61 先定位到原片段版本。若片段已经改变，保留旧建议并重新核对新版本。更新分类、选项配对和 R46 证据状态，只有目标或义务变化时才传播到代码分析。

**返回结果分开判断。** 适用性分为适用、版本不符、未知。目标分为已定位、已消失、未解析。内容分为范围内已验证、存在冲突、证据不足。复核状态单独记录。因而一份历史文档可以在旧版本正确、在当前版本不适用，也可以只失效一段示例。

### 一次 diff 的正确性标准

> Observe(Inc(K(h), u)) = A(δ(h,u))

左侧是更新后的可见答案，右侧是同一语义对新历史的直接定义。右侧只作为正确性标准。系统只有一套构建规则，无需语言统一 IR。

1. **比较输入。** 对两份清单逐项比较业务来源与 Agent 发布记录。即使源码无变化，分支重指、装载变化、采集范围更新和证据撤回也产生差量。修改按撤旧、加新处理，历史区间仍可查。

1. **定位所有可能失效的查询。** 删除检查旧读取，新增检查可能命中的范围。特别登记空结果、遮蔽、重载候选、负条件与聚合域。若只记上次胜出的声明，新增更近的同名声明不会触发复核。

1. **重新求解。** 按依赖分量处理。正递归分量从仍有外部支持的种子恢复最小不动点。否定和聚合只在下层稳定后计算。无确定求解语义时标明未决，不用遍历顺序打破歧义。

1. **比较并发布。** 逐项比较结果、条件、证据和覆盖范围。答案不变时也更新读取记录。仅当所有受影响分量稳定后才让新快照可见，旧引用继续指向旧快照。

> **删除反例。** 有外部事实 a，规则 a→b 与 b→a。撤掉外部 a 后，互相计数会错误保留 a、b。由空种子求最小闭包得到空集。若 b 另有独立来源，则两者都应保留。只存最终边或一棵最短证明不足以安全撤回。

**等价性证明。** 假设有效输入和规则版本均可恢复，失效范围覆盖所有可能变化，未触发的分量读取值及范围不变。对分量依赖图按拓扑序归纳。前驱与参照结果相同，未受影响分量可复用，受影响分量使用相同输入和同一确定求解器，所得正规化输出相同。分层内有限单调递归取最小不动点。故所有问题相同。若规则依赖未登记的时间、网络或随机输出，该证明无效，需固定结果或报告缺口。

> **研究依据** [Incremental Type-Checking for Free ↗](https://aronzwaan.github.io/assets/oopsla22-extended.pdf#page=14) 　Zwaan、van Antwerpen & Visser，2022 · §4.1、§6.2 图 15、§8.1 图 18<br>会被外部扩充的作用域需要确认查询。图 15 展示间接确认可能漏掉失效，图 18 展示同名重载误匹配。 **TriAI 取舍** 保留跨单元查找的实际范围和类型信息，不能只记上次选中的目标。<br>
><br>
><br>
><br>
> **研究依据** [Optimised Maintenance of Datalog Materialisations ↗](https://arxiv.org/pdf/1711.03987#page=6) 　Hu、Motik & Horrocks · §4.1–4.2 定理 1<br>DRedᶜ 分开维护递归与非递归计数。固定分层规则并满足初始计数条件时，更新后的物化事实等价于重算。 **TriAI 取舍** 相同的事实集不保证解释树相同，规则变化也不在该定理的直接保证内。<br>
><br>
><br>
><br>
> **研究依据** [DBSP: Automatic Incremental View Maintenance for Rich Query Languages ↗](https://arxiv.org/pdf/2203.16684#page=5) 　Budiu 等，2022 · §4.1，定义 4.1–4.3<br>用带整数权重的有限集合表达增删，去重操作根据权重是否大于零判断存在。 **TriAI 取舍** 区分某条依据消失与最后一条依据消失。权重不是可信度。

### 关系、图与向量各承担什么

**历史与证据采用带限定的关系**

版本、适用域、时间、角色和多元组直接参与连接与差分。源文本和需要查询的制品内容由库内归档承载。快照共享相同的内容对象。

**遍历采用图视图**

调用、值流和演化形成可遍历的边。规则应用和事件父集作为独立节点。向量只辅助发现文档和候选，不能单独恢复唯一绑定、精确版本或因果证据。

> **研究依据** [SQLGraph: An Efficient Relational-Based Property Graph Store ↗](https://research.ibm.com/publications/sqlgraph-an-efficient-relational-based-property-graph-store) 　SIGMOD，2015 · IBM Research 摘要<br>以关系存储承载邻接信息，部分图查询可转为 SQL。 **TriAI 取舍** 图查询与关系存储可以共存。论文未比较 TriAI 的实际工作负载。

### 什么时候值得物化

> 净收益 = 命中次数 × (重算成本 − 读取成本) − 首次构建 − 更新维护 − 空间折算

在同一观察窗口、同一成本单位下比较。多个视图共享计算时按组合的边际成本评估。优先测量名称范围查询、反向使用点与过程摘要，长尾切片和全部路径按需生成。没有工作负载测量前，逐项给出的缓存理由都是假设。

**验收方法。** 按每个列位的双历史见证构造输入，检查可观察答案是否确实不同。再对同一终态分别应用分批、合批及合法的独立更新重排，比较有序规范化答案和证据。断开代码仓、外部文档与模型服务，清空临时缓存，重新查询八类问题并展开证据原文。打乱 Agent 返回顺序、重复投递相同记录，固定同一发布清单，核对答案和证据。最后仅从知识库备份恢复并复查历史快照。若不同顺序改变了获知历史，则它们并非相同终态。这些是验收条件，尚未在 TriAI 实现上实测。

<a id="min"></a>

## 怎样检验知识是否完备

以下证明用来发现信息缺口和等价编码。它服从脱仓查询和历史可重放的要求。这里的历史 h 包含每次发布实际纳入的 Agent 产出和裁定，更新串也包含证据差量。

### 定理一　最少需要保留哪些区别

把保存方案写成函数 K。若只用 K(h) 就能恢复所有答案，称 K 信息完备。用 X ≼ Y 表示 Y 相同必导致 X 相同，即 X 所需的区分能力不超过 Y。

> K 完备 ⇔ ∀h,h′. K(h) = K(h′) ⇒ A(h) = A(h′)<br>
> h ≡ h′ ⇔ A(h) = A(h′)　　　　　 M(h) = [h]<sub>≡</sub>

**下界。** 若 K 混淆两个答案不同的历史，任何读取相同 K 的函数只能给出一个结果，至少答错一次。因此 M ≼ K。

**充分性。** 每个等价类中所有历史给出的答案相同。取任一代表作答都得到同一结果，因此 M 本身完备。任意另一个最小表示与 M 互相决定，在可达值之间存在双射。若有限域有 N 类，固定长度无损编码至少需 ⌈log₂ N⌉ 位，给每类编号可以达到这个信息下界。

> [Nash、Segoufin 与 Vianu · Views and Queries: Determinacy and Rewriting](https://lsv.ens-paris-saclay.fr/Publis/PAPERS/PDF/NSV-tods10.pdf#page=6) ，§2，命题 2.1 前。论文用相同视图是否决定相同答案刻画决定性，并区分它与特定语言中的可重写性。这里把单个查询换成全部答案向量。等价类证明给出信息下界，并未提供一个可高效计算的编码器。

### 定理二　继续接收 diff 时，今天答案相同可能还不够

约定更新只交付差量及其适用条件。K 仅包括知识库自己持有的对象。更新可从仓库导入差量，查询不能回读仓库。δ(h,t) 表示应用有限更新串 t 的结果，非法更新进入可辨识的失败状态 ⊥。空串 ε 合法。

> h ≡<sub>Δ</sub> h′ ⇔ ∀t ∈ U*. A(δ(h,t)) = A(δ(h′,t))<br>
> M<sub>Δ</sub>(h) = [h]<sub>≡Δ</sub>　　 M ≼ M<sub>Δ</sub>

**必要性。** 两份相同的持久状态接收同一串更新，每一步都只能得到相同状态。若存在一个后续问题可区分它们，就无法同时正确。取 ε 又得到定理一。

**充分性。** 若 h 与 h′ 等价，则任意一步 u 之后，对任意 t 使用原定义中的串 ut，答案仍相同。因此更新 [h] ↦ [δ(h,u)] 与代表选择无关，按更新长度归纳即可。这是本文对持续维护情形的推论。

**严格变大的条件。** 设两个工作区的未提交覆盖层只在未激活文件的函数体上不同，当前仅允许查询生效范围，也不返回覆盖层内容摘要。一次只改开关的更新让文件生效，调用目标随即不同。若允许现在就查询所有配置，或更新总附完整新文件，这个反例便不成立。

### 定理三　怎样检验一个具体保存方案

先选可独立保留的候选投影 P₁…Pₙ，例如库内归档引用、部署快照或消息关联。对每一对可区分历史，列出能识别差异的候选。求一个集合，命中所有这些差异。

> D(h,h′) = { i | Pᵢ(h) ≠ Pᵢ(h′) }<br>
> I 完备 ⇔ ∀ h ≢<sub>Δ</sub> h′. I ∩ D(h,h′) ≠ ∅<br>
> I* ∈ arg min<sub>I 完备</sub> Cost(I)

漏掉一对就违反定理二。全部命中则保存值相同必然意味着任何后续答案相同。若有空差异集，整个候选库都不够。单元素差异强制保留对应候选。若每个已选候选都存在仅由它命中的一对，则无法再删任何一项。**不可再删、项数最少和成本最低是三个不同命题。**

> [Pawlak 与 Skowron · Rough sets and Boolean reasoning](https://bcpw.bg.pw.edu.pl/Content/1970/PDF/RS-BooleanReasoning.pdf#page=3) ，第 43–44 页，表 2 及约简示例。论文以辨识矩阵和布尔函数寻找不可约属性集。这里仅对最终答案可以区分的历史对建约束，并扩展到未来更新。有限测试样本只能验证样本域。

#### 手算一个有替代来源的最小解

固定其他知识，仅有两项可独立变化的答案 u、v。库内归档 A 可恢复两者，投影 B 只恢复 u，C 只恢复 v。仅变 u 得到 {A,B}，仅变 v 得到 {A,C}，两者都变产生的约束已被前两条覆盖。

> (A ∨ B) ∧ (A ∨ C) = A ∨ (B ∧ C)

所以 {A} 与 {B,C} 都不可再删。若成本分别为 5、1、2，项数最少选 A，成本最低选 B 和 C。数值只用于证明区别。若未来一次更新需要归档里的第三项，必须增加新的约束。

### 定理四　从“整组不能删”降到“一个列位不能删”

把每种外部事实看作集合关系 R，每次出现带共用限定列。固定断言引用用稳定的外部槽位关联，不把被测属性的副本偷偷放入键里。记 B 为所有来源的联合状态，π<sub>−R.c</sub> 只从关系 R 删去 c 列，保留其余关系及列。派生视图一律先移除，以免拿缓存证明它自己的输入不必要。

> c 可删 ⇔ ∀ B,B′. π<sub>−R.c</sub>(B) = π<sub>−R.c</sub>(B′) ⇒ B ≡<sub>Δ</sub> B′<br>
> c 必需 ⇐ ∃ B,B′,q. π<sub>−R.c</sub>(B) = π<sub>−R.c</sub>(B′) ∧ Ans(B,q) ≠ Ans(B′,q)

**证明。** 第一式把定理二应用到删列后的状态。第二式取空更新串就能推翻第一式。若每列均有反例，则删除任意非空列集也失败，因为再做投影不能重新区分已混淆的历史。反方向，若 c = g(其余列，库内归档)，先还原 c 再求值即可。即使不能还原原值，只要能还原它对全部当前及未来答案的影响，也允许消去。

**注意键约束。** “一个事件号只有一个实例”只约束同一数据库内的行。两份合法数据库完全可以让相同事件对应不同实例。除非保留了能跨历史取回实例的映射，否则函数依赖本身不能充当解码器。

> [Views and Queries: Determinacy and Rewriting](https://lsv.ens-paris-saclay.fr/Publis/PAPERS/PDF/NSV-tods10.pdf#page=6)  §2 给出视图决定查询的判据。本文把投影直接代入该判据。[Stanford CS103 · Lecture 15](https://theory.stanford.edu/~trevisan/cs103-14/lecture15.pdf)  定义 3 和引理 4 用可区分输入建立状态数下界。本文以相同后续更新串区分历史，允许多值答案和无限状态。字段设计与以下反例均为 TriAI 推论。

### 把一个字段拆到底，什么时候可以停？

命名空间、对象号和版本若分别有意义，则引用按这些分量展开。两个库都有局部名 f，改库改变提供方。一个库有两个版本的 f，改版本改变签名。版本内有 f 和 g，改对象号改变目标。这三对见证分别要求可恢复三种区别。若全局引用可唯一解码三者，只保留该引用。下文“文件出现”“请求位置”“报告锚点”等均按这个原则复用端点，不再复制一套字段。

字节串、逻辑式、类型布局和规则定义不是可以任意塞入其他事实的容器。它们分别限于文件内容、约束谓词、单项 ABI 描述和可重放的规则。位置以字节计，时间取半开区间。对带条件的值，固定其余输入 r，比较它们在所有可接受上下文里的可观察行为。

> x ∼ᵢ y ⇔ ∀r,t,q. Ans(δ((r,x),t),q) = Ans(δ((r,y),t),q)

在独立槽位、合法值域为直积、更新仅整槽覆盖或清空时，每槽保留 [x] 即足够。逐槽换成等价代表，答案不变。若不同状态的某一槽不等价，用公共更新把其他槽覆写成区分它们的 r，再施加见证 t 即可区分。因此在这个子模型中，等价类向量恰好达到信息下界。带外键限制、不可改历史或局部文本差量时，上述覆写可能不合法，须回到定理二。

**三个具体结论。** 只按有限请求域判断路由且不问原文时，条件的最小值是允许请求集合。两集合之差里的一个请求就是反例。只比较查找优先级且更新不引用数值位次时，严格顺序足够，间距可删。若允许按任意字节位置做带旧值校验的 diff，任意不同字节都可用一次校验区分，长度差异可用越界校验区分，此时必须能恢复原字节。无此更新约定时，不能由一次函数名变化证明所有空白也必需。

### 文档知识能否复用现有字段？

文档、概念、主张和决策都能独立查询。它们的持久化可复用现有关系。对给定文档版本 d、代码输入 B 和解析策略 L，若 z = F(d,B,L) 且 F 可确定重放，删除 z 不影响答案。若两个历史的 d、B、L 相同而 z 的裁定不同，必须保留外部差异。

**文档版本与片段** 　[File](#fFile)  保留可恢复的文档修订。章节树、标题、普通链接、围栏语言和片段范围由原文解析。外部给出的段落标记和不可恢复的批注位置用 [Span](#fSpan) 。外部页面只存可变网址无法恢复旧内容。

**概念与决策身份** 　未裁定时用有版本的定义位置作为局部身份。两个同名术语在一段历史中由维护者确认同义，在另一段中明确区分。其余文字相同，跨库查询命中集合不同。用 Statement 保存独立命名或映射，用 Lineage 保留人工指定的延续关系。

**文档适用范围** 　同一规范可能仅适用于 v1，也可能同时覆盖 v2。查询 v2 的义务不同。原文未载明的范围用 Statement(文档版本, APPLIES_TO, 目标范围, 极性)。[Envelope](#fEnvelope)  的时间边界不能代替代码版本范围。

**分类、理由和否决** 　同样的原文和代码，维护者可能确认或否认“理由 r 针对方案 o”。删掉极性便混淆两种历史。若删掉所指选项，反对甲与反对乙也无法区分。用 [Statement](#fStatement)  保留有来源的关系，区分原文陈述、Agent 提议和人工裁定。来源锚点关联各自的不可变记录。分类或推测不能替代决策原文。

**可重建与不可重放的输出** 　向量、相似度、分段和可重放标签作为缓存。凡进入快照的 Agent 建议，都须保留实际产出、依赖范围和采纳记录。参见[确定性构建](#agent) 。

这里的最小性依赖于已保存的关系类型和来源记录。若只有一个匿名分数，无法区分“人工确认”与“模型猜测”，就必须补入来源角色。角色由可辨识的来源记录恢复，或明确编码为不同的主张类型。外部记录同样计入信息成本。

### 脱仓查询的充分条件与限制

**外部边界。** 分析只读取知识库自身保存的发布记录、事实、实体关系与内容对象。环境、编译参数和不可重生的代码生成结果分别作为 Option 或 File 与 Input 的输入。规则定义含语言、求解范围、外部摘要与固定的判定约定。每个外部事实附 Envelope，来源锚点是精确到记录的可引用位置，允许用共享记录表等价表达。缺失限定使用固定默认值。Coverage 的采集范围由对象、事件类别及适用区间限定，分别改成另一个对象、类别或区间都会使原范围失去覆盖。查询参数不计入常驻事实。

**构造。** 按双时间过滤记录，从 Select、Build、File 与外部解算还原有效输入。按 Policy 提取语法并联合求解绑定、类型与影响。跨界用 Load、Export 和 Origin 绑定原生符号，用 Deploy、Route、Resource 和 FieldMap 限定通信。Event、Cause、Effect 恢复观测链。Clause、Statement、Check、Counter 和 Lineage 还原独立主张与验证。文档复用同一套来源和解析上下文，按 R55–R85 恢复片段、主张、决策和双向追踪。Parent 给出历史基线，Span 和来源锚点定位证据。R55–R85 使用发布清单中指定的提议与裁定，不再生成。若两个状态在这些输入上相同，按算子依赖顺序及递归不动点归纳，八类答案相同。更新同样只作用于这些可恢复输入，故下一状态也相同。

> K = 库内事实与原文 ∪ 实体关系 ∪ 已封存的证据与发布清单<br>
> 查询结果 = Query(K,q)　　 清空临时缓存仍能查询 K

**最小性范围。** 在允许外部事实独立变化、没有替代副本、只做全局删列的模型内，每个有效的删列反例都说明相应区别必须可恢复。该结论不能推出加入 Agent 后的模式全局最小，也不能推出可删除所有能从代码仓重建的内容。限定列只证明这一类限定不能全局删除，未证明每条记录都要重复五列。相同值可以共享，孤立且永远不可查询的数据可丢弃。真实项目若具备额外约束，应先按每行的替代条件化简。

> **不能同时删去互相可恢复的两列。** 已知固定文件，结束位置 e 与长度 ℓ 在起点 s 已知时互相决定。保留 (s,e) 或 (s,ℓ) 均可。两者一起删掉，区间 [2,8) 和 [2,9) 无法区分。每次消去后都须在剩余集合上重新检验。

<a id="scopeLean"></a>

## 从初始事实到最后一次查询

给定初始库 B、查询 Q 和按提交顺序排列的补丁 D。C 从 B 开始逐次删除、插入和校验，非法更新保留原状态。查询进程只读取本地快照。

> execute(B,Q,D) = some true ⇔ valid(B) ∧ meaning(C,Q)<br>
> cached(update*(S,D)) = answer(commit*(S.db,D),Q)

第一式从输入开始，第二式排除了缓存中的假阴性和假阳性。初始库非法返回 none。合法库中返回 false 只表示该成员不成立。R65 等业务否定另需覆盖证明。

### 证明如何连接

1. [基础事实](TriAI/E2ECore.lean) 只提供活动域和有序列事实。路径闭包与存在路径的归纳定义等价。逐条展开上方关系可查逻辑公式与输入表。

1. [Business.sufficient](TriAI/Business.lean)  对组合查询做结构归纳。每个原子分别调用自己的正确性定理。规格和求值器来自同一规则，需求选取仍需独立审查。

1. [Support.support](TriAI/Support.lean)  把 85 条读取定理接入复用判定。域相同且脏表与依赖无交集才复用，空结果和否定也受此约束。

1. [System.rebuild 与 fromInput](TriAI/System.lean)  对任意有限更新序列证明增量答案等于提交终态重算。不同调度只有在提交到相同事实库时才得到此保证。

### 独立检查哪些业务错误

[唯一绑定](TriAI/Binding.lean)  排除同一引用的两个确定目标。[路由](TriAI/Routing.lean)  检查部署、操作或同一资源的重叠字节。[本地接口](TriAI/Interop.lean)  检查给定适配器条件下的连接。[约束](TriAI/Constraints.lean) 、[配对返回](TriAI/Balanced.lean) 、[多前提推导](TriAI/Horn.lean)  各有独立的有限求解证明。

System.witnessOfReason 要求同一理由有引文和正向证据且没有有效反证。chainExclusive 排除已证链与缺链同时成立。migrationUnique 排除同一使用点的多个确定迁移目标。Agent 的重新采样只能生成新提议，旧快照重放固定清单。

### 实现采用哪些约束

[字段反例](TriAI/FieldWitness.lean) 只证明对应列的删除会丢失答案。v1 保留完整基础输入。[globalMinimum](TriAI/Optimizer.lean)  只对给定有限世界、候选和成本求最优。[scanBounds](TriAI/Cost.lean)  给出调度探测次数上界 Q + 2Σd，Q 是计划数，d 是各计划深度，不含解析、校验或磁盘成本。

机器证明起于给定事实。适配器忠实性、原文真实性、发布持久性和并发隔离需要按[发布协议](https://github.com/ousc/TriAI/blob/main/spec/protocol.md) 验收。[逐项公理审计](./audit.txt) 只出现 propext、Quot.sound 和 Classical.choice。[复查源码和测试](https://github.com/ousc/TriAI/tree/main/lean)
