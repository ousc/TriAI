# 单机知识引擎选型

[系统规范](README.md) · [存储设计](storage.md) · [查询与更新](protocol.md) · [逐项求值方案](evaluation.md)

本文记录基于 `98994b9` 的单机设计建议。验收以协议和 Lean 谓词为准。以下为静态分析，尚未实测数据库兼容性与性能。

> 审查发现 [R68、R69 与发布协议存在冲突](evaluation.md#r68-与-r69-的发布阻断)。两项在合规发布中恒空。该规则版本的产品发布仍受阻。

## 八个核心模块的复用边界

| 模块 | 首版复用 | 由 triAI 定义及验收 |
|---|---|---|
| 1. 工作区与版本快照 | [gix](https://docs.rs/gix/) 读取提交树，[notify](https://docs.rs/notify/) 提示变更 | 将分支解析为不可变修订，固定依赖槽、构建配置与输入指纹。比较两版时在同一发布中保留两侧快照和映射 |
| 2. 多语言分析 | [tree-sitter](https://docs.rs/tree-sitter/) 增量解析，[pulldown-cmark](https://docs.rs/pulldown-cmark/) 定位文档片段，编译器提供语义信息 | 按语言、语法版本和配置声明覆盖范围，直接输出带来源的基础事实。语法树本身不能证明作用域完整 |
| 3. 知识模型与身份 | [serde_json RawValue](https://docs.rs/serde_json/latest/serde_json/value/struct.RawValue.html) 保留原始值，[BigUint](https://docs.rs/num-bigint/latest/num_bigint/struct.BigUint.html) 处理自然数，标准 BTreeMap 管理有序映射 | 分离字典身份和普通数值。按类别及规范串的字节序，从历史最大 ID 与 255 的较大者之后连续分配。禁止复用，重放沿用原分配记录 |
| 4. 规则编译与查询 | [已有生成器](../lean/model/generate.py)、serde、[lbug](https://docs.rs/crate/lbug/0.24.0/source/src/connection.rs) 参数化查询 | 共用规则源，生成结构化求值计划，处理量词作用域、活动域、否定和结果排序。[执行细节](evaluation.md#规则来源与执行) |
| 5. 专用求解 | [petgraph](https://docs.rs/petgraph/latest/petgraph/algo/) 的遍历、强连通分量、支配树和并查集，标准 VecDeque 工作队列 | 补齐类型域与冲突判定、同调用点配对、规则饱和与见证。直接及间接使用这些算法的 29 项复用[四类算法](evaluation.md#四类可复用算法) |
| 6. 增量维护 | [System.footprint 与 reuse](../lean/TriAI/System.lean) 提供判定依据，Rust 固定长度位集合做依赖相交 | 每个原子用 160 位记录读取表，每表用 85 位记录受影响原子。编译时生成两份互逆映射，登记空探测。规则或活动域变化时重算 |
| 7. 蜜与回放 | [object_store](https://docs.rs/object_store/latest/object_store/)、[sha2](https://docs.rs/sha2/)、base64、serde | 保留全部来源、字节区间、生产者、审核对象及覆盖证书。只有来源变动也要刷新蜜。原文、审批决定和模型响应均从归档恢复 |
| 8. 并发、隔离与恢复 | [Tokio Semaphore](https://docs.rs/tokio/latest/tokio/sync/struct.Semaphore.html)、[CancellationToken](https://docs.rs/tokio-util/latest/tokio_util/sync/struct.CancellationToken.html)、标准 Arc 和数据库事务 | 限制在途任务，绑定读租约，检查旧写者、处理取消、按 parent 恢复。进程内引用只保护活跃读取，跨重启依赖持久化发布链 |

### 现成框架的取舍

首版用 `[u64; 3]` 表示 160 张表的读集，用 `[u64; 2]` 表示 85 项关系的反向影响范围。生成时检查容量，位号随规则版本绑定。无需再引入位图库。以下工具在出现对应需求后评估，均不列为首版必需依赖。

| 库 | 可复用的能力 | 暂缓原因 |
|---|---|---|
| [SCIP](https://docs.rs/scip/latest/scip/) | 导入已有索引器输出的符号和引用 | 只有接入提供该格式的语言时才需要，仍要核对提交、构建配置与覆盖声明 |
| [Datafrog](https://docs.rs/datafrog/latest/datafrog/struct.Variable.html) | 固定发布内单调关系的增量连接 | 反连接的右侧需要固定集合，跨版删除、嵌套否定和配对路径仍需专门处理 |
| [Salsa](https://docs.rs/salsa/latest/salsa/) | 缓存解析与提取工序 | 持久化历史与规范的读取范围仍需独立维护。先测量重复提取开销 |
| [ArcSwap](https://docs.rs/arc-swap/latest/arc_swap/) | 在读多写少的场景替换内存清单 | 先用短锁完成选版和租约登记。仅在该锁成为瓶颈时引入，仍要协调磁盘回收 |

## 进程与组件

桌面、CLI 和 Agent 共享单机服务。仓库协调器读取 Git，独立的构建与检索进程负责分析和本地向量化。精确查询进程只读已发布内容，无权访问源码仓、网络或模型。关闭窗口不终止服务。

| 环节 | 选型 | 交接条件 |
|---|---|---|
| 工作区 | gix、notify | 分支名只作入口。文件通知触发复查，[need_rescan](https://docs.rs/notify/latest/notify/struct.Event.html#method.need_rescan) 时重新盘点。无法确认输入时只提供明确标注的历史结果 |
| 语言和文档 | Tree-sitter、仓颉与 ArkTS 语法包、pulldown-cmark | 固定语法 ABI、工具版本和构建配置。缺失节点或语法错误影响的范围不签发完整性证书。用[原文字节范围](https://docs.rs/pulldown-cmark/latest/pulldown_cmark/struct.Parser.html#method.into_offset_iter)定位片段，转码必须可反查原字节 |
| 外部记录 | prost、serde_json | 解码协议和采集报告，保留部署、运行、尝试、父组及覆盖范围。输入或生产者变化时撤销相关证书并重新签发 |
| 本地检索 | [Tantivy](https://docs.rs/tantivy/)、[fastembed](https://docs.rs/fastembed/)、[LanceDB](https://docs.rs/lancedb/) | 安装阶段准备模型。全文与向量分别登记版本、分词器、模型和分段规则。禁止回退到旧发布，向量未就绪返回 `INDEX_NOT_READY` |
| 并行执行 | Tokio、tokio-util、[Rayon](https://docs.rs/rayon/)、[interprocess](https://docs.rs/interprocess/) | 本机套接字或命名管道。构建和查询分开限流，控制数据库线程与 Rayon 的总并行度 |
| 客户端 | [rmcp](https://docs.rs/rmcp/) stdio、clap、Tauri 2、React、TypeScript | MCP、CLI 和桌面共用查询入口。Skill 描述调用顺序，服务统一核对授权、版本、游标、取消与错误 |
| 验收 | tracing、tracing-subscriber、proptest、Criterion、Lean | 分阶段记录耗时与队列长度，默认不记录原文。用 [Loom](https://docs.rs/loom/latest/loom/) 可补测同步交错，磁盘中断单独验收 |

Rust 是核心开发语言。LadybugDB、部分语法包和本地推理运行时需要原生组件。安装包按平台携带依赖，构建机和用户机器的要求分开验证。

## 数据归属

**选用 LadybugDB 作为单机事务目录和图查询后端，Rust 负责规则求值。** 一个本地服务进程持有可写数据库，多个 Agent 通过本地接口访问同一份数据。查询期间仅访问本机已发布内容。无需独立的关系数据库、图服务或第二套 KV 索引。

| 数据 | 存放位置 | 读取与维护 |
|---|---|---|
| 版本、身份、事实、来源、审核 | LadybugDB | 按发布版本隔离，保存可逆有序参数与完整来源 |
| 源码、文档、报告、模型响应、人工裁定原文 | `object_store::local::LocalFileSystem` | 按内容键查找并核对实际字节，发布前确认每个引用都可恢复 |
| 图投影、路径摘要、求解结果 | 同版本派生索引或 Rust 内存 | 丢失时从当版事实重算，禁止用旧版索引补齐 |
| 全文检索 | Tantivy | 全文索引失效时可按当版字节扫描，未完成的搜索不得给出否定结论 |
| 语义检索 | 本地 LanceDB | 只产生候选，独立于 R01–R85。采用或否决的记录进入审核归档 |

### 协议与审核边界

用 [MapAccess](https://docs.rs/serde/latest/serde/de/trait.MapAccess.html) 逐键拒绝重复和未知字段，再按原始数字字面量检查无符号十进制。禁止经浮点或前端 Number 中转。规范身份串按[协议](protocol.md)独立编码，控制字符使用小写四位 Unicode 转义。跨端接口以字符串传递大整数，生成规范包时还原为整数。

Agent 只写提议区。每个任务冻结输入片段、工具输入、模型版本、提示和分类表。不同响应分别归档，审核记录关联原始输入、响应和决定，禁止用提议替代人工决定。发布只读取指定审核清单，拒绝项优先。R77 检查前保留全部任务状态，防止覆盖冲突。

### 本地对象归档

[object_store 的 LocalFileSystem](https://docs.rs/object_store/latest/object_store/local/struct.LocalFileSystem.html#method.with_fsync) 提供磁盘对象读写。以工作区归档根目录初始化，使用 `with_fsync(true)`。归档模块只接受内部生成的内容键。原文不做换行、字符集或 Unicode 归一化。

1. 用 sha2 计算原始字节的 SHA-256，作为查找键。通过 [PutMode::Create](https://docs.rs/object_store/latest/object_store/enum.PutMode.html#variant.Create) 写入，禁止覆盖。已有键命中要核对原字节，不同内容分配独立键。
2. 核对对象、字节长度和来源区间，持久化不可变发布包与补丁。对象写入与数据库事务分开完成，最后才在 LadybugDB 中切换 Head。切换前中断最多留下未引用对象。
3. 恢复时以已提交发布链为准。缺必需对象时拒绝交付该版，禁止联网补齐。清理仅处理已排除在建任务、保留版本和读租约引用的对象。
4. 库的父目录同步只在 Unix 执行。Windows 需独立验证断电后的目录项与恢复行为。仅开启文件同步不能证明整次发布可靠。

### 160 个输入签名

[逻辑输入](schema.md)定义 418 个有序参数位置。列角色和来源见[字段审计](field-audit.md)。表名区分大小写，只有语义上相同的实体才能共享图端点。

| 元数 | 表数 | 其中首列唯一 | 建议投影 |
|---|---:|---:|---|
| 1 | 14 | 0 | 成员集合 |
| 2 | 79 | 10 | 实体间关系可建边，数量或状态保留为值 |
| 3 | 41 | 1 | 带角色的关系，保留位置与顺序 |
| 4 | 11 | 0 | 父组、角色、事件等组成完整事实 |
| 5 | 11 | 1 | 路由、时间窗口、签名等按整条记录连接 |
| 6 | 4 | 0 | 保留完整区间、裁定或验证记录 |

148 个签名按 `(release, predicate, args)` 唯一，其余 12 个按 `(release, predicate, arg0)` 唯一。可分两类事实节点，使用 [LadybugDB 0.24 的复合唯一约束](https://blog.ladybugdb.com/post/ladybug-0-24-0-release/)。首列相同而尾部不同须拒绝。暂存时保留矛盾的任务状态供 R77 检查。多条来源可指向同一事实，最后一个来源撤回才删除事实。

原始参数按协议规范编码。相等比较可用规范编码，排序、区间与算术按自然数处理。开放时间上界超出有符号 64 位，常用字段可投影为 UINT64，超出机器宽度时由 Rust 精确处理。独立保存活动域和双向身份字典。物理节点编号不得参与答案或恢复。

## 并发与热更新

### 写入、切换和恢复

1. **构建**。先在短锁内检查预期 parent 和发布标识，首次初始化还须确认库为空。按来源差集先撤旧贡献再加新贡献。无法证明未受影响时重新提取该生产者的全部输出。按整行先删后增，同一行两者都有时保留插入。按 `BAD_PACKAGE`、`BAD_SOURCE`、`INVALID_BASE` 的次序检查输入。
2. **提交**。在发布锁外准备并同步对象、清单、补丁、审核决定与身份分配记录。在锁内再次核对预期 parent，再查重复发布标识，分别返回 `STALE_PARENT` 和 `DUPLICATE_RELEASE`。核对工作区目标代次和输入指纹，过时任务不得仅更换 parent 重试。事务内登记发布并切换 Head。提交成功后才开放新版读取，失败不动已发布缓存。
3. **失效**。删除与插入的表名并集为脏表。合取和析取取读取范围的并集，否定继承子项，存在量词合并所有实例。域或规则改变时全部重算。其余情况只复用读集与脏表不相交的答案，按新版重新关联蜜。
4. **恢复**。在隔离区按 parent 重放，逐版比较域、事实、来源、字典、分配历史、对象及审核清单。首个差异返回 `REPLAY_MISMATCH` 并保留当前发布。禁止重采样模型补齐历史。

### 读租约和取消

短锁内选定发布并登记租约。查询、分页、缓存和蜜回放绑定相同的发布、授权范围、规则版本与上下文。未知版本返回 `NO_RELEASE`。断线或过期时停止交付，授权变化后重新核验。未退出的任务单独持有引用。回收前同时检查历史保留策略、读者和构建任务。

遵循 [LadybugDB 并发模型](https://docs.ladybugdb.com/concurrency/)，每个可独立取消的任务独占一条连接。[lbug 0.24 的 interrupt](https://docs.rs/crate/lbug/0.24.0/source/src/connection.rs) 影响整条连接。按请求设置超时及并行度，等待执行退出、注销并排空旧取消回调、重置配置后才可归还连接。若无法确认回调已退出，丢弃连接。

[spawn_blocking](https://docs.rs/tokio/latest/tokio/task/fn.spawn_blocking.html) 启动后无法靠 abort 停止。Rust 工作队列要主动检查取消信号。共享计算只有在最后一个等待者离开时才中止，配额在任务真正退出后释放。超时或截断不缓存为否定结论。

## 验收顺序

先断开网络与源码仓，逐项比对 Lean、全量求值和增量结果。清空派生索引后重放包含否定的 explain，检查读取表的全部行和来源。再注入来源撤回、活动域变化、同父版本并发提交、对象落盘中断和切换期间长读，检查是否有混版或旧蜜。

正确性通过后，分别记录单点反查、宽扇出、深调用链、批量影响分析的冷读与热读延迟、并发吞吐、P95/P99、峰值内存和发布耗时。将数据库扫描、跨语言传输和 Rust 求解分开计时。
