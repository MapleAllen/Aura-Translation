# 桌面端与插件共用一套源码

仓库根目录是 npm 工作区，`src-tauri` 是 Cargo 工作区。桌面应用仍使用根目录的 `package.json`、`ui/` 和 `src-tauri/`。Windows 版本校验、安装器暂存与签名复用现有的锁文件和 `src-tauri/target` 路径。

| 位置 | 责任 |
| --- | --- |
| `src-tauri/crates/aura-core` | 根据文本选择目标语言，检查语言对和术语冲突，生成翻译与词典指令。只使用 Rust 标准库。 |
| `packages/translation-core` | 语言列表和标签、语言比较、编辑术语库时的即时校验。只返回数据和错误类别。 |
| `src-tauri/src` | Windows 窗口、取词、触发、持久化、权限、请求与取消。所有翻译路径都由这里执行最终校验。 |
| `ui/` | Svelte 界面、交互、本地化和 Tauri 调用。 |
| `plugins/` | 各宿主的插件入口、元数据和模型适配。插件版本独立于桌面版本。 |

共享库不能依赖 Tauri、Svelte、宿主账号或网络服务。编辑器要求逐行填写术语，原生层继续接受旧配置中没有分隔符的备注。原文只作为独立消息传递，提示词由指令和用户选定的术语组成。

## 修改与验证

在仓库根目录执行 `npm ci` 建立本地包链接。修改共享规则时可单独运行以下检查。

```powershell
cargo test --locked --manifest-path src-tauri/Cargo.toml -p aura-core
npm test -- ui/lib/translationCore.test.ts ui/lib/dashboard.test.ts
```

添加 Rust 工作区成员时，同步维护 `scripts/windows-signing.ps1` 的临时打包目录清单，确保 Cargo 能发现每个成员的清单和入口文件。仅在发布流程中制作安装器。
