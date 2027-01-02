# 在 Windows 上开发 Aura 的 DSH 插件

[插件安装与使用](../plugins/dsh-aura-translation/README.md) · [宿主适配与代码结构](architecture.md) · [公开分发手册](dsh-distribution.md)

开发包仅用于本机验证。公开安装请查阅[自定义索引](../distribution/dsh/index.json)，索引与仓库里的[开发版本](../plugins/dsh-aura-translation/package.json)可能不同。

## 账号与模型调用

插件通过宿主的 [LLM 服务](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/llm/llm/README.zh.md)和[账号提供方](https://github.com/deepseek-ai/deepseek-harness/blob/master/packages/llm/llm-deepseek-account/README.zh.md)调用 `deepseek-account / deepseek-flash`，关闭思考，不提供工具。每次翻译使用独立的内存会话，仅包含待译文本、当前指令和相关术语，不读写聊天记录。测试连接只查询模型目录。

桌面组件通过宿主提供的私有标准输入和输出管道通信，不开放 HTTP 接口。账号、模型或认证不可用时终止请求，不切换账号、模型或接口。协议与进程生命周期见[宿主适配说明](architecture.md#接入另一个宿主)。

## 直接试用 CI 的三个原始包

已有 `dsh-npm-preview` 产物时，可以跳过本机构建。准备 Windows、Node.js 24 和本仓库源码即可。使用系统自带的 `tar.exe` 读取 ZIP，不用解压、重新组包或登录 npm。

1. 从本仓库的 [DSH npm 工作流](https://github.com/MapleAllen/Aura-Translation/actions/workflows/dsh-npm.yml) 中选择已审核的 `prepare` 作业，下载 **dsh-npm-preview.zip**。保留原始 ZIP。不要选双架构 Git 包 `dsh-unsigned-preview`。
2. 从同一运行的上传步骤获取 GitHub 给出的 **ZIP SHA-256**。也可以用 `gh api repos/MapleAllen/Aura-Translation/actions/artifacts/<产物编号> --jq .digest` 查询。以可信的 GitHub 记录为准，不能用下载文件自算的摘要替代。
3. 在仓库根目录运行以下命令，替换两个示例值。

```powershell
$zip = "D:\Downloads\dsh-npm-preview.zip"
$digest = "sha256:<GitHub 给出的 64 位十六进制摘要>"
node scripts/dsh/market.mjs --artifact $zip $digest
```

把输出的本机地址添加到 Harness 的「插件 → 发现」，只安装 `dsh-aura-translation`。安装完成后移除临时索引，按 Ctrl+C 停止服务。若已有同名插件，优先用独立的测试 profile，避免切换现有安装来源。

预览服务仅监听 `127.0.0.1`。它校验 ZIP 和包内 `receipt.json` 记录的三个归档，使用归档自己的图标、文案、版本与依赖。即使当前源码已经前进，也不会重新生成或改写这三个包。摘要校验不能代替 Windows 发布者签名，预览版仍未签名。

如需在隔离环境检查同一个 ZIP 的下载量及启停，在下文的 `check-runtime.mjs` 后使用参数 `<新建测试目录> --artifact $zip $digest --install --smoke`。它与开发包共用同一次安装检查，无需再运行 `split-dev`。运行前请阅读下文对本机数据目录的限制。

## 本机构建

准备 PowerShell 7、Rustup、MSVC 和带 `rc.exe` 的 Windows SDK、Node.js 24 和 npm。`native/rust-toolchain.toml` 固定 Rust 1.99.1。源码从 `0.1.0-preview.5` 起构建 Rune 组件，公开索引中的旧版仍使用 WebView2。在仓库根目录用 `npm ci` 安装依赖后运行以下命令。

```powershell
pwsh -File scripts/dsh/build.ps1
node scripts/dsh/market.mjs "<上一步输出的 local-... 目录>"
```

默认构建本机架构，`-Architecture both` 可在已有两个 MSVC 目标的环境生成双架构包。只复制源码目录缺少原生程序，不能作为插件安装。构建脚本生成带 `-dev.0` 后缀的私有包，内含 `native/win32-<arch>/aura-dsh.exe`。`-PreviewNative` 供 CI 分架构构建 Release 组件。开发脚本不制作安装器、不签名、不发布。

两种构建均在 `native/` 执行 `cargo build --locked -p aura-desktop --no-default-features --features dsh-package`。Windows 文件版本跟随桌面源码，插件版本单独维护。`dsh-package` 包含 `dsh-companion`，只接受 SDK 的 `--aura-companion` 和 v2 握手，拒绝附加开发参数。插件使用 `%APPDATA%\aura-translation-dsh-rune`，首次启用时重新授权。不读取旧版 `aura-translation-dsh`、开发版 `aura-translation-dsh-native-dev` 或独立版的配置。

要试用按架构安装，可复用同一可信构建的双架构目录。输出目录请使用新路径。

```powershell
node scripts/dsh/package.mjs split-dev artifacts/dsh/split-local "<双架构目录>/package"
node scripts/dsh/market.mjs artifacts/dsh/split-local
```

在「发现」只选择 `dsh-aura-translation`。安装器根据 Harness 进程架构选择同版本的 `dsh-aura-translation-win32-x64` 或 `dsh-aura-translation-win32-arm64`。请允许可选依赖。启动时若组件缺失、版本或校验不符，请停用并从可信来源重新安装。插件不会联网补装或改用全局程序。

在「发现 → 添加索引源」中使用脚本输出的本机预览地址。安装完成后可关闭预览并移除临时索引。预览服务只在本机提供该包、索引和 npm 元数据，不参与翻译。

## 验证与公开分发

- `node --test scripts/dsh/*.test.mjs` 覆盖私有协议、并发、取消、脱敏、包完整性及本地模拟分发。`native/` 内执行 `cargo test --locked -p aura-desktop --no-default-features --features dsh-package --target x86_64-pc-windows-msvc` 可运行原生回归。
- 在仓库根目录将 `ELECTRON_RUN_AS_NODE` 临时设为 `1`，使用已安装的 `DeepSeek Harness.exe` 运行 `--expose-internals scripts/dsh/check-runtime.mjs <local-... 目录> --install`。该检查使用宿主自带的市场校验器、Session、流组装器和模拟模型。可选的 `--install` 仅将市场目标安装到开发包旁新建的隔离 profile。完成后恢复原环境变量。
- 在 `--install` 后追加 `--smoke` 可检查随包 Rune 组件的启停。要检查拆分包，请改用 `artifacts/dsh/split-local`，脚本还会报告三个归档的请求字节。仅限没有该预览版用户数据的 Windows 测试环境。测试在 Windows 已知的 Roaming 和 Local 目录独占创建 `aura-translation-dsh-rune`，任一路径已存在即停止。测试期间不要操作窗口。验证启动、首窗就绪、空闲时零模型请求、未加载 WebView2、停用后正常退出，再清理本次新建的默认配置、仅含一次 `STARTED` 事件的日志和空目录。其他日志或文件会使清理停止。
- 双架构程序由项目的 [DSH 工作流](https://github.com/MapleAllen/Aura-Translation/actions/workflows/dsh.yml) 从主分支构建。未签名预览包独立于 Windows 安装包和更新通道。参见[发布手册](dsh-distribution.md)。
