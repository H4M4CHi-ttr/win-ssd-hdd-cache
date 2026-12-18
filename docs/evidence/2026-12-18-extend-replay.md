# #114　保存した非保護対照Aの再判定

[元のWindows実測](P04.md#dec18-extend-a)の限定結果を再利用する。区画のGROW後に、NTFSが **1 MiB拡張**した。対象の上下に挟んだ2回の照会と同じスレッドの発行窓内で、独立下位のEXTEND受領は **1件**。発行者の未記録の終端は補っていない。対照A全体は保留、Bは未発行。旧停止差分の保全・既存基準への復元・残留確認の成立は、Aの不足を埋めない。

## どこまで原本から確認したか

- 同じ保存台帳に結び付いた原パケットETL 2本を直接読んだ。1,969件のパケットの記録長と元長、単一の送受信経路、方向、独立した時刻順、方向別バイト数を照合した。新しい収録はない。厳格な通信検査は従来どおり送信境界で停止した。
- 既存の派生解析と同じTCPバイト列に限り、重複情報を別に残して671タスクを再復号した。99件のWRITEの要求、データ、完了、範囲、ダイジェストが保存した派生表と全件一致。5件のLBA0についてはTCP再構成の成否に頼らず、元フレーム内のコマンド、512 B全体、応答のITTも照合した。
- P04原アーカイブから再生成した15対とSTOP境界が保存版に一致。制御用の原ETLも再復号し、各層の先頭5件、計10件を確認した。[observed_prefix](../../experiments/d01-ntfs-veto/extend_history.py) はこの未完了の形だけを検査し、実際の拡張量と下位受領を返す。完全な対照の判定器には入力を足さない。

入力のSHA-256（原本は非公開）

| 入力 | SHA-256 |
| --- | --- |
| パケット ETL 1 | `AC2CB33A5196DBE0596859F43A0C90E4CBA366CB8B0209B83007B74E53E1CB0B` |
| パケット ETL 2 | `7678A583D59E2C271E0711242D4BCF92A86147D3A5B925B0307F6353557BFD0F` |
| setup.json | `47D82F8E2600252EB53E92990AF1C42D75D892666FAFF98422FE81902F98A784` |
| wire-held.json（派生） | `EB3DBB6CAE2FA7FC5DB4D1BC9116B4D894D311AC2FA06EEEE292325BDDDDA9C8` |
| P04原アーカイブ | `B91F13FE6863EAB58320884235F11687179B44A08A8D24EE146864F485818EDB` |
| layout.json（派生） | `52BF24EAA0777F1A5D324AC3887F0FB61ED98546A8C5C5440792FF50CF962834` |
| 制御用ETL | `4B43C2EE76B7DED22E7248C54A33D5B8A518BCC4C0AFA41431E116DC0E3A289C` |

## MBR履歴はこの試行の初期化と一致

番号は同じ記録内のパケットを時刻順に1から数えたもの。すべて単一区画を作る前後の**準備書込み**である。

| 要求 → 応答 | LBA | 実際の内容 |
| --- | ---: | --- |
| 228 → 229 | 0 | 同じディスク署名4 Bと末尾55 AAだけ。ほかはすべてゼロ |
| 240 → 241 | 0 | 32 MiB時点の先頭セクターのうち区画欄64 Bだけをゼロにしたもの |
| 289 → 290、295 → 296 | 2048、2112 | 各512 Bすべてゼロ。最初の区画エントリーより早い |
| 305 → 306、1061 → 1062 | 0 | 開始LBA 2048、長さ65,536セクター、種類07、他の欄は空。2回とも32 MiBの保存試料と一致 |
| 1751 → 1752 | 0 | 開始不変、長さ67,584セクター。33 MiBの保存試料と一致 |

旧判定の `alternate partition` を再現した。先頭の署名のみの状態に加え、区画確定より早い2件も旧条件に反する。[新しい照合](../../experiments/d01-ntfs-veto/extend_history.py)は確認した順序と全バイトを拘束し、署名の変更、異なる中間長からの復帰、余分な区画、順序の逆転、競合を保留する。他のWindows版の一般的な初期化規則とは扱わない。

**次の独立した保留点は読戻しの件数。** GROW後から最初のマーカーまでに対象範囲と重なるREADは14件。1770・1774・1778・1782と1796・1800・1804・1808は、位置・4 KiB長・内容・順序が期待した2組に一致する。1755・1757・1766・1768・1786・1789も存在する。全14件のバイト列は初期ゼロ状態と先行WRITEから再構成した範囲に一致したが、発行元を証明できない。「8件だけ」という旧条件は不成立。追加分を除外して通さない。

## P04に現れた制御7件

同じ64 MiB試験LUのdisk-class上位、両マーカーの内側。OSディスクを除外済み。IRP_MJ_DEVICE_CONTROL、minor 0。対象ディスク上の要求と、プロパティが記述するデバイスやアダプターを区別する。

| 要求IDと制御 | 公開仕様と実測 | 新しい限定検査が求める転送前の根拠 |
| --- | --- | --- |
| 2 / [0x70024](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntdddisk/ni-ntdddisk-ioctl_disk_is_writable) | 書込み可否の照会。成功1件。仕様では入出力なし。実際の書込みや排他権の取得を示さない | 入出力長とも0 |
| 3 / [0x70000](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntdddisk/ni-ntdddisk-ioctl_disk_get_drive_geometry) | ジオメトリの照会。成功1件。入力なし、出力はDISK_GEOMETRY。実際の返却値は不明 | 入力長0、出力容量はこのx64試験で24 Bに限定 |
| 4、5、6、7、12 / [0x2D1400](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntddstor/ni-ntddstor-ioctl_storage_query_property) | 記憶装置の属性照会。4、6は成功。5は0xC0000001、7、12は0xC0000010。対象属性は不明 | [入力](https://learn.microsoft.com/en-us/windows-hardware/drivers/ddi/ntddstor/ns-ntddstor-_storage_property_query)12 B、標準照会、追加領域全ゼロ。実験の先行候補はデバイス記述子とアクセス整列だけ。出力容量も固定し、他の属性・形式は保留 |

[NTSTATUS](https://learn.microsoft.com/en-us/openspecs/windows_protocols/ms-erref/596a1078-e883-4972-9bbc-49e60bebca55)の前者は一般失敗、後者は対象で有効な操作として処理できなかったことまで。属性が存在しない、何も転送されなかった、媒体が無変更という証明には使えない。マーカー間で、最初のREAD群の前にMODE SENSE(6)とINQUIRY VPD B1がそれぞれ成功した。7件との個別の対応は未確定。

[既存の採取点](../../experiments/stack-trace/wdk/upper_snapshot.c)は公開制御コードを記録する。入力長・出力容量・属性ID・追加パラメーターは未採取で、制御の完了Informationも読まない。発行器の準備時の引数や、別の要求で得た値を補わない。**今回の7件すべてを保留する。** 旧判定の `unknown native candidate` も再現した。

次の照合では独立に固定したブート、セッション、対象ダイジェスト、アーカイブのSHA-256と各要求のID・提出連番・コードを照合する。入力の読取りは対象の実際の転送前に限る。未知・不一致・欠落・非成功は保留。要求の形と成功が揃っても実作用の欄は未判定。Aだけの診断であり、Bの無変更判定や製品の通過許可には用いない。

[独立した入力分類の候補](../../experiments/d01-ntfs-veto/README.md#offline-decision-and-inputs)を、WDKのメモリー上の合成要求と既存のP04記録器で検証した。IRQL、元の入力の生存、制御の種別、バイト列全体が分かる固定形式、出力容量を切り分ける。入力を確認できたという仮定を置いた合成例でも、元の3件と同じ非成功ステータスを入れると該当3件は保留になり、Aの全体判定を進めない。実試行用の採取器とその損失照合は未接続。保存済みの7件に仮の入力を当てはめない。

## frame 1481–1483　受信側も重複を報告した

[判定器](../../experiments/d01-ntfs-veto/extend_overlap.py)は元の2方向の接続、交渉したSACKとMSS、パケット識別子、方向、長さ、後続ACKのチェックサムを検査する。位置は各方向のSYN後を基準とする。

- 1481は送信8,240 B、IPv4 Total Length 0。1482は送信1,460 BでTotal Length 1,500。相対TCP範囲 [6,839,300, 6,840,760) は1481の末尾と完全一致する。両者の間に保存されたACKはない。該当区間は準備中のITT 498、コマンドPDUの即時データ内。
- 1483は逆方向のACK。IPv4とTCPのチェックサムが一致し、同一ACK内の先頭SACKブロックがこの1,460 Bと一致、その右端が累積ACKに等しい。[RFC 2883 §4](https://www.rfc-editor.org/rfc/rfc2883.html#section-4)のD-SACKに整合する。受信側の重複報告を送信側の記録の二重計上だけでは説明できない。
- すべて同じUpper edgeで、両送信の [PktGroupId と PktNumber](https://learn.microsoft.com/en-us/windows-server/networking/technologies/pktmon/pktmon-syntax) の組は異なる。1481のTCPチェックサム欄は長さを除いた疑似ヘッダー和、1482は長さ込みの和に一致する。[LSOv2の送信前表現](https://learn.microsoft.com/en-us/windows-hardware/drivers/network/offloading-the-segmentation-of-large-tcp-packets)と整合するが、収録指定0x033は[選択NDIS情報の0x008](https://learn.microsoft.com/en-us/windows-server/administration/windows-commands/pktmon-start)を含まない。MSS 1,460なら8,240 Bの通常の最終片は940 B。1482だけを単純な最終片と決められない。
- 再送、経路上の複製、オフロードと収録位置の組合せを一意には選べない。後続ACKは全区間の完全捕捉や重複の原因を保証しない。厳格な送信境界は保留し、フレームを削除せず、IP長を補完しない。

回帰は [履歴・不成立例](../../experiments/d01-ntfs-veto/test_extend_history.py) と [重複・対向ACK](../../experiments/d01-ntfs-veto/test_extend_overlap.py)。公開用テストは合成データだけを使う。実入力の再解析は、保存済みの判定器と別の読取り専用処理で行った。
