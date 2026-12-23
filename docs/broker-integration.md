# ブローカー接続ガイド

盤面は、注文のことを何も知りません。`Desk` に「いまの行」を聞いて描き、押されたことを伝えるだけです。
本物の口座につなぐコードは、`Desk` を実装して自分で書きます。

```rust
pub trait Desk {
    fn rows(&mut self, now_ms: u64) -> Vec<Row>;
    fn press(&mut self, slot: usize, now_ms: u64) -> Result<(), String>;
}
```

このほかに、16 銘柄の盤面（`board8`）だけが使う関数が 2 つあります。書かなければ、いつも断ります（下の「16 銘柄の盤面」）。

- `rows` は、いまの銘柄（4 銘柄の盤面なら 4 つまで）を返します。盤面が約 0.1 秒ごとに呼びます。
- `press` は、`slot` 番目（0 から。`rows` が返した並びの何番目か）のボタンが押されたときに呼ばれます。受けたら `Ok(())`、断るなら理由の短い文を `Err` で返します。断った理由は、表示に 3 秒出ます。
- `now_ms` は時刻ではありません。`Options::start` からのミリ秒です。

## 自分のプロジェクトから使う

crates.io には出していません。`Cargo.toml` に、リポジトリを指定します。クレートの名前は `push-trading`（コードの中では `push_trading`）です。

```toml
[dependencies]
push-trading = { git = "https://github.com/aobathree/ableton-push-for-trading" }
```

Rust 1.90 以上が要ります。

## 最小の例

盤面のスレッドと、注文のスレッドを分けます。2 つは、鍵の付いた置き場（`Shared`）でやりとりします。

```rust
use std::sync::{Arc, Mutex};
use std::time::Duration;
use push_trading::board4::{Options, run};
use push_trading::desk::{Desk, Phase, Row};

/// 盤面のスレッドと、注文のスレッドが分け合う置き場。
#[derive(Default)]
struct Shared {
    /// 注文のスレッドが書き、盤面が読む。
    rows: Vec<Row>,
    /// 返済を頼まれた slot。盤面が書き、注文のスレッドが読む。
    asked: Vec<usize>,
}

struct MyDesk {
    shared: Arc<Mutex<Shared>>,
}

impl Desk for MyDesk {
    fn rows(&mut self, _now_ms: u64) -> Vec<Row> {
        self.shared.lock().map(|s| s.rows.clone()).unwrap_or_default()
    }

    fn press(&mut self, slot: usize, _now_ms: u64) -> Result<(), String> {
        let mut s = self.shared.lock().map_err(|_| "置き場が壊れた".to_string())?;
        let Some(row) = s.rows.get_mut(slot) else {
            return Err("銘柄が無い".to_string());
        };
        match row.phase {
            Phase::Holding => {
                // すぐに段階を変える。2 回目の押しを断るため。
                row.phase = Phase::Closing;
                // ここでは頼むだけ。送るのは注文のスレッド。
                s.asked.push(slot);
                Ok(())
            }
            _ => Err("いまは返せない".to_string()),
        }
    }
}

fn main() {
    let shared = Arc::new(Mutex::new(Shared::default()));

    // 注文のスレッド。証券会社との通信は、すべてここでする。
    let for_orders = shared.clone();
    std::thread::spawn(move || {
        loop {
            // 頼まれた返済を取り出す。鍵は、すぐに放す（通信の間、持たない）。
            let asked = for_orders
                .lock()
                .map(|mut s| std::mem::take(&mut s.asked))
                .unwrap_or_default();
            for slot in asked {
                // ここで、slot 番目の銘柄の返済を送る。
                let _ = slot;
            }
            // ここで、口座と板を読み、rows を書き換える。
            // 時刻で出す注文（引けの返済など）も、ここで出す。
            std::thread::sleep(Duration::from_millis(200));
        }
    });

    // 盤面のスレッド。Push 2 が抜けたら、1 秒ごとにつなぎ直す。
    let mut desk = MyDesk { shared };
    let options = Options { keys: true, ..Options::default() };
    loop {
        match run(&mut desk, &options) {
            Ok(_) => break,
            Err(e) if e.can_retry() => {
                eprintln!("{e}");
                std::thread::sleep(Duration::from_secs(1));
            }
            Err(e) => {
                eprintln!("{e}");
                break;
            }
        }
    }
}
```

このままでは `rows` が空なので、盤面には何も出ません。注文のスレッドが `rows` に行を入れると、出ます。
例は返済（`Holding`）だけを受けています。寄り前の見送り（`Picked`）も受けるなら、同じ形で足します。

`keys: true` は、端末の `q` で終われるようにするためです。**文字の画面（`View::Text`）で `keys: true` にすると、キーボードの `1`〜`4` がボタンになります。本物の相手につないでいれば、本物の返済です。**

## 行（`Row`）に入れるもの

| 項目 | 中身 |
|---|---|
| `code`・`name` | 銘柄コードと銘柄名。長い名前は、盤面が縮めて出す |
| `phase` | いまの段階（下の表） |
| `shares` | 株数 |
| `entry10` | 建値。複数の玉に分かれていれば、株数で重みを付けた平均 |
| `price10` | 現在値。**読めないとき、古いときは `None`** |
| `pnl_yen` | 損益（円）。**相手が計算して入れる。** 返済の後は、確定した損益 |
| `heat` | 板の厚み（下）。無ければ `None` |
| `note` | 断られた理由など、短い文。無ければ `None` |
| `limits` | 待っている指値。指値を受けないなら、空の `Vec` |

