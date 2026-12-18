# D01　統合前の審査単位とWindows実証の順序

2026-12-18　[Proレビュー依頼](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/3#issuecomment-7826271307)と[第61段の追補](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/3#issuecomment-7839179392)に対応。比較したmainは `9e3275077a897653586ba9c4d9b18e8fcba9d3f2`、検証先端は [#139](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/pull/139) の `a8e73d4f74a2c3623e146dba9ee44e03a2046ec7`。累積162ファイル。この表自身と通常ファイル版へのリンク補正は検証先端の後に置く。main未統合、D01と後続ゲートは未受入。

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
| 56 | [#130](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/pull/130) | `709074d → 4da5223` | 3 | 2 | 親CREATEを追うADR-023と固定区画提示の限界 |
| 57 | [#131](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/pull/131) | `4da5223 → 80f710f` | 6 | 4 | 取消通知と実際の完了を分離するIOCP対照 |
| 58 | [#132](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/pull/132) | `80f710f → 668fd4f` | 22 | 4 | NTFS拡張の対照と下位受領の照合 |
| 59 | [#133](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/pull/133) | `668fd4f → ec42e0e` | 6 | 8 | DSM入力の上限と対象内の範囲判定 |
| 60 | [#134](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/pull/134) | `ec42e0e → 23bedb2` | 8 | 8 | 合成テストのCI接続と第55段までの審査表 |
| 61 | [#135](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/pull/135) | `23bedb2 → c2e1edd` | 3 | 2 | 非保護Aの実拡張・独立下位受領と、復旧の分離 |
| 62–63 | [#136](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/pull/136) | `c2e1edd → a7f5897` | 10 | 8 | MBR履歴・D-SACK・制御分類。2件目はCIの必須一覧の同期 |
| 64 | [#137](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/pull/137) | `a7f5897 → f57e6c3` | 14 | 8 | 解除API、登録解除、監視終了を別々に判定 |
| 65 | [#138](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/pull/138) | `f57e6c3 → d8b99ae` | 11 | 8 | 親CREATE 1件の保持と停止記録の照合 |
| 66 | [#139](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/pull/139) | `d8b99ae → a8e73d4` | 10 | 8 | 制御入力の限定分類。実入力は未取得 |

1. **65コミットを66差分に分けた。** 先行10コミットの代わりに11パッチを適用し、後続55コミットは1件ずつ別インデックスで照合した。第61段は `c2e1edd` のツリー `08d5a06e2a0e492a27427886c4d1ac187fc6d3dc` と一致。第66段のツリー `252e1a1d7657c67b7915c7aa7127cbcfe43f6e1f` から逆順でmainのツリー `15999a0ac6da3866cccfffc009f5c3e5471d043c` に戻った。各PRの共通祖先も比較元に一致した。20件のDraftで成功した124件の検査は当該比較に限り、再構成後のCIは未実行。
2. 推奨は11段の独立受入後、対応する新しい先端から12段以降を上表の単位で再構成する方法。各単位で期待する直前ツリーが一致するときだけ適用し、変更ファイル、差分、結果ツリー、CI、担当外の独立レビューを確認する。単位内でも各コミットの根拠は保持する。比較元が進んだら共通祖先と競合を再確認し、相違箇所の再審査まで止める。
3. 元履歴の導入を所有者が選ぶ場合も、元の10コミットの中間状態を別途審査する。既存PRを利用し続ける条件は、対象の比較元が祖先として一致し、[3点比較](https://docs.github.com/en/pull-requests/reference/branches#three-dot-and-two-dot-git-diff-comparisons)と統合結果が審査範囲と一致すること。squash後に後続の比較元を機械的に変更しない。既存PRの比較元、main、Issue状態は今回変更しない。
4. [#117の起動区間](../evidence/P04.md#dec-ac2-window)は機器別登録と実測時点に限定し、起動途中の空白と[未回収13件](../evidence/P04.md#dec-ac2-retained-hold)を残す。[#118の時刻照合](../evidence/P04.md#dec-clock-118)は保存分の解析完了。統合先で生QPC・UTCの保留・因果未確定を分ける検査が通ることを確認する。どちらもIssueは閉じていない。

### 照合記録を使うとき

- 表の通番は実際に適用した差分の順番。#136の先頭 `0ebc6c1` はCIの必須一覧が古く、`a7f5897` で修正した。2件を同じ審査単位で扱い、後続のPR名・ブランチ名にある番号をコミット通番に使わない。
- ローカルの審査用ZIPのSHA-256は `E9DA60B25D68B70D9F3B401BAFF7C086876D280540473172AE680A846BC47593`。各差分の入力・結果ツリー、変更パス、SHA-256、公開済みの比較元と先端を目録に収録した。先行11段には、元の履歴からファイル単位で取り出すだけでは作れない中間版がある。確認済みの分割差分をそのまま使う。
- 第7段からの通常ファイル版の参照2件は、[別ブランチの固定版](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/tree/51f73ac2f5372f865b57d717b062288bb8490cb0/experiments/file-block-cache)で内容を確認した。後続の文書補正は1度だけ適用する。この列に通常ファイル版の機能は加えない。

## Windowsでの判断に残ること

| 対象 | 変更部分と事前検証 | Windowsでしか決まらないこと |
| --- | --- | --- |
| #112 | [親CREATE 1件の発行部と合成照合](../evidence/2026-12-18-parent-create.md)を検証。同版の型と未収集時の完了先は静的に確認した。新たな実測は未発行。A＋C＋Dを優先 | 元要求からの最初の配送、権限判断、実際の引渡し・終端、実ハンドルの結合。単一区画の限定だけでは原本排他を保証しない |
| #113 | [IOCPと遅い取消し](../evidence/P04.md#dec18-cancel)。単独で審査可能 | 実サービスの終了、発行元・全child・SSDの使用終了とFLUSH順 |
| #114 | [保存したAの再判定](../evidence/2026-12-18-extend-replay.md)で実拡張1 MiB、独立下位受領1件、初期化履歴、受信側の重複報告を確認。保全・復旧は別に完了 | [装着と解除単独の案](../evidence/2026-12-18-unload-boundary.md)が先。元の7件の制御入力、14件の読戻し帰属、通信重複の原因、監視・解除の終端が不足。[A全体](../../experiments/d01-ntfs-veto/README.md#registered-extend)は未受入、Bは未発行 |
| #116 | [入力範囲の取得](../evidence/P04.md#dec18-range)。P04の形式とは独立 | 保留前後の入力、転送先・拒否を直接確認。実験の表の検査から破壊的操作を許可しない |
| #3 CI・#115 | 先行の#114、#116と#128の後に[ホスト検査](../development.md)を接続。受入対象は合成処理の実行証跡まで | [実機候補](2026-12-17-d01-device-pair.md)は到着待ち。個体・接続先・ドライバー・健全性の取得は未実施 |
