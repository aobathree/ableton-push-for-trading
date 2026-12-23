//! 盤面を回す。**実機に触る部分**（[`View::Text`] なら触らない）。
//!
//! 使い方:
//!
//! ```no_run
//! use std::sync::atomic::Ordering;
//! use std::time::Duration;
//! use push_trading::board4::{Options, run};
//! # use push_trading::desk::{Desk, Row};
//! # struct MyDesk;
//! # impl Desk for MyDesk {
//! #     fn rows(&mut self, _: u64) -> Vec<Row> { Vec::new() }
//! #     fn press(&mut self, _: usize, _: u64) -> Result<(), String> { Ok(()) }
//! # }
//! # let mut desk = MyDesk;
//! let options = Options::default();
//! let stop = options.stop.clone(); // 別のところから store(true) で止まる
//! loop {
//!     match run(&mut desk, &options) {
//!         Ok(_) => break,
//!         // Push 2 が抜けた。desk は生きている。つなぎ直す。
//!         Err(e) if e.can_retry() && !stop.load(Ordering::Relaxed) => {
//!             eprintln!("{e}");
//!             std::thread::sleep(Duration::from_secs(1));
//!         }
//!         Err(e) => panic!("{e}"),
//!     }
//! }
//! ```
//!
//! **`run` が戻っている間は、`Desk` の関数はどれも呼ばれない。** 時刻で出す注文（引けの返済など）は、
//! `rows` や `press` の中ではなく、相手の側の別のスレッドで動かす。

use std::collections::{HashMap, VecDeque};
use std::fmt;
use std::io::{IsTerminal, Write, stdout};
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{Receiver, TryRecvError};
use std::time::{Duration, Instant};

use crossterm::event::{self, Event as TermEvent, KeyCode, KeyEventKind, KeyModifiers};
use crossterm::style::Print;
use crossterm::terminal::{self, Clear, ClearType, EnterAlternateScreen, LeaveAlternateScreen};
use crossterm::{cursor, execute, queue};
use midir::{MidiInputConnection, MidiOutputConnection};

use super::{
    Board, Press, SILENT_TEXT, Settings, percent_text, phase_text, pnl_bp, price_text, yen_text,
};
use crate::desk::Desk;
use crate::frame::Frame;
use crate::lamp::Lamp;
use crate::midi::Message;
use crate::port::{self, Display, Received};
use crate::text::Font;

/// 相手に行を聞いて、絵を送る間隔。
const EVERY: Duration = Duration::from_millis(100);
/// 1 周に送るランプの数の上限。絵や押しを待たせないため。
const LAMPS_PER_TURN: usize = 16;
/// Push 2 は約 0.27 秒ごとに何かを送ってくる。これだけ途切れたら、抜けたと見る。
const QUIET: Duration = Duration::from_secs(2);
/// 入口を開いてから、これだけ何も届かなければ、押しが効かないと知らせる。
const SILENT_START: Duration = Duration::from_secs(3);
/// 画面に残す行の数と、終わったあとに出す行の数。
const LINES_ON_SCREEN: usize = 10;
const LINES_AT_EXIT: usize = 200;

/// どこに出すか。
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum View {
    /// Push 2 の表示とパッド。
    #[default]
    Push2,
    /// 文字の画面だけ。Push 2 の口は開かない。何も送らない。
    Text,
}

/// `run` に渡すもの。つなぎ直すときは、同じものをもう一度渡す。
#[derive(Debug, Clone)]
pub struct Options {
    pub view: View,
    pub settings: Settings,
    /// 表示のフォント。無ければ、箱にあるものを探す。
    pub font: Option<PathBuf>,
    /// `Desk` に渡す `now_ms` の 0 の時刻。つなぎ直しても続くように、ここに持つ。
    pub start: Instant,
    /// `true` にすると、`run` が [`End::Stopped`] で戻る。
    pub stop: Arc<AtomicBool>,
    /// 端末のキーを読むか。`q`・`Esc`・`Ctrl+C` で [`End::Quit`]。
    /// [`View::Text`] のときだけ、`1`〜`4` が銘柄のボタンになる（**本物の相手なら、本物の返済**）。
    /// `false` なら、キーに触らない（`Ctrl+C` はふつうに効く）。端末が無いときも触らない。
    pub keys: bool,
}

