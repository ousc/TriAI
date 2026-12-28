# 安装制品清点

在仓库根目录使用 Python 3.9+，仅依赖标准库。测试在临时目录写入少量字节，结束时自动清理。

```sh
python3 -B tools/release/test_verify_artifacts.py -v
python3 -B tools/release/verify_artifacts.py inventory.json installers \
  --commit "$EXPECTED_COMMIT" --version "$EXPECTED_VERSION"
```

从受信构建记录独立取得完整提交和版本（去掉标签前缀 v）。Git 提交标识按仓库的对象格式使用 40 位或 64 位小写十六进制，禁止全零、缩写或截断。安装文件摘要始终使用完整的 64 位 SHA-256。使用只读、核验期间不变的目录。清单放在目录外，采用 UTF-8 JSON 数组，最大 64 KiB。每项包含以下字段。

| 字段 | 内容 |
| --- | --- |
| name | 目录内实际文件名 |
| target | Rust 目标三元组 |
| version、commit | 构建版本和完整提交 |
| size | 最终文件字节数，正整数 |
| sha256 | 文件 SHA-256 小写十六进制 |

目录和清单严格对应[四平台矩阵](../../docs/tasklist/ci-matrix.md)中的五件制品。两个 macOS 架构各一份 .dmg，Windows x64 一份 .exe，Linux x64 各一份 .deb 和 .AppImage。签名、装订或重新封装后重新生成清单。

退出码 0 仅表示清单和文件相符。1 表示清点失败，2 表示命令参数错误。在清点通过后加上 `--require-signatures` 仍返回 3，阻止将清点成功用作发布授权。工具不检查包内版本、处理器架构、编译来源、安装能力或签名。清单与包一起被替换时，单靠摘要无法判别。

## 正式验收条件

按[签名与平台信任](../../docs/tasklist/27-signing.md)在受保护环境核对标签、提交和构建记录。macOS 核对应用、嵌套程序和磁盘镜像的签名身份、公证与装订结果。Windows 核对安装器及内部 EXE、DLL 的签名身份和时间戳。Linux 使用预先信任的发布密钥验证覆盖两种文件的清单签名。独立保存系统验签、篡改拒绝和干净主机安装记录，关联最终摘要。缺少凭据或任一验收记录时，仅供内部测试。

## 构建身份

每次托管运行使用独立根目录，按 `internal/` 和 `final/` 隔离未签名与最终文件。阶段目录内包含 installers/、inventory.json 和 builds.json。封装后重新取摘要，禁止用同名覆盖。约定每个安装文件独立上传，构建记录是五项数组，每项含 inventory 的全部字段，以及 stage、run_id、attempt、artifact_id。后三项为正整数，artifact_id 在一次清点中唯一。sha256 指下载解包后的安装文件字节。

从受信运行元数据取得执行编号和尝试号，从受保护标签去掉 v 得到版本，并核对该提交的工作区与桌面版本。使用 `python3 -B tools/release/build_identity.py ROOT internal COMMIT VERSION RUN_ID ATTEMPT` 复核。构建记录应独立于待测制品取得，本地检查不认证托管平台或签名。

## 内部包归档

完整内部包模式只接受受保护引用。上游须在同次运行中分别上传五个安装文件，每个制品仅有一个顶层文件。另一个名为 `internal-inventory-RUN_ID-ATTEMPT` 的制品只包含 `inventory.json` 与 `builds.json`。缺少任何生产步骤时，完整验收失败。

`internal_archives.py plan` 在下载前核对目标、构建记录和提交。`collect` 从 `by-id/制品编号/` 逐件核对文件名、大小、SHA-256 和容器头，全部通过后才生成 `internal/installers/`。容器头检查不能代替包内架构、安装和启动测试。[Linux 独立宿主包](linux/README.md) 使用单独的清单，下载复核后留存 `host-receipts.json`。

## 候选复核

`candidate/check.py` 需要 Python 3.11+（3.10 需安装 tomli）和含完整历史的 Git 工作副本。受信流程负责在每个阶段刷新标签和 origin/main 并独立获取托管平台元数据。元数据文件包含 ref（完整标签引用）、oid（标签对象 ID）、protected（受保护标志）、main（主分支完整提交）及 published（已占用版本或标签列表）。本地工具只核对这些输入，无法独立认证平台策略。

运行 `python3 -B tools/release/candidate/check.py REPO TAG META.json LOCK.json freeze` 冻结候选。将 LOCK.json 保存在工作区外的受保护位置，签名前用 before-sign、公开前用 before-publish 替换最后的阶段名，分别提供最新的元数据。每次读取标签对应提交中的包版本，避免工作树修改影响判定。失败时停止流程，禁止覆盖已冻结的记录。测试入口为 `python3 -B tools/release/candidate/test_candidate.py`，仅操作临时本地 Git 历史。

## 暂存与验收

在隔离的构建目录运行 `python3 -B tools/release/stage_bundle.py INPUT SRC_TAURI/staged TARGET COMMIT VERSION`。INPUT 的 bin/ 放置 triai、triai-daemon、triai-analyzer 三个同目标程序，Windows 加 .exe。programs.json 以无扩展名程序名为键，逐项给出 target、commit、version、sha256。检查目标文件头后，按 Tauri externalBin 命名复制。staged/bundle.json 仅供与真实宿主配置合并，不能单独构建安装器。macOS 覆盖配置沿用原生测试的 14.0 部署目标，最低支持版本需实机复核。

resources.json 是按资源列出的数组。每项包括相对 assets/ 的 path、kind（library、grammar、model、tool 或 runtime）、source、version、sha256、license（许可文件相对路径）、license_sha256 和布尔值 redistribute。许可审批须独立完成。仅放入可分发文件，未知许可模型不得进入 assets/。未附模型时暂存报告 INDEX_NOT_READY，离线导入后另验索引状态。

安装文件清点时追加 `--builds BUILDS --stage internal --run-id RUN_ID --attempt ATTEMPT` 才能同时核对运行身份。随后按[干净系统验收](install/README.md)留存安装记录。

### 安装包 GPG 清单

CI 只构建安装包。下载同一受信运行的记录及五件制品，核对运行来源后用 internal_archives.py collect 归集到 ROOT/internal。签名在本机使用 GPG 和仓库本地配置 triai.gpgFingerprint。签名口令由 GPG 自行处理。

```sh
python3 -B tools/release/gpg_manifest.py sign ROOT COMMIT VERSION RUN_ID ATTEMPT
python3 -B tools/release/gpg_manifest.py verify ROOT COMMIT VERSION RUN_ID ATTEMPT --fingerprint TRUSTED_PRIMARY_FINGERPRINT
```

签名和验签入口都校验 inventory.json、builds.json 和 installers 中的五个文件。输出为 internal/checksums 下的 SHA256SUMS 与 SHA256SUMS.asc。收件人通过独立渠道核对完整主密钥指纹，验签后对照清单核对下载文件。GPG 仅证明清单签名及文件一致性，不赋予操作系统发布者认证。
