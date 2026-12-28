# yomitore の技術仕様

実装内の型・定数と、対応するテストを参照する。外部 API の実データを使う評価と実端末での表示は、以下の自動テストの対象外である。

| 仕様 | 実装とテスト |
| --- | --- |
| 環境変数からのキー取得、モデルとカテゴリの保存と Unix の権限 | [config.rs](../../src/config.rs) の読み込み・保存テスト |
| API のモデル、タイムアウト、HTTP 応答と空本文の扱い | [api_client.rs](../../src/api_client.rs) のリクエスト型・定数と応答テスト |
| 選択内の均等抽選、数式禁止の指示、文字数と指示の反復 | [category.rs](../../src/category.rs) の `generate_text_prompt` とテスト |
| 文字数の候補と画面の状態 | [app.rs](../../src/app.rs) の `MENU_OPTIONS`、`ViewMode` |
| Jev の質問、応答の型・値域、採点と判定の境界、Groq の改善点 | [evaluation.rs](../../src/evaluation.rs) の `jev_questions`、`JevEvaluation`、`Judgment` とテスト |
| 評価失敗時と診断モードの記録抑止、保存の再試行 | [main.rs](../../src/main.rs) の評価処理・テストと [stats_store.rs](../../src/stats_store.rs) の再試行テスト |
| キーとマウスの操作、入力の折り返し、ダイアログとメニューの表示 | [events.rs](../../src/events.rs) の `AppAction` と入力テスト、[ui.rs](../../src/ui.rs) の描画テスト |
| 端末の最小サイズと復元、エラーの種類 | [tui.rs](../../src/tui.rs) の定数・復元テストと [error.rs](../../src/error.rs) の `AppError` |
| 成績の JSON 形式、v1・v2 から v3 への移行、バックアップ、排他書き込み | [models.rs](../../src/models.rs) の `TrainingResult`・`RecordedOutcome` と [stats_store.rs](../../src/stats_store.rs) の保存・移行テスト |
| バッジ、連続正解数、バディ、失効時間 | [stats.rs](../../src/stats.rs) の成績テストと [stats_store.rs](../../src/stats_store.rs) の失効後の再起動テスト |
| 日次・週次の集計期間、ヒートマップ、得点の平均と中央値 | [stats_analysis.rs](../../src/stats_analysis.rs) の集計処理と [stats.rs](../../src/stats.rs)・[reports.rs](../../src/reports.rs) のテスト |
| ヘルプのビルド時変換、埋め込み、表示 | [build.rs](../../build.rs)、[help.rs](../../src/help.rs)、[ui.rs](../../src/ui.rs) のヘルプ描画テスト |
| 最低対応 Rust バージョン、依存関係、整形、リント、依存検査 | [Cargo.toml](../../Cargo.toml)、[Cargo.lock](../../Cargo.lock)、[clippy.toml](../../clippy.toml)、[deny.toml](../../deny.toml)、[Makefile](../../Makefile)、[Check ワークフロー](../../.github/workflows/check.yml) |

## 出題前の検査

文字数より意味と事実の正確さを優先する。
生成後に同じ Groq モデルで本文を 1 回検査する。
JSON の `coherent` と `accurate` が両方とも `true` の場合だけ出題する。
不合格、応答形式の異常、通信失敗の場合は本文を表示しない。
利用者は `n` キーで再生成できる。

## マウス操作

全画面でマウス入力を受け付ける。操作ラベルに重ねると色を反転する。
左クリックで操作を実行する。文字数をクリックすると練習を開始する。
ダイアログの表示中は背後の操作を受け付けない。
レポートは `r:閉じる`、ヘルプは `h:閉じる` で閉じる。
ホイールの対象は [操作説明](../HELP.md) に示す。

## 設定画面

モデル ID の入力欄を左クリックすると、その欄にフォーカスが移る。
空欄で保存した場合の既定値を入力欄の下に示す。
その次の行に [Groq Playground](https://console.groq.com/playground) の URL を表示する。

## GitHub Releases の保持

[Issue #87](https://github.com/tkumata/yomitore/issues/87) に基づく運用である。[Release ワークフロー](../../.github/workflows/release.yml) は、新規公開が成功した場合と対象バージョンが公開済みの場合に保持処理を実行する。

対象の選択と削除は [prune-releases.sh](../../.github/scripts/prune-releases.sh) が行う。公開済みのプレリリースも含めて保持件数を判定する。ドラフトと Git タグは保持する。[模擬 API テスト](../../.github/scripts/test-prune-releases.sh) は保持件数、複数ページ、公開日時と同時刻の並び順、ドラフトとプレリリース、一覧・削除の失敗と再試行を検証する。

## ローカル検証

```sh
make check build
actionlint
shellcheck .github/scripts/*.sh
bash .github/scripts/test-prune-releases.sh
```

個別の Rust テストは `cargo test --locked <モジュール名>` で絞り込める。
