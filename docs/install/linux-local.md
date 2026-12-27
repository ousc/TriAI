# Linux 桌面源码安装

适用于 Linux x86_64、glibc 和当前用户的图形会话。程序装在个人目录，仓库选择和知识库独立保存。此方式使用原始双语解析包，仅供本机自用，不生成 Deb、AppImage 或分发授权。

## 构建准备

以下命令在 triAI 源码根目录的同一个 Bash 会话中运行。使用普通账户。构建基线为 Ubuntu 24.04，使用仓库固定的 Rust 1.88.0、pnpm 8.15.9，以及 Node.js 24、Python 3.11+、Git、CMake、GCC/G++ 13、binutils 和 pkg-config。桌面需要 GTK 3、WebKitGTK 4.1、AppIndicator、librsvg、OpenSSL 3 和 libxdo 的开发包。系统须支持 seccomp 和 close_range。

准备与本次源码匹配的 [Linux 双语解析包](../../crates/analysis/tests/grammar_distribution/README.md) 和独立构建记录中的 `manifest.json` 摘要。原始目录应恰有 `manifest.json`、`probe`、`Cargo.lock`、`cangjie.LICENSE`、`arkts.LICENSE`。使用 64 位小写十六进制清单摘要，不能填 probe 的摘要。没有可信清单时先核对解析包来源，不使用发行暂存目录或待审核的分发资源。

## 编译程序

每次安装选择新目录。工作路径及其上级目录应归本人或 root 所有，避免符号链接和其他用户可写的目录。下列命令把四个程序复制到独立目录，避免 Cargo 输出的硬链接。读取进程另行构建，防止链接原生数据库。

```bash
set -euo pipefail
umask 077
unset LBUG_LIBRARY_DIR LBUG_INCLUDE_DIR LBUG_SOURCE_DIR LBUG_SHARED
unset LBUG_PRECOMPILED_RUN_ID LBUG_VERSION LBUG_GITHUB_REPOSITORY
unset TRIAI_INITIAL_HOST TAURI_CONFIG TRIAI_INSTALLED_RESOURCES_SHA256 CARGO_BUILD_TARGET
unset TRIAI_STORE TRIAI_WORKSPACE TRIAI_REPOSITORY_SYNC_FD TRIAI_LOCAL_MODEL_SHA256
MODEL_ARGS=()
read -r -p '双语解析包绝对路径 ' GRAMMAR
read -r -p '独立构建记录中的 manifest.json SHA-256 ' GRAMMAR_PIN
mkdir -p "$HOME/.local/opt/triai"
BUILD=$(mktemp -d "$HOME/.local/opt/triai/local.XXXXXXXX")
PREFIX="$BUILD/desktop"
mkdir "$BUILD/bin"
export CC=/usr/bin/gcc-13 CXX=/usr/bin/g++-13
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER="$CC"
export LBUG_BUILD_FROM_SOURCE=1
python3 -B tools/ci/linux_native.py --prepare
export TRIAI_COMMIT="$(git rev-parse HEAD)"
pnpm install --frozen-lockfile
cargo build --release --locked --target-dir "$BUILD/native" \
  -p triai-cli --bin triai -p triai-analysis --bin triai-analyzer
for name in triai-daemon triai-bootstrap; do
  cargo rustc --release --locked --target-dir "$BUILD/native" -p triai-daemon \
    --bin "$name" --features native,repository-sync,search-text \
    -- -C "linker=$PWD/tools/ci/linux_link.py"
  python3 -B tools/ci/linux_native.py --binary "$BUILD/native/release/$name"
done
for name in triai triai-analyzer triai-daemon triai-bootstrap; do
  install -m 500 "$BUILD/native/release/$name" "$BUILD/bin/$name"
done
python3 -B crates/daemon/build_reader.py \
  --target-dir "$BUILD/reader" --stage-dir "$BUILD/bin"
python3 -B tools/release/linux/pair_preflight.py "$BUILD/bin"
```

最后一条命令核对后台和读取进程需要的系统库。若出现 ABI 缺失，先核对系统 libstdc++ 与编译器版本。桌面启动的子进程不依赖终端里临时设置的动态库搜索路径。

### 可选的离线语义检索

需要语义检索时，在安装前换用 [LanceDB 后台](../../crates/search/lance/daemon/README.md)。准备好 Protobuf 编译器、对应的 Rust 依赖缓存和独立核准的本地模型。模型目录应包含 `installation.json` 及其登记的许可、分词器、权重、运行库和启动器。核准摘要取自独立的模型审核记录。

