# Issue #120 設定画面で任意のカテゴリを追加する

## Status

- Phase: completed
- Approval: Jev Noul 0.72

## Goal

利用者が追加したカテゴリを練習文の抽選に使えるようにする。

## Scope

設定画面、設定ファイル、抽選への受け渡し、操作説明を更新する。

## Non-goals

カテゴリの削除と改名は対象外とする。

## Required Behavior

Jev の Choice に基づき、次の仕様を採用する。

- 入力欄は 40 セル幅の 1 行とする。半角も含めて最大 20 文字とする。
- 同じ行に反転した「 追加 」を置く。追加時に選択する。
- ユーザの確認に従い、操作欄の最下行にボタンを置く。
  Save / Cancel の下に操作説明と設定の注意を置く。
- Save で追加を確定する。選択を解除しても候補は残す。

## Task 1: 保存と生成

- Objective: 追加した名前を再起動後も使えるようにする。
- Scope: category、config、app、main を更新する。
- Acceptance Criteria: custom_categories に追加名を保存する。
  categories に選択名を保存する。旧設定も読めるようにする。
  空白だけの名前、制御文字、重複、未登録名の選択を拒否する。
  保存済みの選択だけを抽選する。
- Verification: 設定の往復、不正な設定、生成指示をテストする。

## Task 2: 入力と表示

- Objective: キーとクリックで追加できるようにする。
- Scope: events、ui、操作説明を更新する。
- Acceptance Criteria: モデルの注意を入力欄の直下に置く。
  一覧が長い場合も選択位置を表示する。Cancel と Esc で変更を破棄する。
  Tab でモデル、一覧、入力欄、追加、Save、Cancel の順に移動する。
  入力欄で Enter を押すと追加ボタンへ移動する。
  ボタンで Enter を押すか、左クリックすると追加する。
  追加時に前後の空白を除く。失敗時は理由を表示する。
  次の表示例では空行と一覧の一部を省略する。

  ```text
  モデル ID
  openai/gpt-oss-120b
  空欄で保存すると openai/gpt-oss-120b に戻ります。
  カテゴリ (複数選択可)
  [x] 自治体文書風    [x] 新聞紙風
  新しいカテゴリ (20 文字まで)
  [海洋生物                                ]  追加
   Save   Cancel
  Tab/Shift+Tab:移動 | Enter:次へ・実行 | Esc:キャンセル
  保存すると config.toml から旧 API キーを削除します。先に環境変数へ移してください。
  ```

- Verification: テスト端末で入力の境界、反転、配置、追加、取り消しを確認する。
  全角 20 文字を表示し、21 文字目と改行を拒否することを確認する。
  make check を実行する。

## 検証結果

依存関係、書式、Clippy の検査に合格した。
自動テストは 101 件すべてに合格した。
実端末での表示と GroqCloud への送信は未確認である。

## References

- [Issue #120](https://github.com/tkumata/yomitore/issues/120)
- [設定と生成の仕様](../../current/SPECIFICATIONS.md)
