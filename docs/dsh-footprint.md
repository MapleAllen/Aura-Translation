# Aura 桌面翻译的体积与待机内存

本页记录 [Git 预览版 `0.1.0-preview.2`](https://github.com/MapleAllen/Aura-Translation/tree/ac2cfbb673fe14f6d5c1bfb79d69e1359bf44604) 在 2026 年 12 月 26 日的一次测量。仅适用于该版本。下文 1 MB 等于 1,000,000 字节。

## 一个压缩包，两种 Windows 架构

| 测量对象 | 大小 |
| --- | ---: |
| GitHub `tar.gz` 压缩包 | 8.13 MB |
| 解压后的全部 15 个文件 | 21.89 MB |

测量使用 [GitHub 固定提交压缩包](https://codeload.github.com/MapleAllen/Aura-Translation/tar.gz/ac2cfbb673fe14f6d5c1bfb79d69e1359bf44604)。响应正文为 8,133,672 字节，归档中所有普通文件的长度合计 21,891,827 字节。DSH 通过 Git 安装时的传输量和磁盘占用还会受缓存、依赖和文件系统影响。

包内有 x64 和 ARM64 两份 Rust 桌面程序，插件只启动与 Harness 进程架构匹配的一份。界面使用系统 WebView2。上表不含宿主、系统运行时、缓存或用户数据。

## 收起设置窗口后

在 Windows 11 x64 上启动插件，确认设置页已加载后关闭窗口，让组件留在托盘。一次运行中，从第 10 秒起每隔 5 秒读取一次 Windows 进程计数器 `WorkingSetPrivate`，共取 5 个样本。每次先按进程树汇总，再计算各列的中位数。

| 采样范围 | 中位数 | 最小值至最大值 |
| --- | ---: | ---: |
| Rust 主进程 `aura-dsh.exe` | 8.31 MB | 8.30–8.31 MB |
| 6 个 WebView2 子进程 | 85.18 MB | 85.12–86.19 MB |
| **桌面组件合计** | **93.50 MB** | **93.42–94.50 MB** |

本次使用 DSH `0.3.0-rc.5` 的桌面运行时、隔离的应用数据目录和模拟账号。插件入口实际启动了随包的 x64 程序和 WebView2 界面。采样期间没有查询模型目录或调用模型。停用插件后主进程正常退出，观测到的子进程也全部退出。

私有工作集反映采样时各进程独占的驻留内存，不含共享内存和 Harness 宿主。以上读数不代表翻译时的峰值或 ARM64 设备的表现。运行时版本、系统内存压力和打开的窗口都会影响结果。

[返回插件安装说明](../plugins/dsh-aura-translation/README.md) · [查看构建记录](https://github.com/MapleAllen/Aura-Translation/actions/runs/51705484465)
