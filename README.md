# audio_check_min  
Rust + ALSA + Axum による簡易オーディオ再生サーバー  
(LicheePi Zero / ARMv7 クロスコンパイル対応)

---

## 📖 概要 / Overview

`audio_check_min` は、  
**組み込み Linux デバイス上でシンプルな音声再生を行うための最小構成サーバー** です。

- Rust 製（高信頼・高速）
- ALSA を直接制御して音声をループ再生
- Axum による HTTP API (`/api/play/start` / `/api/play/stop`)
- Tokio の `spawn_blocking` を使った安全なスレッド分離
- LicheePi Zero / ARMv7 向けクロスコンパイルに対応

テスト目的のため、再生音は **サイン波（Beep）のループ再生** のみを提供します。

---

## ✨ 主要機能 / Features

- 🎵 **音声の開始 / 停止 API**
  - `POST /api/play/start`
  - `POST /api/play/stop`
- 🔄 **再生スレッドを完全分離**
  - 停止後もデッドロックしない
  - 再生 → 停止 → 再生の連続動作が安定
- 🔧 **ALSA の EPIPE 対策済み**
  - XRUN（バッファアンダーラン）発生時に自動リカバリ
- 🧪 **テスト用ミニマル構成**
  - WAV 再生などへ拡張しやすい

---

## 📍 動作環境 / Requirements

- Linux (ARM または x86_64)
- ALSA が利用可能な環境  
  例: LicheePi Zero / V3s / Raspberry Pi / Debian / Ubuntu
- Rust (nightly ではなく stable で動作)

---

## 🔧 セットアップ / Build

### 1. 依存ライブラリのインストール（x86_64の場合）

```sh
sudo apt install libasound2-dev
```

### 2. ビルド

```sh
cargo build --release
```