impl Default for Options {
    fn default() -> Self {
        Options {
            view: View::default(),
            settings: Settings::default(),
            font: None,
            start: Instant::now(),
            stop: Arc::default(),
            keys: false,
        }
    }
}

/// ふつうに終わった理由。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum End {
    /// 止める合図（[`Options::stop`]）が来た。
    Stopped,
    /// 端末のキーで終えた。
    Quit,
}

/// 続けられなくなった理由。
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RunError {
    /// 設定かフォントが使えない。直すまで、もう一度呼んでも同じ。
    Setup(String),
    /// Push 2 につなげなかった（挿さっていない、電源が切れている、ほかのプログラムが使っている）。
    Connect(String),
    /// 動いている途中で、Push 2 が抜けたか、送れなくなった。
    Lost(String),
    /// 端末（文字の画面、キー）が使えない。
    Terminal(String),
}

impl RunError {
    /// 少し待って、もう一度 `run` を呼ぶ意味があるか。
    #[must_use]
    pub const fn can_retry(&self) -> bool {
        matches!(self, Self::Connect(_) | Self::Lost(_))
    }
}

impl fmt::Display for RunError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Setup(e) => write!(f, "盤面を始められない: {e}"),
            Self::Connect(e) => write!(f, "Push 2 につなげない: {e}"),
            Self::Lost(e) => write!(f, "Push 2 が切れた: {e}"),
            Self::Terminal(e) => write!(f, "端末を使えない: {e}"),
        }
    }
}

impl std::error::Error for RunError {}

fn terminal_error(e: std::io::Error) -> RunError {
    RunError::Terminal(e.to_string())
}

/// 盤面を回す。止める合図か、キーか、Push 2 が抜けるまで戻らない。
///
/// 約 0.1 秒ごとに `desk.rows`、押されたらすぐに `desk.press` を呼ぶ。`desk` は借りるだけなので、戻ったあとも使える。
/// 戻るときは、パッドを消そうとする（抜けていれば消せない）。表示は、絵が止まって 2 秒で黒くなる。
///
/// # Errors
///
/// [`RunError`]。[`RunError::can_retry`] が `true` なら、1 秒ほど待って、もう一度呼ぶ。
pub fn run(desk: &mut impl Desk, options: &Options) -> Result<End, RunError> {
    let board = Board::new(options.settings).map_err(RunError::Setup)?;
    let mut device = match options.view {
        View::Push2 => Some(Device::open(options)?),
        View::Text => None,
    };
    let mut screen = Screen::enter(options)?;
    let result = turn(board, desk, options, &mut device, &mut screen);
    if let Some(device) = &mut device {
        device.lamps_off();
    }
    screen.leave();
    result
}

fn turn(
    mut board: Board,
    desk: &mut impl Desk,
    options: &Options,
    device: &mut Option<Device>,
    screen: &mut Screen,
) -> Result<End, RunError> {
    let mut last: Option<Instant> = None;
    loop {
        if options.stop.load(Ordering::Relaxed) {
            return Ok(End::Stopped);
        }
        let now_ms = millis(options.start.elapsed());

        // 押し。届いた時刻で連打を見る（絵を送っている間に届いたものを、まとめて連打にしないため）。
        let mut presses = Vec::new();
        if let Some(device) = device {
            device.receive(&mut board, &mut presses)?;
            // 口は開けたのに、何も届かない。止めはしない（返済は、ほかの道でもできる）。知らせるだけ。
            let silent = device.silent();
            if silent != board.silent() {
                board.set_silent(silent);
                let line = if silent {
                    SILENT_TEXT
                } else {
                    "Push 2 から届きはじめた。押しが効く"
                };
                screen.say(now_ms, line);
            }
        }
        match screen.key()? {
            Some(Key::Quit) => return Ok(End::Quit),
            Some(Key::Slot(slot)) if options.view == View::Text => {
                presses.push(board.press(slot, 127, now_ms));
            }
            _ => {}
        }
        let mut pressed = false;
        for press in presses {
            pressed |= apply(press, &mut board, desk, now_ms, screen);
        }

        // 押したあとは、次の周を待たずに聞き直す。
        let due = last.is_none_or(|t| t.elapsed() >= EVERY);
        if due || pressed {
            let lines = board.update(desk.rows(now_ms));
            let changed = !lines.is_empty();
            for line in lines {
                screen.say(now_ms, &line);
            }
            if due {
                last = Some(Instant::now());
            }
            if options.view == View::Text {
                screen.table(&board, now_ms, changed)?;
            }
        }
        if let Some(device) = device {
            device.send_lamps(&board, now_ms)?;
            if due {
                device.send_picture(&board, now_ms)?;
            }
        }
        std::thread::sleep(Duration::from_millis(5));
    }
}

