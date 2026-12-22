# D01 #113　停止中の親READと子I/Oの証拠

[全体報告（#3）](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/3#issuecomment-7908943928) · [#113 のレビュー依頼](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/113#issuecomment-7908925573) · [引き継ぎ](D01-HANDOFF-204.md) · [Windows検証表](D01-WINDOWS-EVIDENCE.md)

**レビューで決めたいのは、どの資源を何の確認後に返せるか。** ここでの「結果反映」はモデル内の状態更新を指す。パイプ試験の第4列も生成側では模擬判断の `job.lower`。Windowsでの親返却、変更転送の許可、物理SSD領域の再利用はそれぞれ未証明。D01と後続ゲートは未受入。

## 今回の再審査

1. [停止完了と先行FLUSH](../../docs/handoff/d01-113-drain-cut.md)　同じ親2件の結果でも、先行FLUSHの終端が違えば結論が変わる。[変更直前の照合](tests/flush_boundary/pair108.rs#L58)と[同じ長さの2履歴](tests/flush_boundary/pair108.rs#L271)を比較する。
2. [期限と終端用の余力](../../docs/handoff/d01-113-expiry-review.md)　専用枠の回収後も受付を閉じるケースと、FIFOが空でも終端用の1枠を残すケースを[比較コード](tests/flush_boundary/pro_policy.rs)で確認する。
3. [正式条件との対応とWindows試験案](../../docs/handoff/d01-113-pro.md)　合成の成立に必要な前提と、実際の親返却・所有権移転・物理領域再利用の証拠を分ける。

## 初回の差分

1. [195の期限分岐](tests/flush_boundary/join195.rs#L7) → [193の結果反映](tests/flush_boundary/join193.rs#L21) → [190の専用枠](tests/flush_boundary/join190.rs#L5)。期限前には `processed` の検査がない。195が元から試すのは期限同時と期限後だけ。
2. [218](tests/flush_boundary/probe218.rs) は期限前に `processed=false` でも専用枠返却・結果反映・待機列再開が各1回起きることを固定。[219](tests/flush_boundary/probe219.rs) は親ID・世代・発行IDの一致する処理済み証拠を別に要求する比較案。証拠が届かなければ枠を保持し列が止まる。[218の値](results/probe218.csv)・[219の推移](results/probe219.csv)。
3. [180の処理済み記録と親通知](tests/flush_boundary/join180.rs#L115)、[184の失効後の遅延作用](tests/flush_boundary/join184.rs)、[191の二経路競合](tests/flush_boundary/join191.rs) と比較する。対象の資源、直列化、待機解除に必要な証拠が異なる。通し番号は診断用の識別子で、各実験が同じ実行系に接続されているとは限らない。
4. [208の見落とし](pipe/pipe-population208.ps1) と [209の照合](pipe/pipe-population209.ps1) は、親申告だけから全子終端を決める危険を示す。[前提と限界](pipe-population209.md)。[217](D01-PIPE-ALIAS-217.md) は実記録で不足する親子の領域対応。

## 再現（オフラインのホスト試験）

リポジトリ直下から実行する。Python 3.10以上、PowerShell 7、リポジトリ指定のRust、ローカルにあるCargo依存が必要。Windowsでは通常のRust用リンカーも必要。管理者権限、VM、ドライバー、デバイス操作は使わない。

```sh
cd experiments/d01-stop-review
python -I -B test_review.py
python -I -B check_review.py
# 個別に確認する場合
python -I -B prepare.py
cargo test --offline --locked --test flush_boundary processed_boundary218 -- --show-output
cargo test --offline --locked --test flush_boundary delayed_processing219 -- --show-output
cargo test --offline --locked
pwsh -NoProfile -File ./check-pipe.ps1
cargo fmt --all -- --check
```

- [prepare.py](prepare.py) は比較元 #140 にある [expected()](../d01-ntfs-veto/check_source_owner.py#L17) から両方の期待列を生成する。出力はこの実験の `target/public-inputs/` のみ。採取プログラムのビルドや実行はしない。196〜198の公開再生はこの生成データを使う。保存原本の再検証にはならない。
- [check-pipe.ps1](check-pipe.ps1) は197の内部検査と198〜216の対象スクリプトを実行する。後者は[保存した合成結果](results/)とも比較する。214は213の公開結果を使う。合成例の正解を示す列と判定器の入力は各コードで区別する。
- [tests/stop](tests/stop/offline.rs) は発行権と停止の有限モデル。[tests/flush_boundary](tests/flush_boundary.rs) は部分反映、順序、返却、再開の対照群。[fixtures](fixtures/) はテストが読み込む合成CSV。ログ件数は独立試行の数ではない。上流のCSVを使う試験もあるため母集団を合算しない。
- 実験は独立したCargoワークスペース。元のホスト再生器のうち取消実験105で差分がある [replay](src/replay.rs)、[policy](src/replay/policy.rs)、[oracle](src/oracle.rs) は隔離したコピーを使用し、他の共通コードは比較元のファイルを参照する。ルートの製品コード・マニフェスト・CIには登録していない。218・219は比較のため、共通の195を直接参照する。単独版で重複していた定義は収録していない。

## ローカルの検証結果

Rust 1.99.1で [検査スクリプト](check_review.py) を使う。flush_boundary 251件、stop 98件の登録名と実行結果、無視・除外ゼロ、PowerShell必須19本を照合する。Clippyは引数過多18件、未使用4件を上限に各種別の増加を検出する。種類内で相殺された変化までは検出しない。[異常対照](test_review.py)は12件。ルートCIの成否と独立実験の結果は別に扱う。

## 証拠の範囲

公開版では個人環境の起動スクリプト、採取原本、ビルド出力、実測用の識別情報を除外した。比較元には既に[通常パイプの実験](../d01-ntfs-veto/source_owner.c)がある。実測時の生成バイナリと同版かは未照合。収録時の実体やWindowsの並行実行上の保証は、期待列・合成試験から導けない。
