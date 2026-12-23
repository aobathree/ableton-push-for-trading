//! 盤面: 4 銘柄を並べて見て、押すのは 1 銘柄に 1 つのボタンだけ。
//!
//! 設計は `docs/design.md`。この module は **口には触らない。** [`Row`] から、パッド 64 個のランプと表示の絵を作り、
//! 届いた押しを、効かせるか捨てるかに分けるだけ。実機につないで回すのは [`run`]（中身は `live`）。
//!
//! 盤面は注文のことを知らない。押されたことを [`Desk`](crate::desk::Desk) に伝え、断られたら理由を出す。
//! 持ち高も覚えない。出すのは、いつも最後に聞いた行。

mod live;

pub use live::{End, Options, RunError, View, run};

use crate::desk::{MAX_ROWS, Phase, Row};
use crate::frame::{Color, HEIGHT, Picture, WIDTH};
use crate::lamp::{self, Lamp};
use crate::midi::Message;
use crate::text::Font;

/// 1 銘柄ぶんの表示の幅（ドット）。
pub const BLOCK_WIDTH: usize = WIDTH / MAX_ROWS;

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

/// 生きている印が 1 つ進む間隔。
const BEAT_MS: u64 = 1000;
/// 表示の上の端を進む印の、幅と高さ（ドット）。
const BEAT_WIDTH: usize = 24;
const BEAT_HEIGHT: usize = 3;

/// 益と損を、どの色で出すか。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PnlColors {
    /// 益が青、損が赤（既定）。赤を「気をつける」だけに使う。
    #[default]
    LossRed,
    /// 益が赤、損が青。日本の株の画面に多い並び。
    GainRed,
}

/// 配色。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Theme {
    /// ふだんの配色（既定）。緑 = 返済できる、のように、1 つの色に 1 つの意味。
    #[default]
    Standard,
    /// クリスマスの配色。もみの木の緑、灯りの金、雪の白、贈り物の赤。見分けやすさより、飾り。
    Christmas,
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
    /// 損益のメーターが 1・2・3 段めまで伸びる所（1 = 0.01%）。
    pub meter_bp: [u32; 3],
    /// 損がここまで来たら、損益を赤で塗りつぶして知らせる（1 = 0.01%）。自動では返さない。
    pub alert_bp: u32,
    pub colors: PnlColors,
    pub theme: Theme,
}

impl Default for Settings {
    fn default() -> Self {
        Settings {
            min_velocity: 25,
            repeat_ms: 300,
            notice_ms: 3000,
            meter_bp: [50, 150, 300],
            alert_bp: 300,
            colors: PnlColors::default(),
            theme: Theme::default(),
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
        let [a, b, c] = self.meter_bp;
        if a == 0 || a >= b || b >= c {
            return Err(format!("メーターの 3 段は、小さい順に: {a},{b},{c}"));
        }
        if self.alert_bp == 0 {
            return Err("損を知らせる所は 0.01% 以上".to_string());
        }
        Ok(())
    }
}

/// 届いたものを、どう読んだか。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Press {
    /// ボタンの押しではない（離した、板やメーターのパッド、つまみ、圧力、銘柄の無い列）。
    None,
    /// 弱すぎるので捨てた。
    Weak { slot: usize, velocity: u8 },
    /// 同じボタンの連打なので捨てた。
    Repeat { slot: usize },
    /// 効かせる。相手に伝える。
    Go { slot: usize, velocity: u8 },
}

/// 盤面。
#[derive(Debug, Clone)]
pub struct Board {
    settings: Settings,
    rows: Vec<Row>,
    /// 最後に効いた押しの時刻。
    pressed_ms: [Option<u64>; MAX_ROWS],
    /// しばらく出しておく知らせと、出した時刻。
    notices: [Option<(u64, String)>; MAX_ROWS],
    /// Push 2 から何も届いていない、と表示で知らせているか。
    silent: bool,
}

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

