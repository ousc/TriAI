# 干净系统验收

每件制品从其目标架构的原生快照开始。使用实际声明的最低系统版本。独立记录系统镜像摘要、运行库清单、虚拟机或主机标识和断网方式。主机不挂载源码目录，禁用网络，清除开发工具、临时库路径、先前安装程序和测试数据。测试数据只用可分发的固定工作区，放在中文目录。

| 目标 | 复位后应核对 |
| --- | --- |
| macOS arm64、x86_64 | 各自独立镜像，核实最低系统、原生执行、动态库来源和安装路径 |
| Windows x64 | 无预装 WebView2，断网安装运行库，确认本机命名管道访问 |
| Linux x64 | Deb 与 AppImage 使用不同的复位轮次，核对 glibc、WebKitGTK 4.1、权限、图形启动及无图形 CLI |

仅复制验收脚本及其依赖文件到测试机。在 tools/release 目录运行 `python3 -B -m install.probe 安装绝对路径 数据绝对路径`。在安装前和整个流程完成、虚拟机复位后各运行一次，分别保存为 before 与 after。探针只读，检查 PATH、环境变量和给定目录。另查系统安装记录，确认没有隐藏的开发依赖。宿主探针用 Python，产品运行不依赖该探针。若系统自带编译器占位程序，须先复核主机，不能直接把探测失败改成通过。

按 receipts.py 的 STEPS 顺序记录安装、启动、建库、离线读取、关闭窗口、MCP 读取、停止后台、不可用响应、卸载、重装和重开。先完整记录 MCP 读取结果，再停止后台。服务不可用时，验收器将明确的服务不可用错误归类为 UNAVAILABLE，严禁把空结果或旧版本归入此类。

## 记录格式

每件制品对应 evidence 目录下的一个子目录，目录名由目标三元组拼接安装文件的扩展名组成，例如 x86_64-unknown-linux-gnu.AppImage。内含 receipt.json 和每步的原始日志，日志名采用步骤名加 .log。每份记录绑定到核验后的安装文件摘要。

- 顶层记录 installer（完整清单项）、source（measured）、host、release、cli_path、workspace、steps。
- host 记录 snapshot、minimum_system（探针的 system 值）、runtime、network_control、workspace_sha256、isolated、source_checkout、before 与 after。Windows 另记 webview_preinstalled。
- 每步记录 name、offline、status、log_sha256。成功时 status 为 ok。offline-query、mcp-query 和 reopen 同时记录 release、version 与 cli_path。mcp-unavailable 不得返回 release。

在 tools/release 目录执行 `python3 -B -m install.receipts INVENTORY INSTALLERS EVIDENCE COMMIT VERSION`。此检查只验证记录与制品间的关联，不能替代目标主机实测。
