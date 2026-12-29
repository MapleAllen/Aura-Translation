# 参与 Aura Translation 开发

欢迎提交问题、改进文档或贡献代码。独立版和 DSH 插件共用翻译逻辑与界面，各自发布。

## 反馈问题

在 [Issues](https://github.com/MapleAllen/Aura-Translation/issues) 搜索相关讨论。报告问题时，请注明使用的是独立版还是插件、Aura 版本、系统与架构。插件问题也请注明 Harness 版本。

提供最短复现步骤、预期结果和实际表现。请用示例文本替换私人内容，移除密钥和账号信息。安全漏洞请按 [SECURITY.md](SECURITY.md) 私下报告。

## 本地运行

准备 Node.js 24、npm、Rust stable 和 [Tauri 2 系统依赖](https://v2.tauri.app/start/prerequisites/)。在 Windows 上使用 MSVC 工具链和 WebView2。进入仓库根目录，退出正在运行的 Aura 或停用 DSH 插件，再启动独立版。

```sh
npm ci
npm run tauri dev
```

- 修改翻译规则或界面前，可查阅[目录结构和平台支持](docs/architecture.md)及[开发版使用与排障指南](docs/windows-guide.md)。
- 开发插件请按 [DSH 开发指南](docs/dsh-development.md)构建并加载本地插件包。
- 更新 README 展示图时，准备 Chrome、Noto Sans SC 和可访问 Google Fonts 的网络。运行 `node scripts/readme-visuals/render-cdp.mjs` 在 `artifacts/readme-visuals/` 预览，确认后加 `--write` 更新 `docs/images/`。

## 验证改动

日常开发按改动选择相关检查。修复缺陷时，尽量用能复现问题的用例覆盖它。

| 改动范围 | 可选检查 |
| --- | --- |
| 翻译规则 | `cargo test --locked --manifest-path src-tauri/Cargo.toml -p aura-core` |
| 界面与方案 | `npm test -- ui/lib/translationCore.test.ts ui/lib/dashboard.test.ts` |
| DSH 宿主协议 | `node --test scripts/dsh/host.test.mjs` |
| DSH 打包与索引 | `node --test scripts/dsh/package.test.mjs` |
| README | 检查中英文链接、标题锚点及桌面和窄屏图片。保留签名政策下载入口和插件索引地址。 |

需要完整检查时，在仓库根目录执行以下命令。

```powershell
npm run version:check
node --test scripts/*.test.mjs scripts/dsh/*.test.mjs
npm run check
npm test
npm run build
cargo clippy --locked --all-targets --all-features --manifest-path src-tauri/Cargo.toml -- -D warnings
cargo test --locked --lib --manifest-path src-tauri/Cargo.toml
```

## 构建 Windows 测试包

需要本地 x64 安装包时，请使用 PowerShell 7.2 或更高版本，在没有签名凭据的环境中运行以下脚本。

```powershell
./scripts/build-windows.ps1 -Target x86_64-pc-windows-msvc
```

生成的测试包未签名，默认不包含游客在线试译。双架构构建、签名和正式发布见 [Windows 发布手册](RELEASING.md)。插件单独遵循 [DSH 分发流程](docs/dsh-distribution.md)。

## 提交 Pull Request

从 `main` 创建短期分支，向 `main` 提交 PR。说明解决的问题、验证结果和仍未覆盖的场景。界面变更可附上脱敏截图。涉及插件或安装包时，请区分实际运行、交叉编译和模拟账号验证。
