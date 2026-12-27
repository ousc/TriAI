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

进程退出 0 代表采集完成。编译结果见 `success`，范围缺口见 `issues` 和 Rust 的 `Archive.gaps`。身份或工具校验失败时不生成交付目录。当前交给 `Pinned::observations` 归档，未生成类型、控制流或导入关系的投影，也未签发范围完整性证明。尚未使用 SDK 执行验收。
