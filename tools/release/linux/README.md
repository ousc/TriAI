# Linux 安装包

## 完整客户端

`bundle.yml` 的 `internal` 模式以 Ubuntu 24.04 x86_64、glibc 2.39 和 WebKitGTK 4.1 为基线。
正式桌面程序、CLI、后台、读取器、首建程序和分析器安装到 `usr/bin`。
语法工具、资源清单和许可放在 `usr/lib/triAI/staged`。应用菜单、图标与 Skill 位于 `usr/share`。

Deb 和 AppImage 都在 `usr/share/triai/clients` 下提供 `render.py`、`codex.toml`、`claude-code.json` 和 `cursor.json`。
四个文件的权限均为 `0644`。通过 Python 3.11 或更高版本运行预览工具，使用 `--desktop` 指定已打开的桌面工作区，或用 `--store` 指定独立服务的库目录。
配置中的命令需要指向稳定的 CLI 绝对路径。AppImage 的临时挂载路径会随进程退出失效，不能用作长期配置。
安装包保留 `usr/share/triai/skills/triai` 下的 Skill 与请求样本，不会自动注册客户端。详见 [Agent 接入](../../../integrations/README.md)。

两种封装共用同一份安装目录。Deb 根据六个程序及语法工具推导系统依赖。
AppImage 使用相同的系统运行库，默认启动桌面，加 `--cli` 后将剩余参数传给 CLI。
运行时摘要须同时匹配独立批准的 `TRIAI_APPIMAGE_RUNTIME_SHA256` 和资源审批清单中
`appimage-runtime` 的记录。该工具的许可原文随第三方声明一起交付。

打包后分别读取 Deb 数据归档和 AppImage 的 SquashFS，逐项比对路径、文件权限与摘要。
工作流保留 `linux-deb.json` 和 `linux-appimage.json`，包含平台版本与依赖检查结果。
实际安装、桌面启动及离线查询由 [25.02](../../../docs/tasklist/25.02.md) 记录。

## 内部宿主包

`bundle.yml` 的 `linux-deb` 模式只生成 Debian 包，`linux-host` 模式还生成 AppImage。两者均要求已保护的 Git 引用、完整提交号、同次检查通过和宿主离线 WebView 验收通过。独立运行 `desktop-linux.yml` 仅做宿主检查。合成演练仍使用 `rehearsal`。

包中包含冻结依赖构建的 Tauri 正式宿主、命令行程序、本项目许可和 `usr/share/triai/skills/triai` 下的 Skill 与请求样本。打包不会修改任何客户端注册信息。两个程序使用 Ubuntu 24.04 x86_64 的系统库。后台、隔离 reader、分析器、外部语法和模型未随包交付。内部包仅供检查宿主和 CLI，标记为 `unsigned-host-cli-only`，不得用于完整五件清单、签名或对外分发。

Debian 包由 dpkg-deb 生成。AppImage 使用 squashfs-tools 和 [AppImage type2-runtime](https://github.com/AppImage/type2-runtime) 的 x86_64 运行时。受控仓库变量 `TRIAI_APPIMAGE_RUNTIME_SHA256` 必须来自独立审查，记录对应版本、许可与来源。下载的 continuous 文件更新或摘要未设置时，AppImage 阶段拒绝继续。不会从下载内容自动生成受信摘要。Debian 单包模式无需这一变量。

打包前核对正式宿主与离线验收程序各自的摘要，并复核验收时的 Vite 资源目录及权限。Debian 的 Depends 从两个程序实际引用的系统符号推导。解包后按清单核对程序、许可、Skill、图标、启动项、权限和动态库，拒绝额外文件。再从临时目录验证 CLI 版本、自检、离线查询、蜜回放、MCP 初始化、八项只读工具和无服务时的错误返回。独立网络命名空间、D-Bus 和 Xvfb 用于核对实际窗口的进程与可见性。这些检查不覆盖安装器系统注册、FUSE 挂载或干净机器升级。AppImage 经托管制品下载后可能需恢复执行位。

当前最低构建与验收环境为 Ubuntu 24.04 x86_64、glibc 2.39、WebKitGTK 4.1 和 GTK 3。打包时逐程序读取 ELF 版本需求，超出基线时报告程序名与所需版本。两种格式均使用解包后的启动入口，图形检查记录 Xvfb 窗口可见，命令行检查使用无显示器环境。

CI 为每件分别保留三天。下载核对后，`host-receipts.json` 记录提交、运行编号、尝试号、制品 ID、大小与摘要，以及系统包版本、Deb 控制字段或 AppImage 运行时摘要、程序依赖、glibc 版本符号和启动结果。双格式构建要求两包内程序摘要和依赖记录一致。生成流程不使用签名凭据，也不调用发布接口。离线规则测试入口为 `python3 -B tools/release/linux/test_host_package.py`。

## 独立服务归档

受保护的 linux-deb、linux-host 流程还会并行构建 Linux 服务，独立归档为 `unsigned-linux-service-pair.tar.gz`。宿主包仍只包含桌面程序和 CLI。服务归档只包含 triai-daemon、triai-reader、版本清单和三份核验记录，独立标记为 `unsigned-linux-service-pair-only`。两类归档都不能作为完整安装包提交清点。

服务作业先独立构建无默认特性的 reader 并保留 Cargo 消息，再从锁定源码构建 native daemon。必须通过 [ELF 静态预检](PAIR_PREFLIGHT.md)、系统装载器核对、真实 IPC 两页查询、reader 缺失拒绝和游标重用拒绝。打包器校验这些记录指向同一对程序和同一系统 C++ 运行库，下载后复核归档摘要、逐项内容及可执行权限。服务作业失败时工作流失败，不能用宿主包的成功替代。
