# 签名与验签记录

本步骤将签名前后的五件制品和受保护环境独立取得的记录交给复核人。全程只读，运行目录在核对期间保持不变。签名凭据只在签名环境中使用，不写入记录或命令参数。

```sh
python3 -B tools/release/sign/test_records.py -v
python3 -B tools/release/sign/records.py ROOT COMMIT VERSION RUN_ID ATTEMPT --trust TRUST.json
```

退出码 0 允许提交独立复核，2 表示参数格式错误，3 表示阻断。未签名文件只能放在 internal，签名、装订或独立封装后的文件另行上传到 final。签名环境未取得凭据时不得生成受信交接文件，省略 --trust 将返回 3。原有清点程序的 --require-signatures 继续返回 3。

## 交接文件

internal 和 final 各自包含 [安装文件、清单与构建记录](../README.md)。两阶段使用同一提交、版本、工作流执行编号及尝试号，制品 ID 不得复用，安装文件禁止硬链接。以目标三元组和扩展名配对，允许重命名。Linux 采用独立签名，安装字节可以不变。

macOS 和 Windows 的安装文件本身需要签名。若签名前后字节相同，即使重新上传取得了新 ID，交接也会被拒绝。摘要变化本身不能证明签名有效。两个 macOS 架构各自提交验签日志，Windows 单独提交一份，Linux 两件共用一份，四份日志不可互换。信任配置、交接记录和日志都须为独立文件，不得通过硬链接复用。审批标识和身份字段不接受首尾空白或控制字符。

签名环境把 final/signatures.json 写成五项数组。每项字段均必填。

| 字段 | 核对内容 |
| --- | --- |
| input、output | 两阶段各自 builds.json 的完整单项，包含名称、目标、字节数、签名前后 SHA-256、版本、提交、阶段、执行编号、尝试号和制品 ID |
| approval_id | 受保护环境签发的本次审批标识 |
| identity | macOS 签名身份、Windows 发布者证书指纹或 Linux 受信发布密钥指纹，完整精确匹配 |
| checks | 下表各项必须为布尔真。缺项、额外项、数字和空对象均拒绝 |
| log_sha256 | 平台验签原始记录的 SHA-256。非空文件放在 final/verification/ 对应摘要名下 |

| 平台 | checks 字段 |
| --- | --- |
| macos | application、nested、image、notarized、stapled |
| windows | installer、executables、libraries、timestamp |
| linux | manifest、both_formats。两件制品共用同一次双格式清单验签日志 |

TRUST.json 由受保护流程在 ROOT 之外独立提供，字段为 commit、version、run_id、attempt、approval_id、identities、records_sha256。identities 包含 macos、windows、linux 三个平台的预期身份。records_sha256 绑定 signatures.json 原始字节。不得用待核对目录中的身份回填信任配置。

此工具检查输入之间的一致性。平台验签、公证、审批真实性、凭据有效性及干净主机安装由独立流程核实，任何交接结果都不直接授权公开发布。

## 独立平台验收

[独立复核入口](../trust/review.py) 在清点安装文件后，按平台及日志摘要分组核对独立记录。每份报告采用 UTF-8 JSON，顶层包含 platform、independent、offline、signing_access、identity、builds 和 result。前三个状态字段的值分别为 true、true、false。identity 来自独立提供的信任配置，builds 与 final/builds.json 中对应的记录逐字段一致。macOS 每个架构各一份报告，Windows 一份，Linux 两个包共用一份。

macOS 和 Windows 的 files 由独立环境枚举。每项带相对路径 path、最终文件摘要 sha256、目标 target 和角色 role。角色可以是 desktop、cli、daemon、analyzer、library、helper，前四种程序必须齐备。系统验签回执须逐个匹配路径和摘要。文件清点和逐件验签应分别采集，不能从验签成功列表反推文件清单。

- [macOS](macos/checks.py) 核对 nested 中每个内部文件的 codesign 结果与身份，application 和 image 另需 spctl 结果。notary 记录提交标识、接受状态、提交时镜像摘要和票据摘要。stapler 将这些标识关联至装订后最终镜像及校验结果。双架构报告需有同一 bundle_id 和不同的公证提交标识。
- [Windows](windows/checks.py) 核对 NSIS 安装器 installer 及 components 中的内部程序与动态库。各项记录 publisher、signature、chain、UTC 时间戳 timestamp 和 timestamp_chain，安装器必须指向最终 EXE 摘要。
- [Linux](linux/checks.py) 将受信身份同独立验签工具报告的 verified_key 比对。manifest_base64 保存经过验签的原始清单字节，verified_manifest_sha256 和 signature_sha256 标识被验证的清单及独立签名。清单仅含两个完整的 inventory 条目，分别对应最终 Deb 和 AppImage。

执行 `python3 -B tools/release/sign/test_platforms.py -v` 检查正反输入。[测试样本](platform_samples.py) 只说明字段形状。验收代码不调用签名工具，不读取私钥，也不自行认定外部回执真实。真实验签输出和清点完整性由独立验收环境负责。
