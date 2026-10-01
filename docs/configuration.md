# 設定ファイル

Windows・Linux ともに、起動時にユーザーのホームディレクトリにある `~/.kakiume/settings.lua` を読み込む。Windows の `~` は `%USERPROFILE%`、Linux では `$HOME`。同じ設定ファイル一式を両環境へコピーして利用できる。変更は IME を使うアプリの再起動後に反映する（プロセス内で最初に読み込んだ設定を共有）。

標準配列の**全規則**は `examples/romaji.lua` に定義し、ビルド時に同じ Lua ファイルをコアへ同梱する。Rust ソースに別の標準配列表は持たない。`settings.lua` が存在しない場合も同梱版が使われる。設定ファイルが存在するのに構文エラーがある場合や、指定したファイルが見つからない場合には初期化を失敗させる。Windows では入力方式の起動時にエラーを通知する。

```lua
-- ~/.kakiume/settings.lua
return {
  romaji = "romaji.lua", -- このファイルからの相対パス
  -- dictionaries = {{format="mecab-ipadic", path="ipadic-utf8"}}, -- 任意
}
```

複数ファイルはパスの一覧で指定できる。単一パスの指定も引き続き使える。

```lua
-- ~/.kakiume/settings.lua
return {
  romaji = {"romaji.lua", "romaji2.lua", "macros.lua"},
  -- bindings = {"bindings.lua", "bindings2.lua"},
}
```

同梱の標準規則に、一覧の左から順に各ファイルの規則を重ねる。**同じ入力規則・マクロ名は後のファイルが上書き**し、それ以外の規則は残る。例えば両方に `KA` があれば `romaji2.lua` の値を使う。コードは正規化・`|` 展開後のキー単位で上書きするので、後の `Y>W` だけで先の `Y>W|E|R` の一部を置き換えられる。同一ファイル内の重複は引き続きエラー。

各ファイルの `macros` も結合する。先のファイルの `{macro="negative"}` は、後のファイルが同名関数を定義すればその関数を呼ぶ。未定義マクロの検査は全ファイルの結合後に行う。`settings.lua` 自身の `macros` は最後に上書きする。Luaのソース文字列を連結するのではなく返却された規則を結合するため、ファイルごとのLuaローカル変数・実行環境は独立したまま。

すべての相対パスは `settings.lua` のあるフォルダーが基準。一覧は文字列だけの連続した配列とし、空の一覧は追加設定なしとして扱う。1つでも読めないファイルや不正な設定があれば初期化を失敗させ、一部だけを適用して起動しない。

```lua
-- ~/.kakiume/romaji.lua
return {
  romaji = {
    WI = "うぃ",
    KA = "か", -- 同じキーは標準配列を上書き
  },
}
```

`examples/settings.lua` と **標準配列を兼ねる** `examples/romaji.lua` をコピーしてそのまま使える。`romaji.lua` は全規則を編集しても、必要な変更だけを記述してもよい。設定したキーは同梱版より優先し、残りは標準配列を使う。連続入力のキーは正規キー名を連結して指定し、最大8キー（`KA`、`CommaA` 等）。英字はA-Z、記号は名前のみを使う。特殊キー（`Henkan` 等）、単独の記号（例：`Question`）、`["L+A"]` や `["Space+E"]`・`["Ctrl+J"]` などの同時押しも同じ表に指定できる（使用可能なキー名と動作は `docs/key-names.md`）。通常の出力は UTF-8 の空でない文字列。`KK` / `NK` / `NN` / `N` などの継続規則も**同じ表**で上書きできる。`["Y>W|E|R"]` はYの後にW・E・Rの非空部分集合を押す7コードへ展開する省略構文で、マクロや `bindings[].keyname` にも使える。保留動作は個別に7規則を定義した場合と同じ。

