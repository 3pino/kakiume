; Tauri の NSIS インストーラーのフック: IME 本体（TSF の DLL）の登録と解除。
; 入れるファイルは、tauri.windows-release.conf.json の resources（x64/・x86/・register.ps1）と、本体の kakiume-tool.exe。
; 登録は、同梱の register.ps1 が行う（DLL を %LOCALAPPDATA%\kakiume\releases\<id> へ複製して、そこを登録する。
; 使用中の DLL を上書きしないため、アプリを開いたままでも更新できる）。
; インストーラーは 32 ビットのプロセスなので、64 ビットの PowerShell を使うには、ファイルシステムのリダイレクトを切る
; （切らないと System32 が SysWOW64 に化け、x64 の登録が 32 ビット側に入る）。
!include "LogicLib.nsh"
!include "x64.nsh"

; 引数: arch（x64 か x86）。失敗しても、インストール（解除）は続ける。画面（/S でないとき）には出す。
!macro KAKIUME_REGISTER_RUN arch flag
  ${DisableX64FSRedirection}
  nsExec::ExecToStack '"$WINDIR\System32\WindowsPowerShell\v1.0\powershell.exe" -NoProfile -ExecutionPolicy Bypass -File "$INSTDIR\register.ps1" -Arch ${arch} ${flag}'
  Pop $0
  Pop $1
  ${EnableX64FSRedirection}
  DetailPrint "register.ps1 -Arch ${arch} ${flag}: $0 $1"
  ${If} $0 != 0
    MessageBox MB_OK|MB_ICONEXCLAMATION "kakiume の登録（${arch} ${flag}）に失敗しました。$\r$\n$\r$\n$1$\r$\n$\r$\n手動では、$INSTDIR の register.ps1 を管理者の PowerShell で実行してください。" /SD IDOK
  ${EndIf}
!macroend

!macro NSIS_HOOK_POSTINSTALL
  ; 先に x64、続けて 32 ビットのアプリ用の x86（x86 は x64 のツールを使う）
  !insertmacro KAKIUME_REGISTER_RUN x64 ""
  !insertmacro KAKIUME_REGISTER_RUN x86 ""
  ; %USERPROFILE%\.kakiume を .3pino-works\kakiume へ移す（画面なし。できないときは元の場所のまま使い、ツールの起動で再び試す）。
  ; インストーラーは管理者で動くので、ファイルの持ち主がずれないよう、サインインしているユーザーの権限で実行する。
  nsis_tauri_utils::RunAsUser "$INSTDIR\kakiume-tool.exe" "--migrate"
!macroend

!macro NSIS_HOOK_PREUNINSTALL
  ; x86 を先に（x86 のコピーは x64 のフォルダの下にあるので）
  !insertmacro KAKIUME_REGISTER_RUN x86 "-Unregister"
  !insertmacro KAKIUME_REGISTER_RUN x64 "-Unregister"
!macroend
