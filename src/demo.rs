//! デモの相手: 架空の 4 銘柄（16 銘柄まで選べる）の 1 日を、2 分ほどに縮めて流す。**紙の上だけ。外とは通信しない。**
//!
//! 銘柄名、コード、値段、板は、どれも作りもの。同じ種なら、同じ 1 日になる（聞かれる回数には左右されない）。
//!
//! 1 日の流れ（速さ 1 のとき）:
//!
//! | 秒 | 場面 | 段階 |
//! |---|---|---|
//! | 0〜15 | 寄り前 | `Picked`。押すと見送り |
//! | 15〜20 | 寄成を出して、寄り付きを待つ | `Waiting` |
//! | 20〜110 | 場中 | `Holding`。押すと返済（約 1 秒で約定） |
//! | 110〜112 | 引け前。残りを機械が返す | `Closing` |
//! | 112〜118 | 引けたあと | `Closed` |
//!
//! 持っている間は、指値も受ける（[`Desk::limit`]。盤面の設定が、パッドで売り買いのときだけ届く）。
//! **指値は返済だけ。** デモの玉は買い建てだけなので、効くのは売り（上の 4 段）で、買い増しは断る。
//! 持っている株数まで。1 回の株数は銘柄ごとに決まっている。
//! 値段が指値に届いたコマで、指値の値段で約定する。成行で返すと、待っている指値は全部消える。

use crate::board8::{self, price_text};
use crate::desk::{Desk, LIMIT_LEVELS, Limit, LimitAnswer, MAX_ROWS, Phase, Row, Side};

/// デモに出せる銘柄の数の上限。
pub const MAX_SYMBOLS: usize = board8::MAX_ROWS * board8::MAX_PAGES;

/// 1 コマの長さ（デモの中のミリ秒）。値段と板は、この間隔で動く。
const STEP_MS: u64 = 200;
const ORDER_MS: u64 = 15_000;
const OPEN_MS: u64 = 20_000;
const LAST_MS: u64 = 110_000;
const END_MS: u64 = 118_000;
/// 返済の約定までの遅れ。
const FILL_MS: u64 = 1_200;
/// 2 番目の銘柄の板と値段が途切れる間（古い値段の見え方を出すため）。
const GAP_MS: std::ops::Range<u64> = 60_000..64_000;
/// 指値の段の、いまの値段からの遠さ（1 = 0.01%）。0 は最良気配。あとは板の帯（近・中・遠）の外の端。
const LEVEL_BP: [f64; LIMIT_LEVELS as usize] = [0.0, 50.0, 150.0, 300.0];
/// 約定の知らせを出しておく長さ（デモの中のミリ秒）。
const FILL_NOTE_MS: u64 = 3_000;

/// 小さな乱数（xorshift64*）。種が同じなら、同じ並びになる。
#[derive(Debug, Clone)]
struct Random(u64);

impl Random {
    fn new(seed: u64) -> Random {
        // 0 だと動かないので、混ぜてから 1 を立てる。
        Random(seed.wrapping_mul(0x9E37_79B9_7F4A_7C15) ^ 0xD1B5_4A32_D192_ED03 | 1)
    }

    fn next(&mut self) -> u64 {
        self.0 ^= self.0 >> 12;
        self.0 ^= self.0 << 25;
        self.0 ^= self.0 >> 27;
        self.0.wrapping_mul(0x2545_F491_4F6C_DD1D)
    }

    /// 0 以上 1 未満。
    fn unit(&mut self) -> f64 {
        (self.next() >> 11) as f64 / (1u64 << 53) as f64
    }

    /// 平均 0、標準偏差 1 くらい。
    fn normal(&mut self) -> f64 {
        (0..12).map(|_| self.unit()).sum::<f64>() - 6.0
    }
}

