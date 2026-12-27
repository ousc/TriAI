# triAI 桌面宿主

独立 Cargo 工作区只包含 triai-desktop。依赖解析与仓库根目录分离，首次生成的 Cargo.lock 应经审阅并保存，后续执行带 --locked 的构建。主窗口标识固定为 main，不注册本地文件或外部程序命令。

在 apps/desktop 目录安装锁定的前端依赖后，使用已安装的 Tauri 2 CLI 执行 `cargo tauri dev`。开发服务器仅监听 127.0.0.1:5173。生产路径先执行 `pnpm run build`，再在 src-tauri 目录执行 `cargo build --locked --release --features custom-protocol`。通过 Tauri CLI 时使用 `cargo tauri build --no-bundle`。独立发行构建不使用开发服务器，缺少 custom-protocol 时编译失败。

核验时关闭开发服务、断开网络、从无源码的空目录启动生成的可执行程序。确认窗口加载正式入口，记录本地资源请求和主页面内容。缺少后台连接时应显示不可用。单独在临时副本删除 Vite 清单中的动态脚本，重建必须报告缺失文件。运行 `cargo test --locked --features custom-protocol` 核对正式模式导航策略，另用默认调试配置核对开发端口。服务连接和安装包封装另行验收。

## 离线验收

在本目录执行下列命令。先核对资源和权限，再单独在有图形会话、已断网的机器上验证 WebView。

```sh
python3 -B checks/test_offline.py
python3 -B checks/offline.py
cargo test --locked --features custom-protocol embedded_assets::
cargo build --locked --release --features offline-smoke --target-dir target/smoke
python3 -B checks/offline.py --binary target/smoke/release/triai-desktop
```

Windows 使用对应的 .exe 文件。前两项只需 Python 标准库，从第二项起需先构建正式前端。检查覆盖入口、动态导入、样本隔离、资源清单、目录重定向、权限和 CSP。未指定程序时，结果中的 `webview` 为 `not_run`。

内嵌资源测试直接读取正式入口使用的 Tauri Context，逐字节核对脚本、样式、异步模块和其他清单资源。测试不启动 WebView，浏览器实际渲染与资源请求由后两步单独验收。

只给 `--binary` 传入本次构建且可信的专用验收程序。脚本检查开发端口已关闭，在仅包含测试文件的临时目录启动程序，等待本地脚本、样式与主区域加载。验收程序会自行退出，不能用于打包发布。

专用构建还会打开一个无权限的隐藏窗口。主窗口的读取和取消命令应通过窗口权限检查，并因没有业务会话而返回 `UNAUTHORIZED`。第二个窗口调用同一命令时必须被 Tauri 拒绝。两个窗口均需拒绝仓库管理、文件读取和外部程序调用。主窗口还会尝试导航到资源路径，并加载一个跨源的回环地址脚本。验收要求导航被拦截、原页面保持不变，并收到强制执行的脚本 CSP 违规事件。普通网络错误不能替代该事件。

脚本核验两项成功标记、退出状态和测试文件内容是否泄漏。报告记录拒绝类别以及程序和静态文件各自的摘要。脚本不负责切断网络。应在同一构建中留存资源清单，并另存系统网络隔离和请求记录。

## 主窗口权限

`main-local` 仅授予本地主 WebView 两条应用命令。每次调用都核对原生窗口与 WebView 的标签、页面地址和当前会话。正式版只加载内嵌入口，开发版只允许固定的本地开发地址。哈希路由可变化。子窗口、外部脚本、文件和程序调用均不获授权。

`triai_read` 接受 context、search、references、calls、trace、impact、query 和 explain。除 context 外须固定发布。工作区由宿主指定，服务端继续核对实际读取权限。当前会话不开放 replay。`triai_cancel` 只接收本会话的请求编号。授权失效后丢弃迟到的结果，临时连接错误允许重试。错误提示只保留类别。

`node --test checks/bridge.test.cjs` 使用替代的 IPC 入口检查脚本行为。`cargo test --locked` 覆盖原生策略与命令参数。离线启动验收独立运行，不建立业务会话。正式联验还需在实际 WebView 中记录获准请求、拒绝类别与离线资源清单。

## 仓库管理授权

Linux 正式窗口在启动时检查宿主继承的专用管理连接。只有连接通过工作区和仓库身份检查，才会动态注册 `src/repositories-capability.json`，并向主窗口提供独立的 `window.triAIRepositories`。每个连接绑定一个仓库。默认权限清单保持只读。工作区地址、仓库名称和网页参数均不能创建管理授权。开发模式、离线启动验收及尚未接入专用通道的平台停用管理入口。

仓库操作固定使用 `triai_repository_sync`，修改请求带上当前修订号。管理连接失效后只读查询仍可继续。关闭窗口、退出程序或撤销读取授权都会终止管理通道。再次授权需由可信启动方重新提供连接。对已送达但未收到回执的修改，重新读取仓库状态后再决定是否提交，避免重复操作。

授权窗口还可通过 `window.triAIRepositories.task` 查看本仓任务、读取事件、取消和重试。专用命令 `triai_repository_task` 只接受 `jobs`、`job_events`、`job_cancel`、`job_retry`。请求号使用 `task-` 加正整数，参数必须匹配当前工作区和仓库。任务管理与仓库管理共用专用连接和撤权通知。连接忙时可稍后重新读取。取消或重试若未收到回执，应先查询任务状态。

## 调用原文授权

只有专用通道握手明确授予原文读取权限，并且宿主成功注册 `src/source-capability.json` 时，主窗口才会收到 `window.triAIRepositories.source`。普通只读连接和仅有仓库管理授权的窗口均不开放此接口。

专用命令 `triai_repository_source` 只接受 `call_source`。请求须绑定工作区、仓库、发布、蜜标识和三个十进制关系参数。宿主核对回执与原请求是否匹配，返回归档片段和原始偏移。单次最多读取 64 KiB。页面不能指定路径、对象标识或读取范围。授权失效后丢弃在途回执。归档缺失时由服务报告错误，不会回退到工作树。

## 发布目录授权

可信启动方单独授权目录查询，宿主注册 `src/directory-capability.json` 后，打包应用的主窗口才能通过 `window.triAIRepositories.directory` 调用 `triai_repository_directory`。此命令只接受 `list_directory`。空路径表示根目录，子目录使用相对路径。每页最多返回 64 个条目，包含名称和目录标记，回执附带提交号及下一页游标。

目录查询读取指定发布中的仓库快照，不访问工作树或文件内容。目录请求被拒绝时，仓库同步和调用原文的独立授权保持有效。整个管理连接失效时，所有在途目录回执均会丢弃。
