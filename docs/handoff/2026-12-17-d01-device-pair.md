# D01 #115　購入したHDDとSSDの初回評価

2026年12月17日。**到着待ちの候補1組、実構成未確認、有効化可能0組。** [#115](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/115) の候補を所有者が指定した。以前の机上例は[調査時点の履歴](../evidence/P04.md#dec-control)に残す。[正式設計](../superpowers/specs/2026-11-02-win-ssd-hdd-cache-design.md)のINV-02、06、07、08、11、12と[D01対応表](../contracts/io-coverage.md)を維持する。製品キャッシュ、実機照会、VMへの接続、媒体変更、ドライバー導入、ホスト設定変更は未承認。既存のRAM LU試験の許可はこの2台に適用しない。

## 公開資料から絞った構成

| 対象 | 公開資料でわかること | 到着後にしか決まらないこと |
| --- | --- | --- |
| 原本候補 Seagate ST3500413AS | [Barracuda製品マニュアル Rev. B 表2、12–13頁](https://www.seagate.com/files/staticfiles/support/docs/100636864b.pdf#page=12)。500 GB、976,773,168セクター×512 B＝500,107,862,016 B。7,200 rpm、16 MBバッファ。最大I/O転送600 MB/sと外周の最大連続転送125 MB/sは異なる。動作周囲温度は0–60°C | 露出容量、論理・物理セクター、実FW、経年状態、SATAリンク。公称512 Bから512nを決めず、周囲温度をSMARTの停止温度に流用しない |
| キャッシュ候補 SK hynix BC501 HFM128GDJTNG-8310A | 所有者指定は128 GB、M.2 2280、PCIe Gen3 NVMe。[Acerの機種資料37頁](https://documents.cdn.ifixit.com/GBlZxNSItUNDd4DN.pdf#page=37)では同型番を含む128 GB欄がGen3 x2。[販売資料](https://www.ascendtech.com/products/sk-hynix-bc501-128gb-m-2-ssd-l15193-002/ssdhpl15193002n)は対応品番をx4と記載。入手した一次資料では購入個体のレーン数を確定できない | ラベル末尾、OEM、FW、物理寸法、コントローラーとnamespace、実リンク速度・幅、熱、消耗、電源断保護。持続性能・TBW・DRAM有無・TRIMの実作用は仮定しない。[Dellの同名シリーズ向けFW](https://www.dell.com/support/home/en-us/drivers/driversdetails?driverid=KTPF3)の対象には2230品が記載されている。これを2280の購入品に適用しない |
| MSI PRO Z890-A WIFI、Windows 11 Pro | [MSI仕様](https://www.msi.com/Motherboard/PRO-Z890-A-WIFI/Specification)と[取扱説明書16–17、36–44頁](https://download.msi.com/archive/mnu_exe/mb/PROZ890-AWIFI_English.pdf#page=16)。SATA1–4はZ890側。M2_1はCPU側Gen5、M2_2はCPU側Gen4、M2_3とM2_4はZ890側Gen4。いずれも2280対応、M2_4はSATAも対応 | 空きスロット、既存OSの配線、実効幅、UEFI・OSビルド、VMD/RSTやRAID配下か、実際のドライバーと共有関係 |

**配線の第一候補**は空いているSATAポートとM2_2。HDDとSSDを別の上流経路で追いやすい。M2_2が使用中なら既存SSDを移さず、空いているM2_3を次候補にする。ポート表示・基板位置・コネクター・ラベルを私有記録に対応付ける。スロットの最大幅やCPU直結だけで経路の独立性は認定しない。VMD、AHCI、RAID、起動順、Secure Boot、HVCI、自動マウントの設定は変えない。

## 最初の読取り調査の手順（別承認後のみ）

1. **接続前**　既存のOS、EFI、回復、ページファイル、ダンプ、データ、VM格納先を含む保護対象の基準を取得する。既存ディスクの完全な識別情報と接続位置を控える。来歴を問わず、媒体の変更が許されない場合や変更許容が未確認の場合は通常のWindowsへ接続せず、書込みを物理的に防げる取得環境を先に決める。調査を始める前にも[自動オンライン化](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/san)、[自動マウント](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/automount)やNTFSの回復があり得る。照会専用コマンドだけでは媒体の無変更を保証できない。
2. **受領時**　電源を切った状態で外装、基板、コネクター、ラベル型番・シリアル・容量・OEM表示を照合する。破損や異音、型番違いなら停止。再利用品の既存区画・暗号化・以前の利用者のデータを無断で開かない。[初期化](https://learn.microsoft.com/en-us/windows-server/storage/disk-management/initialize-new-disks)やフォーマットを促すダイアログには同意しない。RAWや空き表示は消去許可の根拠にならない。
3. **同一起動内の採取**　ホスト自身で、下記の関数を新規の信頼できるWindows PowerShellセッションから呼ぶ。まず通常権限。必要項目の取得に昇格が必要なら理由と不足項目を記録し、自動昇格しない。ラベルは私有変数へ入力し、シリアルをコマンド履歴・チャット・公開資料に貼らない。記録先は対象外のOS側で、同期・共有されず利用者がアクセスを点検済みの既存ディレクトリに限る。本人所有、本人・SYSTEM・組み込み管理者以外への許可なし、リンクを経由しない経路を確認する。ACLを自動変更しない。シリアルを引数に直書きしない。対話入力も画面には見える。監査設定は変えず、画面やログの外部収集がある環境では保留する。記録自体はOS側への書込みになる。

```powershell
# Preparation example only. No command is started by loading the file.
. .\experiments\stack-trace\tools\read-pair-inventory.ps1
# Before connecting the new devices
Export-D01PairInventory -ReadOnlySurvey -Stage Reference -Directory $PrivateDirectory
# After separately approved connection, in a fresh session, load the functions again
$hddLabel = Read-Host 'HDD label serial (local only)'
$ssdLabel = Read-Host 'SSD label serial (local only)'
Export-D01PairInventory -ReadOnlySurvey -Stage Pair -Directory $PrivateDirectory -HddSerial $hddLabel -SsdSerial $ssdLabel
```

4. **照合**　[採取関数](../../experiments/stack-trace/tools/read-pair-inventory.ps1)はレポートごとに新規JSONを作り、書戻しのSHA-256を照合する。表示されたダイジェストとUTCを別の私有台帳にも残す。`Complete` は採取処理が末尾まで来た意味。`Linked` は今回の資料の行が結び付いた意味。`TargetsBoundAtSamples` が真で `Holds` が空でも、以下の独立確認を終えるまで保留。`Qualified` は常に偽。失敗、値の欠落、照会権限不足を正常値の0に変換しない。
5. **次の作業の直前**　承認範囲内で再取得し、対象と無関係な既存ディスクも接続前と照合する。採取途中は各対象のPnP列と健康値の照会前に基準と個体を再照合し、変化・照会異常なら対象別の後続照会を止める。調査の途中で結果に差があれば、部分記録があっても対象との対応は保留する。新規2台だけが加わり、すべての保護対象の所属と用途が説明できること。接続前の基準は別起動の参考であり、試験時の対象確定には同一起動の前後2点と、実際に開いた対象を再照合する必要がある。

### 同一性とOS除外

- [Get-Disk](https://learn.microsoft.com/en-us/powershell/module/storage/get-disk?view=windowsserver2025-ps)は動的ディスクを網羅しない。[Get-PhysicalDisk](https://learn.microsoft.com/en-us/powershell/module/storage/get-physicaldisk?view=windowsserver2025-ps)、Win32_DiskDrive、全区画、Win32_Volume、プール構成を突き合わせる。[ディスク番号](https://learn.microsoft.com/en-us/windows-hardware/drivers/storage/msft-disk)は再起動で変わり得る。番号、ドライブ文字、物理ディスクのDeviceId、型番、容量のいずれも単独で選択に使わない。
- 両ラベルを別々に、完全なシリアル・型番・一意なUniqueIdとその形式・PnPインスタンス・インターフェース・親子関係・接続位置・バス・FW・実バイト数・論理/物理セクターで照合。取得側の厳しい突合条件にはSSDの公称128 GB相当の仮範囲（128,000,000,000以上129,000,000,000 B未満）を使う。違いがあれば表示を丸めず保留。異なるAPI間のID表現差も手動で根拠を求める。複数namespace、クローン、同一媒体・同一経路の重複、入替え、USB変換、RAID、Storage Spaces、動的ディスク、ホットプラグ、クラスタ、用途不明は有効化対象にしない。
- ディスクと区画のIsBoot・IsSystem、BootFromDisk、OS実ボリューム、EFI・回復・隠し区画、ページファイルの現用と設定、ダンプ先（環境変数・専用ダンプ・マウントフォルダーも含む）、VMファイルの実保存先を調べる。区画GUID・タイプ・開始・長さとVolume GUID・アクセスパス、FS・暗号化を対応付ける。ボリューム未列挙を空・未使用とみなさない。[BitLocker](https://learn.microsoft.com/en-us/powershell/module/bitlocker/get-bitlockervolume?view=windowsserver2025-ps)の保護中断だけでは平文を証明できない。暗号化の状態・方式・割合・ロックを確認する。
- [PnPの親](https://learn.microsoft.com/en-us/windows-hardware/drivers/install/devpkey-device-parent)を現在のディスクからコントローラーまで追う。[PnPプロパティ](https://learn.microsoft.com/en-us/powershell/module/pnpdevice/get-pnpdeviceproperty?view=windowsserver2025-ps)で取得できる実効スタック、サービス、INF、版、バスと子区画・インターフェースを照合。採取関数ではネイティブ実行ファイルのコマンドラインにインスタンスIDを渡さない。[PnPUtilの実効スタック等](https://learn.microsoft.com/en-us/windows-hardware/drivers/devtest/pnputil-command-syntax)が別途必要な場合は、監査記録へのID露出と取得権限を先に審査する。接続後に承認した個別の読取りで、各区画とコントローラーの実効順序、稼働中のport・miniport・filterの実際のローカルSYSのファイル版とハッシュ、SSDのnamespaceと現在のPCIe速度・幅、[SFUの子ノード](https://learn.microsoft.com/en-us/windows-hardware/drivers/sfu/storage-firmware-update-driver)・更新対象と保守経路を補完する。採取関数だけではこれらの完全性や稼働中イメージとの一致を証明できない。子ノードがあるだけで変更の到達や迂回を決めない。
- **共有コントローラー**　対象2台から上流へたどるだけでは共用範囲は確定しない。接続前の保護対象一覧からOS・EFI・回復・データ・VM格納用の全媒体を逆にたどり、アダプター配下の各ディスク、ポート、namespaceと重なる場所を表にする。各管理要求、リセット、FW更新、電源操作が1台、全namespace、配下の別ディスクのどこまで作用するかを個別に判定する。実際の作用を予定対象内に限定できない操作や作用範囲不明の操作は実証対象から除く。他ディスクを巻き込まず、変更前に拒否・停止できる証拠がない間は有効化しない。

## 初期健康診断と基準値

到着時・検証直前・終了時を分け、UTC、起動時刻、媒体・FW・スタック、セクター、区画とともに保存する。検証直前に通常利用を止められる状態で基準を取り直す。差分の比較には同じ個体、取得元、単位を使う。初回の値を上書きしない。

| 対象 | 残す値 | 保留・中止 |
| --- | --- | --- |
| 共通 | [Get-StorageReliabilityCounter](https://learn.microsoft.com/en-us/powershell/module/storage/get-storagereliabilitycounter?view=windowsserver2025-ps) を再確認済みDiskオブジェクトに対して使用。DeviceIdと同じ照会のNumberを照合。温度、稼働時間、読書きエラーの総数・訂正・未訂正、最大遅延、消耗度を欠測も含め記録。[TemperatureMax](https://learn.microsoft.com/en-us/windows-hardware/drivers/storage/msft-storagereliabilitycounter) は通常動作可能な上限で、過去の最高温度ではない | 警告・読取り専用化・未訂正エラー・上限到達、識別や健康値の未確定は負荷を掛ける前に止める。取得方法による空欄・値の逆行・単位不明は別に記録 |
| HDD | 追加の読取りが許可されたらSMART総合結果。対応していれば代替・保留・回復不能セクター、インターフェースCRCの推移、起動停止回数。メーカー別の属性定義を使用 | [SeagateのSMART解釈](https://www.seagate.com/support/kb/how-do-i-interpret-smart-diagnostic-utilities-results-203971en/)に従い、独自RAW値を故障件数と決めつけない。予測故障・異音・不良セクター兆候・増加なら中止。CRCの増加なら配線・接続も切り分ける |
| SSD | 標準採取で不足する場合、別承認の読取りで[NVMe Health Information](https://learn.microsoft.com/en-us/windows/win32/api/nvme/ns-nvme-nvme_health_info_log) の警告ビット、温度、予備領域と閾値、使用率、媒体エラー、異常終了回数、読書き量とスコープを保存 | 警告、閾値割れ、媒体エラー、使用率100%以上は本試験を保留。使用率は寿命の推定で100超もあり得る。即時故障の断定には使わない。Win32側のWearからNVMe固有の各値を推定しない |
| OS・接続 | 別途許可した期間のSystemログ。発生時刻・プロバイダー・対象を対応付けて[129、153、157、NTFS 55等](https://learn.microsoft.com/en-us/troubleshoot/windows-server/backup-and-storage/troubleshoot-data-corruption-and-disk-errors)を確認 | リセット、再試行、消失、ファイルシステム異常、帰属不能の重大イベントで停止。数値IDだけで原因や対象を断定しない |

監視用の常駐処理、SMART自己診断の起動、表面検査、ベンチマーク、CHKDSK修復、TRIM、ドライバーやFW更新は読取り調査に含めない。

## Hyper-Vで扱える範囲

| 方式 | 用途と判断 |
| --- | --- |
| 既存の隔離L1/L2とRAM LU | 通常ファイル、保留、証拠回収等のソフトウェア動作を分離して調べる。購入した2台をこの構成へ足さない。iSCSIの結果はSATA/NVMe実装に一般化しない |
| ホストの物理ディスクを仮想SCSIに接続 | [公式のパススルー指定](https://learn.microsoft.com/en-us/powershell/module/hyper-v/add-vmharddiskdrive?view=windowsserver2025-ps)はオフラインにした物理ディスク全体が単位。物理媒体へのアクセスと書込みは実際に起こり得る。[ゲスト側は仮想コントローラー](https://learn.microsoft.com/en-us/windows-server/administration/performance-tuning/role/hyper-v-server/storage-io-performance)を経由し、実際のminiport、管理要求、SMART、TRIM、FLUSHの同等性は未確認。[チェックポイントの非対応条件](https://learn.microsoft.com/en-us/troubleshoot/windows-server/virtualization/hyper-v-snapshots-checkpoints-differencing-disks)があり、物理媒体の内容を戻せない。現ラボの復元条件に合わない。Windows 11 Proの当該ビルドでの利用可否も試していない |
| PCIeデバイスそのものを割り当てるDDA | [NVMe向けの手順](https://learn.microsoft.com/en-us/windows-server/virtualization/hyper-v/deploy/deploying-storage-devices-using-dda)と[ホスト要件](https://learn.microsoft.com/en-us/windows-server/virtualization/hyper-v/plan/plan-for-deploying-devices-using-discrete-device-assignment)はサーバー向け。[Microsoftのサポート範囲](https://learn.microsoft.com/en-us/troubleshoot/windows-server/virtualization/troubleshoot-hyper-v-gpu-assignment-partitioning-passthrough-issues)から、このWindows 11 Proデスクトップの手段には採らない。共有SATAコントローラーをOSごと切り離す構成も除外 |
| 実構成の資格審査 | 最初はL0で承認した読取りだけ。実コントローラーへの介入・障害・媒体変更を伴う実証は日常利用OSへ広げず、専用の復旧可能な環境と別承認を要する。別OSの結果は日常利用環境の同版保証を別途要する |

## 検証用レイアウト案と戻し方

**既存のNTFSを残す場合は現状を固定する。** 利用者データのある原本を変更試験に使わない。以下は所有者が両台の全内容を破棄可能と確認し、初期化を別に承認した場合だけの一例。数値は小規模な整合性確認用で、製品容量や性能目標ではない。

| 媒体 | 新規作成時の案 |
| --- | --- |
| HDD | basic GPT、必要な[MSR](https://learn.microsoft.com/en-us/windows-hardware/manufacture/desktop/configure-uefigpt-based-hard-drive-partitions?view=windows-11)を別に確保し、単一NTFSデータ区画128 GiB、4 KiBクラスタ。合成データだけを入れ、この時点を既存NTFSとして固定。試験中の再作成・拡張はしない |
| SSD | 別のbasic GPT、MSRの外に16 GiBの試験専用区画を1個。ファイルシステム、ドライブ文字、マウント点なし。残りは未割当。タイプGUIDと専有の保証はD05で決める。未割当や文字なしだけで専有扱いしない |

両区画を1 MiB境界かつ実セクター境界に合わせ、開始と終端を各個体の現在の区画表から算出する。先頭・末尾のGPT、MSR、ブート領域を刺激に使わない。SSDの初期化はdry-run、現行の対象指紋、別の明示承認を要する。HDDは唯一の正本であり、SSDから書き戻さない。

1. **開始前**　独立媒体に検証用データと区画情報を保存し、復元可能性を確認する。対象、操作、回数、時間・容量上限、独立停止担当、保全先を試行ごとに定める。必要な余力やバックアップがなければ開始しない。既存ラボのRAM LU予算を物理試験の許可に転用しない。
2. **停止**　対象・接続・スタックの変化、OSとの関係不明、健康警告、I/Oエラー、証拠欠落、監視喪失、上限到達で新しい刺激を止める。未完了I/Oを確認せずにデバイスを外したり、SSDの領域を再利用したりしない。回収と安全な終了は可能な範囲で続ける。
3. **保全**　対象外の私有領域へ採取順、版、時刻、操作、開始・終了、失敗と欠測、元ファイル名・長さ・SHA-256を保存する。別媒体にコピーする場合は全件を再照合する。公開用には匿名の役割、版、結果、不明点だけを抽出し、シリアル、UniqueId、実経路、GUID、ログ原本、再識別可能な素のハッシュを出さない。
4. **復旧**　読取りだけなら設定を変えず、前後の対象、区画、健康状態と意図しないマウントの有無を照合する。将来の物理接続試験なら、承認された終了・切離しを完了し、現物を再同定してから元の所有・接続状態を確認する。不明なら自動オンライン化や修復を行わず隔離する。物理内容は承認済みの独立バックアップを使って検証する。OSの正常起動、NTFSの再読取りとハッシュ、関係のないディスクの不変を確認できなければ復旧未確認とする。

## #115の終了条件

| 対象 | 最初の作用より前に説明すべき経路 |
| --- | --- |
| 原本HDD | 正規のファイル・ボリューム・ディスク経路に加え、子区画、既存権限、別名、ATA/SCSIパススルー、実際のコントローラーや管理サービス宛ての変更。原本を変える前に同期して止められるか |
| SSD | 内容・割当・namespace・個体や所有権を変え得る経路、NVMe管理、FW保守、リセットの作用。検出できる故障と、誤った成功データを返す可能性を分ける。先行child I/Oと物理領域の使用権を回収できるか |

実構成1組で各経路の宛先、最初の処理者、upperとdisk lower/SRBの可視性、独立した事前停止・拒否または機械的除外の根拠を並べる。名前、列挙結果、一般APIの存在だけで可否を決めない。制御不能なら有効化しない。個体・再列挙・FW・ドライバー・接続・暗号化・区画・再起動・復帰時に従前の判定を失効させ、[D05](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/15)へ再確認項目を渡す。後追い通知は事前停止の証拠にならない。採取の成功自体では[ADR-004](../adr/0004-interception-boundary.md)の比較を終えない。

[合成照合テスト](../../experiments/stack-trace/tools/test-pair-inventory.ps1)は実機・VMに触れず、番号入替え、別個体、OS混入、値の欠落を検査する。実機の照会可否、Windowsでの実際の返却形式や副作用、個体の健康、キャッシュの性能・安全性は未検証。
