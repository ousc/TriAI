# 独立复核与签名权限审查

这里的程序只读取已归档的记录。它们不会申请令牌、运行工作流、安装软件、签名或发布。返回 0 表示记录间的核对通过，3 表示证据不足或不一致，2 表示命令参数错误。任何返回值都不授予发布权限。

## 记录来源

运行根目录 ROOT 按[签名交接约定](../sign/README.md)保存 internal 和 final。验收期间以只读方式挂载。受保护的控制面在 ROOT 外按审查阶段提供独立输入。信任来源须由复核人验证，不能由待测目录生成。

| 输入 | 内容 |
| --- | --- |
| TRUST | 27.01 的签名交接身份及最终签名记录摘要 |
| SIGN_POLICY | 标签、运行、环境、审批和签名作业记录的受信快照 |
| ACTIONS_POLICY | 受信仓库与工作流身份，以及本次 GitHub Actions 导出的原始记录摘要 |
| REVIEW_POLICY | 独立复核人的身份、时效，以及 TRUST、SIGN_POLICY 和复核汇总的摘要 |

时间使用 UTC Unix 秒，下界包含，上界排除。摘要使用文件原始字节的 SHA-256。所有审查输入只保留身份、范围、状态和不可逆摘要，不写令牌、密钥、证书密码或环境变量的值。

## 签名前的只读核对

在申请签名权限之前，使用独立归档的五个安装包和清单核对来源。控制面在 ROOT 之外提供三份快照。

```sh
python3 -I -B tools/release/trust/unsigned_preflight.py "$ROOT" \
  --candidate-policy "$CANDIDATE_POLICY" --actions-policy "$ACTIONS_POLICY" \
  --handoff-policy "$HANDOFF_POLICY"
```

候选快照字段为 `issued_at expires_at event ref protected created tag_oid commit main_ancestor unpublished version run_id attempt internal_sha256`。事件须为新建受保护版本标签的 push，提交属于主分支历史，版本尚未发布。此阶段 ACTIONS_POLICY 的 `policy_sha256` 绑定候选快照。HANDOFF_POLICY 绑定对应的 Actions 快照和清单交接记录。

核对成功只说明六份输入匹配。正式签名审查仍需单独提供 SIGN_POLICY 及绑定它的快照。

## 签名权限记录

```sh
python3 -B tools/release/trust/isolation.py ROOT --policy SIGN_POLICY
```

SIGN_POLICY 的字段包括 commit、version、tag_oid、run_id、attempt、approval_id、reviewer、sign_environment、publish_environment、issued_at、expires_at、internal_sha256、job_sha256、steps_sha256。后面三个摘要分别绑定 internal/builds.json、sign-job.json、sign-steps.json。各阶段须重新获取受信标签及运行信息，避免沿用旧尝试。

签名环境的审计器导出 sign-job.json。它记录 event、ref、protected、created、tag_oid、commit、main_ancestor、unpublished、run_id、attempt、environment、approved、approval_id、reviewer、credentials_available、permissions、pr_cache、source_checkout、hooks、dependency_install、inputs、steps_sha256。inputs 为本次内部构建的五项，逐项包含 artifact_id、target、sha256、run_id、attempt、commit。审批人、审批环境及不可变动作引用都需与受信输入一致。作业只接受受保护标签的新建事件，令牌至多具有 actions 和 contents 读取权限。

sign-steps.json 为审计器按顺序归一化的四个阶段。每项由 name 与 action 组成。name 依次为 verify-candidate、verify-artifacts、seal、verify-output。action 为经过预审的外部动作 owner/repository@完整提交。预审方还需检查动作内部行为及其传递依赖。这里核对记录和摘要，无法证明远端实际权限配置或动作实现。

签名、发布、独立复核须使用三个不同环境。比较环境名称及审批人与复核人账号时忽略大小写。三者均禁止复用 release.yml 的 rehearsal-sign、rehearsal-final 演练环境。即使动作固定到提交，签名步骤也拒绝直接使用 actions/checkout、actions/cache、actions/setup-* 和 actions/github-script。制品 ID 必须能由下载动作的 JavaScript 数值精确表示。

## 五件制品独立复核

```sh
python3 -B tools/release/trust/review.py ROOT --policy REVIEW_POLICY \
  --trust TRUST --isolation-policy SIGN_POLICY
```

REVIEW_POLICY 包含 reviewer、issued_at、expires_at、trust_sha256、isolation_sha256、review_sha256。复核人与审批人分离。独立环境不得接触签名凭据。控制面在平台检查完成后签发这份记录。review_sha256 绑定 ROOT/review/summary.json。

