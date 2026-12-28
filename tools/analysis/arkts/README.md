# ArkTS 编译器报告导出

`export.cjs` 供已授权的 OpenHarmony ArkTS 1.x 编译进程调用。它读取当前编译器已经建立的程序和类型检查器，不启动编译、不读取仓库脚本、不加载其他 TypeScript 安装。ArkTS 2.x 前端不在本适配器的覆盖范围内。

## 接入位置

在 [ETS checker](https://github.com/openharmony/developtools_ace_ets2bundle/blob/master/compiler/src/ets_checker.ts) 完成建图、原始源文件仍在内存时，使用同一进程的 `globalProgram.builderProgram.getProgram()`。主机将实际的 `ts`、`program`、`file` 和下列字段交给 `require('./export.cjs').collect`。接口见 [OpenHarmony 编译器类型定义](https://github.com/openharmony/third_party_typescript/blob/master/src/compiler/types.ts) 和 [节点判定函数](https://github.com/openharmony/third_party_typescript/blob/master/src/compiler/factory/nodeTests.ts)。

| 输入 | 来源与约束 |
| --- | --- |
| `invocation` | 由 Rust 主机对 `Pinned::request()?.invocation()` 直接执行 `serde_json::to_vec` 得到的 Buffer。保留字段顺序和原始字节。 |
| `observed` | 已授权构建进程独立记录的 `sdk` 安装标识、`version` 编译器版本、`target`、`workspace` 快照指纹、`moduleRoots` 有序根目录和 `arguments` 有序参数。SDK 标识应绑定安装内容，版本字符串只用于核对编译器。 |
| `identify(file)` | 从编译输入管理器取出实际的 `slot`、仓库相对路径 `path` 和原文 `bytes` 两个 Buffer、`commit`、`tree`。根仓槽位为 null。当前文件必须可识别。对调用目标所在的其他 ETS 文件，未获授权或未纳入采集时返回 null。禁止从请求回填这些值。 |
| `generated` | 转换器确认没有生成物时传空数组。每项含 `name`、`text` 和按输出顺序排列的 `mappings`。映射的 `start`、`end` 与 `original: {start,end}` 均为半开 UTF-16 区间。缺少原始范围时传 null。转换器未报告清单时省略整个字段。 |
| `annotationIds` | 可选的主机字典回调。接收声明、显式注解、SDK 类型对象、名称与注解字节区间，返回当前上下文已分配的 `decl`、`node`、`ty` 三个不同的安全自然数。缺少匹配返回 null。类型展示文本不作为身份。 |
| `callIds` | 可选。接收 `{call,owner,declaration,signature,argumentTypes,parameterTypes}`，其中 `owner` 是所属函数，`declaration` 是 SDK 选中的目标。返回调用文件的 `{owner,site,reference,arguments:[{value,ty}]}`，实参按书写顺序排列。 |
| `methodIds` | 可选。接收 `{declaration,parameterTypes}`，返回声明文件的 `{declaration,static_dispatch,parameters:[{value,ty}]}`，形参按声明顺序排列。`static_dispatch` 必须是独立核定的布尔值。 |

## 模块与诊断

构建清单的 `external["declaration:" + 模块名]` 使用 `sha256:` 加上 SDK 所见声明源文件 `SourceFile.text` 的 UTF-8 小写十六进制摘要。主机从锁定的声明输入提前计算该值。导出时核对实际模块符号的声明文件，保留同一模块的多次出现，规范化报告中的模块名按源码首次出现去重。该顺序只适用于本文件的直接引用，不能用作搜索多个候选模块时的优先级。动态导入、合并声明跨多个文件、声明版本不符、无法定位的生成区间会留下缺口。

原文摘要覆盖源文件的实际字节。SDK 去掉 UTF-8 BOM 时将原文位置补回三字节。若已改写源文件且无法逐字节对应，导出终止。类型信息来自 `getTypeAtLocation` 与 `getTypeFromTypeNode`，对 any、unknown 和未解析符号保留未决状态。

## 调用定位

`native.calls` 按语法树先序记录有原始位置的 `CallExpression`。所有区间采用原文 UTF-8 字节偏移，左闭右开。调用侧和声明侧分别按各自文件补回 BOM。

| 字段 | 采集内容 |
| --- | --- |
| `span`、`callee` | 整个调用与被调表达式的区间 |
| `reference` | 被调表达式为标识符时的区间，其他情况为 null |
| `arguments` | 按源码顺序排列的实参区间 |
| `declaration` | 编译器选中的函数声明，含文件身份 `source_key`、原文字节摘要 `source_digest`、声明范围 `span` 和函数名范围 `name` |
| `gap` | 无法核实声明时记录原因，同时将 `declaration` 留空 |

导出器对直接标识符调用核对 `getResolvedSignature` 和解别名后的符号声明，要求单一签名、具名函数体、可识别的类型和已采集的 ETS 原文。重载、可选调用、动态派发、缺失类型或报告不完整时只保留能核实的调用位置。缺少原始位置的合成节点记入报告缺口。

跨仓核对时，先用目标文件独立生成的 `Invocation` 比较 `source_key` 与 `source_digest`，再按声明名区间核对目标。导出结果保留编译器的声明选择，导入途径和作用域完整性仍由各自的分析与验证步骤提供。

## 调用报告

在调用文件登记 `callIds`，在声明文件登记 `methodIds`。同一文件可同时提供两个回调。回调只查询已登记的本地 ID，使用当前程序的节点和类型对象。所有 ID 必须是安全自然数。调用方的 `owner` 与同一函数的 `declaration` 要一致。两端通过各自的字典解析到发布身份，局部编号可以不同。

实参的 `ty` 用于 `expects`，形参的 `ty` 用于 `parameterType`。仅在主机能为本次签名核实精确类型约束时返回映射。缺少身份、存在未建模的隐式转换或无法确定分派方式时返回 null。导出器将原因写入 `export.issues`，跳过该项。冲突的位置或所属函数身份会终止导出。

仅投影顶层具名函数及其函数体内的直接标识符调用。形参与实参必须一一对应。泛型、重载、默认参数、可选参数、展开参数等情形保留缺口。调用范围、被调名及实参来自调用文件。声明名及形参来自各自声明文件。跨文件时分两次采集。

有可用事件时，`calls` 返回绑定本次 `Invocation` 和最终 `export` 字节摘要的 Buffer。将该 Buffer 和本地字典独立授权后，作为 `Sidecar { kind: Kind::Calls, raw, dictionary }` 交给 `Pinned::project`。未产出事件时返回 null。存在部分事件仍须查看诊断，不得据此签发 `completeScope`。

## 类型与泛型

只传 `annotationIds` 时，`types` 仅记录显式注解。提供 `typeIds` 后，导出器还会对照同一检查器的基类、类型参数、实参和属性声明。该回调按 `kind` 查宿主已登记的身份。缺失时返回 null。

| kind | 输入与结果 |
| --- | --- |
| `type` | 输入名义类型 `type`、实际类型 `instance`、节点和范围，返回 `{id, sealed}`。封闭性需宿主独立确认。 |
| `node` | 输入 `node`、`role`、`span`，返回当前节点的安全自然数 ID。 |
| `substitution` | 输入继承节点、基类类型、按声明顺序的实参和范围，返回代换身份。 |

同时提供两种字典回调时，显式注解的三个身份必须一致。成员代换只处理当前文件内有显式注解和唯一声明的直接接收者。多层实例化、类型别名与未解访问留在缺口记录中。

## 控制与异常

可选的 `control` 由已授权的编译器控制流采集器提供。只有 ETS 类型检查器而无原始图时，省略该字段，返回的 `control` 为 null。

| 字段 | 约束 |
| --- | --- |
| `program`、`file` | 与本次采集相同的 SDK 对象。 |
| `target`、`fileId` | 目标与文件的本地字典 ID。 |
| `raw`、`complete` | 原始编译器图 Buffer 和覆盖状态。每次采集对应单个目标及一个共享出口。 |
| `exit` | `{id, role, lo, hi}`，后两项为原图中的半开字节区间。合成出口定位在源文件末尾。 |
| `operations` | 每项除出口的四个字段外，还需 `node`、`transfer`、`successors`、`exceptions` 和布尔值 `suspends`。节点须来自当前原始文件。 |

`successors` 是操作 ID 列表，`exceptions` 每项为 `{error, destination}`。未捕获异常需由编译器明确指定出口。`next` 和 `jump` 各有一个后继，后者还需 `label`。`branch` 和 `finally` 使用编译器列出的分支。`return` 的唯一后继是共享出口。`throw` 仅接受异常后继，`stop` 没有正常后继。`async` 和挂起点保留缺口，禁止跨入回调。图不完整时不发布 `exitOf`。

将返回的 `control` Buffer 与字典独立授权，按 `Kind::Control { target, file: fileId }` 交给 `Pinned::project`。主机在授权时核对原图与分支、异常表的对应关系。Rust 复核绑定摘要、来源区间、终止角色和缺口。

## 字段与过程值流

`flow` 和 `control` 一起提交。两者共用当前 `program`、`file` 和操作身份。没有获授权的原始控制图时，`flow` 返回 null，原因记入 `native.flowGap`。操作节点应定位到原始表达式、带初值的声明或返回语句。编译器标记和适配器识别的挂起点都保留缺口。

| 字段 | 宿主提供的内容 |
| --- | --- |
| `flow.complete` | 本次值流采集是否覆盖目标范围。 |
| `flow.identify({kind,node,symbol,span})` | 返回本地安全自然数 ID，缺失时返回 null。`symbol` 仅用于字段和标识符。 |
| `flow.prove({kind,node,operation})` | 可选。返回证明在 `control.raw` 中的半开字节范围 `{lo,hi}`，没有证明时返回 null。`singleton` 证明分配实例唯一，`unconditional` 证明无条件写，`pure` 覆盖该角色的全部操作。 |

`value` 与调用字典中的形参和实参身份一致。`object` 标识分配对象，`field` 绑定唯一字段声明。`slot` 是该次书写调用的返回值身份，不能与调用点共用或跨调用复用。为调用文件提供 `callIds`，为形参与过程返回提供 `methodIds`。将导出的 `flow` Buffer 和字典独立授权后通过 `Kind::Flow` 交付。

## 命名导入与跨仓重导出

将清单选项 `arkts.entries` 的原始 JSON 字符串传给 `entries`。每个条目是 `[slot,module,path]`，其中 `path` 相对于该依赖槽的仓库根目录。转发经过的模块也需在编译请求中提前绑定声明摘要。启用 `importIds` 时，主机根据传入的 `kind` 和原始节点查找本地字典。缺失身份时返回 null。

| kind | 输入与返回 |
| --- | --- |
| `reference` | 接收 `node,file,span,localName`，返回 `{reference,localScope}`。 |
| `export` | 接收 `key:{slot,module,name}` 与 `file,node,span`，返回 `{scope}`。 |
| `declaration` | 接收 `file,node,span`，返回 `{declaration}`。 |

导出器在计算最终报告摘要前收集转发模块。各份附属报告都绑定同一份最终 `export`。将 `imports` Buffer 作为 `Kind::Imports` 交给 `arkts::imports::project_named`，或先向 `Pinned::with_arkts` 提供宿主注册的语法，再调用 `Pinned::project`。主机核验字典和来源后，Rust 侧逐跳复核清单、快照与路径。循环、动态导入和多义路径留在 `importGaps` 及交付诊断中。导入路径和调用位置不构成范围完整性证明。

## 交付边界

主机用返回的 `file`、`source`、`native`、`export`、`generated` 构造 Rust 的 `Observed`。其中 `native` 为本次 SDK 接口观测的结构化字节，保留诊断、类型标志与模块声明摘要。`generated` 为名称到原文的 Map。由独立授权通道确认 `Observed::receipt` 后再交给 `Pinned::collect`。

可选的 `types` 是绑定 `export` 原始字节摘要的 `Kind::Types` sidecar。将它和主机字典一起独立授权，再调用 `Pinned::project`。这里不生成导入优先级、调用绑定或完整性证书。尚未使用真实 SDK 运行验收。