/// 押しを相手に伝える。伝えたら `true`。
fn apply(
    press: Press,
    board: &mut Board,
    desk: &mut impl Desk,
    now_ms: u64,
    screen: &mut Screen,
) -> bool {
    let line = match press {
        Press::None => return false,
        Press::Weak { slot, velocity } => {
            format!("{}  弱い押しを捨てた（強さ {velocity}）", board.label(slot))
        }
        Press::Repeat { slot } => format!("{}  連打を捨てた", board.label(slot)),
        Press::Go { slot, velocity } => {
            let label = board.label(slot);
            let answer = desk.press(slot, now_ms);
            let line = match &answer {
                Ok(()) => format!("{label}  押した（強さ {velocity}）"),
                Err(why) => format!("{label}  押したが、断られた（強さ {velocity}）: {why}"),
            };
            if let Err(why) = answer {
                board.notice(slot, now_ms, why);
            }
            screen.say(now_ms, &line);
            return true;
        }
    };
    screen.say(now_ms, &line);
    false
}

/// 入口を開いてから何も届かないのを、おかしいと見るか。
///
/// Push 2 は、何も押さなくても約 0.27 秒ごとに信号を送る。Windows では、それが届くことを実機で確かめた。
/// **ほかの OS では、その信号が届くかを確かめていない。** 届かない OS で、押すまで知らせが出続けるのを避けるため、
/// Windows でだけ見る。
fn silent_start(heard_any: bool, since_open: Duration) -> bool {
    cfg!(windows) && !heard_any && since_open >= SILENT_START
}

fn millis(d: Duration) -> u64 {
    u64::try_from(d.as_millis()).unwrap_or(u64::MAX)
}

/// つながっている Push 2。
struct Device {
    _input: MidiInputConnection<()>,
    rx: Receiver<Received>,
    /// 入口を開いた時刻（`now_ms` と同じ 0 から）。
    opened_ms: u64,
    out: MidiOutputConnection,
    display: Display,
    font: Font,
    /// いま点いているはずのランプ。つなぎ直すたびに空から始める（挿し直すと、全部消えているため）。
    sent: HashMap<u8, Lamp>,
    heard: Instant,
    /// 入口を開いた時刻と、開いてから 1 つでも届いたか。
    opened: Instant,
    heard_any: bool,
    /// 何も押さなくても届く信号が、1 度でも来たか。来ない OS では、途切れを見ない。
    sensing: bool,
}

impl Device {
    fn open(options: &Options) -> Result<Device, RunError> {
        let font = match &options.font {
            Some(path) => Font::load(path),
            None => Font::load_default().map(|(font, _)| font),
        }
        .map_err(RunError::Setup)?;
        // 表示の口が先。前のコマが途中で止まっていれば、ここで断られて、ランプにも触らない。
        let display = Display::open().map_err(RunError::Connect)?;
        let (input, rx) = port::open_input().map_err(RunError::Connect)?;
        let opened_ms = millis(options.start.elapsed());
        let out = port::open_output().map_err(RunError::Connect)?;
        Ok(Device {
            _input: input,
            rx,
            opened_ms,
            out,
            display,
            font,
            sent: HashMap::new(),
            heard: Instant::now(),
            opened: Instant::now(),
            heard_any: false,
            sensing: false,
        })
    }

