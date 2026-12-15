# Windows TSF 試作アダプタ

**Windows CPU版のビルド、C ABI・実GGUF＋Mozc辞書による変換、TSF管理下の起動・表示属性を確認済み。キーの左右・物理トークン・再送構造も単体検査している。ただし、現在の解放時判定・押下時処理（`trigger = "press"`）・キー再送・非同期ライブ更新・文節境界調整のGUI動作は別途検証が必要。**

## 必要環境

- Windows 10/11 x64、Visual Studio 2022 の C++ デスクトップ開発（Windows SDK を含む）
- Rust（rustup、MSVC 用 x64 ツールチェーン）
- zenz 版（既定）は CMake と LLVM の libclang。必要なら `LIBCLANG_PATH` を LLVM の `bin` に設定する
- 日本語言語パック／日本語キーボードの設定

## ビルド済みの配布物

GitHub の [Releases](https://github.com/3pino/kakiume/releases) から。

**インストーラー `kakiume_<版>_x64-setup.exe`（おすすめ）**: 実行すると、管理者権限の確認のあと、`C:\Program Files\kakiume-tool` にツールと `register.ps1`・DLL（x64・x86）を置き、x64 と、、32 ビットのアプリ用の x86 を登録する。あとは、Windows の設定で日本語キーボードに Kakiume を追加するだけ。更新は、ツールの「アップデート」か、新しいインストーラーを上から実行する（どちらも、使用中の DLL を上書きせず、`%LOCALAPPDATA%\kakiume\releases` の新しいフォルダに入れて切り替える。反映はアプリを開き直してから）。解除は、「アプリと機能」から kakiume-tool をアンインストール（登録も解除される。`~/.kakiume` は消えない）。署名はしていないので、SmartScreen が警告を出す（「詳細情報」→「実行」）。CI で、入れる→登録→入れ直す→外す→登録が消える、を試している。

手で入れる版は、`kakiume_<版>_windows.zip` に、x64（zenz つき）・x86（32 ビットのアプリ用。推論なし）・`register.cmd`・`register.ps1` が入っている。**zip は先にすべて展開**し（zip の中からは実行できない）、`register.cmd` をダブルクリックする（管理者権限を求められる。実行ポリシーは `register.cmd` が回避する。ダウンロードした `.ps1` を直接実行しても、既定の Windows では「スクリプトの実行が無効」で止まる）。x86 は続けて PowerShell で `.\register.cmd -Arch x86`。更新は `-Update`、解除は `-Unregister`。署名はしていないので、SmartScreen が警告を出す（「詳細情報」→「実行」）。DLL は C/C++ ランタイムを静的に取り込んでいるので、Visual C++ の再頒布可能パッケージは要らない。以下はソースからのビルド。

## ビルド

「x64 Native Tools Command Prompt for VS 2022」から PowerShell を起動し、リポジトリで次を実行する。

```powershell
./adapters/windows/build.ps1
# 推論なしのビルド: ./adapters/windows/build.ps1 -NoZenz
# CUDA SDK を用意したGPU版: ./adapters/windows/build.ps1 -Backend cuda
```

`build/windows-x64/kakiume_tsf.dll` と `kakiume_core.dll` を同じフォルダに出力し、`ffi_smoke.exe`、`windows_display_attributes.exe`、`windows_key_events.exe` を実行する。これらはOSへキーを注入しない。WSL からでも Windows 側の開発環境を呼び出せばビルドできる。リポジトリが WSL の UNC パス上にある場合、zenz 版は llama.cpp の MSBuild が UNC のビルド先で失敗するため、`CARGO_TARGET_DIR` を Windows のローカルパス（例 `%TEMP%\kakiume-target`）に設定してから実行する。DLL を移動する場合は両方一緒に移動し、登録前に配置先を確定する。

### 32ビットのアプリ（32ビット版 Office など）

32ビットのアプリには64ビットのDLLを読み込めない。言語バーには Kakiume が出るのに入力できないときは、そのアプリが32ビット版である。32ビット版のDLLを別に作って登録する。

```powershell
# x86 Native Tools（または vcvarsall.bat x64_x86）の PowerShell で
./adapters/windows/build.ps1 -Arch x86 -NoZenz   # build/windows-x86 に出力
./adapters/windows/register.ps1 -Arch x86          # 32ビット側のCOM登録（%LOCALAPPDATA%\kakiume\x86）
./adapters/windows/register.ps1 -Arch x86 -Update  # 更新（実行中のアプリを再起動する）
```

入力プロファイルとカテゴリは64ビット版と共有なので、先に64ビット版を登録しておく。32ビット版の登録・更新は COM クラスだけを扱う。`-Unregister` も32ビット側のクラスだけ消す。編集ツールは64ビット版のものを起動する（`-Arch x64` のビルドが先に必要）。

## 登録・試用

この環境では通常権限での登録が `RegisterProfile: 0x80004005` で失敗した。昇格した Windows PowerShell（同じユーザーの「管理者として実行」）から、リポジトリの絶対パスを使って次を実行する。スクリプトは DLL を `%LOCALAPPDATA%\kakiume` に配置して登録し、失敗時には HRESULT を表示する。WSL の UNC パスも指定可能。

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "\\wsl.localhost\Ubuntu\home\<ユーザー名>\repos\kakiume\adapters\windows\register.ps1"
```

上のパスは各自のリポジトリの場所に読み替える。**`regsvr32` で WSL の UNC 上の DLL を直接登録しないこと**（依存 DLL のロードに失敗する）。登録が成功したら、Windows の設定で日本語キーボードに `kakiume` を追加／選択し、メモ帳など TSF 対応アプリで `konnnichiha` → Enter を試す。期待結果は未確定文字列「こんにちは」の表示と Enter での確定。入力中の Backspace は元の入力の末尾1文字を消し（OR範囲は丸ごと）、Escape は未確定文字列を破棄する。

解除するには、選択中の入力方式を別のものへ切り替え、アプリを閉じてから以下を実行する。

```powershell
powershell.exe -NoProfile -ExecutionPolicy Bypass -File "<repo>\adapters\windows\register.ps1" -Unregister
```

登録済みの環境を更新するときは、ビルド後に上記のスクリプトへ `-Update` を付ける（再登録・昇格は不要）。稼働中の DLL を上書きせず、新しいフォルダにコピーして COM の参照先を変更する。対象アプリを**完全に終了して起動し直し**、動作を確認する。反映されない場合は Windows からサインアウト／サインインする。初回登録の部分的失敗は `-Unregister` で解除できる。`-Update` は `kakiume-tool.exe` も新しいフォルダへ配置する。`-Update` 自体には検査・バックアップ・ロールバック機能はないため、実行前にレジストリの更新前の `InprocServer32` 値を控える。DLL更新は設定ファイルや既定IMEの切り替えを行わない。

標準のキー制御は同梱版で動作するため、スクリプトを別途コピー・有効化する必要はない。独自制御が必要な場合だけ、例えば `mykeys.lua` を `%USERPROFILE%\.kakiume\` に作り、既存の `settings.jsonc` へ `"keyevent": "mykeys.lua"` を追加する。ファイル名は任意。

```json
{
  "romaji": "romaji.tsv"
}
```

書き方は [keyevent.md](keyevent.md) を参照。`examples/keyevent.lua` は標準定義、`examples/macros2.lua` は独自モードのサンプル。指定したスクリプトには `keyevent()` が必要。設定だけの変更ならDLL更新は不要だが、対象アプリの完全な再起動は必要。

解放時判定、前後フック、bindings、リピート、`modifiers_pass` / `modifiers_hold` は [keyevent.md](keyevent.md) を参照。

zenz のモデル配置とライブ変換の設定・操作は **[docs/zenz.md](zenz.md)** を参照。推論待ちの間だけ16msタイマーで非同期結果を取得し、フォーカス中の未確定文字列だけを TSF 編集セッションで更新する。

以下の操作例は標準bindingsを前提にする。辞書変換の接続確認には `"conversion": {"backend": "dictionary"}` を設定する。そのうえで `examples/ipadic-mini/` を `%USERPROFILE%\.kakiume\ipadic-mini\` にコピーし、`settings.jsonc` の `dictionaries` に `[{"format": "mecab-ipadic", "path": "ipadic-mini"}]` を追加する。メモ帳を完全に再起動後、`kanji` → Space → Space → Enter を試す。候補は「漢字」「感じ」「かんじ」の順を想定する。実用辞書は `build/windows-x64/kakiume-dict.exe compile-mozc` でMozc OSS辞書から `.kdict` を生成できる（同じ `id.def` 由来の `segmenter.dat` を任意で指定可能。IPADIC CSVは `compile`）。`settings.jsonc` に `{"format": "kakiume-binary", "path": "mozc.kdict"}` を指定する。変換中に `Shift>Left` で文節を縮めて右側へ分割し、`Shift>Right` で右側を取り込む。`Left` / `Right` で文節を移動し、Space / ↑ / ↓ でフォーカス中の候補を選ぶ。候補窓には対象文節の候補だけを表示する。未確定文字列のフォーカス中の文節には `appearance.converting`、他の文節には `appearance.preedit` の色を適用する（入力先アプリのTSF表示属性対応に依存）。色と独立した下線も利用でき、`appearance.preedit.underline` と `appearance.converting.underline` に `solid`（実線）、`dotted`（点線）、`bold`（太線）、`wavy`（波線）、`bold_wavy`（太波線）を指定する。省略時は入力中が実線、選択文節が太線。色を無視するアプリでも下線に対応していれば区別できるが、太さ・波線などの再現は入力先に依存する。詳細は `docs/configuration.md` を参照。

## 入力モードの表示とメニュー

タスクバーの入力インジケーターに、フォーカス中の入力欄の状態を `あ`（日本語入力オン）／`A`（オフ）で表示する（TSF の `GUID_LBI_INPUTMODE` 言語バー項目）。アイコンは Kakiume のロゴ（ひらがな／直接入力。ui-kit-web のロゴを `tool/scripts/make-ime-icons.mjs` で `adapters/windows/icons/*.ico` にして、`kakiume.rc` で DLL のリソースにする）で、タスクバーのテーマ（ライト／ダーク）に合わせて色を変える。リソースが読めないときは、文字 `あ`／`A` を描く。入力プロファイル（言語の一覧）のアイコンは、ロゴだけを枠いっぱいに描いたもの（DLL の最初のアイコン。`make-ime-icons.mjs` が `adapters/windows/icons/profile.ico` に作る）。アプリのアイコンは背景と余白があるので、他の IME より小さく見えた。新しく開いたアプリ（スレッド）は**オフ**（`A`）で始まる。`Henkan` などでオンにする。

- 左クリック: オン／オフを切り替える。オフにするときは未確定文字列を確定する（`ime_off` コマンドは破棄するのに対し、クリックでは入力を失わない）。
- 右クリック: メニューを開く。`ひらがな (あ)`／`英数 (A)` の切り替え、「学習を一時停止」（チェックで状態を表示。すべてのアプリで共有。学習が無効なら選べない）、[Kakiume ツール](tool.md)の「学習履歴...」「ユーザー辞書...」「設定...」。
- キー操作（`Muhenkan`／`Henkan` など）で切り替えた場合も表示を更新する。新しい入力欄はオンで始まる。

表示には TSF のカテゴリ `GUID_TFCAT_TIPCAP_SYSTRAYSUPPORT` の登録が必要（`HKLM` に書くため管理者権限が要る）。この表示が入る前の版から更新した場合は、一度だけ**管理者として開いた PowerShell** から `register.ps1 -Update` を実行する（昇格していると新しいDLLで再登録し、カテゴリも登録する。昇格していない `-Update` はDLLの参照先だけを更新する）。

ツールは `kakiume_tsf.dll` と同じフォルダの `kakiume-tool.exe` を起動する。`build.ps1` がビルドし、`register.ps1`（`-Update` を含む）がDLLと一緒に配置する。

## 起動検査の注意

TSF サービスの起動をプログラムから検査するときは、`ITfInputProcessorProfileMgr::ActivateProfile` の `TF_IPPMF_FORPROCESS` を使い、TSF にサービスを起動させる。`ITfThreadMgr::Activate` がアプリへ返したクライアントIDを、そのまま `ITfTextInputProcessor::Activate` へ渡す手動検査は正しくなく、キーフック登録が `E_INVALIDARG` で失敗する。検査後に `GetActiveProfile`、読み込まれた DLL のパス、必要なら入力文字を記録しない起動トレースの `activate_done` を確認する。

## 試作段階の制限

- 記号は Windows の現在のキーボード配列から入力文字を取得する（例：Shiftを保持して数字2を押すと、US配列では `@`、JIS配列では `"`）。英字・数字・記号・特殊キーを `romaji` または `bindings` に設定でき、通常キーも複数の修飾キーとして使える（`L+A` 等）。名前と制限は `docs/key-names.md`。OS が横取りするキーやデッドキーは利用できない場合がある。
- UTF-8 に変換済みの MeCab IPADIC CSV + matrix.def を設定すると Space で変換し、Space/↑/↓で候補選択、Enter で確定、Escape/Backspace で入力へ戻る。候補窓はフォーカス中の文節の直下に出し、作業領域の下端に収まらなければ文節の上に出す（横方向も作業領域内に収める）。複数文節の手動編集に加え、ライブ結果から辞書経路に沿った文節を引き継げる。確定した変換は学習する（[configuration.md](configuration.md#変換履歴の学習)）。パスワード・PIN・プライベート（InPrivate等）の入力スコープを持つ欄では学習しない。WezTerm など、変換中の Enter を IME より先にアプリ側（IMM）が確定してしまうアプリでも、直前に未確定文字列がアプリから終了され、続けて Enter が届いたときは確定として学習する（Esc など他のキーでの終了は学習しない）。`Muhenkan` でIMEオフ、`Henkan` で再開（変換中はカタカナ候補を選択）する。Windows/アプリが変換キーを先に処理する環境では利用できない場合がある。
- 同期編集セッションを取得できないアプリではキーを処理しない。実際のkeyupを通知しないホストでは解放時判定を確認する必要がある。Luaの実行には実入力のコールバックが必要。
- 保持したOSキーは編集成功後にタグ付きSendInputで再送する。UIスレッドだけの `WH_GETMESSAGE` で実際に取り出したキー（`PM_REMOVE`）を処理し、その時点の `GetMessageExtraInfo()` が自分のタグなら再送としてホストへ通す。グローバルフックは使わない。TSFキー通知とメッセージの覗き見（`PM_NOREMOVE`）は透過する。IMM経由のアプリ（Everything、WezTerm等）では、変換中の一部のキー押下が `VK_PROCESSKEY` で届く。スキャンコードから元のキーを復元して処理し、解放の物理キーと一致させる。Kakiume に変換中の状態がないときの `VK_PROCESSKEY` 押下（Enter でホストが先に確定した場合等）は、ホストがIME入力として消費済みなので新しいキーとして処理せず、アプリへの再送もしない。表示が変わらない打鍵ではホストの未確定文字列・属性・カーソルを書き換えない。別ウィンドウへ移った解放は合成せず、次の押下時に古い押下を破棄する。UIPI、OS予約キー、RawInput等のゲーム入力、フォーカス遷移では制約がある。再送の実アプリ動作はビルド・C ABI検査と別にGUI確認が必要。
- 登録処理の部分的失敗は自動ロールバックしない。失敗後は `register.ps1 -Unregister` で解除する。
- 候補窓は、候補が10件を超えると選択位置を含む10件のページと「選択位置/総数」を表示する。10ptのYu Gothic UIをDPIに合わせて作り、同じフォントで文字列を測って高さを決める。文字・背景・枠をオフスクリーンで描き、位置・寸法・画像をレイヤードウィンドウへ一括反映する。同一の候補表示は再描画しない。未確定文字列はコアの全文を直接反映する。キー処理の同期経路では、比較用の `Clone` / `GetText` / `IsEmpty` を呼ばない。短縮・削除結果も省略せずに書き戻す。
- アプリや高コントラスト設定によって色・下線の再現が異なる。実際の見た目・キー配送は対象アプリで確認する。
