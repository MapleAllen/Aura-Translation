<div align="center">

<picture>
  <source media="(max-width: 860px)" srcset="https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/docs/images/selection-narrow.webp">
  <img src="https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/docs/images/selection.webp" width="100%" alt="Aura Translation · 选中英文句子，指针旁浮现中文译文">
</picture>

<br />

[![开放插件市场](https://img.shields.io/endpoint?url=https%3A%2F%2Fdshopen.polang.workers.dev%2Fbadge%2Fdsh-aura-translation.json&style=flat-square)](https://dshopen.org/zh/plugins/dsh-aura-translation/)

<p>
  <a href="#安装插件"><strong>安装插件</strong></a> ·
  <a href="#第一次翻译"><strong>账号计费</strong></a> ·
  <a href="#体积与内存"><strong>体积与内存</strong></a> ·
  <a href="#数据与权限"><strong>隐私</strong></a>
</p>

</div>

**Aura 桌面翻译** 让你在 Windows 上通过 DeepSeek Harness（DSH）账号翻译选中文字、对照整段原文，无需另装 Aura 或填写 API Key。

> [!IMPORTANT]
> **Windows x64 / ARM64 未签名预览版**。若组织要求代码签名，请勿安装。
>
> 授权后，原文、提示词和相关术语会发送至 DeepSeek Flash。试译、手动翻译、自动翻译和重试均可能扣减 Harness 账号余额。自动读取默认关闭。

## 安装插件

`0.1.0-preview.4` 支持 DSH 0.3 系列（从 `0.3.0-rc.2` 起）及 `0.4.0-alpha.1`、`0.4.0-rc.1`。请安装 [WebView2](https://developer.microsoft.com/microsoft-edge/webview2/)，登录 DSH 桌面版。如正在运行独立版 Aura，请从托盘退出。只关闭设置窗口可能仍会保留进程。

已添加 [DSH Open](https://dshopen.org/zh/plugins/dsh-aura-translation/) 的用户可直接从第 3 步开始。

1. 在「插件 → 实验性插件」开启「自定义插件索引」。
2. 在「发现 → 添加索引源」粘贴 `https://dshopen.org/index.json`。
3. 在「开放市场」或「发现」搜索 `dsh-aura-translation`，核对插件名「Aura 桌面翻译」和作者 `MapleAllen`。
4. 确认安装来源后，安装并启用插件，按 Harness 提示重载或重启。

<details>
<summary>可选：用命令添加开放市场</summary>

```sh
dsh plugin --profile desktop add dsh-open-market
```

该命令会添加市场索引和「开放市场」标签。仍需在市场中搜索并安装 Aura。

</details>

<details>
<summary>备选：通过项目自维护索引安装与核对来源</summary>

1. 按 [Harness 插件索引指南](https://github.com/deepseek-ai/deepseek-harness/blob/master/docs/user/guide/plugin-market.zh.md#turn-on)开启「自定义插件索引」，到「发现 → 添加索引源」粘贴以下地址。

   ```text
   https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/distribution/dsh/index.json
   ```

2. 选择「Aura 桌面翻译（未签名预览版）」的 `0.1.0-preview.4` 版本，对照[项目索引](https://github.com/MapleAllen/Aura-Translation/blob/main/distribution/dsh/index.json)的 `source.commit` 核对安装确认框中的 Git 提交。
3. 确认来源后安装并启用插件，按提示重载或重启。

包内附 `SHA256SUMS.txt` 与 `provenance.json`，可核对文件和构建来源。程序没有 Authenticode 签名，也未使用 SignPath 证书。**若无法确认来源或组织要求签名，请勿安装或绕过安全提示。**

</details>

## 第一次翻译

从托盘打开 Aura 的「服务连接」，阅读计费说明，选择「允许账号翻译」并确认。你可以随时在这里暂停新的翻译请求。

| 操作 | 会请求翻译吗？ |
| --- | --- |
| 测试连接 | 只查询模型目录。 |
| 保存并试译示例 | 会调用模型，可能计费。可以跳过。 |
| 手动翻译、自动触发或重试 | 每次请求都可能计费。中途取消已发送的请求仍可能计费。 |

<a href="https://github.com/MapleAllen/Aura-Translation/blob/main/plugins/dsh-aura-translation/screenshots/harness.jpg"><img src="https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/plugins/dsh-aura-translation/screenshots/harness.jpg" width="100%" alt="服务连接页面展示 Harness 账号翻译授权、服务和模型信息"></a>

先在双语窗口输入一句不含敏感信息的话，确认语言后点击「翻译」。需要自动翻译时，再到「触发与显示」开启划词或复制翻译。也可以只设置全局快捷键。

## 按应用选择翻译方式

- **读网页时**，启用划词翻译，在选区旁看译文。查单词时可以显示释义和音标。
- **写代码时**，在「应用管理」关闭编辑器的自动翻译。选中注释后按全局快捷键，平时复制代码不会触发翻译。
- **读专业文档时**，为常用应用指定翻译方案，保存语言、提示词和术语。打开双语窗口，边对照边修改原文。

<picture>
  <source media="(max-width: 860px)" srcset="https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/docs/images/bilingual-narrow.webp">
  <img src="https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/docs/images/bilingual.webp" width="100%" alt="双语窗口同时显示原文与译文。可在下方选择翻译方案，修改原文后重新翻译。">
</picture>

*封面和双语窗口使用 Aura 界面组件与固定示例文本。设置截图来自 Windows x64 隔离开发包，使用 DSH 0.3.0-rc.5 运行时与模拟账号，未授权付费翻译。*

<details>
<summary>查看「触发与显示」设置</summary>

<a href="https://github.com/MapleAllen/Aura-Translation/blob/main/plugins/dsh-aura-translation/screenshots/triggers.jpg"><img src="https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/plugins/dsh-aura-translation/screenshots/triggers.jpg" width="100%" alt="触发与显示页面中的划词、复制和快捷键设置"></a>

</details>

<details>
<summary>查看「翻译方案」设置</summary>

<a href="https://github.com/MapleAllen/Aura-Translation/blob/main/plugins/dsh-aura-translation/screenshots/profiles.jpg"><img src="https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/plugins/dsh-aura-translation/screenshots/profiles.jpg" width="100%" alt="翻译方案页面中的语言、翻译指令和术语配置"></a>

</details>

## 体积与内存

Rust 桌面组件复用系统 WebView2，随插件启停，不添加独立开机启动项。Git 包里有两种架构的程序，只启动与 Harness 进程架构匹配的一份。

<details>
<summary>查看历史实测（0.1.0-preview.2 · Windows 11 x64）</summary>

以下数据来自[公开 Git 预览版实测](https://github.com/MapleAllen/Aura-Translation/blob/main/docs/dsh-footprint.md#公开-git-预览版)，当前市场版为 `0.1.0-preview.4`，占用可能不同。

| 双架构文件 | 大小 |
| --- | ---: |
| GitHub `tar.gz` 压缩包 | **8.13 MB** |
| 解压后的全部文件 | 21.89 MB |

| 收起设置窗口后留在托盘的进程 | 私有工作集中位数 |
| --- | ---: |
| Rust 主进程 | 8.31 MB |
| 桌面组件合计，含 WebView2 子进程 | **93.50 MB** |

在 Windows 11 x64 上空闲采样 5 次，未计入 Harness 本体。翻译时的峰值和 ARM64 设备上的占用可能不同。

</details>

## 数据与权限

- **账号和费用**　按 [Harness 用户协议](https://www.deepseek.com/harness/terms-of-use/)，官方模型使用开放平台预充值余额。原文、翻译指令和相关术语会发送至 DeepSeek。请先确认允许自动读取的应用范围。远端服务另有数据处理规则。
- **模型调用**　插件通过宿主的 [LLM 服务](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/llm/llm/README.zh.md)和[账号提供方](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/llm/llm-deepseek-account/README.zh.md)调用 `deepseek-account / deepseek-flash`，关闭思考，不提供工具。每次请求使用独立的内存会话，仅含待译文本和当前翻译指令，不读写聊天记录。账号、模型或认证不可用时停止，不改用 API Key、其他模型或其他网站。
- **本地数据**　历史默认仅保存手动翻译，可在「隐私与安全」关闭。配置、方案和历史位于 `%APPDATA%\aura-translation-dsh`，诊断日志位于 `%LOCALAPPDATA%\aura-translation-dsh\logs`。
- **导入方案**　导入独立版的脱敏备份会保留语言、提示词和术语。**原本使用本机模型的方案，导入后也会通过 Harness 账号调用 DeepSeek Flash。** 导入前会提示，新增应用规则默认停用，独立版的配置与凭据不变。
- **桌面权限**　组件按需使用 Windows 选区、剪贴板、热键、通知和托盘。它通过宿主提供的私有标准输入和输出管道通信，不开放 HTTP 接口。只有插件在宿主内部调用模型。

## 停用与卸载

在 Harness 中停用插件会取消进行中的请求并关闭桌面组件。退出 Harness 后翻译也会停止。若手动退出了 Aura，可在 Harness 中重新启用插件。

插件和桌面组件一起更新。卸载后会保留本地用户数据。更换安装来源时，如无法直接更新，可停用并卸载，再从同一索引选择目标版本。重装后请核对计费授权和自动触发设置。

[项目首页](https://github.com/MapleAllen/Aura-Translation) · [本地开发与验证](https://github.com/MapleAllen/Aura-Translation/blob/main/docs/dsh-development.md) · [分发与校验](https://github.com/MapleAllen/Aura-Translation/blob/main/docs/dsh-distribution.md) · [反馈问题](https://github.com/MapleAllen/Aura-Translation/issues) · [MIT 许可](https://github.com/MapleAllen/Aura-Translation/blob/main/LICENSE)
