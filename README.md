# Aura Translation

一款本地优先的桌面翻译工具。选中文字，在指针旁查看译文。需要修改原文或对照阅读时，切换到独立双语窗口。

[下载 Windows x64 安装包](https://github.com/MapleAllen/Aura-Translation/releases/latest) · [发布记录](https://github.com/MapleAllen/Aura-Translation/releases) · [反馈问题](https://github.com/MapleAllen/Aura-Translation/issues)

## 开始使用

1. 下载最新稳定版中的 `x64-setup.exe`，运行安装程序。需要 Microsoft Edge WebView2 运行时。旧版便携用户请先从系统托盘退出旧版。
2. 打开「服务连接」，选择兼容 OpenAI 的接口、Ollama 或你授权的 MCP 翻译工具，配置模型并测试。Aura 不附带模型或服务密钥。
3. 在「触发与显示」选择划词、复制或快捷键。新安装默认关闭自动读取和快捷键。已完成设置后，左击 Windows 托盘图标即可返回设置。

## 日常使用

- **概览**显示翻译状态、语言方向与当前方案。Aura 模式在选区附近显示译文，普通模式适合编辑、重试和对照。
- **应用管理**支持按名称搜索和为应用指定触发方式或翻译方案。Windows 下过滤常见安装和卸载程序，并归并可识别的同一应用的版本入口。
- **翻译方案**可分开保存服务、语言、提示词和术语。切换方案前请核对服务去向。
- **隐私与安全**可限制为本机翻译，历史记录可设置范围和保留时间。远程翻译会将待译文字发送给所选服务。本地服务也可能转发文字，请使用可信服务。

## 检查更新

Windows x64 用户可以在「关于」手动检查，或开启默认关闭的「自动检查更新」。开启时会检查一次，之后在启动时和每运行 24 小时检查一次。检查仅向 GitHub 请求公开版本信息，不附带翻译文本、历史记录或模型密钥。GitHub 能看到常规网络请求信息。

发现新版时，「关于」旁会出现提示。选择「下载并安装」并确认后才会下载，客户端会使用内置公钥验证安装包。验证失败会停止安装。安装时 Aura 会退出，请先保存工作。若使用早于 0.4.0 的版本，需要手动安装一次。

更新签名用于 Aura 内部校验。当前安装程序没有 Windows Authenticode 发布者签名，首次安装时请核对来源和发布页的 SHA-256 校验值。

## 从源码运行

需要 Node.js、npm、Rust stable 和 [Tauri 2 系统依赖](https://v2.tauri.app/start/prerequisites/)。

```sh
npm ci
npm run tauri dev
```

```sh
npm run check
npm test
npm run build
cargo test --locked --lib --manifest-path src-tauri/Cargo.toml
npm run tauri build -- --ci --bundles nsis
```

最后一条命令用于 Windows 安装包。发布维护者请参阅[发布说明](RELEASING.md)。本仓库包含桌面客户端。默认构建不配置试译网关。

## 平台支持

| 平台 | 范围 |
| --- | --- |
| Windows x64 | 安装包、系统托盘、应用管理、划词和可选的更新检查。个别应用能否取词取决于其辅助功能接口。 |
| macOS | 源码包含菜单栏、辅助功能和钥匙串支持。尚未在本次发布中验证或提供安装包。 |
| Linux | 源码支持 X11 复制与可选快捷键，Wayland 以手动输入为主。尚未在本次发布中验证或提供安装包。 |

## 许可与安全

代码采用 [MIT 许可](LICENSE)。界面使用 [Lucide 图标](prototype/Lucide-LICENSE.txt)。涉及漏洞或敏感数据请按[安全政策](SECURITY.md)私下报告。
