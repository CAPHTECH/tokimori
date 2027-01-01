# モデル検査器の設計

[設計の入口](README.md) · [仕様からの変換](spec-to-test.md) · [利用例](delivery.md)

## 公開 API

[`src/lib.rs`](../src/lib.rs) の公開契約を示す。標準ライブラリだけで利用側を記述できる。ここにはシグネチャを記載し、探索の実装と型の内部表現は省略する。

```rust
use std::hash::Hash;

pub trait Model {
    type State: Clone + Eq + Hash;
    type Action: Clone;
    type Atom: Clone + Eq + Hash;

    fn initial(&self) -> Vec<Self::State>;
    fn successors(&self, s: &Self::State) -> Vec<(Self::Action, Self::State)>;
    fn holds(&self, s: &Self::State, atom: &Self::Atom) -> bool;
}

pub enum Step<A> { Action(A), Stutter }
pub struct Path<S, A> {
    pub states: Vec<S>,
    pub steps: Vec<Step<A>>,
}
pub struct Lasso<S, A> {
    pub path: Path<S, A>,
    pub loop_start: usize,
}

pub enum Verdict<S, A> { Holds, Violated(Lasso<S, A>) }
pub enum Resource { ModelStates, AutomatonStates, ProductStates, ProductEdges }
pub enum CheckError {
    EmptyInitial,
    LimitExceeded { resource: Resource, limit: usize },
    InvalidWitness,
}

pub struct Limits {
    pub model_states: Option<usize>,
    pub automaton_states: Option<usize>,
    pub product_states: Option<usize>,
    pub product_edges: Option<usize>,
}
```

```rust
pub fn atom<P>(p: P) -> Formula<P>;
pub fn check<M: Model>(model: &M, property: &Formula<M::Atom>)
    -> Result<Verdict<M::State, M::Action>, CheckError>;
pub fn check_with_limits<M: Model>(
    model: &M,
    property: &Formula<M::Atom>,
    limits: Limits,
) -> Result<Verdict<M::State, M::Action>, CheckError>;
pub fn find_state<M: Model>(model: &M, target: M::Atom)
    -> Result<Option<Path<M::State, M::Action>>, CheckError>;
pub fn find_state_with_limits<M: Model>(
    model: &M,
    target: M::Atom,
    limits: Limits,
) -> Result<Option<Path<M::State, M::Action>>, CheckError>;
```

- `Formula<P>` は命題型 P を持つ式。`atom` と定数 `Formula::truth()`、`Formula::falsity()` から、`not`、`and`、`or`、`implies`、`next`、`eventually`、`globally`、`until`、`weak_until`、`release` で合成する。各メソッドは値を消費して同型の式を返す。再利用には `clone()` を使う。
- `find_state` はモデルだけを幅優先探索する。初期状態も対象。到達すれば `Some(経路)`、探索を完了しても到達しなければ `None`。任意の状態述語はモデルの命題として定義できる。否定式との直積ではトリガーが到達できるかを一般に判定できない。
- `check` は無限経路の全称判定を行う。`Ok(Holds)` のみを肯定テストの成功とする。`Ok(Violated(_))` は再生可能な証拠を伴い、`Err` は未判定。診断用の型には条件付きで `Debug` を実装する。失敗するテストでは要求 ID、性質名、元の式とともに表示する。
- 既定の関数は無制限で有限モデルの完全探索を行う。`check_with_limits` と `find_state_with_limits` は末尾に `Limits` を値で受け取る。`Limits::default()` はすべてのフィールドが `None` で、`None` の項目に固定上限はない。指定数を超える新規要素の登録前にエラーを返す。既訪問の状態への辺は状態数を増やさない。到達性探索ではモデル状態数だけが対象。

### モデル作者の契約

1. 初期状態は一つ以上。到達可能な状態数と各状態の後続数は有限で、同じ入力から同じ結果を得られること。時刻、乱数、キュー、再試行回数が将来に影響する場合は必要な情報を状態か入力に表す。
2. 等しい状態は同じ命題値と同じ選択肢・後続を持つ。画面表示が同じでも、内部の再試行予算が違えば通常は別状態。入力順は診断の再現のため安定させ、判定は順序に依存させない。
3. `successors` は許された操作と結果をすべて返す。異なる操作が同じ状態に着いても再生用に辺の操作を保持する。非決定な結果を再現するには選択内容も操作に入れる。実際のネットワーク送信や DB 更新を探索中に行わない。
4. 空の後続は停止を意味する。停止が許可されたかは別の性質。モデル作成の失敗や観測不能を空集合や false に変換しない。初版の trait は全域関数を対象とし、失敗し得る準備は構築時に検査してテストを停止する。
5. 状態ラベルに対して式を評価する。操作に言及するには、直前の操作などを状態に含めて初期値を定める。終端での値の持続も明示する。時間単位はモデルの 1 遷移であり、秒単位の期限に読み替えない。