```lua
-- romaji.lua （記載したキーだけ標準配列を上書き）
return {
  romaji = {
    KA = "か",               -- 入力を消費して出力
    L = "ー",                -- la は最短一致で「ーあ」（標準の LA = "ぁ" より先に適用）
    KK = {"っ", "k"},      -- kk を消費し「っ」を出力、k を次の入力に残す
    NK = {"ん", "k"},      -- nk → んk、さらに a で「んか」
    NN = "ん",              -- n を2文字消費して「ん」（残す入力なし）
    N = {final = "ん"},    -- 入力中は n、Enter や convert で「ん」
  },
}
```

記号は `{candidates = {"表示する第1候補", "第2候補", ...}}` と書くと、最初の候補を未確定表示に使い、変換中は残りを Space / ↑ / ↓ で選べる（最大9件）。`examples/romaji.lua` に標準の記号一覧がある。例えば `Exclam = {candidates={"！", "‼", "❗"}}`、`ExclamQuestion = {candidates={"⁉"}}`、`PeriodPeriodPeriod = {candidates={"…"}}`。`!?`・`?!`・`+-`・`...` は入力時にはそれぞれ `！？`・`？！`・`＋ー`・`。。。` と表示し、変換候補に `⁉`・`⁈`・`±`・`…` を出す（`["Plus+Minus"]` の同時押しとは別）。`[]`・`()` は下記の開閉ペアとして扱う。記号に続く通常の文章も入力でき、変換候補は末尾の記号を差し替える。括弧は開閉を組にして `LbracketRbracket = {pairs = {{"「", "」"}, {"『", "』"}, {"【", "】"}}}` のように設定する。`[]` なら「」を表示し、「か」なら `【か】` のように**両端を一緒に**変換する（片側だけを置き換えた `【」` は候補にしない）。ユーザーがペアを上書きすると単独の `[` と `]` の表示・候補もそのペアに合わせる。同じファイルで単独のキーを明示した場合はその指定を優先する。開き・閉じの片側だけを上書きする場合は、ペア規則も合わせて更新すること。`examples/romaji.lua` に `[]` と `()` の開閉ペアを定義している。ユーザーが同じキーを通常の文字列で上書きすれば、そのキーの候補指定はなくなる。

入力位置ごとにユーザーが変更・追加した規則を優先し、その中で**適用可能な最短の規則**から確定する。該当しなければ標準規則の最短一致を使う（開閉ペアを除く）。標準の `Comma` を残しつつ `CommaA` を追加できる。標準規則と同じ値をコピーしただけでは優先度は増えない。`L = "ー"` を指定すると標準配列に `LA = "ぁ"` が残っていても `la` は「ーあ」になる。末尾確定専用の `{final = ...}` は入力途中では適用せず、`convert` を押したときにも適用するため、`na` は「な」、`nn` は「ん」のまま。`{出力, 残す入力}` の残す入力は、規則のキーより**短い**小文字 ASCII ローマ字列（`-` / `'` も可）とする。空文字列・不明なフィールド・循環し得る設定はエラー。同じキーにユーザーが指定した値は標準配列を上書きし、特別な組み込み優先規則はない。

パスは絶対パス、`~/...`、または `settings.lua` のあるフォルダーからの相対パスを指定できる。Lua はファイルごとに独立した実行環境を使い、`return` したテーブルを読む。ファイル操作・モジュール読み込み機能を公開せず、命令数・メモリ・ファイルサイズに制限を設ける。

## 変換しない拡張入力

連続入力・コード入力のどちらも `{text = "表記", convert = false}` で固定表記を挿入できる。同じ文字列を通常のローマ字で入力した場合には影響しない。任意の `reading` を付けて漢字の読みを保存できる。

```lua
return {
  romaji = {
    ["L>D"] = {text = "ない", convert = false},
    ["L>K"] = {text = "感じ", reading = "かんじ", convert = false},
    ["L>J"] = {text = "漢字", reading = "かんじ", convert = false},
    ZZ = {text = "ない", convert = false}, -- z → z の連続入力でも同じ形式
  },
}
```

