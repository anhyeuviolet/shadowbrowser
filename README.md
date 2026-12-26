<div align="center">

<img src="assets/icon-large.png" width="168" alt="ShadowBrowser icon: an arrow turning back in time above a hard drive">

# ShadowBrowser

**Your files, as they were yesterday.**

Browse, search and recover files from Windows snapshots (Volume Shadow Copy).<br>
Fast, crash-resistant, one single `.exe`.

[![Release](https://img.shields.io/github/v/release/anhyeuviolet/shadowbrowser?style=for-the-badge&color=FF7A00)](https://github.com/anhyeuviolet/shadowbrowser/releases/latest)
[![License: MIT](https://img.shields.io/badge/license-MIT-1A7F42?style=for-the-badge)](LICENSE)
![Windows](https://img.shields.io/badge/Windows-10%20%7C%2011%20x64-0F5FB8?style=for-the-badge)
![Rust](https://img.shields.io/badge/Rust-2024%20edition-FF7A00?style=for-the-badge&logo=rust&logoColor=white)
![Read only](https://img.shields.io/badge/snapshots-read%20only-1A7F42?style=for-the-badge)
![No network](https://img.shields.io/badge/network-none-5F6670?style=for-the-badge)

**English** · [Tiếng Việt](README.vi.md) · [日本語](README.ja.md)

<picture>
  <source media="(prefers-color-scheme: dark)" srcset="Docs/images/main-en-dark.png">
  <img src="Docs/images/main-en-light.png" width="900" alt="Main window: folder tree, file list and a finished ZIP export">
</picture>

</div>

## ✨ Highlights

| | |
|---|---|
| 🕰️ **Travel between days** | Step to an older or newer snapshot and stay in the same folder |
| 🔎 **Search everything** | One folder, its subfolders, or the whole snapshot, on several threads |
| 🎯 **Filter as you type** | Words, `*.xlsx`, regex, extension, size, modified date |
| 📦 **Export to ZIP or folder** | Keeps names in any language, long paths and times. Shows exactly what failed |
| 🛡️ **Never mixes past and present** | Links that lead out of a snapshot are not followed, so live files cannot pass for old ones |
| 🌗 **Light, dark, two languages** | Interface in English and Vietnamese |

> [!TIP]
> Accents are optional. Typing `bao cao` finds **Báo cáo**; typing `báo cáo` finds only that spelling.

## 🚀 Quick start

1. Download **[shadowbrowser.exe](https://github.com/anhyeuviolet/shadowbrowser/releases/latest)** and run it. Windows asks for administrator rights, because only administrators may see snapshots.
2. Pick a drive and a date at the top.
3. Select files, then press **Export ZIP** or **Export to folder**.

That one file is all you need: no installer, no .NET, no service, no drive letters.

> [!IMPORTANT]
> The program is not code-signed, so SmartScreen may show *Windows protected your PC*. Choose **More info** → **Run anyway**. You can compare the file with `SHA256SUMS.txt` on the release page.

> [!NOTE]
> No dates in the list? The drive has no snapshots yet. Turn on *System Protection*, or a *Shadow Copies* schedule on Windows Server.

<div align="center">
<picture>
  <source media="(prefers-color-scheme: dark)" srcset="Docs/images/search-en-dark.png">
  <img src="Docs/images/search-en-light.png" width="820" alt="Searching a whole snapshot with the filter bar open">
</picture>
</div>

## ⚡ Speed

Measured on one folder with **100,000 files** (Core i9-14900KF, release build, without GPU drawing time):

| Action | Time |
|---|---|
| Open the folder | **0.32 s**, and the window keeps responding |
| Scroll, 99th percentile | **0.9 ms** per frame |
| Filter by text | **10 ms** |

## 🔄 Why a new program?

ShadowBrowser replaces ShadowExplorer 0.9, last built in 2013.

| | ShadowExplorer 0.9 | ShadowBrowser |
|---|:---:|:---:|
| Reads snapshots through | a borrowed drive letter | the device path, nothing to mount |
| Snapshot deleted while open | unhandled error | a message, then pick another date |
| Disk access | on the interface thread | in the background |
| Filter and search | – | ✅ |
| ZIP export | – | ✅ |
| Junctions | followed to the live drive | skipped and reported |
| Icon and list views | ✅ | planned |

The full analysis is in [Docs](Docs/phan-tich-shadowexplorer-0.9.md) (Vietnamese).

## ⌨️ Shortcuts

| Key | Action | Key | Action |
|---|---|---|---|
| <kbd>Ctrl</kbd>+<kbd>F</kbd> | Go to search | <kbd>Alt</kbd>+<kbd>←</kbd> / <kbd>→</kbd> | Back / forward |
| <kbd>Ctrl</kbd>+<kbd>A</kbd> | Select all | <kbd>Backspace</kbd> | Parent folder |
| <kbd>Enter</kbd> | Open folder | <kbd>F5</kbd> | Refresh |
| <kbd>Esc</kbd> | Clear the filter | | |

## 🧩 How it works

```mermaid
flowchart LR
    W[WMI<br>Win32_ShadowCopy] -->|dates and devices| V(vss)
    D[(Snapshot<br>read only)] --> F(fsread)
    V --> U{{Window}}
    F --> S(search) --> U
    F --> U
    F --> E(export)
    U -->|selection| E
    E --> Z[ZIP / folder]
```

Every disk operation runs on a background thread. Late answers for an old folder or date are dropped.

<details>
<summary><b>🛠️ Build and test</b></summary>

<br>

You need Rust (MSVC toolchain) and, for the tests, Python in `PATH`.

```sh
cargo build --release        # target\release\shadowbrowser.exe
bash tools/test.sh           # all regular tests
cargo test --release --lib c8_ -- --ignored --nocapture   # speed, 100,000 files
cargo test --release --test export c3_big -- --ignored    # a file over 4 GB in a ZIP
```

Check against a real snapshot, from an administrator prompt:

```sh
shadowbrowser.exe --self-test --out result.txt
```

This creates one snapshot, tests browsing, searching and exporting on it, then deletes that same snapshot. It refuses to run on a drive that already has snapshots, because adding one can make Windows delete the oldest. Use `--work <folder on another drive>`, or `--allow-existing` if you accept that.

`python tools/release.py` (needs `pefile`) builds and checks the files of a release in `dist/`.

Set `SHADOWBROWSER_AS_INVOKER=1` while building to get a window without the administrator prompt during development.

</details>

<details>
<summary><b>❓ Good to know</b></summary>

<br>

- **Exporting to the drive that holds the snapshots** can use up their space, and Windows may then delete old ones. The program warns you.
- **A snapshot vanishes during a ZIP export:** what was saved is kept as `name (incomplete).zip`. An older ZIP of the same name is not touched.
- **No Direct3D 12?** The program switches to OpenGL by itself, or start it with `--opengl`.
- **Not tested yet:** Windows Server, Remote Desktop, network drives as destination.
- Settings and the log are in `%LOCALAPPDATA%\ShadowBrowser\`.

</details>

## 📄 License

[MIT](LICENSE) © 2026 Kenny Nguyen. The licences of the libraries inside the program are in `THIRD-PARTY-LICENSES.txt` on the release page.
