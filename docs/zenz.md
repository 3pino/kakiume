# zenz とライブ変換

標準バックエンドは `zenz`、ライブ変換は有効。**辞書とモデルは別途用意する**。モデルの自動ダウンロードや入力のネットワーク送信は行わない。fcitx5 アダプターは [fcitx5.md](fcitx5.md)。

## 準備

1. `docs/configuration.md` に従って Mozc OSS または IPADIC の辞書を設定する。モデルだけでは変換しない。
2. [Miwa-Keita/zenz-v3-small-gguf](https://huggingface.co/Miwa-Keita/zenz-v3-small-gguf) の `ggml-model-Q5_K_M.gguf` を入手する。
3. `~/.kakiume/models/zenz-v3-small-Q5_K_M.gguf` に配置する。Windows は `%USERPROFILE%\.kakiume\models\`。
4. 入力先アプリを完全に再起動する。

`settings.lua` の例:

```lua
return {
  romaji = "romaji.lua",
  dictionaries = {{format = "kakiume-binary", path = "mozc.kdict"}},
  conversion = {
    backend = "zenz",
    model = "models/zenz-v3-small-Q5_K_M.gguf",
    model_version = "v3",
    threads = 2,
    gpu_layers = 0,
    inference_limit = 2,
    candidates = 50,
    margin = 1.0,
    live_window = 15,
    live_context = 15,
  },
}
```

`conversion` を省略しても zenz／ライブ変換が既定。ただし省略時のモデル探索先は常にホーム内の `.kakiume/models/zenz-v3-small-Q5_K_M.gguf`。明示した `model` の相対パスは `settings.lua` 基準で、`~/` も使える。

| 設定 | 既定値 | 意味 |
|---|---|---|
| `backend` | `"zenz"` | `"dictionary"` で辞書評価だけを使う |
| `model` | 上記ホーム内パス | ローカル GGUF |
| `model_version` | `"v3"` | `"v3.2"` で右文脈マーカーを利用。対応するモデルに限る |
| `threads` | `2` | CPU 推論スレッド数、1〜64 |
| `gpu_layers` | `0` | GPU へ移す層数、0〜999。GPU 対応ビルドが別途必要 |
| `candidates` | `50` | 1文節に並べる候補の最大数、1〜200。辞書の候補はこの数まで出す（Windows の候補窓は10件ずつ表示し、選択に合わせて送る） |
| `inference_limit` | `2` | 拡縮でできた文節の先頭を決めるときの接頭辞修正の最大反復数、1〜8 |
| `margin` | `1.0` | モデルが辞書の下書きを書き換えるのに必要な確信度の差（ロジット差）、0〜100。下記 |
| `live_window` | `15` | 入力中のライブ変換でモデルに読ませる、読みの末尾の文字数（0〜400）。下記。0で読み全体 |
| `live_context` | `15` | ライブ変換で窓の左に文脈として渡す、変換済みの表記の文字数（0〜128） |

### 長い入力のライブ変換（`live_window` / `live_context`）

打鍵のたびに読み全体をモデルに読ませると、長くなるほど遅くなる（実測で1打鍵あたり、表示60文字で約0.4秒、90文字で約0.9秒）。そこで、読みの末尾 `live_window` 文字を含む**すべての文節**だけをモデルに評価させる。窓の左にある変換済みの表記は文脈（`live_context` 文字以上。文節の境目で切る）として渡す。

例（`live_window = 15`、`live_context = 15`）: 「あのいーはとーゔぉのすきとおったかぜ、なつでもそこにつめたさをもつあおいそら」と入力したとき、窓は「そこにつめたさをもつあおいそら」（15文字）、左文脈は「イーハトーヴォのすきとおった風、」（16文字）になる。モデルが見るのは窓の読みと下書き、左文脈だけなので、評価の長さは入力の長さによらず一定になる。

- 窓より前は、直前までのライブ変換でモデルが決めた表記をそのまま保つ（窓から外れても辞書の下書きに戻らない）。入力を消す・確定すると破棄する。
- 窓が `live_window` 文字より長くなるのは、窓の先頭が文節の境目に揃うため。
- `live_window = 0` で従来どおり読み全体を渡す。このときの左文脈は、直前の固定表記などを含めて最大128文字。
- 窓の左側の文節をモデルが見直すことはない。文節編集に入ってからの候補は従来どおり。

### モデルが下書きを書き換える条件

モデルは必ず変換するわけではない。辞書の最良経路（下書き）を1文字（トークン）ずつ検証し、モデルの第1候補が下書きと違い、かつその差（モデルの第1候補のロジット − 下書きのトークンのロジット）が `margin` 以上の位置だけを書き換える。差が小さい位置は「どちらでもよい」とみなし、辞書の下書きを残す。

- 下書きがひらがなのまま（「そもそも」「ありがとう」「とき」など、辞書でかな表記が最も低コストな語）の場合も同じで、モデルが僅差で漢字を推しても書き換えない。実測では「ありがとう→有難う」が差 0.03、「とき→時」0.39、「ところ→所」0.24、「いる→入る」0.64。一方「橋をわたる→橋を渡る」は 4.34。
- `margin = 0` にすると、差の大小にかかわらずモデルの第1候補を採る（以前の動作）。値を大きくするほど辞書の順位を優先する。
- 学習した表記の保護（`learning.zenz_margin`）はこれとは別に、より大きな差を要求する。


## 操作と部分変換

ライブ変換は常時有効。辞書だけを使う場合は `conversion = {backend = "dictionary"}`。

以下は [標準bindings](keyevent.md#標準の-bindings) の操作。独自スクリプトで変更できる。標準スクリプトは通常のキーを押した時点で処理する（[trigger](keyevent.md#実行のタイミング-trigger)）。

- 入力中は候補窓を出さず、未確定文字列だけを更新する。未完成のローマ字はモデルに渡さない。モデルの答えを待つあいだは、直前のライブ変換の表記に、打った分のかなを足して表示する。Backspace で縮めたときも、読みが一致する先頭の文節は変換済みのまま残し、残りだけかなで表示する。
- Spaceは最新のライブ結果の表記と区切りを引き継いで文節編集へ入る。未到着ならUIスレッドを止めずに待つ。待機中に入力を編集・確定・取消すると変換開始要求を失効させる。
- Space の候補は待たずに表示する。ライブ変換が決めた表記（モデルの判断）を先頭に、残りは辞書の順。候補をモデルで並べ替えない。文節を拡縮してできた文節だけ、モデルが先頭の1つを決めてから候補窓へ一度だけ表示する（推論は最大 `inference_limit` 回で、候補数に比例しない）。表示後の候補列を非同期処理で差し替えず、文節へ戻ったときも維持する。候補選択とカタカナ・ひらがな化を手動選択として保護する。
- 文節編集中の Escape / Backspace は読みと属性へ戻し、ライブ変換を再開する。同じ入力で再変換すると編集した文節区切りを復元する。入力を編集すると新しいライブ結果の区切りを使う。
- 固定表記とOR入力の選択肢を維持する。`restruct=true` の固定範囲は、表記を保護しながら内部分割・前後との結合を許可する。`restruct=false` とOR入力の不可分境界は維持する。zenzの接頭辞修正も固定表記の制約付き辞書経路を探索する。

ライブの自動区切りは辞書経路の読み範囲から作る。Mozc の境界データがあれば境界フラグでまとめ、なければ辞書語単位。

## ビルドと検証

既定の Cargo feature `zenz` は、バージョン固定した `llama-cpp-2` と同梱 llama.cpp をビルドする。C++ コンパイラー、CMake、libclang が必要。Ubuntu の例:

```sh
sudo apt install build-essential cmake libclang-dev
cargo test --manifest-path core/Cargo.toml
cargo build --manifest-path core/Cargo.toml
```

Windows は Visual Studio の C++ 開発環境に加え、CMake と LLVM（libclang）が必要。LLVM の場所が自動検出されない場合は `LIBCLANG_PATH` を指定する。`adapters/windows/build.ps1` は既定で CPU 版を作る。

GPU を使う場合は対応 SDK／ドライバーを用意し、Cargo の `--features cuda` または `--features vulkan`、Windows スクリプトの `-Backend cuda` / `-Backend vulkan` を指定する。CPU 版は CUDA 不要。

推論ライブラリなしでコア・非同期制御のテストを実行する場合:

```sh
cargo test --manifest-path core/Cargo.toml --no-default-features
# Windows の推論なしビルド:
# ./adapters/windows/build.ps1 -NoZenz
```

実モデル検証は明示的に実行する（テスト自体はダウンロードしない）:

```sh
KAKIUME_ZENZ_MODEL=/path/to/ggml-model-Q5_K_M.gguf \
  cargo test --manifest-path core/Cargo.toml real_zenz_model_live_and_partial_conversion -- --ignored
```

## 遅延の測り方

実辞書・実モデル（`~/.kakiume` 配下）で、1打鍵ごとの処理時間と Space 後の候補表示までの時間を測る（無視指定のテスト。ビルドは release で行う）:

```sh
cargo test --manifest-path core/Cargo.toml --release timing -- --ignored --nocapture
```

16コアの開発機（負荷なし）の目安: UIスレッドの1打鍵は0.1ms未満、ライブ変換の結果が出るまでは平均約16ms・最大約35ms、Space の候補は待ち0ms。以前は候補9個すべてをモデルで採点しており、Space から約200〜300ms かかっていた。

## 実装と制限

- モデルは共有設定ごとのワーカーで遅延ロード。コンテキストごとの待機要求は最新1件へ集約し、世代が異なる結果を捨てる。
- ライブ変換は辞書の下書きを1回検証し、モデルが要求する接頭辞を満たす辞書経路を再検索する。拡縮でできた文節も同じ方法で先頭の1つを決める。候補の並べ替えには使わない。制約に適合する辞書語がなければ、自由生成へは逃げず辞書候補を使う。
- [変換履歴の学習](configuration.md#変換履歴の学習)は辞書の下書き側に効く。モデルは下書きと食い違う位置をすべて確信度の差付きで返し、学習を再現した範囲の修正は差が保護の閾値（`learning.zenz_margin` × 学習の強さ）に満たなければ採らず、次の食い違いを調べる。接頭辞修正後の再探索でも学習の補正を使う。
- 検証した GGUF の `gpt2-small-japanese-char` という pre-tokenizer 名は、azooKey 側の実装と同じ GPT-2 BPE 設定へロード時に別名解決する。モデルファイルやトークンIDは書き換えない。ASCIIスペースはモデル評価時だけ全角空白へ正規化し、CR/LFも除去する。元の表示は維持し、正規化で内容が変わる候補では安全のため接頭辞修正を行わない。
- 接頭辞制約は UTF-8 の途中で終わる BPE トークンにも対応。経路には読みの文字範囲を残す。固定表記とユーザー選択は表示の確定制約として扱い、周辺の表記を変更しない。
- 左文脈は同じ未確定入力内の前方の表記。文節編集では右側の表記も保持し、v3.2 設定時のみモデルへ右文脈として渡す。モデルへ渡す文脈は左が末尾128文字、右が先頭128文字まで。入力先アプリの周辺文書はまだ取得しない。
- 辞書検索は最大256読み文字。超える読みは検索せず、その読み自体を候補にする。モデル評価はプロンプト・候補・EOSの合計512トークンまで。モデルの制限超過・不在・読込／推論エラー・zenz feature 無効時は辞書候補へフォールバック。診断は `kakiume_poll` 後の `kakiume_last_error()` から取得する。モデルを配置し直したときはアプリ再起動が必要。
- 逐次入力の KV キャッシュ再利用、前回の推論制約の再利用、実機別の遅延調整は今後の改善項目。モデルの速度・精度や文節区切りが常に最適である保証はない。
- UI スレッドで推論しない。ワーカーとモデルはいずれかのコンテキストが残る間保持し、入力セッションの切替で推論終了を待たない。DLL アンロード後にワーカーが残らないよう、最後のコンテキスト破棄時は実行中の推論／ロード終了を待つ。Windowsは有効中のサービスごとに待機用コンテキストを保持する。

### アダプター向け C ABI

物理打鍵は `kakiume_handle_physical_key` に押下・解放を渡す。戻り値はその時点の表示で、推論結果を待たない。キー再送キューの処理は [architecture.md](architecture.md#アダプターの入力配送) を参照。`kakiume_has_pending` が真の間、UI スレッドから `kakiume_poll` を呼ぶ（Windows はメッセージ専用ウィンドウの16msタイマー）。戻り値が非NULLなら通常の結果と同様に表示・破棄する。poll の結果はキーを消費せず、確定文字列も返さない。NULL は表示変更なし。

フォーカス喪失時は `kakiume_suspend` で古い結果を無効化する。コンテキストを複数スレッドから同時使用しない。Windows はフォーカス中の既存 composition にだけ TSF 編集セッションで反映し、破棄・取消後のコンテキストを非同期更新で再作成しない。

CPU構成のLinux / Windowsビルドと実モデル変換を検証済み（Linuxはfcitx5経由のライブ変換も[検証済み](fcitx5.md)）。CUDA / Vulkan構成と、現在の非同期更新・解放時制御・再送を含む実アプリのGUI動作は別途検証する。

参考: [Zenzai の方式解説](https://zenn.dev/azookey/articles/ea15bacf81521e)、[公式のモデル形式・文脈仕様](https://github.com/azooKey/AzooKeyKanaKanjiConverter/blob/main/Docs/zenzai.md)。
