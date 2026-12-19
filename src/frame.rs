//! Push 2 の表示に送る 1 コマを作る。USB には触らない。
//!
//! 形は Ableton が公開している仕様書のとおり。実機で、この形の絵が正しく出ることを確かめた。
//!
//! **決まった形のほかのデータを表示の口に送ると、機器が使えなくなることがある**、と仕様書にある。
//! そのため、送るバイト列は [`Frame`] と [`HEADER`] だけにして、長さを固定にしてある。

/// 表示の横のドット数。
pub const WIDTH: usize = 960;
/// 表示の縦のドット数。
pub const HEIGHT: usize = 160;
/// 1 行のバイト数。ドットの 1920 バイトと、詰め物の 128 バイト。
pub const LINE_BYTES: usize = 2048;
/// 1 コマの絵のバイト数。
pub const FRAME_BYTES: usize = LINE_BYTES * HEIGHT;
/// 絵を送るときの 1 かたまり。Ableton の例と同じ 16,384 バイト（512 の倍数）。
pub const CHUNK_BYTES: usize = 16_384;
/// 1 コマの頭。絵とは別の転送で、先に送る。
pub const HEADER: [u8; 16] = [0xFF, 0xCC, 0xAA, 0x88, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];

const PIXEL_BYTES: usize = WIDTH * 2;
const XOR_MASK: [u8; 4] = [0xE7, 0xF3, 0xE7, 0xFF];

const _: () = assert!(FRAME_BYTES == 327_680);
const _: () = assert!(FRAME_BYTES.is_multiple_of(CHUNK_BYTES) && CHUNK_BYTES.is_multiple_of(512));

/// Push 2 のドットの色。16 ビット。下の 5 ビットが赤、次の 6 ビットが緑、上の 5 ビットが青。
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Color(pub u16);

impl Color {
    pub const BLACK: Color = Color(0);
    pub const WHITE: Color = Color::rgb(255, 255, 255);
    pub const RED: Color = Color::rgb(255, 0, 0);
    pub const GREEN: Color = Color::rgb(0, 255, 0);
    pub const BLUE: Color = Color::rgb(0, 0, 255);

    /// 0〜255 の赤・緑・青から作る。下の桁は捨てる。
    pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
        Color((r as u16 >> 3) | ((g as u16 >> 2) << 5) | ((b as u16 >> 3) << 11))
    }

    /// この色の上に `over` を重ねる。`alpha` は 0（そのまま）〜255（`over` だけ）。文字の縁をなめらかにするのに使う。
    pub fn blend(self, over: Color, alpha: u8) -> Color {
        let a = alpha as u32;
        let mix = |under: u16, over: u16| {
            ((under as u32 * (255 - a) + over as u32 * a + 127) / 255) as u16
        };
        let (r, g, b) = (
            mix(self.0 & 0x1F, over.0 & 0x1F),
            mix((self.0 >> 5) & 0x3F, (over.0 >> 5) & 0x3F),
            mix(self.0 >> 11, over.0 >> 11),
        );
        Color(r | (g << 5) | (b << 11))
    }
}

/// 手元の絵。960×160 ドット。
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Picture {
    pixels: Vec<Color>,
}

impl Default for Picture {
    fn default() -> Self {
        Self::new()
    }
}

impl Picture {
    /// 真っ黒の絵。
    pub fn new() -> Self {
        Picture {
            pixels: vec![Color::BLACK; WIDTH * HEIGHT],
        }
    }

    /// 1 ドットを塗る。表示の外は何もしない。左上が (0, 0)。
    pub fn set(&mut self, x: usize, y: usize, color: Color) {
        if x < WIDTH && y < HEIGHT {
            self.pixels[y * WIDTH + x] = color;
        }
    }

    pub fn get(&self, x: usize, y: usize) -> Color {
        self.pixels[y * WIDTH + x]
    }

    /// 四角を塗る。表示の外にはみ出した分は捨てる。
    pub fn fill_rect(&mut self, x: usize, y: usize, w: usize, h: usize, color: Color) {
        for yy in y..(y + h).min(HEIGHT) {
            for xx in x..(x + w).min(WIDTH) {
                self.pixels[yy * WIDTH + xx] = color;
            }
        }
    }

    /// 実機の確かめに使った絵。左から赤・緑・青の帯、外側に白い枠 1 ドット、左上の隅に白い四角（40×40）。
    pub fn test_bars() -> Self {
        let mut p = Picture::new();
        p.fill_rect(0, 0, WIDTH, HEIGHT, Color::WHITE);
        p.fill_rect(1, 1, 319, HEIGHT - 2, Color::RED);
        p.fill_rect(320, 1, 320, HEIGHT - 2, Color::GREEN);
        p.fill_rect(640, 1, 319, HEIGHT - 2, Color::BLUE);
        p.fill_rect(0, 0, 40, 40, Color::WHITE);
        p
    }
}

