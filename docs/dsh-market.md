# Aura 桌面翻译社区市场投稿材料

投稿前先查询同名条目，确认公示的安装来源可以直接安装。仅提交已公开且验证过的版本。审核结果以各社区为准。

## DSH Open

[投稿规则](https://github.com/polang233/dsh-plugin-index/blob/main/.github/CONTRIBUTING.md) · [新建收录申请](https://github.com/polang233/dsh-plugin-index/issues/new?template=plugin-add.yml)

### 投稿前核对

1. 在 [DSH Open 索引](https://dshopen.org/index.json)和[已有申请](https://github.com/polang233/dsh-plugin-index/issues?q=is%3Aissue%20%22dsh-aura-translation%22)中查找 `dsh-aura-translation`。已有条目时按社区的更新流程办理。
2. 在[项目公开索引](../distribution/dsh/index.json)中选择要投稿的版本。对 Git 版本，记录同一条记录的 `version`、`engines.dsh` 和完整的 `source.commit`。可安装包在该提交的根目录，含 `package.json`、`cordis.patch.yml` 和双架构桌面程序。请勿把源码子目录填作安装路径。
3. 从该包的 `provenance.json` 取出源码提交和构建记录，按[公开安装验证步骤](dsh-distribution.md#验证公开安装入口)检查同一版本。提交时附上构建记录、`SHA256SUMS.txt`、实测宿主版本及架构，区分实机运行、交叉构建和模拟账号的结果。
4. 在收录申请中使用下方文案和[真实界面截图](#页面截图)。GitHub 链接固定到对应提交。收录后核对社区索引中的包名、版本与安装提交。

### 收录申请

**标题**　[plugin-add] Aura 桌面翻译 · Windows 原生划词浮窗、手动输入与个人术语库

**插件地址**　`https://github.com/MapleAllen/Aura-Translation/tree/<source.commit>`。将占位符替换为 40 位**包提交**。供审查的适配器源码位于独立的**源码提交**下的 `plugins/dsh-aura-translation`。

**简短说明**　在 Windows 应用中划词看浮窗，按快捷键打开手动输入，在历史中对照原文。可按应用选择方案和个人术语库。无需另装 Aura 或填写 API Key，明确授权后按 Harness 账号计费。

**补充信息**

- MIT 许可。Windows x64 / ARM64 未签名预览版。Rune 版无需 WebView2。启用时只启动匹配宿主架构的 Rust 桌面组件，经私有管道通信。停用时取消请求并退出。
- 按用户设置使用选区、剪贴板、快捷键和托盘。自动读取默认关闭，本地配置和历史在卸载后保留。
- 用户明确同意后，原文、翻译指令和相关术语会通过已登录的 Harness 账号发送至 DeepSeek Flash，可能扣减账号余额。只查询连接状态不会发起翻译。没有其他模型或 API Key 回退路径。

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

提交 Rune 版时请重新采集授权页、手动输入和译文浮窗，使用合成文本。以下为旧版参考，来自 Windows x64 的隔离开发包，使用 DSH 0.3.0-rc.5 运行时和模拟账号。图片未打入插件归档。

- [服务连接](../plugins/dsh-aura-translation/screenshots/harness.jpg)展示账号授权、计费提示和连接测试的区别。
- [触发与显示](../plugins/dsh-aura-translation/screenshots/triggers.jpg)展示默认关闭的划词和复制翻译，以及两种显示模式。
- [翻译方案](../plugins/dsh-aura-translation/screenshots/profiles.jpg)展示首选语言、提示词和个人术语库。
