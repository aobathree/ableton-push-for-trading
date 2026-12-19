//! 盤面と、取引の相手のつなぎ目。
//!
//! 盤面（Push 2 の表示・パッド）は注文のことを知らない。[`Desk`] に「いまの行」を聞き、押されたことを伝えるだけ。
//! このリポジトリにあるのは、架空の相手（[`crate::demo`]）だけ。本物につなぐなら、[`Desk`] を自分で実装する
//! （`docs/broker-integration.md`）。
//!
//! 値段はすべて円の 10 倍の整数（`12_345` = 1,234.5 円）。

/// 並べる銘柄の数の上限。
pub const MAX_ROWS: usize = 4;

/// 1 銘柄のいまの段階。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Phase {
    /// 選ばれた。まだ注文は出ていない。押すと見送り。
    Picked,
    /// 見送った。この日はもう何もしない。
    Skipped,
    /// 新規の注文を出した。約定を待っている。
    Waiting,
    /// 建玉がある。押すと返済。
    Holding,
    /// 返済の注文を出した。約定を待っている。
    Closing,
    /// 返済が終わった。
    Closed,
    /// 止まっている（読めない、想定と違う）。人が証券会社の画面で確かめる。
    Stopped,
}

impl Phase {
    /// 押して効く段階か。
    #[must_use]
    pub const fn pressable(self) -> bool {
        matches!(self, Self::Picked | Self::Holding)
    }
}

/// 盤面に出す 1 銘柄ぶん。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// 銘柄コード。
    pub code: String,
    /// 銘柄名（省略形）。
    pub name: String,
    /// いまの段階。
    pub phase: Phase,
    /// 株数。
    pub shares: u32,
    /// 建値。複数の玉に分かれていれば、株数で重みを付けた平均。
    pub entry10: Option<u32>,
    /// 現価格（最良買い気配。無ければ相手が持つ現在値）。古ければ `None`。
    pub price10: Option<u32>,
    /// 損益（円）。返済の後は、確定した損益。
    pub pnl_yen: Option<i64>,
    /// 板の厚み 0〜255。上から 売りの遠・中・近、最良、買いの近・中・遠。古ければ `None`。
    pub heat: Option<[u8; 7]>,
    /// 断られた理由など、短い文。
    pub note: Option<String>,
}

/// 盤面の相手。
pub trait Desk {
    /// いまの行（[`MAX_ROWS`] まで。並びは 1 日の間、変えない）。**待たせない**（盤面が 0.1 秒ごとに呼ぶ）。
    fn rows(&mut self, now_ms: u64) -> Vec<Row>;

    /// `slot` 番目（0 から）のボタンが押された。意味は相手が決める（[`Phase::Picked`] なら見送り、
    /// [`Phase::Holding`] なら返済）。**待たせない**。
    ///
    /// # Errors
    ///
    /// 受けなかったとき。理由の短い文。
    fn press(&mut self, slot: usize, now_ms: u64) -> Result<(), String>;
}
