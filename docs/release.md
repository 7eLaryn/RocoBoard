# 源码导出与发布检查

本项目使用一个 Rust 工作区。以下操作只在本地生成文件，脚本不会创建远程仓库或上传内容。

## 文件边界

| 分类 | 内容 |
|---|---|
| 源码候选 | 8 个 crate 的源代码、合成测试、Cargo 清单与锁文件、工具链、维护文档、版本基线、已审核的项目脚本，以及 `docs/images/` 中供 README 展示的8张已审核实拍 PNG（仅限显式列入白名单的真实界面截图，打包时校验 PNG 签名与2MB大小上限） |
| [Windows 兼容组件](../native/wpcap/README.md) | 项目自己的 C 源码、构建脚本、校验工具和摘要随源码导出。使用 `-ToolboxDll` 时另行校验并复制 DLL 到 `dist/toolbox/`，供无法安装 Npcap 的电脑使用 |
| 连同源码保留 | [第三方说明](../THIRD_PARTY.md)和打包生成的 `THIRD-PARTY-NOTICES.txt`。输入控件包含改编自 GPUI 的部分 |
| 留在本机 | 洛克工具箱、游戏和抓包组件、图标、头像、立绘、原始表、接口快照、历史截图与分析资料 |
| 严格隔离 | 账号与真实事件、数据库、设置、锁定条件、日志、个人路径、凭据、本地工具链、旧 Git 历史和备份 |
| 单独审核 | 构建的 EXE 不进入源码压缩包。检查依赖声明、路径和运行所需的本地素材后再决定如何分发 |

## 导出方法

在项目根目录使用 PowerShell 7。需要可用的 Rust MSVC 工具链、Windows SDK 与 C++ 构建工具。

```powershell
./tools/verify.ps1
./tools/package.ps1
```

`dist/` 内的 `RocoBoard.exe` 为单文件程序，`RocoBoard-source.zip` 为源码候选，`THIRD-PARTY-NOTICES.txt` 为随附声明。构建使用独立的 `package` 缓存，并用 rustc 映射构建路径。已有同一版打包缓存时可使用 `-SkipBuild`，源码变动后应走完整构建。`-SourceOnly` 只刷新源码 ZIP 和声明，原有 EXE 不会更新。

若需在磁盘上审阅干净的目录，选择当前 Git 仓库外尚不存在的位置。下面的命令将 ZIP 内容同步导出一份。

```powershell
$out = Join-Path $HOME ('RocoBoard-review-' + (Get-Date -Format 'yyyyMMdd-HHmmss'))
./tools/package.ps1 -SourceOnly -ExportTo $out
```

脚本按[逐项清单](../tools/source-files.txt)选取文件，同时限制文件类型、相对路径和链接。新增 Rust 文件没有列入时会停止。新增文档和工具只有显式列入后才会进入源码包。不要将私有资源、原始事件或带账号信息的样本加入清单。自动检查只识别部分常见路径及凭据格式，仍须人工复核内容。

## 发布前

- [x] 自有代码采用 `MIT OR Apache-2.0` 双许可：`LICENSE-MIT`、`LICENSE-APACHE` 已纳入清单，workspace 与各 crate 的 Cargo 元数据已声明 `license`。贡献者提交贡献即表示可按该项目许可证授权；第三方组件不在此授权范围内。
- [ ] 检查生成声明的每条 `REVIEW`，按锁定版本核对上游正文、版权信息、原生组件及嵌入资源。保留适用于实际发布内容的声明。
- [ ] 在导出目录中执行 `./tools/verify.ps1` 和 `cargo build --locked --release -p roco-board`。缺少本地授权表时，依赖资源的用例默认跳过。
- [ ] 检查 ZIP 和 EXE 的实际内容。确认没有账号、原始样本、游戏素材、机器路径或凭据。
- [ ] 只将审核过的候选目录纳入独立的公开历史。切勿从混合了私有资料的工作区直接推送历史。
