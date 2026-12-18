# 設計文書の入口

更新: 2026-12-18（日本時間）。設計文書と実装証拠を区別します。host試験の成功は製品driver・実機安全性の証拠ではありません。

[D01の統合順とWindows実証の残件](handoff/2026-12-18-d01-integration.md)で先行11段、Draft #119〜#129、次の独立レビュー単位を確認できます。

| 文書 | 目的 |
|---|---|
| [正式設計](superpowers/specs/2026-11-02-win-ssd-hdd-cache-design.md) | 目的、非目標、選択肢、段階構成、安全契約 |
| [インターフェース契約](contracts.md) | 先行して固定するオフライン形式と純粋関数、後続ABIの凍結条件 |
| [host表示・CLI契約](contracts/host-formats-v1.md) | strict JSON、明示null、具体型、固定出力と終了code |
| [計画checker契約](contracts/planning-checker-v1.md) | schema/approval/DAG/label/相対リンクのread-only検査 |
| [全Issue監査](issue-audit-2026-11-02.md) | 依存・承認状態・担当欠落の是正と未解決gate |
| [Phase 2統合・F06着手条件](evidence/2026-11-03-phase2-integration.md) | PR68/70/71/72、二OS CI、16課題受入と残るlab gate |
| [F06 host replay](evidence/F06.md) | 独立oracle、故障model、bounded CLI、検査の範囲と受入証拠 |
| [F07 coherence](evidence/F07.md) / [F11 lifetime/error](evidence/F11.md) | 合計13固定traceと17テスト、手導出期待値・独立review・二OS CI |
| [P01 capture envelope](contracts/capture-envelope-v1.md) / [実装証拠](evidence/P01.md) | 収集後の相関・欠落検査。Windows coverage/producer/権限の認定ではない |
| [P02 bounded producer契約](contracts/capture-producer-v1.md) / [計画・証拠](evidence/P02.md) | 固定容量のRust coreとcompile-only WDK snapshot。実callback・装着・transportなし |
| [P03 capture v2契約](contracts/capture-envelope-v2.md) / [実装証拠](evidence/P03.md) | PR88で受入済み。Windows296/Linux299のhost CI。不明Informationを保持するoffline形式拡張 |
| [P04 probe契約](contracts/upper-candidate-probe-v1.md) / [計画](superpowers/plans/2026-11-03-p04-upper-probe.md) / [証拠](evidence/P04.md) / [候補source](../experiments/stack-trace/probe/README.md) / [C境界ADR](adr/0018-capture-probe-language-boundary.md) | PR91でsource/build受入。host Windows342/Linux344、両OS C69、実WDK link・有効Win32 collector linkを確認。12月の[隔離環境での限定観測](evidence/P04.md#dec-versions)は別承認の対象固定版 |
| [portable継続境界の監査](portable-boundary-audit-2026-11-03.md) | F11の限定scopeと、解除しないWindows/lab gate |
| [portable受入・次の観測準備](evidence/2026-11-03-portable-integration.md) | F07/F11 main統合とP01の限定scope・契約review |
| [Windows工程への引き継ぎ](handoff/2026-11-03-windows-next-step.md) | 12月の配置保持・サービス登録保持の起動結果、保全・復旧、実構成の資格審査の残件 |
| [#115 初回のHDD・SSD評価候補](handoff/2026-12-17-d01-device-pair.md) | ST3500413ASとBC501の公開資料、到着後の読取り手順、健康基準、仮想化の限界、検証用区画案。実機未照合 |
| [main統合・D02受入履歴](evidence/2026-11-02-main-integration.md) | PR54〜67、CI、公開範囲、残るlab/owner gate |
| [host基盤の受入履歴](evidence/2026-11-02-host-foundation.md) | 統合前の10実装、独立レビュー、Linux/Windows実行結果 |
| [D01捕捉境界](adr/0004-interception-boundary.md) | [経路別の証拠と未受入条件](contracts/io-coverage.md)を比較。捕捉位置は未採択 |
| [保護中の直接オープンと互換性](adr/0022-d01-direct-open-compatibility.md) | [ディスクと子区画の観測条件](contracts/d01-open-observation.md)と、通常のNTFS利用・読取りを残す4案。比較順は開発方針として採用、製品方式の最終採択は保留 |
| [直接オープンをWindowsで観測する境界](adr/0023-d01-windows-open-observation.md) | [発行と取得記録の照合](../experiments/d01-direct-open/README.md)。発行側、ドライバーの呼出し順、最初の作用を区別。隔離Windowsでの実測前 |
| [D01のNTFS拒否実験](adr/0021-d01-ntfs-veto-experiment.md) | 対象のロック・マウント解除を転送前に拒否する独立実験。観測専用P04と区別し、実行には別承認が必要 |
| [D02整合性契約](adr/0013-coherence-model.md) | 受入済みportable traceと有限checkerの範囲 |
| [D03 engine比較](adr/0005-cache-engine.md) / [境界](contracts/engine.md) / [実測](evidence/D03.md) | OCF source調査とoriginal Rust host spike。Windows/製品受入とは別 |
| [開発手順](development.md) | exact Rust、CLI例、least-privilege host CIとその限界 |
| [検証とリリースゲート](validation.md) | 整合性オラクル、障害注入、性能、証拠、公開の条件 |
| [セキュリティ・配布設計](security-and-distribution.md) | 特権境界、署名、HVCI、供給網、回復 |
| [Windows管理画面の選定](adr/0020-windows-management-ui.md) | eguiとeframeを選んだ理由、管理操作の権限、実装時の検証範囲 |
| [判断記録](decisions.md) | 採択済み方針と、実証待ちの選択を区別 |
| [エージェント運用](agent-routing.md) | Luna / SOL / Astra、依存関係、レビュー、エスカレーション |
| [実装計画](superpowers/plans/2026-11-02-win-ssd-hdd-cache-plan.md) | 責務別ファイル構成、作業順、Issueとの対応 |
| [バックログ](backlog.md) | 全Issue、難易度、依存関係、最初に着手できる課題 |
| [一次資料](references.md) | 調査根拠と確認日 |
| [今回の整備・検査記録](planning-validation.md) | 文書/Issue/ラベルの照合と、未実施事項 |

文書の優先順位は **安全契約 → 採択済みADR → インターフェース契約 → Issue**。矛盾を発見したら実装で辻褄を合わせず、Issueに報告して設計を更新します。

## 状態の読み方

- **採択済み方針**: この計画の制約。実装・実機検証の完了を意味しません。
- **設計ゲート**: 選択・API・安全性の証拠を確定する課題。後続課題はゲートが閉じるまで着手しません。
- **planned path**: 将来作成するソース/テストの正確なパス。現時点で存在するという意味ではありません。
- **合格**: 指定した証拠、レビュー、環境の記録がそろった状態。Issueのcloseだけでは代用できません。

通常のパッケージ依存利用と、ソースvendoring/外部contributionの受付は区別します。ライセンス、公開範囲、証明書購入・署名主体は所有者の判断事項です。本計画はそれらを勝手に変更しません。

