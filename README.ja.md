<div align="center">

<img src="assets/icon-large.png" width="168" alt="ShadowBrowser のアイコン：ドライブの上で時間を巻き戻す矢印">

# ShadowBrowser

**昨日のファイルを、昨日のままに。**

Windows のスナップショット（ボリューム シャドウ コピー）からファイルを閲覧・検索・復元します。<br>
高速で落ちにくく、`.exe` ファイル 1 つで動きます。

[![Release](https://img.shields.io/github/v/release/anhyeuviolet/shadowbrowser?style=for-the-badge&color=FF7A00)](https://github.com/anhyeuviolet/shadowbrowser/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-1A7F42?style=for-the-badge)](LICENSE)
![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011%20x64-0F5FB8?style=for-the-badge)
![Rust](https://img.shields.io/badge/Rust-2024%20edition-FF7A00?style=for-the-badge&logo=rust&logoColor=white)
![読み取り専用](https://img.shields.io/badge/%E3%82%B9%E3%83%8A%E3%83%83%E3%83%97%E3%82%B7%E3%83%A7%E3%83%83%E3%83%88-%E8%AA%AD%E3%81%BF%E5%8F%96%E3%82%8A%E5%B0%82%E7%94%A8-1A7F42?style=for-the-badge)
![通信なし](https://img.shields.io/badge/%E9%80%9A%E4%BF%A1-%E3%81%AA%E3%81%97-5F6670?style=for-the-badge)

[English](README.md) · [Tiếng Việt](README.vi.md) · **日本語**

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="Docs/images/main-en-dark.png">
  <img src="Docs/images/main-en-light.png" width="900" alt="メイン画面：フォルダー ツリー、ファイル一覧、完了した ZIP 出力">
</picture>

</div>

## ✨ 主な機能

| | |
|---|---|
| 🕰️ **日付を行き来** | 同じフォルダーを開いたまま、前後のスナップショットに切り替え |
| 🔎 **まとめて検索** | 1 つのフォルダー、サブフォルダー、スナップショット全体をマルチスレッドで検索 |
| 🎯 **入力と同時に絞り込み** | キーワード、`*.xlsx`、正規表現、拡張子、サイズ、更新日 |
| 📦 **ZIP またはフォルダーに出力** | 日本語などのファイル名、長いパス、日時をそのまま保持。失敗したファイルも一覧で表示 |
| 🛡️ **過去と現在を混同しない** | スナップショットの外へ出るリンクはたどらないため、現在のファイルを過去のものと取り違えません |
| 🌗 **ライト / ダーク** | 画面の表示言語は英語とベトナム語（日本語表示は未対応） |

> [!TIP]
> ベトナム語などのアクセント記号は省略できます。`bao cao` と入力すれば **Báo cáo** も見つかります。

## 🚀 使い方

1. **[shadowbrowser.exe](https://github.com/anhyeuviolet/shadowbrowser/releases/latest)** をダウンロードして起動します。スナップショットは管理者しか参照できないため、Windows が管理者権限の確認を表示します。
2. 画面上部でドライブと日時を選びます。
3. ファイルを選択し、**Export ZIP**（ZIP 出力）または **Export to folder**（フォルダーへ出力）を押します。

必要なのはこのファイル 1 つだけです。インストール、.NET、常駐サービスは不要で、ドライブ文字も使いません。

> [!IMPORTANT]
> コード署名をしていないため、SmartScreen が「Windows によって PC が保護されました」と表示することがあります。**詳細情報** → **実行** を選んでください。ファイルはリリース ページの `SHA256SUMS.txt` と照合できます。

> [!NOTE]
> 初回は画面がベトナム語で表示されます。右上の **⋯** → **Ngôn ngữ / Language** → **English** で英語に切り替えられます。

> [!NOTE]
> 日時の一覧が空の場合、そのドライブにはまだスナップショットがありません。「システムの保護」を有効にするか、Windows Server では「シャドウ コピー」のスケジュールを設定してください。

<div align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="Docs/images/search-en-dark.png">
  <img src="Docs/images/search-en-light.png" width="820" alt="フィルター バーを開いてスナップショット全体を検索している画面">
</picture>
</div>

## ⚡ 速度

**10 万ファイル**が入った 1 つのフォルダーで計測しました（Core i9-14900KF、リリース ビルド、GPU の描画時間は含まず）。

| 操作 | 時間 |
|---|---|
| フォルダーを開く | **0.32 秒**（その間も画面は固まりません） |
| スクロール（99 パーセンタイル） | 1 フレームあたり **0.9 ms** |
| 文字での絞り込み | **10 ms** |

## 🔄 なぜ作り直したのか

ShadowBrowser は、2013 年のビルドが最後となった ShadowExplorer 0.9 の代わりになるソフトです。

| | ShadowExplorer 0.9 | ShadowBrowser |
|---|:---:|:---:|
| スナップショットの読み方 | 空いているドライブ文字を一時的に使用 | デバイス パスを直接使用（マウント不要） |
| 閲覧中にスナップショットが削除された場合 | 処理されないエラー | メッセージを表示し、別の日時を選択可能 |
| ディスクの読み取り | 画面と同じスレッド | バックグラウンド |
| 絞り込みと検索 | – | ✅ |
| ZIP 出力 | – | ✅ |
| ジャンクション | 現在のドライブまでたどる | 除外してレポートに記載 |
| アイコン表示・一覧表示 | ✅ | 対応予定 |

詳しい解析結果は [Docs](Docs/phan-tich-shadowexplorer-0.9.md)（ベトナム語）にあります。

## ⌨️ ショートカット キー

| キー | 動作 | キー | 動作 |
|---|---|---|---|
| <kbd>Ctrl</kbd>+<kbd>F</kbd> | 検索欄へ移動 | <kbd>Alt</kbd>+<kbd>←</kbd> / <kbd>→</kbd> | 戻る / 進む |
| <kbd>Ctrl</kbd>+<kbd>A</kbd> | すべて選択 | <kbd>Backspace</kbd> | 親フォルダー |
| <kbd>Enter</kbd> | フォルダーを開く | <kbd>F5</kbd> | 再読み込み |
| <kbd>Esc</kbd> | 絞り込みを解除 | | |

## 🧩 仕組み

```mermaid
flowchart LR
    W[WMI<br>Win32_ShadowCopy] -->|日時とデバイス| V(vss)
    D[(スナップショット<br>読み取り専用)] --> F(fsread)
    V --> U{{画面}}
    F --> S(search) --> U
    F --> U
    F --> E(export)
    U -->|選択した項目| E
    E --> Z[ZIP / フォルダー]
```

ディスクの処理はすべてバックグラウンドのスレッドで行います。切り替え前のフォルダーや日時に対して遅れて届いた結果は破棄します。

<details>
<summary><b>🛠️ ビルドとテスト</b></summary>

<br>

Rust（MSVC ツールチェーン）が必要です。テストには `PATH` の通った Python も必要です。

```sh
cargo build --release        # target\release\shadowbrowser.exe
bash tools/test.sh           # 通常のテストすべて
cargo test --release --lib c8_ -- --ignored --nocapture   # 速度計測（10 万ファイル）
cargo test --release --test export c3_big -- --ignored    # 4 GB を超えるファイルの ZIP 出力
```

実際のスナップショットで確認する場合は、管理者権限のコンソールで実行します。

```sh
shadowbrowser.exe --self-test --out result.txt
```

スナップショットを 1 つ作成し、閲覧・検索・出力を確認したあと、作成したスナップショットだけを削除します。すでにスナップショットがあるドライブでは実行を中止します。新しく作ると、Windows が最も古いものを削除することがあるためです。その場合は `--work <別のドライブのフォルダー>` を指定するか、了承のうえで `--allow-existing` を付けてください。

`python tools/release.py`（`pefile` が必要）を実行すると、リリース用のファイルを `dist/` に作成し、内容を確認します。

開発中は、環境変数 `SHADOWBROWSER_AS_INVOKER=1` を設定してビルドすると、管理者権限の確認なしで画面を開けます。

</details>

<details>
<summary><b>❓ 知っておくとよいこと</b></summary>

<br>

- **スナップショットと同じドライブに出力する場合**、保存領域が足りなくなり、Windows が古いスナップショットを削除することがあります。該当するときは警告を表示します。
- **ZIP 出力中にスナップショットが消えた場合**、保存できた分を `名前 (incomplete).zip` として残します。同じ名前の以前の ZIP には手を加えません。
- **Direct3D 12 が使えない場合**は、自動的に OpenGL に切り替わります。`--opengl` を付けて起動することもできます。
- **未検証の環境**：Windows Server、リモート デスクトップ、ネットワーク ドライブへの出力。
- 設定とログは `%LOCALAPPDATA%\ShadowBrowser\` に保存されます。

</details>

## 📄 ライセンス

[MIT](LICENSE) © 2026 Kenny Nguyen。プログラムに含まれるライブラリのライセンスは、リリース ページの `THIRD-PARTY-LICENSES.txt` に記載しています。
