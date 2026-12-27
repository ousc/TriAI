# 原生目录验证

`native` 目标直接连接 LadybugDB 0.24.1。默认工作区检查不构建原生库，独立验收必须指定整个测试目标。缺少功能开关、库装载失败、约束未生效、超时未触发均会导致命令失败。

## 源码构建

使用仓库锁定的 Rust、支持 `std::format` 的 C++20 编译器、CMake 3.15 以上、Python 3.9 以上和 OpenSSL 3.x。清除 `LBUG_LIBRARY_DIR`、`LBUG_INCLUDE_DIR`、`LBUG_SOURCE_DIR`、`LBUG_SHARED` 等外部覆盖。指定 `LBUG_BUILD_FROM_SOURCE=1` 使用 Cargo 锁定的包内源码，避免构建脚本默认下载最新原生发行包。

```sh
export LBUG_BUILD_FROM_SOURCE=1
cargo test --locked -p triai-store --features native --test native
```

使用 Homebrew 的 macOS 构建环境还应设置 `OPENSSL_ROOT_DIR=$(brew --prefix openssl@3)`。Windows 使用 MSVC C++20 和匹配架构的 OpenSSL，运行测试时需要能够加载其 DLL。

### Linux x86_64

使用干净的 Ubuntu 24.04 构建机，系统安装 GCC/G++ 13、对应的 libstdc++ 开发包、binutils、CMake 和 libssl-dev。保留镜像版本、系统包版本和运行库摘要。在仓库根目录按以下顺序复现原生 CI，随后执行原生集成测试。

```sh
export LBUG_BUILD_FROM_SOURCE=1
export CC=/usr/bin/gcc-13 CXX=/usr/bin/g++-13
export CARGO_TARGET_X86_64_UNKNOWN_LINUX_GNU_LINKER=/usr/bin/gcc-13
python3 -B tools/ci/linux_native.py --prepare
manifest=$(mktemp)
cargo test --locked -p triai-store --features native --no-run --message-format=json-render-diagnostics \
  --test native --test native_cancel --test native_libraries --test commit_crash > "$manifest"
python3 -B tools/ci/linux_native.py --cargo-json "$manifest"
```

预检编译并运行 C++20 格式化程序。链接后从 Cargo 消息取出本次测试文件，逐个检查 ELF 解释器、运行库搜索路径、系统装载结果和 GLIBCXX、CXXABI 符号版本。仅检查受信任的本次构建产物。若系统缺少所需版本，回到目标基线重新构建，禁止借用开发机的 LD_LIBRARY_PATH、嵌入 GCC 前缀或复制运行库绕过检查。通过这一项只覆盖该环境下的原生测试文件，发行程序仍需在目标系统单独验证。

## 检查范围

- 独立临时目录中的非 ASCII 数据库路径、带引号的参数、十进制大整数的原样回读。
- 整行复合键和首列复合键分别建约束。重复逻辑键使用不同的物理主键，检查具体错误和剩余数据。
- 事务提交与回滚、关闭后重新打开、回滚的键可再次写入。
- 单连接超时后，另一连接和恢复默认超时的原连接均可继续查询。

样本使用行接口，关闭 lbug 的可选 Arrow 功能。与 LanceDB 的 Arrow 依赖统一、模型运行库和语法插件的同进程装载尚需后续联合验证。

## Intel Mac 本地复现

macOS 14.8.2、Rust 1.86.0、Xcode 15.1 上，默认 C++ 头文件在 `std::format` 及 `contiguous_range` 处失败。使用已安装的 LLVM 19.1.7 编译桥接层、链接系统 libc++ 和官方动态库后，三个测试在默认并发下连续通过三轮。这条路径单独验证本机动态链接，不覆盖四平台 CI 的源码构建。

