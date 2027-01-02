# アーキテクチャ

最終更新: v0.11.24-beta.3

## 目的

Kakiume は Windows と Ubuntu（fcitx5）で動作する日本語 IME とする。両環境で同じ設定ファイルと変換ロジックを使用し、変換性能と拡張性を重視する。

## 全体構成

```text
Windows TSF adapter (C++) ──┐
                            ├── C ABI ── Rust core
fcitx5 adapter (C++)        ┘
```

入力層はWindows TSFとfcitx5（下記「fcitx5 アダプタ」）。変換層は共通の一つとする。OS 固有の API は C++ のアダプタに閉じ込め、Rust コアは OS に依存しない。

### アダプタ（C++）

- OS からキー入力、フォーカス変更などを受け取り、共通のイベントに変換する。
- コアの結果を各環境の API へ反映する（未確定文字列、候補、確定文字列など）。
- 入力コンテキストの生成・破棄を OS 側のライフサイクルに対応させる。
- Windows では TSF、Ubuntu では fcitx5 と接続する。

### コア（Rust）

- 入力状態を管理し、ローマ字入力、編集、かな漢字変換、候補選択、確定を行う。
- 辞書検索や変換アルゴリズムを OS 非依存の部品として実装する。
- 共通の Lua 設定ファイルを読み込み、解釈する。設定と辞書は同じプロセスのコンテキスト間で共有する（[設定ファイル](../docs/configuration.md)）。
- 入力途中の文字列や選択中の候補は、入力コンテキストごとに独立させる。

### コア内の責務

| ファイル | 責務 |
|---|---|
| `core/src/lib.rs` | 入力コンテキスト、共通の文字出力、C ABI |
| `core/src/config.rs` | 設定・romajiデータの読み込み、キー名とコマンド定義 |
| `core/src/romaji_tsv.rs` | `romaji.tsv`（テキスト形式の文字変換表）を Lua の表に変換 |
| `core/src/keyboard.rs` | 打鍵認識（既定は解放時、`trigger = "press"` では組み合わさらないキーを押下時）、bindings、リピート、配送所有権・再送キュー |
| `core/src/keyscript.rs` | コンテキスト専用Lua VM、前後フック・keyevent、操作列の検証 |
| `core/src/input.rs` | 属性付き入力、ローマ字レンダリング、未完のローマ字の保持 |
| `core/src/composition.rs` | プレビュー、文節編集・選択・境界操作、共通の確定処理 |
| `core/src/modes.rs` | 辞書のモードの出入り、表のモードの読み・候補・選択、モード内の学習 |
| `core/src/neural.rs` / `neural/native.rs` | 非同期要求の管理、zenz による辞書下書きの検証・接頭辞修正（候補の並べ替えはしない）。学習済み範囲の修正は確信度の差で採否を決める |
| `core/src/learning.rs` | 変換履歴の記録・追記ジャーナル・プロセス間共有、辞書探索へのコスト補正、zenzの修正を抑える保護範囲 |
| `core/src/userdict.rs` | ユーザー辞書ファイルの読み書き、品詞から接続IDへの解決、セッション開始時の再読込 |
| `core/src/search.rs` | 読み対応を持つ共通の辞書ラティス探索（辞書語・ユーザー辞書の語・学習を同じラティスで扱う） |
| `core/src/restructure.rs` | 再構成可能な入力のグループ化、読みと固定表記の対応・探索制約 |
| `core/src/kanji.rs` | 読みなしで入れた漢字の読み（漢字 1 字＋かなの語から表を作り、その漢字を残す語を辞書から引く） |
| `core/src/dictionary.rs` | 辞書データ、取り込み、`.kdict` の読み書き |

Windowsの候補表示は `adapters/windows/candidate_window.h` で完成画像を作り、`UpdateLayeredWindow` で一括反映する。再表示時に古い候補や消去途中の背景を公開しない。`composition_text.h` は比較用のホスト読み取りを行わず、コアの未確定文字列を直接書き戻す。

