//! 16 銘柄の盤面を、1 枚の絵（BMP）に出す。**Push 2 には触らない。**
//!
//! ```text
//! cargo run --example preview16 -- 出す先のフォルダ [standard|christmas]
//! ```
//!
//! `board16-場面.bmp` が場面の数だけできる。上から、表示（960×160）、表示のすぐ下のボタン 8 つ、パッド 8×8。
//! 左下が Record、右が Page 左・Page 右のボタン（左右の端のボタンの場所は目安）。
//! 白いパッドは、待っている指値（実機では点滅する）。パッドの色は、実機の見え方とは違う。

use std::path::Path;

use push_trading::board8::{Board, ExitBy, PadUse, Settings, Theme, answer_text};
use push_trading::demo::DemoDesk;
use push_trading::desk::{Desk, Side};
use push_trading::frame::{HEIGHT, WIDTH};
use push_trading::lamp::{Lamp, RECORD_BUTTON, pad_note};
use push_trading::midi::Message;
use push_trading::text::Font;

/// 左右の余白。Record と Page のボタンを描く。
const SIDE: usize = 90;
/// 表示のすぐ下のボタンの帯の高さ。
const STRIP: usize = 24;
const PAD_WIDTH: usize = WIDTH / 8;
const PAD_HEIGHT: usize = 56;
const WIDE: usize = WIDTH + SIDE * 2;
const TALL: usize = HEIGHT + STRIP + PAD_HEIGHT * 8;

type Rgb = [u8; 3];

fn lamp_color(value: u8) -> Rgb {
    match value {
        122 => [235, 235, 235],
        123 => [125, 125, 125],
        124 => [62, 62, 62],
        125 => [0, 60, 255],
        126 => [0, 220, 60],
        127 => [255, 20, 20],
        29 => [235, 165, 30],
        32 => [0, 170, 70],
        46 => [120, 195, 240],
        52 => [245, 140, 165],
        _ => [18, 18, 18],
    }
}

fn fill(out: &mut [Rgb], (left, top): (usize, usize), (width, height): (usize, usize), c: Rgb) {
    for line in out.chunks_exact_mut(WIDE).skip(top).take(height) {
        line[left..left + width].fill(c);
    }
}

fn draw(board: &Board, font: &Font, now_ms: u64) -> Vec<Rgb> {
    let mut out = vec![[28u8; 3]; WIDE * TALL];
    fill(&mut out, (SIDE, 0), (WIDTH, TALL), [0; 3]);
    let picture = board.render(font, now_ms);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let c = picture.get(x, y).0;
            let (r, g, b) = (c & 0x1F, (c >> 5) & 0x3F, c >> 11);
            out[y * WIDE + SIDE + x] = [(r << 3) as u8, (g << 2) as u8, (b << 3) as u8];
        }
    }
    for (i, value) in board.pnl_lamps().into_iter().enumerate() {
        let at = (SIDE + i * PAD_WIDTH + 20, HEIGHT + 5);
        fill(&mut out, at, (80, 14), lamp_color(value));
    }
    let lamps = board.lamps_at(now_ms);
    for column in 1..=8u8 {
        for row in 1..=8u8 {
            let note = pad_note(column, row).expect("列と段は 1〜8");
            let lamp = lamps.iter().find(|(n, _)| *n == note).expect("64 個").1;
            let value = match lamp {
                Lamp::Off => 0,
                Lamp::Solid(c) | Lamp::Blink(c) => c,
            };
            let left = SIDE + usize::from(column - 1) * PAD_WIDTH + 5;
            let top = HEIGHT + STRIP + usize::from(8 - row) * PAD_HEIGHT + 4;
            let size = (PAD_WIDTH - 10, PAD_HEIGHT - 8);
            fill(&mut out, (left, top), size, lamp_color(value));
        }
    }
    if let Some(value) = board.record_lamp() {
        fill(&mut out, (15, TALL - 52), (60, 40), lamp_color(value));
    }
    for (i, value) in board.page_lamps().into_iter().enumerate() {
        let gray = match value {
            0 => 18,
            1..=99 => 110,
            _ => 235,
        };
        let at = (WIDE - SIDE + 8 + i * 38, TALL - 110);
        fill(&mut out, at, (34, 34), [gray; 3]);
    }
    out
}

