# 发行中止与工作区恢复

## 自动构建和发布

[Build and release TriAI](../../.github/workflows/release.yml) 在创建受保护的稳定版本标签 `vX.Y.Z` 时运行。标签必须指向 main 历史中的提交，工作区、各包和桌面版本必须一致。先在受保护分支上手动运行该工作流检查构建。手动运行只产出 Actions 制品，跳过签名和发布。

| 平台 | 下载内容 |
| --- | --- |
| macOS | Apple Silicon 和 Intel 各一份 DMG |
| Windows x64 | NSIS 安装程序 |
| Linux x86_64 | Debian 包和 AppImage |
| 网页 | `triai-web.tar.gz` 含静态页面、只读网关、Nginx 示例和[部署说明](../install/web.md) |

### 首次配置

1. 保护 main 和 `v*` 标签。限制标签创建者，禁止移动和删除标签。为 `release-sign` 和 `release-publish` 分别创建仅允许发布标签的 GitHub 环境。按发行审批要求配置审核人并禁止自审。工作流在环境放行后自动继续。仅最后一个作业需要仓库内容写权限。
2. 按[资源核准说明](../../tools/release/resources/README.md)准备每个目标的资源，在仓库变量 `TRIAI_RESOURCES_SHA256` 中按目标三元组填写各自 `approval.json` 的 SHA-256。目标为 `aarch64-apple-darwin`、`x86_64-apple-darwin`、`x86_64-pc-windows-msvc` 和 `x86_64-unknown-linux-gnu`。设置 `TRIAI_TAURI_CLI_VERSION` 为核准的完整 2.x 版本，设置 `TRIAI_APPIMAGE_RUNTIME_SHA256` 和 `TRIAI_WINDOWS_RUNTIME_SHA256`，分别对应 x86_64 type-2 runtime 文件和[离线 Windows 运行库](../../tools/release/windows/README.md)的 `resources.json`。上述 SHA-256 均为 64 位小写十六进制。
3. 构建默认从 `tools/release/resources/approved/<目标>/` 和 `tools/release/windows/approved/<目标>/` 读取审核文件。大文件可独立存放。配置仓库变量 `TRIAI_INPUT_ARCHIVES`，按目标填写 JSON，格式如 `{"x86_64-pc-windows-msvc":{"url":"https://example.org/inputs.zip","sha256":"<压缩包摘要>"}}`。ZIP 根目录包含 `resources/approval.json` 及同目录完整资源，Windows 还需 `windows/resources.json` 和 `windows/assets/`。仅使用可分发的受信 HTTPS 资源，禁止将凭据写入变量。下载后先验包，再走原有资源核验。缺件即停止。
4. 将专用 GPG 签名私钥的 ASCII armor 文本及口令分别存为 `release-sign` 环境密钥 `TRIAI_RELEASE_GPG_KEY` 和 `TRIAI_RELEASE_GPG_PASSPHRASE`。仓库变量 `TRIAI_RELEASE_GPG_FINGERPRINT` 填独立核实的 40 位大写主密钥指纹。签名和发布作业均不检出源码。GPG 签名覆盖下载文件清单，不能替代 Apple 公证或 Windows Authenticode。
5. 核对平台安装、资源许可和回退记录后再批准分发。五份安装包按同一提交、运行编号、尝试号和制品 ID 核对，连同网页包一起签署 `SHA256SUMS`。工作流临时暂存，逐件回读比对，再次核对标签和主分支后转为公开。若同版本已有 Release（含未公开版本），停止并保留现场。重新构建须重跑全部作业，不能混用不同尝试的产物。

