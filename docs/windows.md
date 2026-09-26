# Windows TSF 試作アダプター

**Windows 用 DLL と C++ → Rust のスモークテストに成功。TSF 上で入力・候補表示・色を確認済み。文節境界調整の GUI 動作は未確認。**

## 必要環境

- Windows 10/11 x64、Visual Studio 2022 の C++ デスクトップ開発（Windows SDK を含む）
- Rust（rustup、MSVC 用 x64 ツールチェーン）
- 日本語言語パック／日本語キーボードの設定

## ビルド

「x64 Native Tools Command Prompt for VS 2022」から PowerShell を起動し、リポジトリで次を実行する。

```powershell
./adapters/windows/build.ps1
```

`build/windows-x64/kakiume_tsf.dll` と `kakiume_core.dll` を同じフォルダーに出力し、Windows 上で `ffi_smoke.exe` を実行する。WSL からでも Windows 側の開発環境を呼び出せばビルドできる。DLL を移動する場合は両方一緒に移動し、登録前に配置先を確定する。

## 登録・試用

この環境では通常権限での登録が `RegisterProfile: 0x80004005` で失敗した。昇格した Windows PowerShell（同じユーザーの「管理者として実行」）から、リポジトリの絶対パスを使って次を実行する。スクリプトは DLL を `%LOCALAPPDATA%\kakiume` に配置して登録し、失敗時には HRESULT を表示する。WSL の UNC パスも指定可能。

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "\\wsl.localhost\Ubuntu\home\sanpino\repos\kakiume\adapters\windows\register.ps1"
```

上のパスは各自のリポジトリの場所に読み替える。**`regsvr32` で WSL の UNC 上の DLL を直接登録しないこと**（依存 DLL のロードに失敗する）。登録が成功したら、Windows の設定で日本語キーボードに `kakiume (prototype)` を追加／選択し、メモ帳など TSF 対応アプリで `konnnichiha` → Enter を試す。期待結果は未確定文字列「こんにちは」の表示と Enter での確定。入力中の Backspace は表示中の末尾1文字を消し、Escape は未確定文字列を破棄する。

解除するには、選択中の入力方式を別のものへ切り替え、アプリを閉じてから以下を実行する。

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "<repo>\adapters\windows\register.ps1" -Unregister
```

更新時は上記のスクリプトに `-Update` を付けて実行する（再登録・昇格は不要）。稼働中の DLL を上書きせず、新しいフォルダーにコピーして COM の参照先を変更する。対象アプリを**完全に終了して起動し直し**、動作を確認する。反映されない場合は Windows からサインアウト／サインインする。失敗した登録は `-Unregister` で解除できる。通常権限で試した登録は失敗し、解除済み。

同時押しを試す場合は `%USERPROFILE%\.kakiume\settings.lua` から `romaji.lua` を指定し、`romaji.lua` を例えば次の内容にする。**空の Lua ファイルは設定エラー**となり IME が起動できない。設定を保存して `-Update` を実行後、メモ帳を再起動して `Ctrl+J` または Space を押しながら E を試す。

```lua
return { romaji = { ["Ctrl+J"] = "じ", ["Space+E"] = "き" } }
```

変換の接続確認には `examples/ipadic-mini/` を `%USERPROFILE%\.kakiume\ipadic-mini\` にコピーし、`settings.lua` の `dictionaries` に `{{format="mecab-ipadic", path="ipadic-mini"}}` を追加する。メモ帳を完全に再起動後、`kanji` → Space → Space → Enter を試す。候補は「漢字」「感じ」「かんじ」の順を想定する。実用辞書は `build/windows-x64/kakiume-dict.exe compile-mozc` でMozc OSS辞書から `.kdict` を生成できる（同じ `id.def` 由来の `segmenter.dat` を任意で指定可能。IPADIC CSVは `compile`）。`settings.lua` に `{format="kakiume-binary", path="mozc.kdict"}` を指定する。変換中に `Shift+Left` で文節を縮めて右側へ分割し、`Shift+Right` で右側を取り込む。`Left` / `Right` で文節を移動し、Space / ↑ / ↓ でフォーカス中の候補を選ぶ。候補窓には対象文節の候補だけを表示する。未確定文字列のフォーカス中の文節には `appearance.converting`、他の文節には `appearance.preedit` の色を適用する（入力先アプリのTSF表示属性対応に依存）。詳細は `docs/configuration.md` を参照。

## 試作段階の制限

- 記号は Windows の現在のキーボード配列から入力文字を取得する（例：US の Shift+2 は `@`、JIS では `"`）。英字・数字・記号・特殊キーを `romaji` または `bindings` に設定でき、通常キーも1つ同時押しの修飾キーに使える（`l+a` 等）。名前と制限は `docs/key-names.md`。OS が横取りするキーやデッドキーは利用できない場合がある。
- UTF-8 に変換済みの MeCab IPADIC CSV + matrix.def を設定すると Space で変換し、Space/↑/↓で候補選択、Enter で確定、Escape/Backspace で入力へ戻る。候補表示は暫定的なネイティブポップアップ。複数文節の手動編集はできるが、自動分割・学習は未実装。`Muhenkan` でIMEオフ、`Henkan` で再開（変換中はカタカナ候補を選択）する。Windows/アプリが変換キーを先に処理する環境では利用できない場合がある。
- 同期編集セッションを取得できないアプリではキーを処理しない。アプリの種類によって動作に差が出る可能性がある。
- 登録処理の部分的失敗は自動ロールバックしない。失敗後は `register.ps1 -Unregister` で解除する。
- Windows 上でのビルドと FFI スモークテストは成功。候補ウィンドウと色の TSF 表示属性は GUI 上で確認済み。アプリや高コントラスト設定によって色が適用されない場合がある。