/// 24 ビットの BMP。下の行から、青・緑・赤の順。幅は 4 の倍数なので、行の埋め草は要らない。
fn bmp(pixels: &[Rgb]) -> Vec<u8> {
    let size = 54 + WIDE * 3 * TALL;
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(WIDE as i32).to_le_bytes());
    out.extend_from_slice(&(TALL as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]);
    for line in pixels.chunks_exact(WIDE).rev() {
        out.extend(line.iter().flat_map(|&[r, g, b]| [b, g, r]));
    }
    out
}

/// 指値のパッドを押す。返事を、その銘柄の場所に出す。
fn limit(desk: &mut DemoDesk, board: &mut Board, at: (usize, Side, u8), now_ms: u64) {
    let (slot, side, level) = at;
    let text = match desk.limit(slot, side, level, now_ms) {
        Ok(answer) => answer_text(&answer),
        Err(why) => why,
    };
    board.notice(slot, now_ms, text);
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = std::env::args()
        .nth(1)
        .ok_or("出す先のフォルダを渡す（例: target）")?;
    let theme = match std::env::args().nth(2).as_deref() {
        None | Some("standard") => Theme::Standard,
        Some("christmas") => Theme::Christmas,
        Some(v) => return Err(format!("配色は standard か christmas: {v}").into()),
    };
    let (font, font_path) = Font::load_default()?;
    let save = |name: &str, board: &Board, now_ms: u64| -> Result<(), std::io::Error> {
        let path = Path::new(&folder).join(format!("board16-{name}.bmp"));
        std::fs::write(&path, bmp(&draw(board, &font, now_ms)))?;
        println!("{} に出した", path.display());
        Ok(())
    };

    let mut desk = DemoDesk::with_symbols(1, 1.0, 16)?;
    let mut board = Board::new(Settings {
        theme,
        pages: 2,
        exit_by: ExitBy::Button,
        pads: PadUse::Trade,
        close_all: true,
        ..Settings::default()
    })?;

    // 1 ページ目。いくつかの銘柄に、指値が待っている。
    board.update_at(45_000, desk.rows(45_000));
    // 指値は返済の売りだけ（買い増しは、デモの相手が断る）。
    for at in [
        (0, Side::Sell, 2),
        (3, Side::Sell, 3),
        (5, Side::Sell, 3),
        (10, Side::Sell, 3),
    ] {
        limit(&mut desk, &mut board, at, 45_000);
    }
    board.update_at(49_800, desk.rows(49_800));
    limit(&mut desk, &mut board, (6, Side::Sell, 2), 49_800);
    board.update_at(50_000, desk.rows(50_000));
    save("1-page-1", &board, 50_000)?;

    // 2 ページ目を見ている間に、1 ページ目の銘柄の損が 3% に来た。上の端の帯で知らせる。
    board.turn(true, 50_100);
    board.update_at(51_000, desk.rows(51_000));
    desk.press(2, 52_000)?;
    board.update_at(52_100, desk.rows(52_100));
    board.update_at(53_400, desk.rows(53_400));
    save("2-other-page", &board, 53_500)?;

    // Record のボタンを押している間。
    board.turn(false, 56_000);
    board.update_at(57_000, desk.rows(57_000));
    let push = Message::ControlChange {
        number: RECORD_BUTTON,
        value: 127,
    };
    board.on_message(57_000, &push);
    save("3-emergency", &board, 57_500)?;

    // 1 秒たって、効いた。
    board.tick(58_000);
    let done = desk.close_all(58_000)?;
    board.announce(58_000, true, done);
    board.update_at(58_100, desk.rows(58_100));
    save("4-closing-all", &board, 58_200)?;
    println!("フォント: {font_path}");
    Ok(())
}
