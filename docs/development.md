# 開発ハーネス

[エージェントの作業手順](../AGENTS.md) · [設計](README.md) · [検査スクリプト](../tools/harness.py)

リポジトリのルートから実行する。Python 標準ライブラリで Cargo、Clippy、LLVM、Rust の構文解析器、xiryu を呼び出す。Rust の製品コードに開発ツールの依存は追加しない。

## BoDD の進め方

検査器の Phase A では単一パッケージの Cargo workspace に [公開契約と式の構築](../src/lib.rs) を置き、適合テストを確定した。Phase B で [`src/engine/`](../src/engine/) に探索を実装した。[BoDD マニフェスト](../bodd.toml)では公開契約、[適合テストと起動部](../tests/conformance.rs)、仕様と Cargo の構成を固定範囲とし、`src/engine/` だけを置き換え対象とする。

1. **Phase A — 境界と適合テストを決める。** 未決事項は `[Q1]`、`[Q2]` のように明示する。型、エラー、`trait`、必要な副作用の窓口と、状態・副作用・操作順をどこで観測するかを決める。適合テストは実装から独立させ、期待値を要求や不変条件で根拠づける。テスト起動部を用意し、実装は空のスタブにとどめる。未決事項を解消し、適合テストの未実装箇所がなくなったら、固定するパス、変更対象の実装パス、基準コミットを確定する。
2. **Phase B — 固定した境界に対して実装する。** 別の作業コンテキストで、境界、適合テスト、起動部を固定したまま対象実装だけを書く。基準コミットからの差分と未追跡ファイルを調べ、変更が対象実装に収まることを確認する。Phase A で用意した起動部で対象の適合テストを実行し、対象が 1 件以上で、実行漏れや無視がなく全件成功したことを結果で確認する。あわせて `python3 tools/harness.py rust` の成功を確認する。
3. **Phase C — 必要に応じて接続を検証する。** 検証済みの実装を呼び出し側に接続し、統合テストで境界をまたぐ振る舞いを確認する。

仕様の不足や矛盾は `SPEC_GAP`、適合テストの欠陥は `TEST_GAP` として Phase A に戻す。依存ツールの不足などの環境障害は `ENV_ERROR` として扱う。Stop フックの `all` は通常の検査を実行する。境界が固定されていることと対象の適合テストの成功件数は Phase B で別途確認する。