`convert` と `restruct` は独立した属性。再構成可能な入力をまとめて辞書解析し、固定表記に反するノードをN-best枝刈りの前に除外する。読みと表記が異なる固定範囲は、表記が完全一致する辞書経路から分割可能な位置を得る。対応不明の内部は不可分に保つ。文節は元入力の属性付き読み範囲を保持し、伸縮時にも固定範囲と通常範囲の属性を引き継ぐ。

zenzと辞書フォールバックは共通の辞書探索・文節状態を使う。zenzは評価と再探索の制約を与える。`Dictionary::candidates*` / CLI問い合わせも同じ探索を呼び、結果を文字列として返す。

Enter、変換後の通常入力・キー出力・コード出力は、選択中の表記を共通の `finish()` で確定する。そこでプレビュー・元入力を消去し、保留中の推論を無効化する。カタカナへの切り替えとプレビュー採用も候補の優先選択処理を共用する。入力テストは `key_tests.rs`、非同期制御の回帰テストは `live_tests.rs` に分離している。

### 変換履歴の学習

確定はすべて `finish()` を通るので、そこで通常文節（固定表記・OR入力・保護範囲を含む文節を除く）の読みと表記を記録する。候補選択・カナ化した文節は手動、そのまま確定した文節は採用として扱う。手動は強く、採用は弱く上限付き（モデル自身の判断が際限なく強化されないため）。文節内の辞書語は常に弱い採用として別に記録し、他の文脈へ控えめに一般化する。時間減衰と負の学習は行わない。

学習は辞書ラティスのコスト補正として共通探索に入る。辞書語と一致する表記はその語のコストを下げ、文節・カタカナ等の辞書語でない表記は、同じ読みの辞書経路と同じ外側の品詞IDと内部コストを持つノードとして追加する（形は初回の探索時に計算する）。ライブ変換の下書き、Space の候補順、拡縮した文節、zenz の接頭辞修正後の再探索がすべて同じ補正を使う。

隣り合う2文節の組（前の文節の読み・表記と、次の文節の読み・表記）も同じレコードに記録する。組は1回の探索の中では2文節にまたがる1ノード（コスト＝両文節の形と接続コストから各文節と組の補正を引いたもの）として入り、結果では2つの文節片に戻すので文節区切りは変わらない。探索範囲の外にある前の文節（文節編集中のフォーカス文節の左隣）は `Lexicon.before` で渡し、先頭の文節にだけ組の補正を足す。どちらも経路の一部として扱うので、Viterbi/A* の最適性は保たれる。

zenz とは「学習が下書きを作り、zenz が検証する」分担にする。zenz は教師強制で下書きの全位置の logits を1回で得るので、下書きと食い違う位置をすべて列挙し、各位置の確信度の差（zenzの最良トークンと下書きトークンの logit 差）を付ける。学習を再現した範囲（文節・単語・文節の組）は保護範囲として最低限の差を持ち、それに満たない修正は採らずに次の食い違いを調べる。差が十分大きい修正（文脈上明らかな誤り）は従来どおり採用する。保護に必要な差は学習の強さに比例する。

