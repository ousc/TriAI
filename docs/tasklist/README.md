# triAI 开发导航

[打开任务全览](index.html) · [全部任务](index.html#tasks) · [开发](index.html#dev) · [测试](index.html#tests) · [可开工](index.html#ready)

在本地浏览器打开本目录的 `index.html`。单独打开可查看内置快照。保留同目录下的 `progress-data.js`，页面默认每 15 秒重读数据，也可选择 30 秒、1 分钟或手动刷新。右上角可立即刷新，关闭页面即停止。

- **规划**　[生产算法](production-map.md) · [开发顺序与依赖图](implementation-order.md) · [设计约束](00-design-locks.md) · [规范覆盖](coverage.md) · [产品路径](journeys.md)
- **工程**　[系统规范](../../spec/README.md) · [单机引擎](../../spec/engine.md) · [发布协议](../../spec/protocol.md) · [目录对照](layout.md)
- **验收**　[验证日志](verification-log.md) · [验证缺口](verification-gaps.md) · [CI 矩阵](ci-matrix.md)
- **边界**　[范围外](out-of-scope.md) · [归档](archive.md)

## 维护

进度写入编号任务卡，验收细节记入验证日志。项目根目录运行 `python3 -B tools/ci/check_tasks.py --write` 生成网页数据、依赖图和覆盖表，再用同一命令去掉 `--write` 校验。远程执行时将这三个产物同步回本目录。README 仅作导航。
