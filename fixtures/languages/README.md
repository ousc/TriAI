# 仓颉与 ArkTS 语法样本

在仓库根目录运行 `python3 fixtures/languages/check.py`。脚本只读本目录，使用 Python 标准库，核对四份原文的字节范围和两次重命名。它不加载语法库，也不验证编译器绑定。

## 样本约定

两种语言各有一对完整源片段。调用方 `resolve` 保持不变，被调函数从 `lookup` 改名为 `lookupAt`。前置中文注释用于区分 UTF-8 字节偏移和字符下标。源文件采用 UTF-8、无 BOM、LF。

[ranges.json](ranges.json) 记录从 0 开始、左闭右开的原文字节范围。声明和引用只取标识符，调用包含实参和括号，不含分号。先改引用再改声明，第二次编辑仍能使用原始偏移。对两次编辑分别应用增量解析后，最终结果应与直接解析 after 文件一致。

| 文件 | 被调声明 | 调用方声明 | 被调引用 | 调用表达式 |
|---|---|---|---|---|
| [仓颉原文](cangjie/before.cj) | [45,51) | [94,101) | [133,139) | [133,143) |
| [仓颉修改后](cangjie/after.cj) | [45,53) | [96,103) | [135,143) | [135,147) |
| [ArkTS 原文](arkts/before.ets) | [41,47) | [102,109) | [141,147) | [141,151) |
| [ArkTS 修改后](arkts/after.ets) | [41,49) | [104,111) | [143,151) | [143,155) |

## 语法候选与获取方式

下面的版本来自对应提交的 Cargo.toml，ABI 来自 src/parser.c 中的 LANGUAGE_VERSION。均为静态检查。尚未实测动态加载、解析结果或增量一致性。

| 语法 | 来源和固定提交 | Rust 入口 | 版本与声明 ABI |
|---|---|---|---|
| 仓颉 | [GitCode](https://gitcode.com/2301_81676461/tree-sitter-cangjie/tree/62cdce1d6b39e9397b25bd6993eae15823349997) `62cdce1d6b39e9397b25bd6993eae15823349997` | `tree_sitter_cangjie::LANGUAGE` | 0.1.0，15 |
| ArkTS | [GitHub](https://github.com/harmony-contrib/tree-sitter-arkts/tree/9a97c1e6ac93bc07732c15050a0e560bc63c8d78) `9a97c1e6ac93bc07732c15050a0e560bc63c8d78` | `tree_sitter_arkts::LANGUAGE` | 0.3.0，14，标签 v0.3.0 |

两个 Rust 入口都是 `tree_sitter_language::LanguageFn` 类型的常量，依赖系列 0.1，并提供 `NODE_TYPES`。接入时将常量转换为 Language，并检查 Parser::set_language 的结果。候选运行库 [tree-sitter 0.25.10 的头文件](https://github.com/tree-sitter/tree-sitter/blob/da6fe9beb4f7f67beb75914ca8e0d48ae48d6406/lib/include/tree_sitter/api.h) 声明兼容 13 至 15。这个范围只说明版本号匹配，实际加载仍需各平台验证。

- 仓颉的 lib.rs 位于根目录，构建脚本编译 src/parser.c，外部扫描器在 scanner.rs。节点线索为 functionDefinition 下的 funcName，以及 postfixExpression 中与 callSuffix 相邻的被调标识符。grammar/tree-sitter.json 标记 MIT，但该提交未附根 LICENSE，Cargo.toml 也缺少 license 字段。分发前需确认授权与应随包保留的声明。
- ArkTS 的 Rust 绑定在 bindings/rust。构建脚本编译 src/parser.c 与 src/scanner.c，后者还引用 common/scanner.h。节点线索为 function_declaration 的 name 和 call_expression 的 function。[LICENSE](https://github.com/harmony-contrib/tree-sitter-arkts/blob/9a97c1e6ac93bc07732c15050a0e560bc63c8d78/LICENSE) 和 Cargo.toml 均声明 MIT，分发应保留许可和版权声明。

后续在隔离的构建环境按上表仓库及完整提交获取，核对提交、生成文件与扫描器，审阅 build.rs 及依赖后再构建。保留提交和产物摘要，按目标平台预编译交付，用户端不需要 C 编译器。当前样本未包含第三方代码，也没有改动工作区依赖。

声明与调用的文本匹配只提供定位依据。缺失类型、未知宏、解析错误或扫描器失败的范围不得签发完整性证书。语义解析与证书仍需由语言适配器和编译器核对。
