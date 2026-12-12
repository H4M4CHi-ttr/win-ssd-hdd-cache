# I/O coverage matrix — D01の調査契約

2026-12-12 JST。**経路ごとの行はすべて未受入。** 隔離ゲストで成立した限定ケースを個別に記録する。処置欄は初期製品への提案。製品の捕捉位置は未採択で、下記AC4の判定は観測に使った版だけに適用する。

| 経路 | 監視対象・落とし穴 | 初期方針 / labで必要な証拠 |
|---|---|---|
| ordinary cached/noncached write | application completionとstorage arrivalは別 | physical rangeを確定、全交差lineをforward前に失効。buffered/noncached/write-through各経路のsubmit/completionを相関。**行全体は未受入。** [同期・バッファード4 KiB上書きと明示フラッシュを伴う限定1ケースの観測成立](../evidence/P04.md#d01-buffered-write-20261210)、[同期・非バッファード・write-through無効の4 KiB上書きと同一ハンドルの明示フラッシュ](../evidence/P04.md#d01-nonbuffered-write-20261210)。[write-through有効の2試行と判定](../evidence/P04.md#d01-write-through-20261210) |
| paging / mapped write | pagefileを除外してもmapped fileのpaging I/Oは残る | mapped dirty pageとmetadataのlower writeを捕捉。通常writeだけの試験で代用しない。[限定試行の実測と適用範囲](../evidence/P04.md#d01-mapped-raw-paths-20261210)。行全体は未受入 |
| raw volume / physical disk | volume handleとPhysicalDrive handleは同じ経路とは限らない | volume内外range・partition offset・locked/offline対象の経路を別々に確認。volumeだけで網羅としない。[限定試行の実測と適用範囲](../evidence/P04.md#d01-mapped-raw-paths-20261210)。行全体は未受入 |
| DSM/TRIM | DEVICE_DSM_INPUT / range / whole-dataset、通常writeではない | size/offset/count/actionを検証。該当範囲または全sessionを失効。discard後のzeroを仮定しない |
| unknown DSM | NonDestructive bitだけで一般IOCTLまで安全と分類してはいけない | Microsoft DSM手順に従い未知のdestructive actionを安易にforwardしない。初期方針は拒否と診断 |
| zero/sparse operation | FSCTL_SET_ZERO_DATAをdisk filterがそのまま見るとは限らない | 実際のwrite/discard/controlとmetadataを追う。internal-useのDSM WriteZeroesを独自public probeで発行しない |
| offload copy | offload write destinationは通常payloadなしでも変更される | source offload-readとdestination-writeを区別。不明なdestructive offloadは拒否。未対応hardwareで失敗しただけならcoverage未確認 |
| SCSI pass-through | CDBの意味、DIRECT/EX、class/adapter routing | directionやDATA_INだけでnondestructiveとしない。未知commandは拒否/対象非対応。classを迂回する経路が残ればactivation不可 |
| ATA pass-through | SATA HDDにも専用command経路がある | SCSI/NVMeだけで済ませない。security/erase/vendor command等は初期allowlist外 |
| NVMe/protocol/adapter control | cache SSD側にも外部変更経路がある | originだけでなくcache device/partitionの専有とadapter境界を確認。disk filterが全adapter commandを見ると推測しない |
| resize/repartition/reformat | grow/layout変更が通常writeだけとは限らない | 変更前にhit/fill停止、drain、cold reset。drive letterの事後変化検出では不足。formatは複数操作のworkload |
| BypassIO | storage側IOCTLとfilesystem側FSCTLは別 | 初期非互換時はdocumented veto/診断を設計。minifilter用FltVetoBypassIoをdisk filterのAPIと誤用しない |
| offline/online/restore/reset/firmware | identityが同じでも内容は変わる | 全再入場をcold。未対応restore/vendor-management stackをallowlistに入れない |
| unconfigured / OS disk | class-wide登録だけでOS diskへ影響し得る | no-target boot、対象外I/O、失敗時回復を実証。対象判定前にcache controlを走らせない |

## BypassIOの限定

[Microsoft storage説明](https://learn.microsoft.com/en-us/windows-hardware/drivers/storage/bypassio)と[filesystem説明](https://learn.microsoft.com/windows-hardware/drivers/ifs/bypassio)が記載する現在の対象はclient Windows / NVMe / NTFS / noncached file reads。**bypassed writeと断定しない。** 指定filterを迂回するread経路があるため観測・性能・互換性には影響する。SATA HDDが現在の対象外でも将来の普遍的保証にはしない。hosted Windows Serverではclient機能をqualificationできない。

## 不明経路の処置

1. size/offset/action/identityの不明を「何もしないquery」と解釈しない。
2. 正しく扱えるmutationは失効とwriter trackingの後に原本へ転送し、結果/部分完了/flushの意味を保存する。
3. 拒否できる未知destructive controlは明示error、互換性制約を記録する。
4. quiesce+bypassを選ぶ場合、まず新規hit/fillを禁止し、既存read-result commitmentを排除し、物理leaseが完了するまでcache slotを再利用しない。epochを変えるだけでは足りない。
5. その停止障壁より下で発生し得る変更を捕捉/拒否できなければ、その構成ではactivationを拒否する。原本の全I/Oを無期限に凍結する万能filterを捏造しない。

## 一次資料（2026-11-02確認）

- [storage dispatch / SRB](https://learn.microsoft.com/en-us/windows-hardware/drivers/storage/storage-filter-driver-s-dispatch-routines)
- [mapped fileとpaging](https://learn.microsoft.com/en-us/windows-hardware/drivers/ifs/memory-mapped-files-in-a-file-system-filter-driver)
- [WriteFile / raw disk制約](https://learn.microsoft.com/en-us/windows/win32/api/fileapi/nf-fileapi-writefile)
- [DSM overview](https://learn.microsoft.com/en-us/windows-hardware/drivers/storage/data-set-management-overview)、[action descriptions](https://learn.microsoft.com/en-us/windows-hardware/drivers/storage/device-dsm-action-descriptions)
- [SET_ZERO_DATA](https://learn.microsoft.com/en-us/windows-hardware/drivers/ifs/fsctl-set-zero-data)、[offloaded data transfers](https://learn.microsoft.com/en-us/windows-hardware/drivers/ifs/offloaded-data-transfers)
- [SCSI routing](https://learn.microsoft.com/en-us/windows-hardware/drivers/storage/bypassing-the-class-driver-with-scsi-pass-through-requests-to-storport)、[ATA support](https://learn.microsoft.com/en-us/windows-hardware/drivers/storage/ata-command-support)
- [NVMe access](https://learn.microsoft.com/en-us/windows/win32/fileio/working-with-nvme-devices)、[StorNVMe command support](https://learn.microsoft.com/en-us/windows-hardware/drivers/storage/stornvme-command-set-support)
- [filter installation](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/installing-a-filter-driver)、[ordering](https://learn.microsoft.com/en-us/windows-hardware/drivers/develop/device-filter-driver-ordering)
- [grow partition](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntdddisk/ni-ntdddisk-ioctl_disk_grow_partition)、[set layout](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-ioctl_disk_set_drive_layout_ex)、[disk attributes](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-ioctl_disk_set_disk_attributes)

API名はqueryの実行許可でも、全OSで利用できる保証でもない。正確なheader/OS buildと実stack証拠はlab記録へ残す。

## D01受入条件と限定証拠の対応表

**D01はblocked/pending、製品の捕捉位置は未採択。** 以下の終了条件は既存ACについて判断できる状態を示す。個別試験の成功だけではACを完了としない。全ケース・欠落カウンター・停止と復旧の証拠をそろえ、ADR-004に沿って独立審査する。D04・G1・W01などの後続ゲートは従来どおり。 [Issue #3の原文](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/3) · [ADR-004](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/blob/6cf85d8f4d4cae57327f21561b5b586c503a0cfd/docs/adr/0004-interception-boundary.md) · [既存の経路別契約](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/blob/6cf85d8f4d4cae57327f21561b5b586c503a0cfd/docs/contracts/io-coverage.md)

| 既存の受入条件 | 確認済みの限定証拠 | 残る判断 | 次に必要な最小の証拠 | 終了条件 |
|---|---|---|---|---|
| AC1　通常・paging・mapped・raw physical WRITE、DSM/TRIM、zero/offload、pass-through、resize/reformat、BypassIOの到達経路を一次資料と使い捨てラボの実traceで確認 | 対象限定disk-class upper候補で通常ファイルの同期4 KiB上書き＋同一ハンドルflushの4モード比較が完了。最初のバッファード・write-through無効は作成指定が根拠で、実効モードの直接記録なし。共有ビュー4 KiB変更＋view/fileの明示flushに対する単一下位WRITEも1ケースで成立。rawの2経路の個別結果は下表 | 各行の到達範囲と迂回条件。上位候補とlower/SRB候補を同じ基準で比較し、対象構成で捕捉・拒否・停止・非対応のどれを選べるか | 下表の経路ごとに、既知のアプリ操作または制御と独立した下位証拠を対にし、同一対象・記録損失・境界・結果を照合 | 元の全対象経路を一次資料と実traceで説明し、未捕捉の条件と非対応処置も明記して独立判定。今回の合成iSCSI 1台から実HDD全体へ外挿しない |
| AC2　対象外OSディスク、未設定状態、boot時のglobal registrationの影響を図と試験で説明 | [865a0fc2の登録範囲とスタック図](../evidence/P04.md#dec-ac2-scope)。対象なしで配置し、再接続後の適用直前にサービス0件。対象1台のみに一致し、対象上位への装着とOS側スタック不変のゲスト内検査が成立。配置前と基準復元後の起動は各OSディスク1台、P04配置・サービス0件。[対象なしの配置保持起動](../evidence/P04.md#dec-ac2-f1b72a0e)と[別記録の復旧確認](../evidence/P04.md#dec-ac2-cc2d81f7)は限定成立。配置前・直後・次回起動・基準復元後のパッケージ数は0→1→1→0。対象とP04サービスは各0件、OSスタック・クラスフィルター不変、既知ファイルの4 KiB一致。配置保持ケースの復元後は残留なし。[別試行8cdb5a30と保全記録](../evidence/P04.md#dec-ac2-retained-hold)では配置に成功し、サービス保持起動前に停止。ed722a7dで停止した後、8156a0f0で独立保全・復元・復旧確認起動が完了。復元後の残留は0件。サービス保持起動は未実施で、指定ログ13件も未回収のため別試行は未受入 | サービス登録を保持した対象なし起動、未設定時の他の対象外I/O、クラス全体への登録による影響 | 配置だけのケースは再測定不要。サービス保持時は別に起動・スタック・対象外I/O・復旧を比較する。クラス全体への登録影響は機器別の試験で代替せず、登録範囲に応じて独立に評価する | 3状態それぞれの影響を図と試験で説明でき、制約を含め独立判定を得る |
| AC3　未知potential mutationをcache有効のまま通さない停止条件と、原本を変更しないattach経路を固定 | [装着単独865a0fc2](../evidence/P04.md#dec-ac3-865a0fc2)は限定成立。64 MiB RAM LUへの装着と通常PnP列挙1回。独立下位74要求と74終端応答、WRITE・UNMAP・未分類0、同期2。全域SHA-256と割当ブロック数が前後一致。復元と残留検査に合格。[通常ファイル版](../../experiments/file-block-cache/README.md)では停止要求時の補充禁止と遅延完了を別途検査した。製品の転送前障壁は未実証。従来の[82要求の区間](../evidence/P04.md#dec-attach)と[装着前の停止](../evidence/P04.md#dec-ac3-7698124e)は別記録 | 未知の変更候補を有効なcacheに通さない事前停止・拒否と、捕捉位置を通らない構成の除外。今回の結果は指定LUの装着区間に限る | 当該区間の再測定は不要。対象実構成で変更の発行先と捕捉可否を特定し、転送前に停止・drainを完了できる根拠、拒否または構成除外の条件を対応づける | 未知操作を有効なcacheに通さない条件と無変更attachを固定し、構成別の停止・非対応処置を独立判定。製品実装のforward前失効・停止順序は後続検証 |
| AC4　G1前の独立probeにcache hit/fill/raw cache write/準備操作を持たせず、資料・静的・compile・実Windows traceを区別し、実行/installは別の明示ラボ承認に限定 | **当該版についてAC4適合**。観測専用の3種の固定SYS、実行collector、対象限定の明示承認、ロードETW・PnP・native／wire・復旧を版別に対応付けた。媒体準備と刺激の主体は外部治具／アプリ。製品hit・fill・raw cache write・準備操作はprobeに含まれない。[版と根拠](../evidence/P04.md#dec-versions) | 今回の固定版の判定は終了。新しい版・対象・権限の評価は本判定の外 | 当該版の追加ビルド・再実測は不要。将来は変更したsource・SYS・collector・対象／承認の差分だけ再確認 | 当該版の観測専用契約について成立。D01全体、Windows本番配備、D04/G1/W01等は未受入 |

### AC1の経路別判断

全体の終了には、Issue #3指定の独立Astraレビューで捕捉位置と対象範囲を判定する必要がある。以下の個別記録を再利用する。 [通常WRITE 4条件](../evidence/P04.md#d01-write-through-20261210) · [共有マッピング](../evidence/P04.md#d01-mapped-raw-paths-20261210) · [単一READの基準記録](../evidence/P04.md#d01-limited-read-baseline)

| 経路 | 現在の限定証拠 | 残る判断と最小の次証拠 |
|---|---|---|
| 通常ファイルWRITE | 同期・バッファード／非バッファード×write-through有無の4ケースを固定。各4 KiB・明示flush付き | 他範囲・遅延／部分完了は未確認。必要なケースだけで範囲・順序・下位結果を追加照合。製品のforward前失効は後続検証 |
| mapped／paging | 共有ファイルマッピングの4 KiB変更とview/fileの明示フラッシュに対応する単一WRITEの限定観測成立。マッピング変更1、計測対象WriteFile 0 | 自然な遅延書き戻しとpagingの直接識別は未確認。P04のIO_STACK_LOCATION.FlagsをIRP.Flagsとして扱わず、pagingの判断には独立して識別できる証拠を得る |
| raw volume | ロック済み専用RAM LUNのボリューム相対5,865,472バイト。ディスク6,914,048バイトから4,096バイト、要求ID 2。開始マーカー完了 1 < WRITE要求 2 → 成功完了 3 < 終了マーカー要求 6。新値・両ガード一致。 | 単一区画内・ロック保持時に限定。他の対応対象状態を宣言するには、その状態での許可／拒否と下位到達の対照を得る |
| raw PhysicalDrive | ロック済み専用RAM LUNのディスク相対6,914,048バイト。ディスク6,914,048バイトから4,096バイト、要求ID 2。開始マーカー完了 1 < WRITE要求 2 → 成功完了 3 < 終了マーカー要求 6。新値・両ガード一致。 | 区画内データ1件に限定。区画外または別区画を扱う構成には、その構成での経路・境界・停止／非対応の根拠が必要 |
| DSM/TRIM・未知DSM | ヒント1117・DSM失敗・異常UNMAP応答の負例と修正版の論理iSCSI 4 KiB正例。v1は入力UNAVAILABLE、v2で転送前Trim/list 1件をnative成功完了と結合。[試行別証拠](../evidence/P04.md#dec-control) | 既知変更は転送前停止・drainとcold再入場、未対応の破壊的操作は拒否、迂回構成は除外（設計推奨）。全DSMの識別・製品障壁・実解放は未受入 |
| zero/sparse・offload | 非スパースNTFSの4 KiBゼロ化1回＋同一ハンドルflushに対応する単一WRITE・成功完了・読戻しが成立。[限定結果](../evidence/P04.md#dec-control) | sparse/offload、一般のzeroや変更経路全体は未受入 |
| SCSI／ATA／NVMe・adapter-directed制御 | 正規LU宛てB2はP04要求ID 2と対象LUNのITT/CmdSN 84に対応。HBA列挙でDeviceClaimed=TRUE、別窓のP04要求・下流タスク0件。[2経路の結果](../evidence/P04.md#dec-control) | このHBAの内部完結、媒体変更の到達・拒否、物理HDD／SSDの経路は未確定。controller／firmware資料調査は②で終了、有効化可0組。対象実構成未確定で資格保留 |
| resize／repartition／reformat、offline／再入場 | 試験用NTFS作成・チェックポイント復旧は準備／復旧記録 | 操作前の停止・drain、変更範囲と再入場時coldの順序。準備フォーマットを対象ワークロードのtraceに数えない |
| BypassIO | storage／filesystemの資料上の区別あり。実測未確認 | 該当対象の要求・veto・フォールバックを記録し、非対応環境での結果と区別 |

raw 2経路の根拠は、[試行別の全要求・完了と復旧結果](../evidence/P04.md#d01-mapped-raw-paths-20261210)に記録した。

[試行別の版・証拠](../evidence/P04.md#dec-versions) ・ [次のWindows工程](../handoff/2026-11-03-windows-next-step.md#dec-handoff)
