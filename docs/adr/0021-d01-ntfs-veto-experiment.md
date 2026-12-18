# ADR-021: D01でNTFSのロック・マウント解除を転送前に拒否する限定実験

2026-12-13 JST。**届いたLOCKとDISMOUNTの個別拒否を確認。再フォーマット全体の阻止は保留。** [第1試行](../evidence/P04.md#dec-veto-first)は手動装着前に停止し、[第2試行](../evidence/P04.md#dec-veto-89f5cd2d)で各2件を確認した。 [D01](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/3) の反証用。製品の捕捉位置、実装言語、対応構成を採択しない。[ADR-004](0004-interception-boundary.md)、[ADR-007](0007-rust-kernel-boundary.md)、[ADR-013](0013-coherence-model.md)、[P04のADR-018](0018-capture-probe-language-boundary.md) と [G1](../validation.md) の条件を維持する。

## 判定する問い

[再フォーマット試行](../evidence/P04.md#dec-reformat-d7ef51b3)で区画先頭の変更を待つ方式は先行WRITEを見落とした。次に、元のNTFSインスタンスで `FSCTL_LOCK_VOLUME` と `FSCTL_DISMOUNT_VOLUME` を両方とも通さなければ、同じ再作成操作を最初の変更より前に拒否できるかを切り分ける。両制御が必ず発行されるとは仮定しない。

- [ロック成功](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_lock_volume)までに書き戻しが起こり得る。[通知](https://learn.microsoft.com/en-us/windows/win32/devio/device-events)にはマウント解除の前にロック通知が来る保証がない。ログや完了後の停止では転送を阻止できない。
- [Filter Managerのpre-operation](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/fltkernel/nc-fltkernel-pflt_pre_operation_callback) は到達した要求を一時的に制御する。同期拒否なら当該操作を下位へ渡さず完了できる。まず必要な経路を通るか検証する。無条件の待ち、実証にならない遅延、ユーザーモードとの同期は加えない。
- ETWの追加だけでは拒否後の再要求・別経路による進行を比較できない。disk lower、物理ディスク宛ての区画操作、adapter宛て要求は別の境界であり、この実験の採否を適用しない。

## 実験専用の境界

[専用ソース](../../experiments/d01-ntfs-veto/README.md)はP04と別の非製品ミニフィルター。制御に介入するため、P04の観測専用契約・受入・許諾を流用しない。C17はWDKが直接定義するコールバック、型付きFSCTL識別、対象照合、固定長イベントとFilter Managerの登録・解除に限定する。カーネル内でのキャッシュ、媒体操作、ワーカー、待機キュー、通信ポート、任意の要求を扱うコマンドは持たない。別ABIやRustでのWDK型の再定義を避ける。整合性と寿命の反例は既存のRustホストモデルで扱う。

- 隔離L2の新規RAM LUだけを使う。ドライバーは要求起動で自動装着を禁止し、確認済みNTFSへの手動装着を最大一つ許す。実行側は同一bootの一意な実ID、OS除外、単一区画、開いたハンドル、volume extent、GUID、NT名を照合する。OSディスク、実機ディスク、既存データや別ボリュームには装着しない。テスト用高度はこの非公開実験だけに用いる。[開発・テストの扱い](https://learn.microsoft.com/en-us/windows-hardware/drivers/ifs/minifilter-altitude-request)
- DriverEntryでバインド値を固定する。InstanceSetupは対象の同一性を再確認する。不一致・自動要求・二重装着では拒否。イベント欠落時も登録済みインスタンスの二つの制御を通さない。ロード中に対象を差し替えない。
- [有効なminorでの制御コード](https://learn.microsoft.com/en-us/windows-hardware/drivers/ifs/flt-parameters-for-irp-mj-file-system-control)だけを読み、対象二種は再要求を含め、その場でエラー・情報量0で完了する。ほかは転送し、通常のREAD/WRITEを登録しない。callback data、バッファ、コンテキスト、ポインターを持ち越さない。ETWは件数を制限し、欠落・重複・打切りを判定不能とする。解除時はFilter Managerの登録を解除した後にイベント登録を解く。
- 実行前に同じソースのホスト検証、実WDKでの未署名ビルド、INF・カタログ検証と独立レビューが必要。署名・一時trust・登録・ロード・手動装着・刺激・復元には、対象と回数を限定したラボ承認が必要。
- ロード証拠はWindows PowerShell 5.1の隔離ゲストで既存のC#補助処理に組み込む。[XML照合](../../experiments/d01-ntfs-veto/TrialImageRead.cs)は同じトレースを全件走査し、保持したSYSのパスと照合する。ゲストに新規の依存パッケージを持ち込まず、カーネル側の動作や時間制限も変えない。

## 終了条件

アプリの戻り、対応する個別拒否、最初の下位WRITEとの順序、前後のNTFS・区画識別、証拠保全・復旧を別々に判定する。拒否しても再作成が進めばこの二つの制御だけでは不足。拒否の前にWRITEがあれば窓内全WRITEの事前停止には遅い。エラーのみ、相関不明、後続の別経路、未分類の変更候補、境界や記録の欠落を成功にしない。

同期拒否が成立しても、非同期保留、旧結果の返却防止、物理leaseの終了、停止後の単一転送やcold再入場は未実証。[保留の契約](https://learn.microsoft.com/en-us/windows-hardware/drivers/ifs/pending-an-i-o-operation-in-a-preoperation-callback-routine)と取消・解除競合は別途審査する。D04・D05・D10・G1・W01を解禁しない。

## 限定結果の扱い

この実験で確認したのは、対象NTFSに到達した二つの制御を各回その場で拒否できること。最初の拒否の後にも別の制御と同じ二つの要求が届いた。操作の同一性をコードや時刻だけで決めず、各要求を一度だけ処理する。呼び出しの失敗、前後の標本一致、P04でのWRITE 0件から、すべての変更経路の遮断や拒否の因果は導けない。元の判定条件と、対象外を含む[構成別の停止条件](../contracts/io-coverage.md#d01-before-forward)を維持する。

## 補足　NTFS拡張の事前拒否を比較するホスト試験

既存のC17ホスト試験だけで、登録に用いたWDKの関数型とパラメーター共用体をそのまま使い、[拡張を明示的に拒否する場合](../evidence/P04.md#dec-extend-candidate)と既存の通過を比較した。コールバックの差し替えは模擬用のコピーに限る。装着、実際のファイルシステムへの到達、区画変更、原本の無変更を受入済みにしない。既存の実行物と承認範囲は維持する。

[ボリューム宛て制御のホスト対照](../evidence/P04.md#dec-volume-entrance)も、WDKのcallback関数型とFast I/O・IRPの共用体を直接比較する同じC17試験内に限る。実際の登録に新しいmajor functionを追加せず、物理ディスクや対象外のインスタンスにはこの判断を適用しない。

## 補足　ストレージ照会を省いたBypassIOのファイル照会

通常権限の[ホスト対照](../../experiments/d01-ntfs-veto/README.md#file-only-query)に限り、Windows SDKの `FS_BPIO_INPUT` と `FS_BPIO_OUTPUT` のレイアウトをC17で検査し、専用の新規NTFSファイルに対して `FS_BPIO_OP_QUERY` を1回だけ指定する。`FSBPIO_INFL_SKIP_STORAGE_STACK_QUERY` を必須にし、任意パス、任意の操作番号、ENABLE、ストレージへの直接照会は受け付けない。子プロセスの同期呼出し中だけバッファを保持する。返却長と操作別ステータスを呼出し結果から分離し、診断文字列を公開しない。既存のカーネル実験と製品の契約は変更しない。

## 補足　Windowsで未完了と完了を区別する対照

ドライバーから独立した[ユーザーモードの対照](../../experiments/d01-ntfs-veto/README.md#pending-host)を使う。実NTFS上で保留されたバイト範囲ロックと、独立した二つの変更通知を結び、取消要求やイベントのシグナルだけでは後続処理に進まないことを検査する。C17の使用はWindows SDKが定義するHANDLE、OVERLAPPED、完了ポートと通知構造体を同じ翻訳単位で扱う境界に限定する。純粋なRustモデル、製品、カーネルには組み込まない。

各要求は専用のOVERLAPPED、イベントと静的バッファを子プロセスの終了まで保持する。単一の呼出しスレッドが完了キーとポインターを照合し、一度だけ回収する。取消要求は所有権を移さない。子自身が異常を検出した場合は追加の照会を発行せず、未完了の取消を要求して終了する。親の20秒制限発動時は子を終了し、明示的な取消要求や正常終了を保証しない。異常終了や時間超過をdrain完了に数えない。対象は通常権限で新規作成する専用空ファイルと一時ディレクトリだけ。ボリュームのロック・フォーマット、既存データへのアクセス、ドライバー操作は行わない。

## 別候補　未完了の通知と読み取り専用照会を同じインスタンスで照合する

**[第3試行で照会1件の保留と継続](../evidence/P04.md#dec-hold-eb2e6753)、[第4試行でキュー内の取消を確認](../evidence/P04.md#dec-cancel-9cef6af8)。** 同期拒否を実証した版は固定する。別の検証用差分では、既に到着した制御要求を転送前に保持できるかを調べた。対象は新規RAM LU上の手動装着先だけ。カーネル内のC17はWDKが定義するコールバック、取消安全キュー、タイマー、完了責任と固定長の記録に限定する。実験の外部から任意の要求を注入する入口は設けない。

- 同じ試験プロセス、試行識別値から決まる二つの長さ、実インスタンス、一度限りの処理状態で組を限定する。先にファイル名の変更通知を1件出し、次の `FSCTL_GET_NTFS_VOLUME_DATA` 1件を[取消安全キュー](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/fltkernel/nf-fltkernel-fltcbdqinitialize)に入れる。第3試行では保留の確認後に監視だけを取り消した。第4試行では照会を先に取り消し、その終端を受け取ってから監視を取り消した。ボリュームのロック・解除や再フォーマットは発行しない。
- 監視の[完了コールバック](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/fltkernel/nc-fltkernel-pflt_post_operation_callback)で、解除用のコピーを除き、取消完了かつ情報量0を確認してから処理を進める。決定と挿入は同じロックで直列化する。PASSIVE_LEVELの作業項目が、未取消の照会を取得し、解除開始前かつ転送権の確定が1秒未満の場合に限って[処理を一度だけ再開](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/fltkernel/nf-fltkernel-fltcompletependedpreoperation)する。タイマー起動や完了の時刻は保証しない。
- 取消・解除・期限と作業項目の間で、取り出した主体だけが完了を担当する。spinlock中に待機や完了を行わない。解除時は挿入を閉じ、タイマーと進行中の取り出しの終了を待ち、残件を局所失敗にする。未確認のI/Oが残れば追加照会を行わず、保全・復旧に移る。
- 継続の判定には、挿入、通知の取消完了、唯一の取り出し、転送判断、同じ照会への完了コールバック、両方のアプリ終端、NTFS識別と前後の記録、復旧確認が必要。通知の完了コールバックとアプリでの受領は別の時点。実際の変更要求、SSDの物理I/O終了、製品の停止障壁には外挿しない。
- キュー内取消の判定には、キュー挿入後、作業項目による取得・転送・照会の完了コールバックが全区間で0件であること、局所完了の判断が取消状態・0バイトで1件あること、照会に対応する取消終端を監視の取消要求より先に受け取ることを要する。期限切れや作業項目取得後の失敗を含めない。両試行ともアプリの結果だけで完了主体を推定しない。

## #113 の補足　発行元が参照を手放す時点

[Windows SDK の独立対照](../../experiments/d01-ntfs-veto/source_owner.c)では、同一プロセス内のローカルパイプで補充元の保留READだけを置き換え、完了ポートからの回収と発行スレッドによる最後の参照の返還を別々に確認する。OSの `OVERLAPPED` と完了キー、発行スレッドを直接扱う部分を既存の C17 対照と同じ境界に置く。権限・順序は[既存のホストモデル](../../crates/cache-model/tests/replay_contract/d01_stop/README.md)に照合する。

対象はプロセスが自分専用に確保したパイプ1組と静的な領域1組に限る。新規予約を止め、呼出しを見送った確認または対応する完了通知を待ち、その発行者の参照も消えるまで領域を再利用しない。送信側の最終判断と停止はこの対照に限り同じロックで直列化する。下位との再入・同期完了もあるカーネルで同じロックを保持したまま転送する方式は提案しない。試験の失敗・期限超過は回収成功にしない。保留変更と後続FLUSHは合成で、実ストレージ、SSDの物理的な使用権、D04の受入は対象外。

### #113　取消しに間に合わなかった完了

[遅い取消しの対照](../../experiments/d01-ntfs-veto/source_owner.c)は同じ非永続パイプの1件だけを使う。イベントの下位ビットを設定せず、IOCP通知を抑制しない。発行スレッドに最後の参照を残し、データ供給後に別途保持したイベントのシグナルを待つ。取消し対象が見つからなくても、同じキーとOVERLAPPEDの終端を確認し、発行元の参照が消えるまでバッファを解放しない。管理権限喪失は模擬条件。変更を再許可せず、後続FLUSHも進めない。実際の管理サービス終了やディスクの完了を示す実験ではない。

## #114 の補足　NTFS拡張の独立した拒否候補

既定版の記録は ID 3・版1、保留版は ID 3・版2のまま維持する。`D01_LAB_EXTEND` を明示した未署名の試験ビルドだけで、手動装着済みの同じ単一対象で `FSCTL_EXTEND_VOLUME` を同期拒否する。両方の[制御用のminor](https://learn.microsoft.com/en-us/windows-hardware/drivers/ifs/flt-parameters-for-irp-mj-file-system-control)でコードと宣言長だけを読む。入力長、読めない入力、ログの失敗にかかわらず拒否し、マウント・検査では制御用の共用体を読まない。コールバックは既存の常駐コードと同じ寿命・IRQL制約に従い、バッファの保持、ポインター出力、保留、再送を行わない。

この候補の専用事象は ID 4・版1・32バイト。最後の4バイトは拒否した拡張の入力宣言長、それ以外は0。権限、内容や有効性の記録には使えない。実行には別途、実対象を照合した隔離ゲストでの承認を要する。P04、既存の署名済み試行、その判定は変更しない。

### 2026-12-18　上下2枚の拡張対照案（未実測）

[比較手順](../../experiments/d01-ntfs-veto/README.md#registered-extend)では、既存の単独拒否版に独立した下位受領を追加する。制限は**サービスごとに当該試験NTFSだけに手動装着1件**、この対照だけ同時2サービスが必要。追加の署名・登録・装着は別承認とする。[内部試験用の高度](https://learn.microsoft.com/en-us/windows-hardware/drivers/ifs/minifilter-altitude-request)は製品用に割り当てられた値ではない。自動装着・全ディスク登録は行わない。

- 各試行の上はD01Veto（226487.931）1個。非保護時は `D01_LAB_EXTEND + D01_LAB_PASS` のID6。保護時は従来の `D01_LAB_EXTEND` のID4を維持。下は両方でD01Witness（226487.930）、`D01_LAB_EXTEND + D01_LAB_WITNESS` のID5。下は独立したイメージ、登録、Provider GUID、連番と損失情報を持つ。同じ収録基盤や共通ソースに由来する共通故障は残る。
- ID5・6は拒否や保留をせず、LOCK・DISMOUNTも通す。EXTENDの宣言長と通過方針を記録する。常駐pre-op中に入力を参照せず、記録不能は欠落として保留。ID4、既定、保留版とP04の形式を変更しない。下位受領は当該pre-opまでの観測に限定し、NTFSでの終端と区別する。
- 発行側はゲスト専用.NET Framework x64の[同期呼出し](../../experiments/d01-ntfs-veto/ExtendWindow.cs)。対象名と実際の単一extentを照合し、専用インスタンスが保持する同期SafeFileHandleと呼出し中だけ有効な配列を使う。呼出し引数に制御番号や任意の変更範囲を取らない。周辺の独立監視が停止するまでプロセスを再使用しない。[インスタンス列挙](../../experiments/d01-ntfs-veto/ExtendInstances.cs)はFltLibの検索ハンドルを呼出し側で解放し、返却されたバッファ内に収まる名前だけをコピーする。前後の一致だけでは途中の入れ替わりを排除できない。
- アプリ、上下の収録、ディスク上位の履歴、対象側の状態とwire、復旧は独立に採点する。比較元が失敗した場合、保護側の「下位0」を認定しない。元要求と同じデバイス世代・ブートでの観測、非保護時の正常到達と実拡張、実効順と連続性が必要である。
