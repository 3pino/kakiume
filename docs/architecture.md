# アーキテクチャ

## 目的

kakiume は Windows と Ubuntu（fcitx5）で動作する日本語 IME とする。両環境で同じ設定ファイルと変換ロジックを使用し、変換性能と拡張性を重視する。

## 全体構成

```text
Windows TSF adapter (C++) ──┐
                            ├── C ABI ── Rust core
fcitx5 adapter (C++)        ┘
```

入力層はWindows TSFとfcitx5（[fcitx5.md](fcitx5.md)）を実装済み。変換層は共通の一つとする。OS 固有の API は C++ のアダプターに閉じ込め、Rust コアは OS に依存しない。

### アダプター（C++）

- OS からキー入力、フォーカス変更などを受け取り、共通のイベントに変換する。
- コアの結果を各環境の API へ反映する（未確定文字列、候補、確定文字列など）。
- 入力コンテキストの生成・破棄を OS 側のライフサイクルに対応させる。
- Windows では TSF、Ubuntu では fcitx5 と接続する。

### コア（Rust）

- 入力状態を管理し、ローマ字入力、編集、かな漢字変換、候補選択、確定を行う。
- 辞書検索や変換アルゴリズムを OS 非依存の部品として実装する。
- 共通の Lua 設定ファイルを読み込み、解釈する。設定と辞書は同じプロセスのコンテキスト間で共有する（`docs/configuration.md`）。
- 入力途中の文字列や選択中の候補は、入力コンテキストごとに独立させる。

### コア内の責務

| ファイル | 責務 |
|---|---|
| `core/src/lib.rs` | 入力コンテキスト、共通の文字出力、C ABI |
| `core/src/config.rs` | 設定・romajiデータの読み込み、キー名とコマンド定義 |
| `core/src/keyboard.rs` | 打鍵認識（既定は解放時、`trigger = "press"` では組み合わさらないキーを押下時）、bindings、リピート、配送所有権・再送キュー |
| `core/src/keyscript.rs` | コンテキスト専用Lua VM、前後フック・keyevent、操作列の検証 |
| `core/src/input.rs` | 属性付き入力、ローマ字レンダリング、未完のローマ字の保持 |
| `core/src/composition.rs` | プレビュー、文節編集・選択・境界操作、共通の確定処理 |
| `core/src/neural.rs` / `neural/native.rs` | 非同期要求の管理、zenz による辞書下書きの検証・接頭辞修正（候補の並べ替えはしない） |
| `core/src/search.rs` | 読み対応を持つ共通の辞書ラティス探索 |
| `core/src/restructure.rs` | 再構成可能な入力のグループ化、読みと固定表記の対応・探索制約 |
| `core/src/dictionary.rs` | 辞書データ、取り込み、`.kdict` の読み書き |

Windowsの候補表示は `adapters/windows/candidate_window.h` で完成画像を作り、`UpdateLayeredWindow` で一括反映する。再表示時に古い候補や消去途中の背景を公開しない。`composition_text.h` は比較用のホスト読み取りを行わず、コアの未確定文字列を直接書き戻す。

`convert` と `restruct` は独立した属性。再構成可能な入力をまとめて辞書解析し、固定表記に反するノードをN-best枝刈りの前に除外する。読みと表記が異なる固定範囲は、表記が完全一致する辞書経路から分割可能な位置を得る。対応不明の内部は不可分に保つ。文節は元入力の属性付き読み範囲を保持し、伸縮時にも固定範囲と通常範囲の属性を引き継ぐ。

zenzと辞書フォールバックは共通の辞書探索・文節状態を使う。zenzは評価と再探索の制約を与える。`Dictionary::candidates*` / CLI問い合わせも同じ探索を呼び、結果を文字列として返す。

Enter、変換後の通常入力・キー出力・コード出力は、選択中の表記を共通の `finish()` で確定する。そこでプレビュー・元入力を消去し、保留中の推論を無効化する。カタカナへの切り替えとプレビュー採用も候補の優先選択処理を共用する。入力テストは `key_tests.rs`、非同期制御の回帰テストは `live_tests.rs` に分離している。

## コアとアダプターの境界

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

- アダプターは物理的な押下・解放とOSリピートを、正規キーコード・修飾マスク・不変の物理トークンへ変換する。透過した押下もコアへ渡す。「変換」「確定」等のコマンドはコアでbindingsとLuaから決める。
- 処理結果には消費フラグ、未確定文字列、候補、確定文字列等を含める。ホストへの適用成功後に再送キューを回収し、編集ロックの外でOSへ送信する。消費しなかった元イベントと再送イベントを二重配送しない。
- 境界での文字列のエンコーディングは UTF-8 とする。文字列や候補を含む戻り値の所有権は Rust 側に置き、専用の破棄関数で解放する。C++ 側が Rust のメモリを直接解放しない。
- Rust C ABIの主要処理はpanicを捕捉する。無効なポインタを渡さず、同一コンテキストを直列に扱うことが前提。Lua実行エラーは既存入力を復元し、`kakiume_last_error()` に記録する。

