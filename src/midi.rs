//! Push 2 から届く MIDI を読む。口には触らない。

/// Push 2 から届いた 1 つのメッセージ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Message<'a> {
    /// パッドを叩いた、つまみやタッチストリップに触れた。強さは 1〜127。
    NoteOn { note: u8, velocity: u8 },
    /// 離した。パッドは本物のノートオフ（`80`）、つまみとタッチストリップは強さ 0 のノートオン（`90 nn 00`）で届く。
    /// どちらもここにまとめる。
    NoteOff { note: u8 },
    /// ボタン（127 = 押した、0 = 離した）、つまみを回した（右へは 1〜63、左へは 127〜64）。
    ControlChange { number: u8, value: u8 },
    /// パッドを押し込んでいる圧力。強く押すと 1 秒に 200 個ほど届く。ボタンとしては読み捨てる。
    ChannelPressure { value: u8 },
    /// パッドごとの圧力（設定を変えたときだけ届く）。
    PolyPressure { note: u8, value: u8 },
    /// タッチストリップの位置。0〜16383。離すと 8192 が届く。
    PitchBend { value: u16 },
    /// 何もしなくても約 0.27 秒ごとに届く `FE`。読み捨てる。
    ActiveSensing,
    /// システムエクスクルーシブ。`F0` から `F7` までの全部。
    SysEx(&'a [u8]),
    /// 上のどれでもないもの。
    Other(&'a [u8]),
}

impl<'a> Message<'a> {
    /// 届いたバイト列を読む。コントロールチェンジは、チャンネル 1 のものだけを読む（Push 2 はチャンネル 1 で出す）。
    pub fn parse(bytes: &'a [u8]) -> Message<'a> {
        match *bytes {
            [0xFE] => Message::ActiveSensing,
            [0xF0, .., 0xF7] => Message::SysEx(bytes),
            [status, a, b] => match status & 0xF0 {
                0x90 if b > 0 => Message::NoteOn {
                    note: a,
                    velocity: b,
                },
                0x80 | 0x90 => Message::NoteOff { note: a },
                0xA0 => Message::PolyPressure { note: a, value: b },
                0xB0 if status == 0xB0 => Message::ControlChange {
                    number: a,
                    value: b,
                },
                0xE0 => Message::PitchBend {
                    value: (a as u16 & 0x7F) | ((b as u16 & 0x7F) << 7),
                },
                _ => Message::Other(bytes),
            },
            [status, a] if status & 0xF0 == 0xD0 => Message::ChannelPressure { value: a },
            _ => Message::Other(bytes),
        }
    }
}

/// パッドのノート番号（36〜99）を、下から数えた段（0〜7）と左から数えた列（0〜7）にする。
pub fn pad_position(note: u8) -> Option<(u8, u8)> {
    (36..=99)
        .contains(&note)
        .then(|| ((note - 36) / 8, (note - 36) % 8))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pad_tap_and_release() {
        assert_eq!(
            Message::parse(&[0x90, 0x24, 0x20]),
            Message::NoteOn {
                note: 36,
                velocity: 32
            }
        );
        assert_eq!(
            Message::parse(&[0x80, 0x24, 0x00]),
            Message::NoteOff { note: 36 }
        );
    }

    #[test]
    fn encoder_touch_release_is_note_on_with_velocity_zero() {
        assert_eq!(
            Message::parse(&[0x90, 0x00, 0x7F]),
            Message::NoteOn {
                note: 0,
                velocity: 127
            }
        );
        assert_eq!(
            Message::parse(&[0x90, 0x00, 0x00]),
            Message::NoteOff { note: 0 }
        );
    }

    #[test]
    fn buttons_and_encoders() {
        assert_eq!(
            Message::parse(&[0xB0, 0x14, 0x7F]),
            Message::ControlChange {
                number: 20,
                value: 127
            }
        );
        assert_eq!(
            Message::parse(&[0xB0, 0x47, 0x01]),
            Message::ControlChange {
                number: 71,
                value: 1
            }
        );
    }

    #[test]
    fn things_to_ignore() {
        assert_eq!(Message::parse(&[0xFE]), Message::ActiveSensing);
        assert_eq!(
            Message::parse(&[0xD0, 0x4B]),
            Message::ChannelPressure { value: 75 }
        );
    }

    #[test]
    fn touch_strip() {
        assert_eq!(
            Message::parse(&[0xE0, 0x00, 0x00]),
            Message::PitchBend { value: 0 }
        );
        assert_eq!(
            Message::parse(&[0xE0, 0x40, 0x7F]),
            Message::PitchBend { value: 16320 }
        );
        assert_eq!(
            Message::parse(&[0xE0, 0x00, 0x40]),
            Message::PitchBend { value: 8192 }
        );
    }

    #[test]
    fn pad_positions() {
        assert_eq!(pad_position(36), Some((0, 0)));
        assert_eq!(pad_position(43), Some((0, 7)));
        assert_eq!(pad_position(99), Some((7, 7)));
        assert_eq!(pad_position(35), None);
        assert_eq!(pad_position(100), None);
        assert_eq!(pad_position(0), None);
    }

    #[test]
    fn short_or_strange_input_does_not_panic() {
        assert_eq!(Message::parse(&[]), Message::Other(&[]));
        assert_eq!(Message::parse(&[0x90]), Message::Other(&[0x90]));
    }
}
