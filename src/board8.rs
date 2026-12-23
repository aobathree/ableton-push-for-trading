//! 盤面: 8 銘柄を並べて見て、1 銘柄に 1 回押すだけで返す。
//!
//! 16 銘柄までを、8 銘柄ずつ 2 ページで見られる。設計は `docs/design-16.md`。1 銘柄に、表示の 120 ドットと、その真下のパッド 1 列を使う。
//! 既定（[`Settings::default`]）は、上の 7 段が板・気配、いちばん下の段が返済のボタン。
//! 設定で、返済のボタンを表示のすぐ下のボタンにし（[`ExitBy::Button`]）、パッドを指値のボタンにし（[`PadUse::Trade`]）、
//! Record のボタンの長押しで全銘柄を返す（[`Settings::close_all`]）こともできる。
//!
//! この module は **口には触らない。** [`Row`] から、パッド 64 個のランプと表示の絵を作り、
//! 届いた押しを、効かせるか捨てるかに分けるだけ。実機につないで回すのは [`run`]（中身は `live`）。
//!
//! 盤面は注文のことを知らない。押されたことを [`Desk`](crate::desk::Desk) に伝え、断られたら理由を出す。
//! 持ち高も覚えない。出すのは、いつも最後に聞いた行。

mod live;

pub use live::{End, Options, RunError, View, run};

use crate::desk::{LIMIT_LEVELS, Limit, LimitAnswer, Phase, Row, Side};
use crate::frame::{Color, HEIGHT, Picture, WIDTH};
use crate::lamp::{self, LOWER_BUTTONS, Lamp, PAGE_BUTTONS, RECORD_BUTTON};
use crate::midi::Message;
use crate::text::Font;

/// 1 ページに並べる銘柄の数（Push 2 のパッドの列の数）。
pub const MAX_ROWS: usize = 8;
/// ページの数の上限。銘柄は、いちばん多くて [`MAX_ROWS`] × これ（16 銘柄）。
pub const MAX_PAGES: usize = 2;

/// 1 銘柄ぶんの表示の幅（ドット）。パッド 1 列の真上。
pub const BLOCK_WIDTH: usize = WIDTH / MAX_ROWS;
/// 銘柄の中の、左右の余白（ドット）。
const MARGIN: usize = 6;

/// パッドの色の番号。仕様書に色が書いてある番号（0 と 122〜127）。ふだんの配色は、これだけを使う。
const PAD_BRIGHT: u8 = 122;
const PAD_MIDDLE: u8 = 123;
const PAD_DARK: u8 = 124;
const PAD_BLUE: u8 = 125;
const PAD_GREEN: u8 = 126;
const PAD_RED: u8 = 127;
/// クリスマスの配色だけで使う番号。何色かは仕様書に無く、実機の色見本を見て選んだ（機器の設定で変わりうる）。
const PAD_TREE: u8 = 32;
const PAD_GOLD: u8 = 29;
/// 板を売り買いの色で出すときの、はじめの色（淡い空色と桃）。これも仕様書に無い番号。
/// Push 2 の実機のデモで見比べて選んだ（機器の設定で変わりうる）。
const PAD_SELL: u8 = 46;
const PAD_BUY: u8 = 52;

const INK: Color = Color::WHITE;
const DIM: Color = Color::rgb(150, 150, 150);
const FAINT: Color = Color::rgb(90, 90, 90);
const LINE: Color = Color::rgb(60, 60, 60);
const NOTE: Color = Color::rgb(255, 210, 0);
const BLUE: Color = Color::rgb(90, 175, 255);
const RED: Color = Color::rgb(255, 85, 85);
const ALERT: Color = Color::rgb(200, 0, 0);
const GOLD: Color = Color::rgb(255, 200, 60);
const TREE: Color = Color::rgb(0, 100, 45);
/// ページの札と、見えていないページの出来事の帯の地。
const AWAY: Color = Color::rgb(70, 70, 110);

/// 銘柄を待つ間の、区切りの線の長さ（ドット。上の端と下の端から）。真ん中に出す文に、かからない長さ。
const WAITING_LINE: usize = 36;

/// いちばん多いときの銘柄の数。
const MAX_SYMBOLS: usize = MAX_ROWS * MAX_PAGES;
/// Page のボタンの明るさ。その向きにページがある、その向きのページに、止まった銘柄か、損が大きい銘柄がある。
const PAGE_ON: u8 = 48;
const PAGE_BRIGHT: u8 = 127;
/// 表示の上の端に出す帯の高さ（ドット）。
const BAND_HEIGHT: usize = 28;

/// 生きている印が 1 つ進む間隔。
const BEAT_MS: u64 = 1000;
/// 表示の上の端を進む印の、幅と高さ（ドット）。
const BEAT_WIDTH: usize = 24;
const BEAT_HEIGHT: usize = 3;

/// 益と損を、どの色で出すか。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PnlColors {
    /// 益が青（クリスマスの配色では金）、損が赤（既定）。
    #[default]
    LossRed,
    /// 益が赤、損が青（金）。日本の株の画面に多い並び。
    GainRed,
}

/// 配色。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    /// ふだんの配色（既定）。緑 = 返済できる、のように、1 つの色に 1 つの意味。仕様書にある色だけ。
    #[default]
    Standard,
    /// クリスマスの配色。赤 = 返済できる。板は 消灯 → 緑 → 金 → 白。
    Christmas,
}

/// 上の 7 段の板を、どう光らせるか。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum HeatView {
    /// 厚みを明るさだけで出す。
    Levels,
    /// 売りと買いを色で分ける。ふつうの厚みは暗い灰、厚い所だけ色が付く。
    Sides,
    /// 真ん中の段から、上へ売り、下へ買いの棒が伸びる。近・中・遠の別は出さない（既定）。
    #[default]
    Bars,
}

/// 銘柄のボタンを、どこに置くか。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ExitBy {
    /// いちばん下の段のパッド。板は上の 7 段（既定）。
    #[default]
    Pad,
    /// 表示のすぐ下のボタン。パッドは 8 段とも板になる（押して何が起きるかは [`PadUse`] で決める）。
    Button,
}

/// パッドを押すと、何が起きるか。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PadUse {
    /// 板を見るだけ（既定）。
    #[default]
    Board,
    /// 指値の売り買い。上の 4 段が売り、下の 4 段が買い。真ん中に近いほど、いまの値段に近い。
    /// 待っている指値がある段は、白く点滅する。同じ段をもう一度押すと取り消し。
    /// 銘柄のボタンが表示のすぐ下にある（[`ExitBy::Button`]）ときだけ使える。
    Trade,
}

/// 決めておく数字。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settings {
    /// パッドを叩いた強さが、これより弱ければ捨てる（1〜127）。
    pub min_velocity: u8,
    /// 同じボタンが効いてから、次が効くまでの長さ。その間の押しは捨てる。
    pub repeat_ms: u64,
    /// 断られた理由や、弱い押しの知らせを出しておく長さ。
    pub notice_ms: u64,
    /// 損がここまで来たら、損益を赤で塗りつぶして知らせる（1 = 0.01%）。自動では返さない。
    pub alert_bp: u32,
    /// 表示のすぐ下のボタン 8 つのランプで、益か損かを出すか。
    pub pnl_lamps: bool,
    pub colors: PnlColors,
    pub theme: Theme,
    pub heat_view: HeatView,
    pub exit_by: ExitBy,
    pub pads: PadUse,
    /// [`HeatView::Sides`] と [`HeatView::Bars`] の、売りと買いのパッドの色の番号。
    pub sell_pad: u8,
    pub buy_pad: u8,
    /// ページの数（1〜[`MAX_PAGES`]）。1 なら 8 銘柄までで、Page のボタンは読まない。
    pub pages: usize,
    /// ページを替えてから、パッドの押しを捨てる長さ（替わる前の銘柄のつもりで押したものかもしれない）。
    pub page_guard_ms: u64,
    /// Record のボタン（左下の赤い丸）の長押しを、緊急時の全銘柄返済に使うか。
    pub close_all: bool,
    /// 全銘柄返済が効くまで、Record のボタンを押し続ける長さ。このボタンは強さが届かないので、長さで押しまちがいを防ぐ。
    pub hold_ms: u64,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            min_velocity: 25,
            repeat_ms: 300,
            notice_ms: 3000,
            alert_bp: 300,
            pnl_lamps: true,
            colors: PnlColors::default(),
            theme: Theme::default(),
            heat_view: HeatView::default(),
            exit_by: ExitBy::default(),
            pads: PadUse::default(),
            sell_pad: PAD_SELL,
            buy_pad: PAD_BUY,
            pages: 1,
            page_guard_ms: 300,
            close_all: false,
            hold_ms: 1000,
        }
    }
}

impl Settings {
    /// # Errors
    ///
    /// 使えない数字のとき。
    pub fn check(&self) -> Result<(), String> {
        if !(1..=127).contains(&self.min_velocity) {
            return Err(format!("強さの下限は 1〜127: {}", self.min_velocity));
        }
        if self.alert_bp == 0 {
            return Err("損を知らせる所は 0.01% 以上".to_string());
        }
        // 0 は消灯、126 と 127 はボタン（返済できる・止まった）の色。板に使うと読み違える。
        for pad in [self.sell_pad, self.buy_pad] {
            if !(1..=125).contains(&pad) {
                return Err(format!("板の色の番号は 1〜125: {pad}"));
            }
        }
        if !(1..=MAX_PAGES).contains(&self.pages) {
            return Err(format!("ページの数は 1〜{MAX_PAGES}: {}", self.pages));
        }
        if self.sell_pad == self.buy_pad {
            return Err("板の売りと買いが同じ色".to_string());
        }
        if self.pads == PadUse::Trade && self.exit_by != ExitBy::Button {
            return Err(
                "パッドで売り買いをするなら、銘柄のボタンは表示のすぐ下（--exit button）"
                    .to_string(),
            );
        }
        Ok(())
    }
}

/// 届いたものを、どう読んだか。
///
/// `slot` は、相手の行の並びで数えた銘柄の番号（0 から）。**列の番号ではない。**
/// 押しが届いたときに見えていたページから決めるので、そのあとでページを替えても、指す銘柄は変わらない。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// ボタンの押しではない（離した、板のパッド、つまみ、圧力、銘柄の無い列、行き先の無いページ替え）。
    None,
    /// ページを替えた。`page` は替わった先（0 から）。
    Turned { page: usize },
    /// ページを替えた直後なので捨てた。
    AfterTurn { slot: usize },
    /// 弱すぎるので捨てた。
    Weak { slot: usize, velocity: u8 },
    /// 同じボタンの連打なので捨てた。
    Repeat { slot: usize },
    /// 効かせる。相手に伝える。
    Go { slot: usize, velocity: u8 },
    /// Record のボタンを押し続けた。相手に、全部の銘柄の返済を伝える。
    CloseAll,
    /// 指値のパッド。相手に伝える（その段に指値が待っていれば取り消し、無ければ出す）。
    Limit {
        slot: usize,
        side: Side,
        level: u8,
        velocity: u8,
    },
}

/// 上から `i` 番目（0〜7）のパッドの、指値の向きと段。上の 4 段が売り、下の 4 段が買い。
const fn limit_at(i: u8) -> (Side, u8) {
    if i < LIMIT_LEVELS {
        (Side::Sell, LIMIT_LEVELS - 1 - i)
    } else {
        (Side::Buy, i - LIMIT_LEVELS)
    }
}

/// 指値の言葉（「買 2,470×400」）。
#[must_use]
pub fn limit_text(limit: &Limit) -> String {
    format!(
        "{} {}×{}",
        limit.side.text(),
        price_text(limit.price10),
        commas(u64::from(limit.shares))
    )
}

