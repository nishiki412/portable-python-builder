# Portable Python Builder

`portable-python-builder` は、配布先 PC に Python をインストールせずに使えるポータブル Python バンドルを作成する CLI です。  
`astral-sh/python-build-standalone` の `install_only` ビルドを取得し、必要な wheel を同梱して、展開するだけで動くディレクトリと zip を生成します。

バイナリ名は `ppb` です。

## 主な機能

- 対話式ウィザードによるポータブル Python 環境の作成
- Python バージョンと配布先 OS / CPU を指定してランタイムを取得
- `python-build-standalone` のリリースタグ固定、または最新リリースの自動解決
- wheel の事前インストール、または wheelhouse 形式での同梱
- Windows 用 `.bat` または Unix 用シェルランチャの生成
- zip アーカイブの生成
- ダウンロード済み PBS アーカイブのキャッシュ

## 前提

- Rust / Cargo
- ビルド側 PC の Python 3 と pip
- インターネット接続

依存パッケージの同梱にはホスト側の `python3 -m pip` または `python -m pip` を使用します。配布先向け wheel が存在しないパッケージはビルドに失敗します。

## インストール

```sh
cargo build --release
```

生成された CLI は次の場所にあります。

```sh
./target/release/ppb
```

開発中は `cargo run --` 経由でも実行できます。

```sh
cargo run -- init
cargo run -- build
```

## 使い方

### 対話式で作成

```sh
ppb wizard
```

`wizard` は対象 OS、CPU、Python バージョン系列、用途別プリセット、追加パッケージ、出力形式を順に選択し、`ppb.toml` を生成してビルドを開始します。

無引数の `ppb` は対話式を開始せず、短いコマンド案内を表示します。

### 1. 設定ファイルを生成

```sh
ppb init
```

カレントディレクトリに `ppb.toml` が作成されます。既に同名ファイルがある場合は上書きしません。

出力先を指定する場合:

```sh
ppb init --output my-ppb.toml
```

### 2. 設定を編集

最小構成の例です。

```toml
[bundle]
name = "myapp-python"
output_dir = "./dist"

[python]
version = "3.12.7"
target = "x86_64-pc-windows-msvc"
release_tag = ""

[dependencies]
mode = "preinstall"
requirements = [
    "requests==2.32.3",
]

[wrapper]
name = "python"

[archive]
format = "zip"
```

### 3. バンドルを作成

```sh
ppb build
```

設定ファイルを指定する場合:

```sh
ppb build --config my-ppb.toml
```

キャッシュを使わず PBS アーカイブを再ダウンロードする場合:

```sh
ppb build --no-cache
```

成功すると、設定例では次の成果物が生成されます。

```text
dist/
  myapp-python/
    python/
    python.bat
  myapp-python.zip
```

Unix 系 target の場合、ランチャは拡張子なしの実行可能シェルスクリプトになります。

## コマンド

```sh
ppb init [--output ppb.toml]
ppb build [--config ppb.toml] [--no-cache]
ppb wizard [--output ppb.toml]
ppb list-releases [--limit 5]
```

`list-releases` は `python-build-standalone` の最近のリリースを表示します。

```sh
ppb list-releases --limit 10
```

## 設定項目

### `[bundle]`

| 項目 | 説明 |
| --- | --- |
| `name` | 出力ディレクトリ名と zip 名のベース |
| `output_dir` | 成果物の出力先 |

### `[python]`

| 項目 | 説明 |
| --- | --- |
| `version` | CPython バージョン。`3.12.7` のような `X.Y.Z` 形式 |
| `target` | 配布先 target triple |
| `release_tag` | PBS リリースタグ。空文字列なら最新リリースを使用 |

サポート対象 target:

- `x86_64-pc-windows-msvc`
- `x86_64-unknown-linux-gnu`
- `aarch64-unknown-linux-gnu`
- `x86_64-apple-darwin`
- `aarch64-apple-darwin`

### `[dependencies]`

| 項目 | 説明 |
| --- | --- |
| `mode` | `preinstall` または `wheelhouse` |
| `requirements` | インラインで指定する requirements |
| `requirements_file` | 外部 requirements ファイルへのパス |

`preinstall` は wheel を `site-packages` に展開し、配布先でそのまま import できる状態にします。  
`wheelhouse` は `wheels/` ディレクトリに wheel を集めます。

`requirements` と `requirements_file` は併用できます。

```toml
[dependencies]
mode = "wheelhouse"
requirements = ["requests==2.32.3"]
requirements_file = "requirements.txt"
```

### `[wrapper]`

| 項目 | 説明 |
| --- | --- |
| `name` | 生成するランチャ名 |
| `entry_script` | 任意。指定すると REPL ではなくそのスクリプトを起動 |

`entry_script` はバンドルルートからの相対パスで指定します。

```toml
[wrapper]
name = "run"
entry_script = "app/main.py"
```

### `[archive]`

| 項目 | 説明 |
| --- | --- |
| `format` | `zip` または `none` |

`none` を指定すると、展開済みディレクトリだけを残して zip 生成をスキップします。

## キャッシュ

PBS アーカイブは次の優先順位で決まるディレクトリにキャッシュされます。

1. `PPB_CACHE_DIR`
2. `$HOME/.cache/ppb`
3. `./.ppb-cache`

キャッシュを無視して再取得したい場合は `ppb build --no-cache` を使用してください。

## 注意点

- クロスビルドでは配布先 Python 自体はビルド側で実行しません。
- 依存解決は pip に委譲し、sdist へのフォールバックは許可しません。
- 対象プラットフォーム向け wheel が公開されていないパッケージは同梱できません。
- 既存の出力ディレクトリはビルド時に削除して再作成します。

## 開発

```sh
cargo fmt
cargo test
cargo run -- --help
```