`L>D` は **l を保持して d を押す**順序付きコード（単に l を押して離してから d を押す連続入力とは別）。`examples/extended-romaji.lua` に最小の設定例がある。`text` は空でない UTF-8 文字列。`convert` の省略または `true` は従来の文字列指定と同じ通常変換。`reading` は `convert = false` のときだけ指定でき、空でない UTF-8 文字列とする。読み・表記が辞書の語と一致すると、その語の品詞ID・単語コスト・接続コストを使い、固定表記を保ったまま前後の通常文節の候補順位に反映する。読みを省略したひらがなの固定表記は、その表記を読みとして使う（長音・繰り返し記号も可）。漢字の読みは推測しない。一致する辞書語がない固定入力は従来どおり検索の境界にする。`text` 形式と `candidates` / `pairs` / `final` / 継続規則は同じ規則内で併用しない。不明なフィールドや型の違いは設定エラーとなる。

固定表記は**その入力から生成された範囲だけ**に適用する。例えば「わから」＋固定「ない」は、前半を変換しても後半が「無い」「内」にはならない。入力時にアプリへ確定せず、Enter 等で全文を確定するまで編集できる。

- 表示・編集上は固定範囲の前後を別文節にする。辞書に一致する固定語は同じラティスで前後と接続して評価するが、固定範囲をまたぐ辞書語・別表記・未知文字の経路は許可しない。候補・カタカナ化の対象は通常部分だけ。Left / Right の文節フォーカスは固定範囲を飛ばす。
- 文節長変更は固定範囲を取り込まない。通常文節を縮めて固定範囲の直前に別の通常文節を作ることはできる。
- 固定部分だけなら Space の変換操作は表記を保つだけで、候補窓を開かない。
- Escape による変換取消後も固定属性と読みを保持する。Backspace は従来どおり末尾1文字を削除し、固定範囲の残りも固定のまま。その表記を削った場合、対応が不明になる読みは取り除く。全文削除は属性も破棄する。
- 固定範囲をまたぐ括弧は片側だけ変更しない。両端を一緒に置換できない場合、括弧の別表記候補を出さない。

### 固定語を使った文脈評価

例えば通常入力「いか」＋固定「ない」では、「ない」との接続コストを含めて「行か」「以下」などを順位付けする。複数の品詞IDを持つ同じ固定語は、すべて候補経路として残す。読みが同じでも別表記の語のIDを借りない。辞書のモデルにある情報だけを使い、MozcとIPADICのIDは混ぜない。

フォーカス文節の各候補は、周囲の通常文節と固定語を含む**最も低コストの全文経路**で順位付けする。文節境界は保ち、前後の表示やユーザー選択を勝手に変更しない。他の通常文節で手動選択した表記を制約として検索し直す処理は未実装。記号候補は従来どおり優先する。未知の固定語の位置で文脈評価を区切り、その隣の範囲に既知の固定語がなければ独立検索へ戻る。文脈範囲が256文字を超える場合も独立検索へ戻る。固定の定型句を辞書の複数語に分解して品詞を推定する処理は未実装。

新しい人工辞書は作らず、手元の `.kdict` で順位比較と固定表記の保持を確認する任意テストを用意している：

```sh
KAKIUME_TEST_DICTIONARY=/path/to/mozc.kdict cargo test --manifest-path core/Cargo.toml fixed_context_with_real_dictionary -- --ignored --nocapture
```

## 複数の読みから変換するOR入力

`alternatives` に読みを優先順で指定する。これは変換する読みのORで、キー指定の `|`（コードの省略構文）とは別。

```lua
return {
  romaji = {
    ["L>R"] = {alternatives = {"かえりたい", "かえたい"}},
    ["L>T"] = {
      parts = {
        {alternatives = {"かえり", "かえ"}},
        {text = "たい", convert = false},
      },
    },
  },
}
```