在仓库根目录的子 shell 中运行以下命令。动态库摘要来自 [LadybugDB 0.24.1 官方发行记录](https://api.github.com/repos/LadybugDB/ladybug/releases/tags/v0.24.1)。只在 Intel Mac 上使用这一份归档。

```sh
(
  set -eu
  test "$(uname -sm)" = "Darwin x86_64"
  export CARGO_TARGET_DIR="$PWD/target/store-linked"
  export LBUG_LIBRARY_DIR="$PWD/target/store-trial/dylib"
  export LBUG_INCLUDE_DIR="$LBUG_LIBRARY_DIR"
  mkdir -p "$LBUG_LIBRARY_DIR"
  archive="$PWD/target/store-trial/liblbug-osx.tar.gz"
  curl -fLsS --retry 2 -o "$archive" \
    https://github.com/LadybugDB/ladybug/releases/download/v0.24.1/liblbug-osx-x86_64.tar.gz
  echo "d1fa5d829597a7dc94471cef9842beae90d641bfb74bc43eca04e0522d663993  $archive" | shasum -a 256 -c -
  tar -xf "$archive" -C "$LBUG_LIBRARY_DIR"
  export LBUG_SHARED=1 OPENSSL_ROOT_DIR=/usr/local/opt/openssl@3
  export MACOSX_DEPLOYMENT_TARGET=14.0
  export CC=/usr/local/opt/llvm@19/bin/clang CXX=/usr/local/opt/llvm@19/bin/clang++
  export CXXFLAGS="-nostdinc++ -isystem /usr/local/opt/llvm@19/include/c++/v1 -isysroot $(xcrun --show-sdk-path)"
  export LIBRARY_PATH="$OPENSSL_ROOT_DIR/lib"
  export DYLD_LIBRARY_PATH="$LBUG_LIBRARY_DIR:$OPENSSL_ROOT_DIR/lib"
  cargo test --locked -p triai-store --features native --test native
)
```

本机若将 LLVM 的 `lib/c++` 加入库搜索路径，测试程序与官方动态库可能分别加载不同的 libc++。实测在重复键异常和超时时均出现 SIGABRT。用 `otool -L` 检查测试文件和 `liblbug.dylib`，两者应统一使用 `/usr/lib/libc++.1.dylib`。

## 原生依赖核验

[native-deps.json](native-deps.json) 记录 Cargo 校验和、编译环境、链接方式和目标运行库。源码构建默认静态链接 LadybugDB，系统 C++ 运行库按目标区分。Intel Mac 动态库复现仅允许清单中的归档，在解压前用 `python3 -B tools/ci/native_deps.py x86_64-apple-darwin --archive ARCHIVE` 复核归档字节。未登记的目标不得复用这份二进制。

在干净的源码构建环境执行以下检查。TARGET 使用 Rust 主机三元组，TREE 指向单独的临时文件。

```sh
export LBUG_BUILD_FROM_SOURCE=1
cargo tree --locked -p triai-store --features native -e features -i lbug > "$TREE"
python3 -B tools/ci/native_deps.py "$TARGET" --tree "$TREE"
cargo test --locked -p triai-store --features native --test native_libraries -- --nocapture
cargo test --locked -p triai-store --features native --test native_cancel -- --nocapture
```

运行库检查在打开数据库后读取当前进程映射，区分系统 libc++、libstdc++ 与 MSVC 运行库。重复路径按同一映像统计，混入开发机副本须失败。保存测试日志、依赖树、编译器、CMake、OpenSSL、SDK 和镜像版本。未启用 lbug Arrow；检索端 Arrow、模型或语法插件加入同一进程后必须重新检查装载清单。

超时和显式取消分别使用独立临时库。慢连接必须返回 Interrupted，另一连接并发执行短查询。取消线程退出且超时清零后才能复用原连接。默认构建未启用 native，无法据此认定这些测试通过。

### 后台与检索的 Zstd 链接

LadybugDB 0.24.1 的静态库内含 Zstd。后台开启 `search-text` 后，Tantivy 还会引入 `zstd-sys`。两套实现各自保留调用方与版本。

- Linux 的安装构建用 [linux_link.py](../../tools/ci/linux_link.py) 处理最终链接的临时静态库副本。命令见 [Linux 安装](../../docs/install/linux-local.md)。
- macOS 和 Windows 的原生流水线与独立后台构建使用 [专用 CMake 配置](../../tools/ci/lbug/toolchain.cmake)，需要 CMake 3.19 以上和全新 Cargo 构建目录。工具链路径在首次编译数据库前设置。Windows 验收需要 x64 MSVC 的 dumpbin，macOS 使用系统 nm。

`zstd-symbols.txt` 来自锁定数据库源码编译出的 liblbug.a。用 GNU nm 的 `--extern-only --defined-only` 提取以 `ZSTD_` 开头的 C 符号，按字节排序去重。升级依赖时，先对照新归档重新核对清单。CMake 仅对 Lbug 工程使用私有前缀；内联错误判断宏的外部定义在构建目录的副本中单独处理。归档检查入口为 `python3 -IB tools/ci/lbug_archive.py ARCHIVE TARGET`，同时检查定义和引用。