## 意味論

モデルを `M = (S, I, →, L)` とする。後続のないモデル状態 s に限って `s —Stutter→ s` を補う。非終端で任意に待機できるようにはしない。初期状態を時刻 0 とし、すべての初期状態からのすべての無限経路で φ が真なら成立。暗黙の公平性はない。

| 記法 | 時刻 i で真になる条件 |
|---|---|
| X p | i + 1 で p |
| F p / G p | i 以降のどこかで p / すべての位置で p |
| p U q | ある j ≥ i で q、かつ i 以上 j 未満の全位置で p |
| p W q | p U q または G p |
| p R q | q が永久に真、またはある j ≥ i で p が真で i から j を含めて q が真 |

例えば `{p} → ∅ → {p}^ω` では時刻 0 の p と X X p が真、X p が偽。有限ログの終端に暗黙に自己ループを補って同じ結果だとは扱わない。

### xiryu との照合条件

xiryu の `state_machine` に暗黙の待機はない。無限経路を比較する際は、正常終了に対応する自己ループを仕様側に明記し、Rust 側ではその状態でのみ停止が許されることを検査する。[配送例](delivery.md)では全状態と入力の組を比較する。一般の有限モデルで停止検査を行うときは初期状態からモデル単独で到達状態を列挙する。直積では否定した式に合わない経路が途中で消えるため、停止検査を兼ねられない。

両者の比較対象は対応づけた命題の無限列。操作履歴も要求に含む場合は、合成した Stutter が実操作と区別できるようにする。公平性条件が付く仕様、途中に観測不能の操作が入る仕様、有限の停止をそのまま許す仕様ではこの対応を仮定しない。

## 否定式から Büchi オートマトンへ

