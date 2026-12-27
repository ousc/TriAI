# 双语言分析器打包输入

`analyzer_inputs.py` 把正式构建的 `triai-analyzer` 和已获准的仓颉、ArkTS 语法包放到同一个暂存目录。工具使用 Python 3.11 或更新版本。仅 `probe` 会启动分析器和解析程序。

| 目标 | 二进制格式 |
|---|---|
| `x86_64-unknown-linux-gnu` | ELF x86_64，Deb 和 AppImage 使用同一目标 |
| `aarch64-apple-darwin` | Mach-O arm64 |
| `x86_64-apple-darwin` | Mach-O x86_64 |
| `x86_64-pc-windows-msvc` | PE x64，程序名带 .exe |

## 构建机

从仓库根目录操作。按[语法组件构建约定](../../crates/analysis/tests/grammar_distribution/README.md)准备对应目标的密封目录 `SEALED`。当前目标的 `REVIEW` 目录应包含独立审核的 `grammar-approval.json` 和 `grammar-notice.txt`。审批记录指定解析程序、语法清单、依赖锁和许可告知的摘要。保留原始授权材料。

在相应原生构建机编译分析器。路径中的目标三元组使用上表值。

```sh
cargo build --locked --release --target "$TARGET" -p triai-analysis --bin triai-analyzer
```

将 `ANALYZER` 指向该次构建的 `target/<目标>/release/triai-analyzer[.exe]`。从可信构建记录取得完整提交号、分析器 SHA-256 和审批记录 SHA-256。三个值分别传入 `COMMIT`、`ANALYZER_SHA256`、`APPROVAL_SHA256`。保留仓库文件原始字节和程序执行权限。下列命令使用 shell 变量，Windows 构建机可直接传入相同的位置参数。

```sh
OUT="$MATRIX/$TARGET"
python3 -B tools/analysis/analyzer_inputs.py prepare "$TARGET" "$ANALYZER" "$SEALED" "$REVIEW" "$OUT" \
  --commit "$COMMIT" --analyzer-sha256 "$ANALYZER_SHA256" --approval-sha256 "$APPROVAL_SHA256"
```

目标目录必须尚未存在。生成器复用 `stage_grammar.py` 核对两份语法来源、扫描器、运行库锁和授权，随后核对两个程序的目标文件头。输出包含以下内容。

- `inputs/bin/` 和 `inputs/programs.json` 提供分析器程序和单项程序记录。
- `inputs/assets/grammar/` 和 `inputs/resources.json` 提供解析程序、许可告知和单项资源记录。
- `analyzer.json` 记录本次输入、源码锁、运行库和四份样本的预期范围。标准输出给出该文件的 SHA-256，供受信构建流程留存和复核。

完整产品仍由[原有发布流程](../release/README.md)核对全部程序、依赖许可、目标签名和安装器。组装完整资源时应重新固定最终 `resources.json` 的摘要。此处的单项清单仅适用于本次暂存目录。

## 原生装载

从独立核准的记录读取 `RECORD_SHA256`。在同一提交的干净工作区使用 `validate` 可离线静态核对。执行 `probe` 时使用对应架构、未安装 C 编译器的干净系统，暂存目录仅允许受信账户写入。

```sh
python3 -B tools/analysis/analyzer_inputs.py validate "$TARGET" "$OUT" --record-sha256 "$RECORD_SHA256"
python3 -B tools/analysis/analyzer_inputs.py probe "$TARGET" "$OUT" "$OUT/probe.json" --record-sha256 "$RECORD_SHA256"
```

`probe` 校验临时副本，限制子进程 PATH，读取双语 ABI，接着通过 `triai-analyzer --parse … --staged` 核对两种语言修改前后的声明、调用者、引用和调用字节范围。成功后才创建 `probe.json` 并打印摘要。清空 PATH 只能限制工具查找，验收系统的软件清单应另行留存。

## 四平台汇总

在 `MATRIX` 目录下保留四个按目标命名的目录及各自的 `inputs/`、`analyzer.json`、`probe.json`。从受信构建和原生验收记录取得独立的 `PINS` 文件及其摘要，放在该目录之外。文件为 JSON 对象，四个目标名分别映射到包含 `inputs_sha256` 和 `probe_sha256` 的对象，依次对应两个记录文件。

```sh
python3 -B tools/analysis/analyzer_inputs.py matrix "$MATRIX" "$PINS" --pins-sha256 "$PINS_SHA256"
```

汇总会重新核对目标文件、提交、版本、运行库锁、ABI 和每份样本的实际范围。构建批次、工作流尝试号及制品身份仍按语法组件的 `matrix.py` 核对。