#[derive(Debug, Clone)]
struct Stock {
    code: &'static str,
    name: &'static str,
    shares: u32,
    /// 呼値（円の 10 倍）。
    tick10: f64,
    price10: f64,
    phase: Phase,
    entry10: Option<u32>,
    exit10: Option<u32>,
    close_at: u64,
    heat: [f64; 7],
    /// 1 回の株数。
    unit: u32,
    /// いま持っている株数。
    held: u32,
    /// 持っている株の、買った値段 × 株数の合計。
    cost10: i64,
    /// 返した株の損益の合計（円の 10 倍）。
    realized10: i64,
    limits: Vec<Limit>,
    /// 約定の知らせと、消す時刻。
    filled: Option<(u64, String)>,
}

impl Stock {
    fn quote10(&self) -> u32 {
        ((self.price10 / self.tick10).round().max(1.0) * self.tick10) as u32
    }

    /// 指値の値段。買いは最良買い気配から下へ、売りはその 1 呼値上から上へ。呼値に合わせる。
    fn limit10(&self, side: Side, level: u8) -> u32 {
        let quote = f64::from(self.quote10());
        let rate = LEVEL_BP[usize::from(level)] / 10_000.0;
        let ticks = match side {
            Side::Buy => (quote * (1.0 - rate) / self.tick10).floor().max(1.0),
            Side::Sell => (quote * (1.0 + rate) / self.tick10)
                .ceil()
                .max(quote / self.tick10 + 1.0),
        };
        (ticks * self.tick10) as u32
    }

    fn buy(&mut self, price10: u32, shares: u32) {
        self.cost10 += i64::from(price10) * i64::from(shares);
        self.held += shares;
        self.shares = self.held;
        self.entry10 = Some((self.cost10 / i64::from(self.held)) as u32);
    }

    /// `shares` 株を返す。全部返したら、返済済みになり、待っている指値は消える。
    fn sell(&mut self, price10: u32, shares: u32) {
        let shares = shares.min(self.held);
        if shares == 0 {
            return;
        }
        let part = self.cost10 * i64::from(shares) / i64::from(self.held);
        self.realized10 += i64::from(price10) * i64::from(shares) - part;
        self.cost10 -= part;
        self.held -= shares;
        if self.held == 0 {
            self.phase = Phase::Closed;
            self.exit10 = Some(price10);
            self.limits.clear();
        } else {
            self.shares = self.held;
        }
    }

    /// 値段が届いた指値を約定させる。
    fn fill_limits(&mut self, at: u64) {
        let quote = self.quote10();
        // 指値は返済の売りだけ（買いは [`Desk::limit`] で断る）。
        let (hit, rest): (Vec<Limit>, Vec<Limit>) = self
            .limits
            .iter()
            .partition(|l| l.side == Side::Sell && quote >= l.price10);
        self.limits = rest;
        for limit in hit {
            self.sell(limit.price10, limit.shares);
            let text = format!(
                "約定 {} {}×{}",
                limit.side.text(),
                price_text(limit.price10),
                limit.shares
            );
            self.filled = Some((at + FILL_NOTE_MS, text));
        }
    }
}

/// デモの相手。
#[derive(Debug, Clone)]
pub struct DemoDesk {
    random: Random,
    speed: f64,
    /// 板の揺れの幅。
    swing: f64,
    /// どこまで進めたか（デモの中のミリ秒）。
    at_ms: u64,
    stocks: Vec<Stock>,
    /// 全部の返済をした。このあとは、新しい注文を受けない。
    halted: bool,
}

impl DemoDesk {
    /// 4 銘柄（[`crate::board4`] のデモ）。速さは 1 がふつう。2 なら 2 倍で流れる。
    ///
    /// # Errors
    ///
    /// 速さが 0.1〜100 の外のとき。
    pub fn new(seed: u64, speed: f64) -> Result<DemoDesk, String> {
        // 板の揺れは、大きめにして見分けやすくしてある。
        DemoDesk::build(seed, speed, MAX_ROWS, 22.0)
    }

