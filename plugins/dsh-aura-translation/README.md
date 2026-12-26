# Aura 桌面翻译 · DeepSeek Harness 未签名预览版

**划词看译文，长句双语对照。** 启用划词翻译后，在 Windows 应用里选中文字，译文就出现在指针旁。需要推敲长句时，打开双语窗口修改原文、对照阅读。全程无需切到聊天页，也不用另装 Aura 或填写 API Key。

- **按应用选择触发方式。** 阅读文档时可以启用划词翻译，写代码时只用快捷键。也支持复制翻译和手动输入，自动读取默认关闭。
- **为不同应用指定翻译方案。** 每套方案可以设置语言、提示词和术语库。查单词时可显示释义和音标，还能在本地历史中回看译文。
- **随 Harness 插件启停。** Rust 桌面组件复用系统 WebView2，按宿主架构启动。停用插件就会关闭组件，不写独立开机启动项。

Git 预览版 `0.1.0-preview.2` 的 Windows x64 和 ARM64 组件装在同一个压缩包里，GitHub `tar.gz` 约 **8.13 MB**，解压后文件合计约 **21.89 MB**。[查看该版本的体积与托盘内存实测](https://github.com/MapleAllen/Aura-Translation/blob/main/docs/dsh-footprint.md)。

**Windows x64 / ARM64 未签名预览版。** 原生程序未做 Authenticode 签名，未使用 SignPath 证书。请先核对来源和版本。无法确认来源或组织策略要求签名时，请勿安装或绕过安全提示。使用前需要 [Microsoft Edge WebView2 Runtime](https://developer.microsoft.com/microsoft-edge/webview2/) 和已登录的 DeepSeek Harness 桌面版。缺少运行时时请从微软安装后重新启用插件。以「发现」中具体版本的兼容范围为准，旧版 Git 包不支持 0.4。

## 在「发现」中安装

此预览由项目维护者提供自定义索引，DSH 不会自动添加该源。按 [DSH 官方索引说明](https://github.com/deepseek-ai/deepseek-harness/blob/master/docs/user/guide/plugin-market.zh.md) 添加以下地址。

~~~text
https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/distribution/dsh/index.json
~~~

1. 先退出正在运行的独立版 Aura。两个版本共用应用标识和单实例保护。仅关闭设置窗口可能仍会保留托盘进程。
2. 在 Harness 的「插件 → 实验性插件」打开「自定义插件索引」，再到「发现 → 添加索引源」粘贴地址。如果索引尚未发布或网络不可达，请稍后重试。
3. 打开「Aura 桌面翻译（未签名预览版）」，对照[公开索引](https://github.com/MapleAllen/Aura-Translation/blob/main/distribution/dsh/index.json)核对来源。Git 版本固定到本项目完整提交。npm 版本使用官方注册表的 `dsh-aura-translation` 精确版本，请保留可选依赖。确认后安装并启用，按宿主提示重载或重启。公开包附带 SHA256SUMS.txt 和 provenance.json。
4. Aura 打开「服务连接」后，仔细阅读计费提示，选择「允许账号翻译」并确认。「测试连接」仅查询模型目录。「保存并试译示例」会实际调用模型，可跳过。
5. 在「触发与显示」自行启用划词、复制或快捷键。托盘打开设置，双语窗口可直接输入。退出 Harness 或停用插件后，翻译停止。手动退出 Aura 后，可在 Harness 中重新启用插件。
6. 在 Harness 的插件管理中停用或卸载插件。卸载后保留本地用户数据。更换 Git 或 npm 来源时，如无法直接更新，可停用并卸载后从同一索引选择目标版本。重装后请核对计费授权和自动触发设置。

## 账号、数据和权限

- 显式允许后，插件通过宿主的 [LLM 服务](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/llm/llm/README.zh.md) 和[原生账号提供方](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/llm/llm-deepseek-account/README.zh.md) 调用 `deepseek-account / deepseek-flash`。只发一条待译文本和当前翻译指令，关闭思考，不提供工具。账号、模型或认证不可用时停止，不尝试 API Key、其他模型或其他网站。
- 原文、提示词和术语会发给 DeepSeek。根据 [Harness 用户协议](https://www.deepseek.com/harness/terms-of-use/)，官方模型使用开放平台预充值余额。示例、自动触发和重试可能产生费用，已发送请求即使中途取消也可能计费。请先检查允许自动读取的应用范围。可以在「服务连接」随时暂停新请求。
- 插件只用一次请求的独立内存 Session 记录模型输入，不读写聊天会话。Aura 的配置、方案和历史位于 `%APPDATA%\aura-translation-dsh`，诊断日志位于 `%LOCALAPPDATA%\aura-translation-dsh\logs`。历史默认仅保存手动翻译，可在「隐私与安全」关闭。远端服务另有数据处理规则。
- 导入已有 Aura 脱敏备份会保留语言、提示词和术语，所有导入方案统一使用账号 Flash，包括原本使用本机服务的方案。导入前会提示，新增应用规则默认停用。独立版原配置和凭据不变。
- 桌面组件继承宿主创建的私有标准输入和输出管道，不开放 HTTP 接口。只有插件在宿主内部调用模型。组件随插件更新，不写独立开机启动项。进程按需使用 Windows 选区、剪贴板、热键、通知和托盘权限。停用插件会取消进行中的请求并关闭组件。

## 本机构建

仓库根目录需要已安装的前端依赖、PowerShell 7、Windows Rust MSVC 工具链、Node.js 和 npm。运行以下开发命令。

```powershell
pwsh -File scripts/dsh/build.ps1
node scripts/dsh/market.mjs "<上一步输出的 local-... 目录>"
```

默认构建本机架构，`-Architecture both` 可在已有两个 MSVC 目标的环境生成双架构包。只复制源码目录缺少原生程序，不能作为插件安装。构建脚本生成带 `-dev.0` 后缀的私有包，内含 `native/win32-<arch>/aura-dsh.exe`。使用单独的 `dsh-companion` Cargo 特性，普通桌面构建不提供此通道。开发脚本不制作安装器、不签名、不发布。

要试用按架构安装，可复用同一可信构建的双架构目录。输出目录请使用新路径。

```powershell
node scripts/dsh/package.mjs split-dev artifacts/dsh/split-local "<双架构目录>/package"
node scripts/dsh/market.mjs artifacts/dsh/split-local
```

在「发现」只选择 `dsh-aura-translation`。安装器根据 Harness 进程架构选择同版本的 `dsh-aura-translation-win32-x64` 或 `dsh-aura-translation-win32-arm64`。请允许可选依赖。启动时若组件缺失、版本或校验不符，请停用并从可信来源重新安装。插件不会联网补装或改用全局程序。

开发包仅用于本机验证。在「发现」中将上一节的公开地址换成本机预览地址，安装完成后可关闭预览并移除临时索引。预览服务只在本机提供该包、索引和 npm 元数据，不参与翻译。

## 验证与公开分发

- `node --test scripts/dsh/host.test.mjs` 覆盖私有协议、并发、取消和脱敏。
- 对拆分包使用下方命令并追加 `--smoke`。在没有 Aura 插件用户数据的 Windows 测试机上关闭独立版后运行。它将报告三个归档的请求字节，启用安装后的入口，等待设置页就绪并验证空闲时没有模型调用、停用后子进程正常退出。测试在两个全新的 `aura-translation-dsh` 路径临时创建目录联接以隔离配置和日志，已有同名目录时拒绝运行。
- 在仓库根目录将 `ELECTRON_RUN_AS_NODE` 临时设为 `1`，使用已安装的 `DeepSeek Harness.exe --expose-internals scripts/dsh/check-runtime.mjs <local-... 目录> --install`。该检查使用宿主自带的市场校验器、Session、流组装器和模拟模型。可选的 `--install` 仅将市场目标安装到开发包旁新建的隔离 profile。完成后恢复原环境变量。
- 双架构程序由项目的 [DSH 工作流](https://github.com/MapleAllen/Aura-Translation/actions/workflows/dsh.yml) 从主分支构建。未签名预览包独立于 Windows 安装包和更新通道。参见[发布手册](https://github.com/MapleAllen/Aura-Translation/blob/main/docs/dsh-distribution.md)。
