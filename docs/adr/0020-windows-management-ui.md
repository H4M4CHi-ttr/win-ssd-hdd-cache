# ADR-020　Windowsの管理画面にeguiとeframeを使う

2026-12-13 JST 採択。対象は将来の非特権GUIです。[ADR-006・008](../decisions.md)のうち、画面にTauriを使うという指定を更新します。CLIと管理サービスの開発を優先し、GUIは後段に置きます。

## 画面で扱う情報と操作

最初の画面では、キャッシュの状態、読み取りの統計、エラー、診断結果を表示します。準備、有効化、無効化、解除の操作は、管理サービスが安全に扱えるようになってから追加します。既存のGUI実装や、Webコンテンツを表示する要件はありません。

[既存の状態型](../../crates/cache-types/src/status.rs)は7状態を区別し、カウンターを `Option<u64>` で保持します。例えば、ヒット数の未取得と0回では、利用者が判断できることが異なります。Rustの画面なら、この区別を表示まで保ったまま、カウンターの最大値も整数で扱えます。

## Tauriとeguiの比較

| 判断材料 | TauriとVue・TypeScript | eguiとeframe |
|---|---|---|
| 画面の構成 | HTMLのフォームやCSSで複雑なレイアウトに対応しやすい | 状態一覧と確認画面をRustで実装できる |
| データの受け渡し | WebViewに渡すときも、64ビットのカウンターを十進文字列のまま保つ必要がある | Rust内で検証済みの表示用の値を扱える。サービスとの通信仕様は別途必要 |
| Windowsでの保守 | Windows 11には[WebView2](https://v2.tauri.app/reference/webview-versions/)が標準で入っている。Web側の依存関係、[コマンド権限](https://v2.tauri.app/security/capabilities/)、CSPも管理する | [eframe](https://docs.rs/eframe/latest/eframe/)でネイティブアプリを構成する。描画方式、フォント、アクセシビリティと更新時の互換性を確認する |

今回の画面なら、WebView向けのコマンドとデータ変換を増やさずに済む利点が大きいと判断しました。実行速度、メモリ使用量、配布サイズは比較していません。

## 実装時に守る境界

- GUIは一般ユーザーの権限で動かします。CLIと同じバージョン管理されたIPCを使い、認可と実行直前の対象確認は[管理サービス](../security-and-distribution.md)が行います。[オフラインJSON](../contracts/host-formats-v1.md)の形式は維持します。Rustのメモリ配置を通信仕様に流用しません。
- eguiは[1フレーム内に複数回の描画処理](https://docs.rs/egui/latest/egui/struct.Options.html#structfield.max_passes)を行う場合があります。描画と管理要求の送信を分けます。例えば無効化の応答を待つ間に再描画しても、要求を再送しません。接続を失った場合は、サービスで結果を確認できるまで未確定と表示します。
- [日本語フォント](https://github.com/emilk/egui#can-i-use-egui-with-non-latin-characters)の利用条件と取得方法を確認し、[AccessKit](https://github.com/emilk/egui#what-about-accessibility-such-as-screen-readers)を含めて実際のWindows画面で確かめます。文字の欠落やフォーカスの見えづらさで対象を取り違えないよう、警告と対象識別情報を小さな画面でも検査します。

## 検証と再検討

[U01](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/44)で依存の版、描画方式、フォントと操作権限を固定します。[U02](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/47)で読み取り専用画面を検証し、[U03](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/49)で管理操作を確認します。[D06](https://github.com/H4M4CHi-ttr/win-ssd-hdd-cache/issues/19)を含む既存の前提と受入状態は維持します。

日本語の警告、キーボード操作、支援技術、対象環境での描画に問題があり、eguiで解消する負担が大きい場合は、同じ操作と入力でTauriを再評価します。GUIは未実装です。GPT-6.3 Astraによる独立レビューの対象は設計の選択と権限の境界です。実画面の検証はこれから行います。
