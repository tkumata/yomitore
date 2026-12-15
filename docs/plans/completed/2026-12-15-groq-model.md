# Issue #115 Jev の API Key を環境変数から取得できること

## Status

- Phase: completed
- Approval: Jev 1.14.0 (Noul 0.79)

## Goal

両サービスの認証情報を設定から分離する。GroqCloud のモデルを変更できるようにする。

## Scope

起動処理、タイトル、設定、Groq の通信、関連テストと利用者向け文書を対象とする。

## Non-goals

採点方法、Jev のモデル、履歴、依存関係は変更しない。

## Required Behavior

- 起動時に JEV_API_KEY と GROQ_API_KEY だけを使う。前後の空白を除く。
- 未設定、空白のみ、取得不能なら不足した変数名をタイトルで一度警告する。
- Enter または Esc で警告を閉じる。キーの値は表示しない。
- 旧設定の api_key と jev_api_key は無視する。起動時に削除しない。
- Jev の Choice に従い、削除を画面で予告し、モデル保存時に旧キーを除く。
- groq_model の未指定時と空欄保存時は openai/gpt-oss-120b を使う。

## Task 1: 認証と設定

- Objective: キーをファイルに保存しない。
- Scope: config、main、app、events、ui。
- Acceptance Criteria: 両方がある場合は警告しない。不足時は対象の通信を止める。
  設定でモデルを編集できる。取消時は適用しない。
  保存時は無関係な項目と既存の原子的な書き込みを維持する。
  壊れた設定は通知し、上書きしない。
- Verification: 環境変数の有無の全組み合わせ、画面操作、旧設定の保存と再読込を確認する。

## Task 2: モデルの適用と手順

- Objective: 保存したモデルを練習文と改善点の生成に使う。
- Scope: api_client、main、README.md、docs/HELP.md。
- Acceptance Criteria: 保存直後と再起動後に同じモデルを使う。
  両文書に環境変数、移行方法とモデル設定を記載する。
- Verification: リクエストのモデルと呼び出し元を確認する。make check を実行する。

## 検証結果

- 依存関係の検査は重複の警告あり。整形、Clippy、テスト 97 件、ビルドは成功した。
- 疑似端末で両キーの有無の 4 通りと空白の扱いを確認した。
- 旧キーを含む一時設定で保存と再起動を確認した。無関係な項目は残った。
- Groq の両経路からリクエストの model までコードで確認した。実通信は未検証。

## References

- [Issue #115](https://github.com/tkumata/yomitore/issues/115)
- [技術仕様](../../current/SPECIFICATIONS.md)