/// いま押すと何が起きるか、または、人がすること。
const fn phase_hint(phase: Phase) -> &'static str {
    match phase {
        Phase::Picked => "押すと見送り",
        Phase::Holding => "押すと返済",
        Phase::Stopped => "証券の画面へ",
        Phase::Closed => "確定",
        _ => "",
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

/// 銘柄（0 から）の左の列・右の列（1〜8）。
const fn columns(slot: usize) -> (u8, u8) {
    let left = slot as u8 * 2 + 1;
    (left, left + 1)
}

fn note(column: u8, row: u8) -> u8 {
    lamp::pad_note(column, row).expect("列と段は 1〜8")
}

/// 銘柄のボタン（いちばん下の段の 2 つ）のノート番号。
#[must_use]
pub fn button_notes(slot: usize) -> [u8; 2] {
    let (left, right) = columns(slot);
    [note(left, 1), note(right, 1)]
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
            pressed_ms: [None; MAX_ROWS],
            notices: [const { None }; MAX_ROWS],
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

    /// 相手から聞いた行に入れ替える。段階か知らせが変わったら、その 1 行を返す。
    pub fn update(&mut self, mut rows: Vec<Row>) -> Vec<String> {
        rows.truncate(MAX_ROWS);
        let was_idle = self.idle();
        let mut lines = Vec::new();
        for (i, new) in rows.iter().enumerate() {
            let old = self.rows.get(i);
            if old.is_none_or(|o| o.phase != new.phase || o.code != new.code) {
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
    pub fn on_message(&mut self, now_ms: u64, message: &Message) -> Press {
        let Message::NoteOn { note, velocity } = *message else {
            return Press::None;
        };
        let Some((0, column)) = crate::midi::pad_position(note) else {
            return Press::None;
        };
        self.press(usize::from(column) / 2, velocity, now_ms)
    }

    /// 銘柄のボタンが、この強さで押された。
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
        match &self.notices[slot] {
            Some((t, text)) if now_ms.saturating_sub(*t) < self.settings.notice_ms => Some(text),
            _ => self.rows[slot].note.as_deref(),
        }
    }

    /// 損が、知らせる所まで来ているか。
    fn alerting(&self, row: &Row) -> bool {
        matches!(row.phase, Phase::Holding | Phase::Closing)
            && !is_stale(row)
            && pnl_bp(row).is_some_and(|bp| bp <= -i64::from(self.settings.alert_bp))
    }

    /// パッド 64 個のランプ。ボタンの段が先頭（先に送るため）。使わないところは消灯。
    #[must_use]
    pub fn lamps(&self) -> Vec<(u8, Lamp)> {
        let mut out = Vec::with_capacity(64);
        for slot in 0..MAX_ROWS {
            let lamp = self
                .rows
                .get(slot)
                .map_or(Lamp::Off, |r| button_lamp(self.settings.theme, r.phase));
            out.extend(button_notes(slot).map(|n| (n, lamp)));
        }
        for slot in 0..MAX_ROWS {
            let (left, right) = columns(slot);
            let row = self.rows.get(slot);
            let heat = row.and_then(|r| r.heat.filter(|_| shows_heat(r.phase)));
            let meter = row.map_or([Lamp::Off; 7], |r| self.meter(r));
            for i in 0..7u8 {
                let pad_row = 8 - i;
                let h = heat.map_or(Lamp::Off, |h| {
                    heat_lamp(self.settings.theme, h[usize::from(i)])
                });
                out.push((note(left, pad_row), h));
                out.push((note(right, pad_row), meter[usize::from(i)]));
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

    /// 損益のメーター。上から 7 段。真ん中が建値。
    fn meter(&self, row: &Row) -> [Lamp; 7] {
        let mut out = [Lamp::Off; 7];
        if !matches!(row.phase, Phase::Holding | Phase::Closing) {
            return out;
        }
        out[3] = Lamp::Solid(PAD_DARK);
        let Some(bp) = pnl_bp(row).filter(|_| !is_stale(row)) else {
            return out;
        };
        out[3] = Lamp::Solid(PAD_MIDDLE);
        let steps = self
            .settings
            .meter_bp
            .iter()
            .filter(|&&t| bp.unsigned_abs() >= u64::from(t))
            .count();
        let gain = bp > 0;
        let red = gain == (self.settings.colors == PnlColors::GainRed);
        let lamp = Lamp::Solid(match self.settings.theme {
            _ if red => PAD_RED,
            Theme::Standard => PAD_BLUE,
            Theme::Christmas => PAD_GOLD,
        });
        for i in 1..=steps {
            out[if gain { 3 - i } else { 3 + i }] = lamp;
        }
        out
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
        for slot in 0..self.rows.len() {
            self.render_slot(&mut p, font, slot, now_ms);
        }
        for slot in 1..MAX_ROWS {
            let line = match self.settings.theme {
                Theme::Standard => LINE,
                Theme::Christmas => TREE,
            };
            p.fill_rect(slot * BLOCK_WIDTH - 1, 0, 2, HEIGHT, line);
        }
        // 生きている印。上の端を、1 秒に 1 つ右へ進む。絵を作り続けている間だけ動く。
        let steps = (WIDTH / BEAT_WIDTH) as u64;
        let x = (now_ms / BEAT_MS % steps) as usize * BEAT_WIDTH;
        let beat = match self.settings.theme {
            Theme::Standard => DIM,
            Theme::Christmas => GOLD,
        };
        if self.silent {
            p.fill_rect(0, 0, WIDTH, 28, ALERT);
            let px = fit(font, SILENT_TEXT, 20.0, WIDTH - 20);
            font.draw(&mut p, 10, 3, px, INK, SILENT_TEXT);
        }
        p.fill_rect(x, 0, BEAT_WIDTH, BEAT_HEIGHT, beat);
        p
    }

    fn render_slot(&self, p: &mut Picture, font: &Font, slot: usize, now_ms: u64) {
        let row = &self.rows[slot];
        let left = slot * BLOCK_WIDTH + 10;
        let right = (slot + 1) * BLOCK_WIDTH - 10;
        let width = right - left;
        // 終わった銘柄は沈める。残っている銘柄だけが目に入るように。
        let done = matches!(row.phase, Phase::Skipped | Phase::Closed);
        let (ink, dim) = if done { (DIM, FAINT) } else { (INK, DIM) };

        // コードと銘柄名。
        let end = font.draw(p, left, 5, 18.0, dim, &row.code);
        let name_width = right - (end + 8);
        let px = fit(font, &row.name, 24.0, name_width).max(18.0);
        let name = clip(font, &row.name, px, name_width);
        let name_y = 2 + ((24.0 - px) / 2.0) as usize;
        font.draw(p, end + 8, name_y, px, ink, &name);

        // 損益。いちばん大きく。
        let stale = is_stale(row);
        let alert = self.alerting(row);
        if alert {
            p.fill_rect(left - 6, 29, width + 12, 51, ALERT);
        }
        if let Some(yen) = row.pnl_yen {
            let color = match () {
                () if stale => FAINT,
                () if alert => INK,
                () if done => self.pnl_color(yen).blend(Color::BLACK, 90),
                () => self.pnl_color(yen),
            };
            let unit = 18.0;
            let room = width - font.width("円", unit) - 4;
            // 桁が変わっても大きさが変わらないように、6 桁の幅で決める。7 桁からは縮める。
            let text = yen_text(yen);
            let px = fit(font, "-888,888", 54.0, room);
            let px = fit(font, &text, px, room);
            let y = 54usize.saturating_sub((px * 0.5) as usize);
            let unit_x = right - font.width("円", unit);
            font.draw_right(p, unit_x - 4, y, px, color, &text);
            font.draw(p, unit_x, 58, unit, color, "円");
        }

        // 現価格と %。
        match row.price10 {
            Some(price) => {
                font.draw(p, left, 81, 24.0, ink, &price_text(price));
            }
            None if stale => {
                font.draw(p, left, 85, 18.0, NOTE, "値段が古い");
            }
            None => {}
        }
        if let (Some(bp), Some(yen)) = (pnl_bp(row), row.pnl_yen) {
            let color = match () {
                () if stale => FAINT,
                () if done => self.pnl_color(yen).blend(Color::BLACK, 90),
                () => self.pnl_color(yen),
            };
            font.draw_right(p, right, 81, 24.0, color, &percent_text(bp));
        }

        // 建値と株数。知らせがあれば、動かないこの 2 つの代わりに出す。
        if let Some(text) = self.note_text(slot, now_ms) {
            let px = fit(font, text, 17.0, width).max(14.0);
            font.draw(p, left, 110, px, NOTE, &clip(font, text, px, width));
        } else {
            if let Some(entry) = row.entry10 {
                let text = format!("建 {}", price_text(entry));
                font.draw(p, left, 110, 16.0, dim, &text);
            }
            let shares = format!("{} 株", commas(u64::from(row.shares)));
            font.draw_right(p, right, 110, 16.0, dim, &shares);
        }

        // 段階の帯。パッドにいちばん近い下の端。
        let (back, front) = phase_colors(self.settings.theme, row.phase);
        p.fill_rect(slot * BLOCK_WIDTH + 4, 134, BLOCK_WIDTH - 8, 26, back);
        font.draw(p, left, 136, 19.0, front, phase_text(row.phase));
        let hint = phase_hint(row.phase);
        font.draw_right(p, right, 139, 15.0, front, hint);
    }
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

    fn board(phases: &[Phase]) -> Board {
        let mut b = Board::new(Settings::default()).unwrap();
        b.update(phases.iter().map(|&p| row(p)).collect());
        b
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
    fn every_pad_has_one_lamp_with_a_documented_color() {
        for phase in [
            Phase::Picked,
            Phase::Skipped,
            Phase::Waiting,
            Phase::Holding,
            Phase::Closing,
            Phase::Closed,
            Phase::Stopped,
        ] {
            let lamps = board(&[phase; 4]).lamps();
            let mut notes: Vec<u8> = lamps.iter().map(|(n, _)| *n).collect();
            notes.sort_unstable();
            assert_eq!(notes, (36..=99).collect::<Vec<u8>>());
            for (_, l) in lamps {
                if let Lamp::Solid(c) | Lamp::Blink(c) = l {
                    assert!((122..=127).contains(&c));
                }
            }
        }
        assert!(board(&[]).lamps().iter().all(|(_, l)| *l == Lamp::Off));
    }

    #[test]
    fn button_lamps_follow_the_phase() {
        let b = board(&[
            Phase::Picked,
            Phase::Holding,
            Phase::Closing,
            Phase::Stopped,
        ]);
        for (column, want) in [
            (1, Lamp::Solid(122)),
            (3, Lamp::Solid(126)),
            (5, Lamp::Blink(126)),
            (7, Lamp::Blink(127)),
        ] {
            assert_eq!(lamp(&b, column, 1), want);
            assert_eq!(lamp(&b, column + 1, 1), want);
        }
        let b = board(&[Phase::Waiting, Phase::Closed, Phase::Skipped]);
        assert_eq!(lamp(&b, 1, 1), Lamp::Solid(124));
        // 終わった銘柄は、2 列とも全部消える。
        for pad_row in 1..=8 {
            for column in 3..=8 {
                assert_eq!(lamp(&b, column, pad_row), Lamp::Off);
            }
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
        let mut b = Board::new(Settings {
            theme: Theme::Christmas,
            ..Settings::default()
        })
        .unwrap();
        b.update(vec![row(Phase::Closed)]);
        assert_eq!(lit(&b, 2000), [(note(3, 8), Lamp::Solid(32))]);
    }

    #[test]
    fn christmas_keeps_the_phases_apart() {
        let mut b = Board::new(Settings {
            theme: Theme::Christmas,
            ..Settings::default()
        })
        .unwrap();
        let s = Lamp::Solid;
        for (phase, want) in [
            (Phase::Picked, s(122)),
            (Phase::Waiting, s(32)),
            (Phase::Holding, s(127)),
            (Phase::Closing, Lamp::Blink(127)),
            (Phase::Stopped, Lamp::Blink(122)),
            (Phase::Closed, Lamp::Off),
            (Phase::Skipped, Lamp::Off),
        ] {
            b.update(vec![row(phase)]);
            assert_eq!(lamp(&b, 1, 1), want);
            assert_eq!(lamp(&b, 2, 1), want);
        }
        b.update(vec![row(Phase::Holding)]);
        let column = |c| (2..=8).rev().map(|r| lamp(&b, c, r)).collect::<Vec<_>>();
        assert_eq!(
            column(1),
            [Lamp::Off, s(32), s(29), s(122), s(122), s(32), Lamp::Off]
        );
        // 益 0.8% で、金が 1 段。
        assert_eq!(column(2)[2..5], [s(29), s(123), Lamp::Off]);
    }

    #[test]
    fn heat_runs_from_the_top() {
        let b = board(&[Phase::Holding]);
        let got: Vec<Lamp> = (2..=8).rev().map(|r| lamp(&b, 1, r)).collect();
        let s = Lamp::Solid;
        assert_eq!(
            got,
            [Lamp::Off, s(124), s(123), s(122), s(122), s(124), Lamp::Off]
        );
    }

    #[test]
    fn meter_grows_up_for_gain_and_down_for_loss() {
        let meter = |yen: i64, colors| {
            let mut b = Board::new(Settings {
                colors,
                ..Settings::default()
            })
            .unwrap();
            let mut r = row(Phase::Holding);
            r.pnl_yen = Some(yen);
            b.update(vec![r]);
            (2..=8)
                .rev()
                .map(|r| match lamp(&b, 2, r) {
                    Lamp::Solid(c) => c,
                    _ => 0,
                })
                .collect::<Vec<u8>>()
        };
        // 建値 2,480 円 × 400 株 = 992,000 円。
        let c = PnlColors::LossRed;
        assert_eq!(meter(0, c), [0, 0, 0, 123, 0, 0, 0]);
        assert_eq!(meter(4_000, c), [0, 0, 0, 123, 0, 0, 0]);
        assert_eq!(meter(8_000, c), [0, 0, 125, 123, 0, 0, 0]);
        assert_eq!(meter(40_000, c), [125, 125, 125, 123, 0, 0, 0]);
        assert_eq!(meter(-20_000, c), [0, 0, 0, 123, 127, 127, 0]);
        assert_eq!(meter(-900_000, c), [0, 0, 0, 123, 127, 127, 127]);
        let c = PnlColors::GainRed;
        assert_eq!(meter(8_000, c), [0, 0, 127, 123, 0, 0, 0]);
        assert_eq!(meter(-8_000, c), [0, 0, 0, 123, 125, 0, 0]);
    }

    #[test]
    fn stale_price_hides_the_meter_and_the_alert() {
        let mut b = Board::new(Settings::default()).unwrap();
        let mut r = row(Phase::Holding);
        r.pnl_yen = Some(-90_000);
        assert!(b.alerting(&r));
        r.price10 = None;
        assert!(!b.alerting(&r));
        b.update(vec![r]);
        assert_eq!(lamp(&b, 2, 5), Lamp::Solid(124));
        assert_eq!(lamp(&b, 2, 4), Lamp::Off);
    }

    #[test]
    fn both_bottom_pads_are_one_button() {
        let mut b = board(&[Phase::Holding; 4]);
        for column in 1..=8 {
            let slot = usize::from(column - 1) / 2;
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
        let mut b = board(&[Phase::Holding; 4]);
        let go = |slot| Press::Go { slot, velocity: 90 };
        assert_eq!(hit(&mut b, 1000, 1, 1, 90), go(0));
        // 同じボタンのもう片方のパッドも、連打に数える。
        assert_eq!(hit(&mut b, 1010, 2, 1, 90), Press::Repeat { slot: 0 });
        // 違う銘柄は、続けて押しても、同時に押しても効く。
        assert_eq!(hit(&mut b, 1010, 3, 1, 90), go(1));
        assert_eq!(hit(&mut b, 1010, 7, 1, 90), go(3));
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
            Message::ControlChange {
                number: 36,
                value: 127,
            },
            Message::ActiveSensing,
        ] {
            assert_eq!(b.on_message(9000, &m), Press::None);
        }
        // 銘柄の無い列。
        assert_eq!(hit(&mut b, 9000, 3, 1, 127), Press::None);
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
        // 多すぎる行は、4 つで切る。
        b.update(vec![row(Phase::Holding); 6]);
        assert_eq!(b.rows().len(), 4);
    }

    /// 箱にフォントがあるときだけ見る。届いていない知らせは、上の端の赤い帯。
    #[test]
    fn silence_is_a_red_band_across_the_top() {
        let Ok((font, _)) = Font::load_default() else {
            return;
        };
        let mut b = board(&[Phase::Holding; 4]);
        assert!(!b.silent());
        let calm = b.render(&font, 5_000);
        b.set_silent(true);
        let loud = b.render(&font, 5_000);
        let mut red = Picture::new();
        red.fill_rect(0, 0, 1, 1, ALERT);
        // 銘柄の仕切りの線（240 ドットごと）の上も、帯で塗る。字の無い右の端で見る。
        for x in [WIDTH - 3, 239, 240] {
            assert_eq!(loud.get(x, 26).0, red.get(0, 0).0);
            assert_ne!(calm.get(x, 26).0, red.get(0, 0).0);
        }
        // 帯の下は変えない。
        assert_eq!(loud.get(WIDTH - 3, 40).0, calm.get(WIDTH - 3, 40).0);
        b.set_silent(false);
        assert_eq!(b.render(&font, 5_000).get(239, 26).0, calm.get(239, 26).0);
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
        assert!(bad(|s| s.meter_bp = [100, 100, 200]));
        assert!(bad(|s| s.alert_bp = 0));
    }

    /// 箱にフォントがあるときだけ見る。長い名前と 6・7 桁の損益が、隣の銘柄にはみ出さない。
    #[test]
    fn long_texts_stay_inside_the_block() {
        let Ok((font, _)) = Font::load_default() else {
            return;
        };
        for phase in [Phase::Holding, Phase::Closed, Phase::Stopped] {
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
