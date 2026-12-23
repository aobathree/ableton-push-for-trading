//! Ableton Push 2 を、複数銘柄の裁量取引の操作盤にする部品。Ableton Live は使わない。
//!
//! **このクレートだけでは、本物の注文は出ない。** 取引の相手は [`desk::Desk`] を実装して渡す。
//!
//! **実機に触らない部分**（Push 2 が無くてもテストできる）:
//! - [`desk`] — 盤面と取引の相手のつなぎ目。
//! - [`board4`] — 4 銘柄の盤面。押しの読み方、ランプ、表示の絵。
//! - [`board8`] — 16 銘柄までの盤面。8 銘柄ずつ 2 ページ。パッドで指値、長押しで全銘柄返済。
//! - [`demo`] — 架空の 4 銘柄（16 銘柄まで選べる）の 1 日（デモの相手）。
//! - [`frame`] — 表示に送る 1 コマを作る。
//! - [`text`] — 絵に文字を描く。
//! - [`lamp`] — ランプの指示を作る。
//! - [`midi`] — Push 2 から届く MIDI を読む。
//!
//! **実機に触る部分**:
//! - [`port`] — MIDI の口と、表示の USB の口を開く。
//! - [`board4::run`]・[`board8::run`] — 盤面を Push 2 につないで回す（文字の画面だけでも回る）。

pub mod board4;
pub mod board8;
pub mod demo;
pub mod desk;
pub mod frame;
pub mod lamp;
pub mod midi;
pub mod port;
pub mod text;
