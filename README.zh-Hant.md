# TranscodePilot

PilotFoundry 出品的 macOS 本機全功能媒體轉換工具。版本 **0.2.0-dev**（Rust 核心 + CLI + Tauri v2 桌面端開發預覽）。

[English](README.md) · [简体中文](README.zh-Hans.md) · [日本語](README.ja.md)

## 支援的轉換與工具

- **影片**：MP4 (H.264)、HEVC (H.265 `hvc1`)、WebM (VP9)、MKV、Apple ProRes 422；優先偵測 Apple VideoToolbox / AudioToolbox 硬體加速，不可用時自動回退軟體編碼。
- **動圖**：調色盤最佳化 Animated GIF 與 Animated WebP。
- **音訊**：MP3、M4A (AAC)、FLAC、WAV（支援從影片擷取音軌）。
- **圖片與靜態 SVG**：PNG、JPEG、WebP、HEIC、AVIF，以及經安全驗證的靜態自包含 SVG → 圖片/PDF（`rsvg-convert`，96 dpi 單位與 16,384 px / 40 MP 限制）。
- **PDF**：多圖合成 PDF、PDF 合併、PDF 轉 PNG/JPEG（macOS CoreGraphics）。
- **佇列與編輯**：依媒體類型自動分組、並行佇列（預設 4）、智慧無損 Remux (`Copy`)、4 檔品質 + Custom、目標檔案大小位元率反推、解析度限幅/旋轉/翻轉/音量/裁切/剪輯、同組拼接 (Stitch)、外掛字幕自動偵測（`[lang]`/`.lang`）與軟封裝/燒錄、TOML 自訂 FFmpeg 預設集。
- **工具模組 (Tools)**：MP4 Web 最佳化 (`faststart`)、音訊+圖片合成影片、影片擷取影格、無損單軌匯出、一對多預設集並行轉換、本機中繼資料編輯 (`lofty`)。
- **四語介面**：繁體中文、简体中文、日本語、English。

## 建置與執行

需要 macOS（目前僅於 Apple Silicon 驗證）、Rust 1.88+、Bun 與本機轉換引擎：

```sh
brew install ffmpeg librsvg
make doctor
make check
make build
make dev
```

## 邊界與授權

檔案只在本機處理，無遙測或外網請求；介面中來源檔案維持唯讀，既有輸出預設附加 `-1`、`-2` 而不覆寫。SVG 安全驗證會拒絕腳本、動畫、`foreignObject`、XML 實體與外部資源（但並非通用轉譯沙箱）。

專案原始碼採用 **MIT** 授權；外部 `ffmpeg`/`librsvg` 由使用者自行安裝，編譯期 Rust/Tauri 依賴授權聲明見 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

更多：[產品原則](docs/CORE.md) · [變更紀錄](CHANGELOG.md) · [貢獻](CONTRIBUTING.md) · [安全](SECURITY.md)