```bash
read -r -p '离线模型目录 ' MODEL
read -r -p '已核准的 installation.json SHA-256 ' MODEL_PIN
cargo +stable rustc --release --locked --offline --target-dir "$BUILD/vector" \
  --manifest-path crates/search/lance/daemon/Cargo.toml --bin triai-daemon -- -C "linker=$PWD/tools/ci/linux_link.py"
install -m 500 "$BUILD/vector/release/triai-daemon" "$BUILD/bin/triai-daemon"
python3 -B tools/release/linux/pair_preflight.py "$BUILD/bin"
MODEL_ARGS=(--model "$MODEL" --model-sha256 "$MODEL_PIN")
```

首次建库时，桌面把核准的模型复制到新库，按所选版本的授权片段生成向量。生成期间可先使用词法检索。旧词法库保留原有授权，重新打开不会启用向量检索。请勿手工改写已发布库的策略文件，重开时会核对原始字节。

## 安装与启动

打开知识库后，支持 AppIndicator 的 Linux 桌面可通过托盘保留后台服务。关闭窗口时应用会最小化。可从任务栏恢复，也可在托盘菜单选择「打开 triAI」返回原窗口，或选择「退出并停止服务」结束后台进程。没有可用托盘时，关闭窗口会退出应用。

在当前桌面账户下运行[本机安装脚本](../../tools/dev/linux_desktop.py)，无需 sudo。脚本核对解析包、程序和图标，在新目录安装完整应用，再为当前用户创建菜单项。安装目录和应用数据目录可使用中文、字母、数字、空格及 `. _ - +`。已有目录和同名菜单文件都会保留。

```bash
python3 -I -B tools/dev/linux_desktop.py \
  --bin-dir "$BUILD/bin" --grammar "$GRAMMAR" \
  --grammar-sha256 "$GRAMMAR_PIN" --prefix "$PREFIX" "${MODEL_ARGS[@]}"
printf '安装目录 %s\n' "$PREFIX"
"$PREFIX/bin/triai" version
"$PREFIX/bin/triai" self-check
```

**打开应用菜单，搜索 triAI。** 首次打开时，添加仓库、选择分支，保存后点击「构建索引」。如果菜单尚未刷新，可直接运行 `"$PREFIX/bin/triai-desktop"`。只需终端启动时，在安装命令末尾添加 `--no-menu`。

请记下安装脚本打印的菜单文件路径。它位于 `${XDG_DATA_HOME:-$HOME/.local/share}/applications`，文件名根据安装目录生成。程序、解析包和品牌图标分别位于 `$PREFIX/bin`、`$PREFIX/lib/triAI/grammar` 和 `$PREFIX/share/triAI/256x256.png`。菜单使用绝对路径，安装后请保留目录位置。升级时选择新目录，核对新版本后再移除旧版本对应的菜单文件，保留知识库和数据备份。

## 选仓与重开

在「添加仓库」中选择本地 Git 主仓和分支。需要第二个仓库时点击「添加依赖」。核对两端提交，保存后点击「构建索引」。默认索引处理选定提交中受 Git 跟踪的 `.cj` 和 `.ets` 文件，工作树中尚未提交的改动不参与。分支在构建期间移动时，重新核对选择。

| 内容 | 默认位置 |
| --- | --- |
| 仓库选择 | `${XDG_CONFIG_HOME:-$HOME/.config}/com.ousc.triai/selection/profile.json` |
| 知识库和读取服务 | `${XDG_DATA_HOME:-$HOME/.local/share}/com.ousc.triai/initial/knowledge` |

首次发布使用新库目录。保留选仓记录和库目录，重启后点击「打开知识库」读取已发布版本。已保存的选择不会自动重新授予源码访问权限。如果保存后未完成首次构建，需在当前窗口重新选仓。清空选择会影响重开，不会删除已发布的库。

### ArkTS 双仓调用

双仓保存后可启用「ArkTS · api → api.ets」。这个开关只接受以下结构。

| 位置 | 文件与内容 |
| --- | --- |
| 主仓 | 唯一的语言文件为 `.ets`。从单引号包围的 `'api'` 具名导入一个函数，再导出一个不同名的无参函数，返回对导入函数的无参调用 |
| 依赖仓 | 唯一的语言文件为根目录 `api.ets`。导出同名无参函数，返回 0 至 2147483647 的十进制整数，无多余前导零 |

