# TranscodePilot

PilotFoundry 出品的 macOS 本機全功能媒體轉換工具。版本 **0.2.0-dev**（Rust 核心 + CLI + Tauri v2 桌面端開發預覽）；歷史 `v0.1.0` Swift 版本保留於 [`v0.1.0`](https://github.com/PilotFoundry/TranscodePilot/releases/tag/v0.1.0) 標籤與 Releases。

[English](README.md) · [简体中文](README.zh-Hans.md) · [日本語](README.ja.md)

![TranscodePilot v0.2 desktop workbench](docs/images/light-valid.png)

## 支援的轉換與工具

- **影片**：MP4 (H.264)、HEVC (H.265 `hvc1`)、WebM (VP9)、MKV、Apple ProRes 422；優先偵測 Apple VideoToolbox / AudioToolbox 硬體加速，不可用時自動回退軟體編碼。
- **動圖**：調色盤最佳化 Animated GIF 與 Animated WebP（本機 FFmpeg 缺少 `libwebp` 時自動回退純 Rust RIFF 封裝）。
- **音訊**：MP3、M4A (AAC)、FLAC、WAV（支援從影片擷取音軌）。
- **圖片與靜態 SVG**：PNG、JPEG、WebP、HEIC、AVIF（自動矯正 EXIF 方向，內建 80 MP 輸入 / 40 MP 輸出記憶體護欄），以及經安全驗證的靜態自包含 SVG → 圖片/PDF（`rsvg-convert`，96 dpi 單位與 16,384 px / 40 MP 限制）。
- **PDF**：多圖合成 PDF、PDF 合併、PDF 轉 PNG/JPEG（macOS CoreGraphics）。
- **佇列與編輯**：依媒體類型自動分組、並行佇列（預設 4，持久化至 `settings.toml`）、智慧無損 Remux (`Copy`)、4 檔品質 + Custom、目標檔案大小位元率反推、解析度限幅/旋轉/翻轉/音量/裁切/剪輯、同組拼接 (Stitch)、外掛字幕自動偵測（`[lang]`/`.lang`）與軟封裝/燒錄、單項/整組重新轉換與重試、TOML 自訂 FFmpeg 預設集（支援引號參數解析）。
- **工具模組 (Tools)**：MP4 Web 最佳化 (`faststart`)、音訊+圖片合成影片、影片擷取影格、無損單軌匯出、一對多預設集並行轉換、本機中繼資料編輯（`lofty`，預設另存不覆寫原檔的 `*_tagged` 副本，可明確勾選覆寫原檔）。
- **四語介面與原生整合**：繁體中文、简体中文、日本語、English；WCAG 2.1 AA 對比度、原生 `File`/`Help` 選單與 Finder「打開方式」。

## 建置與執行

需要 macOS（目前僅於 Apple Silicon 驗證；部署目標 macOS 14.0）、Rust 1.88+、Bun 與本機轉換引擎：

```sh
brew install ffmpeg librsvg
make doctor
make check
make build
make dev
make app
make verify
make package
```

## 邊界與授權

檔案只在本機處理，無遙測或外網請求，所有 FFmpeg/`ffprobe` 呼叫皆強制 `-protocol_whitelist file,pipe` 與逾時限制；輸出發佈採用 `O_CREAT | O_EXCL` 原子佔位加同目錄暫存檔重新命名（已於 APFS 與實際掛載 ExFAT 磁碟區通過並行同名實測），預設附加 `-1`、`-2` 而不覆寫既有輸出。SVG 安全驗證會拒絕腳本、動畫、`foreignObject`、XML 實體與外部資源（但並非通用轉譯沙箱）。

專案原始碼採用 **MIT** 授權；外部 `ffmpeg`/`librsvg` 由使用者自行安裝，編譯期 Rust/Tauri 依賴授權聲明見 [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md)。

更多：[產品原則](docs/CORE.md) · [變更紀錄](CHANGELOG.md) · [貢獻](CONTRIBUTING.md) · [安全](SECURITY.md) · [隱私](PRIVACY.md) · [常見問題](FAQ.md)
