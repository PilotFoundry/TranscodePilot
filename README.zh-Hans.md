# TranscodePilot

PilotFoundry 出品的 macOS 本地全能媒体转换工具。版本 **0.2.0-dev**（Rust 核心 + CLI + Tauri v2 桌面端开发预览）。

[English](README.md) · [繁體中文](README.zh-Hant.md) · [日本語](README.ja.md)

## 支持的转换与工具

- **视频**：MP4 (H.264)、HEVC (H.265 `hvc1`)、WebM (VP9)、MKV、Apple ProRes 422；优先探测 Apple VideoToolbox / AudioToolbox 硬件加速，不可用时自动回退软件编码。
- **动图**：调色板优化 Animated GIF 与 Animated WebP。
- **音频**：MP3、M4A (AAC)、FLAC、WAV（支持直接从视频提取音轨）。
- **图片与静态 SVG**：PNG、JPEG、WebP、HEIC、AVIF，以及经安全校验的静态自包含 SVG → 图片/PDF（`rsvg-convert`，96 dpi 单位与 16,384 px / 40 MP 限制）。
- **PDF**：多图合 PDF、PDF 合并、PDF 转 PNG/JPEG（macOS CoreGraphics）。
- **队列与编辑**：按媒体类型自动分组、并发队列（默认 4）、智能无损 Remux (`Copy`)、4 档质量 + Custom、目标文件大小码率反推、分辨率限幅/旋转/翻转/音量/裁剪/剪辑、同组拼接 (Stitch)、外挂字幕自动发现（`[lang]`/`.lang`）与软封/烧录、TOML 自定义 FFmpeg 预设。
- **工具模块 (Tools)**：MP4 Web 优化 (`faststart`)、音频+图片合成视频、视频抽帧导出、无损单轨提取、一对多预设并发转换、本地元数据编辑 (`lofty`)。
- **四语界面**：简体中文、繁體中文、日本語、English。

## 构建与运行

需要 macOS（当前仅在 Apple Silicon 验证）、Rust 1.88+、Bun 及本地转换引擎：

```sh
brew install ffmpeg librsvg
make doctor
make check
make build
make dev   # 启动 Tauri v2 开发窗口
```

## 边界与许可

文件仅在本机处理，无遥测或外网请求；界面中源文件保持只读，已有输出默认追加 `-1`、`-2` 而不覆盖。SVG 安全校验会拒绝脚本、动画、`foreignObject`、XML 实体与外部资源（但并非通用渲染沙箱）。

项目源码采用 **MIT** 协议；外部 `ffmpeg`/`librsvg` 由用户自行安装，编译期 Rust/Tauri 依赖许可详情见 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

更多：[产品原则](docs/CORE.md) · [更新日志](CHANGELOG.md) · [贡献](CONTRIBUTING.md) · [安全](SECURITY.md)