    fn receive(&mut self, board: &mut Board, presses: &mut Vec<Press>) -> Result<(), RunError> {
        loop {
            match self.rx.try_recv() {
                Ok((at, bytes)) => {
                    self.heard = Instant::now();
                    self.heard_any = true;
                    let message = Message::parse(&bytes);
                    self.sensing |= message == Message::ActiveSensing;
                    presses.push(board.on_message(self.opened_ms + millis(at), &message));
                }
                Err(TryRecvError::Empty) => break,
                Err(TryRecvError::Disconnected) => {
                    return Err(RunError::Lost("MIDI の入口が閉じた".to_string()));
                }
            }
        }
        if self.sensing && self.heard.elapsed() >= QUIET {
            return Err(RunError::Lost(
                "Push 2 から 2 秒、何も届かない（パッドが効かない）".to_string(),
            ));
        }
        Ok(())
    }

    /// 入口を開いてから、まだ何も届いていない。
    fn silent(&self) -> bool {
        silent_start(self.heard_any, self.opened.elapsed())
    }

    /// 変わったランプだけを送る。
    fn send_lamps(&mut self, board: &Board, now_ms: u64) -> Result<(), RunError> {
        let changed = board
            .lamps_at(now_ms)
            .into_iter()
            .filter(|(note, lamp)| self.sent.get(note) != Some(lamp))
            .take(LAMPS_PER_TURN)
            .collect::<Vec<_>>();
        for (note, lamp) in changed {
            for m in lamp.messages(note) {
                self.out
                    .send(&m)
                    .map_err(|e| RunError::Lost(format!("ランプを送れない: {e}")))?;
            }
            self.sent.insert(note, lamp);
        }
        Ok(())
    }

    fn send_picture(&mut self, board: &Board, now_ms: u64) -> Result<(), RunError> {
        let frame = Frame::encode(&board.render(&self.font, now_ms));
        self.display.send(&frame).map_err(RunError::Lost)
    }

    /// パッド 64 個を消す。送れなければ、あきらめる。
    fn lamps_off(&mut self) {
        for note in 36..=99 {
            for m in Lamp::Off.messages(note) {
                if self.out.send(&m).is_err() {
                    return;
                }
                std::thread::sleep(Duration::from_millis(2));
            }
        }
        std::thread::sleep(Duration::from_millis(50));
    }
}

enum Key {
    Quit,
    Slot(usize),
}

/// 端末。終わるときにも、落ちるときにも、元に戻す。
struct Screen {
    /// キーを 1 つずつ読んでいる。
    raw: bool,
    /// 同じ場所に表を書き直している。
    table: bool,
    lines: VecDeque<String>,
}

impl Screen {
    fn enter(options: &Options) -> Result<Screen, RunError> {
        let mut screen = Screen {
            raw: false,
            table: false,
            lines: VecDeque::new(),
        };
        if options.keys && std::io::stdin().is_terminal() {
            terminal::enable_raw_mode().map_err(terminal_error)?;
            screen.raw = true;
        }
        if options.view == View::Text && stdout().is_terminal() {
            screen.table = true;
            execute!(stdout(), EnterAlternateScreen, cursor::Hide).map_err(terminal_error)?;
        }
        Ok(screen)
    }

    fn key(&self) -> Result<Option<Key>, RunError> {
        if !self.raw || !event::poll(Duration::ZERO).map_err(terminal_error)? {
            return Ok(None);
        }
        let TermEvent::Key(key) = event::read().map_err(terminal_error)? else {
            return Ok(None);
        };
        if key.kind != KeyEventKind::Press {
            return Ok(None);
        }
        Ok(match key.code {
            KeyCode::Char('q') | KeyCode::Esc => Some(Key::Quit),
            KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => Some(Key::Quit),
            KeyCode::Char(c @ '1'..='4') => Some(Key::Slot(c as usize - '1' as usize)),
            _ => None,
        })
    }