- 値段は、円の 10 倍の整数です（`12_345` = 1,234.5 円）。
- 行は、4 銘柄の盤面なら 4 つまでです。16 銘柄の盤面なら、8 × `Settings::pages` までです。それより後ろは捨てます。
- 損益の %（メーターと、損 3% の赤）は、盤面が `pnl_yen`・`entry10`・`shares` から計算します。どれかが無ければ出ません。

### 段階（`Phase`）

段階を決めるのは相手です。盤面は、段階に合わせて色と言葉を変えるだけです。

| 段階 | いつ | 押されたら |
|---|---|---|
| `Picked` | 選んだ。まだ注文は出していない | 見送る（`Skipped` にする） |
| `Skipped` | 見送った | 断る |
| `Waiting` | 新規の注文を出した。約定を待っている | 断る |
| `Holding` | 建玉がある | 返済を頼む（`Closing` にする） |
| `Closing` | 返済の注文を出した。約定を待っている | 断る |
| `Closed` | 返済が終わった | 断る |
| `Stopped` | 読めない、想定と違う。人が証券会社の画面で確かめる | 断る |

色とボタンの見え方は、[盤面の設計](design.md)にあります。

### 板の厚み（`heat`）

0〜255 の数字 7 つです。上から、売りの遠・中・近、最良、買いの近・中・遠です。数字の決め方（何株で 255 にするか）は、相手が決めます。
盤面は、4 段の明るさに分けて出します。

| 値 | 明るさ |
|---|---|
| 0〜31 | 消灯 |
| 32〜95 | 暗い |
| 96〜175 | 中くらい |
| 176〜255 | 明るい |

返済済み・見送り・停止の銘柄では、入れても出しません。

## 16 銘柄の盤面（`board8`）

`push_trading::board8::{Options, Settings, run}` を使います。回し方は、4 銘柄の盤面と同じです。使う働きは `Settings` で選びます（[16 銘柄の盤面の設計](design-16.md)）。

```rust
fn limit(&mut self, slot: usize, side: Side, level: u8, now_ms: u64) -> Result<LimitAnswer, String>;
fn close_all(&mut self, now_ms: u64) -> Result<String, String>;
```

- `limit` は、指値のパッドが押されたときに呼ばれます（`pads: PadUse::Trade` のとき）。その段に指値が待っていれば取り消して `Canceled` を、無ければ出して `Placed` を返します。`level` は 0 が最良気配、3 がいちばん遠い段です。**値段と株数は、相手が決めます。**
- `close_all` は、Record のボタンを 1 秒押し続けたときに呼ばれます（`close_all: true` のとき）。戻す文は、表示の上の端に 3 秒出ます。
- `slot` は、`rows` の何番目かです。2 ページ目の左端は 8 です。

本物につなぐときは、下の「気をつけること」のほかに、次のことにも気をつけます。

- **返済の指値を出している株は、その注文に押さえられています。** 成行で返すには、取り消しが済んだことを確かめてから出します。取り消しと約定が行き違うこともあります。
- **古い値段から、指値の値段を決めない。** 値段が古いときは断ります。
- **急落の最中の成行は、大きく滑ることがあります。**

## 気をつけること

押しについて:

1. **押しは、どの段階でも `press` に届く。** 盤面は、段階を見ずに伝えます。返済してよいか（`Holding` か）は、`press` の中で必ず確かめます。
2. **`press` で受けたら、その場で段階を `Closing` に変える。** 盤面が捨てるのは、同じボタンの 0.3 秒以内の連打だけです。段階を変えないと、0.4 秒後の 2 回目も通り、返済を 2 回頼むことになります。
3. **行の並びを、1 日の間、変えない。** `slot` は、`rows` の何番目かです。並びが変わると、押した銘柄と違う銘柄を返します。返済済みの銘柄も、行を抜かずに `Closed` のまま残します。

スレッドについて:

4. **`rows` と `press` で待たせない。** 盤面が 0.1 秒ごとに呼びます。通信は別のスレッドでして、結果だけを写します。
5. **時刻で出す注文を、`rows` や `press` の中に置かない。** Push 2 が抜けている間は、どちらも呼ばれません。引けの返済などは、別のスレッドで動かします。
6. **画面への印字で、注文のスレッドを止めない。** 印字の間、注文のスレッドと共有する鍵を持ったままにすると、端末が止まったときに注文も止まります。Windows では、窓の文字を選んだだけで止まることがあります。

注文と口座について:

7. **注文が「出たか分からない」ことがある。** 送った後に通信が時間切れになったら、出し直さずに、口座の側を見て決めます。段階は `Stopped` にして、人に知らせます。
8. **持ち高は、口座の側を正とする。** 人が証券会社の画面で返すこともあります。
9. **自分が建てた玉だけを返す。** 返す直前に口座を読み、残っている株数を超えて返さないようにします。
10. **起動し直しても、新規を二度出さない。** 送る前に「これから送る」とファイルに書きます。
11. **古い値段を、新しく見せない。** 読めないときは `price10` を `None` にします。保有中と返済の注文中の銘柄では、盤面が「値段が古い」と出し、損益を灰色にします。
12. **証券会社や取引所の API の規約と、回数の上限を守る。**

API の鍵やパスワードは、コードにもリポジトリにも置かないでください。
