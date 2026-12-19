//! デモの相手: 架空の 4 銘柄の 1 日を、2 分ほどに縮めて流す。**紙の上だけ。外とは通信しない。**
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

use crate::desk::{Desk, MAX_ROWS, Phase, Row};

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
}

impl Stock {
    fn quote10(&self) -> u32 {
        ((self.price10 / self.tick10).round().max(1.0) * self.tick10) as u32
    }
}

/// デモの相手。
#[derive(Debug, Clone)]
pub struct DemoDesk {
    random: Random,
    speed: f64,
    /// どこまで進めたか（デモの中のミリ秒）。
    at_ms: u64,
    stocks: [Stock; MAX_ROWS],
}

impl DemoDesk {
    /// 速さは 1 がふつう。2 なら 2 倍で流れる。
    ///
    /// # Errors
    ///
    /// 速さが 0.1〜100 の外のとき。
    pub fn new(seed: u64, speed: f64) -> Result<DemoDesk, String> {
        if !(0.1..=100.0).contains(&speed) {
            return Err(format!("速さは 0.1〜100: {speed}"));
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
        };
        Ok(DemoDesk {
            random: Random::new(seed),
            speed,
            at_ms: 0,
            stocks: [
                stock("0001", "サンプル電機", 24_800, 5.0, 400),
                stock("0002", "みほん製作所", 81_200, 10.0, 100),
                stock("0003", "れいだい化学工業ホールディングス", 12_365, 5.0, 800),
                stock("0004", "かくう重工", 34_550, 5.0, 200),
            ],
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
                *level = (*level + (128.0 - *level) * 0.04 + push * 22.0).clamp(0.0, 255.0);
            }
            let quote = stock.quote10();
            match stock.phase {
                Phase::Picked if at >= ORDER_MS => stock.phase = Phase::Waiting,
                Phase::Waiting if at >= OPEN_MS => {
                    stock.phase = Phase::Holding;
                    stock.entry10 = Some(quote);
                }
                Phase::Holding if at >= LAST_MS => {
                    stock.phase = Phase::Closing;
                    stock.close_at = at + FILL_MS;
                }
                Phase::Closing if at >= stock.close_at => {
                    stock.phase = Phase::Closed;
                    stock.exit10 = Some(quote);
                }
                _ => {}
            }
        }
    }

    fn row(&self, index: usize) -> Row {
        let stock = &self.stocks[index];
        let gap = index == 1 && GAP_MS.contains(&self.at_ms);
        let mark = stock.exit10.unwrap_or_else(|| stock.quote10());
        let pnl10 = stock
            .entry10
            .map(|entry| (i64::from(mark) - i64::from(entry)) * i64::from(stock.shares));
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
            note: None,
        }
    }
}

impl Desk for DemoDesk {
    fn rows(&mut self, now_ms: u64) -> Vec<Row> {
        self.advance(now_ms);
        (0..MAX_ROWS).map(|i| self.row(i)).collect()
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
            }
            Phase::Waiting => return Err("寄り付くまで待つ".to_string()),
            Phase::Closing => return Err("もう返済の注文中".to_string()),
            Phase::Closed => return Err("もう返済済み".to_string()),
            Phase::Skipped => return Err("見送った銘柄".to_string()),
            Phase::Stopped => return Err("止まっている".to_string()),
        }
        Ok(())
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
    fn speed_is_checked() {
        assert!(DemoDesk::new(1, 0.0).is_err());
        assert!(DemoDesk::new(1, f64::NAN).is_err());
    }
}