- 入力中は先頭の読みを表示する。変換せずEnterなら「かえりたい」を確定する。
- 変換時は各読みから候補を作り、同じ表記を除いて最大9件にまとめる。各読みの第1候補を設定順で並べ、次に第2候補、と交互に取り込む。実際のMozc辞書で「帰りたい」「変えたい」の両方を確認している。
- OR範囲は1つの分割できない文節。前後の通常部分は分割できるが、OR範囲を削ったり隣の文節へ取り込んだりはできない。
- BackspaceはOR範囲を丸ごと削除する。上の `L>R` では「かえりたい」全体を削除する。`L>T` では固定「たい」を1文字ずつ削除した後、「かえり」を丸ごと削除する。
- 変換取消では先頭の読みの表示に戻り、他の読み・OR範囲・固定属性を保持する。F7のカタカナ化は先頭の読みを使う。

`parts` は文字列、通常／固定の `text`、`alternatives` を順に挿入する構文。固定部分はOR範囲とは別に保持し、選んだ読みで変更されない。`L>T` の候補欄はOR部分の「帰り」「変え」を表示し、未確定表示・確定文字列は固定部分を含む「帰りたい」「変えたい」になる。固定語の読みを付けた文脈評価も使える。

`alternatives` は重複のない非空・NULなしUTF-8文字列を2～9件、各16 KiBまで。`parts` は1～9個で入れ子は不可。各表では `alternatives` / `parts` と別の出力指定を併用せず、固定部分は `parts` に分ける。連続入力・コード・マクロの戻り値で使え、同じ文字列を通常入力した部分にはOR属性は付かない。

複数のOR範囲がある場合、各範囲を独立に選ぶ。文脈検索では選択中のOR範囲の読みを差し替え、隣のOR範囲は先頭の読みを使う。全OR範囲の読みの組み合わせを一括評価する処理はまだ行わない。

## 名前付き入力マクロ

状態に応じた速記は `macros` の引数なし関数として定義し、`romaji` の名前付きキー／コードから `{macro = "名前"}` で呼び出せる。`preedit_text` / `raw_text` / `pending_text` / `context` / `history` / `held_keys` をグローバル変数として自動で用意する。直前の入力は `history[1]` で参照でき、準備コードは不要。

使える変数・履歴・戻り値・制限は **[macros.md](macros.md)** にまとめている。コピーできる設定例は [`examples/macros.lua`](../examples/macros.lua)。

## 変換辞書とキーバインド

`examples/bindings.lua` が既定のキー設定。`bindings` にそのファイルのパス（`settings.lua` からの相対パス）、パスの一覧（後のファイルで上書き）、または三つ組の一覧を指定すると、同じ **(keyname, context)** の既定値を上書きする。

```lua
-- settings.lua の return {...} の中
bindings = {
  { keyname = "Space", context = "input", command = "convert" },
  { keyname = "Space", context = "conversion", command = "next_candidate" },
  { keyname = "Enter", context = "conversion", command = "commit" },
  { keyname = "Escape", context = "conversion", command = "cancel" },
  { keyname = "Backspace", context = "input", command = "delete_char" },
  { keyname = "Escape", context = "input", command = "delete_all" },
  { keyname = "Muhenkan", context = "input", command = "ime_off" },
  { keyname = "Henkan", context = "input", command = "ime_on" },
  { keyname = "Henkan", context = "conversion", command = "katakana" },
  { keyname = "Ctrl+J", context = "input", command = "commit" },
},
dictionaries = {
  { format = "kakiume-binary", path = "ipadic.kdict" }, -- 事前コンパイル済みを推奨
},
appearance = {
  preedit = { foreground = "#202020", background = "#FFF2B3" },
  converting = { foreground = "#FFFFFF", background = "#3467B2" },
},
```

