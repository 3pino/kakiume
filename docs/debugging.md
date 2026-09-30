# Windows TSF の入力トレース

キー入力が消える・遅れる場合、まず **WezTerm とメモ帳で同じキー列**を比べる。ログ取得は明示的な環境変数を設定したプロセスだけで有効になる。通常時はファイルを作らない。

1. アプリを完全に終了する（WezTerm は既存の GUI / mux プロセスも終了する）。新しい DLL を読み込ませる。
2. PowerShell からアプリを起動する。例：

   ```powershell
   $env:KAKIUME_TRACE = Join-Path $env:TEMP 'kakiume-wezterm.log'
   Remove-Item $env:KAKIUME_TRACE -ErrorAction SilentlyContinue
   Start-Process wezterm-gui.exe  # PATH にない場合は wezterm-gui.exe のフルパスを指定
   ```

   メモ帳でも同じようにログファイル名を変え、`Start-Process notepad.exe` で起動する。環境変数は PowerShell を閉じればそのシェルからの新規プロセスには引き継がれなくなる。既存のアプリに変数を設定しても有効にならない。ログファイルが作られない場合は、WezTerm の既存プロセスが残っていないか、kakiume が選択されているか、指定先に書き込めるかを確認する。
3. 無害な短い文字列で再現を試す。例えば `konnichiha`、Space → Enter、Space を押しながら別のキーを押して離す操作、フォーカス切り替え直後の入力。異常が出た時刻、押したキーの順序、見えた文字列、アプリを控える。
4. `%TEMP%\kakiume-wezterm.log` の該当時刻の前後を確認する。`test` / `dispatch` は TSF の通知（ホストによってはキーアップが `test` のみ）。`test up=1` の `physical` は物理キー状態、`dispatch up=1` は解放を実際に処理した記録。`request` / `request_done` は編集要求、`core` は変換エンジンの結果、`edit_failed` はホストへの反映失敗、`held_check` / `synth_release` は離されたキーの復旧、`composition_terminated` はホスト側からの変換終了を表す。`request_done` の `hr` / `edit_hr` が 0 以外なら編集ロックの失敗が疑われる。`ms` は編集セッション、`request_ms` は編集要求全体の処理時間（ミリ秒）。

ログには本文・変換候補の文字列は記録しないが、**キーコード、プロセス ID、文字数などは記録する**。機密の入力は試さず、共有前にログを確認すること。ログのファイルへの同期書き込み自体も遅延に影響するため、再現するかどうかをログなしの場合とも比較する。
