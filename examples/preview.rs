//! 表示とパッドを、1 枚の絵（BMP）に出す。**Push 2 には触らない。**
//!
//! ```text
//! cargo run --example preview -- 出す先のフォルダ [christmas|standard]
//! ```
//!
//! `board-場面.bmp` が場面の数だけできる。上が表示（960×160）、下がパッド 8×8。
//! 点滅しているパッドは、右下半分を消した三角で描く。パッドの色は仕様書の値から作ったもので、実機の見え方とは違う。

use std::path::Path;

use push_trading::board4::{Board, PnlColors, Settings, Theme};
use push_trading::demo::DemoDesk;
use push_trading::desk::{Desk, Phase, Row};
use push_trading::frame::{HEIGHT, WIDTH};
use push_trading::lamp::{Lamp, pad_note};
use push_trading::text::Font;

const PAD_HEIGHT: usize = 56;
const TALL: usize = HEIGHT + 16 + PAD_HEIGHT * 8;

type Rgb = [u8; 3];

/// 画面で見分けられるように、暗い灰だけは仕様書の値（20・64）より明るくしてある。
fn pad_color(value: u8) -> Rgb {
    match value {
        122 => [235, 235, 235],
        123 => [125, 125, 125],
        124 => [62, 62, 62],
        125 => [0, 60, 255],
        126 => [0, 220, 60],
        127 => [255, 20, 20],
        29 => [235, 165, 30],
        32 => [0, 170, 70],
        _ => [18, 18, 18],
    }
}

fn draw(board: &Board, font: &Font, now_ms: u64) -> Vec<Rgb> {
    let mut out = vec![[0u8; 3]; WIDTH * TALL];
    let picture = board.render(font, now_ms);
    for y in 0..HEIGHT {
        for x in 0..WIDTH {
            let c = picture.get(x, y).0;
            let (r, g, b) = (c & 0x1F, (c >> 5) & 0x3F, c >> 11);
            out[y * WIDTH + x] = [(r << 3) as u8, (g << 2) as u8, (b << 3) as u8];
        }
    }
    let lamps = board.lamps_at(now_ms);
    let pad_width = WIDTH / 8;
    for column in 1..=8u8 {
        for row in 1..=8u8 {
            let note = pad_note(column, row).expect("列と段は 1〜8");
            let lamp = lamps.iter().find(|(n, _)| *n == note).expect("64 個").1;
            let (color, blink) = match lamp {
                Lamp::Off => (pad_color(0), false),
                Lamp::Solid(c) => (pad_color(c), false),
                Lamp::Blink(c) => (pad_color(c), true),
            };
            let left = usize::from(column - 1) * pad_width;
            let top = HEIGHT + 16 + usize::from(8 - row) * PAD_HEIGHT;
            for y in 4..PAD_HEIGHT - 4 {
                for x in 5..pad_width - 5 {
                    let dark = blink && x * PAD_HEIGHT + y * pad_width > pad_width * PAD_HEIGHT;
                    let c = if dark { pad_color(0) } else { color };
                    out[(top + y) * WIDTH + left + x] = c;
                }
            }
        }
    }
    out
}

/// 24 ビットの BMP。下の行から、青・緑・赤の順。
fn bmp(pixels: &[Rgb]) -> Vec<u8> {
    let size = 54 + WIDTH * 3 * TALL;
    let mut out = Vec::with_capacity(size);
    out.extend_from_slice(b"BM");
    out.extend_from_slice(&(size as u32).to_le_bytes());
    out.extend_from_slice(&[0; 4]);
    out.extend_from_slice(&54u32.to_le_bytes());
    out.extend_from_slice(&40u32.to_le_bytes());
    out.extend_from_slice(&(WIDTH as i32).to_le_bytes());
    out.extend_from_slice(&(TALL as i32).to_le_bytes());
    out.extend_from_slice(&1u16.to_le_bytes());
    out.extend_from_slice(&24u16.to_le_bytes());
    out.extend_from_slice(&[0; 24]);
    for line in pixels.chunks_exact(WIDTH).rev() {
        out.extend(line.iter().flat_map(|&[r, g, b]| [b, g, r]));
    }
    out
}

/// 見にくくなりやすいものを集めた場面。
fn hard_rows() -> Vec<Row> {
    let row = |code: &str, name: &str, phase, entry10, price10, shares, pnl_yen| Row {
        code: code.into(),
        name: name.into(),
        phase,
        shares,
        entry10: Some(entry10),
        price10,
        pnl_yen: Some(pnl_yen),
        heat: Some([30, 60, 120, 255, 200, 110, 50]),
        note: None,
        limits: Vec::new(),
    };
    let mut rows = vec![
        row(
            "0001",
            "とても長い名前の架空ホールディングス",
            Phase::Holding,
            988_885,
            Some(899_995),
            100,
            -888_900,
        ),
        row(
            "0002",
            "みほん製作所",
            Phase::Holding,
            81_200,
            None,
            100,
            12_000,
        ),
        row(
            "0003",
            "れいだい化学",
            Phase::Holding,
            12_365,
            Some(12_370),
            800,
            400,
        ),
        row(
            "0004",
            "かくう重工",
            Phase::Stopped,
            34_550,
            Some(34_600),
            200,
            1_000,
        ),
    ];
    rows[3].note = Some("建玉の数が合わない".into());
    rows
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let folder = std::env::args()
        .nth(1)
        .ok_or("出す先のフォルダを渡す（例: target）")?;
    let theme = match std::env::args().nth(2).as_deref() {
        None | Some("christmas") => Theme::Christmas,
        Some("standard") => Theme::Standard,
        Some(v) => return Err(format!("配色は christmas か standard: {v}").into()),
    };
    let settings = Settings {
        theme,
        ..Settings::default()
    };
    let (font, font_path) = Font::load_default()?;
    let save = |name: &str, board: &Board, now_ms: u64| -> Result<(), std::io::Error> {
        let path = Path::new(&folder).join(format!("board-{name}.bmp"));
        std::fs::write(&path, bmp(&draw(board, &font, now_ms)))?;
        println!("{} に出した", path.display());
        Ok(())
    };

    // デモの 1 日から。
    let mut desk = DemoDesk::new(1, 1.0)?;
    let mut board = Board::new(settings)?;
    board.update(desk.rows(5_000));
    desk.press(3, 5_000)?;
    board.update(desk.rows(6_000));
    save("1-before-open", &board, 6_000)?;
    board.update(desk.rows(16_000));
    save("2-waiting", &board, 16_000)?;
    board.update(desk.rows(50_000));
    save("3-holding", &board, 50_000)?;
    desk.press(0, 70_000)?;
    desk.press(2, 72_000)?;
    board.update(desk.rows(72_200));
    save("4-closing", &board, 72_200)?;

    let mut hard = Board::new(settings)?;
    hard.update(hard_rows());
    hard.notice(2, 0, "押しが弱い（18）".into());
    save("5-hard", &hard, 100)?;

    let mut red = Board::new(Settings {
        colors: PnlColors::GainRed,
        ..settings
    })?;
    red.update(DemoDesk::new(1, 1.0)?.rows(50_000));
    save("6-gain-red", &red, 50_000)?;

    // 全部終わったあと。上の端の印と、いちばん上の段の灯りだけが動く。
    desk.press(1, 80_000)?;
    board.update(desk.rows(85_000));
    save("7-all-done", &board, 85_000)?;

    // Push 2 から何も届いていないとき。上の端の赤い帯。
    red.set_silent(true);
    save("8-silent", &red, 50_000)?;
    println!("フォント: {font_path}");
    Ok(())
}