- 同時押しは `+` で順不同、`>` でステージ順を指定する（`S+N+D` は6通り、`S>N+D` は S→N→D / S→D→N、`S+N>D` は S→N→D / N→S→D）。`bindings[].keyname` にも同じ形式を使える。計8キーまで。単独キーのバインドは保持中の別キーやOS修飾キーに左右されず、例えば Space+Backspace でも Backspace は入力中なら `delete_char` を実行する。Space保持中の不一致キーだけを理由に未確定文字列を確定しない。記号は Windows の実際のキーボード配列から文字を検出する（US の Shift+2 と JIS の Shift+2 は異なる）。文字名と記号名・特殊キー名の一覧は `docs/key-names.md`。
- `context` は `input`（入力中・候補未表示）と `conversion`（候補表示中）。`command` は `convert`、`next_candidate`、`prev_candidate`、`segment_shorter`、`segment_longer`、`focus_previous`、`focus_next`、`delete_char`、`delete_all`、`ime_off`、`ime_on`、`katakana`、`commit`、`cancel`。キー名は `docs/key-names.md` の名前に加え、`Enter`、`Backspace`、`Escape`、`Up`、`Down`、`Left`、`Right`、`Henkan`、`Muhenkan` を指定できる。同一コンテキストの重複指定はエラー。明示したユーザーコマンドはローマ字／同時押し出力より優先する。ユーザーが `romaji` で単独キーを割り当てると、同じキーの既定コマンド（例：`Henkan` の `ime_on`）より優先する。
- 既定では入力中の Backspace (`delete_char`) は表示中の末尾1文字を消し、Escape (`delete_all`) は未確定文字列を破棄する。いずれも確定しない。`ime_off` は未確定文字列を確定してキー入力をアプリへ渡す状態に切り替え、`Henkan` (`ime_on`) で再開できる（入力がない状態でも受け付ける）。変換中の `katakana` は読みを全角カタカナの候補にして選択する。Enter 等で確定するまで入力欄に確定しない。IMEオフ状態は入力コンテキストごとに保持する。
- Space も他の保持キーと同じ。複合規則の先頭になる場合、単独コマンドは解放時まで保留され、`Space+E` 等が成立した場合は実行しない。単独バインドを使わず押したSpaceは通常の半角スペースとして扱う。Enter・Backspace の動作も `bindings` の設定のみで決まり、コアには専用の削除・確定イベントはない。
- `kakiume-binary` は後述のCLIで生成する移植可能なバージョン付きバイナリ。Mozc OSS辞書とIPADICはそれぞれの接続行列・IDを持つ別モデルとして扱う（**まだ1つのラティスへの統合は未実装**）。まずMozc OSSモデル単独を推奨。`mecab-ipadic` を指定すると従来どおり起動時にCSVを直接読み込む。IPADICの入力はディレクトリ内の `*.csv`（13列）と `matrix.def`。**CSVはUTF-8が必要**。`examples/ipadic-mini/` は接続確認用の極小CSV（正式なIPADIC辞書ではない）。複数辞書・自動文節分割・学習は未実装。辞書なしでもかな候補を表示する。コスト順のため、頻度・文脈を反映した自然な順位はまだ保証されない。
- `dictionaries` と `appearance` は **`settings.lua` の直下**に指定する。`romaji.lua` に書いても反映されない。色は `#RRGGBB`。省略時はOS標準色を使い、OS／入力先アプリが指定を無視する場合がある。fcitx5アダプターは未実装。


### 辞書の事前コンパイル

Mozc OSSの `src/data/dictionary_oss/`（`dictionary00.txt`～`dictionary09.txt`、`id.def`、`connection_single_column.txt`）を入手した場合は、**同じ版のファイルを揃えて**コンパイルできる。Mozc OSSはGoogle日本語入力の非公開辞書とは異なり、語彙の多くはIPADIC由来。追加辞書・学習・n-gramはまだ未実装。

```sh
cargo run --release --manifest-path core/Cargo.toml --bin kakiume-dict -- compile-mozc /path/to/mozc/src/data/dictionary_oss ~/.kakiume/mozc.kdict
# 境界モデルがある場合は辞書と同じ id.def 由来の segmenter.dat を間に指定する:
cargo run --release --manifest-path core/Cargo.toml --bin kakiume-dict -- compile-mozc /path/to/mozc/src/data/dictionary_oss /path/to/segmenter.dat ~/.kakiume/mozc.kdict
cargo run --release --manifest-path core/Cargo.toml --bin kakiume-dict -- query ~/.kakiume/mozc.kdict きょうはいいてんきですね
# 読みの3文字目の後に境界を固定して検索:
cargo run --release --manifest-path core/Cargo.toml --bin kakiume-dict -- query-boundary ~/.kakiume/mozc.kdict きょうはいいてんきですね 3
```

