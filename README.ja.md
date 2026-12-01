# TranscodePilot

PilotFoundry による macOS ローカルメディア変換ツール。バージョン **0.2.0-dev**（Rust コア + CLI + Tauri v2 デスクトップ開発プレビュー）。旧 `v0.1.0` Swift プレビューは [`v0.1.0`](https://github.com/PilotFoundry/TranscodePilot/releases/tag/v0.1.0) タグおよび Releases にアーカイブされています。

[English](README.md) · [简体中文](README.zh-Hans.md) · [繁體中文](README.zh-Hant.md)

![TranscodePilot v0.2 日本語ワークベンチ](docs/images/light-valid-ja.png)

## 対応変換とツール

- **動画**: MP4 (H.264)、HEVC (H.265 `hvc1`)、WebM (VP9)、MKV、Apple ProRes 422。Apple VideoToolbox / AudioToolbox のハードウェア加速を自動検出し、失敗時はソフトウェアエンコードへ自動フォールバックします。
- **アニメーション**: パレット最適化 Animated GIF および Animated WebP（ローカル FFmpeg に `libwebp` が無い場合は純 Rust RIFF フォールバック）。
- **音声**: MP3、M4A (AAC)、FLAC、WAV（動画からの音声抽出にも対応）。
- **画像・静的 SVG**: PNG、JPEG、WebP、HEIC、AVIF（EXIF 向き自動補正・80 MP 入力 / 40 MP 出力メモリ上限）、および安全性検証付きの静的 SVG → 画像/PDF（`rsvg-convert`、96 dpi 基準、16,384 px / 40 MP 上限）。
- **PDF**: 複数画像 → PDF、PDF 結合、PDF → PNG/JPEG 書き出し（macOS CoreGraphics）。
- **キュー・編集**: メディア種別ごとの自動グループ化、並列キュー（既定 4、`settings.toml` に保存）、スマート Remux (`Copy`)、4 段階品質 + Custom、目標サイズからのビットレート計算、リサイズ/回転/反転/音量/クロップ/トリム、結合 (Stitch)、外部字幕自動検出（`[lang]`/`.lang`）とソフト封入/焼き込み、個別/グループ再変換・再試行、TOML カスタム FFmpeg プリセット（引用符付き引数パース対応）。
- **ツール (Tools)**: MP4 Web 最適化 (`faststart`)、音声+画像から動画作成、フレーム画像書き出し、単一トラック無劣化抽出、マルチプリセット並列変換、ローカルメタデータ編集（`lofty`、既定は元ファイルを変更しない `*_tagged` コピー保存、明示チェックで上書き可）。
- **多言語 UI と macOS 統合**: 日本語、English、简体中文、繁體中文。WCAG 2.1 AA コントラスト、ネイティブ `File`/`Help` メニュー、Finder「このアプリケーションで開く」に対応。

## ビルドと実行

macOS（Apple Silicon で検証済み、デプロイターゲット macOS 14.0）、Rust 1.88+、Bun、およびローカルの変換エンジンが必要です:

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

## 境界とライセンス

ファイルはこの Mac 内でのみ処理され、テレメトリや外部通信は行いません。すべての FFmpeg/`ffprobe` 呼び出しに `-protocol_whitelist file,pipe` とタイムアウトを適用し、`O_CREAT | O_EXCL` によるアトミックな出力予約と同一ディレクトリ内リネーム（APFS・実マウント ExFAT の双方で検証済み）により既存ファイルを既定で上書きしません（`-1`、`-2` を付与）。SVG 検証はスクリプト・アニメーション・`foreignObject`・XML エンティティ・外部リソースを拒否しますが、汎用レンダラーサンドボックスではありません。

ソースコードは **MIT** ライセンスです。外部ツール（`ffmpeg`/`librsvg`）および Rust/Tauri 依存クレートのライセンス詳細は [THIRD_PARTY_NOTICES.md](THIRD_PARTY_NOTICES.md) を参照してください。

詳細: [製品原則](docs/CORE.md) · [変更履歴](CHANGELOG.md) · [コントリビューション](CONTRIBUTING.md) · [セキュリティ](SECURITY.md) · [プライバシー](PRIVACY.md) · [FAQ](FAQ.md)
