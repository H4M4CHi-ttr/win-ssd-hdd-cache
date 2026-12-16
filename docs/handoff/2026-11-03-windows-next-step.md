# Windows工程の引き継ぎとD01の残件

12月の隔離ラボで得た証拠と、11月の手順の履歴を分けて記載する。製品ドライバーは未実装。本文は機器へのアクセスや管理者操作を許可するものではない。

<a id="dec-handoff"></a>
## 2026-12-16 引き継ぎ

[物理ディスクの共有制限](../evidence/P04.md#dec-share-open)は通常入口 `CF124A2A`、L0 `00629689`、L1 `5DCA95F2` で1回発行済み。新規RAWの同一名で6回開き、共有を許す対照は共存。読取り共有だけにすると、読書き側とどちらを先にしても後続が共有違反32。GROW、P04の配備、データへの読み書きは実施していない。通常UAC 1回、L1起動0回。復元前に1件、L0で4件を照合し、撤去・復元・残留なし、L2停止・L1稼働を確認。台帳を再使用しない。

[全区間の制御要求](../evidence/P04.md#dec-control-access)はWindowsとDebianで同じ25区間を照合した。GROWを発行した区間で上位に届いた制御番号は全て書込みビットなし。共有制限が作用したのは確認した名前と条件に限る。[共有解除の順序を変えた対照](../evidence/P04.md#dec-share-release)では、読書き用に開けた後も別のバイト範囲ロックが未完了だった。[1 MiB READの別対照](../evidence/P04.md#dec-read-at-release)でも、別ファイルのREADはオープン後に未完了。同じファイルでの重なりは保留。共有違反を、管理操作自体への介入、既存要求の終了、保持元の終了時にも停止を強制できる根拠に使わない。

配置判定と通常のページング観測は別条件。最上位を要求する版は既知のpartmgr先頭構成では収録を拒否する。[明示flushなしの保持試行](../evidence/P04.md#dec-hold1)は通常入口 `2F6D841E`、L0 `E55B388A`、L1 `8B2427C9` で1回発行済み。共有ビューの4 KiB変更1回と読戻しは成立した。全3 WRITEは終了マーカー後で対象と重ならず、単一WRITEへの帰属は保留。解除と読戻しは収録外だった。通常UAC 1回、L1起動0回、復元前34件・L0で39件を照合し、復元・撤去・残留0件、L2停止・L1稼働を確認。入口を再使用しない。

[解除・非バッファード読戻しを収録内に移した別試行](../evidence/P04.md#dec-tail1)は通常入口 `AFBF2842`、L0 `9EC54829`、L1 `3CF0644D` で1回発行済み。前ガードREAD 6 → 対象WRITE 7 → 同範囲のREAD 8 → 後ガードREAD 9は各4 KiB成功。生QPCでWRITEの転送前イベントはアプリの対象読戻し開始から21.2 µs後。変換UTCによる固定判定は保留のままとし、読戻しが書戻しを起こしたとは断定しない。復元前34件・L0で39件を照合し、撤去・復元・残留なし、L2停止・L1稼働。2試行とも台帳を維持し再発行しない。

**[マウント済みNTFSでの別名比較](../evidence/P04.md#dec-share-ntfs)は1回発行済み。** `share-ntfs1`（通常入口 `3C417AA6`、L0 `3281F327`、L1 `86FBB46E`）では、新規64 MiB RAM LUにMBR、単一区画、NTFSを作成した。読取り共有だけで通常名を保持すると、別プロセスは同名での読書き用オープンを拒否されたが、同じLUのディスクインターフェース名では開けた。ディスクのオープン6回中5回成功。単一名の保持による一律拒否案は採らない。

固定判定は保留。保持側の事後再照合と最終対象確認の前に停止し、試験ファイルの作成・WRITE・flush・READ、逆順比較、GROW、P04配備はいずれも0回。通常UAC 1回、L1起動0回。復元前の1件とL0での4件を照合し、撤去、基準復元、残留なし、L2停止、L1稼働を確認した。発行台帳 `609904A3` は再使用しない。

次は、両方の名前や既存ハンドルからの変更を、管理要求の処理前に止められる位置または構成の除外条件を決める。共有制限が両名で成立する前提でファイル操作を続行しない。

[隣接ガードを含む補充の再生](../evidence/P04.md#dec-guard-lines)では、今回の配置で64 KiBラインに両ガードと対象が入り、変更前の補充を公開できなかった。実測したのは対象の要求と完了で、キャッシュ動作は再生モデルのみ。

[保存23区間の最大滞留](../evidence/P04.md#dec-fifo-pressure)は110/256レコード、同時追跡は2/64件。容量を増やして同じ位置で区画拡張を再試行しない。[通常WRITE以外の要求ID](../evidence/P04.md#dec-other-ids)も全区間で照合する。上位の記録形式をそのまま流用した場合、[下位の異なる内部要求を区別できない](../evidence/P04.md#dec-srb-shapes)。実際のSRB形式と挿入位置は未確認。

実行前に現行のL1の状態を確認する。停止中なら起動時の空きRAM 22 GiB、稼働中なら既割当を重ねて要求しない。Cドライブの空きは100 GiBと停止余力を維持する。既存の基準と保持中の証拠は継続計上する。管理者権限が必要な確認は通常のUACを受けられる時に行う。受信結果や台帳が不明な操作を再発行しない。

[配置確認用の未署名版](../evidence/P04.md#dec-top-sample)は、BEGINの照会時にP04以外が最上位なら収録を開始しない。実効順序の照合と併用する。登録順を変える機能はなく、照会後の順序も保証しない。この配置確認版での装着・GROW試行は行っていない。

**観測開始の反例を追加。** [開始直前のWRITE](../evidence/P04.md#dec-begin-gap)を追跡対象外と決めた後、実際の下位呼出しだけが開始・終了マーカー間に入る模擬例では、WRITEなしと同じ全816バイトが返った。既存の陽性記録を取り直さない。下位の不出現や無変更を根拠にするときは独立記録の範囲を確認する。先行分が残る間はBEGINを拒否する[ローカルの未署名版](../evidence/P04.md#dec-admission-candidate)と、[開始応答を待つ受信側](../evidence/P04.md#dec-pipe-receipt)を用意した。旧版は変更せず、上記の保持試行ではこの開始条件を用いた。

[基本パッケージの照合](../evidence/P04.md#dec-base-level)と[InfVerifの対照](../evidence/P04.md#dec-inf-position-check)から、現行INFに未定義のFilterLevel名を足す案を除外した。[同一起動の登録値とスタック](../evidence/P04.md#dec-class-vs-stack)も一致するとは限らない。次の配置試験には、機器限定を保ったまま変換前に届く別の登録根拠が要る。保存26件と同版の導入媒体を調べた。保持試行のゲストで、公開されたdisk.infのハッシュが同版の導入媒体と一致した。

後続FLUSHの2スレッド版では、先着側の待機失敗後に遅着側が発行できる問題を修正した。[修正版での発行権の競合](../evidence/P04.md#dec-flush-host)は通常の一時ファイルで確認。待ち切れ後の遅着は実スレッドと模擬FLUSHで両順序とも発行0回。D01の回帰検査にはPowerShellの装着順、Pythonの合成台帳、Cの発行権検査を加えた。GitHub上の実行は別確認。

追補。既存のラボ入口をそのまま別の装着順の判定に流用しない。先頭ドライバーがラベル行にあるため、旧処理はP04が先頭の合成例を見落とした。[装着順の照合](../evidence/P04.md#dec-stack-reader)で保存26件はすべてpartmgr先頭。P04先頭は合成対照のみ。[指定したModels IDの照合](../../experiments/stack-trace/probe/README.md#check-a-specific-lab-models-id)は別IDが一意でも当該IDの衝突を保留する。新しい照会モードの実機実行は未実施。

[先行WRITEと後続FLUSHの一時ファイル試験](../evidence/P04.md#dec-flush-host)で変更の適用・撤回の両方を確認した。試験の呼出し元が順序を管理した。実デバイス側の同期回数や別発行元の強制は未確認。ホストのCI差分は合成記録とモックだけを追加し、ラボ入口は起動しない。

実機で有効化できる組合せは引き続き0組。対象実構成の資格は保留し、D01全体と後続ゲートを維持する。保留ゼロ化系の第8試行までの累積枠は8/8。保持試行に先立つオフライン作業は通常権限の一時ファイル、既存原本の解析、ホスト模擬とRust再生。UAC・VM操作・署名・登録・ロード・試験LUへの追加要求は0回。

| 判断 | 根拠と次の境界 |
| --- | --- |
| 同一の要求列から発行元を推定して失効を省かない | [共有マッピングとraw volume](../evidence/P04.md#dec-native-equivalence)の全8レコードが一致し、読戻し値が異なった。操作固有の停止には識別可能な上位の根拠が要る。 |
| 固定IDが一致しても旧対象の資格や内容を引き継がない | [同一IDを使った8試行と装着の模擬](../evidence/P04.md#dec-selector-lifetime)を参照。必要なのは採用構成での再検証と対象外への影響の確認。 |
| BypassIOの互換フラグとODXのActionだけでは経路や範囲を確定しない | [ファイル限定QUERY](../evidence/P04.md#dec-bypass-file-query)と[DSM v2模擬](../evidence/P04.md#dec-odx-host)で確認。対応機器での実経路は未確認。現行治具で成功例を反復しない。 |
| 内側マーカーや同期で保護を打ち切らない | [修正版TRIMの後続WRITE](../evidence/P04.md#dec-unmap-tail)は既存の上位記録と論理iSCSIで照合した。区画拡張と再フォーマットはパケットカウンターだけであり、同じ照合には使えない。 |
| 取消・終端・新規発行禁止と後続FLUSHの受付を分ける | [遅延成功と旧補充元](../evidence/P04.md#dec-cancel-and-restart)、[依存するFLUSH](../evidence/P04.md#dec-flush-order)を参照。外部に保留した先行変更を同期対象に含めること、再入場前に旧発行元を閉じることの製品経路での強制は未実証。 |

次の捕捉位置判断には、対象限定のまま変更の処理・変換より前に到達できる根拠が必要。既存の `partmgr → P04 → disk` と同じ位置でGROWを繰り返しても解決しない。管理要求が捕捉位置を通らない場合に、別経路で事前停止・拒否を強制できなければその構成を除外する。[対応表](../contracts/io-coverage.md#d01-before-forward)を維持する。

## 2026-12-15 の記録

[第8試行35044A67](../evidence/P04.md#dec-retire-35044a67)で先行1 MiB READの全量成功を確認し、成功返却を抑止してから保留中の4 KiBゼロ化を1回継続した。アプリのREAD終端は995・0 B。対象WRITEはID 4の1件で、読戻しと両ガードも一致。累積8/8を消費。通常UAC 1回、L1起動0回。復元前40件、L0で47件を照合し、撤去・基準復元・残留確認を完了。L2停止・L1稼働。

[第7試行324C5937](../evidence/P04.md#dec-held-zero-324c5937)で、非スパースファイルの4 KiBゼロ化要求の転送前保留・継続と対象WRITE 1件への限定帰属が成立。収録中にハンドルを準備してから開始READを実行し、照会2件は開始前に記録した。全3 WRITEのうち対象と重なるのは要求ID 3のみ。4,096バイト成功完了とゼロ読戻し、両ガードを確認。通算7/7、通常UAC 1回、L1起動0回。復元前保全40件、L0照合47件。撤去・復元・残留確認を終え、L2停止・L1稼働。

同じ成功ケースは反復しない。[通常権限のNTFS対照](../evidence/P04.md#dec-inflight-host)では、停止後も未完了のREADを確認し、返却禁止の判断と終端回収を両順序で検証した。どちらか一つを省くと書込みへ早期に進むことを負例で確認済み。[実READと模擬キューの結合](../evidence/P04.md#dec-read-join)も両順序で成立。第8試行で確認したのはNTFS READ 1件の完了と成功返却抑止まで。次の判断は、製品側で旧データを呼出元に公開せず、未完了の全childが終端するまで再利用を防げるか。通知の取消だけを許可条件にしない。物理leaseの終了は別判定。製品キャッシュは有効化しない。

[第6試行0D725A40](../evidence/P04.md#dec-held-zero-0d725a40)は個別承認による追加1回を使用し、累積6/6で終了。実際の変更要求の保留・継続は限定成立。指定範囲と一致する成功WRITEは1件。タグ照会前の追加制御2件により単一WRITEへの帰属は保留。通常UAC 1回、L1起動0回。復元前保全40件、L0照合47件。撤去・基準復元・残留0件、L2停止・L1稼働を確認した。

第6試行の帰属保留を維持する。先行通知の終了はSSDの物理I/O終了を意味しない。D01と後続ゲートは未受入。

## 2026-12-14 の記録

[第5試行6908B800](../evidence/P04.md#dec-held-zero-6908b800)は**署名前に停止し、通算5/5試行を消費済み**。通常UACは1回、稼働中のL1を再利用。新規64 MiB RAM LU 1台の一致、OS除外と切断を確認した。L0は更新したパッケージ目録を使い、L1は前回のハッシュを要求した。署名・登録・ロード・収録・初期フォーマット・ゼロ化は各0回。診断など4件を回収し、一時資源撤去、既存基準への復元、残留0件、L2停止・L1稼働を確認した。プロセスの終了コード0は試験合格を意味しない。

この時点では後継の0D725A40をオフラインで確認済み。実際の受信目録の照合結果は上記の第6試行を参照。

[8ケースの保存済みP04記録と既存モデルの照合](../evidence/P04.md#dec-late-writes)で、マーカー区間やファイルの対象範囲だけで失効対象を選べないことを確認した。実際の発行元と製品での転送前失効は未確認。実測した範囲とモデルに追加した競合を区別する。D01と後続ゲートは未受入。

[9CEF6AF8のキュー内取消](../evidence/P04.md#dec-cancel-9cef6af8)は限定成立。第4試行終了時点で通算4/5。通常UACと停止中のL1起動は各1回。照会の局所取消1件とその終端を照合した後で、先行通知を取り消した。作業項目の取得、下位転送、照会の完了コールバックは全区間で0件。復元前保全40件、L0照合47件。試験資源を撤去し、基準復元、残留0件、L2停止・L1稼働を確認した。

## 2026-12-13 の記録

[EB2E6753の照会保留](../evidence/P04.md#dec-hold-eb2e6753)は限定成立。**当時は通算3/5試行を消費済み。** 通常UAC 1回、稼働中のL1を再利用。先行通知の取消完了後に、試験フィルターが保留したNTFS情報照会を一度だけ下位処理に戻し、正常完了と128バイトを照合した。P04は両端のマーカーREAD 2組だけを記録。復元前保全40件、L0照合47件、残留0件、L2停止・L1稼働を確認。再フォーマットは行っていない。

この時点では先行通知だけを取り消した。キュー内の照会自体の取消は上記の第4試行で確認した。

[NTFS再フォーマットD7EF51B3](../evidence/P04.md#dec-reformat-d7ef51b3)は上限5試行のうち1回を使用。準備1回、計測1回が成功し、区画を保ったままNTFS識別情報が変化した。固定判定は同一RAM LUNのLBA 0への512 B WRITEで保留。全441対の独立照合で、区画先頭への最初のWRITEまでに19件のWRITEが完了していた。境界へのWRITEだけを待つ停止案は退けた。同じ試行を反復せず、[変更前の停止が可能な位置と残件](../contracts/io-coverage.md)を判断する。

通常UAC 1回、L1起動0回。復元前にL1で31件を保全し、復元後にL0で36件を照合。補助VM、試験NIC、Privateスイッチを撤去し、残留0件、L2停止・L1稼働を確認した。[現行のiSCSI構成](../contracts/io-coverage.md#d01-bypass-scope)でBypassIOの肯定例は得られない。ほかの試験に残枠を使わない。

[転送前の保留位置](../contracts/io-coverage.md#d01-before-forward)を経路別に整理した。区画拡張は元のディスク制御を処理する層より上、NTFSのロック・マウント解除はファイルシステムのpre-operationで個別拒否を確認した。以前のraw試行2件はロック後に収録を開始しており、事前停止を実証しない。[要求217の範囲照合](../evidence/P04.md#dec-reformat-lines)は完了。製品キャッシュの実行は未承認。

[転送前拒否試験の第1試行](../evidence/P04.md#dec-veto-first)では、2個のCAT署名と両ドライバーのロード、P04の上位装着、初回NTFS作成を確認。D01Vetoは手動装着前の時間判定で停止し、装着・計測用再フォーマットとも0回。復元前保全33件、L0照合40件、復旧後残留0件、L2停止・L1稼働。旧台帳を保全した。

[転送前拒否の第2試行89F5CD2D](../evidence/P04.md#dec-veto-89f5cd2d)で、同じP04とD01Vetoを使用。手動装着1回、計測用再フォーマット1回。呼び出し中にLOCKとDISMOUNTを各2件、転送前に拒否した。APIは43006で失敗し、前後の標本は一致した。全218組でWRITE 0件。公開制御198件などが残り、固定判定は保留。APIエラーの原因や全媒体の無変更は確定しない。

通常UACは今回1回。稼働中のL1を再利用し、復元前保全40件、L0照合47件、既存基準への復元と残留0件を確認した。終了時はL2停止・L1稼働。第2試行の終了時点で通算2/5、計測用再フォーマットは通算1回。 同条件では反復しない。

成功した再作成と今回の開始マーカー後209組は保存バイトが一致し、P04の先行記録だけでは次のWRITEを予見できない。次の判断は、[転送前の停止位置](../contracts/io-coverage.md#d01-before-forward)ごとに、既知の要求を止めた後のdrainと、そこを通らない変更の扱いを分けること。[既存モデルの反例](../evidence/P04.md#dec-pre-forward)では複数の停止理由のうち一つで再開すると補充を許してしまう。製品の停止障壁は未実証。

[停止中の要求の扱い](../evidence/P04.md#dec-drain-owners)は、既存の完了キューと再生モデルで検証した。他の停止理由2件・旧READの結果確定・実完了の全順序に、取消または解除の前後関係を加えた合成例。実際のWindowsでの非同期保留・drainは未実証。単に別スレッドへ渡して拒否する試験は追加しない。次に保留を選ぶ経路では、[停止を妨げる依存関係と完了主体](../contracts/io-coverage.md#d01-before-forward)を特定し、転送前に処理を止められない操作は拒否・構成除外の対象とする。

[区画拡張を含む3試行](../evidence/P04.md#dec-upper-position)で、`UpperPosition` の比較先はdiskのみ。いずれもP04の上にpartmgrがあった。現行INFのままの再測定や、根拠のないレベル名の追加では、元のGROWを転送前に保留できる位置は確定しない。

[スパースゼロ化3329F122](../evidence/P04.md#dec-sparse-3329f122)は上限5試行のうち1回で限定成立。64 KiBのゼロ読戻しと16クラスタの割当解除を確認した。旧データ範囲に重なるWRITEと公開DSMは収集中0件。旧セクターの内容や後発のTRIMは不明。この条件の再実施は不要。復元前にL1で31件を保全し、復元後にL0で36件を照合した。終了時は残留0件、L2停止、L1隔離稼働。[同じTGT治具ではトークン式ODXの成功試験はできない](../evidence/P04.md#dec-odx-fixture)。この判断をWindows側の拒否試験済みとは扱わない。

[MBR区画拡張41F18802](../evidence/P04.md#dec-grow-41f18802)は上限5試行のうち1試行を使用。アプリの拡張要求1回と前後の32→33 MiBの変化を確認した。P04に拡張コードは現れず、先頭512 BへのWRITEが1件成功した。固定判定は未分類制御で保留。別途、全65対を残して限定観測を独立審査した。この位置で拡張コードだけを待つ案を退ける。同じ刺激を繰り返しても制御入力や処理主体は決まらない。台帳は使用済みで、残り枠の他の操作への転用はしない。稼働中のL1を再利用し、復元・残留確認後はL2停止、L1稼働。

[共有ビューのページング識別479095D0](../evidence/P04.md#dec-paging-479095d0)は限定成立。範囲の `FlushViewOfFile` だけを伴う4 KiB変更で、対象のWRITE要求ID 6と成功完了を確認し、転送前の `IRP_PAGING_IO=1` を直接照合した。旧ケースのビットは未確認のまま。今回の発行台帳と試験枠は使用済み。通常UAC 1回で停止中のL1を起動し、同じ管理接続で回収した。復元前にL1で32件を保全し、復元後にL0で追加5件を含む37件を照合した。終了時は残留0件、L2停止、L1隔離稼働。再実施せず、[残りの経路](../contracts/io-coverage.md)へ進む。

[サービス登録を保持した対象なし起動71c4b165](../evidence/P04.md#dec-ac2-71c4b165)が1件成立した。試験用の1台への上位装着を確認し、対象を切断して同じディスクで起動した。切断後と起動後は対象0件、同一のP04サービス1件が停止状態。OSスタックとクラスフィルターに差はなく、起動後と復元後の既知ファイル4 KiBが基準と一致した。起動途中の一時的なロードまでは判定できない。

先行するe04c79e9はL2起動前、f312110aはポータル削除時に停止した。後者の復旧を確認してから71c4b165を実施した。L0とL1の記録には1.1304199秒の時刻逆転があり、元監査の失敗を残した。別の監査で各OS内の順序と要求・応答、保存したバイト列、復元先を照合した。復元後の残留は0件。L2停止、L1隔離稼働を確認した。

既存の保全物を含めた固定基準8664FE68からの追加占有は、71c4b165の観測最大で約29.63 GiB。別途承認された今回の2試行も40 GiB上限、停止余力512 MiB、稼働時の空き50 GiB以上で実行した。旧試行のログ13件は未回収のまま。既存の保全物と台帳を保持する。

配置保持とサービス登録保持の2ケースは再実施しない。[同じSYSの装着前後の比較](../evidence/P04.md#dec-ac2-held-os)は保存記録で成立した。対象LUへの試験READは0回で、OS上のファイル再読とは別に数える。[AC2の残件](../contracts/io-coverage.md)は、他の対象外I/Oとクラス全体への登録による起動時の影響。機器別登録の結果をクラス全体に広げない。AC2、D01全体、後続ゲートは未受入。

[対象外OSファイル対照c683088e](../evidence/P04.md#dec-ac2-os-c683088e)が限定成立。L2に従来から搬入する `signtool.exe` の [65,536, 69,632) バイトを、同一起動中のP04配置・登録前と対象LUへの装着中に各1回、非バッファードで読み取った。別ハンドルで同じファイルIDを確認し、双方とも固定した4 KiBのハッシュと一致。読み取り前後のOSスタックとクラス値は不変。装着中の対照はロードETW終了後であり、物理I/Oの到達や全クラスへの登録の安全性は未判定。サービス保持起動は繰り返していない。

### 次の隔離作業で使う管理手順

旧試行の実行物・台帳はそのまま保管する。ローカルの `procedure-20261213` に後継手順の差分と模擬検証結果を置いた。これは発行できない作業用ソースであり、成立済みのAC2限定ケースを繰り返す入口ではない。c683088eの専用実行物には、この作業に必要な差分を引き継いだ。使用済みの発行記録は再使用しない。

- 作業承認は、目的、対象、操作別の上限回数、資源・時間上限、保全、復旧をひとまとめに扱う。同じ範囲の準備と修正で承認を取り直さない。UACへの応答で試行枠は増えない。発行済みか不明の場合も新しい要求を出さず、発行、起動結果、昇格入場、各操作の意図と応答、復旧を元の試行IDで照合する。
- 通常権限で固定ファイル、過去の台帳、引数、実配置、空きと増分を一括検査する。実行時だけ通常UACを1回要求し、同じL0プロセスで固定L1の管理、監視、回収まで進める。最初の管理接続でL1内の依存とL2の構成を確認してから子を起動する。L1は同じ試行中、L2は同じ起動中の接続だけを再利用する。独立停止用の経路は分け、終了時に接続を閉じる。
- 試験を中止しても記録の回収と既存の復旧判定は続ける。L0の進捗記録だけが共有違反で止まった場合は、試験停止を記録して新しい刺激を禁止し、実容量・隔離・所有者・監視の条件が有効な間だけ復旧用の監視を更新する。監視を失った状態から期限を延長しない。保全が成立しない場合は復元を保留する。試験結果、子の終了コード、復旧結果は別々に記録する。

c683088eでは通常UAC 1回で、L1の既存接続を回収にも再利用し、回収時の再接続は0回。L2では試験・復旧の2起動に対して管理用の持続接続を2回開き、計9回再利用した。準備の確認と独立停止用の通信は別に維持した。L0とL1の時計には約1.13秒の逆転があり、時刻補正をせず、同じOS内の順序と受け渡し記録で照合した。転送47件を検証し、原本55件を保全。復元1回後の残留なし、L2停止・L1隔離稼働で終了した。UAC不要や、異常時を含む全経路の無人化は確認していない。

## 2026-12-12時点の記録

11月のPR #91はsource/build受入。12月の別承認ラボで単一READ、通常WRITE 4条件・mapped・raw 2経路・ゼロ化、TRIMの負例と限定正例、DSM v1/v2分類、LU／HBA照会を記録した。各結果の適用範囲、実測版SYS・collector・ソース差分、証拠ZIPとハッシュは[P04実測証拠](../evidence/P04.md#dec-versions)、AC別の残件は[I/O対応表](../contracts/io-coverage.md)に集約した。成功例は再実測しない。AC4はそこに固定した当該版について適合、今後の版の差分確認は別判定。

[装着単独865a0fc2](../evidence/P04.md#dec-ac3-865a0fc2)は、指定64 MiB RAM LUへの1回の装着・通常PnP列挙で論理原本と割当に変更を観測せず、復旧まで成立した。独立下位74要求の全てに終端応答があり、未分類の変更候補は0件。L2は既存基準へ復元後に残留0件と電源オフ、L1は処理終了時に稼働を確認した。[従来の82要求の区間](../evidence/P04.md#dec-attach)と[途中停止の記録](../evidence/P04.md#dec-ac3-stop)を保持する。今回の合格区間を繰り返さない。

[対象なしの配置保持起動f1b72a0e](../evidence/P04.md#dec-ac2-f1b72a0e)は、[復旧確認cc2d81f7](../evidence/P04.md#dec-ac2-cc2d81f7)を合わせて限定完了。元の復元要求は1回で、差分ディスクの確認時に終了コード3となった記録を維持する。追加の確認では配置・復元を再発行せず、復元後の比較と残留検査を行った。4時点の配置件数は0→1→1→0、対象とP04サービスは各0件。OSスタックとクラスフィルターは不変、既知ファイルの4 KiBはすべて一致した。L2停止とL1稼働を確認済み。このケースは再実施しない。

[サービス保持を意図した別試行と保全記録](../evidence/P04.md#dec-ac2-retained-hold)は準備中に停止。8cdb5a30の配置は1回成功し、再接続・適用とロードの成否は未確認。ed722a7dで同じ差分825 MiBと既存ZIP全207部、固定親の全量ハッシュ、親子関係とOS対照を確認した。試験ログ用ディレクトリの索引先頭4 KiBは全ゼロで、MFTから対象パスを一意に確定できず、13件のログは未回収。ここまでの5件では、復元要求・復旧確認起動は各0回だった。

その後、dc8cb387はUAC取消で昇格前に終了した。追加承認された8156a0f0では固定親と既存の差分ZIP、親子対応情報、旧台帳96件をL0に独立保全した。全量照合後にP04-L2-cleanへ1回復元し、復元後のL2だけを1回起動した。P04の配置・サービス・試験証明書は各0件。L2は正常停止し、L1は隔離したまま稼働を継続した。保全物は復旧後にも照合済み。未回収の13件は存在の有無を含めて未解決で、サービス保持の試行は証拠不足のため未受入。

保全物と旧台帳を維持し、使用済み入口は再発行しない。固定基準8664FE68からの追加占有は保全物込みで約29.27 GiB。40 GiBの上限と512 MiBの停止余力は今回の保全・復旧に限る。12 GiB以内には戻っておらず、新たな試験枠はない。

12月12日時点のAC2ではサービス登録を保持した対象なし起動、他の対象外I/O、クラス全体への登録の影響が未確認。起動中の一時的なロードの有無は4時点の記録では判断できない。AC3の未知変更に対する転送前の停止・拒否、迂回構成の除外は未受入。controller／firmwareの資料調査は結論②で終了、有効化可能0組。資格審査は「対象実構成が未確定」の1件で保留する。D01全体・D04/G1/W01等の後続ゲートは未受入。本書は試験実行・device登録・公開の承認ではない。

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
