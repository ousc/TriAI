# Linux 原生服务与独立 reader 预检

在目标 Linux x86_64 系统指定仅供读取的暂存目录，包含同级的 triai-daemon 和 triai-reader。标准输出为 JSON，检查失败时退出码非零。脚本不会修改目录、编译、下载、调用 ldd 或启动候选程序。

```sh
python3 -B tools/release/linux/pair_preflight.py STAGE
python3 -B tools/release/linux/pair_preflight.py STAGE --reader-cargo-json READER.jsonl
```

脚本只调用系统 readelf，按库名分别比较版本需求和版本定义。报告列出程序、系统库路径、文件摘要及各自的检查结果。开发环境的库覆盖会单独报错。原生服务必须使用系统 libstdc++，reader 的直接和传递依赖只能包含基础系统运行库。若服务缺 CXXABI_1.3.15，reader 通过也不能放行服务。

READER.jsonl 可选，须来自独立 reader 构建的完整 Cargo JSON 消息流，记录中的可执行文件须仍可读取。核对 native 特性、lbug 构建记录及产物摘要。缺少记录时 reader_build 为 not_supplied，ELF 检查本身不能排除静态链接或证明构建来源。

静态预检不模拟系统动态加载缓存、硬件优化目录、运行时插件或实际进程映射。仍需独立核对构建记录、空环境下的隔离查询和真实运行库映射。此报告不构成发布验收。
