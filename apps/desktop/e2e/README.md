# 桌面回归

从仓库根目录运行样本界面测试。

```sh
TRIAI_E2E_ARTIFACTS=/tmp/triai-fixture-traces pnpm --filter @triai/desktop test e2e/fixtures src/pages/tests
```

每次重新创建服务、授权和页面，分别记录空库、重连、切版、两次完整分页阅读和故意注入旧版响应。事件只保留步骤、页面、发布和结果。样本使用 jsdom，日志标为 `sample-jsdom`，没有可采集的原生画面。

## 原生采集

在独立、可丢弃的用户目录中运行真实宿主，只使用可分发的测试仓库。每轮建立全新的输出目录。采集器 `native/record.py` 的 `Recording` 接收输出目录、场景名、工作区、宿主版本、完整 Git 提交及截图回调。用 `with recording.step(name) as fields` 包围实际操作，将观察值写入 fields。异常会保留失败步骤及截图，截图失败时记录空值。成功后用 `recording.finish(video_bytes)` 保存操作录像。采集器不会自动启动 Tauri 或模拟离线环境。

每个输出目录包含 `trace.json` 和 `objects/<sha256>`。顶层标识为 host、version、commit、workspace、scenario、recording 和有序 events。文件引用使用 `recording.save(bytes)` 返回的摘要。每个事件携带工作区及适用的 release；超大自然数通过十进制字符串传递。原始包和蜜保留原生编码。仅在隔离测试数据上录屏，禁止归档用户凭据和生产数据。

```sh
TRIAI_TEST_CLI="$PWD/target/debug/triai" python3 -B apps/desktop/e2e/native/test_verify.py -v
python3 -B apps/desktop/e2e/native/verify.py desktop "$RUN" --cli "$TRIAI"
python3 -B apps/desktop/e2e/native/verify.py first-run "$RUN_FIRST" --cli "$TRIAI"
python3 -B apps/desktop/e2e/native/verify.py rebuild-review "$RUN_REVIEW" --cli "$TRIAI"
```

TRIAI 由测试人员指定为独立构建的可信命令行程序。验收器会用发布包重新生成蜜并比对导出字节，然后调用离线回放。记录检查只能发现缺失和不一致；宿主来源、录像、网络隔离、文件访问审计及身份授权仍需独立核对。单元测试的临时记录不计为原生验收。

## 事件与字段

- `desktop` 依次记录 empty（空 repositories、空发布）、bad_binding（error、空发布）、binding_saved（commit）、published（commit、release）、search 与 declaration（entity）、honey（entity、package、honey、relation、args、member）、window_closed（reader）、service_read（独立 reader 及同一关系、参数、结果和蜜摘要）、revoked、source_denied（仅保留 step、workspace、release、error 和 bytes）。
- `first-run` 由 [双仓离线核对器](../../../tests/scenarios/first-run/verify.py) 列出顺序。对照根仓和依赖仓的分支、提交、挂载槽、检索代次、跨仓调用与 R18。移动源目录前留存原始文件，断网后核对界面选中区间对应的字节。删除和恢复操作仅针对可丢弃的归档副本。
- `rebuild-review` 由 [审核重建核对器](../../../tests/scenarios/rebuild-review/verify.py) 列出顺序。每轮记录 package、snapshot、release、两项 UI 状态和 all_rejected。两次 reject 另存原始决定及任务、候选身份。验收器用 CLI 对每轮重新求值 R68 和 R69，并比对历史包及审核字节。
