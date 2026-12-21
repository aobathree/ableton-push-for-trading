# ableton-push-for-trading

[日本語](README.md)

Rust building blocks and a demo that turn an **Ableton Push 2** into a control surface for discretionary trading:
watch four stocks side by side, and close a position with a single pad press. Ableton Live is not required.
Tested with a real Push 2 on Windows and on macOS (Apple silicon).

**This repository does not place real orders.** The demo uses fictional stocks and a fictional order book.
To connect to a real broker, implement the `Desk` trait yourself (see the [integration guide](docs/broker-integration.md), in Japanese).

![The board while the market is open, in Christmas colors](docs/board-holding.png)

(Display on top, pads below. Rendered by the program; colors on the real device differ slightly. The demo uses a Christmas theme by default.)

- **Article**: [Ableton Pushでトレードしてみた](https://qiita.com/aobathree/items/5f0109f57fe4f4afcd55) (Qiita, in Japanese)
- **Video**: [the demo running on a Push 2](https://youtube.com/shorts/S37PBC_Cvj4) (YouTube)

## Try it

Without a Push 2, in the terminal (`1`–`4` are the buttons, `q` quits):

```bash
cargo run --release -- demo --view text
```

With a Push 2 connected (quit Ableton Live first):

```bash
cargo run --release -- demo
```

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
