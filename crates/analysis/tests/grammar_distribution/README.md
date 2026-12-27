# 双语解析组件

本目录提供预编译双语解析工具、构建机验收和桌面资源暂存入口。构建机使用 Python 3.11+，Python 3.10 环境需提供 tomli。用户端仅运行预编译程序。四种目标见 [CI 矩阵](../../../../docs/tasklist/ci-matrix.md)。

| Rust 目标 | 制品内程序 | 文件头 |
| --- | --- | --- |
| aarch64-apple-darwin | probe | Mach-O arm64 |
| x86_64-apple-darwin | probe | Mach-O x86_64 |
| x86_64-pc-windows-msvc | probe.exe | PE x64 |
| x86_64-unknown-linux-gnu | probe | ELF x86_64 |

## 固定构建输入

在本目录运行。按 [源准入](../../grammars/README.md) 准备只读裸仓库。export_sources.py 仅从指定提交导出锁内字节，校验扫描器、解析器、绑定、头文件与授权文本，拒绝覆盖已有目录。仓颉采用 jstzwj/tree-sitter-cangjie 0.0.2，ArkTS 采用 harmony-contrib/tree-sitter-arkts 0.3.0。两个源均含 MIT 许可。隔离候选的缺失授权不能沿用上述声明。

```sh
python3 -B export_sources.py cangjie "$CJ_REPO" "$BUILD/cangjie"
python3 -B export_sources.py arkts "$ARK_REPO" "$BUILD/arkts"
```

受信构建流程为隔离 runner 指定路径依赖 triai-analysis、上述两个干净导出及 tree-sitter =0.25.10；将 probe.rs 的绝对路径作为 [[bin]] 的 path，name 取 probe。使用同一份审核过的 runner 锁，在四台原生构建机分别构建。构建系统还需校验 runner 引用上述导出，路径依赖的 Cargo.lock 本身不记录源码摘要。

```sh
python3 -B preflight.py "$RUNNER_DIR"
cargo build --manifest-path "$RUNNER_DIR/Cargo.toml" --locked --offline --release --bin probe --target "$TARGET"
python3 -B bundle.py "$TARGET" "$DEST" --seal "$PROBE" "$RUNNER_LOCK"
python3 -B bundle.py "$TARGET" "$DEST" --static
```

seal 只对本次可信构建产生的文件使用。每个独立输出目录保留二进制、两份授权文本、runner 锁和 manifest.json。清单记录源仓库、精确提交、逐文件摘要、语法 ABI、运行库版本与校验值、程序大小和 SHA-256。省略 --static 时会执行该程序，须先由宿主核实其来源和授权。

## 运行验收

bundle.py 在空目录中仅复制程序，并将 PATH 限制在该目录。程序先运行两套内嵌语法测试，再由脚本逐份传入原始文件，与 [四份范围](../../../../fixtures/languages/ranges.json) 对照。独立程序接收最多 64 MiB 的 UTF-8 原文，输出制表符分隔的类别、起始和结束字节，位置从零开始，右端点不包含在范围内。diagnostic 表示解析缺口。程序只输出语法观察。

```sh
"$DEST/probe" --parse cangjie < ../../../../fixtures/languages/cangjie/before.cj
"$DEST/probe" --parse arkts < ../../../../fixtures/languages/arkts/before.ets
```

## 跨平台清点

静态检查不会启动任何候选程序。测试使用合成文件头。正式清点时，ROOT 下须恰有四个按 Rust 目标命名的目录。RECORDS 是从独立受信构建记录获得的四项 JSON 数组。每项字段为 target、commit、version、stage、run_id、attempt、artifact_id、sha256 和 manifest_sha256。单次构建须锁定同一提交、版本、阶段、执行号、尝试号与 runner 锁，四个制品 ID 互异。阶段取 internal 或 final。

```sh
python3 -B test_distribution.py -v
python3 -B matrix.py "$ROOT" "$RECORDS" "$COMMIT" "$VERSION" "$STAGE" "$RUN_ID" "$ATTEMPT"
```

## 桌面接入

stage_grammar.py 生成符合 [桌面暂存约定](../../../../tools/release/README.md) 的独立 assets/ 和 resources.json 片段。APPROVAL 由受信流程独立提供，字段为 target、manifest_sha256、binary_sha256、cargo_lock、notice_sha256、redistribute。最后一项须经授权审查确认。NOTICE 须覆盖整个程序的依赖及许可，脚本额外核对两套语法的完整上游文本。

```sh
python3 -B stage_grammar.py "$DEST" "$TARGET" "$NOTICE" "$APPROVAL" "$FRAGMENT"
```

## analysis 宿主

受信启动器从已核验的发布记录取清单摘要，将只读安装目录的绝对路径与摘要交给 `triai_analysis::grammar::Tool`。原始制品使用 `Tool::bundle` 和 manifest.json 摘要，桌面暂存目录使用 `Tool::staged` 和合并后的 resources.json 摘要。后者固定使用 assets/grammar/triai-syntax，Windows 加 .exe。启动器负责签名和目标平台授权，工作区与客户端请求均不能指定程序或摘要。

`Tool::analyze` 从已授权的工作区 Capture 读取文件，复用版本化文件 ID、符号字典和字节位置校验。宿主提供持续有效的授权检查，撤销时停止子进程并丢弃结果。每个请求最多输入 64 MiB，输出最多 8 MiB、十万条记录，超时 60 秒。程序只接收 stdin 原文与固定语言参数。结果通过 contract::Checked 返回，不签发名称绑定或类型覆盖证书。

用受信构建记录的清单摘要运行真实二进制联验。普通测试不会执行外部候选程序。

```sh
TRIAI_GRAMMAR_DIR="$DEST" TRIAI_GRAMMAR_SHA256="$MANIFEST_SHA256" \
  cargo test --manifest-path ../../Cargo.toml --locked --offline --lib grammar::live::pinned_native_grammar -- --ignored --exact
```

当前 bundle.yml 使用合成资源。正式流程仍需合并片段、由桌面服务调用 analysis 宿主、核对平台签名和动态依赖，并在无编译器环境中完成安装验收。两个 Linux 安装格式共用该目标的解析程序。