两份文件各不超过 65,536 字节，函数均显式返回 `number`。名称使用 ASCII 字母、数字和下划线，首字符不能是数字，避开保留字。导入后用分号或换行分隔。`return` 后的表达式须在同一行。注释、别名、额外语句及其他 `.cj` 或 `.ets` 文件均超出这一模式的范围。普通项目保持开关关闭，使用语法索引。词法命中本身不能确认跨仓调用。

## 从 CLI 连接桌面

保持知识库已打开。在另一终端使用同一账户和相同的 `HOME`、`XDG_DATA_HOME`。从桌面「集成」的 MCP 配置中取得 `--desktop` 后的完整工作区标识，格式为 `local-` 后接 64 位小写十六进制。此方式复用桌面进程启动的服务，无需再启动 daemon。

```bash
read -r -p '安装目录绝对路径 ' PREFIX
read -r -p '工作区标识 ' WS
unset TRIAI_STORE
CLI="$PREFIX/bin/triai"
"$CLI" context --desktop "$WS" --json '{}'
```

### Agent 接入

自用安装目录包含 `share/triai/skills/triai/SKILL.md` 和配套的 `references/queries.json`。导入 Skill 时保留整个 `triai` 目录。

若 Agent 找不到终端中的 `triai` 命令，可用随安装提供的工具生成含绝对路径的配置。将 `codex` 换成 `claude-code` 或 `cursor` 即可切换客户端。命令只输出配置片段，保留用户原有设置。

```bash
python3 -B "$PREFIX/share/triai/clients/render.py" codex "$CLI" --desktop "$WS"
```

### 查询当前发布

核对返回的 `workspace` 与 `release`。首次发布标识为 `first`。需要查询时将这两个值原样带入请求。例如，下列命令检索输入的标识符，使用 Python 生成 JSON 以保留特殊字符。

```bash
read -r -p 'context 返回的 release ' RELEASE
read -r -p '标识符 ' TERM_TEXT
REQUEST=$(python3 -c 'import json,sys
w,r,t=sys.argv[1:]
print(json.dumps(dict(workspace=w,release=r,text=t,mode="text",limit=10)))' \
  "$WS" "$RELEASE" "$TERM_TEXT")
"$CLI" search --desktop "$WS" --json "$REQUEST"
```

若出现 `FORBIDDEN`，检查工作区标识，并确认已取消设置 `TRIAI_STORE`，空字符串也会被拒绝。若出现 `UNAVAILABLE`，检查桌面是否仍在运行、库是否已打开以及两个进程的数据目录是否一致。桌面进程退出后，其启动的服务也会退出。Agent 的启动参数见 [MCP 接入](../../integrations/README.md)。

## 本机离线重装

已有不带模型的安装目录时，可在构建环境制作私用安装文件。文件含桌面端、后台、首建、读取器、CLI、分析器、语法工具、品牌图标和 Agent 配置模板。保存输出的 SHA-256，重装前用独立保存的值核对。

```bash
python3 -IB tools/dev/linux_offline.py "$PREFIX" "$BUILD/triAI.pyz"
```

重装时使用同一系统的普通用户、Python 3.10+ 和图形运行库。无需源码、编译器或网络。安装器检查动态链接依赖，缺库时停止，不修改系统。不同构建所需的 OpenSSL、libstdc++ 版本可能不同。Ubuntu 24.04 源码构建使用系统 OpenSSL 3 和 libstdc++6，桌面依赖 GTK 3、WebKitGTK 4.1、图标主题和 MIME 数据库。

```bash
sha256sum triAI.pyz
python3 -IB triAI.pyz "$HOME/知识库 triAI"
```

首次安装请选择新目录。再次用同一安装包安装到原位置时，安装器会核对目录、权限、文件摘要和运行库，保留原程序并补回缺失的菜单项。使用 `--no-menu` 可保持菜单不变。若目录含其他文件或版本不同，安装器会停止。

在应用菜单打开 triAI，也可直接运行安装器列出的启动程序。安装文件仅供原构建环境私用。

同一用户在相同配置和数据目录下安装的各版本共用仓库配置和知识库。升级时另选安装目录，避开配置和数据目录。先退出旧版，用新版启动程序选择「打开知识库」。确认可查询后再卸载旧版。若打开失败，保留原配置，用旧版重新打开。


修复菜单或卸载前，先退出程序并找到该版本的原安装文件。卸载前会核对目录内容、文件摘要、菜单和删除权限。遇到其他文件或目录不可写时停止。仓库配置和知识库均保留。

```bash
python3 -IB triAI.pyz --repair-menu "$HOME/知识库 triAI"
python3 -IB triAI.pyz --uninstall "$HOME/知识库 triAI"
```
