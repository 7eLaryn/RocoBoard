# RocoBoard · PVE 战斗记录看板与悬浮窗

**RocoBoard — PVE Battle Log Dashboard & Overlay**

RocoBoard 是独立的 Windows x64 原生看板：读取第三方洛克工具箱提供的本机事件流，将战斗与战外捕捉整理为便于查看的记录和透明悬浮窗。它不是洛克工具箱本体或官方分支，与游戏官方及工具箱作者无关联；仅用于学习、互操作研究与个人数据记录，不修改游戏客户端、不写入游戏，也不提供规避处罚的功能。使用第三方工具可能违反游戏用户协议并导致账号处罚，请自行评估风险。

> **依赖声明：洛克工具箱请自行从原作者渠道获取；图标、立绘、数据表等本地资源包也请自行通过合法途径获取。本仓库只包含 RocoBoard 程序源码，不包含、不代下载，也不分发洛克工具箱、游戏客户端或任何游戏资源包。**

## 功能

- **看板**：PVE、龙棋士骰子战与战外捕捉历史；记录详情、搜索、分页、排序及 80%–130% 卡片缩放。
- **组合筛选**：名称、状态、突变、性格加/减方向、完美命中、奖牌、体型、声音；战斗与战外记录共用同一套看板。
- **锁定提醒**：按物种或同一进化链、性格方向、加成和奖牌组合判定，分别标记命中项与整条规则全中。
- **名称**：精灵显示名优先取本地工具箱网页图鉴 `api_handbook.json` 的形态名，避免被事件昵称或旧译名覆盖；缺少时回退 `petbase.json` 与事件名称。
- **悬浮窗**：标准卡片与连捕列表，支持位置拖动、大小 60%–150%、不透明度 25%–100%，整窗约每 0.5 秒重读配置并实时生效。
- **显示模式**：可选“标准卡片”或“一行摘要”，切换实时生效。一行摘要在战斗中高 42 逻辑像素，按实际内容贴合宽度：头像、名称与突变图标、仅图标和绿↑/红↓的性格修正、加成图标及数值、全部奖牌；不预留尾部空位，也不限制奖牌数量。战斗与战外捕捉均可使用，战外连续捕捉只显示最新一条；标准模式保留原完整卡和六行列表。
- **使用边界**：无需 Python 或浏览器；单个 `RocoBoard.exe` 以不同参数运行后台服务、看板与悬浮窗三个进程，退出时只回收自身子进程。

## 界面预览

图片来自本机真实历史记录的原生窗口渲染。六行列表仅展示真实记录的排列效果，不代表这些捕捉按时间连续触发。

**悬浮窗**

![标准悬浮窗](docs/images/overlay-normal.png)

![上场捕捉常驻行](docs/images/overlay-previous-capture.png)

![六行连捕列表](docs/images/overlay-compact-list.png)

![一行摘要](docs/images/overlay-minimal-line.png)

**看板**

![战斗记录](docs/images/dashboard-battle-records.png)

![组合筛选](docs/images/dashboard-filters.png)

![锁定提醒](docs/images/dashboard-watch-lock.png)

![偏好设置](docs/images/dashboard-settings.png)

## 快速使用

1. 从原作者渠道准备洛克工具箱，从合法途径准备自己有权使用的本地资源；目录和回退规则见[本地依赖获取指南](docs/local-resources.md)。
2. 打开工具箱并启用连接，再双击 `RocoBoard.exe`。连接未就绪时可先查看本地历史。
3. 左栏切换战斗记录、战外捕捉、锁定提醒与偏好设置；点击卡片或记录查看详情。

- 默认数据目录为 `%LOCALAPPDATA%\RocoBoard`，可用 `--root "D:\RocoBoardData"` 指定；运行历史、日志、锁定与设置位于其 `.runtime/`。默认保留 7 天、2000 条、100 MiB，满足任一条件即按策略清理。
- `--port 8787` 修改本地服务端口，`--offline` 禁用工具箱接入。同一数据目录只允许一个桌面实例。
- 本地图标放在数据目录的 `resources/icons/`，可选立绘在 `resources/petart/`；表与本地图鉴快照在 `resources/tables/`。资源缺失时仍可运行，文字或依赖映射的信息可能不完整。
- 偏好设置可调看板显示、悬浮窗位置与外观、显示模式、自动隐藏（默认 15 秒）、战外捕捉、历史保留及动效。悬浮窗热键默认依次尝试 `Ctrl+Alt+Shift+O`、`Ctrl+Alt+F9`、`Ctrl+Alt+Shift+F9`，注册结果见 `.runtime/gpui-overlay.log`。

## 构建与验证

需要 64 位 Windows、稳定版 Rust MSVC 工具链、Visual Studio C++ 构建工具与 Windows SDK；打包脚本使用 PowerShell 7。在本目录执行：

```powershell
rustup component add rustfmt clippy
./tools/verify.ps1
./tools/package.ps1
```

`dist/` 输出 `RocoBoard.exe`、源码归档 `RocoBoard-source.zip` 与 `THIRD-PARTY-NOTICES.txt`。发布前检查见[源码导出与发布检查](docs/release.md)，工具箱兼容核对与升级见[升级手册](docs/toolbox-update.md)。

## 许可证与素材边界

- 本项目自有源码采用 **MIT OR Apache-2.0** 双许可，可任选其一；全文见 [LICENSE-MIT](LICENSE-MIT) 与 [LICENSE-APACHE](LICENSE-APACHE)，再分发须保留相应版权与许可声明。
- 第三方依赖与 GPUI 输入控件改编来源适用各自许可证，详见 [THIRD_PARTY.md](THIRD_PARTY.md) 与 `THIRD-PARTY-NOTICES.txt`。
- 仓库**不包含**工具箱、游戏客户端、图标/立绘、解包配置表、协议快照、账号、历史数据库、个人设置或旧私有历史；这些素材不适用本项目许可证。公开源码不代表游戏官方允许在游戏环境中使用第三方工具；软件按“现状”提供，无明示或暗示担保。

工程分为 `desktop`、`toolbox-client`、`core`、`store`、`server`、`board-style`、`gpui-dashboard`、`gpui-overlay` 八个 Rust crate，兼容组件源码见 [native/wpcap](native/wpcap/README.md)。
