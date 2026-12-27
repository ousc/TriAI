# Windows 后台离线构建

`build_daemon.py` 在原生 x64 MSVC 开发者环境中构建未签署的后台，绑定独立核准的已签读取器。构建机需预置 Python 3.11+、Rust、Git、CMake、Ninja、Cargo 离线依赖和 vcpkg 的 `openssl:x64-windows-static-md`。该配置静态链接 OpenSSL，保留 MSVC 的动态运行库。安装器仍需准备 VC++ x64 运行库。

构建器只从 `VCPKG_INSTALLATION_ROOT/installed/x64-windows-static-md` 选择 OpenSSL。它检查 `include/openssl/` 内的 ssl.h、crypto.h 和 opensslv.h，要求主版本为 3，再检查 `lib/libssl.lib` 和 `lib/libcrypto.lib` 的 x64 对象及导入库标记。构建器不添加 OpenSSL 的 DLL 搜索目录。最终程序的普通与延迟导入仍由[安装包依赖检查](../../windows/imports.py)核对。

使用独立的干净工作树，读取器、核准记录及全新的输出路径均放在工作树外。输出文件名为 `triai-daemon.exe`。发布者和核准记录的 SHA-256 由独立验签方提供。

```powershell
python -I -B tools/release/sign/windows/build_daemon.py $reader --review $review --pin $pin --pin-sha256 $pinSha256 --publisher $publisher --commit $commit --version $version --output $output
```

仅在退出码为零时保存标准输出的 `triai-windows-daemon-build/1` 记录。此步骤不执行候选程序、不签署、不授权。后续按[签后配对与安装复核](../../windows/README.md#签后配对与安装复核)核对安装清单、签署记录和读取器启动结果。