/// 指値のパッドへの返事の言葉。
#[must_use]
pub fn answer_text(answer: &LimitAnswer) -> String {
    match answer {
        LimitAnswer::Placed(limit) => format!("指値 {}", limit_text(limit)),
        LimitAnswer::Canceled(limit) => format!("取消 {}", limit_text(limit)),
    }
}

/// 盤面。
#[derive(Debug, Clone)]
pub struct Board {
    settings: Settings,
    rows: Vec<Row>,
    /// いま見ているページ（0 から）。
    page: usize,
    /// 最後にページを替えた時刻。
    turned_ms: Option<u64>,
    /// 最後に効いた押しの時刻。銘柄ごと。
    pressed_ms: [Option<u64>; MAX_SYMBOLS],
    /// 最後に効いた指値の押しの時刻。パッドごと（ノート番号 − 36）。
    pad_ms: [Option<u64>; 64],
    /// 文字の画面で、指値のキーが効く列（0〜7）。
    cursor: usize,
    /// Record のボタンを押しはじめた時刻。離すか、効いたら消す。
    record_ms: Option<u64>,
    /// しばらく出しておく知らせと、出した時刻。銘柄ごと。
    notices: [Option<(u64, String)>; MAX_SYMBOLS],
    /// 見えていないページの出来事。出した時刻、赤で出すか、文。
    away: Option<(u64, bool, String)>,
    /// Push 2 から何も届いていない、と表示で知らせているか。
    silent: bool,
}

/// Record のボタンを押している間に出す文。
pub const HOLD_TEXT: &str = "押し続けると、全部の銘柄を成行で返済する。離すとやめる";

/// Push 2 から何も届かないときに出す文。
pub const SILENT_TEXT: &str =
    "Push 2 から何も届いていない。押しが効かない。Push 2 の電源を切って、3 秒待って入れ直す";

/// 段階の言葉。
#[must_use]
pub const fn phase_text(phase: Phase) -> &'static str {
    match phase {
        Phase::Picked => "選定",
        Phase::Skipped => "見送り",
        Phase::Waiting => "寄り待ち",
        Phase::Holding => "保有中",
        Phase::Closing => "返済の注文中",
        Phase::Closed => "返済済み",
        Phase::Stopped => "停止",
    }
}

/// 段階の帯に出す言葉。幅が 120 ドットしかないので、短くする。保有中だけは、押すと何が起きるかを書く。
const fn band_text(phase: Phase) -> &'static str {
    match phase {
        Phase::Picked => "選定 押すと見送り",
        Phase::Holding => "保有 押すと返済",
        Phase::Closing => "返済の注文中",
        Phase::Stopped => "停止 証券の画面へ",
        other => phase_text(other),
    }
}

/// 段階の帯の、地の色と字の色。
const fn phase_colors(theme: Theme, phase: Phase) -> (Color, Color) {
    if matches!(theme, Theme::Christmas) {
        match phase {
            Phase::Picked => return (Color::rgb(235, 235, 235), TREE),
            Phase::Waiting => return (TREE, INK),
            Phase::Holding => return (Color::rgb(205, 20, 35), INK),
            Phase::Closing => return (GOLD, Color::BLACK),
            Phase::Stopped => return (Color::WHITE, ALERT),
            Phase::Closed | Phase::Skipped => {}
        }
    }
    match phase {
        Phase::Picked => (Color::rgb(225, 225, 225), Color::BLACK),
        Phase::Waiting => (Color::rgb(75, 75, 75), INK),
        Phase::Holding => (Color::rgb(0, 190, 70), Color::BLACK),
        Phase::Closing => (NOTE, Color::BLACK),
        Phase::Closed | Phase::Skipped => (Color::rgb(35, 35, 35), DIM),
        Phase::Stopped => (ALERT, INK),
    }
}

fn commas(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}

/// 円の 10 倍の整数を、円の言葉にする。端数が無ければ付けない。
#[must_use]
pub fn price_text(price10: u32) -> String {
    let yen = commas(u64::from(price10 / 10));
    match price10 % 10 {
        0 => yen,
        d => format!("{yen}.{d}"),
    }
}

/// 損益の円。プラスにも印を付ける。
#[must_use]
pub fn yen_text(yen: i64) -> String {
    let sign = match yen {
        0 => "",
        y if y > 0 => "+",
        _ => "-",
    };
    format!("{sign}{}", commas(yen.unsigned_abs()))
}

/// 損益の %。1 = 0.01% を、0.1% の桁に丸める。
#[must_use]
pub fn percent_text(bp: i64) -> String {
    let tenths = (bp.abs() + 5) / 10;
    let sign = match bp {
        _ if tenths == 0 => "",
        b if b > 0 => "+",
        _ => "-",
    };
    format!("{sign}{}.{}%", tenths / 10, tenths % 10)
}

/// 損益が建値の何 % か（1 = 0.01%）。損益か建値か株数が無ければ `None`。
#[must_use]
pub fn pnl_bp(row: &Row) -> Option<i64> {
    let cost10 = i128::from(row.entry10?) * i128::from(row.shares);
    let gain10 = i128::from(row.pnl_yen?) * 10;
    (cost10 > 0).then(|| i64::try_from(gain10 * 10_000 / cost10).unwrap_or(0))
}

/// 現価格が古くて、損益を信じられない。返済の後の損益は確定なので、古くならない。
fn is_stale(row: &Row) -> bool {
    row.price10.is_none() && matches!(row.phase, Phase::Holding | Phase::Closing)
}

/// 上から `i` 番目（0〜6）の、板のパッドのランプ。
fn board_lamp(settings: &Settings, heat: &[u8; 7], i: usize) -> Lamp {
    let value = heat[i];
    let (sell, buy) = (settings.sell_pad, settings.buy_pad);
    let side = Lamp::Solid(if i < 3 { sell } else { buy });
    match settings.heat_view {
        HeatView::Levels => heat_lamp(settings.theme, value),
        // 最良の段は厚みではなく、買いの割合。7 割からを、多い側の色にする（ここはよく動くので、広く灰にする）。
        _ if i == 3 => Lamp::Solid(match value {
            0..=76 => sell,
            77..179 => PAD_DARK,
            _ => buy,
        }),
        // ふつうの 0.8 倍、1.25 倍、2 倍で切る（明るさ = 255 × r² / (r² + 1)）。
        HeatView::Sides => match value {
            0..100 => Lamp::Off,
            100..156 => Lamp::Solid(PAD_DARK),
            156..204 => side,
            _ => Lamp::Solid(PAD_BRIGHT),
        },
        HeatView::Bars if i < 3 => lit(3 - i <= bar_length([heat[0], heat[1], heat[2]]), side),
        HeatView::Bars => lit(i - 3 <= bar_length([heat[4], heat[5], heat[6]]), side),
    }
}

/// 8 段の板で、上から `i` 番目（0〜7）のパッドのランプ。
///
/// `heat` は 7 つのまま。上の 3 段が売りの遠・中・近、下の 3 段が買いの近・中・遠。
/// 真ん中の 2 段は最良気配で、買いの割合を 2 つに分けて出す。上が売りの側、下が買いの側。
fn board_lamp8(settings: &Settings, heat: &[u8; 7], i: usize) -> Lamp {
    let best = heat[3];
    match (i, settings.heat_view) {
        (3, HeatView::Levels) => heat_lamp(settings.theme, 255 - best),
        (4, HeatView::Levels) => heat_lamp(settings.theme, best),
        // 7 割からを、多い側の色にする。そうでなければ暗い灰。
        (3, _) => Lamp::Solid(if best <= 76 {
            settings.sell_pad
        } else {
            PAD_DARK
        }),
        (4, _) => Lamp::Solid(if best >= 179 {
            settings.buy_pad
        } else {
            PAD_DARK
        }),
        _ => board_lamp(settings, heat, if i < 3 { i } else { i - 1 }),
    }
}

const fn lit(on: bool, lamp: Lamp) -> Lamp {
    if on { lamp } else { Lamp::Off }
}

/// 片側の棒の長さ（0〜3）。近・中・遠の「ふつうの何倍か」の平均で決める。
///
/// 1 つの帯の大きな注文だけで伸びきらないように、倍率は 2 で頭打ちにする。
fn bar_length(side: [u8; 3]) -> usize {
    let times = |v: u8| (f64::from(v) / f64::from((255 - v).max(1))).sqrt().min(2.0);
    let mean = side.into_iter().map(times).sum::<f64>() / 3.0;
    [0.85, 1.05, 1.3].iter().filter(|&&cut| mean >= cut).count()
}

/// 板の厚みを 4 段の色にする。ふだんは灰の明るさ。クリスマスは 消灯 → 緑 → 金 → 白。
const fn heat_lamp(theme: Theme, value: u8) -> Lamp {
    let (low, middle) = match theme {
        Theme::Standard => (PAD_DARK, PAD_MIDDLE),
        Theme::Christmas => (PAD_TREE, PAD_GOLD),
    };
    match value {
        0..32 => Lamp::Off,
        32..96 => Lamp::Solid(low),
        96..176 => Lamp::Solid(middle),
        _ => Lamp::Solid(PAD_BRIGHT),
    }
}

/// 幅に収まるように切る。切ったら「…」を付ける。
fn clip(font: &Font, text: &str, px: f32, width: usize) -> String {
    if font.width(text, px) <= width {
        return text.to_string();
    }
    let mut out: String = text.to_string();
    while out.pop().is_some() {
        let short = format!("{out}…");
        if font.width(&short, px) <= width {
            return short;
        }
    }
    String::new()
}

/// `max` から小さくしていって、幅に収まる文字の大きさ。
fn fit(font: &Font, text: &str, max: f32, width: usize) -> f32 {
    let mut px = max;
    while px > 8.0 && font.width(text, px) > width {
        px -= 1.0;
    }
    px
}

/// 銘柄（0 から）の列（1〜8）。
const fn column(slot: usize) -> u8 {
    slot as u8 + 1
}

fn note(column: u8, row: u8) -> u8 {
    lamp::pad_note(column, row).expect("列と段は 1〜8")
}

/// 銘柄のボタン（いちばん下の段のパッド）のノート番号。
#[must_use]
pub fn button_note(slot: usize) -> u8 {
    note(column(slot), 1)
}

impl Board {
    /// # Errors
    ///
    /// 使えない数字のとき。
    pub fn new(settings: Settings) -> Result<Board, String> {
        settings.check()?;
        Ok(Board {
            settings,
            rows: Vec::new(),
            page: 0,
            turned_ms: None,
            pressed_ms: [None; MAX_SYMBOLS],
            pad_ms: [None; 64],
            cursor: 0,
            record_ms: None,
            notices: [const { None }; MAX_SYMBOLS],
            away: None,
            silent: false,
        })
    }

    /// Push 2 から何も届いていないことを、表示の上の端に赤い帯で出す（`true`）か、消す（`false`）。
    ///
    /// 出口と表示の口は生きているのに、入口だけ届かないことがある。そのとき、盤面は光るのに、押しが効かない。
    pub const fn set_silent(&mut self, silent: bool) {
        self.silent = silent;
    }

    #[must_use]
    pub const fn silent(&self) -> bool {
        self.silent
    }

    #[must_use]
    pub fn rows(&self) -> &[Row] {
        &self.rows
    }

    /// 銘柄の呼び名。
    #[must_use]
    pub fn label(&self, slot: usize) -> String {
        self.rows.get(slot).map_or_else(
            || format!("{} 番目", slot + 1),
            |r| format!("{} {}", r.code, r.name),
        )
    }

