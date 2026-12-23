//! `push-trading demo16`: 16 銘柄の盤面を、架空の銘柄で動かすデモ（2 ページ、パッドで指値、長押しで全銘柄返済）。
//!
//! **紙の上だけ。本物の注文は、どこにも出ない。外とも通信しない。**
//! `--view push2`（既定）なら Push 2 に送る。`--view text` なら、Push 2 の口は開かない。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use push_trading::board8::{
    End, ExitBy, MAX_ROWS, Options, PadUse, RunError, Theme, View, percent_text, phase_text,
    pnl_bp, run as run_board,
};
use push_trading::board8::{price_text, yen_text};
use push_trading::demo::DemoDesk;
use push_trading::desk::{Desk, LimitAnswer, Row, Side};

use crate::Result;

/// 1 日が終わったら、止める合図を出す相手。
struct Ending {
    desk: DemoDesk,
    stop: Arc<AtomicBool>,
}

impl Desk for Ending {
    fn rows(&mut self, now_ms: u64) -> Vec<Row> {
        let rows = self.desk.rows(now_ms);
        if self.desk.finished() {
            self.stop.store(true, Ordering::Relaxed);
        }
        rows
    }

    fn press(&mut self, slot: usize, now_ms: u64) -> std::result::Result<(), String> {
        self.desk.press(slot, now_ms)
    }

    fn limit(
        &mut self,
        slot: usize,
        side: Side,
        level: u8,
        now_ms: u64,
    ) -> std::result::Result<LimitAnswer, String> {
        self.desk.limit(slot, side, level, now_ms)
    }

    fn close_all(&mut self, now_ms: u64) -> std::result::Result<String, String> {
        self.desk.close_all(now_ms)
    }
}

pub fn run(mut options: Options, seed: u64, speed: f64, symbols: usize) -> Result<()> {
    let desk = DemoDesk::with_symbols(seed, speed, symbols)?;
    options.settings.pages = symbols.div_ceil(MAX_ROWS);
    println!(
        "push-trading demo16  架空の {symbols} 銘柄のデモ（紙の上だけ。本物の注文は、どこにも出ない）"
    );
    println!("種 {seed}、速さ {speed}。1 日は約 {:.0} 秒", 118.0 / speed);
    let close = match options.settings.theme {
        Theme::Standard => "緑",
        Theme::Christmas => "赤",
    };
    match options.settings.exit_by {
        ExitBy::Pad => println!(
            "ボタンは、銘柄ごとに、いちばん下の段のパッド 1 つ。上の 7 段は板。白 = 押すと見送り、{close} = 押すと返済"
        ),
        ExitBy::Button if options.settings.pads == PadUse::Trade => println!(
            "ボタンは、銘柄ごとに、表示のすぐ下のボタン 1 つ。白 = 押すと見送り、益か損の色 = 押すと成行で返済。パッドは 8 段とも板"
        ),
        ExitBy::Button => println!(
            "ボタンは、銘柄ごとに、表示のすぐ下のボタン 1 つ。パッドは 8 段とも板で、押しても何も起きない。白 = 押すと見送り、益か損の色 = 押すと返済"
        ),
    }
    if options.settings.pads == PadUse::Trade {
        println!(
            "パッドは指値（持っている間だけ）。上の 4 段が売り（返済だけ）。下の 4 段の買いは、買い増しになるので断る"
        );
        println!(
            "真ん中の 2 段が最良気配、外へ 0.5%・1.5%・3%。待っている段は白く点滅する。もう一度押すと取り消し"
        );
        if options.view == View::Text {
            println!("Tab で列を選ぶ。a s d f = 売りの遠→近、z x c v = 買いの近→遠");
        }
    }
    if options.settings.pages > 1 {
        match options.view {
            View::Push2 => println!(
                "8 銘柄ずつ、{} ページ。Push 2 の Page 左・Page 右のボタンで替える",
                options.settings.pages
            ),
            View::Text => println!(
                "8 銘柄ずつ、{} ページ。[ と ]（か左右の矢印）で替える",
                options.settings.pages
            ),
        }
    }
    if options.settings.close_all {
        match options.view {
            View::Push2 => println!(
                "緊急時の全銘柄返済: 左下の Record のボタン（赤い丸）を 1 秒押し続ける。指値を全部消して、全部の玉を成行で返す"
            ),
            View::Text => {
                println!("緊急時の全銘柄返済: ! のキー（指値を全部消して、全部の玉を成行で返す）")
            }
        }
    }
    println!("q で終わる");
    options.keys = true;
    options.start = Instant::now();
    let mut desk = Ending {
        desk,
        stop: options.stop.clone(),
    };

    let mut connected_once = false;
    let end = loop {
        match run_board(&mut desk, &options) {
            Ok(end) => break end,
            // 初めからつながらないなら、理由を出して終わる。途中で抜けたら、つなぎ直す。
            Err(e) if matches!(e, RunError::Lost(_)) || (connected_once && e.can_retry()) => {
                connected_once = true;
                println!("{e}。1 秒ごとにつなぎ直す（やめるのは Ctrl+C）");
                std::thread::sleep(Duration::from_secs(1));
            }
            Err(e) => {
                let hint = if options.view == View::Push2 && e.can_retry() {
                    "\nPush 2 なしで見るなら: push-trading demo16 --view text"
                } else {
                    ""
                };
                return Err(format!("{e}{hint}").into());
            }
        }
    };

    println!();
    println!(
        "デモを終えた（{}）",
        match end {
            End::Stopped => "1 日が終わった",
            End::Quit => "キーで終えた",
        }
    );
    let now_ms = u64::try_from(options.start.elapsed().as_millis())?;
    for row in desk.rows(now_ms) {
        println!(
            "  {} {}: {}。建値 {} 円、{} 株、損益 {} 円（{}）",
            row.code,
            row.name,
            phase_text(row.phase),
            row.entry10.map_or("-".to_string(), price_text),
            row.shares,
            row.pnl_yen.map_or("-".to_string(), yen_text),
            pnl_bp(&row).map_or("-".to_string(), percent_text),
        );
    }
    Ok(())
}
