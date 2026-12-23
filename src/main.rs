//! 盤面のデモと、Push 2 のつながりを見る小さなコマンド。**本物の注文は、どこにも出ない。**

mod demo16_run;
mod demo_run;

use std::error::Error;
use std::str::FromStr;
use std::time::Duration;

use midir::{MidiInput, MidiOutput};
use nusb::MaybeFuture;
use push_trading::board4::{Options, PnlColors, Settings, Theme, View};
use push_trading::board8;
use push_trading::lamp;
use push_trading::port::{PRODUCT_ID, VENDOR_ID, open_output};

const HELP: &str = "\
push-trading <すること> [--オプション 値]

  demo                          架空の 4 銘柄の 1 日を、約 2 分で流す（紙の上だけ。外と通信しない）
    [--view push2|text]           push2 = Push 2 の表示とパッド（既定）、text = 文字の画面だけ（1〜4 がボタン）
    [--speed 1]                   速さ（0.1〜100）
    [--seed 1]                    値動きの種。同じ数字なら、いつも同じ 1 日
    [--min-velocity 25]           これより弱い押しは捨てる（1〜127）
    [--theme christmas|standard]  配色。クリスマス（既定）か、ふだん使いか
    [--colors loss-red|gain-red]  赤を損に使う（既定）か、益に使うか
    [--font パス]                 表示に使うフォント（日本語が出るもの）
  demo16                        架空の 16 銘柄の 1 日を、約 2 分で流す（紙の上だけ。外と通信しない）
                                  8 銘柄ずつ 2 ページ。Push 2 の Page 左・Page 右のボタンで替える
    [--view push2|text]           text の画面では、1〜8 = 銘柄のボタン、[ ] = ページ替え、Tab = 指値の列を選ぶ、
                                  a s d f = 指値の売り（遠→近）、z x c v = 指値の買い（近→遠）、! = 全銘柄返済
    [--symbols 16]                銘柄の数（1〜16）。8 までなら 1 ページ
    [--pads trade|board]          パッドを押すと何が起きるか。trade = 指値（既定）。上の 4 段が売り（返済だけ）、
                                  下の 4 段が買い（デモでは断る）。もう一度押すと取り消し。board = 板を見るだけ
    [--exit button|pad]           銘柄のボタンの場所。button = 表示のすぐ下のボタン（既定）
                                  pad = いちばん下の段のパッド（--pads board のときだけ。そのときの既定）
    [--close-all on|off]          on = 左下の Record のボタンを 1 秒押し続けると、全銘柄を返済（既定）
    [--board bars|sides|levels]   板の見え方。真ん中から伸びる棒（既定）、売り買いの色分け、明るさだけ
    [--sell-pad 46] [--buy-pad 52]   板の売りと買いの色の番号（1〜125。palette で見て選ぶ）
    [--pnl-lamps on|off]          表示のすぐ下のボタンで、益か損かを出す（既定は on）
    [--theme standard|christmas]  配色。ふだん使い（既定）か、クリスマスか
    --speed、--seed、--min-velocity、--colors、--font は demo と同じ
  ports                         MIDI の口の名前と、表示の口が見えるかを出す（何も送らない）
  palette [--page 1|2]          色見本。パッド 64 個に色の番号を並べる。1 = 0〜63（既定）、2 = 64〜127
  off                           ランプを全部消す
  help                          この一覧を出す
";

type Result<T> = std::result::Result<T, Box<dyn Error>>;

