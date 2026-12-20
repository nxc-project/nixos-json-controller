export function specialInput(value: string) {
  return value === ":dev" || value === ":starter" || value === ":nya"
    ? value
    : null;
}

// Preserve the distinction between a literal search and a reserved input in URLs.
export function searchInput(value: string) {
  return specialInput(value.trim()) ? value : value.trim();
}

export const collections = {
  ":dev": {
    title: "開発環境を整える",
    items: [
      ["git", "バージョン管理", "コードの変更を記録し、チームで共有します。"],
      [
        "neovim",
        "コード編集",
        "ターミナルでコードを書き、素早く編集できます。",
      ],
      ["tmux", "ターミナル", "複数の作業を分割し、切断後も再開できます。"],
      [
        "sqlitebrowser",
        "データベース",
        "SQLite のテーブルを画面で確認し、SQL を試せます。",
      ],
    ],
  },
  ":starter": {
    title: "はじめに揃えるアプリ",
    items: [
      [
        "firefox",
        "ブラウザ",
        "ウェブサイトを開き、よく使うページを保存できます。",
      ],
      [
        "kdePackages.kate",
        "テキスト編集",
        "メモや設定ファイルをタブで並べて編集できます。",
      ],
      [
        "file-roller",
        "圧縮・展開",
        "ZIP ファイルを開いたり、複数のファイルをまとめたりできます。",
      ],
      ["fsearch", "ファイル検索", "名前の一部から目的のファイルを探せます。"],
    ],
  },
} as const;
