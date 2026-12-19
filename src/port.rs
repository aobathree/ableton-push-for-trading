//! Push 2 の口（MIDI と、表示の USB）を開く。**実機に触る部分。**
//!
//! 口を開くだけでは、Push 2 には何も送らない。送るのは、返したものを使う側。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use midir::{Ignore, MidiInput, MidiInputConnection, MidiOutput, MidiOutputConnection};
use nusb::MaybeFuture;
use nusb::transfer::{Bulk, Out, TransferError};

use crate::frame::{Frame, HEADER};

/// 口 1（Live port）の名前。Windows も macOS も、実機で確かめた。
pub const PORT_NAME: &str = if cfg!(windows) {
    "Ableton Push 2"
} else {
    "Ableton Push 2 Live Port"
};

/// USB のベンダーの番号。
pub const VENDOR_ID: u16 = 0x2982;
/// USB のプロダクトの番号。
pub const PRODUCT_ID: u16 = 0x1967;
/// 表示の口のインターフェース。
pub const DISPLAY_INTERFACE: u8 = 0;
/// 表示の口の、出口のエンドポイント。
pub const DISPLAY_ENDPOINT: u8 = 0x01;

/// 届いたもの。口を開いてからの時間と、バイト列。
pub type Received = (Duration, Vec<u8>);

/// 口 1 の入口を開く。届いたものは、開いてからの時間と一緒に受け口に入る。
///
/// # Errors
///
/// 入口が無い、開けないとき。
pub fn open_input() -> Result<(MidiInputConnection<()>, mpsc::Receiver<Received>), String> {
    let mut midi_in =
        MidiInput::new("push-trading").map_err(|e| format!("MIDI を使えない: {e}"))?;
    midi_in.ignore(Ignore::None);
    let port = midi_in
        .ports()
        .into_iter()
        .find(|p| midi_in.port_name(p).is_ok_and(|n| n == PORT_NAME))
        .ok_or_else(|| format!("入口「{PORT_NAME}」が無い"))?;
    let (tx, rx) = mpsc::channel();
    let start = Instant::now();
    let conn = midi_in
        .connect(
            &port,
            "push2-in",
            move |_, bytes, _| {
                let _ = tx.send((start.elapsed(), bytes.to_vec()));
            },
            (),
        )
        .map_err(|e| format!("入口「{PORT_NAME}」を開けない: {e}"))?;
    Ok((conn, rx))
}

/// 口 1 の出口を開く。
///
/// # Errors
///
/// 出口が無い、開けないとき。
pub fn open_output() -> Result<MidiOutputConnection, String> {
    let midi_out = MidiOutput::new("push-trading").map_err(|e| format!("MIDI を使えない: {e}"))?;
    let port = midi_out
        .ports()
        .into_iter()
        .find(|p| midi_out.port_name(p).is_ok_and(|n| n == PORT_NAME))
        .ok_or_else(|| format!("出口「{PORT_NAME}」が無い"))?;
    midi_out
        .connect(&port, "push2-out")
        .map_err(|e| format!("出口「{PORT_NAME}」を開けない: {e}"))
}

/// コマの途中で送信が止まり、Push 2 がまだ USB に見えている。
///
/// 半端なコマの続きに新しいコマを送るのは、仕様書に無い形。
/// そのため、Push 2 が一度 USB から消える（電源を入れ直す、挿し直す）のを見るまで、表示の口を開かない。
static HALF_FRAME: AtomicBool = AtomicBool::new(false);

/// 表示の口。
pub struct Display {
    endpoint: nusb::Endpoint<Bulk, Out>,
}

impl Display {
    /// 表示の口を開く。
    ///
    /// # Errors
    ///
    /// Push 2 が USB に見えない、口をつかめない、前のコマが途中で止まったままのとき。
    pub fn open() -> Result<Display, String> {
        let found = nusb::list_devices()
            .wait()
            .map_err(|e| format!("USB の一覧を読めない: {e}"))?
            .find(|d| d.vendor_id() == VENDOR_ID && d.product_id() == PRODUCT_ID);
        let Some(info) = found else {
            HALF_FRAME.store(false, Ordering::Relaxed);
            return Err("Push 2 が USB に見えない".to_string());
        };
        if HALF_FRAME.load(Ordering::Relaxed) {
            return Err(
                "前の絵が途中で止まったまま。Push 2 の電源を入れ直す（切って 3 秒ほど待つ）"
                    .to_string(),
            );
        }
        let device = info
            .open()
            .wait()
            .map_err(|e| format!("Push 2 の USB を開けない: {e}"))?;
        let interface = device
            .claim_interface(DISPLAY_INTERFACE)
            .wait()
            .map_err(|e| format!("表示の口をつかめない（ほかのプログラムが使っているか）: {e}"))?;
        let endpoint = interface
            .endpoint::<Bulk, Out>(DISPLAY_ENDPOINT)
            .map_err(|e| format!("表示の口を開けない: {e}"))?;
        Ok(Display { endpoint })
    }

    /// 1 コマ送る。転送が 1 つでも失敗したら、そこでやめる。コマの続きは送らない。
    ///
    /// # Errors
    ///
    /// 転送が失敗したとき。このあとは、この口を使わない。
    pub fn send(&mut self, frame: &Frame) -> Result<(), String> {
        let timeout = Duration::from_secs(1);
        for part in std::iter::once(&HEADER[..]).chain(frame.chunks()) {
            if let Err(e) = self
                .endpoint
                .transfer_blocking(part.to_vec().into(), timeout)
                .into_result()
            {
                if e != TransferError::Disconnected {
                    HALF_FRAME.store(true, Ordering::Relaxed);
                }
                return Err(format!("絵を送れない: {e}"));
            }
        }
        Ok(())
    }
}