### 属性付き入力と固定表記

入力は未処理の `raw` と、通常／固定の `InputRun` 列（`InputText`）を保持する。連続入力のレンダリングも部分列を返し、文字列として平坦化するのは表示・確定のときだけ。コード出力は `TextOutput` で表記・変換可否・任意の読みを共通に持つ。固定範囲は入力規則の適用時に生成され、同じ表記の通常入力からは推測しない。

`restruct=false` の固定範囲は表記1件だけの内部文節として保持し、明示した読み（省略時はひらがな表記）を別の `fixed_reading` に持つ。読み・表記が辞書語と一致する場合、検索ラティスにはその語の全品詞バリエーションだけを許可する。固定範囲への侵入・横断・別表記・未知文字ノードは許可しない。前後の通常文節も同じラティスで接続コストと境界ペナルティを評価し、A*の全文経路からフォーカス文節の表記だけを抽出・重複除去して候補にする。通常文節の境界もノードが横断しない。辞書に一致しない固定語は文脈窓の境界で、窓に既知の固定語がなければ独立検索を使う。周囲の通常文節は検索時には自由で、手動選択した表記を制約にはしていない。

フォーカス移動は固定範囲を飛ばし、文節拡縮は固定範囲の文字を取り込まない。変換前の入力は残すため、取消で属性を復元できる。C ABI の変更は不要で、アダプターには全文表示・通常文節の候補・フォーカス範囲だけを渡す。

### Lua のキー制御

`Settings` はキー制御スクリプトのソースと名前だけを共有し、Lua VMは入力コンテキストごとに保持する。`romaji.lua` は文字表、`keyevent` は関数・bindings・独自状態の定義に分離する。仕様は [keyevent.md](keyevent.md)。

物理キーは押下順と配送所有権を保持し、解放時に主キーと修飾キーを確定する。bindings を先に照合し、before → 適用 → after → 必要なら default / keyevent の順に操作する。Lua関数は操作列を生成し、一つの論理入力全体でエラーがあれば編集・確定・再送を破棄する。Lua変数と先に透過したOSイベントは巻き戻さない。リピートはコマンド固有で、bindings 経由だけに許可する。

C ABIは物理トークン付き入力と再送イベント取得APIを公開する。Windows はUIスレッドだけの `WH_GETMESSAGE` で、実際に取り出したキーメッセージ（`PM_REMOVE`）の押下・解放をその場で処理する。Windowsはハードウェアメッセージの受理時にキューの付加情報を設定し、その後 `WH_GETMESSAGE` を呼ぶ。このため `GetMessageExtraInfo()` はこのメッセージ自身の値で、自分の再送タグを持つものはコアへ戻さずホストへ通す。他アプリの合成入力や同じキーの実入力は通常どおり処理する。グローバルフックは使わない。TSFのキーコールバックと `PM_NOREMOVE` は透過する。編集成功後・編集ロックの外で再送する。キー解放を欠落しても、復旧で論理入力を捏造しない。これらのGUI配送はビルド・単体検証と分けて実アプリで確認する。

### zenz と非同期ライブ変換

標準は `zenz` バックエンド＋ライブ変換。設定と準備は `docs/zenz.md`。モデル未配置時は辞書評価へ戻す。`core/src/neural.rs` が設定ごとの共有ワーカー・最新要求への集約・世代付き応答を管理し、`neural/native.rs` がバージョン固定した llama.cpp で GGUF を評価する。入力はローカル処理し、モデルを自動取得しない。

`search::Candidate` は表記と辞書経路の読み文字範囲・境界情報を持つ。接頭辞修正では読みラティスとバイト接頭辞オートマトンの積を探索する。モデルが示した不正な読みの表記は採用しない。ライブプレビューは通常入力・文節編集とは別に保持し、Space で対応する結果を編集用文節へ引き継ぐ。手動選択済みの文節には遅延結果を適用せず、他文節の表示も変えない。固定入力とOR入力は元の属性を保持する。

