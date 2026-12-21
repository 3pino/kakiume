# 診断ログと入力トレース

Kakiume は普段から `~/.kakiume/diag` に動作ログを自動で残す（プロセスごとのリング記録で、1 ファイル 256 KB × 2 世代、全体で最大 2 MB・40 ファイルまで）。**Kakiume ツール** の「設定」→「ログ」から、環境・設定・登録状況とまとめたレポートを **保存**（ダウンロードフォルダに `kakiume-log-YYYYMMDD-HHMMSS.txt` を書いて保存フォルダを開く）、**コピー**（クリップボードへコピー）、**ログを消去** できる。

- 常時ログでは、変換前の文字・確定した文字列・候補文字列は記録せず、英数字や記号の打鍵も `char` として伏せる（Enter・Space・Esc・矢印・修飾キー・変換/無変換などの制御キーと状態・エラー・タイミングだけを記録する）。
- より詳しい生の仮想キーコードや `composition_readback` が必要なときだけ、下の `KAKIUME_TRACE` を指定する。

## Windows TSF の詳しい入力トレース

キー入力が消える・遅れる場合、まず **WezTerm とメモ帳で同じキー列**を比べる。`KAKIUME_TRACE` による詳しい出力は明示的な環境変数を設定したプロセスだけで有効になる。

1. アプリを完全に終了する（WezTerm は既存の GUI / mux プロセスも終了する）。新しい DLL を読み込ませる。
2. PowerShell からアプリを起動する。例：

   ```powershell
   $env:KAKIUME_TRACE = Join-Path $env:TEMP 'kakiume-wezterm.log'
   Remove-Item $env:KAKIUME_TRACE -ErrorAction SilentlyContinue
   Start-Process notepad.exe  # PATH にない場合は wezterm-gui.exe のフルパスを指定
   ```

   `KAKIUME_TRACE` は絶対パスで指定する。DLL内で最初のトレース時に出力先を決めるため、既存のアプリへ後から設定しても切り替わらない。ログファイルが作られない場合は、既存のGUI / muxプロセス、Kakiumeの選択状態、書き込み権限を確認する。終了後は `Remove-Item Env:KAKIUME_TRACE` でシェルの設定を解除する。既に起動した子プロセスには残るため、そのアプリも終了するとログを閉じる。
3. 無害な短い文字列で再現を試す。例えば `konnichiha`、Space → Enter、Space を押しながら別のキーを押して離す操作、フォーカス切り替え直後の入力。異常が出た時刻、押したキーの順序、見えた文字列、アプリを控える。
4. `%TEMP%\kakiume-wezterm.log` を確認する。行頭は `GetTickCount64()` のミリ秒値（OS起動からの経過時間）と `pid` / `tid`。

## 現在出力する項目

出力箇所は `adapters/windows/tsf.cpp` の `trace()` 呼び出し。

| 項目 | 内容 |
|---|---|
| `activate` / `activate_keys` / `activate_done` | サービス起動、キーフック登録のHRESULT、起動完了 |
| `activate_failed` / `activate_window_failed` | 起動または非同期更新ウィンドウ作成の失敗 |
| `deactivate` / `key_focus` / `pop_context` | サービス終了・フォーカス通知・コンテキスト離脱 |
| `key_dispatch` / `key_result` | 実際のキー配送と同期編集要求の結果。物理キーID、コアのキーコード、要求・編集のHRESULT、`consumed` |
| `native_message` | `PM_REMOVE` で取り出した全キー。`vk`・`up`・`lparam`・自己再送（`tagged`） |
| `native_skip` / `key_unmapped` | フォーカス不一致等で処理しなかった理由、またはコアに対応キーがなく無視したキー。IMM経由のアプリで `vk=229`（`VK_PROCESSKEY`）が `key_unmapped` になる場合は、スキャンコードからの復元が働いていない |
| `key_host_consumed` | 変換中の状態がないときの `VK_PROCESSKEY` 押下。ホストが先に確定済みのため処理せず、再送もしない |
| `composition_readback` | 変換中の文字列の書き込み直後にホストから読み返した結果（`match`）。トレース有効時のみの診断で、文字列は記録しない |
| `key_stale` | 解放が別ウィンドウへ移った等の古い押下状態を、次の押下時に破棄した記録。解放処理やLuaを合成しない |
| `core` | コアに実際に渡したイベントと結果。`ime`（0/1）、`kind=3` は押下、`kind=4` は解放。`code`、`mods`、`status`、`consumed`、文字列のバイト数、候補数、`sensitive`（パスワード・プライベート欄として履歴を記録しない状態）等を記録 |
| `learn_external_commit` | 変換中にホストが Enter を先に処理して確定した（`composition_terminated` → `key_host_consumed vk=13`）ため、その変換を学習した記録 |
| `edit_done` | ホストへの編集適用成功。`host_changed` と編集セッション処理時間 `ms` |
| `edit_failed` / `abort` | ホスト反映の失敗とセッション破棄。`hr` はHRESULT |
| `input_delivery_ready` / `input_delivery_failed` / `input_unhook_failed` | UIスレッドの実配送フック（`WH_GETMESSAGE`）の登録・解除結果 |
| `replay_send` / `replay_sent` | 編集ロック外の再送要求数と `SendInput` の送信数。`fresh=1` は、押したままのキーをリピートとして届かせないため、先頭にそのキーの解放を足したこと |
| `replay_bypass` | 取り出し時に自分のタグを確認した再送キーを、コアへ戻さずホストへ渡した記録。`vk`・`up` |
| `replay_failed` | `SendInput` の送信数不足。`sent` / `count` / Win32 `error` |
| `composition_terminated` | ホストからの未確定入力終了通知 |