たとえば検査器では、[意味論](checker.md#意味論)に沿って初期状態のラベルを読み、[反例を再生する契約](checker.md#反例を再生する)に沿って周期を閉じる最後の操作まで再生できることを適合テストにする。探索アルゴリズムは実装側に置く。xiryu の要求 ID と宣言は、[仕様からテストへの変換規則](spec-to-test.md)に沿って Rust のテスト関数と観測先に結び付ける。

## 検査器の適合テスト

`cargo test --test conformance` で、独立評価器との照合、反例の再生、探索上限、配送例などの適合テストを実行する。通常の `cargo test` には検査器の単体テスト、適合テスト、[利用例](../README.md)の doctest が含まれる。Stop フックは `python3 tools/harness.py all` でこれらと配送例の仕様検査を実行する。

Phase A では、探索を呼ばずに独立評価器を単独で実行し、適合テストのコンパイルを次のコマンドで確認した。

```sh
cargo test --test conformance oracle::
cargo test --workspace --no-run
```

## コマンド

| 目的 | コマンド |
|---|---|
| 変更中の短い確認 | `python3 tools/harness.py --quick` |
| 配送例と Rust 本体を検査 | `python3 tools/harness.py` |
| Rust 本体だけを検査 | `python3 tools/harness.py rust` |
| 配送例だけを検査 | `python3 tools/harness.py example` |
| ハーネスの回帰試験 | `python3 -B tools/test_harness.py -v` |
| Stop フックの回帰試験 | `python3 -B tools/test_stop_hook.py -v` |

引数なしは `all`。各対象に `--quick` を指定すると複雑度とカバレッジの計測を省く。結果は標準出力に JSON、失敗の説明は標準エラーにも出す。保存する場合は `target/` など追跡対象外の場所に置く。

**まず `scope` と `metrics_target` を読む。** 現在の `all` は配送例の通常検査と本体の詳細検査を選び、測定対象は `crate`。数値は合算しない。ルートに Cargo.toml と src/ がない設計段階では、`all` の `crate.status` は `not_implemented` で、測定対象は `example`。ルートに src/ があるのに Cargo.toml がなければエラーにする。本体の合否を求める自動処理では `rust` を指定する。

## Codex のターン終了時に自動検査する

[プロジェクトの Stop 設定](../.codex/hooks.json)を使うには、Codex でこのプロジェクトを信頼する。フックを初めて使うときと設定が変わったときは、`/hooks` でコマンドを確認して信頼する。詳しくは [Codex のフック](https://learn.chatgpt.com/docs/hooks)を参照。

変更の有無にかかわらず、プロジェクトで作業する Codex の親ターンの終了時に `python3 tools/harness.py all` を実行する。設定するフックはプロジェクトの `Stop`。サブエージェントの終了や Git の操作をトリガーにはしない。

フックは最新の実行の標準出力を `target/harness/last.json` に保存する。失敗時はターンの終了を一度止める。レポートを確認し、リポジトリのルートで `python3 tools/harness.py all` を手動で再実行する。解消できない場合は失敗の内容を報告する。フックが終了を止めたあとの再入時は、自動検査を省く。手動実行の結果は標準出力に出て、フックのレポートは更新されない。

## 準備

動作確認環境は Python 3.13、Rust 1.99.1、xiryu 0.15.0。Python は 3.10 以上を想定する。配送例には [xiryu](https://caphtech.github.io/xiryu/ja/) と組み込みの `state_machine` が必要。Rust 本体のみの検査では xiryu を起動しない。

```sh
rustup component add rustfmt clippy
xiryu --version
python3 tools/harness.py example --quick
```

詳細検査では次のツールも使う。導入済みなら再インストールは不要。解析器は `target/harness/tools/bin/` を優先し、次に PATH を探す。ローカルに入れた解析器は `cargo clean` で消えるため、別途 PATH にあるものも利用できる。

```sh
rustup component add llvm-tools-preview
cargo install --locked --version 0.8.6 cargo-llvm-cov
cargo install --locked --version 0.0.25 --root target/harness/tools --debug rust-code-analysis-cli
python3 tools/harness.py example
```

ハーネス自身がツールを自動インストールすることはない。Cargo が実行時に作成するビルド成果物と一時ファイルの書き込みには権限が必要。

## 検査の流れ

### 配送例

[配送例](delivery.md)の DSL、反例 JSON、Rust の `apply` と独立した遷移テストを読み取り、一時ディレクトリで次の検査を行う。コードブロックの欠落や重複は失敗にする。設計中の API をモックして時相論理テストの成功を作らない。

| xiryu の対象 | 期待する判定 | 終了コード |
|---|---|---:|
| 正常仕様の `ltl_complete` | VERIFIED | 0 |
| 再試行が続くようにしたコピー | VIOLATION | 1 |
| 受付操作を取り除いたコピー | VACUOUS | 3 |
| 正常仕様に再試行の反例を入力 | INVALID_TRACE、3 手目 | 5 |
| 再試行版に同じ反例を入力 | PROPERTY_VIOLATED | 1 |

故障例は判定と終了コードの両方が一致して初めて検査成功。VACUOUS は故障版で検出すべき検査不能の状態を表す。正常仕様では許さない。仕様検査と Rust の遷移表テストを個別に実行する。後者は仕様から人が確認した期待表に対し、4 状態 × 3 操作を **1 件の Rust テスト** で照合する。仕様と対応表の自動同期は行わない。

### Rust

対象の Cargo ルートで次を順に実行する。途中で失敗したら停止する。

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-features --all-targets -- -D warnings
cargo test --workspace --all-features
```

テスト数は標準 libtest の要約を集計し、成功 0 件、全件無視、集計不能を合格にしない。通常の cargo test が実行する doctest も件数に含む。特定テストの実行は名前指定の結果でも確認する。feature が排他的になった場合は組み合わせ別に検査する設計へ見直す。

詳細検査はさらに `cargo metadata --no-deps` で対象を特定し、rust-code-analysis-cli と `cargo llvm-cov --workspace --all-features --json --summary-only` を実行する。後者は計測用のビルドとテストを別途行う。

## 定量値の意味

| 出力 | 何を数えるか |
|---|---|
| `tests.passed / ignored / filtered` | テスト実行ごとの件数を合算。検査した状態数とは別 |
| `complexity.files / physical_lines / functions` | ソースファイル数、解析器の PLOC の合計、解析器が function と分類した箇所の数 |
| `complexity.max.lines` | 開始行と終了行を含む最長の関数。場所と名前を併記 |
| `complexity.max.cyclomatic` | 関数ごとに解析器が算出した循環的複雑度の最大値。分岐の多い箇所を特定する |
| `complexity.max.cognitive` | 関数ごとの認知的複雑度の最大値。条件や入れ子の見直しに使う |
| `coverage.lines / functions / regions` | LLVM が記録した実行済み数、対象数、割合。ファイルごとの率を平均せず、分子と分母を合算 |
| `coverage.unreported` | ソースにあるが LLVM のレポートに現れなかったファイル。分母に含まれないため個別に確認 |

対象は workspace メンバーの `src/**/*.rs`。別ディレクトリの tests/、examples/、build.rs は含めない。src/ 内のテストや条件付きコードは構文解析の対象で、LLVM の分母とは異なる。構文解析はマクロ展開前であり、LLVM の領域カバレッジは分岐網羅率ではない。LLVM の対象数が 0 なら失敗。未報告のファイルがある場合、表示された率をコード全体の網羅率として扱わない。

### 閾値を指定する例

```sh
python3 tools/harness.py example --min-lines 100 --max-cyclomatic 6 --max-cognitive 1
```

これは配送例で境界値を試すコマンド。プロジェクト共通の数値基準は未設定。指定した項目はそれぞれ個別に判定し、下限・上限ちょうどは許す。`--quick` と閾値の併用は拒否する。実装の着手前後で同じ対象・条件の測定を比較し、複雑度の増加や未実行の分岐が要求にどのように影響するかを調べる。

終了コード 0 は選択した検査がすべて成功、1 は検査失敗または外部コマンドの予期しない終了、2 は引数・実行環境・出力形式などのエラー。xiryu の終了コードと区別する。JSON の `status` だけで本体実装の有無や [2,280 件の独立評価](checker.md#検証計画) の実施状況は判定できない。