C ABI に `kakiume_poll` / `kakiume_has_pending` / `kakiume_suspend` を追加。poll の結果に commit やキー消費はなく、同じ UI スレッドで適用する。Windows は推論待ちのフォーカス中 composition がある間だけ16msタイマーを動かし、TSF 編集を要求する。取消・確定・フォーカス喪失・文節操作で古い応答を無効化し、retired セッションを再生成しない。ワーカーはコアやOSの生ポインターを参照せず、いずれかのコンテキストが残る間はモデルごと保持する。最後のコンテキストの破棄時に join する。

## ビルドと検証方針

Rust コアは `staticlib` と `cdylib` としてビルドできる。C++ テストと Windows アダプターは `cdylib` を使用する（`staticlib` は Lua のネイティブライブラリの追加リンクが必要）。公開 C ヘッダーは現段階では `include/kakiume.h` で管理し、将来 `cbindgen` による生成に移行する。C ABI 経由で「入力 → 未確定文字列 → 確定」を確認する C++ テストプログラムは `tests/ffi_smoke.cpp` に置く。

検証はコアの単体テスト、C ABIのC++スモーク、Windowsのキーマッピング・表示属性の単体検査、実GGUF・実辞書による変換検査、実アプリのGUI検証に分ける。ビルドやC ABIが成功してもGUIのキー配送を確認したことにはならない。fcitx5はプロセス内の実fcitx5＋testfrontendで検証し、実アプリのGUI検証は未実施。

### アダプターの入力配送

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

文字表はユーザーが `romaji` に全体を定義する。コピー用の全規則例を `examples/romaji.lua` に置く。キー制御の標準は同梱の `examples/keyevent.lua`。物理入力は解放順で論理入力にまとめ、IMEオン中はbindings → before → コマンド → after → 必要ならdefault / keyeventで処理する。IMEオフ中はそのcontextのbindingsとホスト配送だけを処理する。

`TEXT` は復号済み文字の入力口であり、bindings照合はせず、IMEオン・修飾なしの場合にだけフックとkeyeventへ渡す。Space等の編集操作は物理APIで渡す。未完・未認識のローマ字は表示に残し、`n` の確定・`kk` の促音はromaji表で処理する。標準Backspaceは元の入力を削除し、OR範囲は不可分として丸ごと消す。

```sh
cargo test --manifest-path core/Cargo.toml
cargo build --manifest-path core/Cargo.toml
c++ -std=c++17 -pthread -Iinclude tests/ffi_smoke.cpp core/target/debug/libkakiume_core.so -Wl,-rpath,"$PWD/core/target/debug" -o /tmp/kakiume-ffi-smoke
/tmp/kakiume-ffi-smoke
```

Windows TSF の試作アダプターを `adapters/windows/` に追加した。コアの標準経路は、事前コンパイル済み辞書の読みラティスを zenz で評価・修正するライブ変換。キー操作はLua制御スクリプト内のコンテキスト別bindingsと関数で定義する。Windowsには候補ポップアップ・TSF表示属性・非同期更新・キー再送を実装した。現在のWindows版はビルド・C ABI・実モデル変換・TSF管理下の起動を検証済みだが、解放時制御と再送等のGUI検証は別に必要。手順は `docs/windows.md` を参照。学習は未実装。ライブプレビューを引き継ぐ場合は辞書経路から文節を自動生成する。IPADIC CSVまたはMozc OSSテキスト辞書＋接続行列から作るバージョン付きポータブル辞書のCLIを追加し、両OSのコアから読み込める。Mozc/IPADICの品詞IDとコストは混ぜず、現状は1モデルずつ使用する。Mozcモデルには互換 segmenter.dat を任意で同梱でき、境界フラグに応じた接頭・接尾ペナルティを全文候補のコストへ加える。`core/src/search.rs` は読みのラティスを構築し、前向きViterbi（位置ごとに上位64ノードへ枝刈り）と後ろ向きA*で異なる全文候補を列挙する。未知文字ノードは辞書語と並列に追加。CLI の `query-boundary` は指定位置をまたぐノードを除外し、Mozc境界データがあれば許可される品詞遷移だけを残す。IMEの文節編集では複数の読み区間ごとに独立した検索を行い、文節ごとの候補・選択・フォーカスを Rust コアが保持する。Rust の結果にはフォーカス中の文節のUTF-8バイト範囲を付け、Windows TSF はその部分だけ変換中の表示属性、それ以外は入力中の表示属性を付ける。文節間のコスト共有は既知の固定語を含む文脈範囲でのみ行う。一般の独立文節間の辞書コスト共有は未実装。ライブプレビュー経路の境界は編集用文節へ引き継ぐ。取消後の再変換には同じ入力の編集済み境界を復元し、ライブ変換も再開する。候補窓はフォーカス評価の終了後に表示し、公開済みの候補列を再評価で差し替えない。