    /// いま見ているページ（0 から）。
    #[must_use]
    pub const fn page(&self) -> usize {
        self.page
    }

    /// 銘柄があるページの数（1 から）。
    #[must_use]
    pub fn page_count(&self) -> usize {
        self.rows.len().div_ceil(MAX_ROWS).max(1)
    }

    /// 列（0〜7）に見えている銘柄の番号。
    const fn slot_at(&self, column: usize) -> usize {
        self.page * MAX_ROWS + column
    }

    /// ページを替える（`right` なら次、でなければ前）。行き先が無ければ、何もしない。端から端へは回らない。
    pub fn turn(&mut self, right: bool, now_ms: u64) -> Press {
        let to = if right {
            self.page + 1
        } else {
            self.page.wrapping_sub(1)
        };
        if to >= self.page_count() {
            return Press::None;
        }
        self.page = to;
        self.turned_ms = Some(now_ms);
        // 見に来たので、帯は消す。
        self.away = None;
        Press::Turned { page: to }
    }

    /// 相手から聞いた行に入れ替える。段階か知らせが変わったら、その 1 行を返す。
    pub fn update(&mut self, rows: Vec<Row>) -> Vec<String> {
        self.refresh(None, rows)
    }

    /// [`update`](Self::update) と同じ。そのうえで、見えていないページの出来事（約定、返済済み、停止、損が大きい）を、
    /// 表示の上の端の帯にしばらく出す。
    pub fn update_at(&mut self, now_ms: u64, rows: Vec<Row>) -> Vec<String> {
        self.refresh(Some(now_ms), rows)
    }

    fn refresh(&mut self, now_ms: Option<u64>, mut rows: Vec<Row>) -> Vec<String> {
        rows.truncate(MAX_ROWS * self.settings.pages);
        let was_idle = self.idle();
        let mut lines = Vec::new();
        let mut away: Vec<(bool, String)> = Vec::new();
        for (i, new) in rows.iter().enumerate() {
            let old = self.rows.get(i);
            let moved = old.is_none_or(|o| o.phase != new.phase || o.code != new.code);
            if i / MAX_ROWS != self.page
                && let Some(old) = old.filter(|o| o.code == new.code)
            {
                let what = match new.phase {
                    Phase::Stopped if moved => Some((true, "停止".to_string())),
                    Phase::Closed if moved => Some((false, "返済済み".to_string())),
                    Phase::Holding if moved => Some((false, "約定".to_string())),
                    _ if self.alerting(new) && !self.alerting(old) => Some((
                        true,
                        format!("損 {}", percent_text(pnl_bp(new).unwrap_or(0))),
                    )),
                    _ => None,
                };
                if let Some((red, what)) = what {
                    let page = i / MAX_ROWS + 1;
                    away.push((
                        red,
                        format!("{page} ページ目  {} {}  {what}", new.code, new.name),
                    ));
                }
            }
            if moved {
                let mut line = format!("{} {}  → {}", new.code, new.name, phase_text(new.phase));
                if let (Phase::Closed, Some(yen)) = (new.phase, new.pnl_yen) {
                    line += &format!("（損益 {} 円）", yen_text(yen));
                }
                lines.push(line);
            }
            if let Some(text) = &new.note
                && old.is_none_or(|o| o.note.as_ref() != Some(text))
            {
                lines.push(format!("{} {}  知らせ: {text}", new.code, new.name));
            }
        }
        self.rows = rows;
        self.page = self.page.min(self.page_count() - 1);
        // 赤で出すものを先に。いくつもあれば、1 つと数だけ。
        let more = away.len().saturating_sub(1);
        away.sort_by_key(|(red, _)| !red);
        if let (Some(now_ms), Some((red, mut text))) = (now_ms, away.into_iter().next()) {
            if more > 0 {
                text += &format!("（ほか {more} 件）");
            }
            self.away = Some((now_ms, red, text));
        }
        if self.idle() && !was_idle {
            lines.push("全部の銘柄が終わった。盤面は動いている（待機中）".to_string());
        }
        lines
    }

    /// 銘柄が全部終わった（見送りか返済済み）。押すものが無く、待っているだけ。
    #[must_use]
    pub fn idle(&self) -> bool {
        !self.rows.is_empty()
            && self
                .rows
                .iter()
                .all(|r| matches!(r.phase, Phase::Skipped | Phase::Closed))
    }

    /// Push 2 から届いたものを読む。時刻は、届いた時刻。
    ///
    /// 既定では、ボタンは、いちばん下の段のパッドだけ。上の 7 段（板・気配）は、押しても何も起きない。
    /// 設定が [`ExitBy::Button`] なら、ボタンは表示のすぐ下の 8 つになる。
    /// 設定が [`PadUse::Trade`] なら、パッド 64 個が指値のボタンになる（[`Press::Limit`]）。
    /// このボタンは強さが届かないので、弱い押しは捨てられない。
    /// ページが 2 つ以上の設定なら、Page 左・Page 右のボタンも読む（押したときだけ。離すのは読まない）。
    pub fn on_message(&mut self, now_ms: u64, message: &Message) -> Press {
        let by_button = self.settings.exit_by == ExitBy::Button;
        match *message {
            Message::NoteOn { note, velocity } if self.settings.pads == PadUse::Trade => {
                match crate::midi::pad_position(note) {
                    Some((row, column)) => {
                        self.press_pad(usize::from(column), 7 - row, velocity, now_ms)
                    }
                    None => Press::None,
                }
            }
            Message::NoteOn { note, velocity } if !by_button => {
                let Some((0, column)) = crate::midi::pad_position(note) else {
                    return Press::None;
                };
                self.press_column(usize::from(column), velocity, now_ms)
            }
            Message::ControlChange {
                number: RECORD_BUTTON,
                value,
            } if self.settings.close_all => {
                // 押している長さは、`tick` が見る。離したら、やめる。
                self.record_ms = (value == 127).then_some(now_ms);
                Press::None
            }
            Message::ControlChange { number, value: 127 }
                if self.settings.pages > 1 && PAGE_BUTTONS.contains(&number) =>
            {
                self.turn(number == PAGE_BUTTONS[1], now_ms)
            }
            Message::ControlChange { number, value: 127 } if by_button => {
                match LOWER_BUTTONS.iter().position(|&n| n == number) {
                    Some(column) => self.press_column(column, 127, now_ms),
                    None => Press::None,
                }
            }
            _ => Press::None,
        }
    }

    /// 列（0〜7）のボタンが、この強さで押された。いま見えているページの銘柄に結びつける。
    pub fn press_column(&mut self, column: usize, velocity: u8, now_ms: u64) -> Press {
        let slot = self.slot_at(column);
        if column >= MAX_ROWS || slot >= self.rows.len() {
            return Press::None;
        }
        let guard = self.settings.page_guard_ms;
        if self
            .turned_ms
            .is_some_and(|t| now_ms.saturating_sub(t) < guard)
        {
            self.notice(slot, now_ms, "ページ替えの直後".to_string());
            return Press::AfterTurn { slot };
        }
        self.press(slot, velocity, now_ms)
    }

    /// 列（0〜7）の、上から `i` 番目（0〜7）のパッドが、この強さで押された（パッドで売り買いの設定のとき）。
    ///
    /// 弱い押しと、ページ替えの直後は捨てる。連打は、同じパッドだけを捨てる（もう一度押すと取り消しになるため）。
    pub fn press_pad(&mut self, column: usize, i: u8, velocity: u8, now_ms: u64) -> Press {
        let slot = self.slot_at(column);
        if self.settings.pads != PadUse::Trade
            || column >= MAX_ROWS
            || i >= 8
            || slot >= self.rows.len()
        {
            return Press::None;
        }
        let guard = self.settings.page_guard_ms;
        if self
            .turned_ms
            .is_some_and(|t| now_ms.saturating_sub(t) < guard)
        {
            self.notice(slot, now_ms, "ページ替えの直後".to_string());
            return Press::AfterTurn { slot };
        }
        if velocity < self.settings.min_velocity {
            self.notice(slot, now_ms, format!("押しが弱い（{velocity}）"));
            return Press::Weak { slot, velocity };
        }
        let pad = &mut self.pad_ms[usize::from(7 - i) * 8 + column];
        if pad.is_some_and(|t| now_ms.saturating_sub(t) < self.settings.repeat_ms) {
            return Press::Repeat { slot };
        }
        *pad = Some(now_ms);
        let (side, level) = limit_at(i);
        Press::Limit {
            slot,
            side,
            level,
            velocity,
        }
    }

    /// 時間が進んだことを伝える（盤面を回す側が、毎周呼ぶ）。
    ///
    /// Record のボタンを、決めた長さ（[`Settings::hold_ms`]）押し続けていたら、[`Press::CloseAll`]。
    /// 1 回の長押しで 1 回だけ。もう一度効かせるには、離してから押し直す。
    pub fn tick(&mut self, now_ms: u64) -> Press {
        match self.record_ms {
            Some(t) if now_ms.saturating_sub(t) >= self.settings.hold_ms => {
                self.record_ms = None;
                Press::CloseAll
            }
            _ => Press::None,
        }
    }

    /// 長押しを待たずに、全部の銘柄の返済を効かせる（文字の画面のキー）。設定が無ければ、何も起きない。
    #[must_use]
    pub const fn close_all_now(&self) -> Press {
        if self.settings.close_all {
            Press::CloseAll
        } else {
            Press::None
        }
    }

    /// Record のボタンのランプ（色の番号）。使わない設定なら `None`（何も送らない）。
    /// 赤 = 押し続けると全部返済、白 = いま押している。
    #[must_use]
    pub const fn record_lamp(&self) -> Option<u8> {
        match (self.settings.close_all, self.record_ms) {
            (false, _) => None,
            (true, None) => Some(PAD_RED),
            (true, Some(_)) => Some(PAD_BRIGHT),
        }
    }

    /// 表示の上の端の帯に、しばらく文を出す（全部の返済の結果など）。
    pub fn announce(&mut self, now_ms: u64, red: bool, text: String) {
        self.away = Some((now_ms, red, text));
    }

    /// 文字の画面で、指値のキーが効く列（0〜7）。
    #[must_use]
    pub const fn cursor(&self) -> usize {
        self.cursor
    }

    /// 指値のキーが効く列を、右へ 1 つ進める（右の端の次は左の端）。
    pub const fn move_cursor(&mut self) {
        self.cursor = (self.cursor + 1) % MAX_ROWS;
    }

    /// パッドで売り買いの設定か。
    #[must_use]
    pub fn trades(&self) -> bool {
        self.settings.pads == PadUse::Trade
    }

    /// 銘柄（相手の行の並びで数えた番号）のボタンが、この強さで押された。
    pub fn press(&mut self, slot: usize, velocity: u8, now_ms: u64) -> Press {
        if slot >= self.rows.len() {
            return Press::None;
        }
        // 弱い押しは、連打の数えはじめにしない（触れた直後の、本気の押しを捨てないため）。
        if velocity < self.settings.min_velocity {
            self.notice(slot, now_ms, format!("押しが弱い（{velocity}）"));
            return Press::Weak { slot, velocity };
        }
        if self.pressed_ms[slot].is_some_and(|t| now_ms.saturating_sub(t) < self.settings.repeat_ms)
        {
            return Press::Repeat { slot };
        }
        self.pressed_ms[slot] = Some(now_ms);
        self.notices[slot] = None;
        Press::Go { slot, velocity }
    }

    /// この銘柄の場所に、しばらく知らせを出す（断られた理由など）。
    pub fn notice(&mut self, slot: usize, now_ms: u64, text: String) {
        if let Some(n) = self.notices.get_mut(slot) {
            *n = Some((now_ms, text));
        }
    }

