# Windows工程の引き継ぎとD01の残件

12月の隔離ラボで得た証拠と、11月の手順の履歴を分けて記載する。製品ドライバーは未実装。本文は機器へのアクセスや管理者操作を許可するものではない。

<a id="dec-handoff"></a>
## 2026-12-12 引き継ぎ

11月のPR #91はsource/build受入。12月の別承認ラボで単一READ、通常WRITE 4条件・mapped・raw 2経路・ゼロ化、TRIMの負例と限定正例、DSM v1/v2分類、LU／HBA照会を記録した。各結果の適用範囲、実測版SYS・collector・ソース差分、証拠ZIPとハッシュは[P04実測証拠](../evidence/P04.md#dec-versions)、AC別の残件は[I/O対応表](../contracts/io-coverage.md)に集約した。成功例は再実測しない。AC4はそこに固定した当該版について適合、今後の版の差分確認は別判定。

[装着単独865a0fc2](../evidence/P04.md#dec-ac3-865a0fc2)は、指定64 MiB RAM LUへの1回の装着・通常PnP列挙で論理原本と割当に変更を観測せず、復旧まで成立した。独立下位74要求の全てに終端応答があり、未分類の変更候補は0件。L2は既存基準へ復元後に残留0件と電源オフ、L1は処理終了時に稼働を確認した。[従来の82要求の区間](../evidence/P04.md#dec-attach)と[途中停止の記録](../evidence/P04.md#dec-ac3-stop)を保持する。今回の合格区間を繰り返さない。

[対象なしの配置保持起動f1b72a0e](../evidence/P04.md#dec-ac2-f1b72a0e)は、[復旧確認cc2d81f7](../evidence/P04.md#dec-ac2-cc2d81f7)を合わせて限定完了。元の復元要求は1回で、差分ディスクの確認時に終了コード3となった記録を維持する。追加の確認では配置・復元を再発行せず、復元後の比較と残留検査を行った。4時点の配置件数は0→1→1→0、対象とP04サービスは各0件。OSスタックとクラスフィルターは不変、既知ファイルの4 KiBはすべて一致した。L2停止とL1稼働を確認済み。このケースは再実施しない。

[サービス保持を意図した別試行と保全記録](../evidence/P04.md#dec-ac2-retained-hold)は準備中に停止。8cdb5a30の配置は1回成功し、再接続・適用とロードの成否は未確認。ed722a7dで同じ差分825 MiBと既存ZIP全207部、固定親の全量ハッシュ、親子関係とOS対照を確認した。試験ログ用ディレクトリの索引先頭4 KiBは全ゼロで、MFTから対象パスを一意に確定できず、13件のログは未回収。ここまでの5件では、復元要求・復旧確認起動は各0回だった。

その後、dc8cb387はUAC取消で昇格前に終了した。追加承認された8156a0f0では固定親と既存の差分ZIP、親子対応情報、旧台帳96件をL0に独立保全した。全量照合後にP04-L2-cleanへ1回復元し、復元後のL2だけを1回起動した。P04の配置・サービス・試験証明書は各0件。L2は正常停止し、L1は隔離したまま稼働を継続した。保全物は復旧後にも照合済み。未回収の13件は存在の有無を含めて未解決で、サービス保持の試行は証拠不足のため未受入。

保全物と旧台帳を維持し、使用済み入口は再発行しない。固定基準8664FE68からの追加占有は保全物込みで約29.27 GiB。40 GiBの上限と512 MiBの停止余力は今回の保全・復旧に限る。12 GiB以内には戻っておらず、新たな試験枠はない。

AC2ではサービス登録を保持した対象なし起動、他の対象外I/O、クラス全体への登録の影響が未確認。起動中の一時的なロードの有無は4時点の記録では判断できない。AC3の未知変更に対する転送前の停止・拒否、迂回構成の除外は未受入。controller／firmwareの資料調査は結論②で終了、有効化可能0組。資格審査は「対象実構成が未確定」の1件で保留する。D01全体・D04/G1/W01等の後続ゲートは未受入。本書は試験実行・device登録・公開の承認ではない。

## 2026-11-03時点の履歴　当時あるもの・ないもの

以下の旧手順・依頼文は11月時点の経緯として保存する。12月に終了した資料調査・成功例の再実行指示ではない。対象実構成が新たに指定された場合は差分と承認範囲を確認して再利用する。

| 成果物 | 現在地 | それだけでは証明しないこと |
|---|---|---|
| [F06 replay](../evidence/F06.md)、[F07](../evidence/F07.md)、[F11](../evidence/F11.md) | 純粋Rustの独立oracle、13固定trace、順序・寿命・error回帰 | 実IRP/MDL/DMA、全mutation捕捉、driverの動作 |
| [P01 audit](../evidence/P01.md) | 収集後のログの欠落・相関・counterを検査するRust CLI | producerの正直さ、取得権限、対象mapping、Windows coverage |
| [D09 proof](../evidence/D09.md) | 小さいRust coreとRust/C-WDK imageのcompile/link・host ABI | driver load、実callback・IRQL・rundown、HVCI適合 |
| [P02 bounded producer](../evidence/P02.md) | Rust core32testsとC scalar56cases、実WDK object-only buildまで受入済み | live callback・transport・rundown・実machine mapping |
| [P03 capture v2](../evidence/P03.md) | PR88で実装・受入済み。Windows296/Linux299のhost CI | producerの診断・実boundaryを自動投影しない |
| [P04観測probe/collector](../evidence/P04.md) | PR91でsource/build受入。host Windows342/Linux344、C69/両OS、Win32 collector link・実WDK4TU/kernel link成功 | 未登録・未load・実traceなし。source/build成功も実機安全性ではない |
| 製品driver・installer・service・Tauri GUI | **未実装**。依存gate待ち | build成功やIssue closeを製品の安全認定にしない |
| 実Windows11 capture・実機性能・電源/撤去試験 | **未実施** | hosted Windows Serverのhost testsでは代替できない |

主実装はRustのまま。Windows境界だけ必要性をADRで説明した小さいC/WDK等を許容します。HDDが唯一の正本、clean read cache / Write-Invalidate、write-backとpersistent cache reuseなし、という方針は変えません。

### 次の小さい受入単位

1. **指定されたWindowsのread-only inventory。** OS/build、実stack、controller/bus、候補targetの関係とqueryの可否を記録する。アクセスできない情報はUNAVAILABLE、空結果はEMPTY。実験成功や対応済みに置換しない。
2. **P04の対象適合性・登録/回復手順のレビュー。** upper候補の限定source/buildは受入済み。inventoryと照合し、既存boot/pagefile/dump等の特殊用途除外、実filter順序、target-specific登録、実効ACL、停止と回復経路を具体化する。lower-SRB候補が必要なら別契約とする。これは製品位置の採択でもD04一般契約の完了でもない。既存sourceをそのままloadしてよいという判断を先取りしない。
3. **必要と判明した差分だけをsource/buildで再検証。** inventoryや独立reviewがP04の未対応条件を示した場合は、限定Issue・契約・固定negative testsを先に追加する。受入済み部品を理由なく再実装せず、source/compiler/WDK/image digestを更新して実CIを通す。install/loadの許可はsource変更許可から推測しない。
4. **別承認の使い捨てlabで観測。** 対象、install/load、信頼設定、許可workload、rollbackを明示してから実行する。[coverage matrix](../contracts/io-coverage.md)と相関logを照合し、独立review後にD01の採否を判断する。

この順序は、すべてのsource/build準備がinventory完了を待つという意味ではありません。[P02 #83](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/83)はbounded producerと非loadable snapshot objectまで受入済み。[P04 #89](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/89)では、未確認の対象機械を仮定せずcallback・forward・rundown・control transportの限定契約、同じdriver sourceの疑似DDI試験、実WDK link、Rust collectorのsource/buildを受入済みです。残る実Windowsの事実はhost modelやhosted Windows Serverのbuildで補えません。source準備と別承認の実機観測を区別します。

source/build準備をG1前に行うこと自体は禁止していません。ただし、実stackの未確認事項を都合のよい仮定で埋め、既存のD01/D04/D10/F08/F09/G1を解除しません。新しい小作業は依存・scope・受入条件を独立reviewしたうえでIssue化します。単にready件数を増やすためにgateを消しません。

### 最初に指定が必要な情報

| 項目 | 必要な指定・確認 |
|---|---|
| inventoryの対象 | どのWindows11 VM/PCでread-only調査を行ってよいか。実験用targetへのアクセス許可とは別 |
| exact environment | Windows build/revision、architecture、候補bus/controller/driver stack。現在値は実際に確認し、過去の会話から確定しない |
| 将来のlab候補 | 廃棄可能なデータ用target、OS/boot/pagefileとの分離、snapshot/backup/console/rollbackの可否。disk番号だけで恒久identityとしない |
| 変更操作の権限 | install/load、mutation、署名mode、Verifier、power/removeは操作別に明示。read-only inventory許可から推論しない |
| 所有者判断 | GOV01のlicense/外部貢献/製品配布、D08の署名主体・鍵・費用等は別。public化とActions許可だけでは完了しない |

最初の工程にformat、raw write、lock/dismount/offline、boot/security設定変更、証明書購入は不要です。VMware/Hyper-V/App Sandbox等の過去の検討だけで現在のlab構成を推測しません。

### Codexへ渡す最初のプロンプト

以下は**ユーザーがinventory対象として指定したWindows環境**で使う文面です。指定がなければ対象だけ確認して止めます。driverをinstallするプロンプトではありません。

```text
H4M4CHi-ttr/win-ssd-hdd-cache の D01 #3 のため、指定されたWindows環境のread-only inventoryを行ってください。
まず最新main、AGENTS.md、docs/handoff/2026-11-03-windows-next-step.md、experiments/stack-trace/README.md、ADR-004、io-coverage.md、D09/P01/P02/P03/P04の証拠と未完gateを確認してください。既存のdirty worktreeを保存してください。

目的は実stackの事実と不明点を返すことだけです。P04の観測candidate sourceはありますが実機qualificationは未完で、製品driverは未実装です。D09/P04 imageをloadせず、P01のinternally_completeやP04のterminal/reconciliationをD01 PASSにしないでください。

1. 対象Windowsの正確なbuild/revision・architecture、Git/Rust/VS/SDK/WDKの導入状態を、既存のread-only queryで確認する。新たなインストールはしない。
2. Microsoftの当該build向けPnPUtil構文と pnputil /? を確認し、許可された権限の範囲でdisk deviceのstack/services/driversを照会する。必要なら以下のenum queryだけを使う:
   pnputil /enum-devices /class DiskDrive /stack /services /drivers
   権限不足、非対応flag、失敗、空結果は区別して報告。自動昇格や設定変更で回避せず、必要な限定queryと理由を提示して確認を求める。
3. origin候補、cache候補、OS/boot/pagefileを取り違えないための既存情報を整理する。serial/instance ID/ユーザーpath等を含む原本はlocal/privateに保持する。公開文書にはfreshな匿名ラベルと必要な非機密要約だけを使い、raw出力をIssue/Actionsへuploadしない。
4. 不明なrange変換、SRB形式、filter順序、target専有性を推測しない。query実装がまだないなら「未実装/未確認」とする。PnP inventoryは実mutation coverageの証拠ではない。
5. 得られた事実、実行command/exit、未確認事項、probe限定契約で先に解決すべき問いを返す。この工程でsource/driver/registry/storage/boot設定を変更しない。

禁止: driver install/load、format/raw write、lock/dismount/offline、BypassIO変更、Secure Boot/HVCI無効化、test-signing/Verifier変更、障害注入、購入・release。これらは別の明示承認とreview済みlab手順が必要です。
```

inventoryが戻れば、Pro/独立review側でP04の適用可否、target-specific登録、実効ACL、特殊用途の除外、停止/回復手順と必要なsource差分を検討できます。その後の観測は別承認です。必ずしも同じ製品名のエージェントである必要はありませんが、指定Windows環境にアクセスできる実行者が必要です。

### 一次資料で再確認した注意点

2026-11-03にMicrosoft資料を再確認しました。

- [PnPUtil構文](https://learn.microsoft.com/en-us/windows-hardware/drivers/devtest/pnputil-command-syntax): `enum-devices`の`stack/services`と`drivers`には導入versionの違いがあります。文書は管理者command promptを案内しており、すべての環境で非昇格の成功を保証しません。権限不足は情報不足として扱います。
- [storage filter dispatch](https://learn.microsoft.com/en-us/windows-hardware/drivers/storage/storage-filter-driver-s-dispatch-routines): class/port間ではSRB形式の識別が必要です。文書のsampleは対象構成の全経路・寿命・回復の証拠ではありません。
- [FSCTL_LOCK_VOLUME](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_lock_volume): cached dataのflushとvolume状態の変更を伴います。read-only inventoryに混ぜません。

既知のD09とP04のrunner-image表示差は原因未解決のまま保持します。P04成功runではstartup bannerが20261025.346.1、manifestの環境値が20261026.347.1でした。両方を記録し、runner imageが厳密にpinされたとは主張しません。署名/HVCI・人間の専門家レビュー・実機qualificationも未完のままです。これらをmodel件数やドキュメント量で代替しません。