    /// 1 行出す。表を書き直しているときは、表の下に出して、終わったあとにまとめて残す。
    fn say(&mut self, now_ms: u64, line: &str) {
        let line = format!("{:8.1}s  {line}", now_ms as f64 / 1000.0);
        if self.table {
            self.lines.push_back(line);
            if self.lines.len() > LINES_AT_EXIT {
                self.lines.pop_front();
            }
        } else {
            let end = if self.raw { "\r\n" } else { "\n" };
            // 出す先が閉じていても、盤面は止めない。
            let _ = write!(stdout(), "{line}{end}");
            let _ = stdout().flush();
        }
    }

    /// 文字の画面。端末でなければ（ファイルに流すとき）、段階が変わったときだけ表を出す。
    fn table(&self, board: &Board, now_ms: u64, changed: bool) -> Result<(), RunError> {
        let mut out = stdout();
        if !self.table {
            if changed {
                for line in table_lines(board, now_ms) {
                    let _ = write!(out, "{line}{}", if self.raw { "\r\n" } else { "\n" });
                }
            }
            return Ok(());
        }
        let mut lines = table_lines(board, now_ms);
        lines.push(String::new());
        if self.raw {
            lines.push("1〜4 = その銘柄のボタン   q = 終わる".to_string());
        }
        let skip = self.lines.len().saturating_sub(LINES_ON_SCREEN);
        lines.extend(self.lines.iter().skip(skip).cloned());
        for (y, line) in (0u16..).zip(&lines) {
            queue!(
                out,
                cursor::MoveTo(0, y),
                Print(line),
                Clear(ClearType::UntilNewLine)
            )
            .map_err(terminal_error)?;
        }
        queue!(out, Clear(ClearType::FromCursorDown)).map_err(terminal_error)?;
        out.flush().map_err(terminal_error)
    }

    fn leave(&mut self) {
        if std::mem::take(&mut self.table) {
            let _ = execute!(stdout(), cursor::Show, LeaveAlternateScreen);
        }
        if std::mem::take(&mut self.raw) {
            let _ = terminal::disable_raw_mode();
        }
        for line in self.lines.drain(..) {
            let _ = writeln!(stdout(), "{line}");
        }
    }
}

impl Drop for Screen {
    fn drop(&mut self) {
        self.leave();
    }
}

/// 画面の上での幅が `width` になるように、空白を足すか、切る。半角は 1、それ以外は 2 と数える。
fn cell(text: &str, width: usize, right: bool) -> String {
    let (mut out, mut used) = (String::new(), 0);
    for c in text.chars() {
        let w = if c.is_ascii() { 1 } else { 2 };
        if used + w > width {
            break;
        }
        out.push(c);
        used += w;
    }
    let space = " ".repeat(width - used);
    if right { space + &out } else { out + &space }
}

