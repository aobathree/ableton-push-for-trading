//! 盤面のデモと、Push 2 のつながりを見る小さなコマンド。**本物の注文は、どこにも出ない。**

mod demo_run;

use std::error::Error;
use std::str::FromStr;
use std::time::Duration;

use midir::{MidiInput, MidiOutput};
use nusb::MaybeFuture;
use push_trading::board4::{Options, PnlColors, Settings, Theme, View};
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
