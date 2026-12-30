# TriAI 桌面安装包

从 `main` 手动运行 **Desktop distribution**。同一提交的四个原生任务分别构建独立的桌面宿主、CLI、分析器、语法解析器、服务、引导程序和读取器。构建后重新打开安装文件，核对程序、资源与许可证。每个 Actions 工件含一个安装包和对应的 `.sha256`。手动构建仅有仓库读取权限，不会创建 Release。

| 文件名后缀 | 安装方式 |
| --- | --- |
| `aarch64-apple-darwin.dmg` | macOS 14 及以上的 Apple 芯片设备，打开后将应用拖到 Applications |
| `x86_64-apple-darwin.dmg` | macOS 14 及以上的 Intel 设备，安装方式相同 |
| `x86_64-pc-windows-msvc.exe` | Windows x64，预装 Microsoft Edge WebView2 和 Visual C++ x64 运行库后运行安装程序。可从系统的已安装应用列表卸载 |
| `x86_64-unknown-linux-gnu.deb` | Ubuntu 24.04 amd64，运行 `sudo apt install ./TriAI-0.1.0-x86_64-unknown-linux-gnu.deb`，由 apt 安装 WebKitGTK 4.1、GTK 3、Git 等依赖 |

macOS 应用使用本地 ad hoc 签名绑定同一次构建的读取器，未通过 Developer ID 公证。Windows 安装包未加 Authenticode 签名。系统可能显示未知开发者提示。使用 Git 仓库功能时需本机有 Git。

在下载目录中，Linux 用 `sha256sum -c 文件名.sha256`，macOS 用 `shasum -a 256 -c 文件名.sha256`，Windows PowerShell 用 `Get-FileHash 文件名.exe -Algorithm SHA256` 对照发布的摘要。校验和只能核对文件内容。发布时应另行核对构建提交和来源，若签名改变安装文件字节则重新计算摘要。

旧的内部验证流程和五件制品验收流程各自保留。这个入口只制作上述四件安装文件，不包含 AppImage 或外部模型。

## 单独发布桌面版 0.1.0

新建 `v0.1.0` 标签并匹配下述变量时，`desktop-distribution.yml` 在四项构建全部成功后调用 `release-desktop.yml` 签名并发布。常规 `release.yml` 默认仍按新建的受保护版本标签自动运行。

本次推送标签前，维护者在仓库 Settings → Secrets and variables → Actions → Variables 设置仓库变量 `TRIAI_MANUAL_RELEASE_TAG`，值为准确的标签名 `v0.1.0`，不带 `refs/tags/`。在创建标签之前回读确认。变量仅匹配一个标签，不支持通配符。

标签推送仍会运行旧流程的候选、来源和仓库检查。匹配这个变量时，旧流程跳过打包、签名和发布，避免重复发布。已经开始的自动发布不会因事后修改变量而安全地停止。若标签已经存在，先核查对应运行与 Release，不重复创建或移动标签。

桌面发布完成且对应的旧流程已结束后可删除该变量。其他新版本标签始终使用原自动流程，原有受保护引用、签名环境与发布环境检查保持生效。
