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

## 交付边界

主机用返回的 `file`、`source`、`native`、`export`、`generated` 构造 Rust 的 `Observed`。其中 `native` 为本次 SDK 接口观测的结构化字节，保留诊断、类型标志与模块声明摘要。`generated` 为名称到原文的 Map。由独立授权通道确认 `Observed::receipt` 后再交给 `Pinned::collect`。

可选的 `types` 是绑定 `export` 原始字节摘要的 `Kind::Types` sidecar，仅涉及变量、属性和参数的显式注解。将它和主机字典一起独立授权，再调用 `Pinned::project`。这里不生成导入优先级、调用绑定或完整性证书。尚未使用真实 SDK 运行验收。
