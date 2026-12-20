# コードベースマップ

仕様変更時は利用者向けの [README](../README.md)、[Wiki の原稿](wiki/README.md)、画面の [デザイン基準](../DESIGN.md) を該当範囲で更新する。検証手順は [testing](testing.md)、変更操作の安全条件と分離の理由は [operations](operations.md) を参照。Rust の「同居」はリンク先のテストモジュールを指す。

| 作業 | 入口から追う順序 | 回帰テスト |
|---|---|---|
| CLI と JSON | [main](../src/main.rs) → [引数・分岐](../src/cli.rs) → [NxcCore](../src/core.rs) → [計画表示](../src/cli/output.rs)。[JSON パーサー](../src/command/parser.rs) も Command を返す。受信口はない | [終了コード](../tests/cli.rs)、[JSON](../src/command/tests.rs)、core 同居 |
| 変更と認証 | [InstallButton](../frontend/src/components/InstallButton.tsx) → [Tauri の入力検証・排他とコマンド登録](../frontend/src-tauri/src/lib.rs) → [導入 API](../src/lib.rs) → NxcCore。 [検証](../src/validator/) → [辞書解決](../src/resolver/) → [計画](../src/planner/planner.rs) → [実行と検証](../src/executor/executor.rs) | [導入](../frontend/src/components/InstallButton.logic.test.mjs)、Tauri 同居、[実行](../src/executor/tests.rs) |
| 設定と復旧 | [保存済み Discovery](../src/nixos/discovery/context.rs) → [宣言と書込可否](../src/nixos/config.rs) → [編集](../src/nixos/module.rs)・[原子的書込](../src/nixos/writer.rs)。[専用モジュール](../src/nixos/dedicated.rs) が import と復元順、[index](../src/nixos/dedicated/index.rs) がステージ状態を扱う | 各ファイル同居。index の途中失敗は dedicated 同居 |
| GUI 検索・詳細 | [Discover](../frontend/src/pages/Discover.tsx)・[AppDetail](../frontend/src/pages/AppDetail.tsx) → [検索と詳細取得](../frontend/src/catalog/search.ts) → Tauri → [索引・順位・キャッシュ](../src/nixos/catalog.rs) → [ページと制約](../src/nixos/catalog/page.rs) → [Nix 評価](../src/nixos/provenance.rs) | [画面状態](../frontend/src/pages/discover-search-state.test.mjs)、[検索キャッシュ](../frontend/src/catalog/search-cache.test.mjs)、catalog と page 同居、[可否判定](../tests/package-availability.nix) |
| 導入状態と削除 | [共有状態](../frontend/src/lib/app-state.tsx) → Tauri → [実システム](../src/nixos/system.rs)・[宣言との区別](../src/nixos/application.rs)。[Installed](../frontend/src/pages/Installed.tsx) → list_installed / remove_app → [一覧と削除前再照合](../src/nixos/installed.rs) | [状態](../frontend/src/lib/package-state.test.mjs)、[取得待ち](../frontend/src/pages/discover-package-state-queue.test.mjs)、installed 同居 |
| アイコン | [AppIcon](../frontend/src/components/AppIcon.tsx) → [候補切替](../frontend/src/components/app-icon-logic.ts)・[診断](../frontend/src/components/app-icon-diagnostics.ts)。Tauri → [解決・refresh](../src/nixos/appstream.rs) → [XML](../src/nixos/appstream/metadata.rs)・[テーマ](../src/nixos/appstream/theme.rs)・[永続化](../src/nixos/appstream/persistent.rs) | [表示](../frontend/src/components/AppIcon.logic.test.mjs)、appstream と metadata、persistent 同居 |

## 正本と生成物

- おすすめの [対応表](../frontend/scripts/recommendation-package-map.json) → [更新スクリプト](../frontend/scripts/update-recommendations.mjs) → [同梱ランキング](../frontend/public/data/recommendations.json)。別途 [手編集の表示データ](../frontend/src/catalog/recommendation-fallback-data.ts) → [カード変換](../frontend/src/catalog/recommendation-fallback.ts) → [オフラインのテスト](../frontend/src/catalog/recommendation-fallback.test.mjs)。
- [flake.nix](../flake.nix) が CLI と GUI のパッケージ、AppStream データを定義する。[Tauri 設定](../frontend/src-tauri/tauri.conf.json) と [ビルド手順](../frontend/package.json) を確認する。ランチャー画像の正本は [SVG](../frontend/src-tauri/icons/nxc-app.svg)。生成アイコンは [検査スクリプト](../frontend/scripts/check-tauri-icons.mjs) で確認する。
