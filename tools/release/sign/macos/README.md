# macOS 清点与只读核验

后台构建机预置同架构 OpenSSL 3。Apple Silicon 使用 `/opt/homebrew/opt/openssl@3`，
Intel 使用 `/usr/local/opt/openssl@3`。构建器只向链接器提供该前缀的静态库副本。
成品仍须检查动态依赖，随包许可需覆盖静态链接的 OpenSSL。

在隔离环境中使用受信任的检查工具和配置副本，保留
`tools/release`、`apps/desktop/src-tauri/tauri.conf.json` 的相对位置。
输入目录和记录应只读，记录及其预期 SHA-256 从发布控制方独立取得。
禁止从候选包读取检查工具、配置或预期摘要。每个架构单独执行。

## 签名前清点

```sh
python3 -I -B tools/release/sign/macos/inspect_bundle.py plan "$APP" \
  --expected "$INPUT" --expected-sha256 "$INPUT_SHA256" \
  --pin "$PIN" --daemon-build "$DAEMON_BUILD"
```

`APP` 指向独立的应用目录。每阶段的 `INPUT` 是不超过 64 KiB 的 JSON 对象。
签名前和装订后的应用内容不同，需要分别提供对应阶段的记录。

| 字段 | 内容 |
| --- | --- |
| target | `aarch64-apple-darwin` 或 `x86_64-apple-darwin` |
| commit、version、bundle_id | 完整 Git 提交、发布版本、应用标识 |
| host_sha256 | 主程序摘要 |
| sidecar_sha256 | 以 triai、triai-daemon、triai-analyzer、triai-reader、triai-bootstrap 为键的摘要对象 |
| grammar_sha256 | 当前签署阶段独立核准的 Contents/Resources/staged/assets/grammar/triai-syntax 摘要 |
| tree_sha256 | 下面定义的应用树摘要 |
| reader_binding | 含 team、pin_sha256、daemon_build_sha256 的对象 |

各阶段使用同一份 `reader_binding`。其中两个摘要分别对应外部核准的签后读取器记录
`PIN` 和 `build_daemon.py` 的构建记录 `DAEMON_BUILD`。两份文件均须在应用包外，
使用规范绝对路径。签前后台必须与构建记录逐字节一致。签后由发布控制方独立核准
该构建对应的已签后台摘要，写入最终 `sidecar_sha256`。读取器摘要在所有阶段保持一致。

树清单包含应用根目录以下的每个目录和普通文件，包括 Contents 自身。
每行是二元数组，第一项为相对应用根的 POSIX 路径，第二项为文件内容的
小写十六进制 SHA-256 或目录的 JSON null。按原路径的 Unicode 码点排序，
将全部行编码为一个 UTF-8 JSON 数组，采用 Python
`json.dumps(rows, ensure_ascii=False, separators=(",", ":"))`，末尾无换行，
再取小写十六进制 SHA-256。现有检查拒绝链接、通用二进制、未解析的依赖和额外程序。

## 签后构建桌面宿主

1. `plan` 仅排列内部程序与依赖库。读取器列在 preserve 中，保持原签名。完成内部签署后，重新审批已签语法程序和资源清单。独立核准的各阶段 INPUT 从此增加 `resources_sha256`，绑定最终 resources.json 的原始字节。
2. 将上面命令中的 `plan` 换为 `host-inputs`，传入内部签署后的 INPUT。核对完整资源树、语法程序和读取器后，将输出交给无签署凭据的独立构建环境。按对应 commit、target 和锁文件，在空构建目录用 env 中四个固定摘要重新编译宿主。保留其他程序和资源的原始字节。
3. 受信构建方保存 `HOST_BUILD`，含 inputs（上一步完整输出）和 unsigned_host_sha256（重编宿主签前摘要）。替换宿主后，重新核准 INPUT 的宿主和树摘要。运行 `seal`，使用与 plan 相同的参数，另加 `--host-build "$HOST_BUILD" --host-build-sha256 "$HOST_BUILD_SHA256"`。仅按输出签署最外层应用，再制作并签署 DMG，禁止递归重签。
4. 公证和装订后，用最终 INPUT 和同一构建记录独立复核。各阶段的预期摘要均由发布控制方提供。检查工具本身不签署。

## 读取器身份

两个架构均将 `Contents/MacOS/triai-reader` 的签名标识固定为
`com.ousc.triai.reader`。发布方需在签署读取器时指定该标识，保留签名后的
SHA-256，并将其填入同阶段的 `sidecar_sha256["triai-reader"]`。
签名会改变程序字节。安装版宿主使用的摘要应与最终安装的读取器一致。

| 应用内路径 | 清单角色 |
| --- | --- |
| Contents/MacOS/triai-desktop | desktop |
| Contents/MacOS/triai | cli |
| Contents/MacOS/triai-daemon | daemon |
| Contents/MacOS/triai-analyzer | analyzer |
| Contents/MacOS/triai-reader | helper |
| Contents/MacOS/triai-bootstrap | helper |
| Contents/Resources/staged/assets/grammar/triai-syntax | helper |

核验按完整路径区分三个辅助程序。读取器必须同时匹配专属标识、受信证书、
团队和文件摘要。其他程序、依赖库、嵌套包、应用及镜像均不得复用读取器标识。
缺少标识、标识重复或角色路径不符时停止核验。

## 读取器与后台

在同架构的干净工作树中单独构建读取器。将 STAGE 指向仓库外的新目录。