fn main() {
    if let Err(e) = run(std::env::args().skip(1).collect()) {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

/// `--名前 値` の並び。
struct Args(Vec<(String, String)>);

impl Args {
    /// 知らない名前、2 回目の名前、値の無い名前は断る（何も送らない）。
    fn parse(raw: &[String], known: &[&str]) -> Result<Args> {
        let mut out: Vec<(String, String)> = Vec::new();
        let mut raw = raw.iter();
        while let Some(arg) = raw.next() {
            let name = arg
                .strip_prefix("--")
                .filter(|n| known.contains(n))
                .ok_or_else(|| format!("使えない引数: {arg}（一覧は push-trading help）"))?;
            if out.iter().any(|(n, _)| n == name) {
                return Err(format!("--{name} が 2 回ある").into());
            }
            let value = raw.next().ok_or_else(|| format!("--{name} に値が無い"))?;
            out.push((name.to_string(), value.clone()));
        }
        Ok(Args(out))
    }

    fn text(&self, name: &str) -> Option<&str> {
        self.0
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    fn get<T: FromStr>(&self, name: &str, default: T) -> Result<T> {
        self.text(name).map_or(Ok(default), |v| {
            v.parse()
                .map_err(|_| format!("--{name} の値が読めない: {v}").into())
        })
    }
}

fn run(raw: Vec<String>) -> Result<()> {
    let (command, rest) = raw
        .split_first()
        .map_or(("help", &[][..]), |(c, r)| (c.as_str(), r));
    match command {
        "demo" => {
            let args = Args::parse(
                rest,
                &[
                    "view",
                    "speed",
                    "seed",
                    "min-velocity",
                    "theme",
                    "colors",
                    "font",
                ],
            )?;
            let options = Options {
                view: match args.text("view") {
                    None | Some("push2") => View::Push2,
                    Some("text") => View::Text,
                    Some(v) => return Err(format!("--view は push2 か text: {v}").into()),
                },
                settings: Settings {
                    min_velocity: args.get("min-velocity", Settings::default().min_velocity)?,
                    colors: match args.text("colors") {
                        None | Some("loss-red") => PnlColors::LossRed,
                        Some("gain-red") => PnlColors::GainRed,
                        Some(v) => {
                            return Err(format!("--colors は loss-red か gain-red: {v}").into());
                        }
                    },
                    theme: match args.text("theme") {
                        None | Some("christmas") => Theme::Christmas,
                        Some("standard") => Theme::Standard,
                        Some(v) => {
                            return Err(format!("--theme は christmas か standard: {v}").into());
                        }
                    },
                    ..Settings::default()
                },
                font: args.text("font").map(Into::into),
                ..Options::default()
            };
            demo_run::run(options, args.get("seed", 1)?, args.get("speed", 1.0)?)
        }
        "demo16" => {
            let args = Args::parse(rest, &DEMO16_ARGS)?;
            demo16_run::run(
                demo16_options(&args)?,
                args.get("seed", 1)?,
                args.get("speed", 1.0)?,
                args.get("symbols", 16)?,
            )
        }
        "ports" => {
            Args::parse(rest, &[])?;
            ports()
        }
        "palette" => {
            let page = Args::parse(rest, &["page"])?.get("page", 1)?;
            let messages = lamp::palette(page).ok_or("--page は 1 か 2")?;
            send(&messages)?;
            println!("パッドに出した色の番号（見たままの並び）:");
            for line in messages.chunks(8).rev() {
                let numbers: Vec<String> = line.iter().map(|m| format!("{:>4}", m[2])).collect();
                println!("{}", numbers.concat());
            }
            println!("消すのは push-trading off");
            Ok(())
        }
        "off" => {
            Args::parse(rest, &[])?;
            send(&lamp::all_off())
        }
        "help" | "--help" | "-h" => {
            print!("{HELP}");
            Ok(())
        }
        other => Err(format!("知らないコマンド: {other}（一覧は push-trading help）").into()),
    }
}

/// `demo16` の引数。
const DEMO16_ARGS: [&str; 15] = [
    "speed",
    "seed",
    "symbols",
    "view",
    "min-velocity",
    "theme",
    "colors",
    "pnl-lamps",
    "board",
    "exit",
    "pads",
    "close-all",
    "sell-pad",
    "buy-pad",
    "font",
];

/// `demo16` の盤面の引数を読む。
fn demo16_options(args: &Args) -> Result<board8::Options> {
    let pads = match args.text("pads") {
        None | Some("trade") => board8::PadUse::Trade,
        Some("board") => board8::PadUse::Board,
        Some(v) => return Err(format!("--pads は trade か board: {v}").into()),
    };
    Ok(board8::Options {
        view: match args.text("view") {
            None | Some("push2") => board8::View::Push2,
            Some("text") => board8::View::Text,
            Some(v) => return Err(format!("--view は push2 か text: {v}").into()),
        },
        settings: board8::Settings {
            min_velocity: args.get("min-velocity", board8::Settings::default().min_velocity)?,
            colors: match args.text("colors") {
                None | Some("loss-red") => board8::PnlColors::LossRed,
                Some("gain-red") => board8::PnlColors::GainRed,
                Some(v) => return Err(format!("--colors は loss-red か gain-red: {v}").into()),
            },
            theme: match args.text("theme") {
                None | Some("standard") => board8::Theme::Standard,
                Some("christmas") => board8::Theme::Christmas,
                Some(v) => return Err(format!("--theme は standard か christmas: {v}").into()),
            },
            pnl_lamps: match args.text("pnl-lamps") {
                None | Some("on") => true,
                Some("off") => false,
                Some(v) => return Err(format!("--pnl-lamps は on か off: {v}").into()),
            },
            heat_view: match args.text("board") {
                Some("levels") => board8::HeatView::Levels,
                Some("sides") => board8::HeatView::Sides,
                None | Some("bars") => board8::HeatView::Bars,
                Some(v) => return Err(format!("--board は levels か sides か bars: {v}").into()),
            },
            pads,
            close_all: match args.text("close-all") {
                None | Some("on") => true,
                Some("off") => false,
                Some(v) => return Err(format!("--close-all は on か off: {v}").into()),
            },
            exit_by: match args.text("exit") {
                // パッドで売り買いをするなら、銘柄のボタンは表示のすぐ下。
                None if pads == board8::PadUse::Trade => board8::ExitBy::Button,
                None | Some("pad") => board8::ExitBy::Pad,
                Some("button") => board8::ExitBy::Button,
                Some(v) => return Err(format!("--exit は pad か button: {v}").into()),
            },
            sell_pad: args.get("sell-pad", board8::Settings::default().sell_pad)?,
            buy_pad: args.get("buy-pad", board8::Settings::default().buy_pad)?,
            ..board8::Settings::default()
        },
        font: args.text("font").map(Into::into),
        ..board8::Options::default()
    })
}

fn send(messages: &[[u8; 3]]) -> Result<()> {
    let mut out = open_output()?;
    for m in messages {
        out.send(m)?;
        std::thread::sleep(Duration::from_millis(2));
    }
    // 口を閉じる前に、少し待つ。
    std::thread::sleep(Duration::from_millis(50));
    Ok(())
}

fn ports() -> Result<()> {
    let midi_in = MidiInput::new("push-trading")?;
    for p in midi_in.ports() {
        println!("入口: {}", midi_in.port_name(&p)?);
    }
    let midi_out = MidiOutput::new("push-trading")?;
    for p in midi_out.ports() {
        println!("出口: {}", midi_out.port_name(&p)?);
    }
    let seen = nusb::list_devices()
        .wait()?
        .any(|d| d.vendor_id() == VENDOR_ID && d.product_id() == PRODUCT_ID);
    println!(
        "表示の口（USB {VENDOR_ID:04x}:{PRODUCT_ID:04x}）: {}",
        if seen { "見える" } else { "見えない" }
    );
    Ok(())
}