下载页为 [GitHub Releases](https://github.com/ousc/TriAI/releases/latest)。用户可用独立可信的主密钥指纹确认 `release-key.asc`，再执行 `gpg --verify SHA256SUMS.asc SHA256SUMS` 和 `sha256sum --check --ignore-missing SHA256SUMS`，核实已下载的对应文件。

## 隔离演练

[演练工作流](../../.github/workflows/rehearsal.yml) 由手动选择受保护版本标签触发。每次检出完整历史，核对标签对象、提交、main 祖先关系及版本。运行编号和尝试号参与摘要，重试须从头核对。管理员应分别为 rehearsal-sign、rehearsal-final 设置必需审核人，禁止自审，核对环境规则后再登记人工批准。两个环境都不配置密钥。未配置审核规则时，作业成功不能记作人工审批。

[打包演练](../../.github/workflows/bundle.yml) 可由候选工作流调用或手动选择引用并填写对应完整提交号。四个平台分别检查独立 Tauri 宿主、合成程序头、资源许可和安装记录格式。演练工作流用临时目录和合成文件重建各阶段输入，五件文件均不可安装。平台签名、干净机器安装、性能数据和线上版本占用仍需真实记录。演练作业仅有仓库读取权限。

在隔离验证机的仓库根目录运行下列命令。Python 需要 3.11 或带 tomli 的 3.10，Git 需能建立本地临时仓库，Rust 依赖须事先备齐。不要为演练创建远端标签。

```sh
python3 -B tools/release/publish/test_gate.py -v
cargo test --locked --offline -p triai-store --test recovery_guide
```

第一项检查候选状态和备份副本保护，第二项使用真实存储接口重放固定归档。保存两份原始日志、命令退出状态和 UTC 时间。演练的临时目录结束后销毁。

## 分发控制

| 故障 | 处置 | 复核 |
| --- | --- | --- |
| 公开前缺报告、报告跨提交或跨运行 | 停止入库，列出缺项，原版本保持可用 | 核对测试、性能、信任、安装、许可、用户指南、恢复和回退报告的内容摘要及制品 ID |
| 审批拒绝、标签被改、版本已占用 | 保持候选不可见，保留拒绝记录 | 原资产字节及已有版本不变，不得移动标签或覆盖重传 |
| 暂存缺件、同名冲突或回读异常 | 停止切换，封存候选 | 在空目录分别回读两份 DMG、EXE、Deb、AppImage 和清单，复核名称、大小、架构与摘要。审批后再查一次 |
| 公开后首次启动失败 | 停止下载与更新入口，暂停自动重试，留存故障包与日志 | 用独立客户端确认分发已停止，已下载副本列入影响范围。演练用 stopped.json 覆盖可见状态，保留原标记及六件文件 |

正式分发时，值班人应记录实际渠道、停止时间和核验结果。首次发行没有旧版可退时，保持停止分发，只做数据恢复。已有旧版时，先在副本上验证数据格式兼容和旧版签名。修复包使用新版本号，重新走完整审批。

## 数据与安装复核

1. 停止后台写入，记录当前 Head、规则版本、工作区及其权限。保留当前目录和故障前受信备份，分开保管清单摘要。按[离线恢复步骤](../recovery/README.md)在全新空目录检查副本。签名、摘要、父版本、原文或审核记录缺失时隔离副本，禁止替换原目录。
2. 断开源码和模型访问，重放固定查询，逐字节核对原文与蜜。演练预期 p0 的 R01 为假、p1 为真，含 CRLF 的五字节原文一致。父版本错误与来源缺失均应停在位置 1，触发 STALE_PARENT 或 REPLAY_MISMATCH，原 Head 仍为 p1。
3. 有可用安装包后，按[干净系统验收](../../tools/release/install/README.md)核对对应目标的最终摘要和信任记录。分别记录首次启动、建库、断网查询、关窗后 MCP 读取、停服错误、卸载重装和重开结果。没有通过验证的包时将安装复核记为待办，保留已核对的数据副本。
4. 经负责人复核后单独安排工作区切换，重新连接客户端，对照原查询、版本、原文和蜜。对不上立即停止切换，保留两份目录及失败位置。

## 事件记录

每次演练或故障归档一条时间线，按 UTC 排序，附操作者和审核人。记录标签对象与完整提交、运行与尝试号、候选和清单摘要、六件文件清单、审批及拒绝原因、停止前后的可见性。另附设备与系统、安装包摘要、备份清单摘要、恢复前后 Head、查询与蜜核对结果、首个失败位置和后续版本。受限原文和访问凭据不写入公共日志。
