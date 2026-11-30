# Issue #80 成績画面の週次グラフを変更する

## Status

- Phase: verified
- Approval: approved

## Goal

成績画面の週次グラフを、ヒートマップと同じ四角の記号で表示する。

## Scope

- `src/reports.rs` の週次グラフの描画と、記号と色の回帰テスト。

## Required Behavior

- 必須。アプリは週次グラフの棒を、日次ヒートマップと同じ `■` の繰り返しで表示する。
- 必須。アプリは合格を緑、不合格を赤、要確認を黄で表示する。
- 必須。アプリは過去 4 週の週番号、結果のラベル、件数を従来どおり表示する。
- 必須。アプリは件数と表示幅から棒の長さを求める既存の計算を使う。0 件の行は件数だけを表示する。

## Tasks

### Task 1: 週次グラフの棒を四角で表示する

- Objective: 週次グラフと日次ヒートマップの記号をそろえる。
- Scope: 週次グラフの記号を既存の `HEATMAP_CELL` に置き換える。
- Acceptance Criteria: 3 種類の結果の棒が `■` で表示される。各棒の色は既存の配色と一致する。0 件の行に棒は表示されない。
- Verification: 描画テストで 3 種類の結果の記号と色、および 0 件の表示を確認する。`make check` と `make build` を実行する。

## Open Questions

- なし。

## Verification Results

- 描画テストで、`■` の個数、緑・赤・黄の配色、0 件の行に棒が出ないことを確認した。
- `make check` は整形、Clippy、全 78 件のテストに合格した。`make build` は成功した。
- 実端末での目視確認は未実施。

## References

- [Issue #80 成績画面の週次グラフを変更する](https://github.com/tkumata/yomitore/issues/80)
- [統計管理の仕様](../../current/SPECIFICATIONS.md#37-統計管理-statsrs)
