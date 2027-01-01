# DSH 未签名预览版分发

[安装插件](../plugins/dsh-aura-translation/README.md) · [查看公开索引](https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/distribution/dsh/index.json) · [Windows 独立版发布](../RELEASING.md)

仓库只长期维护 `main`。插件和 Windows 独立版共享[翻译与界面代码](architecture.md)，各自管理版本和发布。DSH 用户只需添加一次索引源。Git 版本固定到完整提交，npm 版本固定到精确版本和官方注册表。两种发布流程互斥，同一版本只能选一种。新增源码、合入 PR 或生成构建产物均不会更改用户的安装来源。

| 位置 | 用途 |
| --- | --- |
| `main` 的 `plugins/dsh-aura-translation/` | 插件源码、版本、宿主兼容范围与安装说明。 |
| `main` 的 `distribution/dsh/index.json` | 「发现」读取的公开索引。只通过独立 PR 追加版本。 |
| `dsh-aura-translation@<版本>` 标签 | 固定一份独立的 Git 包。根目录可直接安装，包含两个架构的 Windows 程序、校验清单和来源记录。 |
| `dsh-aura-translation` 及两个 `-win32-<arch>` 平台包 | npm 来源。只展示主包。按宿主进程架构安装，组件版本、PE 架构、SHA-256 必须匹配。 |
| `publish/dsh/<版本>` | 临时 PR 分支，从构建所用的 `main` 提交派生，仅修改索引。合并后自动删除。 |

新包的提交没有父提交，安装时无需拉取旧版本的程序。二进制文件不进入源码历史。仓库规则禁止移动或删除 `dsh-aura-translation@*` 标签。Windows 签名流程只接受受保护的 `v*` 标签。

## 通用构建与 Git 预览发布

