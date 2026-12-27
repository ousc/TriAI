# Linux 双格式清单

`manifest.py` 供独立环境离线使用。它沿用[签名交接](../README.md)的五件制品清点规则，只选出同一次运行的 Linux x64 Deb 和 AppImage。工作流未指定签名算法，这里提供 Ed25519 分离签名适配。使用其他签名方案时仍可按原约定提交独立记录。

## 输入

- 将本次运行目录 `ROOT` 只读挂载。生成清单只读取 `internal/`，验签只读取 `final/` 下的构建制品。两阶段各自需要 `builds.json`、`inventory.json` 和 `installers/` 中的五件文件。复核期间不得替换路径或文件。
- 从独立受信控制面取得完整提交号、版本、运行编号、尝试号和对应阶段 `builds.json` 的 SHA-256。不得根据待验目录自行填写预期摘要。
- 验签环境预装受审的 Python 和 `cryptography`，无需联网或安装依赖。受信公钥放在运行目录外，采用 Ed25519 原始公钥格式，共 32 字节。预期指纹为这些原始字节的 SHA-256 小写十六进制字符串，须由独立信任配置固定，与 Linux 预期身份一致。工具不读取私钥。

## 生成待签清单

```sh
python3 -I -B tools/release/sign/linux/manifest.py prepare \
  ROOT COMMIT VERSION RUN_ID ATTEMPT --builds-sha256 INTERNAL_BUILDS_SHA256
```

默认沿用内部制品名。若正式发布将更名，在生成时用 `--deb-name` 和 `--appimage-name` 传入已经确认的最终文件名。两个包都必须在生成清单前完成封装，分离签名不会改动安装包。签名后若改变包内容或名称，必须重新交接。

成功后，标准输出是需要交接的完整字节。两条制品记录按文件名排序，字段按键名排序，使用紧凑 UTF-8 JSON 数组，末尾有一个 LF。每项只含名称、目标、版本、提交、大小和 SHA-256。保留末尾换行和全部原始字节。清单交给另行授权的签名环境处理。此时不需要最终上传 ID、验签日志或 `signatures.json`。

## 受保护环境签发

签署控制器使用独立预装、固定版本的 `issue.py` 和 `cryptography`。将上述运行目录和审批材料只读挂载。签署控制器负责核验审批来源、标签现状、时效和单次使用，在签署前再次比对获批清单的原始摘要。私钥仅由控制器保管。

控制器创建匿名 Linux `AF_UNIX / SOCK_SEQPACKET` 套接字对，以同一用户启动子进程，只传递子端文件描述符。子进程的调用参数为

```sh
python3 -I -B tools/release/sign/linux/issue.py "$ROOT" \
  --approval "$APPROVAL" --approval-id "$ID" --approval-sha256 "$DIGEST" \
  --policy "$POLICY" --actions-policy "$ACTIONS_POLICY" \
  --public-key "$KEY" --fingerprint "$FINGERPRINT" --signer-fd "$FD"
```

审批文件和公钥使用运行目录之外的绝对路径。审批文件包含以下字段。

| 字段 | 内容 |
| --- | --- |
| schema | `triai-linux-signing/1` |
| approval_id、commit、version、run_id、attempt | 受保护作业的审批编号、提交、版本、运行编号和尝试号 |
| actions_policy_sha256 | Actions 策略原始文件摘要，策略同时固定隔离作业的策略摘要 |
| internal_builds_sha256 | 内部五件制品的构建记录摘要 |
| manifest_sha256 | 两件 Linux 制品最终名称对应的原始待签清单摘要 |
| identity | 受信 Ed25519 原始公钥的 SHA-256 |

如有更名，传入与准备阶段相同的两个文件名参数。子进程复核 [Actions 原始制品和隔离记录](../../trust/actions.py)，然后仅发送一条清单原文消息并关闭写端。控制器拒绝时关闭通道，批准时返回一条 64 字节的原始签名消息后关闭。子进程用固定公钥验签，成功时仅在标准输出写入分离签名。控制器仅接受退出码 0 和完整输出。控制器、审批来源和实际密钥由受保护环境提供。此过程与下游独立复核分别留档。

## 核验已有分离签名

```sh
python3 -I -B tools/release/sign/linux/manifest.py verify \
  ROOT COMMIT VERSION RUN_ID ATTEMPT --builds-sha256 FINAL_BUILDS_SHA256 \
  --manifest MANIFEST.json --signature SIGNATURE.bin \
  --public-key PUBLIC_KEY.bin --fingerprint TRUSTED_FINGERPRINT
```

正式制品取得独立上传 ID 后，使用最终构建记录和实际安装包进行核验。签名须为 64 字节原始 Ed25519 签名，覆盖清单的完整原始字节。验签通过后，工具逐字段比对两件最终制品。已有清单即便采用不同排版，也必须由同一受信公钥验证原始字节。

退出码 0 表示本次操作成功，2 表示命令参数错误，3 表示交接阻断。验签成功时，标准输出只包含 [独立报告](checks.py) 的 `result` 对象。验收环境需另行核实独立性、离线状态与凭据隔离，附上对应的两条构建记录，并归档原清单、分离签名、公钥指纹与验签输出。此程序不生成环境证明、审批或发布授权。

两阶段记录由 [records.review](../records.py) 联合核对，要求同一次运行且上传 ID 不复用。签名环境的两条 Linux 记录共用一个日志摘要。独立复核另行采集报告，使用自己的日志摘要，不能复用签名环境的日志。两类日志均在相应核验完成后登记。
