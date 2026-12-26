# Aura 桌面翻译社区市场投稿材料

投稿前先查询同名条目，确认公示的安装来源可以直接安装。仅提交已公开且验证过的版本。审核结果以各社区为准。

## DSH Open

[投稿规则](https://github.com/polang233/dsh-plugin-index/blob/main/.github/CONTRIBUTING.md) · [新建收录申请](https://github.com/polang233/dsh-plugin-index/issues/new?template=plugin-add.yml)

以下草稿对应已公开的 Git 版 `0.1.0-preview.2`。换版时同步更新安装提交、构建记录、兼容范围和实测数据。没有新版实测时删去数字。若已切换到 npm，改为提供经过验证的主包名和精确版本，不要提交两个平台包。

**标题**　[plugin-add] Aura 桌面翻译 · Windows 划词浮窗、双语对照与个人术语库

**插件地址**　[0.1.0-preview.2 可安装包根目录](https://github.com/MapleAllen/Aura-Translation/tree/ac2cfbb673fe14f6d5c1bfb79d69e1359bf44604)，固定提交 `ac2cfbb673fe14f6d5c1bfb79d69e1359bf44604`。安装路径为此提交的根目录，源码另见 [该版本的插件子目录](https://github.com/MapleAllen/Aura-Translation/tree/0f02ec515ab50e87bebe8b1d18c938592207ad97/plugins/dsh-aura-translation)。

**简短说明**　在浏览器里划词看浮窗，在编辑器里按快捷键翻译。长句可双语对照，专业词汇用自己的术语库。Rust 桌面组件随插件启停，无需另装 Aura 或填写 API Key，授权后按 Harness 账号计费。

**补充信息**

- **双架构压缩包不到 10 MB**。该版 GitHub `tar.gz` 约 8.13 MB，解压后文件合计约 21.89 MB。界面复用系统 WebView2，包内无需附带浏览器内核。
- [Windows 11 x64 托盘实测](https://github.com/MapleAllen/Aura-Translation/blob/main/docs/dsh-footprint.md)中，Rust 主进程私有工作集中位数为 **8.31 MB**，含 WebView2 子进程合计 **93.50 MB**。一次隔离运行采样 5 次，未计入 DSH 本体。空闲时没有模型调用，停用后组件及其子进程均退出。
- MIT 许可。[构建记录](https://github.com/MapleAllen/Aura-Translation/actions/runs/51705484465)与包内来源及校验清单可供核对。这个 Git 版本面向 DSH `>=0.3.0-rc.2 <0.4.0-0`，需要 WebView2。包含未签名的 Windows x64 和 ARM64 原生程序，只启动匹配宿主架构的一份。
- 启用时在本机启动桌面组件，经私有管道通信。按用户设置使用选区、剪贴板、快捷键和托盘，停用插件时取消请求并退出。自动读取默认关闭，数据保存在本机，卸载后保留。
- 用户明确同意后，原文、翻译指令和相关术语会通过已登录的 Harness 账号发送至 DeepSeek Flash，可能扣减账号余额。只查询连接状态不会发起翻译。没有其他模型或 API Key 回退路径。

## Awesome DSH Plugin / DSH Market

按[投稿指南](https://github.com/awesome-dsh-plugin/awesome-dsh-plugin/blob/main/contributing.md)在社区仓库提交单文件 PR。等待其目录能够解析到已公开、能安装的主包。预览标签未必会被只读取 `latest` 的目录发现。不要为了收录改变预览版的分发标签。

`data/plugins/MapleAllen__Aura-Translation--plugins-dsh-aura-translation.yml`

```yaml
url: https://github.com/MapleAllen/Aura-Translation/tree/main/plugins/dsh-aura-translation
name: MapleAllen/Aura-Translation#dsh-aura-translation
category: tools
description:
  en: Translate selected text on Windows in a floating panel or bilingual editor using your Harness account balance after consent.
  zh: 在 Windows 应用里划词，在浮窗或双语窗口查看译文。需授权使用 Harness 账号余额。
icon: https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/static/aura-mark.png
```

## 页面截图

以下图片来自 Windows x64 的隔离开发包，使用 DSH 0.3.0-rc.5 运行时和模拟账号，均未授权付费翻译。图片只用于展示，未打入插件归档。

- [服务连接](../plugins/dsh-aura-translation/screenshots/harness.jpg)展示账号授权、计费提示和连接测试的区别。
- [触发与显示](../plugins/dsh-aura-translation/screenshots/triggers.jpg)展示默认关闭的划词和复制翻译，以及两种显示模式。
- [翻译方案](../plugins/dsh-aura-translation/screenshots/profiles.jpg)展示首选语言、提示词和个人术语库。
