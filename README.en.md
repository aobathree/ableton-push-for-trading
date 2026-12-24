# ableton-push-for-trading

[日本語](README.md)

Rust building blocks and a demo that turn an **Ableton Push 2** into a control surface for discretionary trading:
watch four stocks side by side, and close a position with a single pad press. Ableton Live is not required.
Tested with a real Push 2 on Windows and on macOS (Apple silicon).

**This repository does not place real orders.** The demo uses fictional stocks and a fictional order book.
To connect to a real broker, implement the `Desk` trait yourself (see the [integration guide](docs/broker-integration.md), in Japanese).

![The board while the market is open, in Christmas colors](docs/board-holding.png)

(Display on top, pads below. The display is rendered by the program; the device around it is drawn to look like the real one, so button positions and pad colors differ slightly. The demo uses a Christmas theme by default.)

- **Video**: [the demo running on a Push 2](https://youtube.com/shorts/S37PBC_Cvj4) (YouTube)

## Articles

The motivation, the board design and the internals are described in two articles.
They were first published in Japanese on Qiita; full English translations are on aobathree.com.

| | English (aobathree.com) | Japanese original (Qiita) |
|---|---|---|
| The 4-symbol board | [I Tried Trading with Ableton Push](https://aobathree.com/en/research/ableton-push-trading/) | [Ableton Pushでトレードしてみた](https://qiita.com/aobathree/items/5f0109f57fe4f4afcd55) |
| The 16-symbol board | [Trading with Ableton Push, Part 2](https://aobathree.com/en/research/ableton-push-trading-2/) | [Ableton Pushによるトレード その2](https://qiita.com/aobathree/items/9084bedef5b815bfbdac) |

These are parts 3 and 4 of the four-part series [Trading with MIDI Interfaces](https://aobathree.com/en/research/#midi-trading).
Parts 1 and 2 are about trading by foot with [softstep-for-trading](https://github.com/aobathree/softstep-for-trading).

## Try it

Without a Push 2, in the terminal (`1`–`4` are the buttons, `q` quits):

```bash
cargo run --release -- demo --view text
```

With a Push 2 connected (quit Ableton Live first):

```bash
cargo run --release -- demo
```

## Sixteen stocks

A second board shows 16 stocks on two pages of eight ([design notes](docs/design-16.md), in Japanese):

- The Page buttons switch between the two pages.
- All 64 pads place limit orders: the upper four rows sell, the lower four rows buy. Limit orders only close a position: a long position closes with the upper rows, a short one with the lower rows. They never add to a position. Press again to cancel.
- Hold the Record button for one second to cancel every limit order and close every position at market.

```bash
cargo run --release -- demo16 --view text
```

```bash
cargo run --release -- demo16
```

The first runs without a Push 2, the second with one. `demo16` uses the standard colors by default (`--theme christmas` for the Christmas colors).

These three features were tested with a real Push 2 on Windows (2026-12-22; not yet on a Mac).
**Resting a hand on the pads can place a limit order.** Keep your hands off the pads while they are lit.

Version 0.2.0 added the 16-stock board and a new `limits` field to `Row`. If you implemented `Desk` against 0.1.0, add `limits: Vec::new()` where you build a `Row`.

## The board

- Each stock takes a quarter of the display and the two pad columns below it.
- The bottom pad row is the button: white = skip before the open, red = close the position (green in the standard theme).
- Left column: order book depth (asks above, bids below). Right column: profit and loss meter.
- Two color themes: Christmas (demo default) and `--theme standard`.
- Weak presses and repeats within 0.3 seconds on the same button are ignored. Presses on different stocks all count.
- If USB is unplugged, the board reconnects every second.

The user interface and the documentation are in Japanese.

## Disclaimer

Not investment advice. If you connect this to a real account, you do so at your own risk. MIT licensed, no warranty.

Ableton and Push are trademarks of Ableton AG. This is an independent personal project, not affiliated with, endorsed by, or sponsored by Ableton AG.
It follows the [Push 2 MIDI and display interface](https://github.com/Ableton/push-interface) document published by Ableton.
