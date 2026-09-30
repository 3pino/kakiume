# アーキテクチャ

## 目的

kakiume は Windows と Ubuntu（fcitx5）で動作する日本語 IME とする。両環境で同じ設定ファイルと変換ロジックを使用し、変換性能と拡張性を重視する。

## 全体構成

```text
Windows TSF adapter (C++) ──┐
                            ├── C ABI ── Rust core
fcitx5 adapter (C++) ───────┘
```

入力層は Windows 用と fcitx5 用の二つ、変換層は共通の一つとする。OS 固有の API は C++ のアダプターに閉じ込め、Rust コアは OS に依存しない。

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

## コアとアダプターの境界

Rust 固有の型や C++ 固有の型は境界に公開せず、小さな C ABI を使用する。以下は API の概念例であり、型の詳細は実装時に確定する。

```c
KakiumeContext *kakiume_context_create(void);
KakiumeContext *kakiume_context_create_with_settings(const char *path);
const char *kakiume_last_error(void);
void kakiume_context_destroy(KakiumeContext *);
KakiumeResult *kakiume_handle_key(KakiumeContext *, const KakiumeKeyEvent *);
void kakiume_result_destroy(KakiumeResult *);
```

- 入力イベントは「入力文字」「Backspace」「変換」「確定」など、コアが扱う操作へ正規化する。設定可能なキーバインドに必要な修飾キー情報は残す。
- 処理結果には、イベントを消費したか、未確定文字列、候補一覧、確定文字列などを含める。アダプターは結果に従って OS 側を更新する。
- 境界での文字列のエンコーディングは UTF-8 とする。文字列や候補を含む戻り値の所有権は Rust 側に置き、専用の破棄関数で解放する。C++ 側が Rust のメモリを直接解放しない。
- Rust の panic や C++ の例外を ABI 境界の外へ伝播させない。エラーは明示的な結果として扱う。

### 属性付き入力と固定表記

入力は未処理の `raw` と、通常／固定の `InputRun` 列（`InputText`）を保持する。連続入力のレンダリングも部分列を返し、文字列として平坦化するのは表示・確定のときだけ。コード出力は `TextOutput` で表記・変換可否・任意の読みを共通に持つ。固定範囲は入力規則の適用時に生成され、同じ表記の通常入力からは推測しない。

固定範囲は表記1件だけの内部文節として保持し、明示した読み（省略時はひらがな表記）を別の `fixed_reading` に持つ。読み・表記が辞書語と一致する場合、検索ラティスにはその語の全品詞バリエーションだけを許可する。固定範囲への侵入・横断・別表記・未知文字ノードは許可しない。前後の通常文節も同じラティスで接続コストと境界ペナルティを評価し、A*の全文経路からフォーカス文節の表記だけを抽出・重複除去して候補にする。通常文節の境界もノードが横断しない。辞書に一致しない固定語は文脈窓の境界で、窓に既知の固定語がなければ独立検索を使う。周囲の通常文節は検索時には自由で、手動選択した表記を制約にはしていない。

フォーカス移動は固定範囲を飛ばし、文節拡縮は固定範囲の文字を取り込まない。変換前の入力は残すため、取消で属性を復元できる。C ABI の変更は不要で、アダプターには全文表示・通常文節の候補・フォーカス範囲だけを渡す。

## ビルドと検証方針

Rust コアは `staticlib` と `cdylib` としてビルドできる。C++ テストと Windows アダプターは `cdylib` を使用する（`staticlib` は Lua のネイティブライブラリの追加リンクが必要）。公開 C ヘッダーは現段階では `include/kakiume.h` で管理し、将来 `cbindgen` による生成に移行する。C ABI 経由で「入力 → 未確定文字列 → 確定」を確認する C++ テストプログラムは `tests/ffi_smoke.cpp` に置く。

実装は次の順で段階的に進める。

1. コアの入力状態と C ABI を作り、ローマ字→かな、編集、確定をテストする。
2. 辞書検索、かな漢字変換、候補選択を追加する。
3. fcitx5 と Windows TSF のアダプターを接続し、同じコア・設定で動作を検証する。

### 現在の実装範囲

標準のローマ字配列は `examples/romaji.lua` が唯一の定義で、コアへ同梱して読み込む。キー名は `romaji` と `bindings` で共通に解釈し、Windows TSF は現在の配列で入力された記号を Unicode に正規化して渡す。ユーザー指定の同時押し修飾キーは、使用の有無を判定するまで単独入力を保留する。`core/` はローマ字→ひらがな、設定で選ぶ編集・確定コマンドに加え、`KEY_DOWN` / `KEY_UP` による同時押し規則を実装している。従来の `TEXT`（Unicode のコードポイント）も利用可能。修飾キー付き `TEXT` は消費しない。利用可能なキー名は `docs/key-names.md` を参照。未変換のローマ字は未確定文字列にそのまま残る。`n` の確定や `kk` の促音も同じ Lua のローマ字表で制御する。Backspace は未確定入力の末尾1文字を削除する。

```sh
cargo test --manifest-path core/Cargo.toml
cargo build --manifest-path core/Cargo.toml
c++ -std=c++17 -Iinclude tests/ffi_smoke.cpp core/target/debug/libkakiume_core.so -Wl,-rpath,"$PWD/core/target/debug" -o /tmp/kakiume-ffi-smoke
/tmp/kakiume-ffi-smoke
```

Windows TSF の試作アダプターを `adapters/windows/` に追加した。コアは MeCab IPADIC のUTF-8 CSVと接続行列から全文候補を生成し、キー操作は (keyname, context, command) 三つ組で設定可能。Windows アダプターに候補ポップアップとTSF表示属性を追加し、GUI上で動作確認済み。Windows ホストでのビルド・C++ からの FFI スモークテスト、TSF 登録と実機でのひらがな入力は確認済み。手順は `docs/windows.md` を参照。fcitx5 アダプター、自動文節分割や学習は未実装。IPADIC CSVまたはMozc OSSテキスト辞書＋接続行列から作るバージョン付きポータブル辞書のCLIを追加し、両OSのコアから読み込める。Mozc/IPADICの品詞IDとコストは混ぜず、現状は1モデルずつ使用する。Mozcモデルには互換 segmenter.dat を任意で同梱でき、境界フラグに応じた接頭・接尾ペナルティを全文候補のコストへ加える。`core/src/search.rs` は読みのラティスを構築し、前向きViterbi（位置ごとに上位64ノードへ枝刈り）と後ろ向きA*で異なる全文候補を列挙する。未知文字ノードは辞書語と並列に追加。CLI の `query-boundary` は指定位置をまたぐノードを除外し、Mozc境界データがあれば許可される品詞遷移だけを残す。IMEの文節編集では複数の読み区間ごとに独立した検索を行い、文節ごとの候補・選択・フォーカスを Rust コアが保持する。Rust の結果にはフォーカス中の文節のUTF-8バイト範囲を付け、Windows TSF はその部分だけ変換中の表示属性、それ以外は入力中の表示属性を付ける。文節間のコスト共有は既知の固定語を含む文脈範囲でのみ行う。一般の独立文節間の共有と自動分割は未実装。