    /// 銘柄の数を選ぶ（1〜[`MAX_SYMBOLS`]。[`crate::board8`] のデモ）。板の揺れは、本物の板に近づけて小さくしてある。
    ///
    /// 同じ種でも、銘柄の数が違えば、違う 1 日になる。
    ///
    /// # Errors
    ///
    /// 速さが 0.1〜100 の外か、銘柄の数が 1〜[`MAX_SYMBOLS`] の外のとき。
    pub fn with_symbols(seed: u64, speed: f64, symbols: usize) -> Result<DemoDesk, String> {
        DemoDesk::build(seed, speed, symbols, 10.0)
    }

    fn build(seed: u64, speed: f64, symbols: usize, swing: f64) -> Result<DemoDesk, String> {
        if !(0.1..=100.0).contains(&speed) {
            return Err(format!("速さは 0.1〜100: {speed}"));
        }
        if !(1..=MAX_SYMBOLS).contains(&symbols) {
            return Err(format!("銘柄の数は 1〜{MAX_SYMBOLS}: {symbols}"));
        }
        let stock = |code, name, price10: u32, tick10, shares| Stock {
            code,
            name,
            shares,
            tick10,
            price10: f64::from(price10),
            phase: Phase::Picked,
            entry10: None,
            exit10: None,
            close_at: 0,
            heat: [90.0, 110.0, 140.0, 190.0, 140.0, 110.0, 90.0],
            unit: shares,
            held: 0,
            cost10: 0,
            realized10: 0,
            limits: Vec::new(),
            filled: None,
        };
        let mut stocks = vec![
            stock("0001", "サンプル電機", 24_800, 5.0, 400),
            stock("0002", "みほん製作所", 81_200, 10.0, 100),
            stock("0003", "れいだい化学工業ホールディングス", 12_365, 5.0, 800),
            stock("0004", "かくう重工", 34_550, 5.0, 200),
            stock("0005", "ためし商事", 9_874, 1.0, 1_000),
            stock("0006", "もけい精密", 156_300, 50.0, 100),
            stock("0007", "かり銀行", 21_150, 5.0, 500),
            stock("0008", "ひながた薬品", 47_900, 10.0, 200),
            stock("0009", "しさく電子", 18_420, 5.0, 500),
            stock("0010", "つくり物産", 63_700, 10.0, 100),
            stock("0011", "まね建設", 7_312, 1.0, 1_200),
            stock("0012", "みたて運輸", 29_150, 5.0, 300),
            stock("0013", "なぞらえ食品ホールディングス", 41_600, 10.0, 200),
            stock("0014", "うつし不動産", 15_885, 5.0, 600),
            stock("0015", "たとえ通信", 112_500, 50.0, 100),
            stock("0016", "ならい機械", 26_040, 5.0, 400),
        ];
        stocks.truncate(symbols);
        Ok(DemoDesk {
            random: Random::new(seed),
            speed,
            swing,
            at_ms: 0,
            stocks,
            halted: false,
        })
    }

    /// 1 日が終わったか。
    #[must_use]
    pub fn finished(&self) -> bool {
        self.at_ms >= END_MS
    }

    /// `now_ms`（本当の時間）まで、デモの 1 日を進める。
    fn advance(&mut self, now_ms: u64) {
        let target = ((now_ms as f64 * self.speed) as u64).min(END_MS);
        while self.at_ms + STEP_MS <= target {
            self.at_ms += STEP_MS;
            self.step();
        }
    }

    fn step(&mut self) {
        let at = self.at_ms;
        // 銘柄どうしは、いっしょに動く部分と、別々に動く部分がある。
        let market = self.random.normal();
        for stock in &mut self.stocks {
            // 乱数は、段階に関係なく同じ数だけ引く（押しても、ほかの銘柄の動きが変わらない）。
            let own = self.random.normal();
            let heat: [f64; 7] = std::array::from_fn(|_| self.random.normal());
            let size = if at < OPEN_MS { 0.0004 } else { 0.0018 };
            stock.price10 *= 1.0 + size * (0.77 * market + 0.64 * own);
            for (level, push) in stock.heat.iter_mut().zip(heat) {
                // 真ん中へ少しずつ戻りながら揺れる。
                *level = (*level + (128.0 - *level) * 0.04 + push * self.swing).clamp(0.0, 255.0);
            }
            let quote = stock.quote10();
            match stock.phase {
                Phase::Picked if at >= ORDER_MS => stock.phase = Phase::Waiting,
                Phase::Waiting if at >= OPEN_MS => {
                    stock.phase = Phase::Holding;
                    stock.buy(quote, stock.unit);
                }
                Phase::Holding if at >= LAST_MS => {
                    stock.phase = Phase::Closing;
                    stock.close_at = at + FILL_MS;
                    stock.limits.clear();
                }
                Phase::Holding => stock.fill_limits(at),
                Phase::Closing if at >= stock.close_at => stock.sell(quote, stock.held),
                _ => {}
            }
        }
    }