fn table_lines(board: &Board, now_ms: u64) -> Vec<String> {
    let line = |cells: [&str; 8]| {
        let widths = [2, 6, 18, 14, 10, 10, 12, 8];
        let mut out = String::new();
        for (i, (text, width)) in cells.into_iter().zip(widths).enumerate() {
            out += &cell(text, width, i >= 4);
            out.push(' ');
        }
        out
    };
    let head = [
        "",
        "コード",
        "銘柄",
        "段階",
        "建値",
        "現価格",
        "損益 円",
        "%",
    ];
    let mut lines = vec![line(head)];
    for (i, row) in board.rows().iter().enumerate() {
        let price = |p: Option<u32>| p.map_or("-".to_string(), price_text);
        let main = line([
            &(i + 1).to_string(),
            &row.code,
            &row.name,
            phase_text(row.phase),
            &price(row.entry10),
            &price(row.price10),
            &row.pnl_yen.map_or("-".to_string(), yen_text),
            &pnl_bp(row).map_or("-".to_string(), percent_text),
        ]);
        let note = board.note_text(i, now_ms).unwrap_or("");
        lines.push(format!("{main} {:>6} 株  {note}", row.shares));
    }
    lines
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::desk::{Phase, Row};

    /// 3 回聞かれたら、止める合図を出す相手。
    struct Counting {
        stop: Arc<AtomicBool>,
        asked: usize,
    }

    impl Desk for Counting {
        fn rows(&mut self, _now_ms: u64) -> Vec<Row> {
            self.asked += 1;
            if self.asked == 3 {
                self.stop.store(true, Ordering::Relaxed);
            }
            Vec::new()
        }
        fn press(&mut self, slot: usize, _now_ms: u64) -> Result<(), String> {
            if slot == 0 {
                Ok(())
            } else {
                Err("まだ押せない".to_string())
            }
        }
    }

    #[test]
    fn stop_flag_ends_the_run_and_the_desk_survives() {
        let options = Options {
            view: View::Text,
            ..Options::default()
        };
        let mut desk = Counting {
            stop: options.stop.clone(),
            asked: 0,
        };
        // `run` の中身。テストを打った端末の画面を切り替えないように、`Screen` だけ作り替える。
        let mut go = || {
            let mut screen = Screen {
                raw: false,
                table: false,
                lines: VecDeque::new(),
            };
            let board = Board::new(options.settings).unwrap();
            let end = turn(board, &mut desk, &options, &mut None, &mut screen);
            (end, desk.asked)
        };
        assert_eq!(go(), (Ok(End::Stopped), 3));
        // 合図が立ったままなら、相手に聞かずに戻る。
        assert_eq!(go(), (Ok(End::Stopped), 3));
    }

    #[test]
    fn bad_settings_come_back_as_setup() {
        let mut options = Options {
            view: View::Text,
            ..Options::default()
        };
        options.settings.min_velocity = 0;
        let mut desk = Counting {
            stop: options.stop.clone(),
            asked: 0,
        };
        let error = run(&mut desk, &options).unwrap_err();
        assert!(matches!(error, RunError::Setup(_)) && !error.can_retry());
        assert!(RunError::Lost(String::new()).can_retry());
    }

    #[test]
    fn refused_presses_show_the_reason() {
        let mut board = Board::new(Settings::default()).unwrap();
        let row = Row {
            code: "0001".into(),
            name: "サンプル電機".into(),
            phase: Phase::Waiting,
            shares: 100,
            entry10: None,
            price10: None,
            pnl_yen: None,
            heat: None,
            note: None,
            limits: Vec::new(),
        };
        board.update(vec![row.clone(), row]);
        let mut desk = Counting {
            stop: Arc::default(),
            asked: 0,
        };
        let mut screen = Screen {
            raw: false,
            table: true,
            lines: VecDeque::new(),
        };
        let go = |slot| Press::Go { slot, velocity: 90 };
        assert!(apply(go(0), &mut board, &mut desk, 100, &mut screen));
        assert!(apply(go(1), &mut board, &mut desk, 100, &mut screen));
        assert!(!apply(
            Press::Repeat { slot: 0 },
            &mut board,
            &mut desk,
            100,
            &mut screen
        ));
        assert_eq!(board.note_text(0, 100), None);
        assert_eq!(board.note_text(1, 100), Some("まだ押せない"));
        assert_eq!(screen.lines.len(), 3);
        // 端末には触っていないので、片づけも要らない。
        screen.table = false;
        screen.lines.clear();
    }

    #[test]
    fn a_silent_start_is_noticed_only_on_windows_and_only_before_the_first_message() {
        let late = SILENT_START + Duration::from_millis(1);
        assert_eq!(silent_start(false, late), cfg!(windows));
        assert!(!silent_start(
            false,
            SILENT_START - Duration::from_millis(1)
        ));
        assert!(!silent_start(true, late));
    }

    #[test]
    fn cells_count_wide_characters() {
        assert_eq!(cell("あい", 5, false), "あい ");
        assert_eq!(cell("あいう", 5, false), "あい ");
        assert_eq!(cell("12", 4, true), "  12");
    }
}
