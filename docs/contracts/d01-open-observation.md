# #112　ディスクと子区画の直接オープンを照合する実験契約

2026-12-18　[ADR-022](../adr/0022-d01-direct-open-compatibility.md) の開発方針に沿ったホスト対照と[隔離Windows用の観測候補](../adr/0023-d01-windows-open-observation.md)。P04の公開形式、装着先、製品のABI、受入条件を変更しない。[親2経路の発行](../evidence/P04.md#dec-open-9da405ea)と[子の列挙対照](../evidence/P04.md#dec-topology-b8f6ea21)を別起動で実施。子の直接オープンと最初の作用位置は未確認。追加実測には個別の承認が必要。

## 何を先に決めるか

[実際の区画拡張](../evidence/P04.md#dec-grow-41f18802)では元のGROWを確認できなかった。最初に知りたいのは、**変更に使える権限を成立させるCREATEなら、対象限定の候補を、作用する処理より先に通るか**。この仮説が崩れる経路が一つあれば、その権限を別の位置で制御するか、その構成を外す。先にレイアウトを変更する必要はない。

一件の成功から言えるのは、その時点・対象・別名・アクセス条件の経路だけ。読取りを残すには、そこで残る全ての変更能力について制御位置か到達不能の根拠が別に要る。直接オープンを全て止める案にも、開始前の既存権限の解消と通常動作の維持が要る。

## 最小の比較単位

1. **入口を固定する。** 同一起動・監視所有者・構成世代の原本候補とSSD候補を分け、親、対象オブジェクトの生存世代、[ディスク](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/guid-devinterface-disk)・[子区画](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/guid-devinterface-partition)・[ボリューム](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/guid-devinterface-volume)の実体を事前情報と結ぶ。OS・特殊用途・対象外を除外する。[デバイスパス](https://learn.microsoft.com/en-us/windows/win32/api/setupapi/nf-setupapi-setupdigetdeviceinterfacedetailw)は分解して識別子にしない。試験の前後と途中の構成変化を確認し、変化・空白なら失効。名前だけ同じ再作成も別物とする。
2. **一度に一つの要求を観測する。** まず固定した親の通常名、その実体のディスクインターフェース、子区画インターフェースを別区間にする。追加の有効な別名・子があれば適用範囲外と明示し、未検査のまま全体を許可しない。将来の隔離対照では、変更用に必要なRWでのオープンを最初の判別候補とする。オープン自体の副作用も監視する。成功した場合だけ同じハンドルに識別用の `IOCTL_STORAGE_GET_DEVICE_NUMBER` を最大1件、最後に閉じる。Rとアクセス指定0は、その開き方を残せるかが採否を変えるときだけ、各々を別の区間で確認する。RWの到達をRや0から推定しない。ディスク書込み・GROW・フォーマット・リセット・SMARTの設定は不要。
3. **識別用の出力を独立に照合する。** [番号照会](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntddstor/ni-ntddstor-ioctl_storage_get_device_number)は入力なし。[12 Bの出力](https://github.com/microsoft/win32metadata/blob/91b85c95305645db8495f88c016dde0a1f324aab/generation/WinSDK/RecompiledIdlHeaders/shared/ntddstor.h#L465-L485)の種別、ディスク番号、区画番号と実際の返却長を、当該ハンドル・要求・世代の事前対応と比較する。番号は[取り外しや再起動をまたぐ識別子にならない](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ns-winioctl-storage_device_number)。取得できない、別の子、短い、応答の混在なら対象の結合は保留。実際の処理位置が不明でも、発行結果そのものは残す。
4. **必要な場合だけ一要因を変える。** 初回から連続した履歴の途中で既に保持していたハンドルを使う対照、同じオブジェクトの複製を使い元を閉じる対照を区別する。これらは新規CREATEを数え直す試験ではない。既存の別名・保持・[オブジェクト再使用の反例](../evidence/P04.md#dec-create-provenance)は再利用する。通常マウントとファイル利用の正当な要求を識別できない構成は、ツール名で除外せず不適格とする。

**照会は通常版1種類に絞る。** [保存記録の再照合](../evidence/P04.md#dec-number-selection)で確認した32件は拡張版で、通常版とは制御番号も出力構造も異なる。通常版を選ぶのは、同じ起動・親子関係を別途照合するこの対照ではGUIDを追加取得する必要がなく、12 Bの識別結果で比較できるため。通常版が実際の親・子の両方で成功する保証はない。不達・拒否・返却長不明なら、その結果と対象の結合保留を残す。拡張版に自動で切り替えず、後続照会の処理位置からCREATEの処理位置を決めない。

## 記録の出所と照合

[既存25区間](../evidence/P04.md#dec-control-access)で書込みビットを含んだ5件の制御要求は、いずれもその収録中にCREATEがなかった。[P04のスナップショット](../../experiments/stack-trace/wdk/upper_snapshot.c)は個別の要求と完了を照合できるが、どのCREATEが後続の権限を渡したかは記録しない。収集器の制御デバイスの所有者は、試験ディスクを開いた所有者とは別。既存のETW時刻やパケットでこの不足は埋められない。

| 出所 | 必要な証拠 | 得られない場合 |
| --- | --- | --- |
| 発行側 | 別名の種類、事前に区別した対象、操作ごとに一意な呼出し、要求アクセス、共有、開き方・オプション、開始と最終結果。成功したハンドルの誕生・複製・各クローズ、照会の出力と実長 | 発行者の推定にプロセス名や時刻だけを使わない。原始のWin32エラーとネイティブ結果の対応が多対一なら、それを同一の終端と断定しない |
| 候補点 | 対象・世代を照合して、転送前のCREATEに再使用しない番号を予約する。受信、同じ要求での引渡しまたは明示的な方針による拒否、完了を記録する。後続制御も独立した要求番号で記録し、開いたオブジェクトの生存番号と結ぶ | 身元が欠けた対象、通常の局所エラー、下位からの拒否、未完了を方針による拒否に含めない。通常権限の照会が許されたことだけで別の制御の通過を認定しない |
| 独立した受け手と順序の根拠 | 同じ元要求を受けた位置と終端。候補より前の処理可能な受け手の有無を、受け手自身の記録と対象版の経路根拠で検査する。発行・候補・最初の受け手の識別を一対一に結び、同期完了でも下位呼出し前の引渡し記録を使う | 候補の自己申告、候補より下の派生WRITEだけ、最上位の一標本、受信0件だけでは不足。先行処理者を確認できなければ順序は未判定 |
| 生存期間と区間の終端 | 初回からの連続した対応、各記録元の開始・終端、件数、欠落、対象の前後照合。全ハンドルの解放、[CLEANUP](https://learn.microsoft.com/en-us/windows-hardware/drivers/kernel/irp-mj-cleanup)、[CLOSE](https://learn.microsoft.com/en-us/windows-hardware/drivers/kernel/irp-mj-close)、独立して残り得る処理の解消は別々に確認 | 不明は保護の根拠に使わない。失敗したCREATEも転送済みなら、派生処理が終わったかは別に確認する |

**実際の取得候補。** 発行側は呼出しごとに[スレッドのactivity ID](https://learn.microsoft.com/en-us/windows/win32/api/evntprov/nf-evntprov-eventactivityidcontrol)を設定・復元し、候補と受け手では[IRP側の値](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntddk/nf-ntddk-iogetactivityidirp)を別に照合する方法がある。[同じ値が複数の要求に伝播し得る](https://learn.microsoft.com/en-us/windows-hardware/drivers/wdf/using-activity-identifiers)。0、取得失敗、重複、親子の混同は結合に使えない。異なる発行をまとめたり、時刻差で欠落を補ったりしない。

成功した試験用ハンドルは、同じ依頼元の文脈で許可された範囲の[オブジェクト同一性確認](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/nf-wdm-obreferenceobjectbyhandle)を候補とする。試験者自身のハンドルの型と権限を確認し、ユーザー由来ならUserModeで照合する。生存中に同じオブジェクトの予約と結び、参照を速やかに解放する。失敗したオープンには成功ハンドルを用いた照合はできない。実機のアドレス、生のハンドル・経路、個体識別子を公開しない。観測ごとに再利用しない局所的な通し番号を使う。

[FileIo_Create](https://learn.microsoft.com/en-us/windows/win32/etw/fileio-create) と[OperationEnd](https://learn.microsoft.com/en-us/windows/win32/etw/fileio-opend) は照合の補助候補。全ての生ディスク宛て要求の収録、候補での判断、制御点間の伝達、ハンドルに付与された権限を保証しない。候補点の受信記録がないCREATEに、その点のアクセス観測値を補わない。発行側の指定、[候補が見るDesiredAccess](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/ns-wdm-_io_security_context)、成功後の個別の権限は別の値。[NtQueryObject](https://learn.microsoft.com/en-us/windows/win32/api/winternl/nf-winternl-ntqueryobject) の `GrantedAccess` は取得できた場合の補助記録で、変更・削除の可能性がある。取得不能を0にせず、付与後の照会を付与前の強制に使わない。[複製](https://learn.microsoft.com/en-us/windows/win32/api/handleapi/nf-handleapi-duplicatehandle)の[オブジェクト一致](https://learn.microsoft.com/en-us/windows/win32/api/handleapi/nf-handleapi-compareobjecthandles)から権限一致を推定しない。

カーネルからの要求も個別に扱う。例えば [IoGetDeviceObjectPointer](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/nf-wdm-iogetdeviceobjectpointer) は要求アクセスとマウント状態で到達するスタックが変わり得る。これをユーザーの直接オープンの実経路とみなさない。Windowsで同一要求と最初の作用を独立に結合できる記録元はまだ確定していない。現状のP04への製品機能追加や新規lower probeは前提にしない。

## Windowsの記録から判断できる範囲

[SDKの発行側と取得処理](../../experiments/d01-direct-open/README.md)と[既存書庫を読む判定器](../../crates/cache-probe-core/examples/d01_open/mod.rs)を接続した。[根拠と制約](../evidence/P04.md#dec-open-implementation)は保存済みETL、合成イベント、ユーザーモードの実動を区別する。初回は使い捨てRAM LUの1区画のみ。SSD、機種、プロセス名、ホストの管理権限から通過を推定しない。

| 取得できた記録 | 限定した判定 | 次に変わる判断 |
| --- | --- | --- |
| 同期呼出しの同じ区間で `partmgr` が未復帰のままP04のdispatchに入り、その内側で一つの直下呼出しとP04の追跡完了を識別 | その標本でP04が最初のdispatchだという仮説は不成立。復帰済みの先行呼出しを祖先に含めない | 同じ位置でGROWを繰り返さず、先行層が当該CREATEを処理・変換できる根拠を優先。仮に先に作用し得るなら、この位置だけで入口を守る案を外す |
| P04が観測上の最初で、内側に別の受け手の呼出しを確認 | 観測した入れ子の順序のみ成立。未観測の先行処理者や旧権限は残る | 実効配置を再現できる根拠と初回からの連続管理を確認する。制限の強さはまだ決めない |
| 観測したdispatchが1件で、その同じスレッドの呼出し内に完了処理の開始と復帰が収まる。P04標本なし | 観測範囲内の単独呼出し。局所終端、P04不通過とも判定不能 | 子だけで生じた場合は子の受信先と終端の確認に絞る。親の通過例で補わない |
| 別名なし、オープン失敗、ファイル側記録なし、番号違い、早期終了、欠落 | 個別の発行結果、成立済みの先行区間、帰属不能な標本を分ける。OSの拒否をP04の拒否としない | 対象または証拠を追加できる見込みがなければその構成を除外候補にする。媒体変更へ進まない |

[Microsoftの参照実装](https://github.com/microsoft/perfview/blob/60db56b23ebf8995fcd202012c5ff070f1fb52ef/src/TraceEvent/Parsers/KernelTraceEventParser.cs#L5830-L5836)はファイル作成の `IrpPtr` を `FLT_CALLBACK_DATA` と注記する。ドライバーの[要求識別フィールド](https://github.com/microsoft/perfview/blob/60db56b23ebf8995fcd202012c5ff070f1fb52ef/src/TraceEvent/Parsers/kerneltraceeventparser.mof#L1123-L1152)と数値が等しくても、発行・受信・処理の共通番号にはならない。片側の記録が使えないときは、同じ発行スレッドと操作区間に限った `window_only` を独立に残す。これだけで照合判定を格上げしない。

[第4試行の追加表示](../evidence/P04.md#dec-open-9da405ea)では、ドライバー側に発行PID・TIDがない標本を `unattributed_intervals` に分離した。開始マーカーのETW時刻より後、復帰マーカーの発行側採時より前の呼出しを数える。番号照会区間で呼出し・復帰・追跡完了がそろっても、復帰時刻の同値は順序不明、処理者への帰属は保留。CREATEのFileIo上の生存記録と混ぜない。ここに現れる順序だけでは上表の同期呼出しに関する反証は成立しない。

<a id="d01-topology-exclusion"></a>
### 有効化前の除外条件

[別起動のP04未配備対照](../evidence/P04.md#dec-topology-b8f6ea21)では、区画が実在しても現在のインターフェースの列挙が0件だった。[固定診断](../../experiments/d01-direct-open/README.md#separate-topology-check)の目的は、既存の比較方法で子の標本が得られるかを判別すること。**この構成では、列挙済みの子と親の完全一致名を前提にする方式は使えない。** 親子関係の条件を緩めても空の候補集合からは選べない。P04配備時の件数は未記録のまま残す。

| [保存記録の判定](../../crates/cache-probe-core/examples/d01_open/topology.rs) | 許される結論と処置 |
| --- | --- |
| `empty_present_set` | [現在の列挙集合](https://learn.microsoft.com/en-us/windows/win32/api/setupapi/nf-setupapi-setupdigetclassdevsw)が空。子の直接オープンを発行しない。区画を保護対象から消さない |
| `no_direct_match` | 集合はあるが、撤去・無効・同じノード・別の親などで直下を確認できない。装置番号や文字列で補わない |
| `direct_candidate_only` | 候補1件。実際に開く対象と権限、最初の受け手の実証が必要。この結果単独では発行不可 |
| `flt_name_only` | 親のDOS名の現在の参照先と[列挙された名前](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/fltuserstructures/ns-fltuserstructures-_filter_volume_standard_information)の比較だけ。今回は `no_exact_name`。完全一致0件と照会不能を分ける。名前が一致しても装着証明にならず、子の不足は補えない |

**次に必要な証拠。** 同一ブート・同一世代で、保護すべき親や子の入口を独立に識別し、変更可能な元要求を権限成立・変換より前の受信と終端に結ぶ。到達不能を根拠にするなら、対象構成でその経路を使えないことを独立に確認する。どちらも得られない入口が一つでも残れば有効化しない。[ボリュームの物理範囲](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntddvol/ns-ntddvol-_disk_extent)が区画と完全に一致しても、ボリューム宛てのCREATEは子区画の直接オープンを観測したことにならない。

先の `fltmgr` 入りの標本も発行元は未確定。[RAWの型](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/fltuserstructures/ne-fltuserstructures-_flt_filesystem_type)の存在、[NTFS専用実験](../../experiments/d01-ntfs-veto/D01Veto.c)の成功や前後の名前だけでは足りない。[ボリュームとストレージ装置の対応](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/fltkernel/nf-fltkernel-fltgetdiskdeviceobject)を裏付けても、実際の元CREATEの受信、既存の権限、別の宛先、[特定のインスタンスより下から始まる要求](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/fltkernel/nf-fltkernel-fltcreatefile)は個別に扱う。

**ここでの終了点。** 今回の構成で現行の子の選択方法を使えるかの判定は完了した。親の両名は発行側の成立に限る。`Crossed`、`BeforeCandidate`、`LocalRefusal` をWindowsで認定するには、独立した元要求・対象・受け手の終端と処理能力の根拠が別途要る。上位入口の拒否や保留の実証と、[#113の停止完了](io-coverage.md#d01-stop-model)も別の終了条件とする。

## ホストで検証する判定

[open_observation.rs](../../crates/cache-model/tests/replay_contract/d01_position/open_observation.rs) は、あらかじめ照合された入出力だけを扱う。Windowsの記録を取り込む実装ではない。順序付きの証明と、独立に採番した記録間の直前関係が必要。記録の物理的な並びや時計で整列させない。

| 結果 | 成立する範囲 |
| --- | --- |
| `Crossed(status)` | 発行、候補の受信、引渡し1回、受け手の受信・完了、候補と発行側の終端が一意に対応し、位置の裏付けも一致。下位の拒否もこの経路に含む |
| `LocalRefusal` | 当該方針の局所判断、引渡し0回、受け手0件、同じアクセス拒否の終端、独立した位置の裏付けが揃う。これは故障対照用の合成記録。実際のP04はこの拒否を実装しない |
| `BeforeCandidate(status)` | 先に処理し得る別の受け手を独立に確認。発行結果も保持する。後から候補を通っても手前を確保したとは扱わない。候補記録0件の場合も、当該受信から応答までの積極的な証拠が必要。媒体変更の発生は判定しない |
| `Unknown` | 別の対象・起動・世代、欠番、重複、矛盾、未封止、取得不能を含む。新規・複製ハンドルの対応が欠けた場合は別途、操作間の結合を保留する |

制御番号のみの照合では入力の同一性や内容を認定しない。生存期間の対照は成功したCREATE 1件、複製最大1件、後続制御1件と、規定の終端順だけを扱う。CREATEと照会から派生した処理には要求ごとの解消記録が必要で、照会の終端でCREATEの解消を代用しない。最後に照合する2件の解消記録の順序は問わない。両方が成功した場合は、対象と権限を照合できても、先行する処理者を確認した操作の反証は残す。ほかの正当な順序や結果もこの比較の外。アクセスビットが必要なユーザー制御と矛盾する権限の記録は結合しない。権限不明のまま結合できた番号上の要求権限が0の標本からも、権限上限や適合性を推定しない。識別用照会の合成入力は、区画を持つディスクで全体の番号を0、子を既知の正の番号とした限定例。

[compatibility.rs](../../crates/cache-model/tests/replay_contract/d01_position/compatibility.rs) は、必要な入口と強制条件を外部から完全に与えた場合に限り、[4案](../adr/0022-d01-direct-open-compatibility.md)を順に比較する。通常動作の維持を前提に、アクセスの二つのデータビットの全組合せと必須の開き方の全ての部分集合を別の許可表と照合する。オープン拒否時だけアクセス指定0へ戻る例では、残る権限と照会内容も調べる。NVMeの二つの初回入力は形式を区別するだけで、どちらも許可しない。有限の例から構成の完全性は得られない。

**3経路を取り違えないためのホスト対照。** あらかじめ固定した親通常名・親インターフェース・子インターフェースの組合せについて、件数だけを確認した旧対照は、同じ親を別の親名の代わりにもう一度渡しても方式候補を返した。現在は[各経路の識別](../../crates/cache-model/tests/replay_contract/d01_position/open_observation.rs)を照合してから、親2件の共通方針と子1件の方針を比較する。列の並びは問わず、起動・所有者・親・対象物・世代・入口・別名が揃った各1件を要求する。別起動の子、区画と同じ範囲のボリューム、別媒体、OS対象では補えない。合成入力に限る。現実に入口が3個だけという根拠や、各行の証明自体の真正性はこの対照から得られない。

## 実機選定への依存を分ける

| 実施場所 | 判断を変える最小の作業 | 打ち切る条件 |
| --- | --- | --- |
| 既存記録、必要なら選定後の読取り専用照会 | 同一起動のOS・対象・コントローラー・FW・ドライバー版、親子・別名、実効順序、特殊用途、SSD専有、セクターと範囲を照合。既存の構成情報を優先する。読取りもマウントや起動を誘発し得るため自動でツールを実行しない | OS対象、別経路の未解消、同一性不明、必要な位置を構成上確保できない場合、その組合せの実験を増やさない |
| 破棄可能な隔離Windows | 上記の経路と権限の対応、開始時の競合、マウント・通常ファイルI/O・回復、必要な診断・VSSの成否を対象別に比較。配置が成立した候補に限り、別の承認下で元の変更を最初の作用前に拒否して転送0回、継続を許すものでは保留中0回・解除後1回を検証 | 対象の取り違え、制御より先の作用、通常利用の破壊、対応不能な欠落で停止。証拠保全と撤去・基準復元を確認。変更試験を照会に混ぜない |
| 選定した物理機器でしか決まらない部分 | 仮想機器で代用できない実コントローラー、miniport、FW、機器固有の管理経路と障害・再認識の挙動。原本での診断用読取り、装置やアダプター内の処理をソースと実構成で確認する。実機固有の変更・障害試験は必要性を再判定し、専用の破棄可能機器と別承認が前提 | 制御不能な経路、実際の終端・所有権や通常動作を証明できない組合せは除外。利用中の原本で試さない |

[#115の評価候補](../handoff/2026-12-17-d01-device-pair.md)を1組指定した。到着後の個体・実構成・健康状態の確認と資格審査は保留。既存の使い捨てRAM LUによる呼出し順の観測は別に扱う。新規の構成変更、権限付与、署名・登録・ロード、有効化の承認は含まれない。
