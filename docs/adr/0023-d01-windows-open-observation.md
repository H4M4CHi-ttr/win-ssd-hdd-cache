# ADR-023　直接オープンの呼出し順をWindowsで観測する境界

2026-12-17　[#112](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/112) の独立実験案。比較の優先順は[ADR-022](0022-d01-direct-open-compatibility.md)に従う。製品の捕捉位置、署名方針、実行の承認は保留。

## 判断したいこと

同じ試験LUを指す親の通常名、親インターフェース、子区画インターフェースをRWで直接開くとき、対象に装着した候補へ届く前に、どのドライバーの呼出しがすでに始まっているか。後続の番号照会は成功ハンドルの識別に使い、CREATEと同じ経路を通るとは仮定しない。

[過去の25区間](../evidence/P04.md#dec-number-selection)は発行ハンドルを識別できない。元のGROWの代わりに派生WRITEを見た試行や、名前を一つだけ共有制限した試行の反復では解決しない。新たな拒否フィルターを上に足すと、調べたい経路自体が変わる。最初は元の機器別P04、同じ静的CRT版収集器と、独立したWindowsの[システムトレース](https://learn.microsoft.com/en-us/windows/win32/etw/configuring-and-starting-a-systemtraceprovider-session)を組み合わせる。P04は観測専用のままにする。

## 実装境界

| 場所 | 使用する仕組みと責任 |
| --- | --- |
| 隔離ゲスト内の発行側 | [C++20とx64 SDK](../../experiments/d01-direct-open/open-guest.cpp)でSetupAPI、構成マネージャー、ハンドル比較、同期照会、ETWの構造体を扱う。固定したラボの新規RAM LU専用。パス、IOCTL、対象番号、出力先を外から選ばせない。診断のために書込み用のハンドルは開くが、そのハンドルでデータを変更しない |
| 収集の連携 | [既存のBEGIN受領](../../experiments/stack-trace/probe/tools/BeginReceipt.cs)を使う.NET Frameworkの[中継](../../experiments/d01-direct-open/Bridge.cs)。Windows PowerShellのテキスト変換を避け、匿名パイプのバイト列として受け渡す。発行物、収集器、独立停止の各終了を別々に記録する |
| 保全後の変換 | [x64 SDK読取り器](../../experiments/d01-direct-open/export.cpp)は保全済みETLの読取りのみ。受け取ったイベントの有効範囲内で長さを検査してコピーする。カーネルアドレスを参照せず、同じ記録内でのみ比較する番号に置換する。番号の一致から生存期間を推定しない |
| 証拠の判定 | [既存のRust example](../../crates/cache-probe-core/examples/d01_layout.rs)が標準入力から固定長の記録を読み、P04の書庫監査、要求・完了、開始・終端、ドライバーの入れ子を照合する。純粋なホスト側にはWindows APIもunsafeも追加しない |

C++の使用は、この独立したユーザーモードのSDK境界とその対照に限定する。Windowsのハンドルは成功した作成ごとに一つの所有者を持つ。複製は別に閉じ、比較元を先に解放する。[PnP通知](https://learn.microsoft.com/en-us/windows/win32/api/cfgmgr32/nf-cfgmgr32-cm_register_notification)では変更を記録するだけで、通知だけを事前停止の証拠にしない。登録解除が終わるまで通知先を保持する。WindowsカーネルのIRQL、DMA、所有権にはこの実験から新しい保証を置かない。

## 判定を分ける理由

[DriverMajorFunctionCall](https://learn.microsoft.com/en-us/windows/win32/etw/drivermajorfunctioncall) の呼出先と、対応する[復帰](https://learn.microsoft.com/en-us/windows/win32/etw/drivermajorfunctionreturn)から、同じ発行スレッドでP04に入った時点に残っていた外側の呼出しを調べる。[完了処理](https://learn.microsoft.com/en-us/windows/win32/etw/drivercompleterequest)には要求が最初に処理された装置やその最終状態がない。[操作全体の終了](https://learn.microsoft.com/en-us/windows/win32/etw/fileio-opend)も個別層の返却値を与えない。

こうした標本から反証できるのは「この操作でP04の前に別の同期dispatchはなかった」という狭い仮説。`partmgr` の呼出しが開いたままなら、その手前にいたとは言えない。その層に権限を成立させる能力があったかは別の問題で、[実験契約](../contracts/d01-open-observation.md)の `BeforeCandidate` はまだ付けない。逆順の標本でも未観測の処理者や既存権限は残る。

必要な次の裏付けは、対象版・対象装置における元要求の受信、作用し得る箇所、そこからの引渡しまたは局所終端を、独立に同じ要求と結ぶ記録。Windowsの標準イベントにその情報がなければ、該当層の提供する受領記録か、同版の処理契約を要する。候補より下だけに観測点を増やしても、手前で終わる経路は分からない。対象限定でこの境界を証明できない間は有効化しない。

## 撤去と代替

[ラボ条件と停止条件](../../experiments/d01-direct-open/README.md)を満たす場合だけ、別承認で隔離ゲストに一時配置する。証拠は保護された専用領域に保全し、既存のチェックポイントへの復元で撤去する。動作中のホストや実媒体に同じ観測器を入れない。

対応できない親または子があれば、ディスクの上位だけに依存する案を進めず、同一の権限を与える別名と既存ハンドルをまとめて事前に制御できる別の入口を比較する。その保証と通常NTFS利用を両立できない場合は、[構成除外と固定区画提示](../contracts/io-coverage.md#d01-ingress-cut)の条件に戻る。データ移行、原本の作り直し、保守後のキャッシュ再利用は前提にしない。

<a id="dec18-live-kd"></a>
## 2026-12-18　#112　親1件を元のCREATEから追う案

**次はL1からL2へのライブKDを第一候補にする。** 実行許可や製品の捕捉位置の採択には進んでいない。従来の観測器は[発行元が取れなかった試行](../evidence/P04.md#dec-open-9da405ea)でだけ不足したわけではない。[完全な場合の判定](../../crates/cache-probe-core/examples/d01_open/mod.rs)でもnativeの要求順は `sequence_compatible_only` にとどまる。同じ収録の延長、親2名の再比較、[子の列挙](../evidence/P04.md#dec-topology-b8f6ea21)の反復はしない。

| 方法 | 実際に対応できるもの | 採否 |
| --- | --- | --- |
| L1からL2のライブ・カーネルデバッグ | 発行スレッドから同期呼出しを辿り、実体、スタック位置、入れ子、完了、成功後に保持したハンドルを同じ停止履歴で照合できる可能性がある | **条件付きで優先**。対象版のシンボルと処理境界を先に確認。停止による影響、非同期経路、見えない処理は残る |
| L2内の[ローカルKD](https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/performing-local-kernel-debugging)、ダンプ、標準ETW | その時点の状態、分離した時間標本、終端後の情報 | この問いに単独では不採用。ローカルKDには停止操作の制約があり、後から見えたオブジェクトだけで元の処理や最初の受信者を復元できない |
| FS側の観測専用ミニフィルターを追加 | 対象インスタンスが受けたpre/postとファイル実体の局所比較 | 代替。装着対象の独立証明が先。構成が変わるうえ、それより上の消費とデバイスの権限検査は別途必要。単なる親の名前一致を根拠にしない |
| ディスク下位／SRBの観測、一般的なハンドル通知 | 装置へ渡った要求の一部分 | この問いでは不採用。[Obの対象型](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/ns-wdm-_ob_operation_registration)に一般のFileハンドルはなく、ディスクより上で終わるCREATEは下位観測だけでは扱えない |

### 刺激を出す前の成立条件

- L0側にデバッガーを接続しない。将来別承認を求める対象は使い捨てL2のブート設定、L1内の専用管理者デバッガー、L2専用の[Hyper-V仮想COMとL1ローカルのパイプ](https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/attaching-to-a-virtual-machine--kernel-mode-)。第2世代ではCOMが既定で存在するとは限らない。補助VMのシリアル証拠経路から分離し、外部経路を設けない。保護設定の緩和を前提にしない。実際のCOM利用可否、ツール、L2の起動・復元は未確認。
- 既存の固定LU、OS除外、全クラス唯一性、同一ブート・装着世代、実効順、保持SYSと一度の実ロード、事前・事後の名前束縛を維持する。新たな拒否フィルターは足さない。発行側の計測は固定した親通常名の同期RW、共有R/W、OPEN_EXISTING、NO_BUFFERINGで1回。返却時の実付与値を読み、ハンドルを保持して受領確認後に閉じる。計測用の別名・子・複製・後続制御・データI/Oは0回。対象照合の読取りガードは別の既存オブジェクトとして識別する。
- 先に対象カーネル、実際のファイルシステム、FltMgr、ストレージ各層のイメージとシンボルを**同版で**対応付ける。PDBのGUID・Age、型と必要な関数の有無を検査する。[公開シンボル](https://learn.microsoft.com/en-us/windows-hardware/drivers/debugger/public-and-private-symbols)に全ての内部境界や引数があるとは仮定しない。固定P04は保持ハッシュと対応するmapを使用。デバッガーを既存の短い発行許可・ETW待ちに挿入しない。KD案ではP04の記録を開始せず、未開始時の分岐として直接追う。既存の収集中の経路との同一性は主張しない。
- 専用の親1件の発行元を待機させた状態で、対象PID/TIDから最初の呼出しまで、完了と成功後のハンドルまでの停止位置が選べるかを確認する。シンボル不足で最初の受信又は付与を識別できない場合、その問いのためのRW操作は見送る。セッション開始の成否だけでは実施しない。試験の期限はゲスト外のL1が監視し、フリーズ中も進む独立時計を使う。KDが停止したままなら元要求を再発行せず、記録をL1で閉じてL2を停止する。

### 1回の照合記録

同じブート、対象世代、発行プロセス・スレッド、操作通番に固定。停止地点ごとにL1側で順番を付ける。アドレスと完全なオブジェクト名は非公開、外へ出すのはその生存期間内だけ有効なラベル。実ポインターへの参照をユーザーモードやP04へ渡さない。

1. **発行。** 対象名の解決前後、要求アクセス、オプション、戻り値を書き込む場所を発行側から追う。別の呼出し、再解析、リトライ、関連しない内部オープンが混じれば独立に枝を分ける。実体を解決するためだけに[追加でオープンする処理](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/nf-wdm-iogetdeviceobjectpointer)はマウント状態を変え得るため入れない。
2. **最初の配送。** I/Oマネージャーから最初の配送まで連続して辿った元IRPを、生存中に [!irp](https://learn.microsoft.com/en-us/windows-hardware/drivers/debuggercmds/-irp) で識別。MajorFunction、各 [IO_STACK_LOCATION](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/ns-wdm-_io_stack_location) のFileObject、対象DEVICE_OBJECT、実際の呼出し先を記録する。存在する場合のOriginalFileObjectは補助値。最初にヒットしたアドレスだけでは先頭とは認定しない。
3. **FSと装置を別に辿る。** [!fileobj](https://learn.microsoft.com/en-us/windows-hardware/drivers/debuggercmds/-fileobj) で作成中の実体を、[!devstack](https://learn.microsoft.com/en-us/windows-hardware/drivers/debuggercmds/-devstack) で各対象の所属を確認する。FS側のデバイス、ボリュームとストレージ側の対象を別々に記録し、実際に遷移した呼出しのみを結ぶ。ミニフィルターのコールバックデータとIRPは別識別子。別IRPへの変換は元操作を保持して子を作った証拠と子の終端を要求する。FSだけで完了したという結論にも局所消費の積極的な記録が必要。
4. **許可判断。** [DesiredAccess](https://learn.microsoft.com/en-us/windows-hardware/drivers/kernel/irp-mj-create) は希望値。[ACCESS_STATE](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/ns-wdm-_access_state) が当該要求のものと確認できる間だけ、OriginalDesiredAccess、PreviouslyGrantedAccess、RemainingDesiredAccessの変化、その判断を返した処理と適用対象を記録する。[共有検査](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/nf-wdm-iocheckshareaccess)、デバイスのアクセス検査、ファイルシステムの可否、最終ハンドル付与を別々に判定する。権利の一部は配送前に成立し得る。既に許されたビットを見つけても、その場で誰が許したかまでは分からない。
5. **引渡しと終端。** 同じIRPの各層について渡す直前と次の受信、同期復帰またはpending、完了ルーチン、最終IoStatusと呼出し結果を記録する。同期完了時は復帰より先にIRPが解放され得るため、終了後にそのアドレスを読み直さない。別スレッドで完了しても同じ生存期間を追う。渡さなかったという結論には局所完了と未観測区間なしの両方を要する。
6. **実ハンドルへの結合。** 返却直後、閉鎖前に指定プロセスの [!handle](https://learn.microsoft.com/en-us/windows-hardware/drivers/debuggercmds/-handle) でFile型、オブジェクトとGrantedAccessを確認。生存中のCREATEのFILE_OBJECT、発行側のオブジェクト基本情報、実付与ビットを突き合わせる。値の再利用や作り直しを除外できなければ保留。実付与から権限決定の命令位置を逆算しない。

**判定を変える条件。** 元要求への一意な結合に成功し、権限や変更を先に成立させ得る処理が候補より先に実際に作用した場合、その作用を当該位置で事前に防ぐ仮説を外す。事前のアクセス検査だけで後段の局所拒否が無効とは判定しない。候補が先で引渡しと終端まで一致しても、本件の順序まで。拒否能力、既存ハンドル、複製、親の別名、子区画、ボリューム、別宛先、内部発行とSSDは独立して未確認。最初の処理・許可のいずれかだけが不明なら、その項目を保留し、他の積極的な観測は残す。

[親1件用の発行部と停止記録の照合](../evidence/2026-12-18-parent-create.md)をオフラインで準備した。収集を始める前のP04について、実下位への引渡しと対応する完了処理も照合する。実ブートでの初回配送と許可の判断、拒否能力は未確認。

**復旧。** L1側の記録と対象版情報のハッシュを先に保全し、所有するデバッグ接続だけを終了する。ゲスト停止・補助資源の撤去・既存の基準復元後、COMの接続先と起動設定を開始前と照合し、一時ドライバーと接続の残留を確認。停止・保全が不明なときは復元を保留する。本提案は設定変更やUACの許可を含まない。

### #116への適用範囲

[WDK側の入力範囲記録](../../experiments/stack-trace/host/dsm_range.c)は上記の観測経路とは別のコンパイル専用部品。製品やP04にはリンクしない。ディスク相対の単一試験プロファイルで、所有者が[公開のMETHOD_BUFFERED要求](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntddstor/ni-ntddstor-ioctl_storage_manage_data_set_attributes)と宣言範囲の寿命・安定性を保証した間に限り、独立した常駐領域へスカラー値を写す。PASSIVE_LEVEL以外では入力を読まない。IRPや入力への参照は返さず、出力と入力を重ねない。転送や完了は行わない。

Windowsの次の判断は、同一対象・同一要求寿命で、最初に検証した入力を保留中も所有し、引渡し先に渡る内容が一致するか。対象・世代と要求の同一性は範囲値の一致から導かない。再生不能な変更を転送試験で発行する前に、[破壊的DSMの取扱い](https://learn.microsoft.com/en-us/windows-hardware/drivers/storage/data-set-management-overview)と[既存の拒否条件](../contracts/io-coverage.md#d01-dsm-disposition)を満たす。未知・全域指定・未対応のODXをこの部品の判定で通さない。