    /// いま出す知らせ。押したことへの返事が先、次に相手の知らせ。
    fn note_text(&self, slot: usize, now_ms: u64) -> Option<&str> {
        match self.notices.get(slot)? {
            Some((t, text)) if now_ms.saturating_sub(*t) < self.settings.notice_ms => Some(text),
            _ => self.rows.get(slot)?.note.as_deref(),
        }
    }

    /// 損が、知らせる所まで来ているか。
    fn alerting(&self, row: &Row) -> bool {
        matches!(row.phase, Phase::Holding | Phase::Closing)
            && !is_stale(row)
            && pnl_bp(row).is_some_and(|bp| bp <= -i64::from(self.settings.alert_bp))
    }

    /// パッド 64 個のランプ。ボタンの段が先頭（先に送るため）。使わないところは消灯。
    ///
    /// 1 銘柄に 1 列。上から、売りの遠・中・近、最良、買いの近・中・遠、いちばん下がボタン。
    /// 設定が [`ExitBy::Button`] なら、8 段とも板（売り 4 段、買い 4 段。真ん中の 2 段が最良）。
    #[must_use]
    pub fn lamps(&self) -> Vec<(u8, Lamp)> {
        let mut out = Vec::with_capacity(64);
        if self.settings.exit_by == ExitBy::Button {
            for slot in 0..MAX_ROWS {
                let row = self.rows.get(self.slot_at(slot));
                let heat = row.and_then(|r| r.heat.filter(|_| shows_heat(r.phase)));
                let limits = row.map_or(&[][..], |r| &r.limits);
                for i in 0..8u8 {
                    let (side, level) = limit_at(i);
                    // 待っている指値がある段は、白の点滅。板が古くて消えていても出す。
                    let lamp = if limits.iter().any(|l| l.side == side && l.level == level) {
                        Lamp::Blink(PAD_BRIGHT)
                    } else {
                        heat.map_or(Lamp::Off, |h| {
                            board_lamp8(&self.settings, &h, usize::from(i))
                        })
                    };
                    out.push((note(column(slot), 8 - i), lamp));
                }
            }
            return out;
        }
        for slot in 0..MAX_ROWS {
            let lamp = self
                .rows
                .get(self.slot_at(slot))
                .map_or(Lamp::Off, |r| button_lamp(self.settings.theme, r.phase));
            out.push((button_note(slot), lamp));
        }
        for slot in 0..MAX_ROWS {
            let heat = self
                .rows
                .get(self.slot_at(slot))
                .and_then(|r| r.heat.filter(|_| shows_heat(r.phase)));
            for i in 0..7u8 {
                let lamp = heat.map_or(Lamp::Off, |h| {
                    board_lamp(&self.settings, &h, usize::from(i))
                });
                out.push((note(column(slot), 8 - i), lamp));
            }
        }
        out
    }

    /// [`lamps`](Self::lamps) に、生きている印を足したもの。
    ///
    /// 銘柄が全部終わると、パッドは全部消える。そのままだと、動いているのか止まったのかが分からない。
    /// そこで、いちばん上の段を、灯りが 1 秒に 1 つ右へ進む。機器の点滅は使わない
    /// （機器の点滅は、プログラムが止まっても続くため）。呼ぶのをやめれば、灯りはそこで止まる。
    #[must_use]
    pub fn lamps_at(&self, now_ms: u64) -> Vec<(u8, Lamp)> {
        let mut out = self.lamps();
        if self.idle() {
            let target = note((now_ms / BEAT_MS % 8) as u8 + 1, 8);
            let color = match self.settings.theme {
                Theme::Standard => PAD_MIDDLE,
                Theme::Christmas => PAD_TREE,
            };
            if let Some(pad) = out.iter_mut().find(|(n, _)| *n == target) {
                pad.1 = Lamp::Solid(color);
            }
        }
        out
    }

    /// 止まった銘柄か、損が知らせる所まで来た銘柄がある、ほかのページ。
    fn trouble_pages(&self) -> impl Iterator<Item = usize> + '_ {
        self.rows
            .iter()
            .enumerate()
            .filter(|(_, r)| r.phase == Phase::Stopped || self.alerting(r))
            .map(|(i, _)| i / MAX_ROWS)
            .filter(|&page| page != self.page)
    }

    /// Page 左・Page 右のボタンのランプ（明るさ。0 は消灯）。
    ///
    /// その向きにページがあるときだけ点く。その向きのページに、止まった銘柄か、損が大きい銘柄があれば、明るくする。
    #[must_use]
    pub fn page_lamps(&self) -> [u8; 2] {
        let lamp = |exists: bool, trouble: bool| match (exists, trouble) {
            (false, _) => 0,
            (true, false) => PAGE_ON,
            (true, true) => PAGE_BRIGHT,
        };
        [
            lamp(self.page > 0, self.trouble_pages().any(|p| p < self.page)),
            lamp(
                self.page + 1 < self.page_count(),
                self.trouble_pages().any(|p| p > self.page),
            ),
        ]
    }

    /// 表示のすぐ下のボタン 8 つのランプ（色の番号。0 は消灯）。いま見えているページの銘柄ごとに、益か損か。
    ///
    /// 設定が [`ExitBy::Pad`] なら、持っている間だけ点く。値段が古いときと、損益が 0 のときは消す。ボタンとしては使わない。
    ///
    /// 設定が [`ExitBy::Button`] なら、これが銘柄のボタンのランプになる。
    /// 白 = 押すと見送り、暗い灰 = まだ効かない（寄り待ち・返済の注文中）、益か損の色 = 押すと返済、赤 = 停止。
    /// 持っていて、損益が 0 か、値段が古いか、損益を出さない設定のときは、緑（クリスマスは深い緑）= 押すと返済。
    #[must_use]
    pub fn pnl_lamps(&self) -> [u8; MAX_ROWS] {
        let by_button = self.settings.exit_by == ExitBy::Button;
        std::array::from_fn(|slot| {
            let row = self.rows.get(self.slot_at(slot));
            let base = match row.map(|r| r.phase) {
                _ if !by_button => 0,
                Some(Phase::Picked) => PAD_BRIGHT,
                Some(Phase::Waiting | Phase::Closing) => PAD_DARK,
                Some(Phase::Stopped) => PAD_RED,
                Some(Phase::Holding) => match self.settings.theme {
                    Theme::Standard => PAD_GREEN,
                    Theme::Christmas => PAD_TREE,
                },
                _ => 0,
            };
            let Some(row) = row.filter(|_| self.settings.pnl_lamps) else {
                return base;
            };
            let holding = match row.phase {
                Phase::Holding => true,
                Phase::Closing => !by_button,
                _ => false,
            };
            if !holding || is_stale(row) {
                return base;
            }
            match row.pnl_yen {
                None | Some(0) => base,
                Some(yen) => {
                    let red = (yen > 0) == (self.settings.colors == PnlColors::GainRed);
                    match self.settings.theme {
                        _ if red => PAD_RED,
                        Theme::Standard => PAD_BLUE,
                        Theme::Christmas => PAD_GOLD,
                    }
                }
            }
        })
    }

    fn pnl_color(&self, yen: i64) -> Color {
        if yen == 0 {
            return INK;
        }
        let red = (yen > 0) == (self.settings.colors == PnlColors::GainRed);
        match self.settings.theme {
            _ if red => RED,
            Theme::Standard => BLUE,
            Theme::Christmas => GOLD,
        }
    }

    /// 表示の絵。
    #[must_use]
    pub fn render(&self, font: &Font, now_ms: u64) -> Picture {
        let mut p = Picture::new();
        if self.rows.is_empty() {
            font.draw(&mut p, 24, 62, 30.0, DIM, "銘柄を待っています");
        }
        for column in 0..MAX_ROWS {
            if self.slot_at(column) < self.rows.len() {
                self.render_slot(&mut p, font, column, now_ms);
            }
        }
        self.render_page_tag(&mut p, font);
        // 区切りの線。銘柄を待つ間は、上の端と下の端だけ（線が「銘柄を待っています」の文を横切らないように）。
        for slot in 1..MAX_ROWS {
            let line = match self.settings.theme {
                Theme::Standard => LINE,
                Theme::Christmas => TREE,
            };
            let x = slot * BLOCK_WIDTH - 1;
            if self.rows.is_empty() {
                p.fill_rect(x, 0, 2, WAITING_LINE, line);
                p.fill_rect(x, HEIGHT - WAITING_LINE, 2, WAITING_LINE, line);
            } else {
                p.fill_rect(x, 0, 2, HEIGHT, line);
            }
        }
        // 生きている印。上の端を、1 秒に 1 つ右へ進む。絵を作り続けている間だけ動く。
        let steps = (WIDTH / BEAT_WIDTH) as u64;
        let x = (now_ms / BEAT_MS % steps) as usize * BEAT_WIDTH;
        let beat = match self.settings.theme {
            Theme::Standard => DIM,
            Theme::Christmas => GOLD,
        };
        if let Some((at, red, text)) = &self.away
            && now_ms.saturating_sub(*at) < self.settings.notice_ms
        {
            let back = if *red { ALERT } else { AWAY };
            band(&mut p, font, back, text);
        }
        if self.record_ms.is_some() {
            band(&mut p, font, ALERT, HOLD_TEXT);
        }
        if self.silent {
            band(&mut p, font, ALERT, SILENT_TEXT);
        }
        p.fill_rect(x, 0, BEAT_WIDTH, BEAT_HEIGHT, beat);
        p
    }

    /// いま何ページ目か（「1/2」）。ページが 2 つ以上あるときだけ、右上の隅に出す。
    ///
    /// ほかのページに、止まった銘柄か、損が大きい銘柄があれば、地を赤にする。
    fn render_page_tag(&self, p: &mut Picture, font: &Font) {
        if self.page_count() < 2 {
            return;
        }
        let text = format!("{}/{}", self.page + 1, self.page_count());
        let width = tag_width(font, &text);
        let back = if self.trouble_pages().next().is_some() {
            ALERT
        } else {
            AWAY
        };
        let x = WIDTH - MARGIN - width;
        p.fill_rect(x, TAG_TOP, width, TAG_HEIGHT, back);
        font.draw(p, x + TAG_PAD, TAG_TOP + 1, TAG_PX, INK, &text);
    }

    /// 1 銘柄ぶん（幅 120 ドット）。上から、銘柄名、コードと株数、損益（円）、損益（%）、現価格、建値、段階の帯。
    fn render_slot(&self, p: &mut Picture, font: &Font, column: usize, now_ms: u64) {
        let slot = self.slot_at(column);
        let row = &self.rows[slot];
        let left = column * BLOCK_WIDTH + MARGIN;
        let right = (column + 1) * BLOCK_WIDTH - MARGIN;
        let width = right - left;
        // 終わった銘柄は沈める。残っている銘柄だけが目に入るように。
        let done = matches!(row.phase, Phase::Skipped | Phase::Closed);
        let (ink, dim) = if done { (DIM, FAINT) } else { (INK, DIM) };

        // 銘柄名。長い名前は、少し縮めてから切る。
        // 右の端の列は、ページの札のぶんを空ける。
        let name_width = if column + 1 == MAX_ROWS && self.page_count() > 1 {
            let tag = format!("{0}/{0}", self.page_count());
            width.saturating_sub(tag_width(font, &tag) + 4)
        } else {
            width
        };
        let px = fit(font, &row.name, 18.0, name_width).max(14.0);
        let name = clip(font, &row.name, px, name_width);
        font.draw(p, left, 5 + ((18.0 - px) / 2.0) as usize, px, ink, &name);

        // コードと株数。
        font.draw(p, left, 27, 13.0, dim, &row.code);
        if row.shares > 0 {
            let shares = format!("{}株", commas(u64::from(row.shares)));
            font.draw_right(p, right, 27, 13.0, dim, &shares);
        }

        // 損益（円）。いちばん大きく。幅が狭いので「円」は付けない。
        let stale = is_stale(row);
        let alert = self.alerting(row);
        if alert {
            p.fill_rect(left - 4, 42, width + 8, 58, ALERT);
        }
        let pnl_color = |yen: i64| match () {
            () if stale => FAINT,
            () if alert => INK,
            () if done => self.pnl_color(yen).blend(Color::BLACK, 90),
            () => self.pnl_color(yen),
        };
        if let Some(yen) = row.pnl_yen {
            // 桁が変わっても大きさが変わらないように、5 桁の幅で決める。6 桁からは縮める。
            let text = yen_text(yen);
            let px = fit(font, "-88,888", 32.0, width);
            let px = fit(font, &text, px, width);
            let y = 60usize.saturating_sub((px * 0.6) as usize);
            font.draw_right(p, right, y, px, pnl_color(yen), &text);
        }

        // 損益（%）。
        if let (Some(bp), Some(yen)) = (pnl_bp(row), row.pnl_yen) {
            font.draw_right(p, right, 78, 20.0, pnl_color(yen), &percent_text(bp));
        }

        // 現価格。
        match row.price10 {
            Some(price) => {
                let text = price_text(price);
                let px = fit(font, &text, 19.0, width);
                font.draw_right(p, right, 101, px, ink, &text);
            }
            None if stale => {
                font.draw_right(p, right, 102, 16.0, NOTE, "値段が古い");
            }
            None => {}
        }

        // 建値。知らせがあれば、動かない建値の代わりに出す。
        if let Some(text) = self.note_text(slot, now_ms) {
            let px = fit(font, text, 13.0, width).max(11.0);
            font.draw(p, left, 124, px, NOTE, &clip(font, text, px, width));
        } else if !row.limits.is_empty() {
            // 待っている指値。いちばん近いものを、売りは左、買いは右に。2 本からは本数も。
            let nearest = |side: Side| {
                let mut of: Vec<&Limit> = row.limits.iter().filter(|l| l.side == side).collect();
                of.sort_by_key(|l| l.level);
                of.first().map(|l| {
                    let count = match of.len() {
                        1 => String::new(),
                        n => format!("{n}"),
                    };
                    format!("{}{count} {}", side.text(), price_text(l.price10))
                })
            };
            let half = width / 2 - 2;
            if let Some(text) = nearest(Side::Sell) {
                let px = fit(font, &text, 12.0, half);
                font.draw(p, left, 125, px, NOTE, &text);
            }
            if let Some(text) = nearest(Side::Buy) {
                let px = fit(font, &text, 12.0, half);
                font.draw_right(p, right, 125, px, NOTE, &text);
            }
        } else if let Some(entry) = row.entry10 {
            font.draw(p, left, 124, 13.0, dim, "建");
            font.draw_right(p, right, 124, 13.0, dim, &price_text(entry));
        }

        // 段階の帯。パッドにいちばん近い下の端。
        let (back, front) = phase_colors(self.settings.theme, row.phase);
        p.fill_rect(column * BLOCK_WIDTH + 3, 141, BLOCK_WIDTH - 6, 19, back);
        let text = band_text(row.phase);
        let px = fit(font, text, 14.0, width);
        font.draw(p, left, 142 + ((14.0 - px) / 2.0) as usize, px, front, text);
    }
}