/// Push 2 に送る形にした 1 コマ。長さはいつも [`FRAME_BYTES`]。
#[derive(Clone, PartialEq, Eq)]
pub struct Frame {
    bytes: Vec<u8>,
}

impl Frame {
    /// 絵を、送る形にする。
    ///
    /// ドットは下位のバイトが先。ドットの 1920 バイトだけを模様と XOR する。詰め物の 128 バイトは 0 のまま。
    pub fn encode(picture: &Picture) -> Frame {
        let mut bytes = vec![0u8; FRAME_BYTES];
        for (row, line) in picture
            .pixels
            .chunks_exact(WIDTH)
            .zip(bytes.chunks_exact_mut(LINE_BYTES))
        {
            let dots = line[..PIXEL_BYTES].chunks_exact_mut(2);
            for ((color, dot), mask) in row.iter().zip(dots).zip(XOR_MASK.chunks_exact(2).cycle()) {
                let [lo, hi] = color.0.to_le_bytes();
                dot[0] = lo ^ mask[0];
                dot[1] = hi ^ mask[1];
            }
        }
        Frame { bytes }
    }

    /// 送るバイト列の全部。
    pub fn bytes(&self) -> &[u8] {
        &self.bytes
    }

    /// 送るときのかたまり。どれも [`CHUNK_BYTES`] バイトで、20 個。
    pub fn chunks(&self) -> impl Iterator<Item = &[u8]> {
        self.bytes.chunks_exact(CHUNK_BYTES)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn color_layout() {
        assert_eq!(Color::RED.0, 0x001F);
        assert_eq!(Color::GREEN.0, 0x07E0);
        assert_eq!(Color::BLUE.0, 0xF800);
        assert_eq!(Color::WHITE.0, 0xFFFF);
    }

    #[test]
    fn blending() {
        assert_eq!(Color::BLACK.blend(Color::WHITE, 0), Color::BLACK);
        assert_eq!(Color::BLACK.blend(Color::WHITE, 255), Color::WHITE);
        assert_eq!(Color::RED.blend(Color::BLUE, 255), Color::BLUE);
        let half = Color::BLACK.blend(Color::WHITE, 128);
        assert_eq!(
            (half.0 & 0x1F, (half.0 >> 5) & 0x3F, half.0 >> 11),
            (16, 32, 16)
        );
    }

    #[test]
    fn frame_has_fixed_length_and_chunks() {
        let f = Frame::encode(&Picture::new());
        assert_eq!(f.bytes().len(), 327_680);
        assert_eq!(f.chunks().count(), 20);
        assert!(f.chunks().all(|c| c.len() == 16_384));
    }

    #[test]
    fn black_picture_is_the_xor_mask_and_zero_padding() {
        let f = Frame::encode(&Picture::new());
        for line in f.bytes().chunks_exact(LINE_BYTES) {
            for quad in line[..PIXEL_BYTES].chunks_exact(4) {
                assert_eq!(quad, [0xE7, 0xF3, 0xE7, 0xFF]);
            }
            assert!(line[PIXEL_BYTES..].iter().all(|&b| b == 0));
        }
    }

    #[test]
    fn pixels_are_little_endian_and_xored() {
        let mut p = Picture::new();
        p.set(0, 0, Color::WHITE); // FF FF ^ E7 F3
        p.set(1, 0, Color::RED); // 1F 00 ^ E7 FF
        p.set(0, 1, Color::BLUE); // 00 F8 ^ E7 F3
        let f = Frame::encode(&p);
        assert_eq!(f.bytes()[..4], [0x18, 0x0C, 0xF8, 0xFF]);
        assert_eq!(f.bytes()[LINE_BYTES..LINE_BYTES + 2], [0xE7, 0x0B]);
    }

    #[test]
    fn test_bars_matches_the_picture_used_on_the_device() {
        let p = Picture::test_bars();
        assert_eq!(p.get(0, 80), Color::WHITE);
        assert_eq!(p.get(959, 80), Color::WHITE);
        assert_eq!(p.get(500, 0), Color::WHITE);
        assert_eq!(p.get(500, 159), Color::WHITE);
        assert_eq!(p.get(39, 39), Color::WHITE);
        assert_eq!(p.get(40, 40), Color::RED);
        assert_eq!(p.get(319, 80), Color::RED);
        assert_eq!(p.get(320, 80), Color::GREEN);
        assert_eq!(p.get(639, 80), Color::GREEN);
        assert_eq!(p.get(640, 80), Color::BLUE);
        assert_eq!(p.get(958, 80), Color::BLUE);
    }

    #[test]
    fn drawing_outside_is_ignored() {
        let mut p = Picture::new();
        p.set(WIDTH, 0, Color::WHITE);
        p.set(0, HEIGHT, Color::WHITE);
        p.fill_rect(950, 150, 100, 100, Color::RED);
        assert_eq!(p.get(959, 159), Color::RED);
        assert_eq!(p.get(949, 159), Color::BLACK);
    }
}