- summary.json 包含 reviewer、environment、signing_credentials、inventory_sha256、rows。环境与签名和发布作业均分离。inventory_sha256 绑定 final/inventory.json。rows 的五项逐件包含 artifact_id、sha256、verified_at、platform_log、tamper_log 和 receipt_sha256。
- platform_log 和 tamper_log 是 review/logs/ 下按完整摘要命名的记录。两个 macOS 架构分别提供验签记录，联合复核应用标识和独立公证编号。Windows 提供内部程序与安装器记录。两份 Linux 安装文件共用一份清单验签记录。详见[平台验签约定](../sign/README.md)。
- 篡改测试仅在独立主机使用副本。对副本 offset 处的单字节异或 1 后重新执行平台验签，保留拒绝日志。tamper_log 记录 artifact_id、original_sha256、offset、mutated_sha256、result、diagnostic_sha256、checked_at。result 必须为 tampering-rejected，diagnostic_sha256 指向同一日志目录的诊断原文。复核程序只在内存中重算副本摘要，不改原件。
- review/install/ 按[干净主机验收](../install/README.md)保存每个目标和格式的独立复位轮次、步骤日志与 receipt.json。receipt_sha256 绑定该文件。每轮 host.snapshot 标识一次独立复位，另在 receipt.json 顶层加 preserved，记录 before_uninstall、after_uninstall、after_reinstall 三次固定工作区内容摘要，三次均须等于 host.workspace_sha256。卸载时保留数据，重装后复查原发布及读取结果。

## GitHub Actions 制品来源

```sh
python3 -B tools/release/trust/actions.py ROOT --policy SIGN_POLICY --actions-policy ACTIONS_POLICY
```

控制面须独立核实上传步骤的输出 ID，并在本轮审查时重新取得最新运行快照。将下列原始文件以只读方式放在 ROOT/actions/，不保留 HTTP 头、重定向地址或凭据。

| 文件 | 来源 |
| --- | --- |
| run.json | 该仓库 actions/runs/{run_id} 的最新响应 |
| {id}.json | 每个已批准上传 ID 的 actions/artifacts/{id} 响应 |
| {id}.zip | 相应 actions/artifacts/{id}/zip 下载的完整原始字节 |

ACTIONS_POLICY 包括 issued_at、expires_at、repository（owner/repo）、repository_id、workflow_id、workflow_path（触发标签事件的工作流文件路径）、policy_sha256（SIGN_POLICY 原始字节摘要）、run_sha256 和 artifacts_sha256。后者以五个十进制上传 ID 字符串为键，以对应 JSON 文件的小写 SHA-256 为值。

入口复用签名权限审查，核对运行与源仓库、标签、提交、尝试和有效期。制品响应缺少 run_attempt 时，仍须同时满足受信上传 ID、最新运行的尝试号、bundle.yml 带尝试号的制品名与本次运行时间。每个 ZIP 的长度和摘要由 GitHub 记录核对，包内唯一文件按内部清单流式核对，无需解压落盘。缺失摘要、混入旧尝试或附加文件都会阻断。离线结果仅对应控制面取证时点。当前标签工作流只做演练，未提供完整签名输入。

## 完整交接复核

```sh
python3 -B tools/release/trust/handoff.py ROOT --policy SIGN_POLICY \
  --actions-policy ACTIONS_POLICY --handoff-policy HANDOFF_POLICY
```

完整复核先执行上述五件安装包的来源审查，再核对第六件清单制品。保留 ROOT/actions/ 原有目录结构，另在 ROOT/handoff/ 只放清单制品的原始 REST 响应 `{inventory_id}.json` 与下载字节 `{inventory_id}.zip`。清单 ID 必须独立于五件安装包，制品名为 `internal-inventory-RUN_ID-ATTEMPT`。ZIP 只允许两个顶层普通文件，分别与 ROOT/internal/ 下的 builds.json 和 inventory.json 逐字节比对。

HANDOFF_POLICY 必须由独立控制面在 ROOT 外提供，并由复核人确认来源。禁止用待核验目录反推输入。该 JSON 对象的全部字段如下。

| 字段 | 来源与要求 |
| --- | --- |
| issued_at、expires_at | 快照签发和失效的 Unix 整数秒 |
| actions_policy_sha256 | ACTIONS_POLICY 原始字节的小写 SHA-256 |
| artifact_sha256 | 清单制品 REST 响应原始字节的小写 SHA-256 |
| outputs | 同一受信标签运行中 bundle.yml 完整核验后返回的八个原始字符串输出。包括 inventory_id、inventory_zip_sha256、internal_sha256、inventory_sha256、run_id、attempt、commit、version |

inventory_zip_sha256 对应清单 ZIP，internal_sha256 对应 builds.json，inventory_sha256 对应 inventory.json。摘要均为小写十六进制，不带前缀。缺少受信输出、混用运行或尝试、成员重复、摘要不符均阻断复核。此入口依赖既有签名作业审计记录，只能事后核对。它不申请凭据，也不授予签名或发布权限。

## 测试范围

```sh
python3 -B tools/release/trust/test_isolation.py -v
python3 -B tools/release/trust/test_review.py -v
```

测试只创建临时字节样本和合成记录。真实的受保护环境审批、签名与公证、平台验签、篡改副本拒绝、干净主机安装和重装均需由对应环境独立执行并留存原始记录。
