//! Push 2 のランプの指示を作る。口には触らない。
//!
//! 番号と形は、Ableton が公開している仕様書から。
//! パッドはノートオン、ボタンはコントロールチェンジ。値が色の番号、チャンネルが光り方。
//!
//! **ここで作れるのは、パッド（ノート 36〜99）と、表にあるボタンの番号への指示だけ。**
//! つまみやペダルの番号には作れない（ランプが無い番号に送らないため）。

/// ランプの種類。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    /// カラー。値は色の番号。
    Color,
    /// 白。値は明るさ。
    White,
}

/// ランプのあるボタン。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Button {
    /// コマンドで打つ名前。
    pub name: &'static str,
    /// コントロールチェンジの番号。
    pub number: u8,
    pub kind: Kind,
}

const fn color(name: &'static str, number: u8) -> Button {
    Button {
        name,
        number,
        kind: Kind::Color,
    }
}

const fn white(name: &'static str, number: u8) -> Button {
    Button {
        name,
        number,
        kind: Kind::White,
    }
}

/// ランプのあるボタンの全部（65 個）。`upper`・`lower` は表示の上下（左から 1〜8）、`scene` はパッドの右の縦（上から 1〜8）。
pub const BUTTONS: [Button; 65] = [
    color("upper1", 102),
    color("upper2", 103),
    color("upper3", 104),
    color("upper4", 105),
    color("upper5", 106),
    color("upper6", 107),
    color("upper7", 108),
    color("upper8", 109),
    color("lower1", 20),
    color("lower2", 21),
    color("lower3", 22),
    color("lower4", 23),
    color("lower5", 24),
    color("lower6", 25),
    color("lower7", 26),
    color("lower8", 27),
    color("scene1", 43),
    color("scene2", 42),
    color("scene3", 41),
    color("scene4", 40),
    color("scene5", 39),
    color("scene6", 38),
    color("scene7", 37),
    color("scene8", 36),
    color("mute", 60),
    color("solo", 61),
    color("stop", 29),
    color("play", 85),
    color("record", 86),
    color("automate", 89),
    white("up", 46),
    white("down", 47),
    white("left", 44),
    white("right", 45),
    white("shift", 49),
    white("select", 48),
    white("delete", 118),
    white("undo", 119),
    white("setup", 30),
    white("user", 59),
    white("tap", 3),
    white("metronome", 9),
    white("octave-up", 55),
    white("octave-down", 54),
    white("page-left", 62),
    white("page-right", 63),
    white("convert", 35),
    white("double-loop", 117),
    white("quantize", 116),
    white("duplicate", 88),
    white("new", 87),
    white("fixed-length", 90),
    white("add-device", 52),
    white("add-track", 53),
    white("device", 110),
    white("browse", 111),
    white("mix", 112),
    white("clip", 113),
    white("master", 28),
    white("repeat", 56),
    white("accent", 57),
    white("scale", 58),
    white("layout", 31),
    white("note", 50),
    white("session", 51),
];

/// 表示のすぐ下のボタン 8 つ（左から）のコントロールチェンジの番号。カラーのランプ。
pub const LOWER_BUTTONS: [u8; 8] = [20, 21, 22, 23, 24, 25, 26, 27];

/// 表示のすぐ下のボタン（左から 0〜7）のランプの指示。点けたまま。色の番号が 0 なら消灯。
pub fn lower_message(index: usize, value: u8) -> Option<[u8; 3]> {
    let number = *LOWER_BUTTONS.get(index)?;
    (value <= 127).then_some([0xB0, number, value])
}

/// Page 左・Page 右のボタンのコントロールチェンジの番号。白のランプ（値は明るさ）。
pub const PAGE_BUTTONS: [u8; 2] = [62, 63];

/// Page のボタン（0 = 左、1 = 右）のランプの指示。明るさが 0 なら消灯。
pub fn page_message(index: usize, value: u8) -> Option<[u8; 3]> {
    let number = *PAGE_BUTTONS.get(index)?;
    (value <= 127).then_some([0xB0, number, value])
}

/// Record のボタン（左下の赤い丸）のコントロールチェンジの番号。カラーのランプ。
pub const RECORD_BUTTON: u8 = 86;

