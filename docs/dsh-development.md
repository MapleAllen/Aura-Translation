# 在 Windows 上开发 Aura 的 DSH 插件

[插件安装与使用](../plugins/dsh-aura-translation/README.md) · [宿主适配与代码结构](architecture.md) · [公开分发手册](dsh-distribution.md)

开发包仅用于本机验证。公开安装请查阅[自定义索引](../distribution/dsh/index.json)，索引与仓库里的[开发版本](../plugins/dsh-aura-translation/package.json)可能不同。

## 本机构建

准备 PowerShell 7、Windows Rust MSVC 工具链、Node.js 和 npm。在仓库根目录用 `npm ci` 安装依赖后运行以下命令。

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

在「发现 → 添加索引源」中使用脚本输出的本机预览地址。安装完成后可关闭预览并移除临时索引。预览服务只在本机提供该包、索引和 npm 元数据，不参与翻译。

## 验证与公开分发

- `node --test scripts/dsh/host.test.mjs` 覆盖私有协议、并发、取消和脱敏。
- 在仓库根目录将 `ELECTRON_RUN_AS_NODE` 临时设为 `1`，使用已安装的 `DeepSeek Harness.exe` 运行 `--expose-internals scripts/dsh/check-runtime.mjs <local-... 目录> --install`。该检查使用宿主自带的市场校验器、Session、流组装器和模拟模型。可选的 `--install` 仅将市场目标安装到开发包旁新建的隔离 profile。完成后恢复原环境变量。
- 要检查拆分包的启停行为，把目录改为上面的 `artifacts/dsh/split-local`，保留 `--install` 并追加 `--smoke`。在没有 Aura 插件用户数据的 Windows 测试机上退出独立版后运行。脚本会报告三个归档的请求字节，启用安装后的入口，等待设置页就绪，验证空闲时没有模型调用、停用后子进程正常退出。测试会在两个全新的 `aura-translation-dsh` 路径临时创建目录联接以隔离配置和日志，已有同名目录时拒绝运行。
- 双架构程序由项目的 [DSH 工作流](https://github.com/MapleAllen/Aura-Translation/actions/workflows/dsh.yml) 从主分支构建。未签名预览包独立于 Windows 安装包和更新通道。参见[发布手册](dsh-distribution.md)。
