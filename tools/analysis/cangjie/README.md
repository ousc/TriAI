# 仓颉编译器采集

采集器供 Linux、macOS 上的受信构建进程使用，需要 Python 3.11+ 和已登记的仓颉 SDK。只处理一个 UTF-8 源文件。用同一次编译的符号表、诊断和宏调试文件建立观测。无需运行 SDK 的环境初始化脚本。

```sh
python3 -I -B tools/analysis/cangjie/collect.py --policy "$POLICY" --output "$NEW_DIRECTORY" < "$REQUEST"
```

宏可能运行原生代码。宿主应使用独立的低权限构建环境，只挂载已授权的只读 SDK 和依赖快照，并隔离网络、凭据与其他仓库。采集器限制参数、运行时间与输出大小，临时目录本身不提供进程隔离。

## 宿主输入

从 Rust `Pinned::request()?.invocation()` 取得 `invocation` 对象。请求另含 `slot`（根仓为 null）、`path`（仓库相对路径的原始字节数组）和 `source_b64`（同一固定快照的原文，标准 Base64）。路径只参与身份核对。采集器使用私有目录中的 `input.cj`，不支持按文件名选择测试文件、多个源文件合编或依赖原始目录的宏。

宿主独立生成只读策略 JSON。以下字段须来自构建调度器、工具注册表和快照管理器。

| 字段 | 取值 |
| --- | --- |
| `home`、`runtime` | SDK 根目录、其下与本机匹配的运行库目录，均为规范绝对路径 |
| `frontend_sha256` | `bin/cjc-frontend` 实际可执行文件的小写 SHA-256。允许 SDK 自带的同目录 `cjc` 链接 |
| `sdk`、`version` | 不可变 SDK 身份、`Cangjie Compiler: ` 之后的完整版本。Invocation.producer 固定为 `cjc-frontend` |
| `workspace_fingerprint`、`commit`、`tree` | 已选工作区指纹与该文件所在仓库的提交、树标识 |
| `target`、`options` | 前端支持的目标三元组、有序参数数组。只接收成对的 `--cfg` 和内联 `key=value`，允许逗号分隔多项 |
| `roots` | 按解析顺序排列的对象数组，每项有逻辑 `name` 和已授权目录的绝对 `path`，名称序列对应 `module_roots` |
| `declarations` | 声明输入名到固定版本的映射。宿主负责核对挂载内容，空映射表示没有额外声明输入 |

## 报告边界

采集入口依据 SDK 的 `include/cangjie/Option/Options.inc` 与编译器源码 `src/FrontendTool/FrontendTool.cpp`、`src/Frontend/PrintSymbolTable.cpp`。使用 `--dump-symbols` 读取语义分析后的声明。`identifierPos` 按 `src/Lex/Lexer.cpp` 的一基字节列转换，必须与原文字节匹配。没有已解析类型的条目保留 `resolved_type: null`。导入声明不提供模块查找顺序，`modules` 留空。编译错误保留诊断并丢弃该轮声明。

`--debug-macro` 的 `.macrocall` 输出依据 `src/Macro/MacroProcess.cpp` 和 `include/cangjie/Macro/MacroCall.h`。只采用明确的输出边界和带文件、行列的宏头。原始范围仅覆盖能核对的 `@名称`，不包含参数。缺少锚点时保留 null，嵌套或破损边界只归档原文。此入口无法给出逐词来源，未使用 `--dump-macro`。

| 文件 | Rust 接收方式 |
| --- | --- |
| `native.json` | 将完整字节交给 `Observed.native`。保留调用参数、版本、退出状态、标准输出、标准错误和宏文件的原始字节（Base64） |
| `export.json` | 将完整字节交给 `Observed.export`，符合 `compiler::Export` |
| `generated.json` | 反序列化为 `Observed.generated` 的名称到 UTF-8 全文映射 |
| `receipt.json` | 对照 `Observed::receipt` 的紧凑 JSON 字节。宿主从独立可信通道认证后再调用 `Pinned::collect` |

进程退出 0 代表采集完成。编译结果见 `success`，范围缺口见 `issues` 和 Rust 的 `Archive.gaps`。身份或工具校验失败时不生成交付目录。默认交给 `Pinned::observations` 归档。尚未使用 SDK 执行验收。

## 可选的 LLVM 调试材料

宿主取得与本次编译身份、源文件、目标和选项一致的受信 LLVM 文本后，可在独立策略中提供 `llvm_types`。普通符号导出无法提供该材料。采集器不会搜索仓库中的 IR 或执行其中的指令。

