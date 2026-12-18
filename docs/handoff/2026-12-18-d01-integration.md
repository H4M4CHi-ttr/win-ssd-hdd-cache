# D01　統合前の審査単位とWindows実証の順序

2026-12-18　[レビュー依頼](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/3#issuecomment-7826271307)に対応する確認。比較したmainは `9e3275077a897653586ba9c4d9b18e8fcba9d3f2`、開発先端は `709074d2adc7696b8ef81698639c6364bbfe8c5b`。累積125ファイル。今回の追加差分はまだ下表の検証先端に含まれない。D01・後続ゲートは未受入。

## 先行11段を先に分離する

mainからの元の10コミットをそのまま取り込まず、保存済みの11差分を独立に審査する。第11段のツリーは `23fc2cf` の内容に一致。**ツリーの一致は、同じ祖先やレビューの移行を意味しない。** 表の識別子はコミットではなく内容を照合するためのGitツリーの先頭10桁。

| 段 | 審査する境界 | 結果ツリー |
| --- | --- | --- |
| 01 | 観測器の開始・終端、最上位の条件。P04単独の責務を確認 | `1bc0b53c5c` |
| 02 | Windows照合器。実機照会をCIで実行しない | `3afe1b7016` |
| 03 | 独立NTFS実験。コールバックと解除時の責務 | `7be358f29b` |
| 04 | 01〜03のホスト検査。試験ゼロを受理しない | `f9f81bbb3e` |
| 05 | 共有・補充元・FLUSHの反例 | `67b44b95ab` |
| 06 | 保存書庫の全要求・完了と範囲照合 | `2a58b7cca8` |
| 07 | 実測の限定範囲、未判定と証拠保全 | `7f114bd4fc` |
| 08 | 06を使う生QPC照合。UTC保留と因果の限界を維持 | `889bba91d7` |
| 09 | upper／lower／独立停止の比較 | `3fdc8474db` |
| 10 | DSM入力と転送根拠の分離 | `ca2050b625` |
| 11 | 起動途中の未観測、13件未回収の維持 | `9bfa46b1a6` |

## 既存のDraftを比較元ごとに確認する

各行は直前の結果に依存する。先端を直接mainに向けると先行差分まで入る。[#121](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/121) は将来のwrite-back検討Issueで、PR列や初版の機能には含めない。

| 段 | PR | 比較元 → 先端 | 変更ファイル | 当該比較で成功した検査 | 審査単位 |
| --- | --- | --- | ---: | ---: | --- |
| 12–28 | [#119](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/pull/119) | `23fc2cf → 35da730` | 27 | 8 | 停止・受入に必要な証拠。モデルと実測を分離 |
| 29–33 | [#120](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/pull/120) | `35da730 → 9ee1943` | 10 | 8 | 直接オープンの比較方針と観測条件 |
| 34 | [#122](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/pull/122) | `9ee1943 → 696ad18` | 29 | 4 | Windows用発行器と判定器の境界 |
| 35 | [#123](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/pull/123) | `696ad18 → ee1f69c` | 12 | 8 | 旧補充元の最後の参照と実端点 |
| 36 | [#124](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/pull/124) | `ee1f69c → 46f570a` | 10 | 4 | NTFS拡張の局所拒否候補 |
| 37 | [#125](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/pull/125) | `46f570a → cca55a2` | 9 | 8 | DSM要求・入力の同一性 |
| 38 | [#126](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/pull/126) | `cca55a2 → 0163fef` | 5 | 8 | 先行対照を実行するCIの証拠 |
| 39–46 | [#127](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/pull/127) | `0163fef → 7017cf0` | 13 | 4 | 最初の3試行と昇格未確認の発行記録 |
| 47–49 | [#128](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/pull/128) | `7017cf0 → d9c8a31` | 6 | 8 | 購入候補の接続前調査。実機未確認 |
| 50–55 | [#129](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/pull/129) | `d9c8a31 → 709074d` | 14 | 4 | 親の実測、別起動の列挙対照、除外判定 |

1. 照合時に各PRの共通祖先と比較元が一致した。元の11パッチと後続44コミットを別インデックスで順に適用し、55個のツリーを照合した。最終ツリー `47c4f514aca48c0af1b675bc8337ab928389f86c` から逆順に戻すとmainのツリーに一致した。現PRの成功64件は当該比較に限る。
2. 推奨は11段の独立受入後、対応する新しい先端から12段以降を上表の単位で再構成する方法。各単位で期待する直前ツリーが一致するときだけ適用し、変更ファイル、差分、結果ツリー、CI、担当外の独立レビューを確認する。単位内でも各コミットの根拠は保持する。比較元が進んだら共通祖先と競合を再確認し、相違箇所の再審査まで止める。
3. 元履歴の導入を所有者が選ぶ場合も、元の10コミットの中間状態を別途審査する。既存PRを利用し続ける条件は、対象の比較元が祖先として一致し、[3点比較](https://docs.github.com/en/pull-requests/reference/branches#three-dot-and-two-dot-git-diff-comparisons)と統合結果が審査範囲と一致すること。squash後に後続の比較元を機械的に変更しない。既存PRの比較元、main、Issue状態は今回変更しない。
4. #117の起動区間の構成判断、#118の統合先CIは各Issueで確認する。チェックの合格を機器の資格、失われた記録の回収、D01の合格に置き換えない。

## 次の独立レビュー単位

| 対象 | 変更部分と事前検証 | Windowsでしか決まらないこと |
| --- | --- | --- |
| #112 | [親の元CREATEを追う設計](../adr/0023-d01-windows-open-observation.md#dec18-live-kd)と[代替の早期判定](../contracts/io-coverage.md#d01-fixed-volume-check) | シンボルと停止境界を確認後、1件の元要求・付与・実ハンドルの対応。既存の3経路収録は反復しない |
| #113 | [IOCPと遅い取消し](../evidence/P04.md#dec18-cancel)。単独で審査可能 | 実サービスの終了、発行元・全child・SSDの使用終了とFLUSH順 |
| #114 | [Windowsでの非保護対照A](../evidence/P04.md#dec18-extend-a)でNTFSの実拡張と独立下位受領1件を確認。保全・復元・残留確認は完了 | 解除の数値結果と両層の終端、監視境界、通信重複・MBR履歴の判定が残る。[比較条件](../../experiments/d01-ntfs-veto/README.md#registered-extend)は未充足。Bは未発行 |
| #116 | [入力範囲の取得](../evidence/P04.md#dec18-range)。P04の形式とは独立 | 保留前後の入力、転送先・拒否を直接確認。実験の表の検査から破壊的操作を許可しない |
| #3 CI・#115 | 先行の#114、#116と#128の後に[ホスト検査](../development.md)を接続。受入対象は合成処理の実行証跡まで | [実機候補](2026-12-17-d01-device-pair.md)は到着待ち。個体・接続先・ドライバー・健全性の取得は未実施 |
