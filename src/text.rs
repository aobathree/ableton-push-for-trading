//! 手元の絵に文字を描く。口には触らない。
//!
//! Push 2 には、文字を出す仕組みが無い。文字はこちらで絵にする。
//!
//! **フォントのファイルは、このリポジトリに置かない。** 動かす箱に入っているものを、動かすときに読む。
//! 既定は [`DEFAULT_FONTS`] を上から探す。別のものを使うなら、パスを渡す。

use std::path::Path;

use crate::frame::{Color, Picture};

/// 既定で探すフォント（上から）。日本語が出るもの。
#[cfg(windows)]
pub const DEFAULT_FONTS: &[&str] = &[
    r"C:\Windows\Fonts\BIZ-UDGothicR.ttc",
    r"C:\Windows\Fonts\meiryo.ttc",
    r"C:\Windows\Fonts\msgothic.ttc",
];
/// 既定で探すフォント（上から）。日本語が出るもの。
/// 1 つ目は、Mac で日本語が出ることを確かめた。2 つ目と 3 つ目は、確かめていない。
#[cfg(not(windows))]
pub const DEFAULT_FONTS: &[&str] = &[
    "/System/Library/Fonts/ヒラギノ角ゴシック W3.ttc",
    "/System/Library/Fonts/Hiragino Sans GB.ttc",
    "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
];

/// 文字を描くためのフォント。
pub struct Font {
    inner: fontdue::Font,
}

impl Font {
    /// フォントのファイルの中身から作る。`.ttc` は、中の 1 つ目を使う。
    pub fn from_bytes(data: Vec<u8>) -> Result<Font, String> {
        fontdue::Font::from_bytes(data, fontdue::FontSettings::default())
            .map(|inner| Font { inner })
            .map_err(|e| format!("フォントとして読めない: {e}"))
    }

    /// フォントのファイルを読む。
    pub fn load(path: &Path) -> Result<Font, String> {
        let data = std::fs::read(path)
            .map_err(|e| format!("フォントを読めない: {}: {e}", path.display()))?;
        Font::from_bytes(data)
    }

    /// [`DEFAULT_FONTS`] を上から探して、最初に読めたものを使う。読めたパスも返す。
    pub fn load_default() -> Result<(Font, &'static str), String> {
        DEFAULT_FONTS
            .iter()
            .find_map(|p| Font::load(Path::new(p)).ok().map(|f| (f, *p)))
            .ok_or_else(|| {
                format!(
                    "日本語のフォントが見つからない（探したもの: {}）。--font でパスを渡す",
                    DEFAULT_FONTS.join("、")
                )
            })
    }

    /// 描いたときの横幅（ドット）。
    pub fn width(&self, text: &str, px: f32) -> usize {
        text.chars()
            .map(|c| self.inner.metrics(c, px).advance_width)
            .sum::<f32>()
            .ceil() as usize
    }

    /// 文字を描く。`x`・`y` は行の左上。表示の外にはみ出した分は捨てる。描き終えた右端の x を返す。
    pub fn draw(
        &self,
        picture: &mut Picture,
        x: usize,
        y: usize,
        px: f32,
        color: Color,
        text: &str,
    ) -> usize {
        let ascent = self
            .inner
            .horizontal_line_metrics(px)
            .map_or(px * 0.8, |m| m.ascent);
        let baseline = y as f32 + ascent;
        let mut pen = x as f32;
        for c in text.chars() {
            let (m, bitmap) = self.inner.rasterize(c, px);
            let left = pen.round() as i64 + m.xmin as i64;
            let top = baseline.round() as i64 - (m.ymin as i64 + m.height as i64);
            for (i, &alpha) in bitmap.iter().enumerate() {
                if alpha == 0 {
                    continue;
                }
                let (gx, gy) = (left + (i % m.width) as i64, top + (i / m.width) as i64);
                if gx < 0 || gy < 0 {
                    continue;
                }
                let (gx, gy) = (gx as usize, gy as usize);
                if gx < crate::frame::WIDTH && gy < crate::frame::HEIGHT {
                    let under = picture.get(gx, gy);
                    picture.set(gx, gy, under.blend(color, alpha));
                }
            }
            pen += m.advance_width;
        }
        pen.ceil() as usize
    }

    /// 右端を `right` に合わせて描く。
    pub fn draw_right(
        &self,
        picture: &mut Picture,
        right: usize,
        y: usize,
        px: f32,
        color: Color,
        text: &str,
    ) {
        let x = right.saturating_sub(self.width(text, px));
        self.draw(picture, x, y, px, color, text);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn broken_font_data_is_an_error() {
        assert!(Font::from_bytes(vec![0, 1, 2, 3]).is_err());
    }

    #[test]
    fn missing_file_is_an_error() {
        assert!(Font::load(Path::new("no-such-font.ttf")).is_err());
    }

    /// 箱にフォントがあるときだけ見る（無い箱では、何も確かめずに通る）。
    #[test]
    fn japanese_text_leaves_dots_when_a_system_font_exists() {
        let Ok((font, _)) = Font::load_default() else {
            return;
        };
        let mut p = Picture::new();
        let end = font.draw(&mut p, 10, 10, 24.0, Color::WHITE, "トヨタ 7203");
        assert!(end > 10 + 24 * 3, "右端 {end}");
        assert_eq!(end, 10 + font.width("トヨタ 7203", 24.0));
        let lit = (0..crate::frame::HEIGHT)
            .flat_map(|y| (0..crate::frame::WIDTH).map(move |x| (x, y)))
            .filter(|&(x, y)| p.get(x, y) != Color::BLACK)
            .collect::<Vec<_>>();
        assert!(lit.len() > 100);
        // 描いた行（上 10、高さ 24 と少し）と、右端までに収まっている。
        assert!(
            lit.iter()
                .all(|&(x, y)| x >= 8 && x <= end + 2 && (6..46).contains(&y))
        );
        // 表示の外に描いても落ちない。
        font.draw(&mut p, 950, 150, 24.0, Color::WHITE, "はみ出す");
    }
}
