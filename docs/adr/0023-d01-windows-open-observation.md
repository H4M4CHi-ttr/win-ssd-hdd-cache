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