/// Record のボタンのランプの指示。点けたまま。色の番号が 0 なら消灯。
pub fn record_message(value: u8) -> Option<[u8; 3]> {
    (value <= 127).then_some([0xB0, RECORD_BUTTON, value])
}

/// 名前（`shift`、`lower1` など）でボタンを探す。
pub fn button(name: &str) -> Option<Button> {
    BUTTONS.iter().copied().find(|b| b.name == name)
}

/// パッドの場所を、ノート番号にする。列は左から 1〜8、段は下から 1〜8。
pub fn pad_note(column: u8, row: u8) -> Option<u8> {
    ((1..=8).contains(&column) && (1..=8).contains(&row)).then(|| 36 + 8 * (row - 1) + (column - 1))
}

/// 色や明るさの言葉を、値（0〜127）にする。数字（0〜127）もそのまま受ける。
///
/// 名前があるのは、仕様書が「たぶん変えない」としている番号だけ。
pub fn value(kind: Kind, text: &str) -> Option<u8> {
    let named = match (kind, text) {
        (_, "off") => Some(0),
        (Kind::Color, "white") => Some(122),
        (Kind::Color, "lightgray") => Some(123),
        (Kind::Color, "darkgray") => Some(124),
        (Kind::Color, "blue") => Some(125),
        (Kind::Color, "green") => Some(126),
        (Kind::Color, "red") => Some(127),
        (Kind::White, "dim") => Some(16),
        (Kind::White, "on") => Some(48),
        (Kind::White, "bright") => Some(127),
        _ => None,
    };
    named.or_else(|| text.parse().ok().filter(|v| *v <= 127))
}

/// パッドのランプの指示。ノートが 36〜99、値が 0〜127、チャンネルが 0〜15 でなければ `None`。
pub fn pad_message(note: u8, value: u8, channel: u8) -> Option<[u8; 3]> {
    ((36..=99).contains(&note) && value <= 127 && channel <= 15).then_some([
        0x90 | channel,
        note,
        value,
    ])
}

/// ボタンのランプの指示。値が 0〜127、チャンネルが 0〜15 でなければ `None`。
pub fn button_message(button: Button, value: u8, channel: u8) -> Option<[u8; 3]> {
    (value <= 127 && channel <= 15).then_some([0xB0 | channel, button.number, value])
}

/// パッド 1 つのランプ。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lamp {
    Off,
    /// 点けたまま。色の番号。
    Solid(u8),
    /// 色と消灯の点滅。
    Blink(u8),
}

impl Lamp {
    /// このランプにするために送る指示。点滅は、実機で効いた形（色を点けてから、消灯を点滅のチャンネルで）。
    pub fn messages(self, note: u8) -> Vec<[u8; 3]> {
        let m = |value, channel| pad_message(note, value, channel);
        match self {
            Lamp::Off => vec![m(0, 0)],
            Lamp::Solid(c) => vec![m(c, 0)],
            Lamp::Blink(c) => vec![m(c, 0), m(0, 14)],
        }
        .into_iter()
        .flatten()
        .collect()
    }
}

/// パッド 64 個とボタン 65 個を消す指示（チャンネル 0、値 0）。タッチストリップのランプは入らない。
pub fn all_off() -> Vec<[u8; 3]> {
    (36..=99)
        .map(|note| [0x90, note, 0])
        .chain(BUTTONS.iter().map(|b| [0xB0, b.number, 0]))
        .collect()
}

