//! `push-trading demo`: 盤面を、架空の 4 銘柄で動かすデモ。
//!
//! **紙の上だけ。本物の注文は、どこにも出ない。外とも通信しない。**
//! `--view push2`（既定）なら Push 2 に送る。`--view text` なら、Push 2 の口は開かない。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use push_trading::board4::{
    End, Options, RunError, Theme, View, percent_text, phase_text, pnl_bp, run as run_board,
};
use push_trading::board4::{price_text, yen_text};
use push_trading::demo::DemoDesk;
use push_trading::desk::{Desk, Row};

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
}

pub fn run(mut options: Options, seed: u64, speed: f64) -> Result<()> {
    let desk = DemoDesk::new(seed, speed)?;
    println!("push-trading demo  架空の 4 銘柄のデモ（紙の上だけ。本物の注文は、どこにも出ない）");
    println!("種 {seed}、速さ {speed}。1 日は約 {:.0} 秒", 118.0 / speed);
    let close = match options.settings.theme {
        Theme::Standard => "緑",
        Theme::Christmas => "赤",
    };
    println!(
        "ボタンは、銘柄ごとに、いちばん下の段のパッド 2 つ。白 = 押すと見送り、{close} = 押すと返済"
    );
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
                    "\nPush 2 なしで見るなら: push-trading demo --view text"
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