[Gerth らのタブロー構成](https://orbi.uliege.be/bitstream/2268/116644/1/GPVW95-pstv.pdf) を基にする。検査の入口で φ を一度だけ否定し、`L(A) = { w | w ⊨ ¬φ }` を満たす通常の状態受理型 BA を構成する。公開する式と内部の否定標準形を分ける。

1. 含意を除き、`F p ≡ true U p`、`G p ≡ false R p`、`p W q ≡ q R (p ∨ q)` と展開する。否定は論理結合子を双対にし、X を通過し、U と R を左右順を保って交換しながら両辺を否定する。内部では定数、正負リテラル、∧、∨、X、U、R だけを表現できるようにする。
2. 初期展開は `todo = {NNF(¬φ)}`、`now = next = ∅`。todo から除いた式を now に残し、同じ時刻に二重に展開しない。false または矛盾するリテラルを含む枝は棄却する。∧ は両項を追加、∨ は二分岐。X p は p を next に追加する。
3. `u = p U q` なら「今 q」と「今 p かつ次に u」に分岐する。`r = p R q` なら「今 q かつ今 p」と「今 q かつ次に r」に分岐する。now には展開した複合式も残す。
4. todo が空なら組 `(now, next)` を完成ノードとして同一視する。最初の展開で得た全完成ノードが初期集合。各ノードの now のリテラルが遷移元のガード。後続の展開は **next だけ** を todo に入れ、now と next を空に戻す。空の義務は任意の記号を読める空ノードへつなぐ。矛盾で枝が消えた場合と区別する。
5. U 部分式 u ごとに `Fᵤ = { n | u ∉ now(n) または rhs(u) ∈ now(n) }` を設け、各集合を無限回訪問させる。これで U の永久先送りを排除する。R にも同じ条件を加えると、右辺が永久に成立する実行を誤って落とす。
6. 受理集合が k > 0 個なら BA 状態は `(n, i)`。i は次に待つ集合で初期値 0。遷移元 n が Fᵢ に入るときだけ `(i+1) mod k` に進める。受理条件は `i = 0 ∧ n ∈ F₀`。k = 0 なら全状態が受理。空の受理集合を一つ含む場合は受理実行が存在しない。

## 直積と空性判定

`M ⊨ φ ⇔ L(M × A) = ∅`。モデル全体を別途 BA に変換せず、全モデル状態を受理とみなす。

```text
roots = I × initial(A)
queue = すべての roots を一度ずつ登録
while queue が空でない:
    (s, q) = queue.pop_front()
    q のガードが L(s) に合わなければこの頂点の処理を終える
    for (action, t) in モデルの後続（終端だけ補完）:
        for r in BA の q の各後続:
            未登録の (t, r) なら親と操作を保存し queue に追加
            辺 (s, q) ─action→ (t, r) を保存
for C in 到達した直積グラフの強連結成分:
    C が受理頂点を含み、かつ 2 頂点以上または自己ループあり:
        受理頂点を経由する反例を復元して Violated を返す
Holds を返す
```

- ラベルは遷移元で 1 回分消費する。BA 側に遷移がなければそこで枝は消える。モデルの終端補完を BA や直積の行き止まりに適用してはならない。初期状態のない BA は空言語を表せる。
- 訪問済みキーはモデル状態と BA 状態の組。受理集合の番号も含める。ガードに現れる正負の命題を `holds` で調べ、全命題の冪集合を作らない。
- 初版は到達部分の隣接リストを保持し、反復版の Kosaraju 法で SCC を求める。逆辺の保存と引き換えに探索と反例の復元を分けられる。グラフ構築後の時間・空間はともに O(|V| + |E|)。式からの変換は最悪指数的で、直積の頂点数上限は |S| × |Q|。

## 反例を再生する

受理頂点 v まで親を辿り、同じ成分内で v の出辺を一本選んで v への戻り道を探す。自己ループならその一辺でよい。戻り先は **同じ積頂点** であることを確認してからモデル状態に射影する。

- `Path` は初期状態を含む。`states.len() == steps.len() + 1` で、各操作は直前の状態から直後の状態へ進める。
- `Lasso` では `0 ≤ loop_start < steps.len()`、末尾の状態が `states[loop_start]` と等しい。繰り返す操作は `steps[loop_start..]`。無限語を読むときは閉じるために格納した最後の状態を重複して読まない。
- 各辺をモデルと照合する。Stutter は後続が空のときだけ有効。観測値が等しくても状態を圧縮しない。復元に失敗した場合は `InvalidWitness`。最短反例や特定の分岐の選択は保証しない。

## 検証計画

テスト用の独立評価器は元の式を周期列上で直接解く。閉じるための末尾を除く各位置に真偽を持ち、X は最終位置から周期入口へ戻す。U は全偽から `q ∨ (p ∧ X u)`、R は全真から `q ∧ (p ∨ X r)` を反復して安定させる。W は同じ U の式を全真から反復する。正規化コード・タブロー・SCC を共有しない。

回帰試験では、状態数 n を 1、2、3 とし、初期状態 0 から順に n−1 まで進み、最後から任意の状態 j（0 ≤ j < n）に戻る。各状態に ∅、{p}、{q}、{p, q} のいずれかを割り当てる。同じ無限語を表す別のモデルも数えると、合計は 4 + 32 + 192 = 228 モデルになる。

各モデルの初期位置で次の 10 式を評価する。括弧内は 228 モデル中で偽になる件数で、独立評価器の確認に使う。

- `X p`（114）、`F p`（34）、`G p`（194）
- `p U q`（80）、`p W q`（74）、`¬(p W q)`（154）、`p R q`（148）
- `G F p`（70）、`F G p`（158）、`G (p → F q)`（50）

| 対象 | 観測する条件 |
|---|---|
| 228 モデル × 10 式 | 各判定が独立評価に一致する。偽の総数 1,076 だけで合否を決めない。返った全反例の辺を再生し、元の式が偽になることも確認 |
| 分岐と複数初期状態 | 一つでも違反経路があれば違反。到達不能な受理閉路は影響しない |
| 時刻・双対・入れ子 | 初期ラベル、X p と X X p、¬(p W q)、¬(p R q)、G F p と F G p、同時応答、空の義務を含む式を比較 |
| BA と SCC | 受理頂点の一度の訪問、非受理閉路、受理自己ループ、複数集合の交互訪問と一つだけの訪問を区別 |
| 探索の端点 | 初期集合が空、終端補完、予算ぴったりと 1 要素超過、同じ状態への再訪、スケジュール順の変更を確認 |
| テストの意味 | [配送例](delivery.md)の操作を一つ変えた場合と、前件が到達不能になった場合を識別 |

Phase A では独立評価器の単独実行と適合テストのコンパイルを確認した。Phase B で実装した検査器は [適合テスト](development.md#検査器の適合テスト) で独立評価器と照合し、違反時の反例を再生する。228 モデル × 10 式の各判定も照合する。小さなモデルでの一致は任意のモデルに関する健全性・完全性の証明にはならない。