    fn row(&self, index: usize) -> Row {
        let stock = &self.stocks[index];
        let gap = index == 1 && GAP_MS.contains(&self.at_ms);
        let mark = stock.exit10.unwrap_or_else(|| stock.quote10());
        // 返した株の損益と、持っている株の含み損益。
        let pnl10 = stock.entry10.map(|_| {
            stock.realized10 + i64::from(stock.quote10()) * i64::from(stock.held) - stock.cost10
        });
        let filled = stock
            .filled
            .as_ref()
            .filter(|(until, _)| self.at_ms < *until)
            .map(|(_, text)| text.clone());
        let opened = self.at_ms >= OPEN_MS && self.at_ms < LAST_MS;
        Row {
            code: stock.code.to_string(),
            name: stock.name.to_string(),
            phase: stock.phase,
            shares: stock.shares,
            entry10: stock.entry10,
            price10: (!gap).then_some(mark),
            pnl_yen: pnl10.map(|p| p / 10),
            heat: (opened && !gap).then(|| stock.heat.map(|h| h as u8)),
            note: filled,
            limits: stock.limits.clone(),
        }
    }
}

impl Desk for DemoDesk {
    fn rows(&mut self, now_ms: u64) -> Vec<Row> {
        self.advance(now_ms);
        (0..self.stocks.len()).map(|i| self.row(i)).collect()
    }

    fn press(&mut self, slot: usize, now_ms: u64) -> Result<(), String> {
        self.advance(now_ms);
        let at = self.at_ms;
        let stock = self.stocks.get_mut(slot).ok_or("銘柄が無い")?;
        match stock.phase {
            Phase::Picked => stock.phase = Phase::Skipped,
            Phase::Holding => {
                stock.phase = Phase::Closing;
                stock.close_at = at + FILL_MS;
                // 成行で返す前に、待っている指値は全部消す。
                stock.limits.clear();
            }
            Phase::Waiting => return Err("寄り付くまで待つ".to_string()),
            Phase::Closing => return Err("もう返済の注文中".to_string()),
            Phase::Closed => return Err("もう返済済み".to_string()),
            Phase::Skipped => return Err("見送った銘柄".to_string()),
            Phase::Stopped => return Err("止まっている".to_string()),
        }
        Ok(())
    }

    fn limit(
        &mut self,
        slot: usize,
        side: Side,
        level: u8,
        now_ms: u64,
    ) -> Result<LimitAnswer, String> {
        self.advance(now_ms);
        let gap = slot == 1 && GAP_MS.contains(&self.at_ms);
        if self.halted {
            return Err("全部返済のあと。注文は出さない".to_string());
        }
        let stock = self.stocks.get_mut(slot).ok_or("銘柄が無い")?;
        if level >= LIMIT_LEVELS {
            return Err("段が無い".to_string());
        }
        if stock.phase != Phase::Holding {
            return Err("指値は、持っている間だけ".to_string());
        }
        // 指値は返済だけ。デモの玉は買い建てなので、買い（買い増し）は断る。
        if side == Side::Buy {
            return Err("買い増しはしない".to_string());
        }
        // 同じ段をもう一度押したら、取り消し。値段が古くても、取り消しはできる。
        if let Some(i) = stock
            .limits
            .iter()
            .position(|l| l.side == side && l.level == level)
        {
            return Ok(LimitAnswer::Canceled(stock.limits.remove(i)));
        }
        if gap {
            return Err("値段が古い".to_string());
        }
        let waiting: u32 = stock.limits.iter().map(|l| l.shares).sum();
        if waiting + stock.unit > stock.held {
            return Err("売れる株が残っていない".to_string());
        }
        let price10 = stock.limit10(side, level);
        let limit = Limit {
            side,
            level,
            price10,
            shares: stock.unit,
        };
        stock.limits.push(limit);
        Ok(LimitAnswer::Placed(limit))
    }

