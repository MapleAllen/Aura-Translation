<div align="center">

<picture>
  <source media="(max-width: 600px)" srcset="https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/docs/images/selection-narrow.webp">
  <img src="https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/docs/images/selection.webp" width="100%" alt="Aura 桌面翻译 · DeepSeek Harness 未签名预览版。选中英文句子，指针旁浮现中文译文。">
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

**Aura 桌面翻译** 是一款适用于 Windows 的 DeepSeek Harness（DSH）插件。选中一句话，在指针旁读译文。想看整段上下文时，打开双语窗口。无需另装 Aura，也不用填写 API Key。

Rust 桌面组件随插件启停，复用系统 WebView2，不添加独立开机启动项。Git 包内含两种架构，只启动与 Harness 匹配的一份。

> [!IMPORTANT]
> **Windows x64 / ARM64 未签名预览版**。`0.1.0-preview.4` 适配 DSH `0.4.0-rc.1`，并保留对 0.3 系列（从 `0.3.0-rc.2` 起）及 `0.4.0-alpha.1` 的兼容声明。翻译需要登录 DSH 桌面版，授权后调用 DeepSeek Flash，可能扣减账号余额。

## 安装插件

1. 确认已安装 [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/)。如果独立版 Aura 正在运行，请从托盘退出（两者共用单实例保护，仅关闭设置窗口仍可能保留进程）。
2. 通过 [DSH Open 开放插件市场](https://dshopen.org/zh/plugins/dsh-aura-translation/)安装（推荐）：运行以下命令添加开放市场插件，或在「插件 → 实验性插件 → 自定义插件索引」添加索引源 `https://dshopen.org/index.json`：

   ```sh
   dsh plugin --profile desktop add dsh-open-market
   ```

3. 在「开放市场」或「发现」中搜索 **`dsh-aura-translation`**（Aura 桌面翻译），安装并启用插件，按 Harness 提示重载或重启。首次打开 Aura 时请先阅读「服务连接」中的计费说明。

<details>
<summary>备选：通过项目自维护索引源安装与手动核对</summary>

1. 在「插件 → 实验性插件」启用「自定义插件索引」，到「发现 → 添加索引源」粘贴项目维护的索引地址（需[手动添加](https://github.com/deepseek-ai/deepseek-harness/blob/master/docs/user/guide/plugin-market.zh.md)）：

   ```text
   https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/distribution/dsh/index.json
   ```

2. 打开「Aura 桌面翻译（未签名预览版）」，在[项目索引](https://github.com/MapleAllen/Aura-Translation/blob/main/distribution/dsh/index.json)中找到所选版本，核对 `source.commit` 指向的 Git 提交。包内附 `SHA256SUMS.txt` 与 `provenance.json`。程序未做 Authenticode 签名，未使用 SignPath 证书。**若无法确认来源或组织要求签名，请勿安装或绕过安全提示。**

</details>

## 第一次翻译

在「服务连接」选择「允许账号翻译」并确认后，插件才能使用已登录的账号。你可以随时在这里暂停新的翻译请求。

| 操作 | 会请求翻译吗？ |
| --- | --- |
| 测试连接 | 只查询模型目录。 |
| 保存并试译示例 | 会调用模型，可能计费。可以跳过。 |
| 手动翻译、自动触发或重试 | 每次请求都可能计费。中途取消已发送的请求仍可能计费。 |

<a href="https://github.com/MapleAllen/Aura-Translation/blob/main/plugins/dsh-aura-translation/screenshots/harness.jpg"><img src="https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/plugins/dsh-aura-translation/screenshots/harness.jpg" width="100%" alt="服务连接页面展示 Harness 账号翻译授权、服务和模型信息"></a>

从托盘打开设置，在「触发与显示」中只启用你需要的方式。自动读取默认关闭。想先手动试用，可以在双语窗口输入一小段非敏感文字，确认语言后点击「翻译」。

## 按应用选择翻译方式

- **读网页时**，启用划词翻译，在选区旁看译文。查单词时可以显示释义和音标。
- **写代码时**，为编辑器单独设置快捷键触发。选中注释再按键，平时复制代码不触发翻译。
- **读专业文档时**，为常用应用指定翻译方案，保存语言、提示词和术语。打开双语窗口，边对照边修改原文。

<picture>
  <source media="(max-width: 600px)" srcset="https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/docs/images/bilingual-narrow.webp">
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

以下是 Git 预览版 `0.1.0-preview.2` 的[一次实测](https://github.com/MapleAllen/Aura-Translation/blob/main/docs/dsh-footprint.md)。插件只启动与 Harness 进程架构匹配的一份程序。

| 双架构文件 | 大小 |
| --- | ---: |
| GitHub `tar.gz` 压缩包 | **8.13 MB** |
| 解压后的全部文件 | 21.89 MB |

| 收起设置窗口后留在托盘的进程 | 私有工作集中位数 |
| --- | ---: |
| Rust 主进程 | 8.31 MB |
| 桌面组件合计，含 WebView2 子进程 | **93.50 MB** |

在 Windows 11 x64 上空闲采样 5 次，未计入 Harness 本体。翻译时的峰值和 ARM64 设备上的占用可能不同。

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