`segmenter.dat` は [JapaneseKeyboard](https://github.com/KazumaProject/JapaneseKeyboard) がMozcの `boundary.def` / `segmenter.def` と `id.def` から生成している MSGM v1形式。**辞書の `id.def` と生成元の `id.def` が一致することを確認する**（サイズだけでは判別できない）。同梱すると境界フラグに応じて単語の接頭・接尾ペナルティを加える。全文変換の候補列挙は前向きDP＋後ろ向きA*で行い、かな候補を最後に残す。固定入力がなければ、変換直後は全文が1文節。固定範囲がある場合は、その前後を別の通常文節にする。`Shift+Left` でフォーカス中の文節を1文字縮めて右側を別文節に分割し、`Shift+Right` で右隣の文節から1文字取り込む（1文字文節を取り込むと結合）。`Left` / `Right` は文節間のフォーカス移動。Space / ↑ / ↓ / `Henkan` は**フォーカス中の文節の候補だけ**を選び、Enterで全文を確定する。候補窓はフォーカス中の文節の候補だけを表示する。未確定文字列では対象文節に `appearance.converting`、それ以外の文節に `appearance.preedit` の色を使う（入力先アプリがTSFの表示属性に対応する場合）。変更していない文節の選択は維持し、拡縮した文節は再検索する。Escapeで全文を変換前に戻す。境界をまたぐ辞書語は使わない。辞書に一致する固定語を含む範囲では通常文節間も接続コストとMozc境界ペナルティを含めて評価する。それ以外は各文節の独立検索で、文節間の連接コストは共有しない。文節境界をMozcの許可フラグで厳密に制限する処理も未実装。文節の自動分割は未実装。既存の辞書（v1/v2）も読み込める。`settings.lua` の `dictionaries` を `{{format="kakiume-binary", path="mozc.kdict"}}` に変更してアプリを再起動する。Windowsでも `build/windows-x64/kakiume-dict.exe compile-mozc <Mozc辞書フォルダー> [segmenter.dat] <出力.kdict>` が使える。元データと参照実装のライセンス表記を確認し、生成ファイルと共に管理すること。

従来のIPADICを使う場合、元データがEUC-JPなら**各CSVのみ** UTF-8へ変換し、`matrix.def` はそのままコピーする。Linuxの例（ライセンス条件を確認して入手したIPADICのディレクトリを `$src` に指定）:

```sh
src=/path/to/ipadic
mkdir -p ~/.kakiume/ipadic-utf8
cp "$src/matrix.def" ~/.kakiume/ipadic-utf8/
for f in "$src"/*.csv; do iconv -f EUC-JP -t UTF-8 "$f" > ~/.kakiume/ipadic-utf8/"$(basename "$f")"; done
cargo run --release --manifest-path core/Cargo.toml --bin kakiume-dict -- compile ~/.kakiume/ipadic-utf8 ~/.kakiume/ipadic.kdict
cargo run --release --manifest-path core/Cargo.toml --bin kakiume-dict -- query ~/.kakiume/ipadic.kdict わたしはがくせいです
```

Windowsでは `build/windows-x64/kakiume-dict.exe compile <UTF-8 CSVフォルダー> <出力.kdict>` を使用できる。生成した `.kdict` は同じ形式でWindows/Ubuntuの双方から読み込める。`settings.lua` の `dictionaries` を上記の `kakiume-binary` 指定に変更してアプリを再起動する。辞書ファイルと元辞書のライセンス表記は自身で管理すること（辞書はリポジトリに同梱しない）。破損・未対応バージョンのバイナリはエラーとして拒否する。

C ABI では `kakiume_context_create_with_settings(path)` に UTF-8 の明示的な設定パスを渡せる（未存在ならエラー）。`kakiume_last_error()` はコンテキスト生成失敗やマクロ実行失敗の、呼び出しスレッドでのエラー文字列を返す。
