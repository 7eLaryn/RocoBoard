# 洛克工具箱升级手册

日常改动都在同一个 Cargo 工作区完成。工具箱有新版本时，先对照实际运行的工具箱，再决定修改哪些模块。以下命令在包含 `Cargo.toml` 的项目目录执行。

## 第一步　确认当前目录和版本

启动已安装的工具箱，打开本机服务。运行以下检查。报告使用新文件名，不会覆盖已有结果。

```powershell
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss-fff'
./tools/check-toolbox.ps1 -ReportPath "reports/$stamp.json"
```

脚本只读取回环地址的 `/api/handbook` 和 `/api/v2/pet-options`，默认端口 4939。先核实监听进程名称，再取得文件名中的版本。查不到对应进程时停止。原工作区的偏好页会优先检查工作区里的“洛克工具箱”文件夹，运行数据存放在“维护/运行环境”中。独立模式从数据根目录下的同名子目录、数据根目录和程序目录中识别版本。最高本地文件版本只能提供线索，放入新版 EXE 后还需确认实际运行版本。

[基线文件](../compat/toolbox.json)由检查脚本和 Rust 共同读取。Rust 构建时嵌入基线。工具箱版本、7 项计数、6 组摘要及 2 项本地索引预期值都在该文件内。摘要比较图鉴、形态、性格、奖牌、系别与血脉的 ID 和名称，形态还比较所属图鉴。顺序变化、拥有状态和账号数据不参与计算。报告只保留版本、计数、差异类别和覆盖情况。

| 报告字段 | 处理方式 |
|---|---|
| `review` 为空且 `versionChecked` 为真 | 版本和已检查目录一致，继续检查事件、资源和界面 |
| `version` | 工具箱版本与已审核版本不同，确认实际运行的程序 |
| `sha256.*` 或数量差异 | 核对该类别的 ID、名称、形态归属和本地映射。总数相同也可能有改动 |
| `formNames`、`medal`、`nature` | 本地资源表与上游名称不一致，检查授权资源版本 |
| `skippedTables` | 对应可选表缺失，尚未验证覆盖率 |
| `sync`、`total`、`duplicateForms`、`error.*` | 核实本机服务、同步进度、接口格式、文件路径和重复 ID。检查失败时保留原基线 |

## 第二步　留存独立候选

已持有可使用的本地图鉴时，可在 `snapshots/版本号/` 放入 `api_handbook.json` 与 `api_v2_pet-options.json`。离线检查不访问运行中的工具箱。版本号需要对应样本来源，省略时不会验证版本或允许生成候选。

```powershell
$version = Read-Host '快照实际版本，例如 3.1.4'
$stamp = Get-Date -Format 'yyyyMMdd-HHmmss-fff'
./tools/check-toolbox.ps1 -Snapshot "snapshots/$version" -SnapshotVersion $version `
    -ReportPath "reports/$stamp.json" -CandidatePath "reports/$stamp-candidate.json"
```

在线复核时省略 `-Snapshot` 和 `-SnapshotVersion` 即可。可以用 `-Root` 指定包含 `resources/tables/` 的私有数据根目录。存在差异时，即使生成了候选，命令仍会报错，便于阻止未经复核的更新。同步未完成或目录无效时不生成候选。候选的 `localChecks` 沿用旧值，须用本地完整图鉴及进化表独立核对。

## 第三步　按变化修改代码

| 工具箱变化 | 优先检查 | 验证重点 |
|---|---|---|
| SSE 分帧、事件封装 | [toolbox-client](../crates/toolbox-client/src/lib.rs) | 分块、多事件、空行、连接恢复 |
| 进战、破盾、结算或捕捉归属 | [core](../crates/core/src/lib.rs) 和 [回归用例](../crates/core/tests/reducer.rs) | `pve_battle`、`dice_enter`、`dice_reveal`、`dice_settle`、`pet_acquired`、`pet_changed` 的乱序、重复和迟到 |
| 奖牌、性格、锁定条件 | [服务端映射](../crates/server/src/lib.rs)、[规则](../crates/server/src/watch.rs) | 缺字段、占位值、全中与部分命中 |
| 精灵、头像、进化链 | [头像解析](../crates/server/src/portraits.rs)、[图鉴索引](../crates/gpui-dashboard/src/evolution.rs) | 逐形态检查头像，保留原头像。核对可检索名称数、族数和不同形态 |
| 突变标签、卡片和连捕 | [共享样式](../crates/board-style/src/lib.rs)、[看板](../crates/gpui-dashboard/src/card.rs)、[悬浮窗](../crates/gpui-overlay/src/card.rs) | 普通、异色、污染、异色炫彩单图标、性格箭头、命中原色、奖牌折叠、最窄窗口与不同缩放 |

检查器覆盖两项目录接口。它不会订阅事件、抓取账号资料、自动下载头像或判断所有业务规则。根据有权使用的样例建立最小合成用例，避免将真实记录写进测试或公开仓库。

## 第四步　验证候选并决定升级

1. 备份基线、程序和本地资源。先在隔离目录使用同一版本的 `resources/tables/` 与 `resources/icons/`。图鉴和进化链分别使用 `api_handbook.json` 和 `api_handbook-seasons.json`。导入资源时不要用不完整的目录覆盖原资源。
2. 在待测工作副本中审查并采用候选基线。对照业务变化调整 `localChecks`，确认数值变化有依据。私有旧布局按已审核版本派生图鉴目录，运行中的工作区不会自行改读版本号更高的目录。
3. 运行 `./tools/verify.ps1`，再用 `./tools/verify.ps1 -ResourceRoot 'D:\RocoBoardData'` 验证完整本地资源。可加 `-Offline` 禁止 Cargo 联网，需已缓存依赖。用本机样例检查头像缺失数和例外清单。
4. 再跑一次目录核对，记录新旧版本、差异、适配模块、测试结果、图标缺失数和待验证项。确认后再把审核通过的文件同步到维护目录并[构建发布候选](release.md)。
5. 保留上版可用 EXE 与配套表。回退时成套恢复，避免将测试数据库写回使用中的数据目录。