語の登録（`register_word`）は、コアが読みと表記の候補を決め（入力中は読みだけ、文節編集中はフォーカス中の文節、確定直後はその文節。`registration_draft`）、`kakiume_take_registration` で1回だけ返す。アダプタは受け取ったら `kakiume-tool --register --reading … --surface …` を起動するだけで、ウィンドウは編集ツールのクレートにある（ユーザー辞書ファイルを直接読み書きする）。そのウィンドウには枠が無く、題名をドラッグして動かす。Windows では、素早いクリックの後も動かせるように、tauri-kit の `with_window_drag_fix` を入れる（tao の不具合 [tauri-apps/tao#1470](https://github.com/tauri-apps/tao/issues/1470) の回避。修正の [tauri-apps/tao#1472](https://github.com/tauri-apps/tao/pull/1472) を含む tao を使うようになったら外す）。

履歴の削除確認（`forget_last`）は、コアが問いを `kakiume_notice` で返し、次のキーを答えとして受ける。アダプタは各結果のあとに問いをキャレット付近へ表示・消去するだけでよい。

履歴は追記専用のテキストジャーナルで、確定1回が1レコード（一意ID付き）、忘却は対象IDの削除行。Windows ではIMEが各アプリのプロセスに読み込まれるため、各プロセスは読み込み済みの位置から差分を読んで反映し（新しいセッションの作成時・確定時・忘却時）、自分の行の再読込はIDで無視する。書き込みは1レコード1回の追記（履歴ページ用に確定した文字列全体を記録する `T` 行も同じ書き込みに含める。古い版は読み飛ばす）。途中で切れた行は読み飛ばす。パスワード・PIN・プライベート欄ではアダプタが `kakiume_set_sensitive` を設定し、記録しない。

学習履歴の編集（[Kakiume ツール](../docs/tool.md)）も同じジャーナルへの追記で行う。項目の削除行（その文節・組の寄与をすべての確定から除く）と全消去行もIDを持ち、各プロセスは差分読込で反映する。自分が書いた行は、書き込み直前まで読み込み済みなら読込位置を進めて再適用しない（削除後の確定が削除の再適用で消えないため）。

### ユーザー辞書と編集ツール

ユーザー辞書の語は辞書語と同じラティスの弧として入る（`search::Lexicon.user`）。品詞は辞書の品詞表（`.kdict` v4。Mozc は `id.def`、IPADIC は CSV の品詞列から作る）で接続IDへ解決し、コストは同じ読みの辞書語の最小コストより少し低くする。語を前半と後半に分けられる場合（`|` の指定、なければ辞書の語による自動分割）は、後半を「前半が直前の文節であるときだけ」入る弧として持ち（`userdict::Words::following`）、`Lexicon.before` と一致する先頭の文節で、同じ表記の辞書語には加点、なければ低コストの弧を足す。ファイルは編集ツールが一時ファイル経由で置き換え、各プロセスは新しいセッションの開始時にサイズと更新時刻が変わっていれば読み直す。

ツールの更新では、`tauri-plugin-update-restart` が保存して終了し、新しい版で戻す。残すのは、開いているページと、表・変換の未保存の編集（[`tool/src/lib/updateRestore.ts`](../tool/src/lib/updateRestore.ts)）。未保存の状態を足すときは、ここに登録する。保存した内容は新しい版が読むので、形は古い内容を読める変更のみにする。ダウンロードは中止して一時ファイルを削除する（[`tool/src-tauri/src/conversion.rs`](../tool/src-tauri/src/conversion.rs)）。単語登録のウィンドウは別のプロセスで、このプラグインを登録しない（保存した内容を受け取らず、Pinohub への応答もしない）。Linux は、fcitx5 を再起動してからツールを再起動する（[`tool/src/lib/updater.svelte.ts`](../tool/src/lib/updater.svelte.ts) の `afterInstall`）。

ツールのコマンドラインは `kakiume-tool [--page history|dictionary|romaji|symbols|bindings|modes|conversion|settings] [--settings <settings.jsonc>]`、単語登録のウィンドウは `kakiume-tool --register [--reading <ひらがな>] [--surface <表記>] [--settings <settings.jsonc>]`。メニューとアダプタがこれで起動する。起動済みのときは、開いているウィンドウを `--page` のページに切り替え、`--settings` は最初の起動のものを使う。

`tool/` の編集ツールはコアを Rust ライブラリとして使う独立した実行ファイル（Tauri。画面は Svelte と 3pino の ui-kit-web・design-system）で、IMEとは通信しない。`config::personal_files` で settings.jsonc からファイルの場所だけを読む（辞書・モデルは読み込まない）。Windows は TSF の入力モード言語バー項目（`adapters/windows/language_bar.h`）、fcitx5 は状態表示エリアの項目から起動し、どちらも `kakiume_ime_enabled` / `kakiume_set_ime_enabled` で あ/A の表示と切り替えを行う。

### 設定フォルダの配置

- 利用者のファイルは `user/`、Kakiume のファイルは `app/` に置く。`core/src/layout.rs` は、新旧両方の場所を探す。起動し続けるプロセスは、書くたびに場所を確かめる。
- 移すのはツールだけで、IME は移さない（`core/src/layout_move.rs`）。フォルダ内の改名だけで、コピー、上書き、削除はしない。移せない物は残し、次の起動で試す。
- 更新前の IME かツールが動いている間は移さない。Linux は削除済みのライブラリとツールを、Windows は使用中の以前の `releases/<id>` を調べる。そこに置いた新しいツールは、`register.ps1` が隣に作る `superseded` で、古い版が動いていると判断する。
- Pinohub の Sync は、`app/local/migration-state.json` に `sync` がある PC の Kakiume のみを同期する。ファイルが `user/`・`app/` にあるとき、IME は起動で、ツールは移した後に記録する（`core/src/data_dir.rs` の `record_sync`）。

## コアとアダプタの境界

Rust固有・C++固有の型を境界に公開せず、[`include/kakiume.h`](../include/kakiume.h) のC ABIを使用する。主要なAPIの抜粋：

```c
KakiumeContext *kakiume_context_create(void);
KakiumeContext *kakiume_context_create_with_settings(const char *path);
const char *kakiume_last_error(void);
void kakiume_context_destroy(KakiumeContext *);
KakiumeResult *kakiume_handle_physical_key(KakiumeContext *, const KakiumePhysicalKeyEvent *);
uint8_t kakiume_take_forward_event(KakiumeContext *, KakiumeForwardEvent *);
KakiumeResult *kakiume_poll(KakiumeContext *);
void kakiume_suspend(KakiumeContext *);
void kakiume_result_destroy(KakiumeResult *);
```

- アダプタは物理的な押下・解放とOSリピートを、正規キーコード・修飾マスク・不変の物理トークンへ変換する。透過した押下もコアへ渡す。「変換」「確定」等のコマンドはコアでbindingsとLuaから決める。
- 処理結果には消費フラグ、未確定文字列、候補、確定文字列等を含める。ホストへの適用成功後に再送キューを回収し、編集ロックの外でOSへ送信する。消費しなかった元イベントと再送イベントを二重配送しない。
- 境界での文字列のエンコーディングは UTF-8 とする。文字列や候補を含む戻り値の所有権は Rust 側に置き、専用の破棄関数で解放する。C++ 側が Rust のメモリを直接解放しない。
- Rust C ABIの主要処理はpanicを捕捉する。無効なポインタを渡さず、同一コンテキストを直列に扱うことが前提。Lua実行エラーは既存入力を復元し、`kakiume_last_error()` に記録する。

### 属性付き入力と固定表記

入力は未処理の `raw` と、通常／固定の `InputRun` 列（`InputText`）を保持する。連続入力のレンダリングも部分列を返し、文字列として平坦化するのは表示・確定のときだけ。コード出力は `TextOutput` で表記・変換可否・任意の読みを共通に持つ。固定範囲は入力規則の適用時に生成され、同じ表記の通常入力からは推測しない。

`restruct=false` の固定範囲は表記1件だけの内部文節として保持し、明示した読み（省略時はひらがな表記）を別の `fixed_reading` に持つ。読み・表記が辞書語と一致する場合、検索ラティスにはその語の全品詞バリエーションだけを許可する。固定範囲への侵入・横断・別表記・未知文字ノードは許可しない。前後の通常文節も同じラティスで接続コストと境界ペナルティを評価し、A*の全文経路からフォーカス文節の表記だけを抽出・重複除去して候補にする。通常文節の境界もノードが横断しない。辞書に一致しない固定語は文脈窓の境界で、窓に既知の固定語がなければ独立検索を使う。周囲の通常文節は検索時には自由で、手動選択した表記を制約にはしていない。

フォーカス移動は固定範囲を飛ばし、文節拡縮は固定範囲の文字を取り込まない。変換前の入力は残すため、取消で属性を復元できる。C ABI の変更は不要で、アダプタには全文表示・通常文節の候補・フォーカス範囲だけを渡す。

### Lua のキー制御

`Settings` はキー制御スクリプトのソースと名前だけを共有し、Lua VMは入力コンテキストごとに保持する。`romaji.tsv` は文字表（テキスト。`core/src/romaji_tsv.rs` が Lua の表と同じ内容に変換して、同じローダー・検査で読む）、`bindings.tsv` はキーの割り当て（`core/src/bindings_tsv.rs`、`context<TAB>キー<TAB>コマンド`）、`keyevent` は関数・フック・独自状態の定義に分離する。仕様は [keyevent.md](../docs/keyevent.md)。

物理キーは押下順と配送所有権を保持し、解放時に主キーと修飾キーを確定する。bindings を先に照合し、before → 適用 → after → 必要なら default / keyevent の順に操作する。Lua関数は操作列を生成し、一つの論理入力全体でエラーがあれば編集・確定・再送を破棄する。Lua変数と先に透過したOSイベントは巻き戻さない。リピートはコマンド固有で、bindings 経由だけに許可する。

[辞書のモード](../docs/modes.md)の表のモードは、一覧で候補を選んでいる間は `conversion`、打っている間は `input` のコンテキストになる。打っている間に候補を表示していると、`input` に割り当てが無く文字にならないキーは、`conversion` の `candidate_next`・`candidate_prev` を bindings の照合結果にする。`passthrough` の判定、押下時の処理、長押しは同じ照合結果を使う。一覧に入ったキーの長押しは、`conversion` のリピートとして続ける。

C ABIは物理トークン付き入力と再送イベント取得APIを公開する。Windows はUIスレッドだけの `WH_GETMESSAGE` で、実際に取り出したキーメッセージ（`PM_REMOVE`）の押下・解放をその場で処理する。Windowsはハードウェアメッセージの受理時にキューの付加情報を設定し、その後 `WH_GETMESSAGE` を呼ぶ。このため `GetMessageExtraInfo()` はこのメッセージ自身の値で、自分の再送タグを持つものはコアへ戻さずホストへ通す。他アプリの合成入力や同じキーの実入力は通常どおり処理する。グローバルフックは使わない。TSFのキーコールバックと `PM_NOREMOVE` は透過する。編集成功後・編集ロックの外で再送する。キー解放を欠落しても、復旧で論理入力を捏造しない。これらのGUI配送はビルド・単体検証と分けて実アプリで確認する。

### zenz と非同期ライブ変換

標準は `zenz` バックエンド＋ライブ変換。設定と準備は [zenz とライブ変換](../docs/zenz.md)。モデル未配置時は辞書評価へ戻す。`core/src/neural.rs` がモデルごとの共有ワーカー・最新要求への集約・世代付き応答を管理し、`neural/native.rs` がバージョン固定した llama.cpp で GGUF を評価する。入力はローカル処理し、IME はモデルを自動取得しない（取得は Kakiume ツールの操作で行う）。

モデルはモデルのファイルと実行条件ごとのワーカーで遅延ロードする。要求はそのコンテキストの設定を持つ。コンテキストごとの待機要求は最新1件へ集約し、世代が異なる結果を捨てる。UI スレッドで推論せず、入力セッションの切替で推論終了を待たない。DLL アンロード後にワーカーが残らないよう、最後のコンテキストの破棄時は実行中の推論・ロードの終了を待つ。Windows は有効中のサービスごとに待機用コンテキストを保持する。

`gpt2-small-japanese-char` という pre-tokenizer 名は、azooKey 側の実装と同じ GPT-2 BPE 設定へロード時に別名解決し、モデルファイルやトークン ID は書き換えない。ASCII スペースはモデル評価時のみ全角空白へ正規化し、CR/LF は除く（表示は変えない）。正規化で内容が変わる候補は接頭辞修正をしない。接頭辞制約は UTF-8 の途中で終わる BPE トークンにも対応する。左文脈は末尾128文字、右文脈は先頭128文字まで、モデル評価はプロンプト・候補・EOS の合計512トークンまで。辞書検索は256読み文字まで。

参考: [Zenzai の方式解説](https://zenn.dev/azookey/articles/ea15bacf81521e)、[公式のモデル形式・文脈仕様](https://github.com/azooKey/AzooKeyKanaKanjiConverter/blob/main/Docs/zenzai.md)。

`search::Candidate` は表記と辞書経路の読み文字範囲・境界情報を持つ。接頭辞修正では読みラティスとバイト接頭辞オートマトンの積を探索する。モデルが示した不正な読みの表記は採用しない。ライブプレビューは通常入力・文節編集とは別に保持し、Space で対応する結果を編集用文節へ引き継ぐ。手動選択済みの文節には遅延結果を適用せず、他文節の表示も変えない。固定入力とOR入力は元の属性を保持する。

C ABI に `kakiume_poll` / `kakiume_has_pending` / `kakiume_suspend` を追加。poll の結果に commit やキー消費はなく、同じ UI スレッドで適用する。Windows は推論待ちのフォーカス中 composition がある間だけ16msタイマーを動かし、TSF 編集を要求する。取消・確定・フォーカス喪失・文節操作で古い応答を無効化し、retired セッションを再生成しない。ワーカーはコアやOSの生ポインターを参照せず、いずれかのコンテキストが残る間はモデルごと保持する。最後のコンテキストの破棄時に join する。

## fcitx5 アダプタ

`adapters/fcitx5/`（C++20）は、fcitx5 のキー・プリエディット・候補ウィンドウとコア（`libkakiume_core.so`）の間の変換を行う。

- 押下・解放を `kakiume_handle_physical_key` へ渡す。物理トークンは X キーコード。キーシンボルを[キー名](../docs/key-names.md)のコードへ変換し（英字は大文字、記号は配列解決後の文字、円記号は `Yen`）、変換できないキー（デッドキー・CapsLock 等）はアプリに任せる。
- コアが消費したキーのみ fcitx5 へ「処理済み」を返す。解放まで保留した押下は、`kakiume_take_forward_event` の再送を `forwardKey` でアプリへ返す（fcitx5 は再送を IME へ再配送しない）。
- 確定文字列は `commitString`、未確定文字列は `clientPreedit`（非対応クライアントでは UI 側 preedit）。フォーカス文節は `HighLight`＋`Underline`、他は `Underline`。preedit のカーソルは変換中はフォーカス文節の先頭、入力中は末尾に置く。
- 候補はフォーカス文節の候補を10件ずつ表示し、選択位置はコアの値に合わせる。
- 候補ウィンドウは fcitx5 の `InputPanel` に入れる。frontend が `wayland` で接続に `zwp_input_panel_v1`（KWin）がある入力欄は、`setCustomInputPanelCallback` で Kakiume の窓（`candidate_window.h`）が描き、ほかは fcitx5 の窓が表示する。窓は fcitx5 の wayland モジュールの接続に置く。その接続では fcitx5 がポインタの入った surface の user data を自分の物として読むため、窓はポインタを受けず、surface に listener を付けない。
- 候補ウィンドウに反映する共通のテーマは、コア（`core/src/theme.rs`）が `~/.3pino-works/shared` を入力の開始時に読み、`kakiume_shared_theme` で渡す（Windows の窓も同じ）。テーマの変数の初期値は `theme_tokens.css`（design-system の `tokens.css` の写し）。
- `kakiume_has_pending` が真の間、イベントループのタイマーで16msごとに `kakiume_poll` を呼び、フォーカス中のコンテキストのみ更新する。
- 入力コンテキストごとにコアのコンテキストを持つ。zenz のワーカーとモデルは、常駐コンテキストを1つ保持して共有する。
- `reset`（フォーカス喪失・入力メソッド切替）は、未確定があればコアのコンテキストを作り直して破棄する。なければ保留中の物理キーを取り消して `kakiume_suspend` する。IME のオン／オフ状態は作り直したコンテキストへ引き継ぐ。新しい入力コンテキストはオフで始まる。
- 状態表示エリアの項目は1つ（モードのロゴ）。パネル（KDE の kimpanel）は項目ごとのクリックが1種類で、メニューを持つ項目はクリックでメニューを開くため、ツールのメニューは `kakiume-tool.desktop` のアクションに置く。ツールは `<prefix>/bin/kakiume-tool` を絶対パスで起動する。

### fcitx5 の再起動

アドオンの .so は fcitx5 のプロセスに読み込まれるので、更新は再起動で反映する（[`tool/src-tauri/src/ime.rs`](../tool/src-tauri/src/ime.rs)。`ReloadConfig`（`fcitx5-remote -r`）は fcitx5 自体の設定のみ）。保存した内容の反映には再起動しない（[変更の反映](#変更の反映)）。

- KWin が接続した fcitx5 は自分で再起動できない（`CanRestart` が偽）。KWin が起動した子プロセス（環境変数 `WAYLAND_SOCKET` がある）も、Fcitx 5 Wayland Launcher が D-Bus でソケットを渡した fcitx5（親は KWin でない）も同じ。このうち KWin の仮想キーボード（`org.kde.kwin.VirtualKeyboard` の `enabled`）が入のものは、仮想キーボードを切って入れ直す。
  - 入れる前に、残った fcitx5 を `Controller1.Exit` で終わらせる（`fcitx5 -k`、切っている間に `fcitx5-remote` などで D-Bus が起動したもの）。残ると KWin の fcitx5 が起動できない。
  - 成功は、新しい fcitx5 が現れて `CanRestart` が偽（KWin に接続した）になること。Launcher はソケットを少し遅れて渡すので、期限まで待って判定する。接続していなければ、2 回まで入れ直す。
  - KWin は入・切を `kwinrc` に保存するので、切ったあとは入ったことを確認するまで入れ直す。切る前に印（`~/.3pino-works/kakiume/app/local/virtual-keyboard-off`）を残し、入を確認したら消す。途中で強制終了されて印が残り、切のままなら、次の再起動かツールの起動で入れる。仮想キーボードが「なし」（`available` が偽）なら入れない。
- KWin が接続していない fcitx5（X11・GNOME・sway）は D-Bus の `Controller1.Restart`。fcitx5 が `fcitx5 -r` を起動して入れ替わる。前のプロセスが終わり新しい fcitx5 が現れることを確認する。fcitx5 が動いていなければ何もしない。
- 再起動はロック（`app/local/reload.lock`）で 1 つずつ行う。ツールの画面からの再起動は、同じプログラムを `--reload-ime` で起動して行う（途中でウィンドウを閉じても止まらない）。
- `kakiume-tool --reload-ime` の終了コード（0、3、1・4・5、オプションの無い版は 2）は Pinohub が読む（0 と 2 以外は手での再起動が必要）。変えるときは Pinohub の `apps/after_install.rs` も変える。
- ツールは、fcitx5 の `/proc/<pid>/maps` に削除済みの `kakiume.so`・`libkakiume_core.so` があれば、更新前の版のままと判断し、自動で再起動する（起動ごとに 1 回）。

## 変更の反映

Windows と Linux で同じ（[`core/src/reload.rs`](../core/src/reload.rs)）。ファイルの監視や定期確認はせず、何も打っていないコンテキストにキーが来たとき、設定フォルダと設定が名前を挙げるファイルの長さと時刻を比べる。

- 変わっていれば設定を読み直し、コンテキストを作り直す。読めない内容なら前の設定のままにする。
- 辞書のファイルが同じなら読み込んだ辞書を使い続ける。違う場合は別スレッドで読み込み、読み終わるまで前の辞書を使う。入れ替えの間は両方がメモリに載る。
- ワーカーはモデルが同じ間は共有する。別のモデルになったら、前のワーカーは使うコンテキストが無くなると終了する。
- アダプタは `kakiume_settings_generation` が変わったら、ほかのコンテキストにも `kakiume_context_follow` を呼ぶ。前の辞書やモデルを持ち続けるコンテキストを残さない。
- Windows は、設定を読めないままでも TSF を有効にする。読めるようになれば、アプリを再起動せずに入力できる。

## ビルドと検証方針

Rust コアは `staticlib` と `cdylib` としてビルドできる。C++ テストと Windows アダプタは `cdylib` を使用する（`staticlib` は Lua のネイティブライブラリの追加リンクが必要）。公開 C ヘッダーは `include/kakiume.h` で管理する。C ABI 経由で「入力 → 未確定文字列 → 確定」を確認する C++ テストプログラムは `tests/ffi_smoke.cpp` に置く。

検証はコアの単体テスト、C ABIのC++スモーク、Windowsのキーマッピング・表示属性の単体検査、実GGUF・実辞書による変換検査、実アプリのGUI検証に分ける。ビルドやC ABIが成功してもGUIのキー配送を確認したことにはならない。fcitx5はプロセス内の実fcitx5＋testfrontendで検証する。手順は [ビルドと検証](build.md)。

### アダプタの入力配送

TSFやfcitx5と共通コアを接続する実装資料。Lua設定を編集する際はキー制御APIを使う。

- `kakiume_handle_physical_key` に押下・解放・OSリピートを渡す。`physical` は同じ押下から解放まで不変のトークン。透過したイベントも追跡用に渡す。
- `kakiume_would_consume` はLuaを実行しない配送前の問合せ。実入力のコールバックで論理入力を処理する。
- ホスト編集が成功した後で `kakiume_take_forward_event` を順に回収し、編集ロックの外でOSへ配送する。再送へタグを付けて再捕捉を防ぐ。
- フォーカス喪失は `kakiume_suspend`、欠落した解放は `kakiume_cancel_physical_key` で終了させる。
- `kakiume_handle_key` はコードで押下を識別する3フィールドAPI。修飾マスクだけを渡す場合、OS修飾同士の物理押下順は復元できない。
- `TEXT` は復号済み文字。IMEオン・修飾なしでbefore → after → keyeventを処理し、bindings照合は行わない。物理入力と重複送信しない。
- Spaceによる変換開始は最新ライブ結果の到着を待つ。`kakiume_has_pending` が真の間UIスレッドでpollし、返された候補とフォーカス範囲を適用する。待機中の編集・確定・取消・フォーカス喪失で要求を失効させる。

型・所有権の詳細は [`include/kakiume.h`](../include/kakiume.h)。

## 現在の実装範囲

文字表はユーザーが `romaji` に全体を定義する。コピー用の全規則例を `examples/romaji.tsv` に置く。キー制御の標準は同梱の `examples/keyevent.lua`。物理入力は解放順で論理入力にまとめ、IMEオン中はbindings → before → コマンド → after → 必要ならdefault / keyeventで処理する（標準スクリプトは `trigger = "press"` で、組み合わさらないキーは押下時に処理する）。IMEオフ中はそのcontextのbindingsとホスト配送だけを処理する。

`TEXT` は復号済み文字の入力 API であり、bindings照合はせず、IMEオン・修飾なしの場合にだけフックとkeyeventへ渡す。Space等の編集操作は物理APIで渡す。未完・未認識のローマ字は表示に残し、`n` の確定・`kk` の促音はromaji表で処理する。標準Backspaceは元の入力を削除し、OR範囲は不可分として丸ごと消す。

Windows TSF アダプタは `adapters/windows/` にある。コアの標準経路は、事前コンパイル済み辞書の読みラティスを zenz で評価・修正するライブ変換。キー操作は `bindings.tsv` のコンテキスト別bindingsとLua制御スクリプトの関数で定義する。Windowsには候補ポップアップ・TSF表示属性・非同期更新・キー再送がある。変換履歴の学習は下記「変換履歴の学習」。ライブプレビューを引き継ぐ場合は辞書経路から文節を自動生成する。IPADIC CSVまたはMozc OSSテキスト辞書＋接続行列から作るバージョン付きポータブル辞書のCLIを追加し、両OSのコアから読み込める。複数の辞書は先頭を基準にコスト尺度を調整して統合する。Mozcモデルには互換 segmenter.dat を任意で同梱でき、境界フラグに応じた接頭・接尾ペナルティを全文候補のコストへ加える。`core/src/search.rs` は読みのラティスを構築し、前向きViterbi（位置ごとに上位64ノードへ枝刈り）と後ろ向きA*で異なる全文候補を列挙する。未知文字ノードは辞書語と並列に追加。CLI の `query-boundary` は指定位置をまたぐノードを除外し、Mozc境界データがあれば許可される品詞遷移だけを残す。IMEの文節編集では複数の読み区間ごとに独立した検索を行い、文節ごとの候補・選択・フォーカスを Rust コアが保持する。Rust の結果にはフォーカス中の文節のUTF-8バイト範囲を付け、Windows TSF はその部分だけ変換中の表示属性、それ以外は入力中の表示属性を付ける。文節間のコスト共有は既知の固定語を含む文脈範囲でのみ行う。一般の独立文節間の辞書コスト共有は未実装。ライブプレビュー経路の境界は編集用文節へ引き継ぐ。取消後の再変換には同じ入力の編集済み境界を復元し、ライブ変換も再開する。候補ウィンドウはフォーカス評価の終了後に表示し、公開済みの候補列を再評価で差し替えない。