    fn close_all(&mut self, now_ms: u64) -> Result<String, String> {
        self.advance(now_ms);
        let at = self.at_ms;
        self.halted = true;
        let (mut closing, mut canceled, mut dropped) = (0, 0, 0);
        for stock in &mut self.stocks {
            canceled += stock.limits.len();
            stock.limits.clear();
            match stock.phase {
                // まだ建てていない銘柄は、建てない。
                Phase::Picked | Phase::Waiting => {
                    stock.phase = Phase::Skipped;
                    dropped += 1;
                }
                Phase::Holding => {
                    stock.phase = Phase::Closing;
                    stock.close_at = at + FILL_MS;
                    closing += 1;
                }
                _ => {}
            }
        }
        Ok(format!(
            "全部返済: 成行の返済 {closing} 銘柄、指値の取消 {canceled} 本、建てるのをやめた {dropped} 銘柄"
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn phases(desk: &mut DemoDesk, now: u64) -> Vec<Phase> {
        desk.rows(now).into_iter().map(|r| r.phase).collect()
    }

    #[test]
    fn the_day_runs_to_the_end_without_a_press() {
        let mut d = DemoDesk::new(1, 1.0).unwrap();
        assert_eq!(phases(&mut d, 0), [Phase::Picked; 4]);
        assert_eq!(phases(&mut d, 16_000), [Phase::Waiting; 4]);
        assert_eq!(phases(&mut d, 21_000), [Phase::Holding; 4]);
        assert_eq!(phases(&mut d, 110_500), [Phase::Closing; 4]);
        assert!(!d.finished());
        let rows = d.rows(200_000);
        assert!(d.finished());
        assert!(rows.iter().all(|r| r.phase == Phase::Closed));
        assert!(rows.iter().all(|r| r.pnl_yen.is_some()));
    }

    #[test]
    fn same_seed_same_day_however_often_it_is_asked() {
        let mut often = DemoDesk::new(7, 2.0).unwrap();
        for now in (0..30_000).step_by(37) {
            often.rows(now);
        }
        let mut once = DemoDesk::new(7, 2.0).unwrap();
        assert_eq!(often.rows(30_000), once.rows(30_000));
        let mut other = DemoDesk::new(8, 2.0).unwrap();
        assert_ne!(once.rows(30_000), other.rows(30_000));
    }

    #[test]
    fn skip_and_close_touch_only_one_symbol() {
        let mut d = DemoDesk::new(1, 1.0).unwrap();
        d.press(0, 1000).unwrap();
        assert!(d.press(0, 1100).is_err());
        assert!(d.press(1, 16_000).is_err());
        d.press(2, 30_000).unwrap();
        let after = phases(&mut d, 30_000);
        assert_eq!(
            after,
            [
                Phase::Skipped,
                Phase::Holding,
                Phase::Closing,
                Phase::Holding
            ]
        );
        let closed = d.rows(31_400)[2].clone();
        assert_eq!(closed.phase, Phase::Closed);
        // 返したあとは、値段が動いても損益は変わらない。
        assert_eq!(d.rows(90_000)[2].pnl_yen, closed.pnl_yen);
        // 押しても、ほかの銘柄の値動きは変わらない。
        let mut untouched = DemoDesk::new(1, 1.0).unwrap();
        assert_eq!(d.rows(90_000)[3], untouched.rows(90_000)[3]);
        assert!(d.press(9, 90_000).is_err());
    }

    #[test]
    fn the_gap_has_no_price_and_no_book() {
        let mut d = DemoDesk::new(1, 1.0).unwrap();
        let rows = d.rows(61_000);
        assert!(rows[1].price10.is_none() && rows[1].heat.is_none());
        assert!(rows[0].price10.is_some() && rows[0].heat.is_some());
        assert!(d.rows(65_000)[1].price10.is_some());
    }

    #[test]
    fn sixteen_symbols_run_the_same_day_on_two_pages() {
        let mut d = DemoDesk::with_symbols(1, 1.0, 16).unwrap();
        let rows = d.rows(30_000);
        assert_eq!(rows.len(), 16);
        let mut codes: Vec<&str> = rows.iter().map(|r| r.code.as_str()).collect();
        codes.dedup();
        assert_eq!(codes.len(), 16);
        // 2 ページ目の銘柄（番号は、行の並びで数える）を返す。ほかは変わらない。
        d.press(12, 30_000).unwrap();
        let after = phases(&mut d, 31_400);
        assert_eq!(after[12], Phase::Closed);
        assert!(
            after
                .iter()
                .enumerate()
                .all(|(i, p)| i == 12 || *p == Phase::Holding)
        );
        assert!(d.press(16, 31_400).is_err());
        // 8 つに足りない数も作れる。
        assert_eq!(
            DemoDesk::with_symbols(1, 1.0, 11).unwrap().rows(0).len(),
            11
        );
        assert!(DemoDesk::with_symbols(1, 1.0, 0).is_err());
        assert!(DemoDesk::with_symbols(1, 1.0, 17).is_err());
    }

    /// 持っている間の、1 番目の銘柄。
    fn first(d: &mut DemoDesk, now: u64) -> Row {
        d.rows(now).remove(0)
    }

    #[test]
    fn a_limit_never_adds_to_a_position() {
        let mut d = DemoDesk::with_symbols(1, 1.0, 8).unwrap();
        for level in 0..LIMIT_LEVELS {
            assert_eq!(
                d.limit(0, Side::Buy, level, 30_000),
                Err("買い増しはしない".to_string())
            );
        }
        // 株数も、待っている指値も、変わらない。押さなかった 1 日と同じ。
        let row = first(&mut d, 30_000);
        assert_eq!(row.shares, 400);
        assert!(row.limits.is_empty());
        let mut untouched = DemoDesk::with_symbols(1, 1.0, 8).unwrap();
        assert_eq!(d.rows(90_000), untouched.rows(90_000));
    }

    #[test]
    fn the_same_pad_again_cancels_the_limit() {
        let mut d = DemoDesk::with_symbols(1, 1.0, 8).unwrap();
        let before = first(&mut d, 30_000);
        let Ok(LimitAnswer::Placed(limit)) = d.limit(0, Side::Sell, 3, 30_000) else {
            panic!("指値が出ない");
        };
        // 3% 上。呼値に合っている。
        let price = f64::from(before.price10.unwrap());
        assert!(f64::from(limit.price10) >= price * 1.03);
        assert!(f64::from(limit.price10) < price * 1.03 + 5.0);
        assert_eq!(limit.price10 % 5, 0);
        assert_eq!(first(&mut d, 30_200).limits, [limit]);
        assert_eq!(
            d.limit(0, Side::Sell, 3, 30_400),
            Ok(LimitAnswer::Canceled(limit))
        );
        assert!(first(&mut d, 30_400).limits.is_empty());
        // 取り消したあとは、押さなかった 1 日と同じ。
        let mut untouched = DemoDesk::with_symbols(1, 1.0, 8).unwrap();
        assert_eq!(d.rows(90_000), untouched.rows(90_000));
    }

    #[test]
    fn a_sell_limit_closes_the_position_at_its_price() {
        let mut d = DemoDesk::with_symbols(1, 1.0, 8).unwrap();
        let before = first(&mut d, 30_000);
        let Ok(LimitAnswer::Placed(limit)) = d.limit(0, Side::Sell, 0, 30_000) else {
            panic!("指値が出ない");
        };
        // 最良買い気配の 1 呼値上。
        assert_eq!(limit.price10, before.price10.unwrap() + 5);
        let mut now = 30_000;
        while first(&mut d, now).phase == Phase::Holding {
            now += 200;
            assert!(now < 100_000, "約定しない");
        }
        let closed = first(&mut d, now);
        assert_eq!(closed.phase, Phase::Closed);
        assert!(closed.limits.is_empty());
        let gain = i64::from(limit.price10) - i64::from(before.entry10.unwrap());
        assert_eq!(closed.pnl_yen, Some(gain * 400 / 10));
        assert_eq!(first(&mut d, 118_000).pnl_yen, closed.pnl_yen);
    }

    #[test]
    fn limits_are_refused_outside_the_rules() {
        let mut d = DemoDesk::with_symbols(1, 1.0, 8).unwrap();
        // 持っていない間は受けない。
        assert!(d.limit(0, Side::Sell, 0, 1_000).is_err());
        assert!(d.limit(0, Side::Sell, 0, 16_000).is_err());
        assert!(d.limit(0, Side::Sell, 4, 30_000).is_err());
        assert!(d.limit(9, Side::Sell, 0, 30_000).is_err());
        // 売りは、持っている株まで（1 回ぶんしか持っていない）。
        assert!(d.limit(0, Side::Sell, 3, 30_000).is_ok());
        assert!(d.limit(0, Side::Sell, 2, 30_000).is_err());
        // 成行で返すと、待っている指値は消える。そのあとは受けない。
        d.press(0, 30_200).unwrap();
        assert!(first(&mut d, 30_200).limits.is_empty());
        assert!(d.limit(0, Side::Sell, 3, 30_600).is_err());
        // 値段が古い間は、出せない。取り消しはできる。
        assert!(d.limit(1, Side::Sell, 3, 50_000).is_ok());
        assert_eq!(
            d.limit(1, Side::Sell, 2, 61_000),
            Err("値段が古い".to_string())
        );
        assert!(matches!(
            d.limit(1, Side::Sell, 3, 61_200),
            Ok(LimitAnswer::Canceled(_))
        ));
        // 引け前には、残った指値が消える。
        assert!(d.limit(2, Side::Sell, 3, 70_000).is_ok());
        assert!(d.rows(110_400).iter().all(|r| r.limits.is_empty()));
    }

    #[test]
    fn close_all_cancels_limits_and_closes_every_page() {
        let mut d = DemoDesk::with_symbols(1, 1.0, 16).unwrap();
        assert!(d.limit(0, Side::Sell, 3, 30_000).is_ok());
        assert!(d.limit(12, Side::Sell, 3, 30_000).is_ok());
        // 1 つは先に返しておく。
        d.press(5, 30_000).unwrap();
        assert_eq!(
            d.close_all(31_000).unwrap(),
            "全部返済: 成行の返済 15 銘柄、指値の取消 2 本、建てるのをやめた 0 銘柄"
        );
        let rows = d.rows(31_000);
        assert!(rows.iter().all(|r| r.limits.is_empty()));
        assert!(
            rows.iter()
                .all(|r| matches!(r.phase, Phase::Closing | Phase::Closed))
        );
        assert!(d.rows(32_400).iter().all(|r| r.phase == Phase::Closed));
        // そのあとは、注文を受けない。もう一度押しても、することが無いだけ。
        assert!(d.limit(0, Side::Sell, 0, 32_400).is_err());
        assert!(d.close_all(33_000).unwrap().contains("返済 0 銘柄"));
        // 寄り前と寄り待ちなら、建てない。1 日の終わりまで、そのまま。
        for now in [1_000, 16_000] {
            let mut early = DemoDesk::with_symbols(1, 1.0, 8).unwrap();
            assert!(early.close_all(now).unwrap().ends_with("やめた 8 銘柄"));
            assert_eq!(phases(&mut early, 118_000), [Phase::Skipped; 8]);
        }
    }

    #[test]
    fn speed_is_checked() {
        assert!(DemoDesk::new(1, 0.0).is_err());
        assert!(DemoDesk::new(1, f64::NAN).is_err());
    }
}
