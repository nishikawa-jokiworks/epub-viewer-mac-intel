# EPUBビューアー Mac版（Tauri / Rust）

文字中心（リフロー型）と固定レイアウト型の両方を読めるMacアプリ。
Electron版（`../mac/`）が100MB超で、macOS 26で起動直後にクラッシュしたため、
Rust＋macOS標準のWKWebViewを使うTauriで作り直したもの。
提供：ヨキワークス https://joki-works.com

- 現行: v1.1.0（ソースのみ。DMGは下記のどちらかの方法でビルドする）
- 対応: Intel Mac（x86_64）、macOS 10.15 Catalina 以降
- 署名: アドホック署名のみ（Appleの公証なし）。初回だけ右クリック→「開く」が必要
- サイズ目安: DMGで数MB〜十数MB（Chromiumを抱えないため）

## 構成

- `ui/` — 画面。Electron版のHTML/CSS/JSを流用し、`tauri-bridge.js` が
  Electron版preloadと同じ `window.epubApp` をTauri IPCで用意する
- `src-tauri/src/lib.rs` — Tauri本体。ウインドウ、メニュー、状態保存
  （履歴・本棚・続きから再開）、`epub://` での本文配信
- `src-tauri/src/inject.js` / `inject.css` — 本文ページネーション。Android版と共通
- `crates/epub-core/` — EPUB解析（ZIP読み取り、OPF/目次解析、本文への注入）。
  Tauriから分離してあり、単体でテストできる

## 機能

Android版・Electron版と同じ：

- EPUB内のレイアウト指定（`rendition:layout`）で文字中心／固定レイアウトを自動判別
- 文字中心: 縦書き・横書き、ルビ、挿絵、目次（nav / NCX）、文字サイズ変更
- 固定レイアウト: 横長ウインドウで見開き（自動／常時／1ページ）、1ページ送る
- 右開き／左開きの自動判定、進捗スライダー、履歴（途中／読了の印つき）、続きから自動で開く
- 本棚フォルダ登録で、読み終わったら次のEPUBへ自動で進む
  （未登録でも、同じフォルダの次のEPUBへ進む）
- 左右クリック／矢印キー／スペースでページ送り、真ん中クリック／Mキー／Escキーでメニュー
- Command+ホイールで拡大、拡大中はドラッグで移動、ダブルクリックで戻る
- EPUBのドラッグ＆ドロップ、Finderでのダブルクリック（ファイル関連付け）に対応
- DRMで暗号化されたEPUBは開けない

## テスト

```sh
cargo test --manifest-path crates/epub-core/Cargo.toml
```

サンプルEPUB3点（`../dist/sample-*.epub`）の解析・注入を確認する。

## DMGの作り方

Mac向けビルドにはMac環境が要るため、どちらかで行う。

### A. GitHub Actions（推奨）

このフォルダをリポジトリのルートとしてGitHubへ置き、
Actionsの「Build Mac DMG」を手動実行する（`v*` タグでも動く）。
Intelランナー（macos-15-intel）でビルドし、DMGが成果物として保存される。

### B. 自分のMacでビルド

Xcode Command Line Tools と Rust、Node.js が必要。

```sh
xcode-select --install        # 初回だけ
curl --proto '=https' --tlsv1.2 -sSf https://sh.rustup.rs | sh
npm install
npx tauri build --target x86_64-apple-darwin --bundles dmg
```

DMGは `src-tauri/target/x86_64-apple-darwin/release/bundle/dmg/` にできる。

## 注意

- WKWebView（Safariのエンジン）はChromiumと組版の細部が違うため、
  段組みページ送りの挙動は実機で確認しながら調整する
- アドホック署名のため、ダウンロードしたDMGから入れたアプリは
  初回だけ右クリック→「開く」が必要。「壊れている」と出る場合は
  `xattr -cr /Applications/EPUBビューアー.app` で検疫属性を外す
