# macOS 宿主静态预检

## 安装位置

后台会逐层核对应用包、附带程序和资源的父目录。当前内部验证优先使用当前用户独占的 `~/Applications/triAI.app`。如果系统的 `/Applications` 允许管理员组写入，现有检查会拒绝从该位置启动后台。保留系统原有权限。

镜像中的 Applications 链接仍指向系统目录。正式交付前需解决默认拖放路径与后台权限要求的不一致，并在两种架构上从 Finder 启动、建库和回读。只读挂载检查不覆盖这些操作。

## 应用包

在两个原生构建环境分别检查准备放入镜像的只读 `.app`。第三个参数来自同一构建中独立留存的正式宿主可执行文件摘要，须与当前封装阶段相符。使用 Python 3.9+，不执行候选文件。

```bash
python3 -B tools/release/macos/host_preflight.py aarch64-apple-darwin "$ARM_APP" "$ARM_HOST_SHA256" > arm64-input.json
python3 -B tools/release/macos/host_preflight.py x86_64-apple-darwin "$INTEL_APP" "$INTEL_HOST_SHA256" > intel-input.json
```

报告标记为 `macos-host-input-only`。保留宿主、辅助程序及动态库的包内路径、摘要、最低系统版本、加载路径与实际解析出的包内依赖。主应用的标识和版本来自 Tauri 配置，最低系统为 macOS 14.0。每个 Mach-O 文件必须是对应架构的单一切片，且不能要求更高的系统版本。

按 [Apple Mach-O 头与加载命令定义](https://github.com/apple-oss-distributions/xnu/blob/main/EXTERNAL_HEADERS/mach-o/loader.h) 检查依赖及加载器。系统绝对路径仅接受 `/usr/lib/`、`/System/Library/` 和动态加载器 `/usr/lib/dyld`。包内依赖必须能唯一定位到 `Contents` 内的动态库。当前宿主预检拒绝符号链接、硬链接、非原生可执行脚本、无法静态追溯的插件和多架构二进制。

两份输入报告仅供核对封装前的宿主。实际镜像仍需分别构建、挂载、复核应用、原生启动并独立验签。工具不生成 DMG，不核准服务、资源完整性或发布权限。

## 拖移安装

将左侧的 triAI 拖到右侧的“应用程序”文件夹。Finder 负责绘制图标和本地化名称。
窗口为 720 × 440，应用和目标文件夹的中心分别在 (172, 244) 和 (548, 244)。
安装背景上方是金月、三位宁芙和蜜滴，中间的金色箭头指向目标文件夹。

封装前，`internal_build.py` 调用 `macos.backdrop.generate`，用 Python 标准库离线生成
`apps/desktop/src-tauri/generated/triai-install.png`。[Tauri DMG 配置](https://v2.tauri.app/reference/config/#dmgconfig)
从本目录的 `bundle.json` 进入正式封装。背景和应用图标均不写入暂存资源清单。

构建机需要可操作 Finder 的桌面会话和自动化授权。构建环境使用
`TAURI_BUNDLER_DMG_IGNORE_CI=true`，让 [Tauri 打包器](https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-bundler/src/bundle/macos/dmg/mod.rs)
在 CI 中执行图标布局。只读预检阶段不启动 Finder，不申请自动化权限。

报告的 `placement` 保存预期布局、实际图标坐标和背景摘要。预检比较镜像内背景与同机重新生成的
PNG，核对唯一可见的应用和指向 `/Applications` 的链接。它只读取
[Finder 目录记录](https://ds-store.readthedocs.io/en/latest/introduction.html)中的有效树节点，
核对两个 `Iloc` 坐标，不跟随安装链接。仍需在两种架构的 Finder 中查看实际窗口尺寸、
背景呈现和图标文字，完成拖移安装。

## Skill 与 MCP 模板

只读挂载后，检查器依据 `Contents/Resources/staged/resources.json` 复核资源和许可，
再逐项核对 `Contents/Resources/staged/assets/integrations/` 下的六个文件。
清单和镜像同时漏掉文件也会导致复核失败。

- `skills/triai/SKILL.md` 和 `skills/triai/references/queries.json`
- `clients/codex.toml`、`clients/claude-code.json`、`clients/cursor.json` 和 `clients/render.py`

模板保留 `__TRIAI_EXE__` 占位符。使用 Python 3.11 或更高版本运行 `render.py` 时，
传入安装后 `triAI.app/Contents/MacOS/triai` 的绝对路径。脚本只预览配置，
可用 `--store` 指定已授权的本地服务目录。`--desktop` 仅适用于 Linux。
安装和复核均不执行预览脚本，也不修改客户端配置。

## 镜像内程序、资源与许可预检

在对应的 macOS 构建环境中，用独立的宿主摘要和暂存阶段已经核对过的五个附带程序摘要校验实际镜像。每个目标各执行一次。

~~~bash
python3 -B tools/release/macos/image_preflight.py "$DMG" "$TARGET" "$HOST_SHA256" "$SIDECARS_JSON" "$APPROVED_RESOURCES_JSON" > "$TARGET-image.json"
~~~

第四个参数是 JSON 文件。键为 triai、triai-daemon、triai-reader、triai-analyzer 和 triai-bootstrap，值为各自的 64 位小写 SHA-256。按 [Tauri 的 macOS 打包逻辑](https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-bundler/src/bundle/macos/app.rs)，当前产品名对应 `triAI.app`，Cargo 主程序对应 `Contents/MacOS/triai-desktop`。五个附带程序位于同一目录，名称不带目标后缀。若签名等步骤改写程序，必须取得对应阶段独立核准的摘要。

第五个参数是封装前独立核准的 `resources.json`。[Tauri 的资源路径规则](https://github.com/tauri-apps/tauri/blob/dev/crates/tauri-utils/src/resources.rs)保留列表配置的相对目录。检查器按暂存阶段的格式重建清单，与 `Contents/Resources/staged/resources.json` 逐字节比对，再核对同级 `assets/` 下每份资源和许可的路径、摘要及许可文本。资源清单缺项、出现额外文件或分发标记未获确认都会阻止通过。

Python 集成时从主线程调用 `macos.image_preflight.inspect_dmg(image, target, host_sha256, sidecar_sha256, resources)`。第四个参数使用 `stage_bundle.verify_complete` 返回的字典，第五个参数使用传入该函数的资源列表。调用放在镜像容器头检查后、归档复制前。签名流程单独调用的 `installed` 第五个参数为该阶段语法程序的独立摘要，仅核对宿主、五个附带程序和语法程序，不出具资源报告。

预检需要足够存放一份镜像副本的临时空间。它先核对私有副本的摘要，通过 [hdiutil](https://www.manpagez.com/man/1/hdiutil/) 只读挂载并禁止自动打开，核对安装树后解挂。失败和中断也会进入解挂流程，未确认设备移除时不出具成功报告。报告范围为 `macos-mounted-programs-and-resources`，包含清单摘要、资源数、独立许可文件数和模型状态。许可条款审核、原生启动、服务隔离、签名、公证和安装升级仍需独立完成。
