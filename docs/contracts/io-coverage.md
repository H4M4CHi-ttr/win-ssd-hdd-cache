# I/O coverage matrix — D01の調査契約

2026-12-13 JST。**経路ごとの行はすべて未受入。** 隔離ゲストで成立した限定ケースを個別に記録する。処置欄は初期製品への提案。製品の捕捉位置は未採択で、下記AC4の判定は観測に使った版だけに適用する。

| 経路 | 監視対象・落とし穴 | 初期方針 / labで必要な証拠 |
|---|---|---|
| ordinary cached/noncached write | application completionとstorage arrivalは別 | physical rangeを確定、全交差lineをforward前に失効。buffered/noncached/write-through各経路のsubmit/completionを相関。**行全体は未受入。** [同期・バッファード4 KiB上書きと明示フラッシュを伴う限定1ケースの観測成立](../evidence/P04.md#d01-buffered-write-20261210)、[同期・非バッファード・write-through無効の4 KiB上書きと同一ハンドルの明示フラッシュ](../evidence/P04.md#d01-nonbuffered-write-20261210)。[write-through有効の2試行と判定](../evidence/P04.md#d01-write-through-20261210) |
| paging / mapped write | pagefileを除外してもmapped fileのpaging I/Oは残る | mapped dirty pageとmetadataのlower writeを捕捉。通常writeだけの試験で代用しない。[限定試行の実測と適用範囲](../evidence/P04.md#d01-mapped-raw-paths-20261210)。行全体は未受入 |
| raw volume / physical disk | volume handleとPhysicalDrive handleは同じ経路とは限らない | volume内外range・partition offset・locked/offline対象の経路を別々に確認。volumeだけで網羅としない。[限定試行の実測と適用範囲](../evidence/P04.md#d01-mapped-raw-paths-20261210)。行全体は未受入 |
| DSM/TRIM | DEVICE_DSM_INPUT / range / whole-dataset、通常writeではない | [入力と処置](#d01-dsm-disposition)を照合。既知Trimを処理・転送できる場合は転送前に全体停止。discard後のzeroを仮定しない |
| unknown DSM | NonDestructive bitだけで一般IOCTLまで安全と分類してはいけない | Microsoft DSM手順に従い未知のdestructive actionを安易にforwardしない。初期方針は拒否と診断 |
| zero/sparse operation | FSCTL_SET_ZERO_DATAをdisk filterがそのまま見るとは限らない | [NTFSの論理ゼロとディスクの変更](../evidence/P04.md#dec-sparse-3329f122)を区別する。実際のwrite/discard/controlとmetadataを追う。internal-useのDSM WriteZeroesを独自public probeで発行しない |
| offload copy | offload write destinationは通常payloadなしでも変更される | source offload-readとdestination-writeを区別。不明なdestructive offloadは拒否。未対応hardwareで失敗しただけならcoverage未確認 |
| SCSI pass-through | CDBの意味、DIRECT/EX、class/adapter routing | directionやDATA_INだけでnondestructiveとしない。未知commandは拒否/対象非対応。classを迂回する経路が残ればactivation不可 |
| ATA pass-through | SATA HDDにも専用command経路がある | SCSI/NVMeだけで済ませない。security/erase/vendor command等は初期allowlist外 |
| NVMe/protocol/adapter control | cache SSD側にも外部変更経路がある | originだけでなくcache device/partitionの専有とadapter境界を確認。disk filterが全adapter commandを見ると推測しない |
| resize/repartition/reformat | [MBR区画の拡張](../evidence/P04.md#dec-grow-41f18802)と[区画を保ったNTFS再作成](../evidence/P04.md#dec-reformat-d7ef51b3)で先頭セクターへのWRITEを観測 | 変更前にhit/fill停止、drain、cold reset。区画やディスクの先頭へのWRITE、ドライブ文字の変化を待つだけでは遅い |
| BypassIO | storage側IOCTLとfilesystem側FSCTLは別 | 初期非互換時はdocumented veto/診断を設計。minifilter用FltVetoBypassIoをdisk filterのAPIと誤用しない |
| offline/online/restore/reset/firmware | identityが同じでも内容は変わる | 全再入場をcold。未対応restore/vendor-management stackをallowlistに入れない |
| unconfigured / OS disk | class-wide登録だけでOS diskへ影響し得る | no-target boot、対象外I/O、失敗時回復を実証。対象判定前にcache controlを走らせない |

<a id="d01-dsm-disposition"></a>
## #116　DSMの入力検証と転送判断

**初版候補では、既知のTrimを扱える場合もセッション全体の停止が必要。** [SDKと観測版の比較](../evidence/P04.md#dec-dsm-shape)で、同じ診断値から複数の異なる位置を区別できなかった。観測結果だけを使う範囲失効案は採らない。停止後に転送する案は、下記の転送条件を満たすまで保留する。P04は観測専用で、拒否・保留を実行しない。

| 転送前に確認する入力 | 初版の処置案 |
| --- | --- |
| [公開DSMの入力](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntddstor/ni-ntddstor-ioctl_storage_manage_data_set_attributes) | 正しい要求種別・制御番号、参照可能なSystemBuffer、InputBufferLength、対応版のSizeを先に確認する。宣言された入力長を出力長で補わない。Action全体に対応する定義で構造を検査し、保留前に検証した内容と宛先が転送時にも同じであることを保証する。参照不能や再確認不能は未分類として扱う。拒否時もこのIRPの完了には `IRQL < DISPATCH_LEVEL` が必要。適切な実行レベルと完了責任を確保できなければ、この位置での拒否を前提にしない |
| Trim（Action 1）の列挙形式 | 固定SDKのヘッダーは28 B。パラメーターの位置・長さはともに0。表はヘッダー後の8 B整列位置で、長さは正の16 B倍。位置を入力長以下と確認してから残りの長さと比較する。**全要素**で開始位置が非負、長さが正、両方が対象の論理セクター単位で、開始位置が容量以下かつ長さが容量から開始位置を引いた値以下であることを検査する。宛先の座標系で区画との関係・発行先・所有範囲を照合し、一件の不明・範囲外でもリスト全体を保留解除しない。観測器の512 B、64 MiB、16件、入力4096 Bは製品の上限ではない |
| TrimのFlagsと全域指定 | Flags 0のリストだけに実測例がある。SDKの `NOT_FS_ALLOCATED` と `BYPASS_RZAT` はTrim固有の指定。割当や読戻しの意味を検証できない組合せを許可しない。[全域指定](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntddstor/ns-ntddstor-_device_manage_data_set_attributes)では表の位置・長さがともに0。空操作とみなさず、対象全域の意味と影響先を確定できない場合は非対応。未知ビットや矛盾する表は拒否または構成除外 |
| [OffloadRead と OffloadWrite](https://learn.microsoft.com/en-us/windows-hardware/drivers/storage/device-dsm-action-descriptions) | 前者の非破壊指定は後者に引き継がない。初版はOffloadWriteに非対応。未対応の書込みは転送前に明示拒否し、強制不能な構成を除外する。通常コピーへの切替が起きたら各WRITEを個別に扱う。[宛先全域、トークンと実際の転送量、下位処理](../evidence/P04.md#dec-odx-host)の実証は対応を提案する場合に限る |
| 未知の破壊的操作、不正・不明な入力 | 安全に拒否できる位置で転送0回と明示エラーを保証する。保証できなければ有効化しない。Actionの最上位ビットとFlagsの同じ位置を混同せず、一般の制御要求にも外挿しない |

**停止と転送の可否は別に審査する。** Microsoftの[DSM概要](https://learn.microsoft.com/en-us/windows-hardware/drivers/storage/data-set-management-overview)は、処理の有無によらず非破壊ビットがない場合にエラーを返すよう記載している。一方、[入力構造体の説明](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntddstor/ns-ntddstor-_device_manage_data_set_attributes)には、処理するドライバーが範囲を処理してから転送する場合の記述があり、[ClassPnPのサンプル](../evidence/P04.md#dec-dsm-shape)にもTrimの転送例がある。サンプルから別の上位フィルターの転送可否は決まらない。**当該位置が既知の破壊的操作を処理し、転送できる根拠**を得るまで、自動転送を認めない。根拠がない経路は拒否し、拒否が安全性・互換性と両立しなければ構成を除外する。

**同じ入力の別要求を除外する。** [WDK型から得た合成記録](../evidence/P04.md#dec-dsm-owner)では、入力全体と対象が一致しても別の要求を引き渡せた。停止待ちから戻ったら、同じ要求・使用世代・バッファ・宣言範囲・対象との対応を確定する。転送確定後に可変の表から要求を再選択しない。実際の要求とバッファを誰がいつまで所有し、変更をどう防ぐかは未実証。転送根拠が未確定なら引き続き拒否または構成除外とする。

転送できる場合は元の変更を保留し、[#113の停止条件](#d01-choice-20261216)を満たしてから、その位置で1回だけ渡す。下位での変換・分割や完了を別に照合し、結果不明時は再送しない。エラーでも無変更と推定せず、原本とSSDの再検証後に限り空の状態から再開する。Trim後の読戻し値や領域解放を仮定しない。

**入力判定のホスト対照。** [同じ13入力と保留キューの照合](../evidence/P04.md#dec-dsm-policy)で、容量内でも区画外となる例、途中の一要素だけが範囲外の例、同じ件数で内容が異なるリストを区別した。既知のTrim・Flags 0の全要素が適合する場合も、転送根拠がなければ明示拒否とする。保留キューで転送権を取得する前に拒否を確定し、取得を阻止して明示エラーを1回だけ返す。保留が続く間は、転送権の取得と同じ保護区間で再検査する。ホスト限定の競合対照では、確認後に別の有効なリストに変わると取得を拒否した。既に確定した転送を後から取り消せるとは扱わない。拒否不能なら当該構成を有効にしない。非破壊指定の未対応照会を安全に扱えない場合も、互換性を仮定して有効化しない。

<a id="d01-bypass-scope"></a>
## BypassIOの限定

[Microsoftのstorage側の説明](https://learn.microsoft.com/en-us/windows-hardware/drivers/storage/bypassio)が示す現行の対象はWindows 11クライアント、NVMe、NTFS上のファイル、非キャッシュREAD。初版候補のSATA原本HDDと、別のNVMe SSD上の専有・未マウントのキャッシュ区画は、それぞれこの組合せに該当しない。同じSSD上の別ボリュームや将来のOSには外挿しない。[現行のiSCSI治具と17区間の既存記録](../evidence/P04.md#dec-bypass-scope)では、対応NVMeでの肯定例を得られない。**当該経路でのWRITEは実証されていない。**

| 判断 | 根拠と対象範囲 |
|---|---|
| fullとpartialの区別 | [完全なBypassIO](https://learn.microsoft.com/en-us/windows-hardware/drivers/ifs/bypassio)では、非キャッシュREADがdiskより上とdisk〜StorNVMe間のフィルターをともに迂回し得る。disk lowerへ移してもREADの可視性は保証されない。ファイルシステムのフィルターだけを迂回するpartialでは、ボリュームとstorageの通常経路を通る |
| 拒否と診断 | [storage側のQUERY](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntddstor/ne-ntddstor-bpio_operations)は有効化を伴わない。ENABLE／QUERYを拒否する場合も要求自体は成功で完了し得るため、[OpStatus、拒否元と理由](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntddstor/ns-ntddstor-bpio_results)を区別する。DISABLEは失敗させず、未有効なら要求を無視する。minifilter用のAPIをdisk filterに転用しない |
| 残る実証 | 適格な対象でファイル側の操作・返却情報、必要時にファイルシステムが発行するstorage制御、同一対象の非キャッシュREADと独立した下位記録を照合する。QUERYだけで有効化やフォールバックを判定しない。P04の制御コードと完了ステータスだけで操作種別・拒否元を特定できない |

**ファイル照会の限界。** [通常権限のNTFS対照](../evidence/P04.md#dec-bypass-file-query)で、ストレージ照会を省く指定でも互換フラグ0x08が返った。呼出し成功、操作結果、互換フラグを各々記録する。これらから当該要求のstorage到達、実際の有効化、後続READの経路を推定しない。隔離ゲストでの拒否、実際の経路、製品処置は未確認。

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

<a id="d01-choice-20261216"></a>
## 既存NTFSを維持する方式の採否（2026-12-16）

**採用可能な完成方式はなく、製品キャッシュを有効化できる構成は0組。** 調査を続ける候補は、通常I/Oの機器別upper（A）に、管理要求を転送前に止める仕組み（C）と、確認済み構成だけに限定する判定（D）を組み合わせる案。三つの条件が同時に成立した例はまだない。[ADR-004](../adr/0004-interception-boundary.md)の比較と[正式設計](../superpowers/specs/2026-11-02-win-ssd-hdd-cache-design.md)の受入条件を維持する。

判定の単位は、既存NTFSを再作成せずに使う原本HDDと、別のSSD上の専有区画の組合せ。HDDだけが正本で、キャッシュは読取り専用の複製、書込みはWrite-Invalidate、再起動時は空から開始する。以下の「不採用」は記載した使い方に限る。

| 候補と判定 | 変更の処理前に介入できるか。別名・既存ハンドル・別宛先を含む範囲 | OSと対象外ディスクへの影響、利用開始前の除外 | 旧READ・子I/O・補充・SSD領域 | 既存NTFSへの影響と判断を覆す根拠 |
| --- | --- | --- | --- | --- |
| A　機器別disk-class upper **単独では不採用** | [通常のWRITE](../evidence/P04.md#d01-buffered-write-20261210)と既知Trimには到達例がある。[区画拡張](../evidence/P04.md#dec-grow-41f18802)ではpartmgrより下に元のGROWは現れなかった。別宛先の経路は保証できない | [機器別登録](../evidence/P04.md#dec-ac2-scope)でOSへの非装着を確認した区間はある。モデルIDだけでは将来の同型機を除外できない | 観測器は要求を転送する。記録の停止は旧結果の返却や子I/Oを止めない | 既存NTFSを維持できる候補。別の対象限定配置で、元の要求を最初の処理より前に止められた証拠が必要 |
| B　disk lower／SRB **証拠不足** | classから下位へ渡る要求が比較対象。上で消費された管理要求を復元したり、別のアダプター宛て要求まで捕捉できる保証はない | 下げるだけでは登録範囲を狭められない。対象スタックと実際のSRB形式が未確定。[Microsoftのサンプル](../evidence/P04.md#dec-class-control)では、diskまで届いたGROWは通常経路で元のデバイス制御のまま下位へ転送されるため、SRBだけを対象にできない | 分割後の要求と完了を元の処理に結び、未完了分を追う必要がある。[上位用の記録](../evidence/P04.md#dec-srb-shapes)だけでは区別できない | 既存NTFSを維持できる可能性はある。legacy SRBとSRBEXの扱い、変換・分割・別宛先の証拠が必要。単純な移設案は採らない |
| C　Aと独立した事前停止・拒否の組合せ **条件付き** | [NTFSでの限定保留](../evidence/P04.md#dec-retire-35044a67)は成立。対象のどの名前や既存ハンドルからでも、また別宛先からでも、変更の許可前に止められる根拠が要る | 対象の実体と処理先を照合し、OS・対象外へ波及する方式は除外する。クラス一括登録は前提にしない | 下記の転送条件を全て強制する。管理サービスが終了しても通常I/Oを待たせ続けない | 既存データを移さずに使える。未対応の管理操作は拒否され得る。停止後は再検証と再補充が必要 |
| D　初期対応構成の限定 **条件付き** | アクセス経路ごとに、変更能力が存在しないか処理前に捕捉・拒否できると示した構成だけを許す。利用者の運用約束では除外しない | 実機の同一起動で下記の識別条件を照合する。確認不能なら有効化しない | 絞り込み自体に停止能力はない。許可済み構成の稼働中もCと同じ順序が必要 | 固定レイアウトの単一データボリュームに絞れば既存NTFSを保てる。該当機種の認定はまだない |
| E　専用の仮想ディスクから既存の原本を提示 **証拠不足** | 仮想ディスクに届く要求を管理できても、背後のHDD・SSDへの直アクセスと管理経路を排除できる証拠が要る | 原本を二重にマウントさせず、OSと独立に所有・撤去できる構成は未確認 | 仮想側の終了は背後のI/Oの終端を保証しない。障害・撤去時も同じ解放条件が必要 | [既存の通常ファイル実験](../../experiments/file-block-cache/client-readback/README.md)は別の媒体を提示する対照。コピーや再フォーマットを求める方式は現行MVPでは不採用。提示方式を変える場合は復旧手順と製品範囲をADRで再審査する |

### 制御位置と転送条件を別々に判定する

[対象の別名比較](../evidence/P04.md#dec-share-ntfs)で、通常名の共有違反と同じLUの別名での読書き用オープン成功が同じ保持期間に起きた。別名で実際に区画を変更できるかは未確認。単一名の保持、管理ツールでの操作制限、変更後通知だけではCの要件を満たさない。制御番号の[書込みビット](../evidence/P04.md#dec-control-access)も変更の有無を決める根拠にならない。

| 要求を受けた時点で分かること | 転送判断 | 同じ判断を繰り返さないために必要な証拠 |
| --- | --- | --- |
| 正規の書込みで物理範囲が確定 | 全交差行を失効し、writerを登録してから原本へ転送。部分失敗を含む結果とFLUSHの順序を維持 | アプリの範囲だけで切らず、[後発・範囲外WRITE](../evidence/P04.md#dec-late-writes)も照合する |
| 対応する既知変更で入力を検証済み。例はTrim/list | 変更自身を保留し、下記の停止条件が成立した場合だけ最大1回転送 | 保留中の転送0件。転送前に取消・拒否側が完了権を得たら転送0件・局所完了1件。先に転送が確定したら同一要求を1回だけ下位へ渡し、その終端を回収して局所で二重完了しない。結果不明なら再送しない |
| 未対応・未知の破壊的制御、入力が不明または不正 | 共通IOCTLだけで許可しない。安全に拒否できる位置では明示エラー。拒否できない構成は除外 | 変更前の拒否、返却結果、下位への不転送を区間の欠落も含めて確認する。OSの拒否は製品の拒否に数えない |
| 捕捉位置を通らない変更能力がある、または有無を確認できない | 別の位置で事前停止・拒否を強制できなければ有効化しない | 原本・SSD両側で経路と作用を特定。稼働中の構成変更に旧資格を引き継がない |

**保留を解除できる条件。** 同一対象・同一セッションで新しいヒットと補充を閉じる。未確定の旧READ結果を返せなくし、旧補充元から新しいI/Oが出ない状態にする。先行writer、親要求の返却判断、全子I/Oの実際の終端、SSD領域の使用権の回収を別々に追う。保留中の要求自身は待つ対象から外し、先行writerの処理を妨げず、依存する後続FLUSHを先に通さない。共有解除、取消の受付、タイムアウト、epoch変更、P04の追跡件数0はそれぞれ単独では不足する。[別ファイルのREAD](../evidence/P04.md#dec-read-at-release)は読書き用に開けた後も未完了だった。

**#113で除外する判定方法。** [ホスト再生の反例](../evidence/P04.md#dec-drain-cut)では、同じ `Drained` と同じ判定列でも、終了させた補充元のIDが違うと、停止中に旧補充元が最初の原本READを発行できた。したがって、件数が一度0になった時点での転送は認めない。

1. 変更を保留した時点で、停止前から発行できる処理を対象・セッション・要求ごとに特定する。新しい発行を閉じる処理と、既に発行を引き受けた子I/Oを待つ処理の間に、どちらにも含まれない要求を残さない。実際の発行が先なら終端を待ち、発行権の回収が先なら後発の子を認めない。
2. 保留中の変更と、それを待つ後続FLUSHを先行処理に含めない。先行処理の完了に必要な原本I/Oを進める。転送前に管理サービスが停止し、安全な継続を確認できなければ、拒否できる位置で未転送の変更を一度だけ拒否する。通常の原本経路は維持する。独立してこれを強制できなければ構成を除外する。
3. 転送が確定した後は下位送信前でも、取消通知やサービス終了で未発行扱いに戻さない。下位結果の回収、呼出し元の結果確定、資源の再利用を区別する。モデルでの `resume_cache` 成功も、SSD上の同じ位置が再び有効になったことも、旧READ結果の返却許可には使えない。

**稼働中の再判定。** 機器の交換、ドライバーの版やスタック順序の変更、接続先の変更が整合性に影響する場合、旧資格で変更を通さない。変更前の停止・拒否を強制できなければその構成を除外する。変更後通知は再検証の契機に限る。キャッシュ障害を検出した場合は旧結果を捨て、原本の個体と読取り経路が確認できる範囲で原本から読み直す。原本が未確認のまま別の機器へ転送しない。

複数の停止理由があれば一件の解除では再開しない。状態が不明なら旧結果を返さず、使用中のSSD領域を再利用しない。既に確定した応答は変えない。全理由の解消と、両媒体の個体・範囲・接続・所有権とドライバーの版・実効順序の再確認後に限り、空のキャッシュで再入場する。これは[既存の安全条件](../superpowers/specs/2026-11-02-win-ssd-hdd-cache-design.md)を満たす位置を判断する基準であり、製品実装の受入ではない。

<a id="d01-stop-model"></a>
### #113　停止完了を要求単位で判定するホスト実験

[実験契約と再現手順](../../crates/cache-model/tests/replay_contract/d01_stop/README.md)は一つの既知変更を処理前に保留できたところからの判断。Windowsでの保留位置と実デバイスの終端は未実証。製品の所有権設計、D02の入力形式、D07の判定条件は変更しない。

1. 親IDごとに発行権を与える。発行権の確認と子の予約を一つの判断にする。停止が先なら新規発行を拒否し、予約済みで未送信なら撤回の確定を待つ。送信済みなら同じ子の終端を待つ。完了した旧補充元から、再入場後の新しい発行権を作らない。
2. 未確定の旧READと補充結果の公開を禁止する。既に返した結果は変えない。共有中のSSD領域は最後の使用者の終端または未送信の撤回後に回収する。領域回収だけで転送せず、先行writerと残る子、独立した停止理由も確認する。
3. 保留中の変更と従属FLUSHを先行処理に数えない。取消・期限・管理サービス終了が不可逆な転送判断より先なら局所完了1回、転送0回。確定後は下位の結果を一度だけ返す。変更の終端か未発行の確定、かつ先行writerの終端まで従属FLUSHを通さない。結果不明の変更を再送しない。
4. 全ての停止理由が解消し、返却・同期が済み、外部の再検証が成立した場合だけ空の状態から再入場する。サービス終了後は本実験内では再開しない。通常の原本経路の進行と、キャッシュを再開できることを区別する。

[同じ反例に対する正常・故障候補の結果](../evidence/P04.md#dec-stop-113)。停止を独立に強制できない場合の拒否・構成除外を維持する。

**複数回の停止。** [次のホスト対照](../evidence/P04.md#dec-rounds-113)では、要求IDを世代内だけで使い、次の空の世代では同じ番号を再利用できた。前世代の未完了I/Oを残したまま切り替えない。遅れて届く完了の複製、停止理由の解除、旧発行権を当代に適用しない。二つの管理要求と各FLUSHに順序があるときは、各自より前の処理を待ち、後続の処理を完了条件に含めない。最初のFLUSHの処理中でも受理した原本WRITEは、その後に順序付けられたFLUSHの先行集合に残す。途中の管理要求の局所取消では外さない。管理サービス再接続による再開は、全所有者の終了、全停止理由の解消、呼出し側が順序付けた全FLUSHの成功と、明示的な外部再検証を別に要求する実験案。管理要求が0件でも先行FLUSHを落とさない。元からFLUSHがないときに新たな同期を発行する試験ではない。サービスが戻っただけでは許可しない。確認と再開の間に状態が変わり得る場合、直前の状態が同じに見えても古い確認結果を再利用しない。[分割した判断の対照](../../crates/cache-model/tests/replay_contract/d01_stop/rounds/race.rs)では、確定時の再検査と外部確認の失効を区別した。

**発行者の残る参照。** [Windowsの補充元対照](../evidence/P04.md#dec-issuer-ref)で、未送信の確認や子の成功終端の後も、発行処理が要求を参照し得た。試験では停止時に残る発行者を独立した停止理由として数え、最後の参照を返した時点で解除した。両者のうち先に届いた一方だけで管理要求を通さない。補充元READの制御記録・バッファとSSDの領域は別の資源。実カーネルでは同期完了を許す引渡しと、参照が残る間に解放しない根拠が要る。

<a id="d01-enforcement-candidates"></a>
### 既存NTFSを維持する場合の具体案（2026-12-17）

**初版の評価候補は、保護中のレイアウト変更を明示拒否し、保守はキャッシュを停止してから別に行う構成。現行の配置では有効化しない。** 単一の既存NTFSデータ区画を持つ基本ディスクと、別SSDの専有区画を想定する。Aが通常の変更を各WRITEの転送前に処理する。Cは元の管理要求が最初に作用する手前で制御し、Dはこの組合せを強制できない構成を利用開始前に除外する。サービスの生存や利用者の手順順守を保護の根拠にしない。

| 制御位置の候補 | その位置で行うこと | 有効化を見送る条件 |
| --- | --- | --- |
| #112　ディスクのレイアウトを処理する層より上の機器別フィルター | ディスクの実体に結び付いた元のデバイス制御を検査し、保護中の区画変更・再作成を転送前に拒否する。既存ハンドルと別名も同じ位置を通る必要がある。拒否した操作は内部で再送しない | [実測した配置](../evidence/P04.md#dec-grow-41f18802)では元のGROWを確認できなかった。[固定ディスクの構成例](https://learn.microsoft.com/en-us/windows-hardware/drivers/storage/device-object-example-for-a-scsi-hba)もディスク全体と各区画の処理を区別する。基本INFに[順序の根拠](../evidence/P04.md#dec-base-level)がなく、別宛先も未確認。機器別upperという名前、起動後の一標本、処理後の通知だけでは採らない |
| #114　対象NTFSに結び付けた独立ミニフィルター | 到達した `FSCTL_EXTEND_VOLUME` を明示的に識別し、保護中は[pre-operationで局所完了](https://learn.microsoft.com/en-us/windows-hardware/drivers/ifs/completing-an-i-o-operation-in-a-preoperation-callback-routine)させる候補。LOCK・DISMOUNTにも個々の処置が必要。通常の原本I/Oを管理サービス待ちにしない | [既存2版は拡張を通した](../evidence/P04.md#dec-extend-scope)。[ホスト限定の候補](../evidence/P04.md#dec-extend-candidate)では届いた拡張を拒否できた。区画内に余裕があれば[ロックも先行GROWも必須ではない](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_extend_volume)。再フォーマットの全入口を覆えない場合や[解除中に保護が途切れる](../evidence/P04.md#dec-teardown-window)場合は、この方法だけで許可しない |
| #116　実際にDSMが届くディスク上位の制御点 | [入力と操作別の条件](#d01-dsm-disposition)を適用する。既知のTrimでも転送の根拠が確定するまでは拒否。根拠を得た経路だけ、元の要求を保持し、[#113の停止条件](#d01-stop-model)を満たしてから最大1回渡す。未対応のOffloadWriteや未知の破壊的操作を共通番号だけで渡さない | 要求の処理・拒否ができない、別の発行先が残る、正当な通常操作を壊す、または拒否の互換性が成立しない構成を除外する。APIの失敗・通常コピーへの切替を製品による拒否の証拠にしない |

**固定レイアウトの検査だけで通過を許可しない。** ディスク末尾まで使用していても、[Win32のサイズ差分](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ns-winioctl-disk_grow_partition)は縮小も記述し、[レイアウト設定](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-ioctl_disk_set_drive_layout_ex)は別の入口を持つ。これは実機で縮小が成功するという主張ではない。[スナップショット用の書込み停止](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntifs/ni-ntifs-ioctl_volsnap_flush_and_hold_writes)はファイルシステムのボリューム宛てであり、物理ディスクやアダプターに先回りする根拠にはならない。

**保守への遷移。** 対象セッションの新規hit・fillを止め、旧発行権を回収する。先行writerと停止に必要な原本I/Oは進めながら、[発行元と未完了I/Oを別々に解消](#d01-stop-model)する。変更許可を確定する前に停止が崩れたら、当該要求を拒否できる位置で一度だけ局所完了する。既に転送を引き受けたものをもう一度発行しない。結果が不明、または旧領域に触れ得る処理が残れば、停止完了を通知せず領域も再利用しない。明示拒否された元の要求を後から再生する仕組みは設けない。保守後は両媒体の再検証と空の状態からの再入場が必要。

**別案の比較。**

- DiskDriveクラス上位に専用の制御点を置く案では、[クラス内の登録順](https://learn.microsoft.com/en-us/windows-hardware/drivers/devtest/devcon-classfilter)を扱えても、[登録対象](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/installing-a-filter-driver)はOSを含み得る。対象別の判定より前に生じる起動時の影響が残るため、現行の機器限定案から除外する。実効位置と全経路も未確認。
- 代替の検討対象は、既存ディスクの区画表を変更せず、**データ区画の範囲だけを単独のボリュームとして提示する方式**。提示側では範囲を固定し、元ディスクのレイアウト変更を公開しない。ディスク全体を仮想LUとして見せるだけでは、提示側に区画管理が再び生じ得る。[Mount Managerとの契約](https://learn.microsoft.com/en-us/windows-hardware/drivers/storage/supporting-mount-manager-requests-in-a-storage-class-driver)は名前と識別に関するもので、背後のHDDの排他を与えない。元の区画を二重にマウントさせず、直接変更・別宛先を遮断し、NTFSのセクター形状とデータを保ち、障害時にも通常のNTFSへ戻せる根拠が必要。提示側のNTFS拡張と再作成にも上表の処置が要る。提示側と背後の両方について、DSM・raw・別宛先への変更を同じ基準で事前に止めるか除外する。仮想側の完了だけでSSD領域を再利用せず、背後の全使用者の実際の終端と使用権回収を確認する。これらを満たすWindows構成は未実証で、採択前に対象範囲と復旧をADRで再審査する。

採否を変える次の証拠は、**特定の構成で全ての変更経路が最初の作用より前に対象限定の制御点を通るか、機械的に使用不能であること**。とくに#112でその根拠が得られたときだけ、同じ要求の保留中の転送0回、拒否なら0回、継続なら1回を独立に照合する。#115の実機選定、追加の登録・試験、D04以降の実装はこの比較に含めない。

<a id="d01-fixed-volume-check"></a>
### 固定区画だけを別ボリュームとして提示する案（2026-12-18）

**通常のオフライン化・ボリュームロックと仮想提示を組み合わせるだけの案は不採用。** 原本HDDの所有権を起動から撤去まで単独で維持する根拠が不足する。A＋C＋Dを優先し、独立した排他機構の根拠が出るまでは仮想ディスク実装を始めない。以下はWindowsの公開契約との比較であり、指定機器上で変更可能性を試した結果ではない。

| 判別点 | 結論と根拠 |
| --- | --- |
| 原本への直接変更 | [オフラインと読み取り専用](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ns-winioctl-set_disk_attributes)は別属性。[オフライン時](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/san)もレイアウトは参照可能。書込みを原本へ届ける主体だけを許す機能や、再オンライン化・別宛先の管理操作を先に拒否する保証がない。単一名の[共有制限](../evidence/P04.md#dec-share-ntfs)にも反例がある。**排他未成立** |
| 二重マウント | オフライン中は通常のPnPボリューム公開を止められる。[ロック](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_lock_volume)は保持するファイルオブジェクトに依存し、[マウント解除](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_dismount_volume)だけでは再マウントを防げない。提示先の公開と原本の再公開を常に排他的に切り替える根拠がない。**未成立** |
| 既存の区画表とNTFS | 区画先頭を仮想位置0に対応付け、既存の論理セクター・サイズを維持し、全要求の末尾まで範囲検査することは設計上可能。仮想の再区画・拡張・越境を止めること、識別子・NTFSの認識・ブート領域と予備領域を保った書戻し不要の対応は未確認。原本のディスク全体を隠すと同居する他区画も失う。**単一区画に限っても条件付き** |
| 撤去と単体再利用 | 原本だけが正本なのでデータ移行は原理上不要。提示先の新規利用停止、全ハンドル・下位I/Oの終端、必要なflush、公開解除、原本側の再認識、単独での読書き確認まで必要。**未実証** |
| 異常終了 | サービスや提示側が消えた瞬間に原本を自動再公開しない。未完了の実I/Oや仮想側の古い権限が残る間は両側を無効にし、所有を再確定できた片側だけをcoldで復帰させる。再起動時の自動公開との競合を防ぐ機構がない。**安全復旧未成立** |

再評価の入口は、既存NTFSを初期化せず、他のOS用ディスクに作用せず、原本の全変更入口と公開状態を管理主体の故障中も拘束できる手段を一つ示すこと。同居区画を制限するなど製品範囲を変える場合は別のADRと所有者判断が必要。

<a id="d01-ingress-cut"></a>
### #112　ディスク、子区画、ボリュームの最初の作用点

**親ディスクの先頭だけを確保する判断はしない。** [公開仕様、公開実装とホスト対照](../evidence/P04.md#dec-first-consumer)を合わせると、対象の実体ごとに次の区別が必要になる。現在の構成で制御可能と確認した経路は増えていない。

| 入口 | 転送前に強制する候補 | 不採用または除外の境界 |
| --- | --- | --- |
| ディスク全体 | GROW、レイアウト設定・作成・削除を、最初の処理者より手前で拒否する。別名と既存・複製済みハンドルも同じ判断に通す | 下位の派生WRITEだけを止めても遅い。現在の機器別登録だけでは手前の位置を保証できない |
| 子区画 | 開いた子と親・世代の対応で対象を決め、区画情報の書換えを子で消費する前に拒否する | 入力の新しい区画IDは対象を識別しない。子の再作成や新しい宛先が生じる前に保護を引き継げなければ利用不可 |
| ボリューム | 到達可能な属性変更では、単一区画に対応すると仮定したボリュームだけが影響先か照合し、不一致なら除外する。保護中は属性変更を処理前に拒否。既に成立した指定のうちclose時に作用し得るものを入場前に解消する | 書込み権限のないハンドルも番号だけでは除外できない。原本への書込み、属性変更、区画表の再列挙を区別する |
| 新規オープン | 対象の生のオープンが必ず届く場合に限り、書込み可能なハンドルが成立する前に拒否する補助手段 | 正当な照会を巻き添えにし得る。既存の権限、別途生成された下位要求、書込みビット不要の操作には単独で使えない |

これは必要な**経路**の区分。一つの強制点に全てが確実に合流する場合、複数のフィルター設置は必要条件ではない。原本・SSDの各経路で、同じ世代の強制点か構造上の到達不能を示す。対象不明・保護外への直行・旧要求の残存・経路追加の先取り不能が一つでもあれば有効化しない。未知を「到達不能」に含めない。OS側はそのまま通す必要があり、クラス全体への登録に方針変更しない。

**代替の固定区画提示も条件付き。** 元のNTFS区画を移動せず、区画相対の境界とディスク上の絶対境界を両方確認し、提示側で長さの変更を受け付けない。原本の区画表・内容を作り直さず、停止・全所有者の解放・提示側の撤去後に原本だけで再びマウントできることを求める。[ボリュームのオフライン化](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntddvol/ni-ntddvol-ioctl_volume_offline)は開いたディスクへのI/Oに作用しない。背後に別の変更可能な宛先があればこの案も採らない。提示側の再作成、NTFS拡張、権限外の操作を拒否できること、二重マウント防止と撤去の実証が残る。現時点ではADRの比較候補に限定する。

<a id="d01-raw-admission"></a>
### #112　元の制御番号が届かない場合に、先行するオープンを制御できるか

**方式の比較順を開発方針として採用した。** [ADR-022](../adr/0022-d01-direct-open-compatibility.md) の優先順は、必要な操作を個別に検査、書込み可能なオープンを拒否、データ権限を伴わないオープンだけ維持、当該入口群の直接オープンを全面拒否。先の案で安全性を保証できない場合に限って制限を強める。原本HDDとSSDのディスク・子区画を対象に、同じ権限を得られる別名をまとめて扱う。マウントや通常のファイル利用、必要な回復を妨げる構成では有効化しない。製品への採択は保留。

[初回STARTと既存権限の検討](../evidence/P04.md#dec-first-open)で想定した全面拒否も成立には条件がある。ボリュームの制御には独立した強制点を求め、内部要求、別宛先、SSD側の経路を閉じられない構成は除外する。選別してオープンを残す案では、残した権限で届く制御を最初の作用前に扱う必要がある。[同一の権限でも照会と保守が分かれる例](../evidence/P04.md#dec-open-report)を確認した。

- 最初のオープンが可能になる前から連続して対象を追跡し、CREATEを下位へ渡す前に仮の発行権を計上する。別名を含む新規権限を遮断し、未確定・既存・複製された権限と派生した処理を全て解消した後に、構成を再照合して空から開始する。両媒体で予約確定と遮断を同じ判断点で扱う。下位に届いたCREATEの失敗だけから派生処理の終端を推定しない。既存の利用者ハンドルを強制的に閉じない。
- 後付け、通知待ち、再STARTでの初期化だけでは過去の権限を証明できない。照合結果は同じ所有者・同じ区間に限定し、構成変更時は失効させる。開始時から追跡できない場合や、経路追加より先に失効させられない場合は有効化を見送る。通常のマウント、照会、障害処理、原本I/Oに不可欠なオープンまで拒否する構成も除外する。
- 次に採否を変えるのは、**同一の対象で、消費される制御に必要なオープンは先にその制御点に届くか**という一点。元のGROWの再発行は不要。[P04の同一応答対照](../evidence/P04.md#dec-create-provenance)で、BEGIN前の未完了要求0件と区間内のCREATE・CLOSE件数一致だけでは発行元を識別できなかった。ホスト模擬では同じ格納位置を再使用しても、開くたびに異なる通し番号を割り当てると識別できた。[新しい親1件の観測案](../adr/0023-d01-windows-open-observation.md#dec18-live-kd)を起点に、[照合条件](d01-open-observation.md)に従い、実際の名前・別名と子区画ごとに、オープンの生存期間と下位への到達、発行側の成否を結合し、NTFSの利用に必要なオープンと区別できなければこの案を退ける。この確認だけで、カーネル内やアダプター経路まで保証しない。

**ボリューム側の別の強制点。** [WDK型による対照](../evidence/P04.md#dec-volume-entrance)では、マウント済みの対象に届くデバイス制御に限り、Fast I/Oと通常IRPのどちらでも転送前に局所拒否できた。Fast I/O方式だけを不可とすると、再発行されたIRPを止められない場合がある。既存のFSCTL用登録だけではこの制御に届かない。実際の到達、拒否の互換性、直接のディスク宛てと未マウントSSDの保護は別途未確認。

### 採否を変える証拠と終了条件

| Issue・既存AC | ここまでに確定したこと | 次に必要な最小の根拠と判定 |
| --- | --- | --- |
| [#112](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/112) AC1・3 | [既存の登録指定](../evidence/P04.md#dec-base-level)ではpartmgrより上を保証できない。単一名の保持も不足。[引数修正](../evidence/P04.md#dec-open-d28c6d59)、[通常ファイルの4 KiB対照](../evidence/P04.md#dec-open-5425f2b3)、[計測前停止](../evidence/P04.md#dec-open-2930ba24)を経て、[第4試行](../evidence/P04.md#dec-open-9da405ea)で親2経路のRWオープン・番号照会・別名の複製を確認。発行元への帰属は保留、子は未発行。[別起動のP04未配備対照](../evidence/P04.md#dec-topology-b8f6ea21)ではNTFS区画が実在しても区画インターフェースの列挙自体が0件。親の名前も完全一致なし | [次の独立観測](../adr/0023-d01-windows-open-observation.md#dec18-live-kd)は親通常名のCREATE 1件に限定し、最初の配送から実ハンドル付与までを別々に判定。[オフライン照合](../evidence/2026-12-18-parent-create.md)は合成記録まで。[有効化前の除外](d01-open-observation.md#d01-topology-exclusion)を適用。現行の列挙・名前一致に依存する構成は不可。子の別経路が存在しないという証明には使わない。[各入口](#d01-ingress-cut)の同一世代で対象と元要求の受信・最初の作用・終端を結び、別名と既存権限も含め処理前に拒否し転送0回、または保留し解除後1回を独立照合する。未解消なら無効のまま |
| [#113](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/113) AC3 | [第8試行](../evidence/P04.md#dec-retire-35044a67)では先行READ 1件の成功返却を抑止。[再生モデル](../evidence/P04.md#dec-flush-order)では、先行の変更を受理する前に後続FLUSHを受け付けると、その同期対象から変更が漏れた。[パイプの実READ](../evidence/P04.md#dec-issuer-ref)ではIOCP回収と発行者の参照返還が両方必要。[取消し対象なしの後にも成功完了を回収](../evidence/P04.md#dec18-cancel) | [要求別の発行権と独立判定](#d01-stop-model)で反例を防止した範囲に限定。Windowsで同じ制御点、終端・返却の所有者、実際の競合と物理領域回収を裏付ける。D04・W03〜W05は別判定 |
| [#114](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/114) AC1・3 | [LOCK・DISMOUNTの拒否](../evidence/P04.md#dec-veto-89f5cd2d)だけではNTFS拡張を覆わない。[解除開始や再装着への依存](../evidence/P04.md#dec-teardown-window)も除外。[非保護対照A](../evidence/P04.md#dec18-extend-a)で区画拡張後のNTFS実拡張1 MiBと下位受領1件を確認。[MBR初期化履歴は一致](../evidence/2026-12-18-extend-replay.md)。制御7件の実入力、読戻しの帰属、解除・監視・通信の証拠が不足し、A全体は保留。[解除単独の候補](../evidence/2026-12-18-unload-boundary.md)は未発行。ラボ復旧済み。B未実施で拒否・下位0件・媒体無変更はいずれも未判定 | 区画内の拡張とディスクの区画変更を分ける。ロックを前提にせず、拡張と再フォーマットごとに最初の変更前の処置または除外根拠を示す。媒体の判定には全域ハッシュと収録全体を使う |
| [#115](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/115) AC1・3 | [LU照会とHBA列挙](../evidence/P04.md#dec-control)は別経路。[評価候補](../handoff/2026-12-17-d01-device-pair.md)をST3500413ASとBC501 HFM128GDJTNG-8310Aの1組に指定。到着待ちで実構成・個体は未照合。資格保留1件、有効化可能0組 | 同一起動で、原本・SSDと各区画、OSビルド、コントローラーとの親子関係、稼働中のport・miniport・filterの版と順序、実FW版とSFU構成の有無を1組に結び付ける。OS・特殊用途・同一媒体を除外し、共有コントローラー配下の保護対象と管理要求・リセット・FW保守の作用範囲を突合する。影響を限定できない操作を除外し、変更前の制御根拠を確認。構成変更時の失効・再確認条件を[D05](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/15)へ渡す。構成記録だけで認定しない |
| [#116](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/116) AC1・3 | [既知Trimの分類](../evidence/P04.md#dec-control)は成立。[入力と対象境界の対照](../evidence/P04.md#dec-dsm-shape)で構造検査・診断値だけの許可を除外。[全要素と宛先の検査](../evidence/P04.md#dec-dsm-policy)と[要求・生存世代の固定](../evidence/P04.md#dec-dsm-owner)は合成条件で成立。[WDK範囲記録](../evidence/P04.md#dec18-range)はオブジェクト作成・模擬のみ。実バッファの取得、保留中の同一性と転送先は未確認。ODX書込みは初版非対応案 | [入力別の処置](#d01-dsm-disposition)に沿い、破壊的な既知変更を候補位置で処理・転送できる根拠と停止を示す。未対応なら事前拒否か構成除外。ODXの下位実証は対応を提案する場合のみ |
| [#117](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/117) AC2 | [配置・登録・ロード・装着の区別](../evidence/P04.md#dec-ac2-window)と起動時の未観測区間を整理。[旧試行の13件](../evidence/P04.md#dec-ac2-retained-hold)は未回収 | 未設定はホスト模擬、対象なし・対象外OSは機器別登録の実測時点に限定。クラス全体への登録はこの候補から除外。一時ロードの不在が採否を変えるときだけ、最初のロード機会より前から起動後の同一性確認までの証拠が必要 |
| [#118](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/118) AC1の時刻照合 | [保存試行の順序と生QPC](../evidence/P04.md#dec-tail1)を別々に再現。従来のUTC判定は保留 | この記録の解析はここで終了。原因、監視外の不在、製品整合性を認定しない |

上表は次の判断に必要な証拠を絞ったもの。以下のACと経路別の終了条件を置き換えない。AC4は既に照合した版だけに適用し、新しい観測器や追加実測を一律に要求しない。

## D01受入条件と限定証拠の対応表

**D01はblocked/pending、製品の捕捉位置は未採択。** 以下の終了条件は既存ACについて判断できる状態を示す。個別試験の成功だけではACを完了としない。全ケース・欠落カウンター・停止と復旧の証拠をそろえ、ADR-004に沿って独立審査する。D04・G1・W01などの後続ゲートは従来どおり。 [Issue #3の原文](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/3) · [ADR-004](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/blob/6cf85d8f4d4cae57327f21561b5b586c503a0cfd/docs/adr/0004-interception-boundary.md) · [既存の経路別契約](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/blob/6cf85d8f4d4cae57327f21561b5b586c503a0cfd/docs/contracts/io-coverage.md)

| 既存の受入条件 | 確認済みの限定証拠 | 残る判断 | 次に必要な最小の証拠 | 終了条件 |
|---|---|---|---|---|
| AC1　通常・paging・mapped・raw physical WRITE、DSM/TRIM、zero/offload、pass-through、resize/reformat、BypassIOの到達経路を一次資料と使い捨てラボの実traceで確認 | 対象限定disk-class upper候補で通常ファイルの同期4 KiB上書き＋同一ハンドルflushの4モード比較が完了。最初のバッファード・write-through無効は作成指定が根拠で、実効モードの直接記録なし。共有ビュー4 KiB変更＋view/fileの明示flushに対する単一下位WRITEも1ケースで成立。別試行でviewのみのflush中に対象WRITEの `IRP_PAGING_IO=1` を上位で直接確認した。rawの2経路の個別結果は下表 | 各行の到達範囲と迂回条件。上位候補とlower/SRB候補を同じ基準で比較し、対象構成で捕捉・拒否・停止・非対応のどれを選べるか | 下表の経路ごとに、既知のアプリ操作または制御と独立した下位証拠を対にし、同一対象・記録損失・境界・結果を照合 | 元の全対象経路を一次資料と実traceで説明し、未捕捉の条件と非対応処置も明記して独立判定。今回の合成iSCSI 1台から実HDD全体へ外挿しない |
| AC2　対象外OSディスク、未設定状態、boot時のglobal registrationの影響を図と試験で説明 | [登録範囲とスタック図](../evidence/P04.md#dec-ac2-scope)。865a0fc2は対象1台にのみ上位装着し、ゲスト内のOSスタック比較が成立。[配置だけを保持した起動](../evidence/P04.md#dec-ac2-f1b72a0e)と[別記録の復旧確認](../evidence/P04.md#dec-ac2-cc2d81f7)で配置0→1→1→0件、サービスは各0件。[サービス登録も保持した起動71c4b165](../evidence/P04.md#dec-ac2-71c4b165)では、対象切断後と次回起動後にサービス各1件・停止、対象0件。[同一ハンドルのSYS再読](../evidence/P04.md#dec-ac2-held-os)も、装着前と対象限定装着中にOSボリューム上の全33,792バイトのハッシュとファイル識別が一致。両ケースともOSスタックとクラスフィルターは比較時点で不変、起動後の既知ファイル4 KiBは基準と一致し、復元後は残留0件。71c4b165はOS間の時刻逆転を残し、要求・応答と保存記録で順序を照合。[旧試行8cdb5a30](../evidence/P04.md#dec-ac2-retained-hold)は8156a0f0で独立保全・復旧済みだが、指定ログ13件は未回収で旧試行は未受入。[対象外OSファイル対照c683088e](../evidence/P04.md#dec-ac2-os-c683088e)は、同じ起動の配置・登録前と対象限定装着中で非バッファード4 KiBを各1回実読し、ファイルID・内容・OSスタック・クラス値が一致。復元後も残留0件 | 機器別登録で観測した範囲を超える対象外I/Oと、クラス全体への登録が起動時に及ぼす影響。起動途中の一時的なロードは未確認 | 今回のファイル比較と既存の起動2ケースは再実施しない。[登録方式と未観測区間](../evidence/P04.md#dec-ac2-window)を採用候補に照合する。登録範囲が変わる場合は、対象外ディスクと起動への影響を別途評価する | 3状態それぞれの影響を図と試験で説明でき、制約を含め独立判定を得る |
| AC3　未知potential mutationをcache有効のまま通さない停止条件と、原本を変更しないattach経路を固定 | [装着単独865a0fc2](../evidence/P04.md#dec-ac3-865a0fc2)は限定成立。64 MiB RAM LUへの装着と通常PnP列挙1回。独立下位74要求と74終端応答、WRITE・UNMAP・未分類0、同期2。全域SHA-256と割当ブロック数が前後一致。復元と残留検査に合格。[通常ファイル版](../../experiments/file-block-cache/README.md)では停止要求時の補充禁止と遅延完了を別途検査した。[区画拡張の限定観測](../evidence/P04.md#dec-grow-41f18802)で、この装着位置では拡張コードを待つだけでは変更を検知できないと判明。[再フォーマット](../evidence/P04.md#dec-reformat-d7ef51b3)では区画先頭への最初のWRITE要求より前に19件のWRITEが完了。[転送前の保留位置とdrain条件](#d01-before-forward)を切り分けた。[NTFSの個別拒否](../evidence/P04.md#dec-veto-89f5cd2d)はLOCK・DISMOUNT各2件で成立。[NTFS照会1件の保留と継続](../evidence/P04.md#dec-hold-eb2e6753)と[キュー内の取消](../evidence/P04.md#dec-cancel-9cef6af8)も別々に限定成立。[ゼロ化の保留・継続](../evidence/P04.md#dec-held-zero-0d725a40)は1件成立。製品の転送前障壁は未実証。従来の[82要求の区間](../evidence/P04.md#dec-attach)と[装着前の停止](../evidence/P04.md#dec-ac3-7698124e)は別記録 | 未知の変更候補を有効なcacheに通さない事前停止・拒否と、捕捉位置を通らない構成の除外。今回の結果は指定LUの装着区間に限る | 当該区間の再測定は不要。対象実構成で変更の発行先と捕捉可否を特定し、転送前に停止・drainを完了できる根拠、拒否または構成除外の条件を対応づける | 未知操作を有効なcacheに通さない条件と無変更attachを固定し、構成別の停止・非対応処置を独立判定。製品実装のforward前失効・停止順序は後続検証 |
| AC4　G1前の独立probeにcache hit/fill/raw cache write/準備操作を持たせず、資料・静的・compile・実Windows traceを区別し、実行/installは別の明示ラボ承認に限定 | **当該版についてAC4適合**。[今回のページング観測版](../evidence/P04.md#dec-paging-479095d0)と[保持中の観測版](../evidence/P04.md#dec-hold1)を含む観測専用の5種の固定SYS、実行collector、対象限定の明示承認、ロードETW・PnP・nativeと各試行で取得した追加記録・復旧を版別に対応付けた。媒体準備と刺激の主体は外部治具／アプリ。製品hit・fill・raw cache write・準備操作はprobeに含まれない。[版と根拠](../evidence/P04.md#dec-versions) | 今回の固定版の判定は終了。新しい版・対象・権限の評価は本判定の外 | 当該版の追加ビルド・再実測は不要。将来は変更したsource・SYS・collector・対象／承認の差分だけ再確認 | 当該版の観測専用契約について成立。D01全体、Windows本番配備、D04/G1/W01等は未受入 |

**AC2の再列挙条件（2026-12-16）。** [固定IDの寿命と実測8区間](../evidence/P04.md#dec-selector-lifetime)を照合した。ホスト模擬では、正常な取り外し後と初期装着の失敗後で、同じロード内の次回装着可否が異なった。実測では固定ID・容量・区画開始位置・対象位置が一致しても、試行ごとの内容が異なった。再ロードや失敗後の再入場で、以前のOS除外・一意性・内容の判断を引き継がない。全クラス登録の起動影響と実機の資格は保留する。

対象機器の候補調査と、実際のModels行の照合を分ける。[固定IDの照合](../../experiments/stack-trace/probe/README.md#check-a-specific-lab-models-id)では、対象の別IDが一意でも、指定したIDがほかの機器の互換IDに一致すれば保留する。OSの役割確認とINFの読戻しは別途必要。過去の実測にこの新しい照合を適用済みとは扱わない。

### AC1の経路別判断

全体の終了には、Issue #3指定の独立Astraレビューで捕捉位置と対象範囲を判定する必要がある。以下の個別記録を再利用する。 [通常WRITE 4条件](../evidence/P04.md#d01-write-through-20261210) · [共有マッピング](../evidence/P04.md#d01-mapped-raw-paths-20261210) · [単一READの基準記録](../evidence/P04.md#d01-limited-read-baseline)

| 経路 | 現在の限定証拠 | 残る判断と最小の次証拠 |
|---|---|---|
| 通常ファイルWRITE | 同期・バッファード／非バッファード×write-through有無の4ケースを固定。各ケースの計測対象は4 KiBの上書き1回と同じハンドルでの明示flush。[保存した全区間の照合](../evidence/P04.md#dec-late-writes)では、4ケースとも計測対象と重ならない範囲に別のWRITEが各4件 | 他範囲・遅延／部分完了は未確認。必要なケースだけで範囲・順序・下位結果を追加照合。製品のforward前失効は後続検証 |
| mapped／paging | [旧ケース](../evidence/P04.md#dec-paging-observation)はview/fileの両flushで4 KiB WRITEを確認し、IRPのビットは不明。[別試行479095D0](../evidence/P04.md#dec-paging-479095d0)は共有ビュー4 KiB変更と範囲flushのみ。全4 WRITEを転送前イベントと一意に照合し、対象ID 6は `IRP_PAGING_IO=1`、4,096 B成功完了。ガード・読戻し一致 | [通常ファイルでの独立検査](../evidence/P04.md#dec-mapped-lock)では排他範囲ロック中も既存ビューが変更でき、明示flush前にロック所有者が新値を読めた。バイト範囲ロックを停止障壁に使わない。指定した上位位置でのビット識別は完了。同じ刺激は繰り返さない。[明示flushなしの保持](../evidence/P04.md#dec-hold1)では対象WRITEの帰属を保留。記録した3件は全て終了マーカー後で範囲外。[解除と読戻しを収録した別試行](../evidence/P04.md#dec-tail1)では対象WRITE 7の4 KiB成功完了後に同範囲のREAD 8を観測。生QPCではWRITEの転送前イベントがアプリの対象読戻し中に入る。変換UTCの固定判定は保留。読戻しとの因果や[STOP後](../evidence/P04.md#dec-stop-cut)の書戻しは不明。自然な遅延書き戻し、範囲外3件の由来と一般のメタデータ変更、他構成での捕捉は未確認。ページファイル由来や製品の失効処理は立証していない |
| raw volume | ロック済み専用RAM LUNのボリューム相対5,865,472バイト。ディスク6,914,048バイトから4,096バイト、要求ID 2。開始マーカー完了 1 < WRITE要求 2 → 成功完了 3 < 終了マーカー要求 6。新値・両ガード一致。 | 単一区画内・ロック保持時に限定。他の対応対象状態を宣言するには、その状態での許可／拒否と下位到達の対照を得る |
| raw PhysicalDrive | ロック済み専用RAM LUNのディスク相対6,914,048バイト。ディスク6,914,048バイトから4,096バイト、要求ID 2。開始マーカー完了 1 < WRITE要求 2 → 成功完了 3 < 終了マーカー要求 6。新値・両ガード一致。 | 区画内データ1件に限定。区画外または別区画を扱う構成には、その構成での経路・境界・停止／非対応の根拠が必要 |
| DSM/TRIM・未知DSM | ヒント1117・DSM失敗・異常UNMAP応答の負例と修正版の論理iSCSI 4 KiB正例。v1は入力UNAVAILABLE、v2で転送前Trim/list 1件をnative成功完了と結合。[試行別証拠](../evidence/P04.md#dec-control) | 既知変更は転送前停止・drainとcold再入場、未対応の破壊的操作は拒否、迂回構成は除外（設計推奨）。全DSMの識別・製品障壁・実解放は未受入 |
| zero / sparse | [通常ファイルの4 KiBゼロ化](../evidence/P04.md#dec-control)は該当範囲のWRITE 1件。[スパース64 KiB](../evidence/P04.md#dec-sparse-3329f122)は16クラスタの割当解除とゼロ読戻し。旧範囲と重なるWRITE・公開DSMは収集中ともに0件 | ファイルのゼロ読戻しから旧セクターのゼロを合成しない。範囲外の変更も個別に扱う。旧セクターの内容、後発のTRIM、一般のゼロ化経路は未確認 |
| offload copy | [固定したTGT rdwr](../evidence/P04.md#dec-odx-fixture)ではトークン式ODXの成功試験はできない。[v2のホスト模擬](../evidence/P04.md#dec-odx-host)では転送前のActionで読出しと書込みを識別できた。宛先を容量外に変えても同一の診断となり、範囲検証は0件。Windowsの拒否やフォールバックは未観測 | Actionだけで宛先範囲の失効や通過を許可しない。未対応のOffloadWriteは転送前に拒否し、迂回構成は除外する案を維持。採否を変えるには対応先での入力検証、宛先全範囲と実際の転送量、下位処理、停止・拒否位置の証拠が必要 |
| SCSI／ATA／NVMe・adapter-directed制御 | 正規LU宛てB2はP04要求ID 2と対象LUNのITT/CmdSN 84に対応。HBA列挙でDeviceClaimed=TRUE、別窓のP04要求・下流タスク0件。[2経路の結果](../evidence/P04.md#dec-control) | このHBAの内部完結、媒体変更の到達・拒否、物理HDD／SSDの経路は未確定。controller／firmware資料調査は②で終了、有効化可0組。対象実構成未確定で資格保留 |
| resize／repartition／reformat、offline／再入場 | [MBR単一区画の拡張](../evidence/P04.md#dec-grow-41f18802)は32→33 MiB、拡張制御0件、LBA 0へのWRITE 1件。[同じ区画でのNTFS再作成](../evidence/P04.md#dec-reformat-d7ef51b3)はNTFS識別情報が変わり、WRITEは区画内82件、外1件。拡張は未分類制御、再作成は区画外WRITEで固定判定が保留。[RAWの同名比較](../evidence/P04.md#dec-share-open)では読書き用の新規オープンを拒否。同じ共有条件でも、[NTFSを作成した別試行](../evidence/P04.md#dec-share-ntfs)では同一LUのディスクインターフェース名で開けた。両試行ともGROWは未発行。[拒否を加えた別試行](../evidence/P04.md#dec-veto-89f5cd2d)は呼び出し中に4件を拒否、P04のWRITEは0件。原本の無変更・API失敗の原因は未確定 | 拡張制御や境界WRITEだけでの停止は不十分。管理操作を通す前に停止とdrainを強制できなければ有効化不可。GPT、再区画、他のフォーマット条件、再検証後のcold再入場は未確認 |
| BypassIO | [現行治具](#d01-bypass-scope)は対応NVMeでの肯定例に使えず、既存記録のstorage側当該制御は0件。[別のホストのファイル限定QUERY](../evidence/P04.md#dec-bypass-file-query)ではストレージ照会省略時も互換フラグが立った | 対応構成でのファイル要求とstorage側処理の対応、拒否理由、実際のREAD経路は未確認。照会結果だけでは有効化も経路も判断しない |

raw 2経路の根拠は、[試行別の全要求・完了と復旧結果](../evidence/P04.md#d01-mapped-raw-paths-20261210)に記録した。

**発行元の識別限界（2026-12-16）。** [保存23区間の比較](../evidence/P04.md#dec-native-equivalence)では、共有ビュー変更とロック済みraw volume書込みで、開始から末尾までのP04全8レコードが一致した。実読した変更後の値は異なる。この記録から発行元を推定して失効を省く案は採らない。どちらも到達したWRITEの全交差範囲を転送前に保護する。操作固有の拒否・停止には識別可能な上位の根拠が要る。P04が記録していない入力を上位で取得できるかは別判定とする。

**読戻し時の観測。** [共有ビューの解除後](../evidence/P04.md#dec-tail1)、前ガードのREADと対象READの間に対象4 KiBへのページングWRITEを確認した。アプリ側が読取りを実行中でも、到達した各WRITEを通常の失効対象に含める。[遅延した補充のモデル検査](../evidence/P04.md#dec-guard-lines)では、この配置で64 KiBラインを使うと両ガードと対象が同じラインに入る。ガードの内容が一致しても、変更前に取得したライン全体を公開しない。実装での強制は後続検証。

**内側の終了マーカー後も続く変更。** [修正版TRIMの同一試行でdisk upperと論理iSCSIを照合](../evidence/P04.md#dec-unmap-tail)した。内側の終了READ後、対象4 KiBと別の範囲でWRITE 3件と同期1件が両層で順序・範囲の対応を示した。同期の前後で別々の4 KiBが同じ16 KiB行に入る。ヒント範囲だけで後続の変更を代表させず、各WRITEの転送前に交差を判定する。各WRITEの発行元やSRB上の観測可能性は未確定。

<a id="d01-before-forward"></a>
## 管理要求を止められる位置（2026-12-13）

**結論。** 変更を別の要求に変換する層より手前で、その操作自体を保留または拒否できることが必要。既存の機器別disk upperは届いたIRPの転送前に作用できる候補だが、すべての変更開始を識別できる共通の入口は確認されていない。管理ツールを経由した操作だけに依存しない。

| 宛先と操作 | 最初に制御すべき位置 | 実証済みの範囲と不足 |
|---|---|---|
| NTFS上のロック・マウント解除 | 対象NTFSインスタンスの `IRP_MJ_FILE_SYSTEM_CONTROL` pre-operation。LOCKとDISMOUNTを再要求も含めて個別に扱う | [第2試行](../evidence/P04.md#dec-veto-89f5cd2d)で到達した各2件の同期拒否を確認。再フォーマットの全経路がここを通る保証はない。両制御の非同期保留、ファイルシステムを通らない要求、製品のdrainは未実証 |
| NTFSの情報照会 | 同じ手動装着先のpre-operationで取消安全キューに保留 | [第3試行](../evidence/P04.md#dec-hold-eb2e6753)では、先行の変更通知の取消完了を当該フィルターで観測してから、照会を1回取り出して継続。照会の完了と128バイトの応答を照合した。[第4試行](../evidence/P04.md#dec-cancel-9cef6af8)では照会を先に取り消し、作業項目が取得する前の局所完了1件とアプリ終端を照合した |
| NTFSの通常ファイルのゼロ化 | 試験用NTFSの手動装着先で、同一ハンドルの入力範囲を受付時と転送判断時に照合 | [第5試行](../evidence/P04.md#dec-held-zero-6908b800)は署名前停止。[第6試行](../evidence/P04.md#dec-held-zero-0d725a40)は4 KiBの変更要求1件を保留し、通知の取消完了後に1回転送。対象に一致した成功WRITEは1件だが、マーカー内の追加制御2件により第6試行の単一帰属は保留。[第7試行](../evidence/P04.md#dec-held-zero-324c5937)では開始前にハンドルを準備し、保留した変更と成功WRITE 1件の限定帰属が成立。[第8試行](../evidence/P04.md#dec-retire-35044a67)では先行READの全量成功後に成功返却を抑止し、ゼロ化を1回継続。対象WRITE 1件の転送前記録はゼロ化postと明示flushより前。物理leaseの終了と全WRITEの転送前失効は未実証 |
| 物理ディスク宛てのGROW・レイアウト変更 | 当該制御を最初に処理・変換する層に渡す前の `IRP_MJ_DEVICE_CONTROL`。今回の並びならpartmgrより上が確認候補 | [区画拡張](../evidence/P04.md#dec-grow-41f18802)ではpartmgrより下のP04にGROWは出現しなかった。処理主体は不明。[機器別のUpper指定](https://learn.microsoft.com/en-us/windows-hardware/drivers/develop/device-filter-driver-ordering)だけでは必要な順序を保証できない。実スタックの照合と、当該位置での要求・転送先の証拠が必要。クラス全体への登録には広げない |
| 正規のdisk宛てWRITE・既知のDSM | 到達した元のIRPについて、監視の成否と無関係に下位へ送る前。WRITEは範囲失効とwriter登録、検証済みの既知DSMは全セッション停止を候補とする | [P04のdispatch](../../experiments/stack-trace/probe/wdk/driver.c)は記録できなかった経路も転送する。P04のSTOP・空のリングはキャッシュ停止を意味しない。未知の破壊的DSMを同じIOCTL番号だけで通さない |
| disk lower／SRB、adapter・別宛先 | lowerは通過するclass出力に限る。独立した変更経路にはその入口での拒否・事前停止が必要 | upperから下げても、既に消費された管理要求や別スタック宛ての要求は保証できない。実構成の資格保留・有効化可能0組を維持する |

**ファイルの範囲だけを失効する案と、明示flush後に下位の監視を終える案は採らない。** [既存8区間](../evidence/P04.md#dec-late-writes)で観測した28件のWRITEのうち、20件は対象範囲と異なるキャッシュラインに届き、12件は終了マーカー完了後に始まった。発行元を特定できない場合も、対象区画への各WRITEは要求範囲全体について、原本への転送前に失効とwriter登録を行う。先行する管理要求の終了は、後から到着した別のWRITEに対する失効の代わりにならない。保留した操作自体の終端、停止中の旧I/Oの終了、再入場条件はそれぞれ別に確認する。

2026-12-16の[取消・撤回と再入場の検証](../evidence/P04.md#dec-cancel-and-restart)では、通常ファイルのREADが取消受理後も全量成功した。待機期限で書込みを撤回した別例では、遅れたREADを回収しても書込みを再開しなかった。模擬した制御の終了と各READの終端は別に数える。モデルでは、最後のREADが終わっても旧補充元が残ると、新たに公開した行を旧補充元の書込みで失効させ得た。再入場には未完了件数に加え、旧補充元が新規発行できない根拠が必要。製品経路での強制は未確認。

**停止時に待つ対象。** Microsoftの[FastFATのREAD処理](https://github.com/microsoft/Windows-driver-samples/blob/bc620750290b6bd463a8168ade5e54255ab9cac7/filesys/fastfat/read.c#L945-L997)には、非ページング・非キャッシュのファイル読取りで、データセクションがある場合に対象範囲の [CcFlushCache](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntifs/nf-ntifs-ccflushcache) を呼ぶ経路がある。これはNTFSの実装や今回のWRITEの発行元を示す資料ではない。上位のREADが書戻しの完了に依存する経路で、その書戻しを全READの完了まで止めると循環待ちになる。停止条件では旧キャッシュ結果の返却禁止、キャッシュ側の物理I/O終了、進行に必要な原本I/Oを区別する。今回の実測で循環待ちの発生や解消を実証したとは扱わない。

**変更と後続FLUSHに順序の依存がある場合。** [再生モデルの反例](../evidence/P04.md#dec-flush-order)では、停止中の変更をモデル外に置いたまま後続FLUSHを先に受け付けると、下位送信を遅らせても同期対象から変更が漏れた。依存するFLUSHの対象を確定する前に先行変更を登録するか、未発行で撤回されたことを確定する。発行後の取消要求や報告長0は未発行の根拠にならず、別の先行変更も待つ。無関係なハンドルの全要求に一律の順序を仮定しない。

**後続FLUSHの呼出し側の対照。** [一時NTFSファイルの2試行](../evidence/P04.md#dec-flush-host)では、先行1 MiBのWRITE終端と、保留した4 KiB変更の実行または未発行での撤回を別々に確認してから、呼出し側が後続FLUSHを1回発行した。片方だけでは発行しなかった。これは呼出し側が順序を管理できる場合の結果で、別発行元の制御や永続性は未確認。

同じ対照の2スレッド版では、先行WRITEの終端回収と後続4 KiBの適用がそろった後、2つの経路から発行権を競合させ、計測対象のFLUSHは1回だけ成功した。発行失敗時の再送防止は模擬のみ。異なる発行元を製品側で一つの順序に結び付ける実装は未検証。

待機異常をそのスレッドの失敗として返すだけでは、遅れて合流した側が発行できてしまう。発行権の取得と停止を同じ状態で排他する。[修正前後の確認](../evidence/P04.md#dec-flush-host)では、実スレッドとイベントを使い、待ち切れ後の遅着による模擬FLUSHを両順序で防いだ。先に取得済みの発行権を取り戻したり、結果不明の再発行を許可したりしない。

**観測開始の境界。** [実際のdispatchソースを使ったホスト模擬](../evidence/P04.md#dec-begin-gap)では、BEGIN前に追跡対象外と決まったWRITEが、両マーカーの間で下位へ転送・完了しても、全応答がWRITEなしと一致した。欠落0、追跡中0、STOP成功から下位の無変更やdrain完了を認定しない。下位の不出現を判断するには、対象と収録境界を独立に照合した記録が必要。既存の陽性記録は個別の成立範囲を維持する。[ローカル修正版](../evidence/P04.md#dec-admission-candidate)では通常dispatchの先行分が残る間、収録開始を拒否する。[開始応答の確認](../evidence/P04.md#dec-pipe-receipt)を加えても、対象外経路や収録の継続は別途確認する。

### 停止中に待つもの

1. **管理要求を通常のwriter予約より先に保留する。** 同じセッションで新規hit・fillと旧結果の返却、進行中のfillからの追加発行を閉じる。既に確定した結果は取り消さない。対象外やOSの要求を一緒に止めない。
2. **停止を求めた要求自身を待たない。** 既に受理したwriterの発行・完了、進行中の子I/O、結果の確定または棄却、旧発行元の終了、物理leaseの解放を追う。先行writerを止めたままその終了を待つ循環や、後続FLUSHの追越しを許さない。epoch変更・cancel・タイムアウト・件数0だけでは転送しない。
3. **完了が確認できたときだけ転送する。** 検証済みの既知操作は最大1回。結果不明なら再発行しない。停止を保証できなければ、拒否できる管理要求は拒否し、迂回が残れば構成を除外する。通常の原本I/Oを無期限に保留しない。個体・範囲・スタックと所有権の再検証を経るまでcold再入場を許可しない。
4. 実装で保留を選ぶなら、[Filter Managerの保留](https://learn.microsoft.com/en-us/windows-hardware/drivers/ifs/pending-an-i-o-operation-in-a-preoperation-callback-routine)はIRPベースだけ。通常のdeferred work itemにはpagingやTopLevelIrpなどの制限がある。[WDMの取消安全キュー](https://learn.microsoft.com/en-us/windows-hardware/drivers/kernel/cancel-safe-irp-queues)でも、実行と取消の所有者を一つにし、解除競合、失敗、資源上限、待機先が同じ経路に再入しないことを検証する。spinlockを保持して待たない。

停止理由が複数ある場合、一つの拒否や完了で他の停止理由を解除しない。既存の[ホストモデル](../evidence/P04.md#dec-pre-forward)では、無効化を2回行っても、1回の再開で新たな補充書き込みが可能になった。全理由の解消と再検証が済むまで再開を保留する。これは合成例であり、Windowsでの同時保留や製品の実装を実証しない。

[旧READ中に変更要求を受けた合成例](../evidence/P04.md#dec-drain-owners)では、他の停止理由2件、呼び出し元への結果確定、旧キャッシュ子I/Oの実完了を別々に追跡した。取消または解除の通知が転送より先なら、応答トークンの引き渡し1回、下位発行0回。転送後に通知が来た場合は、再生モデルで下位エラーと報告長0を確認し、完了キューで応答トークンを1回だけ引き渡した。再開はこの実験の対象外。実際のWindowsでこの順序を強制する処理は未実装。

[Windows実I/O対照](../evidence/P04.md#dec-pending-host)では、二つのディレクトリ通知の終端を照合し、専用ファイルで先に取得した競合ロックを解除した。待機要求を取り消すと後続の照会は0回。ロックは既にNTFSに到達している。制御要求そのものを保留した証拠は次の隔離ゲスト試験で取得した。

[通常ファイルの未完了READ](../evidence/P04.md#dec-inflight-host)では、停止後の非待機照会で未完了を確認し、対応する全量終端と旧結果の破棄を待ってから書き換えた。旧結果の返却を先に禁止した場合も、終端を先に回収した場合も、両条件がそろうまで書込みを保留した。発行時の997だけで未完了と認定しない。試験アプリによる順序制御に限る。第7試行のカーネル内保留とこの結果を合成して、同じ障壁が実際のSSD子I/Oを待てるとは判定しない。

[同一プロセスでの結合試験](../evidence/P04.md#dec-read-join)では、実READの終端回収と旧結果の返却禁止を別条件にし、片方だけでは模擬キューから変更要求を転送しなかった。保留した変更要求自身は先行READに数えない。通知取消を返却禁止の代わりに使えるのは試験が意味を固定した場合に限る。[第8試行](../evidence/P04.md#dec-retire-35044a67)では実カーネルで同一NTFS READの下位完了と成功返却抑止を確認してから変更要求を転送した。呼出元バッファの不可視性、製品の全childの終端と物理lease解放は未確認。

### NTFSで保留を選べる条件

**NTFSインスタンスの解除開始を、変更前に止める最後の機会としては使えない。** [解除前後のホスト模擬](../evidence/P04.md#dec-teardown-window)では、キューに残る要求は局所完了し、既に処理を継続した要求の後処理では、成功に見える解除用のコピーを完了証拠に使えなかった。記録に失敗した例では、作業側の状態が `HandedOff` に変わった後も局所完了があり得た。転送の確定点は最後の失敗可能な処理を含めて評価し、ログの名前やキューの空きだけで判定しない。

ロック・マウント解除の事前拒否は、そのインスタンスに届いた操作に限る。解除開始時点で既にマウントが失われている可能性があり、同じ名前の再提示でも監視の継続は保証できない。変更前から保護が必要な期間に別の経路で強制できなければ、その構成を除外する。解除後に旧資格でhit・fillを再開しない。新たな装着先と範囲の再検証は、未完了I/Oの終端とは別に必要。

[ファイルシステム制御](https://learn.microsoft.com/en-us/windows-hardware/drivers/ifs/flt-parameters-for-irp-mj-file-system-control)はIRPベースで、到達した要求を[pre-operationで保留できる](https://learn.microsoft.com/en-us/windows-hardware/drivers/ifs/pending-an-i-o-operation-in-a-preoperation-callback-routine)。第2試行での個別拒否、第3試行での照会継続、第4試行でのキュー内取消は別の観測である。照会の成功を変更要求の安全な転送に広げない。

| 判断する時点 | 採否を変える根拠 |
|---|---|
| 転送前 | 変更を許す前に停止を保証できない間は、拒否できる管理要求を同期拒否する案を維持。保留を選ぶ場合、[ワーク項目の投稿](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/fltkernel/nf-fltkernel-fltqueuedeferredioworkitem)にはIRPの確認が必要。paging、TopLevelIrp、解除競合、資源不足で投稿できない場合に処理を失ったり、未確認のまま転送したりしない。 |
| 保留中 | [取消処理の同期](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/fltkernel/nf-fltkernel-fltsetcancelcompletion)と[解除開始](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/fltkernel/nc-fltkernel-pflt_instance_teardown_callback)で、保留中の各要求を完了する主体を一つにする。解除開始後に新たに保留しない。既存処理の終了が保留中の要求自身に依存する場合、待機による停止を採らない。 |
| 解放時 | [処理の再開または局所完了](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/fltkernel/nf-fltkernel-fltcompletependedpreoperation)を一度だけ行う。転送済みなら取消や解除だけを下位完了に置き換えない。停止理由が解消しても、対象の再検証なしにキャッシュを再開しない。 |

[照会を保留した実測](../evidence/P04.md#dec-hold-eb2e6753)では、対象に到着した同じ照会を、別の通知の取消完了後に一度だけ継続できた。転送を許したのは通知の完了コールバックで、アプリによる完了受領を待つ契約ではない。[照会を先に取り消した実測](../evidence/P04.md#dec-cancel-9cef6af8)では、保留した照会を下位へ渡さず一度だけ局所完了した。両試行のP04の要求・完了記録は同一で、区別には当該フィルターの判断とアプリの終端が必要だった。[第6試行](../evidence/P04.md#dec-held-zero-0d725a40)では通常ファイルの4 KiBゼロ化要求を保留し、先行通知の終端後に1回転送した。転送判断後の明示flush中に対象WRITEを1件確認したが、追加制御2件があり、単一帰属は保留した。[第7試行](../evidence/P04.md#dec-held-zero-324c5937)で追加制御を含む全記録を保全し、対象範囲のWRITE 1件への限定帰属を確認した。作業側が取得した後の取消や解除との競合は別に扱う。いずれも物理leaseの終了、変更を通す前の全発行元の停止や実機の適格性を保証しない。

**観測終了の境界。** [保存23件の照合](../evidence/P04.md#dec-stop-history)では最初のSTOP応答で追跡中0件・キュー0件だった。未完了の有無は後から届いた記録の数だけでは決まらない。受付終了前の要求・完了を各応答のキュー残数を含めて復元し、追跡数と照合する。P04の記録対象外、別経路、製品の親要求・物理リースはこの数に含まれない。

### 区画拡張での捕捉位置の判断（2026-12-13）

[実測範囲を使ったRust再生](../evidence/P04.md#dec-grow-disjoint)ではLBA 0への512 B WRITEだけを失効しても、別の行では旧READ結果と補充が採用された。事前に全体を停止すると両方を拒否できたが、先行I/Oが残っていても原本WRITEは受け付けた。従って、変更の転送保留、旧結果の不採用、親要求と子I/Oの終了、再検証後のcold再入場を別々に確認する。再生で保留したのは試験側で、実装位置は未採択。

実測した並びは上から `partmgr → P04 → disk → iScsiPrt`。装着位置を変える場合は別判定とする。

[同じINFを使った3試行の照合](../evidence/P04.md#dec-upper-position)では、`UpperPosition=true` はいずれもdiskより上、partmgrより下で成立した。[FilterPosition=Upper](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/inf-addfilter-directive)だけではpartmgrの手前を指定できない。基底パッケージが定義していないFilterLevelではフィルターが追加されず、[同一レベル内の順序](https://learn.microsoft.com/en-us/windows-hardware/drivers/develop/device-filter-driver-ordering)も保証されない。ロード時刻やサービスの開始順を装着順の代用にしない。

**現在の機器別登録でGROWの制御を必ず先取りできるという案は採らない。** この結論を変えるには、対象限定を保ったまま元の要求を消費する層より手前に位置できる登録根拠、その起動時点の実スタック、同一要求への処理順序の証拠が必要。対象外OSにも作用し得るクラス全体の登録には広げない。

次にpartmgrより上を検査するときは、[先頭行を含めた順序照合](../evidence/P04.md#dec-stack-reader)で対象の一致を確認し、`partmgr-first` ならその位置での試験を始めない。`probe-first` でも元の制御要求と変換後の要求の関係は未確認。現行の保存26件はすべて前者で、後者の動作確認は合成出力に限る。

**現行Extension INFのFilterLevel名だけを変える案は採らない。** [保存26件と同版の基本INF](../evidence/P04.md#dec-base-level)には、指定できる名前付きレベルの定義がなかった。未定義名ではフィルターが追加されない。[同一起動中の公開disk.inf](../evidence/P04.md#dec-hold1)のハッシュも導入媒体と一致した。判断を変える最小の証拠は、対象を限定したまま順序を指定できる基本パッケージの定義または別方式の根拠と、その構成で変換前の処理を捕捉できた記録である。

| 候補 | 今回の判断 | 未確認の境界 |
|---|---|---|
| 機器別disk upperのP04位置 | アプリが発行した拡張制御は見えず、範囲を持つWRITEは見えた。区画の外にあるLBA 0を、キャッシュ対象データと交差しないという理由で無視できない | 先頭セクターを失効するだけでは、変更前のデータ範囲を使い続ける問題を解消できない。上位がいつ新しい区画情報を使い始めたかは未観測 |
| disk lower／SRB | 今回の記録はdiskより上で取得した。下へ移すと拡張制御が見えるという根拠はない | 実際の下位要求・分割と管理経路を通らない変更を別に確認する。新しい観測器は採否を決める不足が残る場合に限る |
| 独立した事前停止 | 変更が許可される前に新規hit・fillと旧結果の返却を止め、既存I/Oと物理leaseの終了を確認する。完了後は個体・区画・範囲を再検証してcoldで再入場する | 管理アプリを通らない操作を含め、変更前に停止を強制できる証拠が必要。変更後の通知は代替にならない |

### 変換前の候補と採否の境界（2026-12-16）

[同一起動の登録値と実効スタック](../evidence/P04.md#dec-class-vs-stack)では、クラス上位のpartmgrはOS・試験LUともに先頭にあり、登録された下位のEhStorClassは両方で表示されなかった。試験LUの短い要約では先頭行が欠けてP04から始まる。登録値の連結やその要約では、partmgrに対する位置を認定しない。

**現行の基本パッケージを維持し、機器別登録のままpartmgrより前を保証できる方式は未確定。** [Microsoftの登録仕様](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/inf-addfilter-directive)では、レベル指定のない基本パッケージでFilterPositionを指定しても順序は定まらない。機器別の従来方式も[機器のリスト](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/devpkey-device-upperfilters)を扱い、[クラス側のリスト](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/devpkey-deviceclass-upperfilters)への挿入位置を指定するものではない。機器別リストの末尾追加に替えるだけの試行は行わない。[InfVerifの対照](../evidence/P04.md#dec-inf-position-check)でも未定義のレベル名は検出されず、導入時の有効性は別途確認が要る。[PnPの装着と開始の順序](https://learn.microsoft.com/en-us/windows-hardware/drivers/kernel/adding-a-pnp-device-to-a-running-system)を外れて起動後に付け直す案は、先行I/Oと取り外し時の安全性が不明なため採らない。

配置候補を評価するときは対象・OS除外、同一起動の実効順序、[BEGIN時の最上位照合](../evidence/P04.md#dec-top-sample)を分ける。配置確認版の照合はその瞬間に別の装置が上にあれば収録を拒否する。直後の構成変更、直下がpartmgrか、実要求がこの位置を通るかは確定しない。対象を限定して順序を規定する根拠が揃うまで、同じINFでの変更刺激は追加しない。

[転送順を入れ替えた模擬](../evidence/P04.md#dec-grow-order)では、GROWが下位に届く前に別発行のWRITEが完了しても、GROWを先に下位へ転送した場合と同じ収録結果になった。判定には前後マーカーに加え、同じ要求の保留中に転送されず、解除後に一度だけ転送されたこと、または拒否時に転送されなかったことを独立に確認する。記録の入れ子だけから変換元を割り当てない。

**[GROWの原記録とホスト対照](../evidence/P04.md#dec-grow-route-replay)。** 発行側の同一時計で、開始READ完了後にGROWを発行した。開始前の追跡漏れだけではこのGROWの不出現を説明できない。公開制御を直接与えた模擬では下位転送前に番号を記録できたが、1 MiBと2 MiBの拡張量は区別できなかった。P04の記録を利用者側で読んでから元の要求を止められるとは扱わない。

| 配置または契機 | 今回の判断 | 採択に不足する証拠 |
| --- | --- | --- |
| 同じ物理ディスク宛てで、変更を処理する層より上 | 元の要求を保留できる候補。現在の機器別登録では位置を保証できない。[上位に装着するAPI](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntddk/nf-ntddk-ioattachdevicetodevicestacksafe)は呼出し時点の最上位に接続する。任意の時点での後付けや、以後の全経路を保証する仕組みとして採らない | 対象限定で成立するPnP登録根拠、実際の順序、元の要求を処理前に識別し保留した証拠。拒否・解除時の所有者と結果も必要 |
| 対象の物理ディスクを読取り共有だけで保持 | [RAWの同名オープン比較](../evidence/P04.md#dec-share-open)では、保持中に旧GROW発行側と同条件で開くと共有違反。読書きハンドルが先なら保持取得が共有違反になった。[マウント済みNTFSの別プロセス比較](../evidence/P04.md#dec-share-ntfs)では、同名で拒否された読書き用オープンが同じLUの別名では成功した。単一名の保持をディスク全体の保護に使わない | 別名では開けたため、試験ファイルの作成前に停止した。保持側の事後再照合、別名での実変更、逆順の比較、保持中の通常ファイル操作は未確認。機器別装着や管理要求自体の保留も未実証 |
| DiskDriveクラス全体の上位フィルター | [クラス内の順序設定](https://learn.microsoft.com/en-us/windows-hardware/drivers/devtest/devcon-classfilter)は可能だが、[登録対象](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/installing-a-filter-driver)は対象1台に限定されない。現在の機器限定方式として除外 | OS側の起動と障害時の影響は別のAC2評価。AddDeviceの選別だけでは登録の影響を消せない |
| 変更通知・取り外し通知 | SDK 10.0.26100.0のioevent.hはGUID_IO_DISK_LAYOUT_CHANGEとGUID_IO_VOLUME_CHANGE_SIZEを変更後の通知として定義。[ロック・マウント解除の試行通知](https://learn.microsoft.com/en-us/windows/win32/devio/device-events)には先行ロックがない場合もある。[QUERY_REMOVE](https://learn.microsoft.com/en-us/windows-hardware/drivers/kernel/handling-a-guid-target-device-query-remove-event)は取り外し用であり、任意のGROWを保留できる根拠にしない | 管理要求そのものへの転送前介入が必要。通知は再検証の契機に限る |
| disk上位のデータ経路・disk lower／SRB | [下位宛ての別要求](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/nf-wdm-iobuildsynchronousfsdrequest)は上の制御位置を経由する保証がない。原要求を止められる位置でも、下位WRITEの保護を個別に確認する。lowerへの移動だけでは上で消費された元の制御を復元できない | 同一対象の制御・変換・下位要求の関係、別宛先の除外、停止中に必要な原本I/Oを塞がない根拠。実際のSRB形式と経路は未確認 |

**共有制限だけでは変更経路を限定できない。** [保存25区間](../evidence/P04.md#dec-control-access)には、収録中にCREATEが現れず、書込み権限を含む制御番号が現れた区間が5件ある。うち1件は照会だった。逆にGROW試行で観測した49件の制御番号には書込みビットがなかった。新規オープンと制御番号のどちらからも、変更の有無や停止完了を判定しない。共有制限を検討するのは変更前に特定の新規オープンを防ぐ用途に限る。保持を解除する前の停止・drain、既存ハンドルや別宛先、保持元の異常終了時の処置は独立に必要。

**管理サービスだけに共有制限を持たせる案は単独の防護策として採らない。** [一時NTFSファイルの対照](../evidence/P04.md#dec-share-release)で、保持を先に解除すると、別のロック要求と返却前のREAD結果が残っている間に読書き用ハンドルを取得できた。[プロセス終了時のハンドル解放](https://learn.microsoft.com/en-us/windows/win32/procthread/terminating-a-process)後に通知を受けてから停止する方式では、この順序を防げない。[正式設計](../superpowers/specs/2026-11-02-win-ssd-hdd-cache-design.md)と[T17](../validation.md)に従い、通常I/Oをサービス待ちにせず、保護を失う前に旧結果の不採用と全所有者の終了を強制できる根拠が要る。この対照で未完了だったのはバイト範囲ロック。

**別のREADは個別に終端を確認する。** [通常NTFSファイルの1 MiB READ](../evidence/P04.md#dec-read-at-release)では、共有制限を外して読書き用に開けた直後も、同じボリュームの別ファイルへのREADが未完了（996）だった。全量成功を回収してから旧結果を破棄し、返却先は変更しなかった。同じファイルを読んだ対照は、解除直前には未完了、直後には完了しており、解除時に待つ保証は判定できない。実SSDの物理I/Oを追跡した証拠ではない。

[拡張時の記録器の滞留量](../evidence/P04.md#dec-fifo-pressure)は最大110/256レコード、同時追跡は最大2/64件。呼出し109で返った16件にMBRへのWRITE要求と完了が含まれ、さらに94件が残っていた。記録器の容量不足を理由に、同じ位置でGROWを再試行する根拠はない。要求の処理主体は特定できていない。

[既存の上位観測器を変えずにdisk lowerへ移す案](../evidence/P04.md#dec-srb-shapes)は、SRBの処理内容を判別する手段としては使えない。WDKの内部制御に対する模擬記録で異なる3入力が一致した。保存済みのLU照会で残したのは整列マスクで、実際のSRB形式は未確認。lower方式の比較は維持する。[通常WRITEと別に残す要求](../evidence/P04.md#dec-other-ids)があれば、各要求の影響を独立に判断する。両方の一覧が空でも論理的な無変更は証明できない。

### 区画拡張とファイルシステム拡張の境界

**NTFSのロック・マウント解除の拒否だけでは、拡張前の停止を強制できない。** [登録済みコールバックの模擬](../evidence/P04.md#dec-extend-scope)で拒否版・保留版ともファイルシステム拡張を通した。実測の変更はディスク宛ての区画拡張であり、両版の登録にデバイス制御は含まれない。

| 変更 | 先に止める必要がある処理 | 配置の判断 |
| --- | --- | --- |
| [IOCTL_DISK_GROW_PARTITION](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-ioctl_disk_grow_partition) | 区画の変更。利用中でもロックなしで拡張できる | ディスク宛ての元要求を処理前に止める根拠が必要。NTFSの後続操作への介入では遅い |
| [FSCTL_EXTEND_VOLUME](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_extend_volume) | ファイルシステムの拡張。既に区画内に余裕があれば先行するGROWもロックも必須ではない | NTFSに届く当該FSCTLは[ホスト模擬で同期拒否](../evidence/P04.md#dec-extend-candidate)。[専用ビルドで登録した処理の比較](../evidence/P04.md#dec-registered-extend)でも拒否。実際の到達、呼出し結果、保留・停止・drain、原本への作用は未確認 |

一方の経路だけを監視して他方を許可しない。両経路について事前に停止・拒否できるか、構成上その変更が起こらない根拠が揃うまで有効化しない。

### 区画が変わらない再フォーマットの反例（2026-12-13）

[再フォーマットの全441対](../evidence/P04.md#dec-reformat-d7ef51b3)では、最初の区画先頭WRITEまでに19件、ディスク先頭WRITEまでに27件が既に成功完了していた。区画の位置と長さ、ディスク先頭4 KiBの前後ハッシュも同じだった。**境界へのWRITEを最初の停止条件にする案を退ける。** 先行WRITEの個別の発生元や、上位で再作成が始まった時点は特定できない。

通常の範囲失効は観測できた各WRITEに必要だが、それだけで再フォーマット前の停止を証明できない。disk lowerの順序も未観測。採否を変える証拠は、管理経路外も含む変更開始前に新しいhit・fillと旧結果の返却を止め、未完了I/Oと物理leaseを解消してから転送できること。確認できなければ当該操作を事前に拒否するか、その構成を除外する。停止後の再入場には対象の再検証とcold開始が必要。D01と後続ゲートは未受入のままとする。

[保存記録の照合](../evidence/P04.md#dec-reformat-d7ef51b3)では、開始マーカー完了から最初のWRITEまでの公開制御は拡張で5件、再作成で191件。共通の4コードは長さ、ジオメトリ、プロパティ、拡張デバイス番号の照会だった。これらの照会から次の変更の意図は確定できない。ロックに成功した時点では[キャッシュ済みデータのフラッシュ](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_lock_volume)が先行し得る。また[マウント解除の通知にロック通知が先行する保証はない](https://learn.microsoft.com/en-us/windows/win32/devio/device-events)。完了や通知を待つ案では停止を保証できない。

[第2試行の同期拒否](../evidence/P04.md#dec-veto-89f5cd2d)では、同じNTFSインスタンスでLOCK、DISMOUNT、別制御の通過、LOCK、DISMOUNTの順に処理した。**この位置で、届いた2種類の要求は転送前に個別拒否できる。** 最初の拒否だけで後続要求がなくなるとは扱えない。通常のNTFS情報照会を除く17件の通過制御には、ハンドルの対応や下位結果の証拠がない。親操作との直接の結合もなく、[ADR-021](../adr/0021-d01-ntfs-veto-experiment.md)の試行全体の判定は保留する。

再作成に成功した試行と拒否を加えた試行では、開始マーカー後の209組のP04記録がバイト単位で一致した。次に初めてWRITEと照会に分かれた。先行する記録だけから、どちらに進むかは区別できない。追加の判断に要るのは、最初の変更より前に処理を制御できる根拠と、その位置を通らない経路の拒否・停止・構成除外である。同じ刺激は繰り返さない。

候補を残すのは、対象操作の転送を実際に保留できる位置。たとえば[ファイルシステム制御の種類](https://learn.microsoft.com/en-us/windows-hardware/drivers/ifs/flt-parameters-for-irp-mj-file-system-control)を識別する[pre-operation処理](https://learn.microsoft.com/en-us/windows-hardware/drivers/ifs/writing-preoperation-callback-routines)は、そこを通過する要求にだけ作用する。採否には、同一対象で最初の変更より前に当該要求を保留し、停止完了まで転送を許さないことと、物理ディスク宛てなど別経路の扱いを示す必要がある。ETWの時刻比較だけでは足りない。

範囲失効の計算は[区画相対の5種類のライン幅](../evidence/P04.md#dec-reformat-lines)で照合した。4 KiBの例では、区画内82件中10件で長さだけを切り上げると最後のラインが漏れる。既存のF01計算は開始位置のずれを含めて該当範囲を求めた。位置の計算と、実際の転送前失効は別の判定とする。

### 転送前に停止を求めた場合と、変更を把握できなかった場合（2026-12-13）

[別ブランチの通常ファイル版の試験](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/blob/51f73ac2f5372f865b57d717b062288bb8490cb0/experiments/file-block-cache/background_checks.rs)で、キャッシュの利用停止と補充先ファイルの解放を分けて確認した。対象は試験が作成した一時ファイルで、変更を発行するのは試験側だけである。

| 条件 | 観測結果 | 判断できる範囲 |
|---|---|---|
| 補充の書き込み直前または直後にワーカーを止め、実行前に変更を把握 | 直接配置と2ウェイの両方で、停止を2回照会しても原本変更は0回。通常READが先に補充の完了を回収してもヒットと再補充はなく、解放後の明示操作で変更を1回だけ発行。再開後の初回は原本から読み取った | 直列に要求を処理するこの実験では、試験側が解放を確認するまで変更を保留できる |
| 補充が失敗し、解放後に発行した変更も途中でエラー | 原本のオフセット3,584から513バイトを書き込んだ後にエラーを返した。読戻し2回は原本に一致し、変更の呼び出しは計1回 | 発行後のエラーを未発行の保留として再送しない |
| 比較用に、停止を通さず別ハンドルで原本の1バイトを変更 | 両配置ともキャッシュのCRCは一致し、古い値がヒットした | キャッシュ単体の検査では原本の鮮度を保証できない |

[同じ実験版の読み取り用コマンド](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/blob/51f73ac2f5372f865b57d717b062288bb8490cb0/experiments/file-block-cache/client-stdio/README.md#request-a-stop-during-a-fill)は原本を変更しない。未対応の `Unmap` は拒否する。実機の迂回可否、既に返却中のデータと下位I/Oの寿命、製品での転送前の停止は未検証。AC3全体と捕捉位置は引き続き未受入とする。

[試行別の版・証拠](../evidence/P04.md#dec-versions) ・ [次のWindows工程](../handoff/2026-11-03-windows-next-step.md#dec-handoff)
