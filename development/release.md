# リリース

Kakiume は、3pino Works の共通の手順で GitHub Releases に出す（共通の流れ・決まりは [3pino/works の docs/release.md](https://github.com/3pino/works/blob/main/docs/release.md)）。ここには Kakiume だけのことを書く。

## 版

IME 本体（コア・アドオン）とツールで 1 つの版（`0.1.0` の形）。版を持つファイルは [`scripts/version-files.txt`](../scripts/version-files.txt)（`core/Cargo.toml`・`tool/src-tauri/Cargo.toml`・`tool/src-tauri/tauri.conf.json`・`tool/package.json`・`tool/package-lock.json`。`Cargo.lock` は `bump` が直す）。

```sh
npx --yes -p github:3pino/works#v0.19.0 check-pins                  # 共通のリポジトリと actions/* が最新か（遅れていれば --fix）
npx --yes -p github:3pino/works#v0.19.0 release-version bump 0.2.0  # 全部を 0.2.0 にする
git commit -am "v0.2.0" && git push
git tag -a v0.2.0 -m "..." && git push origin v0.2.0                 # ここから .github/workflows/release.yml が動く
```

`release-version check` で、ファイルどうしの版がそろっているかを確かめられる（CI も同じ確認をする）。

## 配布物

`.github/workflows/release.yml` が、タグとファイルの版が合っているかを確かめ、下書きのリリースを作って、配布物を載せ、最後に公開する（変更の一覧は自動生成）。どれかのビルドが失敗したら公開しない。

- `kakiume_<版>_x64-setup.exe`: **Windows のインストーラー**（NSIS）。x64 と、32 ビットのアプリ用の x86（推論なし）の TSF の DLL、ツールを入れて、登録まで行う（管理者権限の確認が出る）。外すと登録も解除する。`tool/src-tauri/windows/hooks.nsh` と、同梱の `register.ps1`。
- `kakiume_<版>_amd64.deb`: **Linux のパッケージ**。Ubuntu 26.04 以降（fcitx5 5.1.19 以降）用。`tool/src-tauri/tauri.conf.json` の `bundle.linux.deb` と `scripts/stage-deb.sh`（アドオンを集める）で作る。
- 手で展開して入れる版も付く: `kakiume_<版>_linux-x64.tar.gz`（`./install.sh`。root なしで `~/.local` へ）と `kakiume_<版>_windows.zip`（`register.cmd`。[windows.md](../docs/windows.md)）。
- それぞれの `.sha256`。どれも辞書・zenz のモデルは含まない（[zenz.md](../docs/zenz.md)・[configuration.md](../docs/configuration.md)）。

ほかのアプリとの違い:

- **AppImage は出さない**。IME（fcitx5 のアドオン）はシステムへ入れるので、持ち運べる形にできない。`latest.json` は `.deb` とインストーラーの 2 つだけ（`release-publish` の `bundles: deb nsis`）
- **Android は無い**
- **`tauri-action` を使わない**。C++ のアドオン・TSF の DLL（x64・x86）と、ツールの Tauri を合わせて 1 つの `.deb`・インストーラーにするので、ビルドは `release.yml` に書き、できたものを `gh release upload` で下書きへ載せる
- Linux のビルドは `ubuntu-26.04`。fcitx5 の API が版で違うので、ビルドした環境より古い fcitx5 では動かない

## 署名

- インストーラーと `.deb` の更新ファイルには、Tauri の署名鍵で署名する（公開鍵は `tauri.conf.json` の `plugins.updater.pubkey`。秘密鍵とそのパスワードは、リポジトリの Secrets の `TAURI_SIGNING_PRIVATE_KEY`・`TAURI_SIGNING_PRIVATE_KEY_PASSWORD`。失くすと、既存の版から更新できなくなる）。リリースには、更新の情報 `latest.json` も付く
- コード署名はしていない（Windows の SmartScreen が警告を出す）

## 手で動かす

Actions の「Release」を手で実行すると、公開せずにビルドだけして、配布物を成果物に置く（試用と、ビルドのキャッシュを温めるため）。
