# Windows 离线依赖

## 首次启动

Windows x64 的内嵌桌面页在未配置后台时提供仓库选择。通过系统目录窗口选择本地 Git 仓库和分支。保存时重新读取分支尖端，记录提交、卷号和完整文件标识。重启只显示上次保存的仓库名、分支和提交。保存记录不能恢复读仓授权。

安装版构建同时绑定资源清单、首建程序、后台和读取器的 SHA-256。缺少其中一项时构建停止。未设置任何摘要的独立宿主仍可用于选仓。安装版遇到资源校验失败时不授予配置权限。已有知识库目录时，窗口只能读取上次保存的配置摘要。保存和清空操作会在持有选仓锁时重新核对安装资源与目标目录。

正式构建只有在随包程序与语法资源通过摘要核对、目标库缺失时才提供首次建库。向导只使用当前页面通过系统选取的目录。保存模式会立即释放目录句柄，首建模式保留到成功、重置或退出。发布后禁止清除绑定或覆盖旧库。受限查询和重开尚未开放。显式指定后台时走独立的认证连接，连接失败不会退回选仓。

### 独立首建

Windows x64 的 `triai-bootstrap.exe` 由受信宿主单独调用。宿主须指定 `--workspace` 和 `--release`，并提供以下输入。

- `--profile` 指向当前用户私有的 `profile.json`。`--expect-stdin` 要求宿主通过标准输入发送预期选仓记录。按记录顺序用 `--allow` 分别授权主仓和可选依赖仓。程序复核卷号、128 位文件标识及分支指向的提交。双仓仅在显式传入 `--api-slot` 时启用对应的跨仓导入规则。
- 必须启用 `--staged`。`--grammar` 指向随包的 `staged` 目录，`--sha256` 使用独立核准的 `resources.json` 摘要。
- `--store` 指向已有私有父目录下尚不存在的新目录。各输入路径和目标须位于本地固定磁盘，彼此不能重叠。

首建只发布一次快照，不覆盖旧库、不启动后台。仍需在 Windows 实机验证安装后的首建、分支变动时的拒绝行为，以及重开后的受限查询。

## 离线打包

运行库解包前，安装钩子检查本地固定盘、盘符映射和已有目录的重解析属性。生成器按 UTF-16 计算带路径分隔符的最长文件后缀，安装目录和后缀加上终止符必须放入 NSIS 字符串缓冲区。路径不合格时写入安装日志并以非零状态停止。实际资源仍由桌面宿主逐项校验。

构建机使用 Program Files 下的 LLVM 检查桌面宿主、五个随包程序和语法工具。封装前逐个比对 PE 普通导入、延迟导入与程序摘要，遇到未核准的 DLL 即停止。检查只读取文件。Windows 安装机无需 LLVM。

Windows x64 构建使用 `internal_build.py` 的 `staged/internal.json` 格式。准备步骤要求 `stage_bundle.COMPLETE_PROGRAMS` 定义的五个独立 x64 程序和固定资源路径。仅含前三个程序的 `staged/bundle.json` 会被拒绝。

上层构建器在写出最终配置后、调用 Tauri 前传入两个独立来源的参数。

- `runtime_root` 是构建方提供的本地运行库目录绝对路径，与应用暂存目录相互独立。
- `manifest_sha256` 是从受信构建记录取得的运行库清单摘要，使用 64 位小写十六进制。禁止从待核验的运行库目录计算或读取这个预期值。

```python
from windows import offline

merge = offline.prepare(merge, runtime_root, manifest_sha256)
```

也可在已有的完整暂存目录上单独执行准备步骤。

```powershell
python -B tools/release/windows/offline.py apps/desktop/src-tauri/staged/internal.json $RuntimeRoot $ManifestSha256
```

`$RuntimeRoot` 下的 `resources.json` 使用[随包资源清单](../resources/README.md)格式，列出两条 `kind=runtime` 记录。将安装程序放在其 `assets` 子目录，文件名为 `MicrosoftEdgeWebView2RuntimeInstallerX64.exe` 与 `VC_redist.x64.exe`，并附清单指定的 UTF-8 文本许可。清单摘要由构建方从独立记录取得。运行库安装程序的外层启动器可能是 32 位，目标架构由事先核定的 x64 安装程序摘要绑定。

