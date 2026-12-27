# 05　建立 GitHub Actions 基础检查

[执行清单](index.html#s05) · [本组依赖图](implementation-order.md#g05) · [验证记录](verification-log.md)

## 目标

建立 GitHub Actions 基础检查。

## 当前依据

仓库已有本地检查定义，托管结果待复核。

## 实施步骤

- 按 CI 矩阵配置只读 PR 和 main 检查。
- 加入锁文件、格式、Clippy、单测及生成物漂移检测。
- 证明检查放在单独托管作业。

## 验收

- 提交故意失败的测试和过期生成物可分别阻断。
- 普通 PR 不可写发布或读取签名秘密。
- 保存受控测试分支中静态检查、故意失败、修复成功三份运行记录。actionlint 仅能证明工作流静态检查结果。
- 验证入口　`actionlint`

## 基线验证记录

已添加 checks.yml 与 native.yml，actionlint 和 ShellCheck 通过。仍缺托管成功及失败样本。 见[验证日志](verification-log.md)。
