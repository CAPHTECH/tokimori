# 配送処理の設計例

[設計の入口](README.md) · [変換規則](spec-to-test.md) · [検査器の API](checker.md)

配送ジョブを一件だけ扱う。受付後に一度だけ処理を延期できる。ここでの完了は状態 Done への到達。外部への実配送や経過秒数は観測しない。

## 入力となる形式記述

[xiryu](https://caphtech.github.io/xiryu/ja/) の `state_machine` 用の例。以下のブロックを `delivery.dsl` として扱う。宣言した性質は REQ_DELIVERY_01 の一件。受付と再試行の到達性はテストの有効性を確認する補助検査とする。

```dsl
mode ltl_complete
steps 8
states Idle, Pending, Retrying, Done
initial Idle

transition submit: Idle -> Pending
transition defer_once: Pending -> Retrying
transition finish: Pending -> Done
transition finish_retry: Retrying -> Done
transition done_loop: Done -> Done

#: id: REQ_DELIVERY_01
leads_to state == Pending -> state == Done
```

`leads_to` の右辺は同じ時刻に成立してもよい。ここでは Pending と Done が排他的なので、後の時刻での完了が必要になる。`steps 8` は完了までの期限を意味しない。

```mermaid
stateDiagram-v2
    [*] --> Idle
    Idle --> Pending : Submit
    Pending --> Done : Finish
    Pending --> Retrying : DeferOnce
    Retrying --> Done : Finish
    Done --> Done : Stutter
```

xiryu では Done に明示した done_loop で観測を継続する。図の Stutter は Tokimori がモデルの終端に補う同じ観測の反復。アプリの入力には含めない。このモデルには自発的な待機も公平性の指定もない。利用者が永遠に次の操作を行わない実行を扱いたい場合は、待機を操作に加えて要求を再検討する。

## 検査対象の例

次のコードをアプリ側の `crate::delivery` と仮定する。実プロジェクトでは既存の遷移関数を使う。AI がこの部分を仕様から書き写して製品の検査と報告することはできない。

```rust
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Phase {
    Idle,
    Pending,
    Retrying,
    Done,
}

#[derive(Debug, Clone, Copy)]
pub enum Command {
    Submit,
    DeferOnce,
    Finish,
}

pub fn apply(phase: Phase, cmd: Command) -> Option<Phase> {
    use Command::*;
    use Phase::*;
    match (phase, cmd) {
        (Idle, Submit) => Some(Pending),
        (Pending, DeferOnce) => Some(Retrying),
        (Pending, Finish) => Some(Done),
        (Retrying, Finish) => Some(Done),
        _ => None,
    }
}
```

## 人が確認する対応

| 仕様上の対象 | Rust の観測・入力 | 判断の根拠 |
|---|---|---|
| 初期状態 | Phase::Idle | この例では単一ジョブの初期値を固定 |
| state == X | 現在の Phase が X | 一つの公開状態で、将来を決める隠れた変数はない |
| submit / defer_once | Submit / DeferOnce | 三つの Rust 操作を各状態で全て試す。1 回の受理が 1 ステップ |
| finish / finish_retry | Finish | 遷移元が Pending なら finish、Retrying なら finish_retry に対応 |
| 対応する遷移が無効 | apply の None | この API は無効入力を状態変化も時刻進行もない拒否として扱う。失敗や待機を表す API ではこの対応を使えない |
| done_loop | Done で有効な操作がない | 実装に余分な遷移があれば列挙する。モデル側で打ち消さない |

この対応をテストモジュール内に一度書く。手書きの範囲は下の `impl` まで。各操作の結果を仕様の遷移表で絞り込まない。

```rust
use crate::delivery::{apply, Command, Phase};
use tokimori::{atom, check, find_state, Model, Verdict};

struct Delivery;

impl Model for Delivery {
    type State = Phase;
    type Action = Command;
    type Atom = Phase;

    fn initial(&self) -> Vec<Phase> { vec![Phase::Idle] }

    fn successors(&self, s: &Phase) -> Vec<(Command, Phase)> {
        use Command::*;
        [Submit, DeferOnce, Finish].into_iter()
            .filter_map(|cmd| apply(*s, cmd).map(|next| (cmd, next)))
            .collect()
    }

    fn holds(&self, s: &Phase, p: &Phase) -> bool { s == p }
}
```

## AI または将来の生成器が書くテスト

同じモジュールに置く。最初の 3 件は [公開 API](checker.md#公開-api)を使う。4 件目はモデルへの接続を確認する通常の Rust テスト。型で表せる命題の範囲はこの例では Phase と同じ。

| 由来 | テストの意図 | 正常版での期待 |
|---|---|---|
| REQ_DELIVERY_01 / leads_to | `G(Pending → F Done)` | 直接完了と延期後の完了の双方で Holds |
| 前件の補助検査 | 前件 Pending が到達可能 | Submit で到達 |
| 分岐の補助検査 | Retrying に至る経路が一つ以上ある | Submit, DeferOnce で到達。全経路での再試行は要求しない |
| 遷移の照合 | 4 状態 × 3 操作の受理、拒否、遷移先を比較 | Done だけで実操作が尽きる。仕様の done_loop は Rust の操作数に含めない |

```rust
#[test]
fn req_delivery_01_complete() {
    const ID: &str = "REQ_DELIVERY_01 / delivery.dsl";
    let response = atom(Phase::Pending)
        .implies(atom(Phase::Done).eventually())
        .globally();
    let verdict = check(&Delivery, &response).expect(ID);
    assert!(
        matches!(verdict, Verdict::Holds),
        "{ID} G(Pending -> F Done) {verdict:?}"
    );
}

#[test]
fn req_delivery_01_trigger_reachable() {
    const ID: &str = "REQ_DELIVERY_01 / trigger Pending";
    assert!(
        find_state(&Delivery, Phase::Pending).expect(ID).is_some(),
        "{ID}"
    );
}

#[test]
fn delivery_retry_branch_reachable() {
    const ID: &str = "delivery.dsl / defer_once target";
    assert!(
        find_state(&Delivery, Phase::Retrying).expect(ID).is_some(),
        "{ID}"
    );
}
```

次の遷移照合テストは、上に示した配送処理の Rust コードだけで単独実行できる。

```rust
#[test]
fn delivery_transitions_match_spec() {
    use Command::*;
    use Phase::*;
    // 列は Submit, DeferOnce, Finish。期待値は仕様の遷移から取る。
    for (s, expected) in [
        (Idle, [Some(Pending), None, None]),
        (Pending, [None, Some(Retrying), Some(Done)]),
        (Retrying, [None, None, Some(Done)]),
        (Done, [None, None, None]),
    ] {
        for (cmd, target) in [Submit, DeferOnce, Finish].into_iter().zip(expected) {
            assert_eq!(apply(s, cmd), target, "delivery.dsl {s:?} {cmd:?}");
        }
    }
}
```

## 期待を変えずに感度を確かめる

| 対象側だけに加える変更 | 応答性 | 前件到達 | 分岐到達 | 遷移照合 |
|---|---|---|---|---|
| 変更なし | 成立 | 到達 | 到達 | 一致 |
| `(Retrying, Finish)` の結果を `Some(Retrying)` に変更 | 違反 | 到達 | 到達 | 1 件不一致 |
| `(Idle, Submit)` の結果を `None` に変更 | 空虚に成立 | 到達不能 | 到達不能 | 1 件不一致 |

最初の故障では直接完了する経路が残る。違反を示すモデル上の反例の一例は以下。実際に返る周期の長さや入口は BA の状態によって変わり得る。

```text
states      [Idle, Pending, Retrying, Retrying]
steps       [Submit, DeferOnce, Finish]
loop_start  2
```

時刻 1 で要求が発生し、その後 Pending が偽になっても完了の義務は残る。時刻 2 から Finish を何回繰り返しても Done にならない。二つ目の故障では Idle のみが到達可能であり、前件が一度も成立しない。到達性の失敗を応答性の反例としては報告しない。

## 検証記録

v0.1.0 の検査器で配送例の正常版、再試行の故障版、受付できない版を確認するには、リポジトリのルートで `cargo test --test conformance delivery::` を実行する。以下は検査器を実装する前の記録。

xiryu 0.15.0 で確認した。以下は Tokimori ルートから Markdown 内のサンプルを一時ディレクトリに取り出して再現する手順。ここでの抽出は実験用のコードブロックを保存するだけで、仕様の構文解析は xiryu に任せる。

```sh
work=$(mktemp -d)
awk '/^```dsl$/{p=1;next} /^```$/{p=0} p' docs/delivery.md > "$work/delivery.dsl"
awk '/^```json$/{p=1;next} /^```$/{p=0} p' docs/delivery.md > "$work/retry.json"
cd "$work" || exit 1
xiryu check --domain state_machine --emit-xry delivery.xry delivery.dsl
xiryu structure --domain state_machine --checks coverage,scc delivery.dsl
xiryu conformance --export-contracts - delivery.xry
```

```text
[xiryu] Result: VERIFIED
[xiryu] Assurance: declarative+tv+explore (shared declarative frontend lowered to .xry and BSemantics; 1-step DRAT TV passed and explicit-state explore() agreed)
[xiryu] Detail: INFINITE-STEP VERIFIED (complete LTL, steps=8); cross-checked by explicit search (4 states); 1-step TV passed (9 obligations kernel-checked in 0.00s)
[xiryu] Scope: unbounded: every fair run (complete LTL, completeness bound 8, kernel-certified); evidence: the lowered .xry passed 1-step translation validation against BSemantics (DRAT-certified) and explicit-state explore() agrees; unmodeled: finite (deadlocking) runs, anything not declared in the spec or not modeled by the DSFL, rule/assume/fairness are assumed, not checked, a mistake in the shared declarative frontend (both sides come from one parse)
```

- 正常版の `check` は終了コード 0。初期状態は Idle、追加の assume、rule、公平性指定はない。4 状態に到達し、到達可能な行き止まりは 0、底 SCC は Done の自己ループだけだった。この保証はモデル化した無限経路に限られる。
- 仕様のコピーで `finish_retry` の遷移先だけを Retrying にすると `VIOLATION`（終了コード 1）。時刻 2 で Retrying に入り、finish_retry でそこに留まる周期を確認した。別のコピーで submit を削除すると、初期状態で停止して `VACUOUS`（終了コード 3）。Tokimori の自己ループ補完との差が、前件到達と遷移照合を分ける理由である。
- `--audit --audit-structure` の結果は PASS。追加で ambiguity も試したが、xiryu 0.15.0 では有限長の安全性モデルに限定されており、この LTL 例の曖昧性検査は未実施。
- Rust 例は rustc 1.99.1、edition 2021。実際に apply を全 12 組で実行し、出力された Core の単純な事前・事後条件と、上の操作対応に従って比較した。有効 4 件、拒否 8 件が一致。変更版は各 1 件ずつ不一致。契約のエクスポート自体は検証を行わない。
- 仮の API 宣言で 4 件の登録を確認し、遷移照合テストは実行した。Tokimori 本体と自動生成器は未実装。表の応答性・到達性の判定と反例は Tokimori に期待する結果である。

<details>
<summary>二つの変更版の判定と保証範囲</summary>

```text
[xiryu] Result: VIOLATION
[xiryu] Assurance: declarative+tv+explore (shared declarative frontend lowered to .xry and BSemantics; 1-step DRAT TV passed and explicit-state explore() agreed)
[xiryu] Detail: cross-checked by explicit search (4 states); 1-step TV passed (9 obligations kernel-checked in 0.00s)
[xiryu] Scope: one fair 8-step lasso in the model (solver model checked against the CNF, not kernel-checked); evidence: the lowered .xry passed 1-step translation validation against BSemantics (DRAT-certified) and explicit-state explore() agrees; unmodeled: whether the implementation can take this run, anything not declared in the spec or not modeled by the DSFL, a mistake in the shared declarative frontend (both sides come from one parse)

[xiryu] Result: VACUOUS
[xiryu] Assurance: none (not a verdict)
[xiryu] Detail: no fair infinite run (lasso) with 8 transitions exists from init (kernel-certified: VERIFIED (UNSAT)), so nothing was checked against the property and VERIFIED would be meaningless. Causes: fairness that cannot hold on any loop, every run deadlocks, or `steps` too small for a fair loop. Check fair/weak_fair/strong_fair, rule and deadlocks, or increase `steps`.; cross-checked by explicit search (1 states); 1-step TV passed (8 obligations kernel-checked in 0.00s)
[xiryu] Scope: not a proof (nothing checked): no fair infinite run of 8 steps exists; unmodeled: everything: the properties were never evaluated
```

</details>

### xiryu で反例を照合する

xiryu のトレース形式では、最初に初期状態を置き、以降は実行した操作を遷移先の状態に付ける。上の手順で保存した次の例を両方の仕様に渡す。

```json
{
  "steps": [
    {"state": {"state": "Idle"}},
    {"action": "submit", "state": {"state": "Pending"}},
    {"action": "defer_once", "state": {"state": "Retrying"}},
    {"action": "finish_retry", "state": {"state": "Retrying"}}
  ],
  "loop_start": 2
}
```

元の仕様にはこの最後の辺がないため `INVALID_TRACE`。上記の変更を施した再試行版に同じ列を与えると、辺は存在し、応答性に違反するため `PROPERTY_VIOLATED` になる。どちらもこのトレースだけを対象にした結果である。

```sh
# 直前の一時ディレクトリで実行。期待する終了コードは順に 1、3、5、1。
sed 's/finish_retry: Retrying -> Done/finish_retry: Retrying -> Retrying/' delivery.dsl > retry.dsl
sed '/transition submit:/d' delivery.dsl > missing.dsl
xiryu check --domain state_machine retry.dsl
xiryu check --domain state_machine missing.dsl
xiryu trace check --json --domain state_machine delivery.dsl retry.json
xiryu trace check --json --domain state_machine retry.dsl retry.json
```

二つの trace check はともに `spec_domain=state_machine`、`tv_obligations_checked=9`。出力の範囲は以下の通り。

```text
delivery.dsl / INVALID_TRACE
scope: not a proof: this trace is not a run of the spec (invalid at step 3), properties not judged
retry.dsl / PROPERTY_VIOLATED
scope: this one trace (4 states) is a run of the spec that violates a property, not a proof about other runs
unmodeled (both): runs other than this trace, anything not declared in the spec or not modeled by the DSFL
```
