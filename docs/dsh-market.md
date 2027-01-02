# Aura 桌面翻译社区市场更新

仅提交已公开并通过安装验证的版本。项目索引与社区市场各自审核、分别更新。

## DSH Open

[市场详情](https://dshopen.org/zh/plugins/dsh-aura-translation/) · [原收录申请 #1356](https://github.com/polang233/dsh-plugin-index/issues/1356) · [更新规则](https://github.com/polang233/dsh-plugin-index/blob/main/.github/CONTRIBUTING.md#更新与更正--updates-and-corrections)

`dsh-aura-translation` 已按固定 Git 提交收录。更新时在原 Issue 回复新版本和完整的包提交，即使 Issue 已关闭也可以回复。用户继续使用 `https://dshopen.org/index.json`。

若重构同时改变了系统要求和界面，另用[插件收录申请](https://github.com/polang233/dsh-plugin-index/issues/new?template=plugin-add.yml)更正已有条目，关联原 Issue 的换源回复。注明新简介和截图适用的版本，请维护者在切换安装来源时一并更新，保留架构、签名、数据去向和计费提示。

### 从 WebView2 切换到 Rune

1. 核对当前来源。2027-01-01，[DSH Open 索引](https://dshopen.org/index.json)和[项目索引](../distribution/dsh/index.json)均指向 `0.1.0-preview.4`，包提交为 `f10c9ac7983effd5849d8bbffe1a00758d732d5c`。保留此版本和标签。
2. 源码 PR 合并后，按 [Git 预览发布流程](dsh-distribution.md#通用构建与-git-预览发布)构建并审核 `0.1.0-preview.5`，获准后发布包标签，单独合并项目索引 PR。插件版本取自[插件清单](../plugins/dsh-aura-translation/package.json)，根目录的 `1.0.0-rc.1` 是独立版版本。
3. 从项目索引取新条目的 `source.commit`，核对 `dsh-aura-translation@0.1.0-preview.5` 指向同一提交。包根目录 `.` 应含 `package.json`、`cordis.patch.yml`、入口文件和两个架构的程序。安装时省略 `path`。源码分支、源码子目录、本机 `-dev.0` 包和 Release 附件均不可作为此 Git 来源。
4. 读取包根目录的 `provenance.json`，核对 `source` 和 `build`，完成[公开安装验证](dsh-distribution.md#验证公开安装入口)。确认通过后再填写下方回复，附上实际验证结果和[截图](#页面截图)。
5. 维护者更新后，在 [DSH Open 索引](https://dshopen.org/index.json)中按包名查找插件，逐项对照项目索引的 `version`、`source.url`、`source.commit` 和 `engines.dsh`。检查中英文详情页已更新系统要求，并在隔离环境从市场安装验证。

### 回复 #1356 的草稿

提交前替换全部占位符。`<包提交>` 和 `<源码提交>` 分别使用安装包及其构建源码的 40 位 SHA。

```markdown
请协助复核并更新 Aura 桌面翻译（`dsh-aura-translation`）的 Git 安装来源，从 `0.1.0-preview.4` 升级到 `0.1.0-preview.5`。

- 仓库：https://github.com/MapleAllen/Aura-Translation
- 包提交：`<包提交>`，从根目录安装，省略 `path`。
- [安装清单](https://github.com/MapleAllen/Aura-Translation/blob/<包提交>/package.json) · [构建来源](https://github.com/MapleAllen/Aura-Translation/blob/<包提交>/provenance.json) · [校验值](https://github.com/MapleAllen/Aura-Translation/blob/<包提交>/SHA256SUMS.txt)
- [源码](https://github.com/MapleAllen/Aura-Translation/tree/<源码提交>) · [Actions 构建](https://github.com/MapleAllen/Aura-Translation/actions/runs/<构建编号>)
- 界面示例（模拟账号）：[授权与计费提示](https://raw.githubusercontent.com/MapleAllen/Aura-Translation/<源码提交>/plugins/dsh-aura-translation/screenshots/rune-consent.png) · [手动输入](https://raw.githubusercontent.com/MapleAllen/Aura-Translation/<源码提交>/plugins/dsh-aura-translation/screenshots/rune-input.png) · [译文浮窗](https://raw.githubusercontent.com/MapleAllen/Aura-Translation/<源码提交>/plugins/dsh-aura-translation/screenshots/rune-result.png)
- 公开安装验证：<填写 DSH 版本、实测系统与架构、模拟账号结果及未覆盖范围>

新版改用 Rune 原生界面，无需 WebView2。请在切换版本时同步移除中英文简介中的 WebView2 要求，保留 Windows x64 / ARM64、未签名预览和账号计费提示。

插件使用 MIT 许可。随包组件通过私有管道与宿主通信，停用时取消请求并退出。新版使用独立数据目录，首次使用须重新授权。划词与复制监听默认关闭。授权后，原文、翻译指令及相关术语会通过 Harness 账号发送至 DeepSeek Flash，可能扣减账号余额。
```

## Awesome DSH Plugin / DSH Market

按[投稿指南](https://github.com/awesome-dsh-plugin/awesome-dsh-plugin/blob/main/contributing.md)在社区仓库提交单文件 PR。等待其目录能够解析到已公开、能安装的主包。预览标签未必会被只读取 `latest` 的目录发现。不要为了收录改变预览版的分发标签。

`data/plugins/MapleAllen__Aura-Translation--plugins-dsh-aura-translation.yml`

```yaml
url: https://github.com/MapleAllen/Aura-Translation/tree/main/plugins/dsh-aura-translation
name: MapleAllen/Aura-Translation#dsh-aura-translation
category: tools
description:
  en: Translate selected or typed text in a Windows popup using your Harness account balance after consent.
  zh: 在 Windows 应用里划词或手动输入，在浮窗看译文。需授权使用 Harness 账号余额。
icon: https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/static/aura-mark.png
```

## 页面截图

以下为 Windows x64 上的 Rune 插件实窗，使用 DSH `0.4.0-rc.1` 桌面运行时、隔离配置和示例数据。浮窗、输入和授权图取自开发包；概览、应用和方案图取自已发布的 `0.1.0-preview.5`。图片仅供市场展示，未打入插件归档。图片链接固定到包含相应截图的提交，安装来源仍使用包提交。

1. [译文浮窗](../plugins/dsh-aura-translation/screenshots/rune-result.png)：浮窗只显示译文，可复制、固定或返回编辑。
2. [管理中心](../plugins/dsh-aura-translation/screenshots/rune-overview.png)：查看当前方案、语言方向、翻译服务与触发范围。
3. [手动输入](../plugins/dsh-aura-translation/screenshots/rune-input.png)：从托盘或快捷键打开，按 Ctrl+Enter 提交翻译。
4. [应用管理](../plugins/dsh-aura-translation/screenshots/rune-apps.png)：为浏览器和文档分别指定方案，在代码编辑器和终端禁用自动翻译。
5. [翻译方案与术语库](../plugins/dsh-aura-translation/screenshots/rune-glossary.png)：为软件开发等场景保存专用术语和译法。
6. [账号授权](../plugins/dsh-aura-translation/screenshots/rune-consent.png)：确认前展示数据去向和计费提示，划词与复制监听默认关闭。
