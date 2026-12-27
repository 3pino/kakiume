# 診断と計測

最終更新: v0.11.15

ログを取得する手順は [診断ログと入力トレース](../docs/debugging.md)。

## Windows TSF のトレース

出力元は [`adapters/windows/tsf.cpp`](../adapters/windows/tsf.cpp)。詳しいトレースの行頭の時刻は `GetTickCount64()` のミリ秒値（OS 起動からの経過時間）。

| 項目 | 内容 |
|---|---|
| `activate` / `activate_keys` / `activate_done` | サービス起動、TSF 登録の HRESULT、起動完了 |
| `deactivate` / `key_focus` / `pop_context` | サービス終了、フォーカス通知、コンテキスト離脱 |
| `native_message` / `native_skip` / `key_unmapped` | `PM_REMOVE` で取り出したキー（`vk`・`up`・`lparam`・`tagged`）、処理しなかった理由、対応キーなし |
| `key_dispatch` / `key_result` | 物理入力と同期編集要求。`hr`、`edit_hr`、`consumed`、`ms` |
| `core` | コアに渡したイベントと結果。`kind=3` は押下、`4` は解放、`kind=0 code=0` は非同期更新。`core_ms` はセッション準備とコア処理、`sensitive` は学習対象外の欄を示す |
| `composition_readback` / `edit_done` | 詳細トレース時のホストへの書き込み確認（`match`、文字列は記録しない）と編集完了。`host_changed=0` は表示の書き換えなし |
| `composition_terminated` / `key_host_consumed` / `learn_external_commit` | 未確定入力の外部終了、ホストが先に消費したキー、ホストによる Enter 確定の学習 |
| `key_stale` | 解放を受けなかった押下状態を次の押下時に破棄。解放は合成しない |
| `input_delivery_ready` / `input_delivery_failed` / `input_unhook_failed` | UI スレッドの `WH_GETMESSAGE` フックの登録・解除の結果 |
| `replay_send` / `replay_sent` / `replay_bypass` / `replay_failed` | 編集後の再送要求、`SendInput` の結果、自己再送の透過、部分失敗。`fresh=1` は主キーの新規押下に先立って解放を足したこと |

遅延は `core_ms`、`edit_done ms`、`key_result ms` でコア・ホスト反映・同期編集全体を分けて見る。`0ms` はサブミリ秒を保証しない。画面描画の完了と非同期候補の待ち時間は別。

同じキーの `replay_send` と `key_dispatch` が循環する場合は再捕捉を疑う。正常な自己再送は `replay_bypass` を経てアプリへ渡る。TSF のキー通知と `PM_NOREMOVE` では Lua を実行しない。配送の実装は [アーキテクチャ](architecture.md#アダプタの入力配送)。

## 変換精度

`cases.tsv` は 1 行に `読み<TAB>表記`（3 列目以降は無視）。`KAKIUME_PROBE_LIMIT` で先頭 N 行に制限し、`KAKIUME_PROBE_SHOW` で外れた例を N 件表示する。設定したローマ字表で打鍵し、ライブ結果・Space 後の表記との一致率と、辞書の上位 100 経路に正解が入る割合を測る。履歴を正解に使うなら学習を無効にする。

```sh
KAKIUME_PROBE_SETTINGS=settings.jsonc KAKIUME_PROBE_CASES=cases.tsv \
  cargo test --manifest-path core/Cargo.toml --release accuracy_probe -- --ignored --nocapture
```

## 変換遅延と固定表記

実辞書・実モデル（`~/.3pino-works/kakiume` 配下）で、打鍵の処理・ライブ変換・Space 後の候補表示の時間を分けて測る。固定表記のテストは指定した実辞書で候補順位と表記の保持を検証する。いずれも通常は実行しないテスト。

```sh
cargo test --manifest-path core/Cargo.toml --release timing -- --ignored --nocapture
KAKIUME_TEST_DICTIONARY=/path/to/mozc.kdict \
  cargo test --manifest-path core/Cargo.toml fixed_context_with_real_dictionary -- --ignored --nocapture
```
