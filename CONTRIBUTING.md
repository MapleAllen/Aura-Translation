# 参与 Aura Translation 开发

欢迎提交问题、改进文档或贡献代码。独立版和 DSH 插件共用翻译逻辑与界面，各自发布。

## 反馈问题

在 [Issues](https://github.com/MapleAllen/Aura-Translation/issues) 搜索相关讨论。报告问题时，请注明使用的是独立版还是插件、Aura 版本、系统与架构。插件问题也请注明 Harness 版本。

提供最短复现步骤、预期结果和实际表现。请用示例文本替换私人内容，移除密钥和账号信息。安全漏洞请按 [SECURITY.md](SECURITY.md) 私下报告。

## 本地运行

从 `main` 创建短期分支。在仓库根目录使用 Node.js 24 和 npm 执行 `npm ci`。共享运行库支持 Rust 1.95.0（Edition 2021），Windows 原生工作区固定 Rust 1.99.1（Edition 2024）。两个工作区各自维护 `Cargo.lock`，请使用 `--locked`。目录职责见[架构说明](docs/architecture.md)。

### Windows 原生开发版

准备 PowerShell 7.2 或更高版本、rustup、MSVC 和带 `rc.exe` 的 Windows SDK。Rune 使用 CPU 渲染，无需 WebView2。以下命令在 Windows x64 上运行：

```powershell
rustup toolchain install 1.99.1 --profile minimal --component rustfmt,clippy
./native/scripts/stage4.ps1 -Step Manual
```

- `-Step Manual` 打开五页示例，数据只在内存中。`-Step Input` 使用本机模拟服务试用手动输入和译文浮窗。`-Step Capture` 将示例窗口截图保存到 `artifacts/rune-stage4/`。
- `-Step Manage` 使用 `%APPDATA%\aura-translation-native-dev`，保存开发设置，不监听桌面。测试划词前，请先从托盘退出其他 Aura 或停用插件，按[开发版验证说明](docs/rune-migration.md#stage-2-开发版验证)操作。
- 独立发行版会访问真实配置和系统凭据。日常开发请在上述入口使用模拟密钥与示例文本。DSH 需要宿主握手，请按 [DSH 开发指南](docs/dsh-development.md#本机构建)构建并加载本地包。

### macOS、Linux 和旧界面

准备 Rust stable 和 [Tauri 2 系统依赖](https://v2.tauri.app/start/prerequisites/)，运行 `npm run tauri dev`。在 Windows 上复查旧版时需要 WebView2，请使用隔离的 Windows 用户环境，避免接触真实配置和凭据。

更新 README 展示图时，准备 Chrome、Noto Sans SC 和可访问 Google Fonts 的网络。运行 `node scripts/readme-visuals/render-cdp.mjs` 在 `artifacts/readme-visuals/` 预览，确认后加 `--write` 更新 `docs/images/`。

## 验证改动

日常开发按改动选择相关检查。修复缺陷时，尽量用能复现问题的用例覆盖它。

| 改动范围 | 可选检查 |
| --- | --- |
| 翻译规则 | `cargo test --locked --manifest-path src-tauri/Cargo.toml -p aura-core` |
| Windows 独立版 | `./native/scripts/check.ps1 -Product Standalone` |
| Rune 插件 | `./native/scripts/check.ps1 -Product DSH` |
| Windows 活动请求与托盘资源 | [回环服务基准、浮窗和计数器](docs/rune-migration.md#性能判定) |
| macOS、Linux 适配 | 在目标系统执行 `cargo check --locked --workspace --lib --bins --manifest-path src-tauri/Cargo.toml`，依赖见[跨平台检查](.github/workflows/desktop-platforms.yml) |
| Svelte 界面与方案 | `npm test -- ui/lib/translationCore.test.ts ui/lib/dashboard.test.ts` |
| DSH 宿主协议 | `node --test scripts/dsh/host.test.mjs` |
| DSH 打包与索引 | `node --test scripts/dsh/package.test.mjs` |
| README | 检查中英文链接、标题锚点及桌面和窄屏图片。保留签名政策下载入口和插件索引地址。 |

在 Windows x64 上，从仓库根目录执行以下检查。独立版凭据与宿主传输互斥，须分别启用。`check.ps1` 与 CI 共用，先检查原生工作区格式，再分别对两种产品的开发版和发行版运行 Clippy 和测试。

```powershell
npm run version:check
node --test scripts/*.test.mjs scripts/dsh/*.test.mjs
npm run check
npm test
npm run build
node scripts/check-trial-bundle.mjs
cargo fmt --all --check --manifest-path src-tauri/Cargo.toml
cargo clippy --locked --workspace --all-targets --features guest-trial --manifest-path src-tauri/Cargo.toml -- -D warnings
cargo clippy --locked --workspace --all-targets --no-default-features --features dsh-companion --manifest-path src-tauri/Cargo.toml -- -D warnings
cargo clippy --locked -p aura-runtime --all-targets --features native-updates --manifest-path src-tauri/Cargo.toml -- -D warnings
cargo clippy --locked -p aura-runtime --all-targets --features dsh --manifest-path src-tauri/Cargo.toml -- -D warnings
cargo test --locked --workspace --lib --manifest-path src-tauri/Cargo.toml
cargo test --locked --lib --features guest-trial --manifest-path src-tauri/Cargo.toml guest_
cargo test --locked -p aura-runtime --features native-updates --manifest-path src-tauri/Cargo.toml
cargo test --locked -p aura-runtime --features dsh --manifest-path src-tauri/Cargo.toml
./native/scripts/check.ps1
```

## 构建 Windows 测试包

需要本地 x64 安装包时，请使用 PowerShell 7.2 或更高版本，在没有签名凭据的环境中运行以下脚本。

```powershell
./scripts/build-windows.ps1 -Target x86_64-pc-windows-msvc
```

未签名安装包输出到 `artifacts/windows/x86_64-pc-windows-msvc/release/bundle/nsis/`，不包含游客在线试译。安装和升级测试请使用隔离环境。双架构构建、签名和正式发布见 [Windows 发布手册](RELEASING.md)。插件单独遵循 [DSH 分发流程](docs/dsh-distribution.md)。

## 提交 Pull Request

向 `main` 提交 PR，说明解决的问题、验证结果和仍未覆盖的场景。界面变更可附上脱敏截图。涉及插件或安装包时，请区分实际运行、交叉编译和模拟账号验证。构建产物和本地验收材料放入 `artifacts/`，不要提交。通过评审和对应 CI 后合并。
