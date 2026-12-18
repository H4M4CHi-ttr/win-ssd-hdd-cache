# #112　親ディスクのCREATEを1件だけ照合する

[ADR-023](../adr/0023-d01-windows-open-observation.md#dec18-live-kd)に沿った実測前の準備。**実際の最初の受信者、権限決定、引渡し・終端、ハンドルの結合は4点とも未確認**。既存の `--direct-open` は従来どおり `sequence_compatible_only` にとどまる。同じ実測は反復していない。

## 実測前に絞れた範囲

保存済みの8イメージと公開PDBの照合を再利用し、カーネルとFltMgrについてローカルの同版ファイルだけでDbgHelpの型を辿った。以下の19経路は各階層で同名の子が1個で、子の型IDも得られた。架空のFILE_OBJECTメンバーは解決しなかった。公開シンボルで実引数、ブート中の実体、全分岐の可視性は保証されない。

| 対象 | 追加で辿れたメンバー |
|---|---|
| IO_STACK_LOCATION | Parameters.Create の SecurityContext・Options・ShareAccess、CompletionRoutine、Control |
| IRP | PendingReturned、Tail.Overlay の OriginalFileObject・CurrentStackLocation、IoStatus の Status・Information |
| DRIVER_OBJECT、VPB、FILE_OBJECT | MajorFunction、DeviceObject・RealDevice、ReadAccess・WriteAccess・Flags |
| FLT_IO_PARAMETER_BLOCK | Parameters.Create の SecurityContext・Options・ShareAccess |

公開名にはNtCreateFile、IopParseDevice、IofCallDriver、IofCompleteRequest、SeAccessCheck、IoCheckShareAccess、ObpCreateHandle、FltpCreate、NtfsFsdCreate、ClassCreateCloseがある。これを固定の呼出し順や全経路で必要な関数一覧とはしない。partmgrで同名のCREATE関数が見つからなくても、通過可否は未判定。

| 保存ファイル | SHA-256 |
|---|---|
| カーネルPDB | `2F2408D5C6B19264970814B2E9175AA2434CABD09ECBBF9B8D0C335E2B380E6A` |
| FltMgr PDB | `3A78ABBDC8F0F895542DCCCFE32CE6C4342A633861D677B90DCE492CD9C32D88` |
| P04のイメージ | `DE0BA42F280137617246DF813781D4EB038AD43A4BFB7B79C705BC2FF6713FD0` |
| 対応するmap | `30BE388506392B6BD7DB21F866E68A55F566B0A2FE950C1153FD88C270451ACE` |
| 追加の型名照合記録 | `21038573FEC81CAAD1650F1062FDB9C979C69DBEA36FDF7D57AD4BE1871931EB` |

**今回の具体的な識別点。** [P04の対象側の処理](../../experiments/stack-trace/probe/wdk/driver.c)と対応するmapから、BEGIN前で未収集中の成功候補は、下位のためにスタック位置をコピーし、`P04BeforeBeginCompletion` を設定して渡す。完了でカウントを戻し、通常の解放へ進む。P04DispatchControl、収集中のP04ObservedCompletion、解放だけのP04ReleaseCompletionは同じ入口・完了の組ではない。**P04が通ったとするなら、当該ブートでの下位装置、設置した完了処理、復帰側の実行も一致させる。** 保存版に対応するmapだけで次回ブートを同定しない。

## 入力の作り方と判定限界

- [1件用の発行部](../../experiments/d01-direct-open/parent-window.hpp)は既存の[名前解決・保持・付与照会](../../experiments/d01-direct-open/target.hpp)と同じ型に対してコンパイルできる。新しいライブ実行入口はない。通常名の同期RW、共有R/W、OPEN_EXISTING、NO_BUFFERINGを1回だけ用い、既存の照合用読取りハンドルとは別のオブジェクトであることと実付与の読書きビットを検査する。同じハンドルを独立確認の応答まで保持する。計測中の後続IOCTL、複製、他名、子、データ入出力は含めない。
- 実測には対象の固定ID、OS除外、全クラスの唯一性、先行・事後の同名束縛、ブートと装着世代、独立期限、既存のイメージ・実順・保全・復旧確認が別に必要。プロセス内の一度限りの印だけでは再起動をまたげない。実行権は外側で発行前に消費し、結果不明なら再送しない。C++のGateはその契約用の引数であり、現在は合成実装だけ。
- [Rustの読取り入口](../../crates/cache-probe-core/examples/d01_open/parent.rs)は `d01_layout --parent-create`。標準入力は160 Bの発行者記録と、直後にUTF-8の正規化済み停止記録1件。合計128 KiB以内。形式は[合成入力と不成立例](../../crates/cache-probe-core/examples/d01_open/parent_tests.rs)を参照。終了4は限定した照合結果、2は保留。実行許可を返さない。生のKDログを自動解析する機能は含まない。
- 受渡し前にL1で独立に封じた原記録、モジュールと関数・実装置の対応表、実際のハンドル表、ブートと世代、発行者記録、正規化結果を同じ原本目録に結び、全量のサイズとSHA-256を照合する。識別子の置換表は生存期間ごとに作り、メモリーアドレス、実ハンドル値、完全名、個体情報は非公開とする。変換の欠落や原本との矛盾を入力ファイル自身の申告だけで否定しない。

### 旧記録とは独立した照合規則

1. 発行側はリトルエンディアンの64ビット値20個。版、試行IDの2語、ブート、装着世代、対象、PID、TID、通番1、要求アクセス、共有、作成方法、フラグ、開始・復帰のQPC、ハンドル、付与値、保持時・応答・閉鎖のQPC。停止側の `scope` は試行IDから通番まで。異なる時計同士を減算しない。保持時刻は発行者側から受け取った値をそのまま照合する。
2. 停止側は独立に採取した `devices`（装置・対象・層・実配送先）、`p04`（対象側装置・配送先・実下位・未収集時の完了処理）、`sites`（判断箇所・検査種別・処理中の装置、配送前は0）を使う。各イベントは連番、実行スレッド、観測内容。1行を複数の未観測停止へ展開しない。発行の戻り先、作成中のFILE_OBJECT、元IRP、[ACCESS_STATE](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/ns-wdm-_access_state)は寿命が重なる時点で結ぶ。
3. `check` は判断を返した主体を識別できる場合だけ使う。希望、元から付与済み、今回実際に増えたビット、残りを区別する。共有検査だけで付与ビットは増えない。アクセス状態が見えなければ未知として残す。最終の付与値から決定者を逆算しない。調べたアクセス検査が先でも、後段で拒否できないとは断定しない。 既知のRW要求を一般アクセス又はWindows SDKの対応するファイルアクセス値に限る。要求外のビット、最終付与に含まれない追加、P04内部での権限成立を保留する。候補の出現がなければ先後は比較しない。
4. [受渡し](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/ns-wdm-_io_stack_location)は送信と実受信を同じCREATE、装置、スレッド、スタック位置、IRP、FILE_OBJECTで照合する。局所処理、各位置の[完了処理](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/nf-wdm-iosetcompletionroutine)の復帰、最終状態と各配送関数の復帰を区別する。コールバック0は存在しないことをその場で確認した位置だけ。同期完了後の関数復帰を記録するとき解放済みIRPを再参照しない。P04は直下の戻り値をそのまま返す。保留後に別スレッドが完了を始める形を含み、その後の巻戻し中に別スレッドへ移る場合は保留する。初版では[位置の再利用](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/wdm/nf-wdm-ioskipcurrentirpstacklocation)、別IRPへの変換、再解析、追加枝、未確認の完了、要求のやり直しは保留する。
5. 戻り先と返却ハンドルを照合し、閉鎖前の[実プロセスのFileハンドル](https://learn.microsoft.com/en-us/windows-hardware/drivers/debuggercmds/-handle)のオブジェクトと付与値、発行側の値、保持応答と閉鎖を照合する。連番は原本に存在した停止だけを検査できる。欠落、アドレスの再利用や別オープンを外側で排除できなければ採らない。

`from_manager` は要求元から最初の配送まで連続して追えた場合専用。元のCREATEが別の受け手で局所完了した積極的な記録も揃った場合だけ、候補を通らない今回の経路として扱う。先頭が見えない `prefix_unknown` では不出現は不明。候補が見えても観測順序まで。実効権限や変更の最初の作用と強制拒否の可否はどちらも未判定。既存ハンドル・別名・子・複製・別宛先・内部発行と通常NTFS互換性は個別に残す。

## 次の判断

| 候補 | 今の扱い | 判断を変える最小の事実 |
|---|---|---|
| A＋C＋D | 第一候補、未採択。機器別upperと独立の事前停止、機械的な除外を組み合わせる | 実際に作用する前に止められるか。別の処理者だけで当該CREATEが完了すれば、親のこの入口をAだけで制御する仮説を外す。Aを通る場合も、保留・drain・古いREAD返却禁止は別に必要 |
| 専用データディスクの単一区画に限定 | 同居区画への影響を減らす条件として有用。単独の解決策には採らない | OS・他用途・別名・既存の権限を機械的に識別し、全ディスクを対象にする別宛先も拘束できるか。区画数だけでは拘束できない |
| 原本を排他的に所有し固定区画のみを提示 | [オフライン化やボリュームロックだけの案](../contracts/io-coverage.md#d01-ingress-cut)は不採用。より強い排他機構は未実証 | 起動から撤去・異常終了まで原本への直接変更と二重公開を防ぐ独立機構が必要。既存区画表とNTFSを保持し、正常な撤去後には原本だけで再利用できること。単一区画限定を足しても所有権は生まれない |

別承認後も、L1側の独立時計・専用接続と対象L2の復元手段、現ブートの同版性、最初の受け手と許可判断を識別する見通し、ハンドルを閉じる前の独立確認が揃うまではRWを発行しない。今回はライブKD、VM操作、署名、ドライバー導入を行っていない。D01と後続ゲートの条件は維持する。
