# GitHub Actions 构建和发行计划

对应任务 [04](04-native.md)、[05](05-checks.md)、[25](25-packaging.md)、[26](26-stress.md)、[27](27-signing.md)、[28](28-release.md)。checks.yml 和 native.yml 已有本地定义，托管执行待核对。打包与发布流程待实现。

## 工作流与发布门槛

| 文件 | 触发 | 必须完成的工作 |
|---|---|---|
| checks.yml | pull_request、main 推送、workflow_call；启用合并队列时加 merge_group | 检查工作流、链接和规则清单，再并行执行 Rust、前端和 Lean 作业，调用 native.yml，最后汇总 |
| native.yml | workflow_call、手动复查 | 四个原生目标逐一链接和运行已接入的原生依赖。各自记录工具版本、链接信息和结果 |
| bundle.yml、internal-nightly.yml | workflow_call、手动指定提交、受保护 main 每日 UTC 18:17（TRIAI_NIGHTLY_INTERNAL=true 启用） | 先通过同一提交的 checks.yml，再并行生成四目标未签名内部包，验证安装。手动和定时运行永不申请签名权限 |
| release.yml | 受保护的 v* 标签 | 核对版本、main 祖先关系和完整提交。复用 bundle.yml，核验同提交的任务 26 报告及回退演练，受保护环境完成签名、封装和任务 27 验收。最后审批发布 |