/// ページの札の、上の端、高さ、字の大きさ、左右の余白。
const TAG_TOP: usize = 5;
const TAG_HEIGHT: usize = 16;
const TAG_PX: f32 = 13.0;
const TAG_PAD: usize = 4;

fn tag_width(font: &Font, text: &str) -> usize {
    font.width(text, TAG_PX) + TAG_PAD * 2
}

/// 表示の上の端の帯。銘柄名の行にかぶさる。
fn band(p: &mut Picture, font: &Font, back: Color, text: &str) {
    p.fill_rect(0, 0, WIDTH, BAND_HEIGHT, back);
    let px = fit(font, text, 20.0, WIDTH - 20);
    font.draw(p, 10, 3, px, INK, text);
}

/// ボタンのランプ。緑 = 押すと返済、白 = 押すと見送り、暗い灰 = まだ効かない、緑の点滅 = 返済の注文中、
/// 赤の点滅 = 停止、消灯 = 終わった。
///
/// クリスマスの配色では、赤 = 押すと返済、赤の点滅 = 返済の注文中、緑 = まだ効かない、白の点滅 = 停止。
const fn button_lamp(theme: Theme, phase: Phase) -> Lamp {
    if matches!(theme, Theme::Christmas) {
        return match phase {
            Phase::Picked => Lamp::Solid(PAD_BRIGHT),
            Phase::Waiting => Lamp::Solid(PAD_TREE),
            Phase::Holding => Lamp::Solid(PAD_RED),
            Phase::Closing => Lamp::Blink(PAD_RED),
            Phase::Stopped => Lamp::Blink(PAD_BRIGHT),
            Phase::Skipped | Phase::Closed => Lamp::Off,
        };
    }
    match phase {
        Phase::Picked => Lamp::Solid(PAD_BRIGHT),
        Phase::Waiting => Lamp::Solid(PAD_DARK),
        Phase::Holding => Lamp::Solid(PAD_GREEN),
        Phase::Closing => Lamp::Blink(PAD_GREEN),
        Phase::Stopped => Lamp::Blink(PAD_RED),
        Phase::Skipped | Phase::Closed => Lamp::Off,
    }
}

