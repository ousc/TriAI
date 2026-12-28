# 随包资源与许可

在仓库根目录用 Python 3.11+ 运行。按目标分别清点。以下两条命令只读当前锁和许可原文，不需要访问网络或启动候选程序。

```sh
python3 -B tools/release/resources/inventory.py "$TARGET" > inputs.json
python3 -B tools/release/resources/inventory.py "$TARGET" --notices > existing-notices.txt
```

`inputs.json` 记录 lbug 静态链接的锁定源码包、平台要求、两种语法的提交及逐文件摘要、解析运行库、桌面组件和依赖锁。源包摘要与编译后程序摘要分开核对。原生程序的实际链接检查见 [Linux 成对检查](../linux/PAIR_PREFLIGHT.md)。`existing-notices.txt` 拼接仓内 Apache 2.0、Kokonut UI 及两套 MIT 语法的完整许可。补齐 lbug、语法运行库及实际依赖许可后再审批。

### 核对原生依赖和解析运行库

在准备好应用和语法程序依赖的同一构建机上，读取 Cargo 本地缓存。每份源码包须与锁定的 SHA-256 相符。以下命令仅输出待审材料。

```sh
python3 -B tools/release/resources/cached_notices.py "$TARGET" > archive-notices.json
python3 -B tools/release/resources/cached_notices.py "$TARGET" --texts native > native-fragments.txt
python3 -B tools/release/resources/cached_notices.py "$TARGET" --texts runtime > runtime-fragments.txt
```

`archive-notices.json` 列出 lbug、tree-sitter、tree-sitter-language 的来源、声明许可、内嵌许可文件与摘要。检查 `root_license_present` 和 lbug 的 `vendor_directories`，按版本补齐缺失的上游许可及只出现在源码头部的声明。将原生依赖原文并入 `third-party.txt`，解析运行库原文并入 `grammar-notice.txt`。生成器逐份核对缓存包中找到的许可与声明，允许换行符差异，并将摘要表写入 `components.json`。两份汇编仍须独立审查，包括应用使用的其余 Cargo 和前端依赖。

### 补齐上游原件

当前锁定的三个来源需要分别核对。原件保存在目标审查目录的 `upstream/` 下，保留原始字节和换行符。

