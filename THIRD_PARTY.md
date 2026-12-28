# 第三方组件与发布前检查

## 原生界面

`crates/gpui-dashboard/src/input.rs` 参考并修改了 [GPUI](https://github.com/zed-industries/gpui) 0.3.0 的 `examples/input.rs`。本项目将其改为看板的单行输入控件，增加了中文输入、数值提交、光标滚动和搜索联动等适配。

GPUI 发布包中 `LICENSE-APACHE` 的署名为 Copyright 2022 - 2025 Zed Industries, Inc.，Cargo 清单声明 Apache-2.0。打包脚本将原始文件内容收录到 `dist/THIRD-PARTY-NOTICES.txt`。发布时请随程序和源码一并提供该文件，保留上游声明和修改说明。

## 清单的生成方式

在 Windows x64 的 PowerShell 7 中，从本工作区根目录运行 `./tools/package.ps1`。已有对应版本的独立打包缓存时，可使用 `./tools/package.ps1 -SkipBuild`。

生成的源码压缩包根目录也包含同一份声明。发布边界见[源码导出与发布检查](docs/release.md)。

脚本按 `Cargo.lock` 与 Cargo 的 Windows MSVC 目标依赖图，从 `roco-board` 追踪运行和构建依赖，列出外部包的名称、版本、许可证声明和项目地址，并附上本地依赖包内可用的许可与声明文件。相同文本只保存一份，由编号关联到对应包。清单覆盖构建工具，具体随二进制分发的组件还需人工核对。

## 公开前需要复核

- 查看清单开头标为 `REVIEW` 的条目。对缺少正文或声明的包，到对应版本上游核对并补齐许可与版权说明。单独检查捆绑的原生代码，例如 `libsqlite3-sys` 中的 SQLite，以及字体、着色器和其他嵌入内容。
- 核实各依赖的版本、可选特性、多重许可选择及声明要求。自动生成的清单只记录当前可见的元数据和文件。
- 源码包按白名单生成。发布前再检查文档、测试样本与产物中是否残留个人数据、本地路径、密钥或未授权材料。游戏图标、立绘、资源表和其他程序由使用者自行提供并核实使用权限；具体边界、放置目录与缺失回退见[本地依赖获取指南](docs/local-resources.md)。本项目不提供闭源工具箱或游戏素材的下载链接、提取方法或再分发授权。
- 本项目自有源码采用 `MIT OR Apache-2.0` 双许可，全文见根目录 `LICENSE-MIT`、`LICENSE-APACHE`；第三方依赖、GPUI 示例改编部分、字体、着色器及其他嵌入组件仍分别适用其原许可证与声明，不因本项目双许可而改变。对外分发二进制前仍应按实际包含的组件复核 `THIRD-PARTY-NOTICES.txt`，尤其是标为 `REVIEW` 的缺失声明项。
