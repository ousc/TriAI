# 语法源准入

每个 source.json 固定仓库、完整提交、版本、解析 ABI 和逐文件 SHA-256。LICENSE.upstream 随产物保留。只检查 Git 中的原始字节，不读取未提交的工作树，不运行第三方脚本。后续构建需要使用已核对提交的干净导出，不能改用本地工作树。这里没有编译、动态装载或验证语法树。

| 清单 | 绑定与构建输入 | 授权与用途 |
|---|---|---|
| [仓颉](cangjie/source.json) | jstzwj/tree-sitter-cangjie 0.0.2，ABI 14。bindings/rust/build.rs 编译 src/parser.c 和 src/scanner.c，Rust 入口 tree_sitter_cangjie::LANGUAGE | [MIT，XiaHan](cangjie/LICENSE.upstream)。采用此候选进行下一步装载验证。节点名为 function_definition 的 name 字段、postfix_expression 与 call_suffix |
| [仓颉隔离源](cangjie/quarantined.json) | GitCode 0.1.0，ABI 15。根目录 build.rs 编译 src/parser.c，外部扫描器为 scanner.rs | 只在 grammar/tree-sitter.json 中找到 MIT 标签，缺完整版权及许可声明。禁止分发，不能沿用另一仓库的许可 |
| [ArkTS](arkts/source.json) | harmony-contrib/tree-sitter-arkts 0.3.0，ABI 14。bindings/rust/build.rs 编译 src/parser.c 和 src/scanner.c，后者引用 common/scanner.h，Rust 入口 tree_sitter_arkts::LANGUAGE | [MIT，richerfu](arkts/LICENSE.upstream)。绑定采用 function_declaration 的 name 字段和 call_expression 的 function 字段 |

## 离线复核

准备独立的 Git 裸仓库，HEAD 需指向清单中的完整提交。以下命令从项目根目录执行，环境变量分别指向三份裸仓库。检查兼容区间沿用 [tree-sitter 0.25.10 头文件](https://github.com/tree-sitter/tree-sitter/blob/da6fe9beb4f7f67beb75914ca8e0d48ae48d6406/lib/include/tree_sitter/api.h) 的 13 至 15，另要求与各自锁文件完全一致。

```sh
python3 -B crates/analysis/grammars/verify.py cangjie/source "$CJ_REPO" --negative-tests
python3 -B crates/analysis/grammars/verify.py arkts/source "$ARK_REPO" --negative-tests
python3 -B crates/analysis/grammars/verify.py cangjie/quarantined "$CJ_OLD_REPO" --negative-tests
```

前两条应成功，第三条应因缺少授权文本失败。负例在内存中改变版本、扫描器、ABI、许可声明，并在适用时移除上游 LICENSE 或扫描器头文件。源码授权通过后仍需单独验证平台构建、扫描器行为与样本覆盖。
