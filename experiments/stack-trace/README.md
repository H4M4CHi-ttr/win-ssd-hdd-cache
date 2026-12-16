# D01: Codex向け観測実験の引き継ぎ

**2026年12月13日現在、隔離Windowsで機器別のP04を装着し、限定したI/Oを観測済みです。** [実測版と証拠](../../docs/evidence/P04.md#dec-versions)と[D01の残件](../../docs/contracts/io-coverage.md)を参照してください。製品の捕捉位置は未採択です。[共有ビューの範囲flush試行](../../docs/evidence/P04.md#dec-paging-479095d0)では、転送前の対象WRITEに `IRP_PAGING_IO=1` が設定されていたことを直接確認しました。

2026年11月のsource/build受入時点では、インストール・ロード・実機観測は未実施でした。以下のP02単体の制約と当時の手順は履歴として残します。G1前の観測実験には製品のキャッシュ処理を含めません。

2026-11-03追記: [P01のoffline capture audit](../../docs/evidence/P01.md)はPR #81で実装・受入済み。P01単体にはproducer/collectorはありませんが、後続[P04](../../docs/evidence/P04.md)の観測driverとRust collectorはPR #91でsource/build受入済みです。installerや実機観測は含みません。[次のWindows工程とCodexプロンプト](../../docs/handoff/2026-11-03-windows-next-step.md)はread-only inventoryから始まります。

## P02: source/buildだけを準備する部分

[P02契約](../../docs/contracts/capture-producer-v1.md)に従う小さいscalar snapshotです。P02単体にはdispatch/completion callbackはありません。別のP04候補sourceがこの関数を呼ぶ実験用wrapperを実装しましたが、この時点での検証はソースとビルドまでです。12月の実測は各試行に使ったP04の版と対象に限ります。

| ファイル | 限定した責務 |
|---|---|
| `include/p02_snapshot.h` | Rustと同じ整数layout、strict validation、host scalar constructor。submit48/8・completion24/8を自然配置で検査 |
| `host/snapshot_vectors.c` | 手導出20ベクトルと36 strict case。実IRPや偽WDK構造体を動かす試験ではない |
| `wdk/upper_snapshot.c` | WDKの公開型から許可されたスカラーだけをコピーする普通の関数。entry/callback/forward/register/attachなし |
| `tools/check-object.mjs` / `tools/test-object.mjs` | bounded AMD64 COFFのsymbol構造チェック。memory access・relocation・runtime安全性の証明ではない |
| `tools/build.ps1` | ephemeral Windows Actionsでhost試験とWDK object-onlyコンパイル。kernel imageをlinkせず、LLVMもdriverもinstallしない |
| `tools/header-paths.ps1` / `tools/test-header-paths.ps1` | compilerの絶対working directoryを明示したincludeパス正規化と17件のWindows文字列試験。許可root外・prefixが似ただけの別directoryを拒否 |

Windows側はown live/stable stackからforward前にsubmitを取り、completionは同じ要求のimmutable saved classificationを使う契約です。**P02単体では寿命・同期・IRQL・呼出し経路は呼出し側の義務**で、P04では独立review済みの実験用wrapperと同一sourceの疑似DDI試験を追加しました。入力/outputのnonalias、resident memory、IRQL<=DISPATCH_LEVELという実環境での義務はhost試験で証明されません。null checkは任意pointerを検証しません。戻り値0/1/2はsnapshotの結果でありNTSTATUSではありません。

Read/Writeのminor0だけを普通のtransferとみなし、負のoffsetはunknownとします。成功のInformationを読めるのはsaved ordinary Read/Writeかつstatus bitsが厳密に0の場合だけです。rangeがunknownでもこの分類は維持します。PnP、flush、public/internal control、special minor、非zero statusではInformationを**引数評価より前に避け**、presence=0・storage=0にします。unknownは観測された0ではありません。major0x0fはinternal/SCSI aliasなのでpublic IOCTLのunionを読まず、payloadやpointerを保存しません。

Linuxで実行できるのはhost scalar試験とsynthetic COFF checkerです。

```sh
mkdir -p experiments/stack-trace/out
cc -std=c17 -Wall -Wextra -Werror -O2 -Iexperiments/stack-trace/include experiments/stack-trace/host/snapshot_vectors.c -o experiments/stack-trace/out/snapshot-vectors
experiments/stack-trace/out/snapshot-vectors
node --test experiments/stack-trace/tools/test-object.mjs
```

`capture-build-proof.yml`は通常のhosted runnerだけを使い、checkout/upload actionはcommit固定、permissionはcontents:readです。Windows jobはD09のMicrosoft NuGet package pin・SHA-256・signature verificationを再利用し、`/c /std:c17 /kernel /GS /Zl /W4 /WX /showIncludes /O2`でAMD64 `.obj`だけを作ります。host scalar executableは通常のuser-mode試験のためにlink/実行しますが、WDK objectはlink/loadしません。platform-default packingを変更せず、`_KERNEL_MODE`も手動定義しません。

実CIでpinned WDK由来のselect-any dataが残ることを確認しました。`/Zc:inline`でも除去されなかったため元のコマンドに戻し、独立reviewした限定契約に従って、正確な名前・scalar role・1byte BSS・section auxiliary・section内symbol順序が一致するdataを最大1個だけ許可します。二つの必須関数と五つの許可未定義symbolは維持し、dataは`header_data`に分けて報告します。一般的なCOMDAT許可や、名前だけによるSDK由来・runtime安全性の認定ではありません。

`/showIncludes`の相対パスは、compiler起動直前のPowerShell FileSystem locationをbaseにした`GetFullPath(path, basePath)`で解決します。process cwdへの暗黙依存は使いません。許可範囲は従来どおり当該runの検証済みkitと実験の`include/`配下だけです。先に17件のpath試験を実行し、成功件数をmanifestへ記録します。fixture pathは実在不要で、試験はdirectory作成やlocation変更を行いません。source/helperの存在だけではWindows実行済みとは扱いません。

同じworkflowでRust1.99.1の`cache-capture-core --release`試験をUbuntu24.04/Windows2025 runnerの両方で実行し、名前付きの非zero passとignored=0を必須にします。既存host CIのdebug/fmt/clippyとは別にoptimized buildを検査するものです。C snapshot、Rust core、Cargo/lock/toolchain、P02契約の変更をいずれもpath filterに含め、layout/semantics変更時に再検査します。Windows runnerはclient実機の代理ではありません。

公開artifactは`out/evidence/`のtext/JSONだけです。exact source/tree・source/header/compiler/object hash、commandsと各native出力、実case数、symbolチェック結果、runtime未実施のfalse flagを残します。同じ公開build manifestとheader hash JSONは通常のjob logにも表示し、artifactが取得できない場合も照合できます。環境変数や秘密情報の一括表示はしません。`.exe`・`.obj`・`.sys`や実機データはuploadしません。VS17 selectionはcompiler binary自体のpinではないため、各runのversion/hashを記録します。actual Windows compile・独立review・受入状況は[P02証拠](../../docs/evidence/P02.md)を参照し、sourceが存在するだけで成功扱いしないでください。

P02単体にはP01 JSONへの自動変換やdriver/collectorの実装を含みません。後続P03/P04がunknown-preserving v2投影と限定observer/collectorを別の受入単位として追加しました。boot/署名設定変更、install/実機操作、D01/D04/D10/F08/F09/G1のgate解除はいずれにも含みません。以下のlab計画は引き続き別の承認・reviewが必要です。

## 開始前のstop条件

- 所有者から別途、使い捨てVM/実機、対象fingerprintと許可操作（install、署名mode、mutation、回復）が承認されていること。
- origin/cache/OS diskを識別し、必要なbackup・console・rollbackを確保すること。ここにはformat/install/boot変更の実行scriptを置かない。
- 対象OSは正確なWindows 11 client buildを記録。Server CIをclientの代理にしない。
- 独立reviewされたprobe source/WDK/build hashが必要。capture-only、cache hit/fill/SSD write/準備操作/raw-I/O control endpointなし。

この文書やIssueへの実装依頼、GitHub Actions利用許可だけで上記の承認が得られたとは扱わない。

## 先に準備できるread-only inventory

Codexは承認された機械で以下の既存queryの対応状況を確認できる。機器serial、ユーザーpath、raw memoryは公開しない。非対応flag/APIやpermission errorはUNAVAILABLE、空結果は成功の根拠にしない。

```powershell
pnputil /enum-devices /class DiskDrive /stack /services /drivers
```

Microsoftの[PnPUtil構文](https://learn.microsoft.com/en-us/windows-hardware/drivers/devtest/pnputil-command-syntax)でbuildごとのflagを確認する。結果にはdevice instance等の識別情報が含まれ得るため、原本はlocalに置き、公開用に匿名化する。追加query候補はIOCTL_STORAGE_QUERY_PROPERTY（StorageAdapterPropertyのSrbType含む）、IOCTL_VOLUME_GET_VOLUME_DISK_EXTENTS。これはdevice query実装済みという意味ではない。

公式資料は管理者command promptを案内している。read-only queryだから非昇格でも必ず成功するとは仮定しない。権限不足では自動昇格せず、必要な限定queryと理由を示して所有者に確認する。

**[FSCTL_LOCK_VOLUME](https://learn.microsoft.com/en-us/windows/win32/api/winioctl/ni-winioctl-fsctl_lock_volume)はread-only inventoryではない。** cache flushと状態変更を伴う。lock/dismount/offline、BypassIO enable、test-signing/Verifierは別の操作として承認を確認する。

## probeを作る際の限定契約

ここで扱うP04は観測専用。[NTFSの同期拒否実験](../d01-ntfs-veto/README.md)は別の実行物で、P04の契約や旧試行の許可を引き継がない。

- upper-disk-class案とlower/SRB案を別artifactにする。class-wide登録を無害と仮定せず、対象外bootへの影響を先にreview。
- forward結果を変えず、boundedな非payload eventだけを記録する。log不足、queue overflow、drop countを隠さない。
- eventには匿名target、request/parent相関ID、major/control/action、range、submit/complete、status/bytesを含める。raw pointerやbuffer内容を出さない。
- unsupported pathは未観測/未対応。非対応hardware上でoperationが失敗しただけで対応済みと判定しない。
- probe自身のcallback・IRQL・buffer lifetime・rundownは、実行前に限定scopeで独立reviewする。製品版の一般契約はD04へ引き継ぐが、D04を待たず未reviewのprobeを実行してよいわけではない。loggingが原因でrequestの寿命を変えない。

<a id="d01-layout-inventory"></a>
## 区画操作のnative記録を再照合する

[区画拡張の観測](../../docs/evidence/P04.md#dec-grow-41f18802)では、終了マーカーREADの要求と完了の間に、別の要求が入った。[Rustのオフライン例](../../crates/cache-probe-core/examples/d01_layout.rs)は、既存のP04監査を通した記録を要求IDで組み合わせ、送信順に全件出力する。製品の許可リストや固定判定器は変更しない。

リポジトリ直下で次を実行する。

```text
cargo test --locked --offline -p cache-probe-core --example d01_layout
cargo build --locked --offline --release -p cache-probe-core --example d01_layout
```

保全した `collector.stdout.bin` のバイト列を標準入力に渡す。Windowsでは次の例をコマンドプロンプトで実行する。ファイルは手元の専用領域に保ち、公開しない。

```bat
target\release\examples\d01_layout.exe < collector.stdout.bin
```

この例の対象は64 MiBの治具と、56 MiB・60 MiBの位置にある4 KiBのREADマーカー。終了コード4は未認定のJSONを出力したことを示す。終了コード2では出力を使わない。欠落・不完全な履歴や曖昧なマーカーは拒否する。制御コード、失敗完了、区間をまたぐ要求も残す。アプリの入力、区画情報、別イベント、装着、保全、復旧の検査はこの例の外で行う。

<a id="d01-other-requests"></a>
### 制御要求とオープンの記録を全区間で調べる

```bat
target\release\examples\d01_layout.exe --other-requests < collector.stdout.bin
```

[停止境界の検査](#d01-stop-boundary)を通った全履歴から、通常のREAD・WRITE・FLUSHに分類されなかった要求を `other` に送信順で出す。`pair_count` は除外前の全ペア数。マーカーを仮定せず、CREATE・CLEANUP・CLOSEや失敗完了も残す。各行の `submit` と `completion` は同じ要求IDの通番で、別要求のオープンと制御を結び付ける情報はない。

公開制御番号が記録されていれば、`access_bits` はその14～15ビット（0＝任意、1＝読取り、2＝書込み、3＝両方）。番号不明・非制御は `control` ともに `null` で、0とは区別する。[保存25区間の照合](../../docs/evidence/P04.md#dec-control-access)では、照会でも3の例がある。この値から要求元、実ハンドルの権限・共有モード、媒体への作用を推定しない。終了コード4は未認定、2は解析失敗。マーカー内の帰属判定には従来の区間指定を使う。

<a id="d01-record-comparison"></a>
### 保存した2試行のレコード列を比較する

このexampleはCargoのテスト対象に明示登録した。通常の `cargo test --locked` でも、実機にアクセスせず合成記録でマーカー、区画境界、比較処理を検査する。

`d01_layout --compare-records N` は、2つの原アーカイブを順に連結したバイト列を標準入力で受け取る。Nは先頭アーカイブのバイト数（10進）。各アーカイブに独立した上限と終端・欠落・対の監査を適用する。例はPython 3で、既に読み取った2つのbytesを使う。

```python
import json
import subprocess

p = subprocess.run([exe, "--compare-records", str(len(left))],
                   input=left + right, capture_output=True, timeout=15)
if p.returncode != 4 or p.stderr:
    raise ValueError("comparison unavailable")
result = json.loads(p.stdout)
```

`common_prefix` は先頭から一致したレコード数。要求ID、順序、観測した全フィールドを比較する。`equal_records` は末尾まで同数かつ全件一致、`same_archive_bytes` はフレームを含む入力全体の一致を示す。マーカーを抽出する前の比較であり、区間の適格性・試行の独立性・発行元を証明しない。使用時は[実例](../../docs/evidence/P04.md#dec-native-equivalence)のように、試行別の原本目録・アプリ記録・割当・マーカーを別途照合する。

<a id="d01-stop-boundary"></a>
### 収録停止時の追跡対象を調べる

保存済みの単一アーカイブを使う。マーカーや区画位置は不要。次はリポジトリ直下からコマンドプロンプトで実行する例。

```bat
cargo build --release --locked -p cache-probe-core --example d01_layout
target\release\examples\d01_layout.exe --stop-boundary < collector.stdout.bin
```

通常の監査で終端と全記録の対応が確認できた入力に限り、各応答で回収済み件数 `drained` とキュー残数を足す。その時点までに生成された先頭からの件数が `produced` になる。後のDRAINで届いた記録も含め、その位置まで順に再生したときの未完了要求IDが `pending` である。

- `first_closed` は最初にStoppingまたはSealedを観測した応答。`stop` は最初のSTOP応答。先に別の契機で受付が閉じていた場合は異なる。
- `peak_tracked` は要求の記録から完了の記録までの同時追跡件数の最大値。各応答の間も含める。`peak_queued` は回収前の最大滞留レコード数。DRAINは同じロック内で取り出して残数を記録するため、返却件数と残数の和から求められる。
- この実装に固有の追跡64枠・記録256枠、1からの要求ID連番、各DRAINの返却件数が要求上限と回収前件数の小さい方と一致すること、受付終了後に新規の要求記録がないことを検査する。矛盾時は `D01_STOP_INCONSISTENT`。元のv1監査・通常の一覧形式は変えない。
- 一覧を取得できたときは終了コード4、検査できなかったときは2。空の一覧であっても[記録対象外の要求](../../docs/evidence/P04.md#dec-stop-history)やデバイス全体の停止は判断できない。

<a id="d01-partition-window"></a>
### 再フォーマット中の区画内外を照合する

[再フォーマット試行](../../docs/evidence/P04.md#dec-reformat-d7ef51b3)の固定判定器は区画外のWRITEを検出して保留した。派生解析では当該試行の区画とボリュームの両方で確認した開始位置・長さをバイト単位で渡す。

```bat
target\release\examples\d01_layout.exe --partition-window 1048576 50331648 < collector.stdout.bin
```

対象は64 MiBの試験LU。開始・長さは正の4 KiB単位で、56 MiB・60 MiBのREADマーカーと重ならない範囲に限る。各WRITEの `partition.relation` は、全体が区画内なら `inside`、交差しなければ `outside`、一部だけが重なれば `crossing`。論理512バイトのディスク先頭と区画の先頭・末尾への重なりも個別に記録する。時間区分の `phase` は別の値で、区間外のWRITEや失敗完了も除かない。位置は要求の範囲を示す。実際に変化したバイト、要求元や事前停止の成否は判定しない。終了コード4と固定判定の保留を維持する。

`partition.intersection` に、要求と区画が重なる部分の区画相対位置・長さと、[F01の範囲計算](../../crates/cache-types/src/range.rs)による `line_spans` を出力する。キーはライン幅のバイト数、値は0始まりの先頭ライン `first` と本数 `count`。完了バイト数で要求を短くしない。区画と重ならない場合は `null` で、区画外の変更候補として元の要求を保持する。区画をまたぐ場合も外側の扱いは保留する。[要求217](../../docs/evidence/P04.md#dec-reformat-lines)の `line_spans["4096"]` は `first=375, count=9`。

<a id="d01-file-window"></a>
### ファイル操作と重なるWRITEを調べる

`--file-window` の後に開始READ位置、終了READ位置、変更前のデータ開始位置、データ長を十進のバイト数で指定する。位置は同じ試行で検証したディスク相対値を使う。ファイル内オフセットや過去の試行の位置は流用しない。下は[スパースゼロ化試行](../../docs/evidence/P04.md#dec-sparse-3329f122)の保存原本専用の例。

```bat
target\release\examples\d01_layout.exe --file-window 7905280 7921664 6914048 65536 < collector.stdout.bin
```

64 MiB内の連続した旧データ範囲一つと、別ファイルに置いた4 KiBマーカー二つを使う。各値は4 KiB境界に合わせる。`file_window.overlapping_write_ids` には失敗完了やマーカー外も含め、旧範囲と一部でも重なる全WRITEのIDを残す。空の一覧から割当解除や媒体の無変更を判定しない。区画試験の引数なしの動作は維持している。

`file_window.other_request_ids` は、収録全体でP02が通常のREAD・WRITE・FLUSHのいずれにも分類しなかった要求のIDを、要求順にすべて残す。公開制御、内部制御、失敗した操作も含む。これだけでは変更の有無や位置を判定できない。[保存済みのTRIMとスパースの比較](../../docs/evidence/P04.md#dec-other-ids)のように、通常WRITEの重なりと分けて `pairs` の各行と照合する。

<a id="d01-write-read"></a>
### 同じ範囲へのWRITE完了と後続READを区別する

`--file-window` は全区間で指定範囲に重なるREADも `file_window.overlapping_read_ids` に残す。回収されたデータの[停止境界](#d01-stop-boundary)に矛盾がなく、次の条件を全て満たす場合だけ `file_window.ordered_write_read` に両要求のIDを出す。

- 範囲と完全一致するWRITEとREADが各1件あり、ほかに重なるREAD・WRITEがない。全記録で `other_request_ids` は空。
- 両要求は同じIDの完了と対応し、ステータス0で要求長の全量が完了した。
- 開始マーカーの完了 → WRITEの要求・完了 → READの要求・完了 → 終了マーカーの要求、の順で記録された。

ほかの場合は `null` とし、個々の要求・完了と一覧を残す。マーカー不明や不完全な記録は従来どおり解析を中止する。[ビュー解除と読戻しの実測](../../docs/evidence/P04.md#dec-tail1)では `{"write":"7","read":"8"}`。これは上位観測器の順序に限る。アプリ操作との結合、読んだ内容、書戻しの原因、永続性は判定しない。元のUTCによる保留を変更しない。

<a id="d01-readback-clock"></a>
### WRITEの転送前イベントとアプリの読戻し時刻を照合する（#118）

`--readback-clock N` を `--file-window` の前に付ける。対象は、共有ビューの変更後に両隣のガードと対象の4 KiBを読んだ試行。標準入力は元のネイティブ記録Nバイトと、それに続くUTF-8のJSON一つ。各入力の上限は1 MiB。区間指定と元の記録だけで確定する[要求順序](#d01-write-read)は、時計の判定が保留でも残す。新規の収録やETLの公開は不要。

```text
cargo test --offline --locked -p cache-probe-core --example d01_layout clock::tests
cargo build --release --offline --locked -p cache-probe-core --example d01_layout
```

[合成入力](../../crates/cache-probe-core/examples/d01_layout/synthetic.json)の相手はテストの `readback_fixture()`。実記録のIDと混用しない。保存済みのネイティブ記録を `native`、同じ試行から検証・抽出したJSONを `metadata` として、両方ともバイト列で渡す例を示す。

```python
result = subprocess.run(
    [exe, "--readback-clock", str(len(native)),
     "--file-window", "7905280", "7921664", "6914048", "4096",
     "--partition-window", "1048576", "65011712"],
    input=native + metadata, capture_output=True, check=False,
)
```

- 抽出側で試行・対象・ブート、割当とファイルID、前後の内容、各操作の成功、収録の所有、全ファイルの順序・サイズ・ハッシュを確認する。実際の割当からマーカーと対象位置を求める。例の数値は[当該試行](../../docs/evidence/P04.md#dec-tail1)だけに適用する。
- `boot` は準備・対象照合・アプリで照合した同じゲスト起動の値。`app` にはQPCの種別1と周波数、両マーカー、対象の位置と読取り長、収録器の開始・終了UTC、変更終了・対象READ開始／終了・終了マーカー開始の各QPCとUTCを入れる。UTCはFILETIMEと同じ100 ns単位に統一する。
- `trace_count` は目録の件数。`traces` は空の末尾ファイルも含めて連番で渡す。各ETLの時刻範囲、最初のコールバックの生QPC、時計種別と周波数、欠落数、対象イベント数を記録する。従来の抽出処理で通常デコードと生時刻デコードの全WRITEをセッション・要求IDで一意に対応付け、他のフィールドが一致する行だけを組にする。不一致や抜けがあれば入力を確定しない。
- 照合側は全WRITEの一致、前後ガードの順序と各イベントの時刻変換も検査する。変換が100 ns単位で正確に一致しない場合は丸めず保留。外部で取得した値の真正性はこのツールだけでは確定しない。

`readback_clock.relation` は `inside_read`、`before_read`、`after_read`、`indeterminate` のいずれか。比較した境界の前後1 tick以内、対象不明、時計の欠落や不一致では重なりを認定しない。`utc_lifecycle` は変更終了と終了マーカー開始の間にイベントが入るかを別に示す。元の固定判定は変更しない。`causation` は常に `not_established`。終了コード4は未認定の解析結果、2は引数・入力サイズ・ネイティブ記録などの解析エラーである。

<a id="d01-file-lines"></a>
### 同じ試行のファイル割当と区画から失効範囲を照合する

`--file-window` の後に `--partition-window` と区画の開始・長さを追加すると、指定データと全WRITEの両方を区画相対のラインに換算できる。次は[以前の通常ファイルのゼロ化](../../docs/evidence/P04.md#dec-late-writes)（e88afea82b）の原本に限る。

```bat
target\release\examples\d01_layout.exe --file-window 7905280 7921664 6914048 4096 --partition-window 1048576 65011712 < collector.stdout.bin
```

指定データは区画に完全に収まる必要がある。マーカーはデータ範囲と重ねない。ファイル内のマーカーは区画内でもよい。区画だけを指定する従来の形式では、予約済みの二つのREAD位置と区画を分離する条件を維持する。

`file_window.partition_relative.line_spans` は指定データ、各WRITEの `partition.intersection.line_spans` は要求範囲に対応する。バイト範囲が隣接していても同じラインを共有し得る。`overlapping_write_ids` はバイト単位の重なりだけを示す。別範囲のWRITE、マーカーをまたぐ要求、終了後の要求、未分類の制御も `pairs` で確認する。履歴の終端と有効範囲を区別し、失効や処理の因果関係をこの出力だけで認定しない。

<a id="d01-trim-sdk"></a>
## Windows SDKのDSM入力検査を再現する（#116）

[ホスト用の合成入力](host/dsm_trim_sdk.c)で、SDKの `DeviceDsmValidateInput` が確認する範囲を調べる。x64用のVisual Studio開発者環境とWindows SDK 10.0.26100.0を使う。以下はリポジトリのルートにいるPowerShellから、空の一時フォルダーでビルドする例。管理者権限、実デバイス、ドライバーは不要。

```powershell
$source = (Resolve-Path -LiteralPath 'experiments/stack-trace/host/dsm_trim_sdk.c').Path
$out = New-Item -ItemType Directory -Path (Join-Path $env:TEMP ([guid]::NewGuid().ToString('N')))
Push-Location -LiteralPath $out.FullName
try {
    cl.exe /nologo /std:c17 /W4 /WX /MT /GS /O2 /showIncludes /Fe:trim-sdk.exe $source
    if ($LASTEXITCODE) { throw 'SDK compile failed' }
    .\trim-sdk.exe
    if ($LASTEXITCODE) { throw 'Unexpected DSM validation result' }
} finally {
    Pop-Location
}
```

使用した `ntddstor.h` のパスと版を確認する。13行のうち `whole-list`、`no-range`、`short-table` の3行は `sdk=0`、ほかは `sdk=1`。結果は[構造検査の比較](../../docs/evidence/P04.md#dec-dsm-shape)に限定する。別版で違いが出たら差分と対象版を記録する。このテストはP04の非公開ヘッダーを必要とせず、同版の40バイトの診断値を再生成するものではない。

## 証拠matrixの埋め方

[coverage](../../docs/contracts/io-coverage.md)の各行ごとに、workload API/handle type、期待される候補経路、実測filter/stack、range translation、forward/completion、欠落counter、rollback結果を記録する。buffered/paging/raw、DSM、zero/offload、ATA/SCSI/protocol、layout/format、BypassIO、lifecycle、no-target/OS diskを省略しない。

各caseの判定はPASS / FAIL / UNSUPPORTED / NOT RUN / UNOBSERVED。UNSUPPORTEDとNOT RUNはPASSではない。coverageの穴は対象縮小・activation拒否・方式変更で処理し、期待値を消さない。

保存metadata: source commit、probe hash、exact SDK/WDK/compiler、OS build、匿名environment ID、geometry/sector pair、stack、許可scopeへの参照、実行case/seed、reproducer、result、未実施、reviewer。実disk内容をpublic artifactに入れない。

## D01の受入

全mutation classを捕捉/拒否できる裏付け、実際のfilter位置、global registrationの影響、drain/再開・復旧の証拠を独立reviewする。それまでD01はpending。D04等のblocked依存を資料だけで解禁しない。
