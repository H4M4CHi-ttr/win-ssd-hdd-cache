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