遅延は `core` の `core_ms`（セッション準備とコア処理）、`edit_done` の `ms`（コア処理とホスト反映）、`key_result` の `ms`（同期編集要求全体）で切り分ける。キー解放時の処理開始までの時間は `key_dispatch` の押下・解放の時刻から確認する。`edit_done host_changed=0` は表示が変わらずホストへ書き込まなかった打鍵。`GetTickCount64()` は粗い分解能なので、記録上の0msはサブミリ秒を保証しない。画面描画の完了時刻は測定していない。候補の評価待ちは非同期なので、これらの数値と候補表示までの待ち時間を区別する。

非同期pollの表示更新では `core kind=0 code=0` を記録する。Luaは論理入力（既定は解放時。`trigger = "press"` のスクリプトでは、組み合わさらないキーの押下時）と対象コマンドのリピート時に実行する。`keyevent()` の呼び出しはbindingsの照合・適用結果で決まる。

特殊キーで `replay_send` と同じキーの `key_dispatch` が大量に循環する場合は、再送がコアへ再入している。正常な再送は `replay_bypass` を経てホストへ渡り、新しい再送を発生させない。再現時は無害な短い操作だけを行い、連打を避ける。

TSFのテスト通知・キー通知と `PM_NOREMOVE` は透過し、Luaを実行しない。押下・解放とも `PM_REMOVE` の実配送だけがコアへ入る。解放が別ウィンドウへ移った場合は合成せず、次の押下で `key_stale` として破棄する。`key_result` のHRESULTから編集ロックの失敗を確認できる。

常時ログでは文字・記号キーを `char` に伏せる。`KAKIUME_TRACE` を指定した場合も本文・変換候補の文字列は記録しないが、**仮想キーコード、プロセス ID、文字数などは記録する**。機密の入力は試さず、共有前にログを確認すること。ログのファイルへの同期書き込み自体も遅延に影響するため、再現するかどうかをログなしの場合とも比較する。

## 変換精度の測定

本物の（読み, 表記）の組を使って、設定ごとの一致率を比べられる（無視されるテストで、通常の `cargo test` では動かない）。

```
KAKIUME_PROBE_SETTINGS=settings.jsonc KAKIUME_PROBE_CASES=cases.tsv \
  cargo test --release accuracy_probe -- --ignored --nocapture
```

- `cases.tsv` は 1 行に `読み<TAB>表記`（3 列目以降は無視）。`KAKIUME_PROBE_LIMIT` で先頭 N 行だけ、`KAKIUME_PROBE_SHOW` で外れた例を N 件表示する。
- 読みはその設定のローマ字表に従って打鍵として入力する。変換結果がそのままの表記と一致した割合（ライブ結果・Space 後）と、辞書の上位 100 経路に表記が入る割合を出す。
- 履歴から正解を作るなら、学習はオフにして測る（履歴が自分自身の答えにならないように）。
- zenz を使う設定は、Windows など実モデルを動かせる環境で実行する。