1. 在 `plugins/dsh-aura-translation/package.json` 设置递增的 `X.Y.Z-preview.N`，保留 `private: true`。核对中英文未签名提示、计费说明与 DSH 版本范围。无需修改桌面版版本号。
2. 通过 PR 审查并合并。插件的 `verify` 检查宿主协议、共享运行库、Rune 管理中心、浮窗和隔离的 Git 发布测试。PR 在临时 Windows 机器上启动 x64 调试组件，核对握手和首窗就绪信号后检查正常退出，跳过预览包生产。独立版仍执行自己的 Windows 检查。
3. 相关改动合入主分支后，[DSH plugin](https://github.com/MapleAllen/Aura-Translation/actions/workflows/dsh.yml) 在无签名密钥的 GitHub 托管 Windows 环境构建 x64 与 ARM64。原生组件须满足架构、产品版本、Rune 和宿主标记、未签名和无游客试译要求。x64 运行发布构建，验证管理中心就绪、进程未加载 WebView2、空闲时无模型请求和停用后正常退出。ARM64 交叉构建，另需真机体验验证。
4. 组包作业将 SDK 放入插件根目录，写入 `provenance.json` 和 `SHA256SUMS.txt`。审核成功运行的 `dsh-unsigned-preview` 产物和源码提交。产物保留 14 天。若已过期，可从当前主分支手动运行同一构建工作流。
5. **以下步骤仅适用于 Git。** 选择 npm 时直接转到[按架构发布](#按架构发布)。Git 发布时，维护者在 [Publish unsigned DSH preview](https://github.com/MapleAllen/Aura-Translation/actions/workflows/dsh-publish.yml) 选择 `main`，填写构建运行编号 `build_id`。默认 `check-only` 只核对构建来源。选择 `publish-unsigned-preview` 后，发布作业才取得 `contents: write`，使用 GitHub 自动提供的工作流令牌。
6. 发布作业核对来源仓库、工作流、当前 `main` 提交、产物内容和校验值。它不会执行产物中的代码。先创建临时索引分支，成功后才创建不可变的包标签。若远端拒绝标签，作业只会撤回仍指向本次提案的分支。既有版本、过期构建、未清理的索引分支和缺失的历史包标签都会阻止发布。
7. 打开运行摘要中的比较链接，以维护者身份提交指向 `main` 的 PR。只应有 `distribution/dsh/index.json` 一个文件变动。核对最新的 `source.commit`、包根目录下的 `provenance.json` 和 `SHA256SUMS.txt`。来源与本次审核的构建必须一致。
8. 等待 [DSH index](../.github/workflows/dsh-index.yml) 通过后合并。检查会核对新版本、源提交、标签、插件元数据和已有记录。合入时 `main` 仍应指向构建所用的源码提交。仅改索引会跳过两套 Windows 构建。合入后等待主分支索引检查通过，再用下方步骤验证公开安装。

如果索引提案过期或被拒绝，关闭 PR 并删除对应的临时分支。已创建的包标签不可复用。递增预览版本，经新的源码 PR 修复并重新构建。只有索引合入后，新版本才会出现在「发现」中。该流程不创建 GitHub Release，也不修改 Windows 更新通道。

## 按架构发布

### 首次准备

1. 确认维护者有权发布 `dsh-aura-translation-win32-x64`、`dsh-aura-translation-win32-arm64` 和 `dsh-aura-translation`。包名查询返回 404 不能证明归属或保证可注册。仓库中的源清单保持私有，禁止从源码目录直接发布。
2. 从 [DSH npm 工作流](https://github.com/MapleAllen/Aura-Translation/actions/workflows/dsh-npm.yml) 选择 `main`，填入第 4 步的构建编号，保留默认 `check-only`。它检查当前提交和构建来源，复用两份原生文件，校验三个归档的内容清单，生成 `dsh-npm-preview` 产物。核对 `receipt.json` 中的源码、运行编号和三份 SHA-512，确认组件包各含一份程序，主包不含程序。此操作没有发布权限。
   如需在发布前试用，直接将该次运行的 ZIP 与 GitHub 记录的摘要交给[本机预览服务](dsh-development.md#直接试用-ci-的三个原始包)。不必重编译、另造开发包或更改公开索引。
3. 按 [npm Trusted Publishing](https://docs.npmjs.com/trusted-publishers/) 为三个包分别配置 GitHub Actions，仓库为 `MapleAllen/Aura-Translation`，工作流文件名为 `dsh-npm.yml`，环境为 `npm-preview`，允许直接发布。建议为该 GitHub 环境配置人工审批并限制到 `main`。不向构建或发布作业提供长期令牌、桌面签名凭据。
4. 若新包还不能绑定可信发布者，先取得公开发布授权，由维护者在交互式 npm 会话使用检查过的归档完成首次发布。对每个包执行 `npm publish <归档.tgz> --ignore-scripts --registry https://registry.npmjs.org/ --access public --tag preview`。先两个平台包，确认精确版本及归档内容都能回读，再发主包。不要将登录信息写入仓库。回到步骤 3 配置后续发布。手动首次发布不具备 Actions OIDC 来源证明。

### 发布和切换

1. **仅在明确授权后**使用同一构建编号，选择 `publish-npm-preview`。准备作业重新核对输入。发布作业只获得 npm 所需的 OIDC 权限，并按准备作业输出的产物编号和摘要取包。使用 `preview` 分发标签，不主动将预览提升为 `latest`。每个版本从 npm 回读清单和归档，核对来源、依赖和完整性。两个平台包都可用后才发布主包。
2. 已存在且内容相同的包会跳过。部分完成时，使用相同提交和构建编号重试。遇到冲突、他人占名、来源不明或版本被撤回时停止，解决名称归属并整体升版。不要把等待注册表同步误判为可以覆盖发布。
3. 只有最后的索引提案作业获得 Git 写权限。打开摘要中的比较链接，提交仅改 `distribution/dsh/index.json` 的 PR。新条目使用 npm 官方注册表，`aura` 字段保留构建编号、源码提交和三个归档的摘要供审查。对照准备作业输出，等待索引 CI 验证后合并。DSH 按版本安装，宿主不代替项目校验自定义记录。
4. 保留旧 Git 条目及不可变标签。跨来源升级未得到实测保证，已有用户可先停用，再卸载插件并从同一索引选择目标版本。保留配置和历史，重新核对计费授权。异常时停止推荐新版，在版本选择器中重装已知可用且兼容的 Git 版本，或发布更高的修复版。关闭 PR 无法撤回已公开的 npm 包。

公开 npm 分发、项目索引更新和第三方收录各有单独的审核步骤。DSH Open 已固定 Git 包提交。项目索引合入且公开安装验证通过后，按[市场更新说明](dsh-market.md#从-webview2-切换到-rune)在原收录申请中请求复核。项目索引更新不会自动切换社区市场的来源。

## 验证公开安装入口

在制作该包的源码提交或仅新增对应索引的合并提交上，用已安装的 Windows Harness 桌面版在 Node 模式运行检查。将示例中的路径、包提交、源码提交与构建编号替换为对应的实际值。脚本要求 HTTPS 索引直接返回成功，使用 DSH 自带的校验器和安装命令，在新建的临时 profile 安装固定提交，再核对两个架构的文件和模型适配。测试使用模拟账号，不打开现有会话或发起实际翻译。

```powershell
$before = $env:ELECTRON_RUN_AS_NODE
try {
    $env:ELECTRON_RUN_AS_NODE = "1"
    & "<DSH 目录>/DeepSeek Harness.exe" --expose-internals scripts/dsh/check-runtime.mjs artifacts/dsh/public-check --public <包提交> <源码提交> <构建编号>
    if ($LASTEXITCODE) { throw "DSH verification failed" }
} finally {
    $env:ELECTRON_RUN_AS_NODE = $before
}
```

如需在同一次安装中检查桌面组件，请在 `--public <包提交> <源码提交> <构建编号>` 后追加 `--smoke`。仅在退出 Aura 且没有插件用户数据的 [Windows 测试环境](dsh-development.md#验证与公开分发)中使用。脚本核对安装内容后启动匹配架构的未签名程序，等待 Rune 管理中心就绪，再停用并检查退出状态。账号和模型响应由测试替身提供。

**返回旧版。** 先停用 Rune 插件。若需要恢复已发布的 `0.1.0-preview.4`，在有 WebView2 的环境中通过相同索引选择旧版本，核对固定包提交 `f10c9ac7983effd5849d8bbffe1a00758d732d5c`。旧版继续使用 `aura-translation-dsh`，请先核对旧授权和触发设置。两个版本的数据分开保留，不要互相覆盖配置。

索引由项目维护，用户需要手动添加，不代表 DSH 官方背书或内置推荐。Git 提交和校验值用于核对内容，不能证明 Windows 发布者身份。

最新版本为 npm 来源时，将上方参数 `--public <包提交> <源码提交> <构建编号>` 换成 `--public-npm <源码提交> <构建编号>`。验证器检查主包内容和本机平台包。冷安装下载量在本地三包预览中独立测量，公网上的缓存命中不计为节省。
