# DSH 未签名预览版分发

Windows 独立版与 DSH 插件使用同一份[翻译与界面代码](architecture.md)，版本、构建和分发入口独立。用户安装步骤见[插件说明](../plugins/dsh-aura-translation/README.md)。

| 位置 | 用途 |
| --- | --- |
| [main](https://github.com/MapleAllen/Aura-Translation/tree/main) | 经 PR 和 CI 合入的源码，包含独立版及插件，不提交编译产物。 |
| [dsh-packages](https://github.com/MapleAllen/Aura-Translation/tree/dsh-packages) | 根目录为完整的 Git 插件包。每个追加提交包含一版及其原生组件、校验清单和来源记录。 |
| [dsh-index](https://github.com/MapleAllen/Aura-Translation/tree/dsh-index) | 公开的 [index.json](https://raw.githubusercontent.com/MapleAllen/Aura-Translation/dsh-index/index.json) 和包来源说明。每个版本绑定完整包提交。 |

## 从源码到可安装包

1. 在 `plugins/dsh-aura-translation/package.json` 设置递增的 `X.Y.Z-preview.N`，保留 `private: true`。核对中英文未签名提示、计费说明与 DSH 版本范围。无需修改桌面版版本号。
2. 通过 PR 审查并合并。插件的 `verify` 检查宿主协议、界面、原生适配和隔离的 Git 发布测试。PR 在临时 Windows 机器上使用真实 WebView2 运行 x64 调试组件，等设置页报告就绪后检查正常退出，跳过预览包生产。独立版仍执行自己的 Windows 检查。
3. 相关改动合入主分支后，[DSH plugin](https://github.com/MapleAllen/Aura-Translation/actions/workflows/dsh.yml) 在无签名密钥的 GitHub 托管 Windows 环境构建 x64 与 ARM64。原生组件须满足架构、产品版本、宿主标记、未签名和无游客试译要求。x64 在临时机器上检查 WebView2，启动发布构建并验证设置页就绪、空闲时无模型请求和停用后正常退出。仅当临时机器缺少运行时时，工作流会验证并执行微软签名的 WebView2 引导程序。ARM64 交叉构建，另需真机体验验证。
4. 组包作业将 SDK 放入插件根目录，写入 `provenance.json` 和 `SHA256SUMS.txt`。审核成功运行的 `dsh-unsigned-preview` 产物和源码提交。产物保留 14 天。若已过期，可从当前主分支手动运行同一构建工作流。
5. 维护者在 [Publish unsigned DSH preview](https://github.com/MapleAllen/Aura-Translation/actions/workflows/dsh-publish.yml) 选择 `main` 并填写构建运行编号 `build_id`。默认 `check-only` 只检查来源。明确选择 `publish-unsigned-preview` 后，独立的发布作业才取得 `contents: write`，使用 GitHub 自动提供的工作流令牌，不需要 npm、SignPath 或 Windows 发布环境凭据。
6. 发布作业核对仓库、工作流、分支、运行状态、当前源码提交、包内文件清单和校验值。在不运行产物代码的前提下，以一次原子 Git 推送追加包与索引。拒绝过期源码、重复或倒退版本、分支不一致和非快进更新。仅有 `dsh-packages`、`dsh-index` 两个发布目标。

此流程不创建标签、GitHub Release、Windows 安装包、WinGet 或 Scoop 清单，不改动稳定更新通道。线上发现问题时停用有问题的插件，通过 PR 修复并递增预览版本。切勿覆盖已发布的提交或复用版本号。

## 验证公开安装入口

用已安装的 Windows Harness 桌面版在 Node 模式运行检查。将示例中的路径、包提交、源码提交与构建编号替换为对应的实际值。脚本要求 HTTPS 索引直接返回成功，使用 DSH 自带的校验器和安装命令，在新建的临时 profile 安装固定提交，再核对两个架构的文件和模型适配。测试使用模拟账号，不打开现有会话或发起实际翻译。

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