05 从已有工程开始，04 合入后强制原生验证，14 增加全关系差分，19 加语法包，22 加检索，24 加前端，25 加安装包。工作区或样本缺失必须失败。将 [PR 必需检查](https://docs.github.com/en/actions/reference/workflows-and-actions/workflow-syntax) 固定为 checks.yml 的汇总作业，禁止在工作流入口按路径跳过。汇总用 `if: always()` 检查所有必需依赖结果和预期目标清单，失败、取消、意外跳过或缺失均阻断。矩阵用 `fail-fast: false` 保留各目标诊断。普通 PR 可取消旧运行，正式标签按版本互斥。

## 首批目标

| 平台 | [托管 runner](https://docs.github.com/en/actions/reference/runners/github-hosted-runners) | Rust target | 制品 | 安装验证 |
|---|---|---|---|---|
| macOS Apple Silicon | macos-15 | aarch64-apple-darwin | .dmg | 原生 arm64 环境加载应用、后台与动态库，验证签名、公证与首次启动 |
| macOS Intel | macos-15-intel | x86_64-apple-darwin | .dmg | Intel 环境独立启动，检查动态库架构与最低系统版本 |
| Windows x64 | windows-2022 | x86_64-pc-windows-msvc | NSIS .exe | 核对 MSVC 运行库、命名管道和中文路径。在缺少 WebView2 的机器断网安装时使用 [offlineInstaller](https://v2.tauri.app/distribute/windows-installer/) |
| Linux x64 | ubuntu-24.04 | x86_64-unknown-linux-gnu | .deb、.AppImage | 两种包分别验证 WebKitGTK 4.1、glibc、可执行权限、图形启动及无图形会话 CLI |

[ubuntu-22.04 托管镜像已进入退役期](https://github.com/actions/runner-images/issues/14254)。若支持 22.04，在 24.04 runner 的固定摘要 22.04 容器中编译全部 Linux 原生组件与应用，另用最低支持版本的干净虚拟机验证。[Tauri 要求按最旧目标系统构建 AppImage](https://v2.tauri.app/distribute/appimage/)。05 核对配额、磁盘及镜像可用性，跟踪 [macOS 15 退役计划](https://github.com/actions/runner-images/issues/15456)，换镜像时重新验证最低系统与 CPU 架构。

## 每个目标的构建步骤

1. 固定 checkout 提交与 Action 完整 SHA，关闭凭据持久化。锁定 Rust、Node、pnpm、Tauri CLI、语法包和模型版本。缓存键含信任域、系统、架构、工具链、特性和锁文件摘要。签名与发布作业不恢复 PR 缓存。
2. 核对 C/C++、CMake、Xcode 或 MSVC 与 SDK。Linux 安装 WebKitGTK、GTK、OpenSSL 和打包依赖。按[引擎选型](../../spec/engine.md)核对 lbug、LanceDB/Arrow、语法 ABI 和推理运行时。锁文件外下载的原生库、模型与打包工具须校验来源和摘要，保留许可记录。禁用开发机库路径，防止误链。
3. 执行 `cargo fmt --all -- --check`、`cargo clippy --locked --workspace --all-targets -- -D warnings`、`cargo test --locked --workspace`。04 的 `cargo test --locked -p triai-store --features native --test native` 验证非 ASCII 路径、重复键、回滚、超时和重开。24 起先安装前端及宿主所需资源，执行 `pnpm install --frozen-lockfile`、`pnpm --filter @triai/desktop typecheck` 和 `pnpm --filter @triai/desktop test`。
4. Lean 单独使用托管 Linux 作业。在 lean/ 按 lean-toolchain 安装，运行 `python3 model/generate.py`，用 `git status --porcelain -- model TriAI` 检查输出为空，再执行 `bash check.sh`、`lake env lean Projection.lean` 和 `lake env lean --run Demo.lean`，核对预期输出。14 起用同提交参考结果在仓库根执行 `python3 -B tools/oracle/test_review.py`，完整差分见 [14.02](14.02.md)，另运行 `python3 tools/ci/check_tasks.py`。性能测试服务器无需安装 Lean。
5. 同目标编译 CLI、后台和独立进程。按 [Tauri externalBin](https://v2.tauri.app/develop/sidecar/) 为输入文件加目标三元组，Windows 保留 .exe。打包后检查实际安装路径、权限、架构和动态库依赖，MCP 使用安装后的稳定路径。附资源、版本与许可，许可未确认的模型不分发，验证离线导入及未就绪提示。
6. 按固定配置打包，运行 `cargo run --locked -p xtask -- verify-artifacts`。四个目标共五个安装制品。用未安装 Rust、Node 或编译器的干净机器复验最终文件，覆盖首次启动、建库、断网查询、MCP 初始化、关闭窗口后继续读取、卸载重装。人工 GUI 记录须绑定最终制品摘要。

## 发布权限与回退

- 默认 `contents: read`。不向 PR 提供密钥、写令牌、签名环境或常驻自托管机器。禁止通过 pull_request_target 或高权限 workflow_run 执行 PR 脚本与制品。[Actions 安全使用](https://docs.github.com/en/actions/reference/security/secure-use)
- 获取完整历史，解析标签至提交，确认其在受保护 main 历史内且各包版本一致。签名前和发布前再次核对标签未移动、该版本未发布。只接收本次受信运行的同提交制品，绑定运行编号、尝试号、目标、制品 ID 和摘要。签名与最终发布分别使用[受保护环境](https://docs.github.com/en/actions/reference/workflows-and-actions/deployments-and-environments)。签名作业只运行审核过的封装与签名步骤，不执行依赖安装或仓库构建钩子。仅最终发布作业获 contents 写权限。
- [macOS](https://v2.tauri.app/distribute/sign/macos/) 从内到外签原生库、附带程序和应用，封装签名 DMG 后公证装订，使用 codesign、spctl 和 stapler 核对。Windows 先签内部 EXE 和 DLL，再封装签名安装器，核对时间戳。Linux 使用签名清单核验两种文件。安装检查在不含签名凭据的独立环境进行。
- 清单记录最终文件名、长度、提交、目标和 SHA-256。上传至未公开的发行草稿，下载复核全部五件及清单后再一次公开。禁止重新编译已验收制品，禁止覆盖已有资产。缺件、篡改、重复版本或验签失败均阻断。首发失败时停止分发，保留失败记录，核对数据备份与重新安装结果。