/// 色見本。左下のパッドから右へ、下の段から上へ、色の番号を 64 個ずつ（1 枚め = 0〜63、2 枚め = 64〜127）。
///
/// 仕様書に色が書いてあるのは 0 と 122〜127 だけ。ほかの番号が何色かを、目で見るためのもの。色の表は書き換えない。
pub fn palette(page: u8) -> Option<Vec<[u8; 3]>> {
    let first = match page {
        1 => 0,
        2 => 64,
        _ => return None,
    };
    (0..64).map(|i| pad_message(36 + i, first + i, 0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pad_notes() {
        assert_eq!(pad_note(1, 1), Some(36));
        assert_eq!(pad_note(8, 1), Some(43));
        assert_eq!(pad_note(8, 8), Some(99));
        assert_eq!(pad_note(0, 1), None);
        assert_eq!(pad_note(1, 9), None);
    }

    #[test]
    fn button_numbers_are_unique_and_names_are_unique() {
        for (i, a) in BUTTONS.iter().enumerate() {
            for b in &BUTTONS[i + 1..] {
                assert_ne!(a.number, b.number, "{} と {}", a.name, b.name);
                assert_ne!(a.name, b.name);
            }
        }
    }

    #[test]
    fn no_button_is_an_encoder_or_a_pedal() {
        // つまみ（14、15、71〜79）とペダル（64、69）には、ランプの指示を作らない。
        for b in BUTTONS {
            assert!(
                !matches!(b.number, 14 | 15 | 64 | 69 | 71..=79),
                "{}",
                b.name
            );
        }
    }

    #[test]
    fn lower_buttons_match_the_table() {
        for (i, number) in LOWER_BUTTONS.into_iter().enumerate() {
            assert_eq!(button(&format!("lower{}", i + 1)).unwrap().number, number);
            assert_eq!(lower_message(i, 127), Some([0xB0, number, 127]));
        }
        assert_eq!(lower_message(8, 127), None);
        assert_eq!(lower_message(0, 128), None);
    }

    #[test]
    fn the_record_button_matches_the_table() {
        let b = button("record").unwrap();
        assert_eq!(b.number, RECORD_BUTTON);
        assert_eq!(record_message(127), Some([0xB0, b.number, 127]));
        assert_eq!(record_message(128), None);
    }

    #[test]
    fn page_buttons_match_the_table() {
        for (i, name) in ["page-left", "page-right"].into_iter().enumerate() {
            let b = button(name).unwrap();
            assert_eq!((b.number, b.kind), (PAGE_BUTTONS[i], Kind::White));
            assert_eq!(page_message(i, 48), Some([0xB0, b.number, 48]));
        }
        assert_eq!(page_message(2, 48), None);
        assert_eq!(page_message(0, 128), None);
    }

    #[test]
    fn values() {
        assert_eq!(value(Kind::Color, "red"), Some(127));
        assert_eq!(value(Kind::Color, "off"), Some(0));
        assert_eq!(value(Kind::Color, "5"), Some(5));
        assert_eq!(value(Kind::Color, "128"), None);
        assert_eq!(value(Kind::Color, "dim"), None);
        assert_eq!(value(Kind::White, "on"), Some(48));
        assert_eq!(value(Kind::White, "red"), None);
    }

    #[test]
    fn messages_have_the_documented_shape() {
        let shift = button("shift").unwrap();
        assert_eq!(button_message(shift, 16, 0), Some([0xB0, 0x31, 0x10]));
        assert_eq!(pad_message(36, 127, 0), Some([0x90, 0x24, 0x7F]));
    }

    #[test]
    fn out_of_range_makes_nothing() {
        assert_eq!(pad_message(35, 1, 0), None);
        assert_eq!(pad_message(100, 1, 0), None);
        assert_eq!(pad_message(36, 128, 0), None);
        assert_eq!(pad_message(36, 1, 16), None);
        assert_eq!(pad_message(36, 1, 15), Some([0x9F, 36, 1]));
    }

    #[test]
    fn palette_shows_every_number_once() {
        let (a, b) = (palette(1).unwrap(), palette(2).unwrap());
        assert_eq!(a[0], [0x90, 36, 0]);
        assert_eq!(b[63], [0x90, 99, 127]);
        let values: Vec<u8> = a.iter().chain(&b).map(|m| m[2]).collect();
        assert_eq!(values, (0..=127).collect::<Vec<u8>>());
        assert_eq!(palette(3), None);
    }

    #[test]
    fn all_off_covers_pads_and_buttons_only() {
        let off = all_off();
        assert_eq!(off.len(), 64 + 65);
        assert!(off.iter().all(|m| m[2] == 0));
        assert_eq!(off[0], [0x90, 36, 0]);
        assert_eq!(off[63], [0x90, 99, 0]);
        assert!(off[64..].iter().all(|m| m[0] == 0xB0));
    }
}