/// 板の厚みを出す段階か。終わった銘柄と、止まった銘柄では消す。
const fn shows_heat(phase: Phase) -> bool {
    matches!(
        phase,
        Phase::Picked | Phase::Waiting | Phase::Holding | Phase::Closing
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    const ALL: [Phase; 7] = [
        Phase::Picked,
        Phase::Skipped,
        Phase::Waiting,
        Phase::Holding,
        Phase::Closing,
        Phase::Closed,
        Phase::Stopped,
    ];

    fn row(phase: Phase) -> Row {
        Row {
            code: "0001".into(),
            name: "サンプル電機".into(),
            phase,
            shares: 400,
            entry10: Some(24_800),
            price10: Some(25_000),
            pnl_yen: Some(8_000),
            heat: Some([0, 40, 100, 255, 200, 80, 30]),
            note: None,
            limits: Vec::new(),
        }
    }

    fn board_with(settings: Settings, phases: &[Phase]) -> Board {
        let mut b = Board::new(settings).unwrap();
        b.update(phases.iter().map(|&p| row(p)).collect());
        b
    }

    /// 板を明るさだけで出す設定。段ごとの色を見る試験は、これで見る（既定は bars）。
    fn levels() -> Settings {
        Settings {
            heat_view: HeatView::Levels,
            ..Settings::default()
        }
    }

    fn board(phases: &[Phase]) -> Board {
        board_with(levels(), phases)
    }

    fn christmas() -> Settings {
        Settings {
            theme: Theme::Christmas,
            ..levels()
        }
    }

    /// 箱にフォントがあるときだけ見る。銘柄を待つ間、区切りの線は文にかからない。銘柄が並べば、上から下まで。
    #[test]
    fn the_lines_leave_the_waiting_text_alone() {
        let Ok((font, _)) = Font::load_default() else {
            return;
        };
        for (settings, color) in [(Settings::default(), LINE), (christmas(), TREE)] {
            let mut want = Picture::new();
            want.fill_rect(0, 0, 1, 1, color);
            let line = want.get(0, 0).0;
            let waiting = board_with(settings, &[]).render(&font, 0);
            let rows = board_with(settings, &[Phase::Holding; 8]).render(&font, 0);
            for slot in 1..MAX_ROWS {
                let x = slot * BLOCK_WIDTH - 1;
                // 上の端と下の端には、どちらの画面でも出る（いちばん上の 3 ドットは、生きている印が通る）。
                for y in [
                    BEAT_HEIGHT,
                    WAITING_LINE - 1,
                    HEIGHT - WAITING_LINE,
                    HEIGHT - 1,
                ] {
                    assert_eq!(waiting.get(x, y).0, line, "{slot} {y}");
                    assert_eq!(rows.get(x, y).0, line, "{slot} {y}");
                }
                assert_eq!(rows.get(x, HEIGHT / 2).0, line);
                for y in WAITING_LINE..HEIGHT - WAITING_LINE {
                    assert_ne!(waiting.get(x, y).0, line, "{slot} {y}");
                }
            }
            // 文は、線の無い高さに収まっている。
            for y in (BEAT_HEIGHT..WAITING_LINE).chain(HEIGHT - WAITING_LINE..HEIGHT) {
                for x in (0..WIDTH).filter(|x| !matches!(x % BLOCK_WIDTH, 0 | 119)) {
                    assert_eq!(waiting.get(x, y).0, Picture::new().get(0, 0).0, "{x} {y}");
                }
            }
        }
    }

    fn lamp(b: &Board, column: u8, pad_row: u8) -> Lamp {
        let n = note(column, pad_row);
        b.lamps().iter().find(|(m, _)| *m == n).unwrap().1
    }

    fn hit(b: &mut Board, now: u64, column: u8, pad_row: u8, velocity: u8) -> Press {
        let message = Message::NoteOn {
            note: note(column, pad_row),
            velocity,
        };
        b.on_message(now, &message)
    }

    #[test]
    fn eight_blocks_fill_the_display() {
        assert_eq!(BLOCK_WIDTH, 120);
        assert_eq!(BLOCK_WIDTH * MAX_ROWS, WIDTH);
        // 銘柄のボタンは、いちばん下の段の左から右。
        let notes: Vec<u8> = (0..MAX_ROWS).map(button_note).collect();
        assert_eq!(notes, (36..=43).collect::<Vec<u8>>());
    }

    #[test]
    fn every_pad_has_one_lamp_with_a_documented_color() {
        for phase in ALL {
            let b = board(&[phase; 8]);
            let lamps = b.lamps();
            let mut notes: Vec<u8> = lamps.iter().map(|(n, _)| *n).collect();
            notes.sort_unstable();
            assert_eq!(notes, (36..=99).collect::<Vec<u8>>());
            for (_, l) in lamps {
                if let Lamp::Solid(c) | Lamp::Blink(c) = l {
                    assert!((122..=127).contains(&c));
                }
            }
            assert!(b.pnl_lamps().iter().all(|c| matches!(c, 0 | 125 | 127)));
        }
        assert!(board(&[]).lamps().iter().all(|(_, l)| *l == Lamp::Off));
        assert_eq!(board(&[]).pnl_lamps(), [0; 8]);
    }

    #[test]
    fn button_lamps_follow_the_phase() {
        let b = board(&ALL);
        let want = [
            Lamp::Solid(122),
            Lamp::Off,
            Lamp::Solid(124),
            Lamp::Solid(126),
            Lamp::Blink(126),
            Lamp::Off,
            Lamp::Blink(127),
        ];
        for (column, want) in (1..=8).zip(want) {
            assert_eq!(lamp(&b, column, 1), want, "列 {column}");
        }
        // 終わった銘柄と止まった銘柄は、板も消える。
        for column in [2, 6, 7] {
            for pad_row in 2..=8 {
                assert_eq!(lamp(&b, column, pad_row), Lamp::Off);
            }
        }
    }

    #[test]
    fn christmas_keeps_the_phases_apart() {
        let b = board_with(christmas(), &ALL);
        let s = Lamp::Solid;
        let want = [
            s(122),
            Lamp::Off,
            s(32),
            s(127),
            Lamp::Blink(127),
            Lamp::Off,
            Lamp::Blink(122),
        ];
        for (column, want) in (1..=8).zip(want) {
            assert_eq!(lamp(&b, column, 1), want, "列 {column}");
        }
        let got: Vec<Lamp> = (2..=8).rev().map(|r| lamp(&b, 4, r)).collect();
        assert_eq!(
            got,
            [Lamp::Off, s(32), s(29), s(122), s(122), s(32), Lamp::Off]
        );
    }

    #[test]
    fn heat_runs_from_the_top_in_every_column() {
        let b = board(&[Phase::Holding; 8]);
        let s = Lamp::Solid;
        for column in 1..=8 {
            let got: Vec<Lamp> = (2..=8).rev().map(|r| lamp(&b, column, r)).collect();
            assert_eq!(
                got,
                [Lamp::Off, s(124), s(123), s(122), s(122), s(124), Lamp::Off]
            );
        }
        // 板が古ければ、7 段とも消える。ボタンは残る。
        let mut r = row(Phase::Holding);
        r.heat = None;
        let mut b = board(&[]);
        b.update(vec![r]);
        assert!((2..=8).all(|pad_row| lamp(&b, 1, pad_row) == Lamp::Off));
        assert_eq!(lamp(&b, 1, 1), s(126));
    }

    /// 1 列だけの盤面の、上の 7 段（上から）。
    fn column_with(view: HeatView, heat: [u8; 7]) -> Vec<Lamp> {
        let mut b = board_with(
            Settings {
                heat_view: view,
                ..Settings::default()
            },
            &[],
        );
        let mut r = row(Phase::Holding);
        r.heat = Some(heat);
        b.update(vec![r]);
        (2..=8).rev().map(|r| lamp(&b, 1, r)).collect()
    }

    #[test]
    fn sides_color_only_what_is_thicker_than_usual() {
        let s = Lamp::Solid;
        assert_eq!(
            column_with(HeatView::Sides, [99, 100, 156, 128, 203, 204, 155]),
            [Lamp::Off, s(124), s(46), s(124), s(52), s(122), s(124)]
        );
        // 最良の段は、多い側の色。厚みの段とは切り方が違う。
        assert_eq!(
            column_with(HeatView::Sides, [128, 128, 128, 76, 128, 128, 128])[3],
            s(46)
        );
        assert_eq!(
            column_with(HeatView::Sides, [128, 128, 128, 179, 128, 128, 128])[3],
            s(52)
        );
    }

    #[test]
    fn bars_grow_from_the_middle() {
        let s = Lamp::Solid;
        let off = Lamp::Off;
        // どの帯もふつうなら 1 つ。薄ければ 0、厚ければ 3 つ。
        assert_eq!(
            column_with(HeatView::Bars, [128, 128, 128, 128, 200, 200, 200]),
            [off, off, s(46), s(124), s(52), s(52), s(52)]
        );
        assert_eq!(
            column_with(HeatView::Bars, [150, 150, 150, 128, 40, 40, 40]),
            [off, s(46), s(46), s(124), off, off, off]
        );
        // 1 つの帯だけが極端に厚くても、伸びきらない。
        assert_eq!(bar_length([255, 100, 100]), 2);
        assert_eq!((bar_length([0; 3]), bar_length([255; 3])), (0, 3));
    }

    #[test]
    fn every_heat_view_hides_a_stale_board_and_keeps_the_button() {
        for heat_view in [HeatView::Levels, HeatView::Sides, HeatView::Bars] {
            let settings = Settings {
                heat_view,
                ..Settings::default()
            };
            let mut b = board_with(settings, &ALL);
            for (column, want) in (1..=8).zip(board(&ALL).lamps()) {
                assert_eq!(lamp(&b, column, 1), want.1);
            }
            for column in [2, 6, 7] {
                assert!((2..=8).all(|r| lamp(&b, column, r) == Lamp::Off));
            }
            let mut r = row(Phase::Holding);
            r.heat = None;
            b.update(vec![r]);
            assert!((2..=8).all(|pad_row| lamp(&b, 1, pad_row) == Lamp::Off));
        }
    }

    #[test]
    fn the_default_board_is_bars_in_sky_and_pink() {
        // Push 2 の実機のデモで見比べて選んだ色。
        let d = Settings::default();
        assert_eq!(
            (d.heat_view, d.sell_pad, d.buy_pad),
            (HeatView::Bars, 46, 52)
        );
    }

    fn by_button() -> Settings {
        Settings {
            exit_by: ExitBy::Button,
            ..Settings::default()
        }
    }

    fn record(b: &mut Board, now: u64, value: u8) -> Press {
        let number = RECORD_BUTTON;
        b.on_message(now, &Message::ControlChange { number, value })
    }

    #[test]
    fn holding_the_record_button_closes_all_once() {
        let settings = Settings {
            close_all: true,
            ..Settings::default()
        };
        let mut b = board_with(settings, &[Phase::Holding; 8]);
        assert_eq!(b.record_lamp(), Some(PAD_RED));
        // 押しただけでは、何も起きない。1 秒押し続けたら効く。1 回だけ。
        assert_eq!(record(&mut b, 1000, 127), Press::None);
        assert_eq!(b.record_lamp(), Some(PAD_BRIGHT));
        assert_eq!(b.tick(1900), Press::None);
        assert_eq!(b.tick(2000), Press::CloseAll);
        assert_eq!(b.tick(2100), Press::None);
        assert_eq!(record(&mut b, 2500, 0), Press::None);
        assert_eq!(b.tick(9000), Press::None);
        assert_eq!(b.record_lamp(), Some(PAD_RED));
        // 早く離したら、やめる。
        assert_eq!(record(&mut b, 10_000, 127), Press::None);
        assert_eq!(record(&mut b, 10_900, 0), Press::None);
        assert_eq!(b.tick(12_000), Press::None);
        // 押し直せば、また効く。
        assert_eq!(record(&mut b, 13_000, 127), Press::None);
        assert_eq!(b.tick(14_000), Press::CloseAll);
        assert_eq!(b.close_all_now(), Press::CloseAll);
    }

    #[test]
    fn the_record_button_does_nothing_unless_it_is_turned_on() {
        let mut b = board(&[Phase::Holding; 8]);
        assert_eq!(b.record_lamp(), None);
        assert_eq!(record(&mut b, 1000, 127), Press::None);
        assert_eq!(b.tick(5000), Press::None);
        assert_eq!(b.close_all_now(), Press::None);
    }

    fn trade() -> Settings {
        Settings {
            pads: PadUse::Trade,
            ..by_button()
        }
    }

    fn limit(slot: usize, side: Side, level: u8) -> Press {
        Press::Limit {
            slot,
            side,
            level,
            velocity: 100,
        }
    }

    #[test]
    fn trading_by_pad_needs_the_button_under_the_display() {
        let settings = Settings {
            pads: PadUse::Trade,
            ..Settings::default()
        };
        assert!(Board::new(settings).is_err());
        assert!(Board::new(trade()).is_ok());
        // 既定では、パッドで売り買いをしない。
        assert!(!Board::new(Settings::default()).unwrap().trades());
    }

    #[test]
    fn pads_are_limits_four_sells_over_four_buys() {
        let mut b = board_with(trade(), &[Phase::Holding; 8]);
        // 4 列目。上から、売りの遠・中・近・最良、買いの最良・近・中・遠。
        let want = [
            (8, Side::Sell, 3),
            (7, Side::Sell, 2),
            (6, Side::Sell, 1),
            (5, Side::Sell, 0),
            (4, Side::Buy, 0),
            (3, Side::Buy, 1),
            (2, Side::Buy, 2),
            (1, Side::Buy, 3),
        ];
        for (pad_row, side, level) in want {
            assert_eq!(hit(&mut b, 1000, 4, pad_row, 100), limit(3, side, level));
        }
        // 弱い押しは捨てる。
        assert_eq!(
            hit(&mut b, 2000, 4, 8, 10),
            Press::Weak {
                slot: 3,
                velocity: 10
            }
        );
        // 連打は、同じパッドだけ捨てる。間を空けてもう一度押せば、相手に伝わる（取り消しになる）。
        assert_eq!(hit(&mut b, 3000, 4, 8, 100), limit(3, Side::Sell, 3));
        assert_eq!(hit(&mut b, 3100, 4, 8, 100), Press::Repeat { slot: 3 });
        assert_eq!(hit(&mut b, 3100, 4, 7, 100), limit(3, Side::Sell, 2));
        assert_eq!(hit(&mut b, 3100, 5, 8, 100), limit(4, Side::Sell, 3));
        assert_eq!(hit(&mut b, 3400, 4, 8, 100), limit(3, Side::Sell, 3));
        // 表示のすぐ下のボタンは、銘柄のボタンのまま。
        assert_eq!(
            lower(&mut b, 4000, 4, 127),
            Press::Go {
                slot: 3,
                velocity: 127
            }
        );
        // 銘柄の無い列は、何も起きない。
        let mut few = board_with(trade(), &[Phase::Holding; 2]);
        assert_eq!(hit(&mut few, 1000, 3, 8, 100), Press::None);
    }

    #[test]
    fn a_limit_pad_follows_the_page_and_waits_after_a_turn() {
        let mut b = Board::new(Settings {
            pages: 2,
            ..trade()
        })
        .unwrap();
        b.update(numbered(16));
        assert_eq!(b.turn(true, 1000), Press::Turned { page: 1 });
        assert_eq!(hit(&mut b, 1100, 1, 4, 100), Press::AfterTurn { slot: 8 });
        assert_eq!(hit(&mut b, 1400, 1, 4, 100), limit(8, Side::Buy, 0));
    }

    #[test]
    fn a_waiting_limit_blinks_white_on_its_pad() {
        let mut b = Board::new(trade()).unwrap();
        let waiting = |heat| Row {
            heat,
            limits: vec![
                Limit {
                    side: Side::Sell,
                    level: 1,
                    price10: 25_150,
                    shares: 400,
                },
                Limit {
                    side: Side::Buy,
                    level: 0,
                    price10: 25_000,
                    shares: 400,
                },
            ],
            ..row(Phase::Holding)
        };
        b.update(vec![waiting(row(Phase::Holding).heat), waiting(None)]);
        let lamps = b.lamps();
        let at = |column, pad_row| {
            let n = note(column, pad_row);
            lamps.iter().find(|(m, _)| *m == n).unwrap().1
        };
        let blink = Lamp::Blink(PAD_BRIGHT);
        // 売りの近（上から 3 番目）と、買いの最良（上から 5 番目）。
        assert_eq!((at(1, 6), at(1, 4)), (blink, blink));
        assert_ne!(at(1, 5), blink);
        // 板が古くて消えていても、指値の段は出す。
        assert_eq!((at(2, 6), at(2, 4), at(2, 5)), (blink, blink, Lamp::Off));
        // 絵にも出る（落ちないことだけ見る）。
        if let Ok((font, _)) = Font::load_default() {
            let _ = b.render(&font, 0);
        }
    }

    #[test]
    fn limit_words() {
        let l = Limit {
            side: Side::Buy,
            level: 2,
            price10: 24_705,
            shares: 1_200,
        };
        assert_eq!(limit_text(&l), "買 2,470.5×1,200");
        assert_eq!(
            answer_text(&LimitAnswer::Placed(l)),
            "指値 買 2,470.5×1,200"
        );
        assert_eq!(
            answer_text(&LimitAnswer::Canceled(l)),
            "取消 買 2,470.5×1,200"
        );
    }

    fn lower(b: &mut Board, now: u64, column: u8, value: u8) -> Press {
        let number = LOWER_BUTTONS[usize::from(column) - 1];
        b.on_message(now, &Message::ControlChange { number, value })
    }

    #[test]
    fn the_button_under_the_display_closes_and_the_pads_do_nothing() {
        let mut b = board_with(by_button(), &[Phase::Holding; 8]);
        // パッドは、どの段を押しても何も起きない。
        for pad_row in 1..=8 {
            assert_eq!(hit(&mut b, 1000, 4, pad_row, 100), Press::None);
        }
        let go = Press::Go {
            slot: 3,
            velocity: 127,
        };
        assert_eq!(lower(&mut b, 1000, 4, 127), go);
        // 離したとき（値 0）は読まない。連打は捨てる。
        assert_eq!(lower(&mut b, 1010, 4, 0), Press::None);
        assert_eq!(lower(&mut b, 1100, 4, 127), Press::Repeat { slot: 3 });
        // 今までの設定では、表示のすぐ下のボタンは読まない。
        let mut pad = board(&[Phase::Holding; 8]);
        assert_eq!(lower(&mut pad, 1000, 4, 127), Press::None);
    }

    #[test]
    fn the_button_under_the_display_follows_the_page() {
        let mut b = Board::new(Settings {
            pages: 2,
            ..by_button()
        })
        .unwrap();
        b.update(numbered(11));
        assert_eq!(page_button(&mut b, 1000, true), Press::Turned { page: 1 });
        assert_eq!(lower(&mut b, 1100, 2, 127), Press::AfterTurn { slot: 9 });
        let go = Press::Go {
            slot: 9,
            velocity: 127,
        };
        assert_eq!(lower(&mut b, 2000, 2, 127), go);
        // 銘柄の無い列は、何も起きない。
        assert_eq!(lower(&mut b, 2000, 4, 127), Press::None);
    }

    #[test]
    fn eight_rows_show_the_board_when_the_button_closes() {
        let s = Lamp::Solid;
        let off = Lamp::Off;
        let column = |settings: Settings| -> Vec<Lamp> {
            let b = board_with(settings, &[Phase::Holding]);
            assert_eq!(b.lamps().len(), 64);
            (1..=8).rev().map(|r| lamp(&b, 1, r)).collect()
        };
        // 板は [0, 40, 100, 255, 200, 80, 30]。最良は買いが多い。売りは薄く、買いはふつう。
        assert_eq!(
            column(by_button()),
            [off, off, off, s(124), s(52), s(52), off, off]
        );
        assert_eq!(
            column(Settings {
                heat_view: HeatView::Levels,
                ..by_button()
            }),
            [off, s(124), s(123), off, s(122), s(122), s(124), off]
        );
        // 終わった銘柄と、止まった銘柄は、8 段とも消える。
        let b = board_with(by_button(), &ALL);
        for column in [2, 6, 7] {
            assert!((1..=8).all(|r| lamp(&b, column, r) == Lamp::Off));
        }
    }

    #[test]
    fn the_button_lamp_tells_what_a_press_does() {
        let b = board_with(by_button(), &ALL);
        // 見送れる = 白、まだ効かない = 暗い灰、持っている = 益の色、停止 = 赤。
        assert_eq!(b.pnl_lamps(), [122, 0, 124, 125, 124, 0, 127, 0]);
        // 損益が 0 でも、損益を出さない設定でも、持っていれば点く（緑）。
        let mut flat = row(Phase::Holding);
        flat.pnl_yen = Some(0);
        let mut b = board_with(by_button(), &[]);
        b.update(vec![flat]);
        assert_eq!(b.pnl_lamps()[0], 126);
        let quiet = Settings {
            pnl_lamps: false,
            ..by_button()
        };
        assert_eq!(board_with(quiet, &[Phase::Holding]).pnl_lamps()[0], 126);
    }

    #[test]
    fn board_colors_are_checked() {
        let with = |sell_pad, buy_pad| Settings {
            sell_pad,
            buy_pad,
            ..Settings::default()
        };
        assert!(with(16, 7).check().is_ok());
        for (sell, buy) in [(0, 7), (16, 126), (127, 7), (16, 128), (7, 7)] {
            assert!(with(sell, buy).check().is_err(), "{sell} {buy}");
        }
    }

    #[test]
    fn a_light_walks_the_top_row_only_when_every_row_is_done() {
        let lit = |b: &Board, now_ms| {
            b.lamps_at(now_ms)
                .into_iter()
                .filter(|(_, l)| *l != Lamp::Off)
                .collect::<Vec<_>>()
        };
        let b = board(&[Phase::Closed, Phase::Skipped]);
        assert!(b.idle());
        // 1 秒に 1 つ、左から右へ。8 つめの次は 1 つめ。
        for (now_ms, column) in [(0, 1), (999, 1), (1000, 2), (7500, 8), (8000, 1)] {
            assert_eq!(lit(&b, now_ms), [(note(column, 8), Lamp::Solid(123))]);
        }
        // 残っている銘柄があれば、足さない。銘柄がまだ無いときも。
        let b = board(&[Phase::Closed, Phase::Holding]);
        assert!(!b.idle());
        assert_eq!(b.lamps_at(3000), b.lamps());
        assert!(!board(&[]).idle());
        assert!(lit(&board(&[]), 3000).is_empty());
        // クリスマスの配色では緑。
        let b = board_with(christmas(), &[Phase::Closed]);
        assert_eq!(lit(&b, 2000), [(note(3, 8), Lamp::Solid(32))]);
    }

    #[test]
    fn lamps_under_the_display_show_gain_or_loss_only_while_holding() {
        let lamps = |settings: Settings, phase, yen: i64, price| {
            let mut r = row(phase);
            r.pnl_yen = Some(yen);
            r.price10 = price;
            let mut b = Board::new(settings).unwrap();
            b.update(vec![r]);
            b.pnl_lamps()[0]
        };
        let fresh = Some(25_000);
        let d = Settings::default();
        assert_eq!(lamps(d, Phase::Holding, 8_000, fresh), 125);
        assert_eq!(lamps(d, Phase::Holding, -8_000, fresh), 127);
        assert_eq!(lamps(d, Phase::Closing, -1, fresh), 127);
        assert_eq!(lamps(d, Phase::Holding, 0, fresh), 0);
        // 値段が古いときは消す。終わった銘柄も消す。
        assert_eq!(lamps(d, Phase::Holding, 8_000, None), 0);
        assert_eq!(lamps(d, Phase::Closed, 8_000, fresh), 0);
        assert_eq!(lamps(d, Phase::Picked, 8_000, fresh), 0);
        let swap = Settings {
            colors: PnlColors::GainRed,
            ..d
        };
        assert_eq!(lamps(swap, Phase::Holding, 8_000, fresh), 127);
        assert_eq!(lamps(swap, Phase::Holding, -8_000, fresh), 125);
        assert_eq!(lamps(christmas(), Phase::Holding, 8_000, fresh), 29);
        let off = Settings {
            pnl_lamps: false,
            ..d
        };
        assert_eq!(lamps(off, Phase::Holding, 8_000, fresh), 0);
    }

    #[test]
    fn stale_price_hides_the_alert() {
        let b = Board::new(Settings::default()).unwrap();
        let mut r = row(Phase::Holding);
        r.pnl_yen = Some(-90_000);
        assert!(b.alerting(&r));
        r.price10 = None;
        assert!(!b.alerting(&r));
        r.price10 = Some(25_000);
        r.phase = Phase::Closed;
        assert!(!b.alerting(&r));
    }

    #[test]
    fn only_the_bottom_pad_is_a_button() {
        let mut b = board(&[Phase::Holding; 8]);
        for column in 1..=8 {
            let slot = usize::from(column - 1);
            let at = u64::from(column) * 1000;
            let want = Press::Go { slot, velocity: 90 };
            assert_eq!(hit(&mut b, at, column, 1, 90), want);
            // 上の 7 段は、ボタンではない。
            for pad_row in 2..=8 {
                assert_eq!(hit(&mut b, at + 500, column, pad_row, 127), Press::None);
            }
        }
    }

    #[test]
    fn repeats_are_dropped_per_symbol_but_other_symbols_work() {
        let mut b = board(&[Phase::Holding; 8]);
        let go = |slot| Press::Go { slot, velocity: 90 };
        assert_eq!(hit(&mut b, 1000, 1, 1, 90), go(0));
        assert_eq!(hit(&mut b, 1010, 1, 1, 90), Press::Repeat { slot: 0 });
        // 隣の銘柄も、離れた銘柄も、続けて押しても、同時に押しても効く。
        assert_eq!(hit(&mut b, 1010, 2, 1, 90), go(1));
        assert_eq!(hit(&mut b, 1010, 8, 1, 90), go(7));
        assert_eq!(hit(&mut b, 1299, 1, 1, 90), Press::Repeat { slot: 0 });
        assert_eq!(hit(&mut b, 1300, 1, 1, 90), go(0));
    }

    #[test]
    fn weak_presses_and_releases_do_nothing() {
        let mut b = board(&[Phase::Holding]);
        let weak = Press::Weak {
            slot: 0,
            velocity: 24,
        };
        assert_eq!(hit(&mut b, 1000, 1, 1, 24), weak);
        // 弱い押しのすぐ後の、本気の押しは効く。
        let go = Press::Go {
            slot: 0,
            velocity: 25,
        };
        assert_eq!(hit(&mut b, 1010, 1, 1, 25), go);
        for m in [
            Message::NoteOff { note: 36 },
            Message::ChannelPressure { value: 100 },
            // 表示の下のボタン（ランプだけ使う）は、押しても何も起きない。
            Message::ControlChange {
                number: 20,
                value: 127,
            },
            Message::ActiveSensing,
        ] {
            assert_eq!(b.on_message(9000, &m), Press::None);
        }
        // 銘柄の無い列。
        assert_eq!(hit(&mut b, 9000, 2, 1, 127), Press::None);
    }

    fn paged(pages: usize) -> Settings {
        Settings { pages, ..levels() }
    }

    /// 銘柄が `count` の、2 ページの盤面。コードは 0001 から。
    fn two_pages(count: usize) -> Board {
        let mut b = Board::new(paged(2)).unwrap();
        b.update(numbered(count));
        b
    }

    fn numbered(count: usize) -> Vec<Row> {
        (1..=count)
            .map(|n| {
                let mut r = row(Phase::Holding);
                r.code = format!("{n:04}");
                r
            })
            .collect()
    }

    fn page_button(b: &mut Board, now: u64, right: bool) -> Press {
        let number = if right { 63 } else { 62 };
        b.on_message(now, &Message::ControlChange { number, value: 127 })
    }

    #[test]
    fn page_buttons_turn_the_page_and_stop_at_the_ends() {
        let mut b = two_pages(11);
        assert_eq!((b.page(), b.page_count()), (0, 2));
        assert_eq!(b.page_lamps(), [0, PAGE_ON]);
        // 左の端で左は、何もしない。
        assert_eq!(page_button(&mut b, 1000, false), Press::None);
        assert_eq!(page_button(&mut b, 1000, true), Press::Turned { page: 1 });
        assert_eq!(b.page_lamps(), [PAGE_ON, 0]);
        assert_eq!(page_button(&mut b, 2000, true), Press::None);
        // 離したとき（値 0）は読まない。
        let up = Message::ControlChange {
            number: 62,
            value: 0,
        };
        assert_eq!(b.on_message(2000, &up), Press::None);
        assert_eq!(b.page(), 1);
        assert_eq!(page_button(&mut b, 3000, false), Press::Turned { page: 0 });
    }

    #[test]
    fn one_page_ignores_the_page_buttons_and_keeps_eight() {
        let mut b = board(&[Phase::Holding; 8]);
        assert_eq!(page_button(&mut b, 1000, true), Press::None);
        assert_eq!((b.page(), b.page_count()), (0, 1));
        assert_eq!(b.page_lamps(), [0, 0]);
        // 2 ページの設定でも、銘柄が 8 つまでなら 1 ページ。
        let mut b = two_pages(8);
        assert_eq!(page_button(&mut b, 1000, true), Press::None);
        assert_eq!(b.page_lamps(), [0, 0]);
        // 多すぎる行は、16 で切る。
        b.update(numbered(20));
        assert_eq!(b.rows().len(), 16);
        assert!(Board::new(paged(0)).is_err());
        assert!(Board::new(paged(MAX_PAGES + 1)).is_err());
    }

    #[test]
    fn a_press_goes_to_the_symbol_that_was_on_the_page() {
        let mut b = two_pages(11);
        let go = |slot| Press::Go { slot, velocity: 90 };
        assert_eq!(hit(&mut b, 1000, 2, 1, 90), go(1));
        page_button(&mut b, 2000, true);
        // 替えた直後の押しは捨てる。連打の数えはじめにもしない。
        assert_eq!(hit(&mut b, 2299, 2, 1, 90), Press::AfterTurn { slot: 9 });
        assert_eq!(b.note_text(9, 2299), Some("ページ替えの直後"));
        assert_eq!(hit(&mut b, 2300, 2, 1, 90), go(9));
        assert_eq!(b.label(9), "0010 サンプル電機");
        // 2 ページ目は 3 銘柄。銘柄の無い列は、押しても何も起きない。
        assert_eq!(hit(&mut b, 3000, 3, 1, 90), go(10));
        assert_eq!(hit(&mut b, 3000, 4, 1, 90), Press::None);
        // 連打は銘柄ごと。1 ページ目の同じ列を押した直後でも、2 ページ目の銘柄は効く。
        page_button(&mut b, 4000, false);
        assert_eq!(hit(&mut b, 5000, 1, 1, 90), go(0));
        page_button(&mut b, 5010, true);
        assert_eq!(hit(&mut b, 5310, 1, 1, 90), go(8));
    }

    #[test]
    fn lamps_show_only_the_page_in_view() {
        let mut rows = numbered(11);
        rows[9].phase = Phase::Closed;
        rows[9].pnl_yen = Some(-500);
        rows[10].pnl_yen = Some(-500);
        let mut b = Board::new(paged(2)).unwrap();
        b.update(rows);
        assert_eq!(lamp(&b, 2, 1), Lamp::Solid(126));
        assert_eq!(b.pnl_lamps(), [125; 8]);
        b.turn(true, 0);
        // 1 列目は 0009、2 列目は返済済みの 0010、4 列目からは銘柄が無い。
        assert_eq!(lamp(&b, 1, 1), Lamp::Solid(126));
        assert_eq!(lamp(&b, 2, 1), Lamp::Off);
        assert_eq!(lamp(&b, 3, 5), Lamp::Solid(122));
        for pad_row in 1..=8 {
            assert_eq!(lamp(&b, 4, pad_row), Lamp::Off);
        }
        assert_eq!(b.pnl_lamps(), [125, 0, 127, 0, 0, 0, 0, 0]);
        // 銘柄が減って、見ていたページが無くなったら、前のページに戻る。
        b.update(numbered(8));
        assert_eq!((b.page(), b.page_count()), (0, 1));
    }

    #[test]
    fn events_on_the_other_page_are_shown_on_this_page() {
        let mut b = two_pages(16);
        assert!(b.away.is_none());
        // 見えているページの出来事は、帯にしない。
        let mut rows = numbered(16);
        rows[0].phase = Phase::Closed;
        b.update_at(1000, rows.clone());
        assert!(b.away.is_none());
        // 2 ページ目で返済済みが 2 つと、損が 1 つ。赤いものを先に出す。
        rows[8].phase = Phase::Closed;
        rows[9].phase = Phase::Closed;
        rows[12].pnl_yen = Some(-40_000);
        b.update_at(2000, rows.clone());
        let (at, red, text) = b.away.clone().unwrap();
        assert_eq!((at, red), (2000, true));
        assert_eq!(text, "2 ページ目  0013 サンプル電機  損 -4.0%（ほか 2 件）");
        // 損が続く間、Page 右のボタンは明るい。同じ出来事を、もう一度は出さない。
        assert_eq!(b.page_lamps(), [0, PAGE_BRIGHT]);
        b.away = None;
        b.update_at(3000, rows.clone());
        assert!(b.away.is_none());
        // 見に行けば、ふつうの明るさに戻る。1 ページ目には、何も起きていない。
        b.turn(true, 4000);
        assert_eq!(b.page_lamps(), [PAGE_ON, 0]);
        // 1 ページ目が止まった。2 ページ目から見て、左が明るい。
        rows[3].phase = Phase::Stopped;
        b.update_at(5000, rows.clone());
        assert_eq!(
            b.away.clone().unwrap(),
            (
                5000,
                true,
                "1 ページ目  0004 サンプル電機  停止".to_string()
            )
        );
        assert_eq!(b.page_lamps(), [PAGE_BRIGHT, 0]);
        // 時刻を渡さない `update` は、帯を出さない。
        b.away = None;
        rows[4].phase = Phase::Closed;
        b.update(rows);
        assert!(b.away.is_none());
    }

    /// 箱にフォントがあるときだけ見る。ページの札は 2 ページのときだけ。右の端の名前に、かからない。
    #[test]
    fn the_page_tag_shows_only_with_two_pages() {
        let Ok((font, _)) = Font::load_default() else {
            return;
        };
        let mut tag = Picture::new();
        tag.fill_rect(0, 0, 1, 1, AWAY);
        let tag = tag.get(0, 0).0;
        let corner = |b: &Board| b.render(&font, 0).get(WIDTH - MARGIN - 1, TAG_TOP + 14).0;
        assert_ne!(corner(&board(&[Phase::Holding; 8])), tag);
        assert_ne!(corner(&two_pages(8)), tag);
        let mut b = two_pages(16);
        for r in &mut b.rows {
            r.name = "とても長い名前の架空ホールディングス".into();
        }
        assert_eq!(corner(&b), tag);
        // 札の左の 2 ドットは、黒いまま（名前が札に付かない）。
        let left = WIDTH - MARGIN - tag_width(&font, "1/2") - 2;
        let picture = b.render(&font, 0);
        for y in TAG_TOP..TAG_TOP + TAG_HEIGHT {
            assert_eq!(picture.get(left, y), Color::BLACK, "{y}");
        }
        // ほかのページに止まった銘柄があれば、札は赤。
        b.rows[12].phase = Phase::Stopped;
        let mut red = Picture::new();
        red.fill_rect(0, 0, 1, 1, ALERT);
        assert_eq!(corner(&b), red.get(0, 0).0);
    }

    #[test]
    fn notices_expire_and_give_way_to_the_rows_note() {
        let mut b = Board::new(Settings::default()).unwrap();
        let mut r = row(Phase::Holding);
        r.note = Some("相手の知らせ".into());
        b.update(vec![r]);
        b.notice(0, 1000, "断られた".into());
        assert_eq!(b.note_text(0, 1000), Some("断られた"));
        assert_eq!(b.note_text(0, 4000), Some("相手の知らせ"));
    }

    #[test]
    fn update_reports_changes_once() {
        let mut b = board(&[Phase::Holding]);
        assert!(b.update(vec![row(Phase::Holding)]).is_empty());
        let lines = b.update(vec![row(Phase::Closed)]);
        assert_eq!(
            lines,
            [
                "0001 サンプル電機  → 返済済み（損益 +8,000 円）",
                "全部の銘柄が終わった。盤面は動いている（待機中）"
            ]
        );
        assert!(b.update(vec![row(Phase::Closed)]).is_empty());
        // 多すぎる行は、8 つで切る。
        b.update(vec![row(Phase::Holding); 10]);
        assert_eq!(b.rows().len(), 8);
    }

    /// 箱にフォントがあるときだけ見る。届いていない知らせは、上の端の赤い帯。
    #[test]
    fn silence_is_a_red_band_across_the_top() {
        let Ok((font, _)) = Font::load_default() else {
            return;
        };
        let mut b = board(&[Phase::Holding; 8]);
        assert!(!b.silent());
        let calm = b.render(&font, 5_000);
        b.set_silent(true);
        let loud = b.render(&font, 5_000);
        let mut red = Picture::new();
        red.fill_rect(0, 0, 1, 1, ALERT);
        // 銘柄の仕切りの線（120 ドットごと）の上も、帯で塗る。字の無い右の端で見る。
        for x in [WIDTH - 3, 119, 120] {
            assert_eq!(loud.get(x, 26).0, red.get(0, 0).0);
            assert_ne!(calm.get(x, 26).0, red.get(0, 0).0);
        }
        // 帯の下は変えない。
        assert_eq!(loud.get(WIDTH - 3, 40).0, calm.get(WIDTH - 3, 40).0);
        b.set_silent(false);
        assert_eq!(b.render(&font, 5_000).get(119, 26).0, calm.get(119, 26).0);
    }

    #[test]
    fn numbers_as_words() {
        assert_eq!(price_text(12_345), "1,234.5");
        assert_eq!(price_text(1_000_000), "100,000");
        assert_eq!(yen_text(-123_456), "-123,456");
        assert_eq!(yen_text(0), "0");
        assert_eq!(percent_text(806), "+8.1%");
        assert_eq!(percent_text(-4), "0.0%");
        assert_eq!(percent_text(-95), "-1.0%");
        assert_eq!(pnl_bp(&row(Phase::Holding)), Some(80));
        let mut r = row(Phase::Holding);
        r.shares = 0;
        assert_eq!(pnl_bp(&r), None);
    }

    #[test]
    fn settings_are_checked() {
        let bad = |f: fn(&mut Settings)| {
            let mut s = Settings::default();
            f(&mut s);
            Board::new(s).is_err()
        };
        assert!(bad(|s| s.min_velocity = 0));
        assert!(bad(|s| s.min_velocity = 128));
        assert!(bad(|s| s.alert_bp = 0));
    }

    /// 箱にフォントがあるときだけ見る。長い名前と 6・7 桁の損益が、隣の銘柄にはみ出さない。
    #[test]
    fn long_texts_stay_inside_the_block() {
        let Ok((font, _)) = Font::load_default() else {
            return;
        };
        for phase in ALL {
            for yen in [-888_888, 999_999, -12_345_678] {
                let mut r = row(phase);
                r.name = "とても長い名前の架空ホールディングス".into();
                r.price10 = Some(999_995);
                r.entry10 = Some(999_995);
                r.pnl_yen = Some(yen);
                r.shares = 123_400;
                for note in [
                    None,
                    Some("とても長い、断られた理由の文。幅に入らない長さ".to_string()),
                ] {
                    r.note = note;
                    let mut b = Board::new(Settings::default()).unwrap();
                    // 2 番目だけに描く（1 番目と 3 番目の場所が黒いままかを見る）。
                    b.rows = vec![r.clone(); 2];
                    let mut p = Picture::new();
                    b.render_slot(&mut p, &font, 1, 0);
                    for y in 0..HEIGHT {
                        for x in (0..BLOCK_WIDTH).chain(BLOCK_WIDTH * 2..WIDTH) {
                            assert_eq!(p.get(x, y), Color::BLACK, "({x}, {y})");
                        }
                    }
                }
            }
        }
    }
}