| 字段 | 约束 |
| --- | --- |
| `path` | 已授权只读 LLVM 文本的规范绝对路径，单链接普通文件，最大 32 MiB |
| `sha256` | 受信构建记录中的 IR 原文摘要，小写十六进制 |
| `invocation` | 当前 `Invocation::fingerprint()` 的小写十六进制 |
| `filename`、`directory` | 调试信息中唯一匹配的 `DIFile` 两项原始字段 |

编译成功后，采集器把调试类型身份与同一文件、同一行、同名且唯一的声明对齐。局部变量和成员的类型通过元数据引用解析，显式注解另核对原文字节。继承需有直接基类记录与对应的源码位置。单层泛型要求参数名、位置、实参调试身份及原文同时匹配。跨文件、嵌套替换、指针包装和无法定位的声明不补写确定类型。

新增的 `types.json` 是类型事件，`type-keys.json` 记录局部编号、用途和原文字节区间。两者的摘要和 IR 原文随 `native.json` 认证。调用 `cangjie::types::deliver_llvm` 时，宿主从构建登记中独立取得 IR 摘要，核验采集回执，把声明和引用位置映射到词法分析已使用的身份，再核验事件和映射。缺失映射时停止投影。

控制流由独立的 `cangjie::control::deliver_llvm` 接收同次编译材料。每个目标只接一个有调试位置的函数，宿主核对函数链接名、声明范围、源文件、调用与报告摘要。支持直接分支、跳转、`invoke` 的正常和异常后继、返回、异常外抛及不可达终止。合成出口以声明末端的空区间标记。未支持的间接跳转、多路分支和缺少必要调试位置的图不交付。两种入口均不签发覆盖证明。

只有明确注解的变量共享同一个非模板调试类型节点时，采集器才会连接类型等式。调试行列本身无法确定成员绑定，内建字面量仍需要独立的类型声明来源。

### 受信前端的语义扩展

标准 SDK 仍按原流程采集。增强版由 SDK 维护者在 [PrintSymbolTable.cpp](https://github.com/Cangjie-Pub/cangjie_compiler/blob/main/src/Frontend/PrintSymbolTable.cpp) 中接入。将所需头文件放入该文件所在目录并分别引入，在 `PrintFile` 内输出 `path` 后、输出 `symbols` 前调用对应函数。每个扩展都从本次编译的同一棵语义树读取，输出独立的 JSON 字段。重新构建后，宿主须重新登记 SDK、编译器 SHA-256 和本次使用的声明版本。

| 头文件 | 调用 | 输出用途 |
| --- | --- | --- |
| `sema.h` | `Cangjie::TriAISema::Emit(file);` | 成员访问与基础类型 |
| `calls.h` | `Cangjie::TriAICalls::Emit(file);` | 调用位置与目标 |
| `imports.h` | `Cangjie::TriAIImports::Emit(file);` | 导入与外部声明 |

宿主设置 `semantic_types: true` 后，采集器从本次成功的 `--dump-symbols` 标准输出读取 `triaiSema`。仅接收当前文件内、接收者为简单变量且有显式类型标注的直接字段访问。字段和变量均需有唯一的声明位置。单层泛型按前端给出的参数与实参声明逐项核对。若另有 `llvm_types` 记录，其声明、注解区间、实参次序也须与前端一致。调用扩展单独通过 `sema_calls: true` 开启。

基础类型在 SDK 的 `declarations` 中按 `cjc.primitive/<TypeKind 数值>/<类型标记>` 登记不可变版本。字面量和显式类型标记须有同一个编译器类型编号。类型标记只提供源码位置，声明身份由宿主依据 SDK 登记解析。缺少任一条件时保留缺口。

交付使用 `cangjie::types::deliver_semantic`，传入增强版编译器摘要和可选 IR 摘要。宿主核验完整回执、源码位置对应的身份和独立 SDK 身份。联合采集时 `native.json` 保留原始调试类型事件，`types.json` 和 `type-keys.json` 绑定最终导出。

前端直接报告类型声明、封闭修饰、直接基类和类型形参。变量、字段、形参与函数结果的显式类型都按声明位置绑定。单层代换要求先取得字段自身的原始类型标注，再核对接收者和声明的泛型参数。仅同一非泛型声明或同一 SDK 身份产生类型等式。基类仅支持不带实参的直接引用。缺少声明的类型标注、跨文件字段和多层代换均不推断成员结果。

导入扩展的 `collect_exports` 需要同次单源包的受信 `.cjo` 摘要及声明观测。`verify_calls` 只核对明确公开的顶层非泛型命名导入调用，独立于作用域覆盖证明。

`cangjie::flow::deliver_llvm` 与控制流复用同一函数和操作身份。宿主独立确认 ABI 形参与源码形参的对应关系，隐藏参数留空。当前支持直接返回已知值、部分标量运算和指针选择的可能别名。编译有缺口时不签发纯运算依据。字段位置、单例、无条件覆盖和调用返回槽仍需额外材料。