```sh
python3 -B crates/daemon/build_reader.py --protocol-macos "$TARGET" --stage-dir "$STAGE"
UNSIGNED="$STAGE/triai-reader-$TARGET"
CANDIDATE="$STAGE/reader.json"
```

发布控制方核对源码提交、Cargo.lock 和程序摘要后，独立核准 `triai-reader-signing/2`。
记录包含 schema、approval_id、commit、version、target、identifier、team、
developer_id_sha256、reader_sha256 和 candidate_sha256。最后两个字段分别绑定签前原件
与 reader.json 的完整字节。读取器必须为 request-v1 的 release 构建。
从受保护渠道取得审批记录摘要，规划签署，保留签前原件。

```sh
python3 -I -B tools/release/sign/macos/sign_reader.py "$UNSIGNED" "$READER" \
  --candidate "$CANDIDATE" --approval "$APPROVAL" --approval-sha256 "$APPROVAL_SHA256" \
  --team "$TEAM" --developer-id-sha256 "$LEAF_SHA256" --target "$TARGET"
```

签署工具在授权环境完成带可信时间戳的签署后，将签署副本交回隔离核验环境。
对照原件核对签名之外的内容、证书和时间戳，再提取签后身份。

```sh
python3 -I -B tools/release/sign/macos/verify_signed_reader.py "$UNSIGNED" "$READER" \
  --candidate "$CANDIDATE" --approval "$APPROVAL" --approval-sha256 "$APPROVAL_SHA256" \
  --team "$TEAM" --developer-id-sha256 "$LEAF_SHA256" --target "$TARGET" \
  --commit "$COMMIT" --version "$VERSION" > "$COMPARISON"
```

由发布控制方核准 COMPARISON，独立提供 COMPARISON_SHA256。提取身份时执行

```sh
python3 -I -B tools/release/sign/macos/reader_pin.py "$READER" --team "$TEAM" --target "$TARGET"
```

由发布控制方核准这份 JSON，独立传递原文件、原文件 SHA-256、团队标识、目标架构与源码提交。
签署计划不能代替签后记录。使用同架构的专用 Mac、干净的完整 Git 工作树和预置好依赖的
离线工具链。工作树内不能有未跟踪或被忽略的文件。输入使用规范绝对路径，输出目录位于
工作树外，由构建用户独占，权限为 0700。每种架构使用独立目录。

```sh
python3 -I -B tools/release/sign/macos/build_daemon.py "$READER" --review "$REVIEW" \
  --comparison "$COMPARISON" --comparison-sha256 "$COMPARISON_SHA256" \
  --pin "$PIN" --pin-sha256 "$PIN_SHA256" --team "$TEAM" \
  --target "$TARGET" --commit "$COMMIT" --output "$OUT/triai-daemon" \
  > "$OUT/daemon-build.json"
```

构建器在编译前后重新验证签名、架构和核准记录，检查源码提交、锁文件及原生依赖，
在新目录中以 `--locked --offline` 编译后台。编译时只从已核准的记录注入
`TRIAI_MAC_READER_TEAM`、`TRIAI_MAC_READER_CDHASH` 和 `TRIAI_INSTALLED_READER_SHA256`。
同名后台文件已存在时停止。仅在退出码为零时使用 `triai-daemon-build/2` 记录，保留
其中的后台摘要、读取器身份和提交供后续签署核对。此步骤不执行候选程序，不签署或开放服务。
桌面程序使用同一份读取器 SHA-256。重新签署读取器后须重新核准记录并重建后台与桌面程序。

在已安装应用所在的 Mac 上，清除上述构建变量及其他 `TRIAI_` 变量，再运行
`"$APP/Contents/MacOS/triai-daemon" --verify-reader`。后台核对文件与进程身份，
等待隔离握手并关闭输入，读取器按空请求退出。该入口不打开知识库、不发送快照。
常规读取仍受平台隔离门禁控制。

## 装订后的核验

在匹配架构、无签署权限、网络已隔离的 macOS 上预置系统工具及 stapler。
由受信任的环境提供已只读挂载的镜像，`APP` 必须是挂载根下唯一的应用。

```sh
python3 -I -B tools/release/sign/macos/inspect_bundle.py verify "$APP" \
  --expected "$INPUT" --expected-sha256 "$INPUT_SHA256" \
  --pin "$PIN" --daemon-build "$DAEMON_BUILD" \
  --host-build "$HOST_BUILD" --image "$DMG" --handoff "$HANDOFF" --handoff-sha256 "$HANDOFF_SHA256"
```

`HANDOFF` 为独立取得的受保护 JSON 记录，最大 64 KiB。它包含以下字段。

* host_build_sha256 绑定封签前核准的 HOST_BUILD。
* build 为 `final/builds.json` 中对应最终 DMG 的完整一项。
* identity 为预期的 Developer ID Application 证书完整名称，team 为十位团队标识。
* notary 包含 submission、status、submitted_sha256、ticket_sha256。仅接受 Accepted。
* binding 包含与公证记录相同的 submission、submitted_sha256、ticket_sha256，
  以及装订后的 final_sha256。票据摘要和提交编号来自受信交接记录。

工具用 hdiutil 核对挂载归属，复查包内程序，调用 codesign、spctl 和 stapler validate，
并在前后复核最终 DMG 摘要。任何检查失败均以非零状态退出。工具不挂载、运行或修改候选包，
不查询公证账户。标准输出仅提供检查记录的 result 部分。独立复核方还需核实运行环境，
保留两份公证记录，并使用 `checks.verify_pair` 核对两种架构的应用标识和提交编号。
该工具不生成批准记录或发布授权。
