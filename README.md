# Tokimori

有限状態モデルの到達性と線形時相論理（LTL）を、Rust のテストで検査するライブラリです。対象の遷移と状態の観測を `Model` で与え、`check` に性質を渡します。`check` は性質の否定から Büchi オートマトンを作り、モデルとの直積で受理周期を探します。依存ライブラリはありません。

## 導入

Tokimori のチェックアウトをテスト対象プロジェクトの隣に置き、対象の `Cargo.toml` に追加します。

```toml
[dev-dependencies]
tokimori = { path = "../tokimori" }
```

以下は、受付済みの処理がいずれ完了することと、受付済みの状態に到達できることを検査します。自分のプロジェクトでは `tests/response.rs` に置き、`fn main()` を `#[test] fn response()` に置き換えて `cargo test` で実行します。

```rust
use tokimori::{atom, check, find_state, Model, Verdict};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Phase {
    Pending,
    Done,
}

struct Job;

impl Model for Job {
    type State = Phase;
    type Action = &'static str;
    type Atom = Phase;

    fn initial(&self) -> Vec<Phase> {
        vec![Phase::Pending]
    }

    fn successors(&self, state: &Phase) -> Vec<(&'static str, Phase)> {
        match state {
            Phase::Pending => vec![("finish", Phase::Done)],
            Phase::Done => Vec::new(),
        }
    }

    fn holds(&self, state: &Phase, atom: &Phase) -> bool {
        state == atom
    }
}

fn main() {
    let response = atom(Phase::Pending)
        .implies(atom(Phase::Done).eventually())
        .globally();

    assert_eq!(check(&Job, &response), Ok(Verdict::Holds));
    let path = find_state(&Job, Phase::Pending)
        .expect("到達性の探索を完了する")
        .expect("受付済みの状態に到達できる");
    assert_eq!(path.states, vec![Phase::Pending]);
}
```

## 判定の読み方

- `check` はすべての初期状態からの全無限経路で性質を検査します。`Ok(Verdict::Holds)` は成立、`Ok(Verdict::Violated(lasso))` は反例あり、`Err(CheckError)` は未判定です。
- 反例には初期状態から周期を閉じる最後の一手までが入ります。`lasso.loop_start` は周期の入口の状態と手の添字で、`lasso.path.steps[lasso.loop_start..]` が繰り返す部分です。後続のない状態でだけ `Step::Stutter` を補い、同じ状態を観測し続けます。
- `find_state` は命題が真になる状態への有限経路をモデル単体で探します。`Ok(None)` は探索完了後の到達不能です。応答性は前件が一度も真にならなくても成立するため、必要なら前件の到達性を別に検査します。
- `check_with_limits` は `Limits` でモデル状態、オートマトン状態、直積の状態と辺に上限を設定できます。`find_state_with_limits` はモデル状態の上限だけを使います。既定は無制限で、上限超過は `CheckError::LimitExceeded` です。

モデルには一つ以上の初期状態と有限個の到達可能な状態を与えます。暗黙の公平性はなく、非終端での無操作待機もモデルに明示した場合だけ探索します。探索の費用は到達可能な状態空間に依存し、式からのオートマトン構成は式の大きさに対して最悪指数的です。

## xiryu と配送例

xiryu は形式仕様を宣言した状態機械上で検査します。Tokimori では要求を Rust の式に対応づけ、対象コードの遷移と観測を使って検査します。仕様と Rust を照合するときは、初期状態、許される操作、終端の扱いを揃えます。xiryu は Tokimori の実行時依存ではありません。

このリポジトリのルートから、配送例の正常版、再試行の故障版、受付できない版を検査できます。

```sh
cargo test --test conformance delivery::
```

リポジトリの `docs/delivery.md` に形式仕様・Rust の遷移・反例、`docs/spec-to-test.md` に仕様からテストへの対応、`docs/checker.md` に検査器の契約があります。xiryu を含めた配送例の検証手順は `docs/development.md` を参照してください。