| 原件 | 仓库和版本 | 对照依据 | 随包汇编 |
|---|---|---|---|
| `lbug.LICENSE` | [LadybugDB/ladybug-rust](https://github.com/LadybugDB/ladybug-rust) 0.24.1 | 包内 Git 记录 `ee1392568416dea036bd4f81c556d72c96448a48` | third-party.txt |
| `ladybug.LICENSE` | [LadybugDB/ladybug](https://github.com/LadybugDB/ladybug) 0.24.1 | 内嵌 CMake 工程版本，独立核验 `v0.24.1` 对应提交 | third-party.txt |
| `tree-sitter.LICENSE` | [tree-sitter/tree-sitter](https://github.com/tree-sitter/tree-sitter) 0.25.10 | 包内 Git 记录 `da6fe9beb4f7f67beb75914ca8e0d48ae48d6406` | grammar-notice.txt |

审查人核对相应提交的根许可原件，逐字节加入指定汇编。lbug 的 `.cargo_vcs_info.json` 标记了 `dirty=true`。请对照实际发布的 Rust 包和内嵌 C++ 源码确认许可适用性。内嵌 CMake 文件仅给出版本号，C++ 提交和标签的对应关系需独立核实。缺少适用原件或无法确认时保留待审状态。

`upstream.json` 顶层仅有 `lbug`、`ladybug`、`tree-sitter` 三个对象。每项包括仓库 HTTPS 地址 `repository`（与上表链接一致）、版本字符串 `version`、40 位小写十六进制 Git 提交 `commit`、上游原始路径 `path`（LICENSE、LICENSE.md 或 LICENSE.txt）及原件摘要 `sha256`。`ladybug` 另填 `tag`。生成器离线比对包内元数据、审批摘要、原件和随包汇编，在 `components.json` 中保存来源记录。tree-sitter-language 已有包内根许可，由缓存清点步骤核对。

## 按目标审查

受审目录使用仓库外独立的绝对路径 `$REVIEW_ROOT/$TARGET`，以保持构建工作树干净。审查人核对以下输入。

| 文件 | 内容 |
|---|---|
| runner.lock | 独立解析器工程 triai-language-check 0.1.0 的完整 Cargo.lock，依赖与 seal.py 生成的 Cargo.toml 一致 |
| grammar-notice.txt | 解析程序的第三方许可全文，含两份上游语法许可和 tree-sitter 运行库许可 |
| grammar-approval.json | [语法制品审查记录](../../../crates/analysis/tests/grammar_distribution/README.md)，绑定当前目标、manifest、二进制、锁与许可摘要 |
| third-party.txt | 应用和原生依赖许可全文，标注 lbug 名称及所含第三方组件 |
| frontend.json | 经 npm 归档完整性核对的前端清单，包含内嵌依赖路径与许可摘要。保留 third-party.txt 中绑定这份清单的 Frontend SHA-256 标题及其后原文 |
| upstream.json 与 upstream/ | 上表三份原件和固定来源记录 |
| tools/tauri-cli.LICENSE | 对应版本的 Tauri CLI 许可全文 |
| approval.json | 本目标独立审批记录，完整文件摘要存于受保护变量 TRIAI_RESOURCES_SHA256 的目标映射 |

`approval.json` 仅含下列字段。摘要使用原始字节的 SHA-256 小写十六进制。CI 从受保护映射取当前目标的单个摘要注入同名环境变量。

- `schema` 为 `triai-resource-approval/2`，`target` 为实际三元组，`redistribute` 为审查结论布尔值。
- `upstream_sha256` 绑定 `upstream.json` 的完整文件。旧审批缺此字段，须重新审查后生成新摘要。
- `inputs_sha256`、`runner_lock_sha256`、`grammar_approval_sha256`、`third_party_sha256` 分别绑定前述 inputs.json、runner.lock、grammar-approval.json 和 third-party.txt。
- `tools` 数组逐项给出 `name`、`version`、`source`、`sha256`、`license_sha256`。tauri-cli 额外给出 `lock_sha256`，指向 crates.io 源码包中的 Cargo.lock。其 source 为 `https://crates.io/api/v1/crates/tauri-cli/<版本>/download`，版本须与 TRIAI_TAURI_CLI_VERSION 一致。其余工具按 tools/名称 和 tools/名称.LICENSE 复核。审批清单须覆盖所有实际使用的外部打包工具。

第一次待审构建在 seal.py 命令后追加 `--review-lock "$RUNNER_LOCK_SHA256"`，由受信渠道提供解析器依赖锁摘要。该命令从只读裸仓导出锁定的文件，按锁准备依赖，离线编译，封存并运行语法范围检查。仅生成待审二进制，独立审批后才能使用 generate.py。

```sh
approved="$REVIEW_ROOT/$TARGET"
python3 -B tools/release/resources/seal.py "$TARGET" "$CJ_BARE" "$ARK_BARE" "$approved" "$SEALED"
python3 -B tools/release/resources/generate.py "$TARGET" "$SEALED" "$approved" "$OUTPUT"
```

输出目录须不存在。生成器复核 Tauri CLI 缓存包、审批和语法锁，将许可全文、组件清单和语法程序写入 assets，生成 [桌面暂存清单](../README.md)。同一语法锁重新编译后若二进制不同，需要重审实际制品。默认未附模型，报告 `INDEX_NOT_READY`。

[分析器独立输入](../../analysis/README.md) 和完整安装包共用 `grammar-approval.json` 的六个字段及同一对程序和许可摘要。分析器独立清单只有语法项。完整包另外登记 `components.json` 和对应许可，使用 `approval.json` 的第二版格式。分别按各自的 `resources.json` 原始字节提供暂存摘要。完整清单的序列化与 `stage_bundle.py` 一致，内部打包暂存时摘要保持不变。

## Agent 接入文件

清点时将 Skill、查询样本、配置预览脚本及 Codex、Claude Code、Cursor 模板的六项摘要写入 `integrations`。任一文件变动均需重新核准输入摘要。安装不会改写客户端配置。

Linux 将文件安装到 `usr/share/triai`。macOS 和 Windows 随应用资源放在 `staged/assets/integrations` 下，复用项目许可。封装与安装复核均按 `components.json` 核对实际文件。预览脚本使用 Python 3.11 或更高版本，桌面工作区参数 `--desktop` 仅适用于 Linux。

## 本地模型

模型单独导入。受信环境先在隔离网络中对原始目录运行 [check_embedding](../../../crates/search/examples/check_embedding.rs)，将实际验收 JSON 原样保存在审查目录的 acceptance.json。模型目录仅包含 installation.json 与其指定的五个文件。独立审查后生成 model-approval.json，字段为 `schema`（`triai-offline-model/1`）、`target`、`source`（HTTPS 来源）、`version`、`license_id`、`manifest_sha256`、`receipt_sha256`、`offline_import`（批准时为 true）。通过受信渠道单独取得此审批文件的 SHA-256。

```sh
python3 -B tools/release/resources/offline_model.py "$TARGET" "$SOURCE" "$REVIEW" "$APPROVAL_SHA256" "$NEW_DIR"
```

导入器只复制本机文件，按角色复核许可、权重、分词器、运行库和启动器，检查两次推理验收记录。仅在复核副本后发布新目录。IMPORTED 表示已导入，实际查询仍以服务端索引状态为准。

## 上游许可来源

[sources/upstream.json](sources/upstream.json) 记录原始字节的 SHA-256，原件来自 [Rust 绑定](https://github.com/LadybugDB/ladybug-rust/blob/ee1392568416dea036bd4f81c556d72c96448a48/LICENSE)、[LadybugDB v0.24.1](https://github.com/LadybugDB/ladybug/blob/9329c3b76ecfdc3cf25fb4433c8cd36540c9b6dd/LICENSE) 与 [Tree-sitter](https://github.com/tree-sitter/tree-sitter/blob/da6fe9beb4f7f67beb75914ca8e0d48ae48d6406/LICENSE)。三份文件均已核对 Git blob。Rust 绑定的发布包标记为 dirty，审查者仍需核实发布包内变动和内嵌源码适用范围，确认后将来源记录、原件与其余依赖清单一并纳入对应目标的审批目录。

## 汇编待审目录

在已安装前端依赖的仓库根目录执行。使用空的工作目录，并指定封存语法程序使用的实际锁文件。

```sh
node tools/release/resources/frontend_notices.cjs --output "$WORK/frontend"
python3 -B tools/release/resources/fetch_npm.py "$WORK/npm"
python3 -B tools/release/resources/prepare_review.py "$TARGET" "$WORK/review" \
    --cargo "${CARGO_HOME:-$HOME/.cargo}" --runner-lock "$RUNNER_LOCK" \
    --frontend "$WORK/frontend" --npm-cache "$WORK/npm"
```

仅 `fetch_npm.py` 访问 npm 仓库。它按锁文件校验 SHA-512，复用已核验的归档，不执行安装脚本。离线汇编时直接指定已填充的缓存。省略 `--npm-cache` 时只收集本机已安装包，并保留上游核对缺口。

收集 Tauri CLI 材料时，给上面的 `prepare_review.py` 追加以下参数。版本取自构建配置，归档摘要取自 [crates.io 索引](https://index.crates.io/ta/ur/tauri-cli) 对应版本的 `cksum` 字段。

```sh
--tauri-cli "$TAURI_ARCHIVE" --tauri-version "$TRIAI_TAURI_CLI_VERSION" --tauri-sha256 "$TAURI_SHA256"
```

核对 `tauri-source.json` 的来源记录和 `tools/tauri-cli.LICENSE` 的原文。审查通过后，将 `tools.pending.json` 中的条目并入本目标审批清单的 `tools` 数组。正式生成时会从构建机缓存重新读取归档，核对内嵌锁和许可。候选版本与最终构建版本不一致时需要重新收集。

可重复传入 `--cargo` 合并其他 Cargo 缓存。只读取普通目录中的归档，按锁文件校验 SHA-256。审查从 `review.json` 的 gaps 开始。按实际发货范围核对 `cargo.json` 和 `frontend.json`，其中包含开发依赖和未安装的可选包。缺少根许可时检查包内子目录、源文件声明和对应提交的上游许可。待审目录不产生授权文件。

Cargo 清点覆盖工作区、桌面宿主、向量检索库、[可选 Linux 向量后台](../../../crates/search/lance/daemon/README.md) 和模型工作进程的五份锁。相同来源、版本与摘要的依赖只清点一次，`cargo.json` 的 `locks` 保留各自引用。向量后台独立锁的摘要也进入 `inputs.json`，变化后需要重新审查。是否随包交付按该目标的实际二进制核对。

### npm 缺失的根许可

使用 `--npm-cache` 汇编后，查看 `npm-missing.json`。每项列出锁文件中的包标识、归档完整性摘要、实际包名与版本、包内路径、清单摘要及可用的上游信息。内嵌依赖使用自身的名称和版本，以及父包在 `pnpm-lock.yaml` 中的 SHA-512 完整性串。各内嵌版本按实际路径独立记录。

把待核的原件和 [sources/npm/sources.json](sources/npm/sources.json) 放在一起。索引为数组，每项填写 `name`、`version`、`integrity`、GitHub 仓库 `repo`（所有者/仓库）、40 位提交 `ref`、原始路径 `path`、Git blob 标识 `sha`、原件 `sha256`、同目录文件名 `file` 和版本标签 `tag`（未知填 null）。重新汇编时逐项匹配真实归档和锁，核对原件摘要和 Git blob。包内提供仓库地址或 `gitHead` 时还会复核这两项。缺失时需人工核实仓库、提交和发布版本之间的对应关系。

匹配的原件保存在待审目录 `upstream/npm-<sha256>.LICENSE`，并附入 `third-party.txt`。`frontend.json` 的 `upstream_review` 记录关联，原有缺口保留。正式生成时复核受审批摘要绑定的前端清单、内嵌包路径以及原件和汇编的一致性。

### OpenSSL 静态链接

macOS 按架构使用对应 Homebrew 的 openssl@3，Windows 使用 vcpkg 的 x64-windows-static-md。
在目标机执行 prepare_review.py 时同时传入 `--openssl-root`（含 include 和 lib 的安装目录）与
`--openssl-license`（同版本许可原文）。核对供应商补丁、来源、架构与实际链接范围。
审查目录保留 static-openssl.json 和 openssl.LICENSE，第三方声明包含许可全文。

在原生构建机设置 `TARGET` 和 `OPENSSL_DIR` 后，运行 `python3 -IB tools/release/resources/inspect_ssl.py --review-dir "$OUT"` 可在新目录保存本次使用的库摘要与许可原文。输出目录的父目录须已存在。审批时按目标架构和两份库的摘要核对，不能只比较许可文件。

Lance 路线的 `lance-datagen` 启用了 `random_word` 英文词表。汇编时按归档、提交和压缩词表的 Git 对象标识核对 [ENABLE 声明](https://github.com/MitchellRhysHall/random_word/blob/0a981a4bcba1bdb91d93454817421aff64f68cbf/src/license/en.txt)。`cargo.json` 中的 `dictionary_review` 只对应英语词表，Rust 包本身仍需核对许可原件。
原生签署流程的 build_daemon.py 通过 `--review` 指向同一受审目录，读取该目标已核准的 TRIAI_RESOURCES_SHA256，
在编译前后比对版本和两个归档的摘要。Linux 继续使用系统动态库，省略这两个选项。

`selectors 0.36.1` 的归档声明位于 `lib.rs` 前三行。汇编按归档摘要、提交和声明关联 [Mozilla 发布的 MPL 2.0 全文](https://www.mozilla.org/media/MPL/2.0/index.f75d2927d3c1.txt)，在 `license_text_review` 保留来源和摘要。包内 `LICENSES` 和 `LICENCES` 目录下的许可文本也按原路径收集，子目录材料与归档根许可分别核对。

### 桌面 JavaScript 交付范围

在隔离的受信构建环境中完成桌面生产构建后，从仓库根目录运行 `node tools/release/resources/frontend_scope.mjs`。工具调用当前安装的 Vite 与项目插件，在内存中重建生产入口，并按文件名与 SHA-256 逐项对比现有 `apps/desktop/dist`。文件有增减、摘要不符或依赖无法定位时停止。

将输出保存到构建目录外的 `frontend-scope.json`。调用 `prepare_review.py` 时可与 `--frontend` 一起传入 `--frontend-scope /绝对路径/frontend-scope.json`。汇编会复核当前 dist 的文件集合、文件摘要、工作区资产和已安装的 pnpm 锁条目，保留原始报告，将报告摘要写入 `third-party.txt`。使用这份材料审批后，`generate.py` 核对同一份报告，在 `components.json` 中登记摘要。

`desktop-delivery/2` 按输出块记录实际贡献 JavaScript 的包、内嵌文件和虚拟模块。虚拟模块保存标识摘要、渲染长度和可得的代码摘要。样式、Tailwind 主题、局部图片和直接嵌入的资源列在 `assets`。输出资产的 `inputs` 表示内容逐字节相同的原件。转码、内联、插件生成的内容和未进入模块图的材料仍需核对，待查项列入 `review.json`。构建工具和可选依赖继续保留在完整清单中。内嵌的 `@tybys/wasm-util` 还需核对父包完整性、子包声明与上游原件。

### 库声明与许可参考文本

- [htmlescape 0.3.1](https://docs.rs/crate/htmlescape/0.3.1/source/Cargo.toml) 的发布归档声明 Apache-2.0 / MIT / MPL-2.0。汇编附 Viktor Dahl 署名和 Apache-2.0 全文。
- [random_word 0.5.3](https://docs.rs/crate/random_word/0.5.3/source/Cargo.toml.orig) 的库声明为 MIT。汇编附归档出处和 [SPDX 参考文本](https://github.com/spdx/license-list-data/blob/67703f3a37fea2bb626dd88c4ac8adb7f8113209/text/MIT.txt)。上游未提供单独的库版权声明，参考文本保留原样，禁止将模板占位符视作权利人信息或批准依据。英文词表单列。
- 只有锁定版本、仓库、归档 SHA-256 和声明全部匹配才关联参考文本。归档原始缺口保留在 cargo.json。实际打包前仍需完成各目标的资源审核。
- 桌面报告把复制、内嵌、样式转换、HTML、清单和已识别的虚拟模块连接到输入或工具的锁条目和许可摘要。未知项逐项留在待审清单。内嵌 wasm-util 的父归档完整性、子清单摘要和上游许可摘要独立核对。
