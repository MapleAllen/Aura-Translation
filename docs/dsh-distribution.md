# DSH 未签名预览版分发

[安装插件](../plugins/dsh-aura-translation/README.md) · [查看公开索引](https://raw.githubusercontent.com/MapleAllen/Aura-Translation/main/distribution/dsh/index.json) · [Windows 独立版发布](../RELEASING.md)

仓库只长期维护 `main`。插件和 Windows 独立版共享[翻译与界面代码](architecture.md)，各自管理版本和发布。DSH 用户只需添加一次索引源。每个版本都使用完整 Git 提交安装，索引更新不会改变旧版本指向的内容。

| 位置 | 用途 |
| --- | --- |
| `main` 的 `plugins/dsh-aura-translation/` | 插件源码、版本、宿主兼容范围与安装说明。 |
| `main` 的 `distribution/dsh/index.json` | 「发现」读取的公开索引。只通过独立 PR 追加版本。 |
| `dsh-aura-translation@<版本>` 标签 | 固定一份独立的 Git 包。根目录可直接安装，包含两个架构的 Windows 程序、校验清单和来源记录。 |
| `publish/dsh/<版本>` | 临时 PR 分支，从构建所用的 `main` 提交派生，仅修改索引。合并后自动删除。 |

新包的提交没有父提交，安装时无需拉取旧版本的程序。二进制文件不进入源码历史。仓库规则禁止移动或删除 `dsh-aura-translation@*` 标签。Windows 签名流程只接受受保护的 `v*` 标签。

## 从源码到可安装包

1. 在 `plugins/dsh-aura-translation/package.json` 设置递增的 `X.Y.Z-preview.N`，保留 `private: true`。核对中英文未签名提示、计费说明与 DSH 版本范围。无需修改桌面版版本号。
2. 通过 PR 审查并合并。插件的 `verify` 检查宿主协议、界面、原生适配和隔离的 Git 发布测试。PR 在临时 Windows 机器上使用真实 WebView2 运行 x64 调试组件，等设置页报告就绪后检查正常退出，跳过预览包生产。独立版仍执行自己的 Windows 检查。
3. 相关改动合入主分支后，[DSH plugin](https://github.com/MapleAllen/Aura-Translation/actions/workflows/dsh.yml) 在无签名密钥的 GitHub 托管 Windows 环境构建 x64 与 ARM64。原生组件须满足架构、产品版本、宿主标记、未签名和无游客试译要求。x64 在临时机器上检查 WebView2，启动发布构建并验证设置页就绪、空闲时无模型请求和停用后正常退出。仅当临时机器缺少运行时时，工作流会验证并执行微软签名的 WebView2 引导程序。ARM64 交叉构建，另需真机体验验证。
4. 组包作业将 SDK 放入插件根目录，写入 `provenance.json` 和 `SHA256SUMS.txt`。审核成功运行的 `dsh-unsigned-preview` 产物和源码提交。产物保留 14 天。若已过期，可从当前主分支手动运行同一构建工作流。
5. 维护者在 [Publish unsigned DSH preview](https://github.com/MapleAllen/Aura-Translation/actions/workflows/dsh-publish.yml) 选择 `main`，填写构建运行编号 `build_id`。默认 `check-only` 只核对构建来源。选择 `publish-unsigned-preview` 后，发布作业才取得 `contents: write`，使用 GitHub 自动提供的工作流令牌。
6. 发布作业核对来源仓库、工作流、当前 `main` 提交、产物内容和校验值。它不会执行产物中的代码。先创建临时索引分支，成功后才创建不可变的包标签。若远端拒绝标签，作业只会撤回仍指向本次提案的分支。既有版本、过期构建、未清理的索引分支和缺失的历史包标签都会阻止发布。
7. 打开运行摘要中的比较链接，以维护者身份提交指向 `main` 的 PR。只应有 `distribution/dsh/index.json` 一个文件变动。核对最新的 `source.commit`、包根目录下的 `provenance.json` 和 `SHA256SUMS.txt`。来源与本次审核的构建必须一致。
8. 等待 [DSH index](../.github/workflows/dsh-index.yml) 通过后合并。检查会核对新版本、源提交、标签、插件元数据和已有记录。合入时 `main` 仍应指向构建所用的源码提交。仅改索引会跳过两套 Windows 构建。合入后等待主分支索引检查通过，再用下方步骤验证公开安装。

如果索引提案过期或被拒绝，关闭 PR 并删除对应的临时分支。已创建的包标签不可复用。递增预览版本，经新的源码 PR 修复并重新构建。只有索引合入后，新版本才会出现在「发现」中。该流程不创建 GitHub Release，也不修改 Windows 更新通道。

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

索引由项目维护，用户需要手动添加，不代表 DSH 官方背书或内置推荐。Git 提交和校验值用于核对内容，不能证明 Windows 发布者身份。