构建方在所有附带程序就位后执行本步骤，用输出的 `staged/offline/merge.json` 作为完整宿主的 Tauri 合并配置。该文件同时关闭内置 WebView2 获取逻辑并注册 [NSIS 安装前钩子](https://v2.tauri.app/reference/config/#installerhooks)，两项须一起使用。保持暂存目录只读且内容不变。输入缺失或不匹配时保留命令标准错误，停止构建。

生成器将两份运行库安装程序各自的核准 SHA-256 写入 `installed.nsh`。需要执行某一份安装程序时，钩子先以只读方式打开临时文件，拒绝重解析点，分块核对摘要，并持有禁止写入和删除共享的句柄直到该程序退出。日志中的 `Verified` 行记录文件名和摘要。验收时逐项比对运行库清单与日志，再核对退出码和安装后的注册信息。临时文件缺失、摘要不符或启动失败都会停止安装。

运行库清单中 `VC_redist.x64.exe` 的 `version` 填写经核准的四段产品版本 `14.x.y.z`。安装器先检查 [VC++ x64 注册信息](https://learn.microsoft.com/en-us/cpp/windows/redistributing-visual-cpp-files)。本机版本达到随包版本时跳过安装，否则运行离线安装程序，成功后再次核对。返回 3010 时需重启后重新安装，其他非零返回值或复核失败会停止安装。WebView2 按 [Microsoft 脱机安装说明](https://learn.microsoft.com/en-us/microsoft-edge/webview2/concepts/distribution)单独检查。日志位于 `%LOCALAPPDATA%\triAI\offline-install.log`。

## 内部封装

命令行入口只准备合并配置。受保护的 Windows x64 构建任务通过 `internal_build.build` 调用 `offline.bundle`。构建任务需预置兼容的 [Tauri CLI](https://v2.tauri.app/reference/cli/#bundle)、NSIS 和插件缓存，并设置 `TRIAI_WINDOWS_RUNTIME_ROOT` 与 `TRIAI_WINDOWS_RUNTIME_SHA256`。Cargo 使用离线模式，构建机还需独立限制网络访问。

1. 上层完成原生服务与读取器预检，核对资源和五个程序，调用 `prepare`，再用同一份合并配置执行 `cargo tauri build --no-bundle`。
2. `bundle` 核对已编译的 `triai-desktop.exe` 和上层传入的摘要。在临时目录重建离线配置，逐文件对照实际暂存目录，包括安装钩子、运行库和许可。已有安装器输出、额外文件或重新定向的目录均会中止封装。
3. [Tauri bundle](https://v2.tauri.app/reference/cli/#bundle) 只生成 NSIS 安装器，指定 `--no-sign --no-binary-patching`。封装结束后复核宿主、暂存目录、配置和图标，并检查唯一输出的 PE 文件头和摘要。

上层将报告写入 `windows-installer.json`，记录构建身份、宿主、附带程序、清单、运行库和安装器摘要。报告范围限于输入和输出文件，包内文件还需安装后逐项核验。此步骤不签名、不安装，也不授予发布权限。

## 安装向导

[Tauri NSIS 配置](https://v2.tauri.app/reference/config/#nsisconfig)使用宿主构建生成的 `generated/icon.ico`。安装前准备阶段从 [三女神版画](../../../assets/triai.svg) 生成 164 × 314 的 24 位侧栏位图，沿用深夜蓝与蜂蜜金。图像生成只用 Python 标准库。调整 SVG 的图层或路径命令后需同步检查 [artwork.py](artwork.py)。

[欢迎与完成页](welcome.nsh)使用系统语言选择简体中文或英文。交互安装时可看到运行库进度、重启提示和文件检查错误。完成页的启动选项默认不勾选。静默和被动模式保留退出码，不等待用户确认。位图和向导文本只参与 NSIS 编译。

在 Windows 验收时分别核对两种语言下的欢迎页、目录提示、完成页与安装图标，并检查 100% 和 150% 显示缩放下的文字换行。静默验收时检查日志和退出码。

## 安装位置

合并配置里的 `staged/` 相对 `apps/desktop/src-tauri/` 解析。[Tauri 的 NSIS 打包器](https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-bundler/src/bundle/windows/nsis/mod.rs)会从附带程序文件名中移除目标三元组。[安装模板](https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-bundler/src/bundle/windows/nsis/installer.nsi)将它们放入用户选定的安装目录。

- `$INSTDIR` 包含宿主、`triai.exe`、`triai-daemon.exe`、`triai-analyzer.exe`、`triai-reader.exe` 与 `triai-bootstrap.exe`。
- `$INSTDIR\staged` 包含应用资源清单和资源。`offline` 子目录保留运行库清单与许可。两份安装程序只解压到 NSIS 临时目录。

准备步骤按两份清单生成带 UTF-8 BOM 的 `installed.nsh`。宿主编译后，打包程序核对摘要并将长度传给 NSIS。安装后钩子核对宿主、五个附带程序、两份清单、每个应用资源及随附许可、两份运行库所需许可的实际文件长度。检查失败时，安装器记录相对路径并返回非零状态，安装目录可能已写入部分文件。日志使用 [UTF-16LE](https://nsis.sourceforge.io/Docs/Chapter4.html#filewriteutf16le)，在非中文系统上也能记录中文文件名。长度检查无法发现等长替换，安装验收仍须复核摘要。

### 封装前的命名管道联验

在受保护的 Windows x64 构建环境中，`TRIAI_WINDOWS_PROBE_ROOT` 指向构建树以外、单独核准的一次性本地目录，`TRIAI_WINDOWS_PROBE_SHA256` 来自独立审批，固定该目录下 `probe.json` 的原始字节。目录下的 `store` 需按后台私有权限要求预建，含 `catalog.lbug`、`objects`、不带换行的 `workspace` 和 `policy.json`。仅允许一个核准发布，策略包含 `workspace`、`replay: false` 以及将该发布标识映射到知识包摘要的 `approved`。不得提供 `initial.json` 或使用日常工作库。

`probe.json` 的字段限定为以下各项。

- `schema` 为 `triai-windows-service-probe/1`，`target` 为 `x86_64-pc-windows-msvc`，`commit` 和 `version` 与构建一致，`disposable` 为布尔值 `true`。
- `workspace` 和 `release` 标识核准的工作区与发布。`catalog_sha256`、`policy_sha256` 和 `package_sha256` 分别固定启动前数据库、策略文件与获准知识包。
- `r01` 是库内已核实的一条 R01 关系，按参数顺序给出三个十进制字符串。

`internal_build.py` 先检查后台和读取器配对及受限启动，再由正式 CLI 经命名管道核对默认与显式版本、R01 查询和蜜摘要，检查拒绝回放、越工作区及未核准发布。探针结束会终止本次启动的后台，须丢弃临时库。全部通过才生成 `windows-service.json` 并核对待安装程序摘要。当前 Windows 读取器仍拒绝生产查询，构建会在封装前停止。

安装后还需在断网、无预装 WebView2 的 Windows x64 主机验证中文路径安装、宿主启动和命名管道连接，并比对实际安装的宿主、附带程序和资源摘要。按[安装验收](../install/README.md)保留实际记录。

## 安装后复核

在隔离的 Windows x64 验收机上完成安装，退出桌面程序和后台，确保复核期间只有验收账户能修改安装树。将验收工具及其依赖保存在安装目录外，使用原生 x64 Python 3.11 或更新版本运行。

```powershell
python -I -B tools/release/windows/verify_installed.py $InstallDir $Installer $ApprovedInventory $InventorySha256
if ($LASTEXITCODE -ne 0) { throw '安装复核失败' }
```

前三个参数依次为安装目录、原 NSIS 安装器和外部核准清单，均使用本地固定磁盘上的绝对路径。安装器及核准清单放在安装目录外。最后一个参数从独立审批记录取得，值为清单原始字节的 SHA-256。不要从待测安装树自行生成核准清单。构建期的 `windows-installer.json` 仅记录打包输入和制品，缺少安装后生成的文件。

核准清单使用 UTF-8 JSON 对象，包含下表全部字段。摘要均为 64 位小写十六进制。

| 字段 | 取值 |
| --- | --- |
| schema | `triai-windows-installed/1` |
| target | `x86_64-pc-windows-msvc` |
| version | 三段式数字版本 |
| commit | 40 或 64 位小写十六进制 Git 提交号 |
| installer_sha256 | 原 NSIS 安装器的摘要 |
| files | 从安装目录起算的相对路径到文件摘要的映射，路径分隔符为 `/` |

`files` 应列出 `triai-desktop.exe`、五个附带程序、`staged/resources.json`、`staged/offline/resources.json`、所有应用资源及许可和运行库许可。若安装器生成 `uninstall.exe`，也要独立核准其摘要并按实际大小写列出。清单上限为 4 MiB、8192 个文件。多余文件或目录、路径重定向、硬链接和摘要不一致均会中止复核。

工具锁定核准清单、安装器与安装目录中的文件，依次运行后台程序的 `--verify-reader-pair`、`--verify-reader-startup` 和 `--verify-dedicated-reader-startup`。前两项检查安装配对、受限读取器的启动、握手和空输入拒绝退出。第三项检查专用读取器启动，唯一附加参数取自外部核准清单的 `files["triai-daemon.exe"]`。缺少核准摘要或任一步失败都会中止复核。

各项检查前后均复核文件身份与摘要。全部通过后标准输出才会写出一条 JSON 记录，供验收留档。签名交接复核要求 `dedicated_reader_started` 为 true，缺少该项的旧记录须重新验收。`isolation_checked`、`native_service`、`release_authorized` 保持为 false。文件和网络隔离、真实查询及桌面首启仍需独立验收。

## Skill 与 MCP 模板

应用清单 `staged/resources.json` 和外部核准清单的 `files` 都须覆盖以下六项。
路径相对于安装目录中的 `staged/assets/integrations/`。安装复核会单独检查这组文件，
两份清单同时漏项也会失败。离线运行库清单仍只列出两个运行库。

- `skills/triai/SKILL.md` 和 `skills/triai/references/queries.json`
- `clients/codex.toml`、`clients/claude-code.json`、`clients/cursor.json` 和 `clients/render.py`

模板保留 `__TRIAI_EXE__` 占位符。使用 Python 3.11 或更高版本运行 `render.py` 时，
传入安装目录下 `triai.exe` 的绝对路径。脚本只预览配置，可用 `--store` 指定已授权的
本地服务目录。`--desktop` 仅适用于 Linux。安装和复核均不执行预览脚本，也不修改客户端配置。

## 签后配对与安装复核

签署和时间戳会改变程序摘要。先单独签署读取器，保留最终字节。由独立验签方核准读取器记录，再在无签署权限的原生 x64 构建环境重编后台。签署后台后，核准新的安装清单，按上节执行配对和启动检查。

```powershell
python -IB tools/release/sign/windows/review.py $handoff $handoffSha256 --reader-pin $pin --daemon-build $daemonBuild --manifest $manifest --inspection $inspection --report $report
```

发布控制方独立提供交接记录和摘要。交接记录的 schema 为 `triai-windows-handoff/1`，build 为最终安装器的单项构建记录，identity 与平台报告的发布者一致。其余字段为 SHA-256。

| 字段 | 核准内容 |
| --- | --- |
| reader_pin_sha256 | 签后读取器记录，包含最终时间戳 |
| lock_sha256 | 构建提交的 Cargo.lock |
| daemon_build_sha256 | 绑定读取器的后台构建记录 |
| signed_daemon_sha256 | 上述后台完成签署和时间戳后的程序 |
| inventory_sha256 | 外部核准的完整安装清单 |
| inspection_sha256 | verify_installed.py 输出 |
| report_sha256 | 独立平台验签报告 |

复核按路径逐项匹配安装清单与验签报告中的 EXE 和 DLL，包括语法工具与实际存在的卸载器。读取器在后台编译后须保持原签名、时间戳和摘要。此步骤核对既有记录，原生证书链验证、隔离查询和发布审批分别执行。

### 后台编译输入

在隔离的 Windows x64 MSVC 环境使用 Python 3.11+、已配置的原生工具链和离线依赖。将输出放在工作树外的新路径，保留标准输出的 UTF-8 JSON 作为 daemon-build 记录。

```powershell
python -IB tools/release/sign/windows/build_daemon.py $reader --review $review --pin $pin --pin-sha256 $pinSha256 --publisher $publisher --commit $commit --version $version --output $output
```

读取器记录包含 schema（`triai-windows-reader-pin/1`）、target、commit、version、lock_sha256，以及独立平台报告中读取器的完整回执字段 path、sha256、publisher、signature、chain、timestamp、timestamp_chain。时间戳使用 UTC，末尾为 Z。path 固定为 `triai-reader.exe`。审批摘要和发布者从受保护渠道取得。
