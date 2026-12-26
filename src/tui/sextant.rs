//! High-detail Unicode block graphics renderer for terminals without bitmap protocols
//! (especially **Alacritty**, Windows ConHost, Linux TTY, and SSH sessions).
//!
//! Supports three subpixel packing densities with 24-bit TrueColor (`fg` + `bg`):
//! - [`BlockMode::Sextant`]: Unicode 13.0 Sextant (`2×3` = 6 pixels per cell, `U+1FB00..=U+1FB3B`).
//! - [`BlockMode::Quadrant`]: Unicode Quadrant (`2×2` = 4 pixels per cell).
//! - [`BlockMode::HalfBlock`]: Half-block (`1×2` = 2 pixels per cell, universal fallback).
use image::{DynamicImage, RgbImage, imageops::FilterType};
use ratatui::buffer::Buffer;
use ratatui::layout::Rect;
use ratatui::style::Color;
use ratatui::widgets::Widget;

/// Subpixel block density used to pack RGB pixels into terminal character cells.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum BlockMode {
    /// Unicode 13.0 Sextants (`2×3` = 6 subpixels/cell). Built into Alacritty's GPU shader.
    Sextant,
    /// Unicode Quadrants (`2×2` = 4 subpixels/cell).
    Quadrant,
    /// Classic Half-blocks (`1×2` = 2 subpixels/cell, lossless 2-color cell).
    HalfBlock,
}

impl BlockMode {
    pub const fn subpixels_x(self) -> u32 {
        match self {
            Self::Sextant | Self::Quadrant => 2,
            Self::HalfBlock => 1,
        }
    }

    pub const fn subpixels_y(self) -> u32 {
        match self {
            Self::Sextant => 3,
            Self::Quadrant | Self::HalfBlock => 2,
        }
    }
}

/// A single pre-quantized terminal cell (`symbol` + 24-bit `fg` + `bg`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct StyledCell {
    pub symbol: char,
    pub fg: Color,
    pub bg: Color,
}

/// Pre-rendered grid of terminal cells ready to blit into a `ratatui` [`Buffer`].
#[derive(Clone, Debug)]
pub struct CellGrid {
    pub width: u16,
    pub height: u16,
    pub cells: Vec<StyledCell>,
}

impl CellGrid {
    /// Renders a [`DynamicImage`] scaled to fit `cols × rows` terminal cells using `mode`.
    /// Preserves aspect ratio (`cover`-style center crop so thumbnails fill their card cleanly
    /// without ugly letterbox bars).
    pub fn from_dynamic_image(
        img: &DynamicImage,
        cols: u16,
        rows: u16,
        mode: BlockMode,
    ) -> Self {
        if cols == 0 || rows == 0 {
            return Self {
                width: 0,
                height: 0,
                cells: Vec::new(),
            };
        }
        let target_w = (cols as u32) * mode.subpixels_x();
        let target_h = (rows as u32) * mode.subpixels_y();
        let resized = resize_cover(img, target_w, target_h);
        Self::from_rgb_image(&resized, cols, rows, mode)
    }

    /// Quantizes an already-sized [`RgbImage`] (`cols*sx` × `rows*sy`) into a [`CellGrid`].
    pub fn from_rgb_image(rgb: &RgbImage, cols: u16, rows: u16, mode: BlockMode) -> Self {
        let sx = mode.subpixels_x();
        let sy = mode.subpixels_y();
        let img_w = rgb.width();
        let img_h = rgb.height();
        let raw = rgb.as_raw();
        let mut cells = Vec::with_capacity((cols as usize) * (rows as usize));

        let sample = |px: u32, py: u32| -> [u8; 3] {
            let x = px.min(img_w.saturating_sub(1)) as usize;
            let y = py.min(img_h.saturating_sub(1)) as usize;
            let idx = (y * (img_w as usize) + x) * 3;
            [raw[idx], raw[idx + 1], raw[idx + 2]]
        };

        for row in 0..rows as u32 {
            let y0 = row * sy;
            for col in 0..cols as u32 {
                let x0 = col * sx;
                let cell = match mode {
                    BlockMode::Sextant => {
                        let block = [
                            sample(x0, y0),
                            sample(x0 + 1, y0),
                            sample(x0, y0 + 1),
                            sample(x0 + 1, y0 + 1),
                            sample(x0, y0 + 2),
                            sample(x0 + 1, y0 + 2),
                        ];
                        quantize_sextant(&block)
                    }
                    BlockMode::Quadrant => {
                        let block = [
                            sample(x0, y0),
                            sample(x0 + 1, y0),
                            sample(x0, y0 + 1),
                            sample(x0 + 1, y0 + 1),
                        ];
                        quantize_quadrant(&block)
                    }
                    BlockMode::HalfBlock => {
                        let top = sample(x0, y0);
                        let bot = sample(x0, y0 + 1);
                        StyledCell {
                            symbol: '▀',
                            fg: Color::Rgb(top[0], top[1], top[2]),
                            bg: Color::Rgb(bot[0], bot[1], bot[2]),
                        }
                    }
                };
                cells.push(cell);
            }
        }

        Self {
            width: cols,
            height: rows,
            cells,
        }
    }

    /// Fast direct path from a raw BGRA video frame (such as `libmpv` software render buffer)
    /// into a [`CellGrid`] without allocating an intermediate [`DynamicImage`].
    pub fn from_bgra_frame(
        bgra: &[u8],
        frame_w: u32,
        frame_h: u32,
        cols: u16,
        rows: u16,
        mode: BlockMode,
    ) -> Self {
        if cols == 0 || rows == 0 || frame_w == 0 || frame_h == 0 {
            return Self {
                width: 0,
                height: 0,
                cells: Vec::new(),
            };
        }
        let needed = (frame_w as usize)
            .saturating_mul(frame_h as usize)
            .saturating_mul(4);
        if bgra.len() < needed {
            return Self {
                width: 0,
                height: 0,
                cells: Vec::new(),
            };
        }

        let sx = mode.subpixels_x();
        let sy = mode.subpixels_y();
        let grid_px_w = (cols as u32) * sx;
        let grid_px_h = (rows as u32) * sy;
        let mut cells = Vec::with_capacity((cols as usize) * (rows as usize));

        let sample = |gx: u32, gy: u32| -> [u8; 3] {
            let src_x = ((gx as u64 * frame_w as u64) / grid_px_w as u64)
                .min(frame_w as u64 - 1) as usize;
            let src_y = ((gy as u64 * frame_h as u64) / grid_px_h as u64)
                .min(frame_h as u64 - 1) as usize;
            let idx = (src_y * (frame_w as usize) + src_x) * 4;
            // BGRA -> RGB
            [bgra[idx + 2], bgra[idx + 1], bgra[idx]]
        };

        for row in 0..rows as u32 {
            let y0 = row * sy;
            for col in 0..cols as u32 {
                let x0 = col * sx;
                let cell = match mode {
                    BlockMode::Sextant => {
                        let block = [
                            sample(x0, y0),
                            sample(x0 + 1, y0),
                            sample(x0, y0 + 1),
                            sample(x0 + 1, y0 + 1),
                            sample(x0, y0 + 2),
                            sample(x0 + 1, y0 + 2),
                        ];
                        quantize_sextant(&block)
                    }
                    BlockMode::Quadrant => {
                        let block = [
                            sample(x0, y0),
                            sample(x0 + 1, y0),
                            sample(x0, y0 + 1),
                            sample(x0 + 1, y0 + 1),
                        ];
                        quantize_quadrant(&block)
                    }
                    BlockMode::HalfBlock => {
                        let top = sample(x0, y0);
                        let bot = sample(x0, y0 + 1);
                        StyledCell {
                            symbol: '▀',
                            fg: Color::Rgb(top[0], top[1], top[2]),
                            bg: Color::Rgb(bot[0], bot[1], bot[2]),
                        }
                    }
                };
                cells.push(cell);
            }
        }

        Self {
            width: cols,
            height: rows,
            cells,
        }
    }
}

impl Widget for &CellGrid {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let max_w = area.width.min(self.width);
        let max_h = area.height.min(self.height);
        for row in 0..max_h {
            let src_row = (row as usize) * (self.width as usize);
            let dst_y = area.y + row;
            for col in 0..max_w {
                let cell_data = self.cells[src_row + col as usize];
                if let Some(cell) = buf.cell_mut((area.x + col, dst_y)) {
                    cell.set_char(cell_data.symbol)
                        .set_fg(cell_data.fg)
                        .set_bg(cell_data.bg);
                }
            }
        }
    }
}

/// Center-crops `img` to match the visual aspect ratio of `(target_w, target_h)` (accounting
/// for typical ~1:2 terminal character cell aspect ratio) and resizes with Triangle filter.
fn resize_cover(img: &DynamicImage, target_w: u32, target_h: u32) -> RgbImage {
    let src_w = img.width().max(1);
    let src_h = img.height().max(1);
    // For Sextant (2x3) and Quadrant (2x2), terminal cells are ~1:2 (w:h), so a 2x3 cell
    // has pixel ratio ~(1/2)/(2/3) = 0.75 (nearly square!). We use raw target aspect ratio
    // which maps 16:9 thumbnails cleanly into 2:1 cell rectangles.
    let src_aspect = src_w as f64 / src_h as f64;
    let dst_aspect = target_w as f64 / target_h as f64;
    let cropped = if (src_aspect - dst_aspect).abs() > 0.08 {
        if src_aspect > dst_aspect {
            let new_w = ((src_h as f64) * dst_aspect).round().clamp(1.0, src_w as f64) as u32;
            let x = (src_w - new_w) / 2;
            img.crop_imm(x, 0, new_w, src_h)
        } else {
            let new_h = ((src_w as f64) / dst_aspect).round().clamp(1.0, src_h as f64) as u32;
            let y = (src_h - new_h) / 2;
            img.crop_imm(0, y, src_w, new_h)
        }
    } else {
        img.clone()
    };
    cropped
        .resize_exact(target_w.max(1), target_h.max(1), FilterType::Triangle)
        .to_rgb8()
}

/// Maps a 6-bit Sextant mask (`0..64`) to its exact Unicode 13.0 character.
///
/// Bit positions:
/// - bit 0: top-left     `(0, 0)`
/// - bit 1: top-right    `(1, 0)`
/// - bit 2: middle-left  `(0, 1)`
/// - bit 3: middle-right `(1, 1)`
/// - bit 4: bottom-left  `(0, 2)`
/// - bit 5: bottom-right `(1, 2)`
#[inline]
pub const fn sextant_char(mask: u8) -> char {
    match mask & 0x3f {
        0 => ' ',
        21 => '▌', // 0b010101 = left half block (skipped in U+1FB00..U+1FB3B)
        42 => '▐', // 0b101010 = right half block (skipped in U+1FB00..U+1FB3B)
        63 => '█', // 0b111111 = full block
        m if m < 21 => char::from_u32(0x1FB00 + (m as u32) - 1).unwrap(),
        m if m < 42 => char::from_u32(0x1FB00 + (m as u32) - 2).unwrap(),
        m => char::from_u32(0x1FB00 + (m as u32) - 3).unwrap(),
    }
}

/// Maps a 4-bit Quadrant mask (`0..16`) to its exact Unicode Block Elements character.
///
/// Bit positions: bit 0 = TL, bit 1 = TR, bit 2 = BL, bit 3 = BR.
#[inline]
pub const fn quadrant_char(mask: u8) -> char {
    const TABLE: [char; 16] = [
        ' ', '▘', '▝', '▀', '▖', '▌', '▞', '▛', '▗', '▚', '▐', '▜', '▄', '▙', '▟', '█',
    ];
    TABLE[(mask & 0x0f) as usize]
}

/// Perceptually weighted RGB squared distance (`2*dr² + 4*dg² + 3*db²`).
#[inline]
fn color_dist_sq(a: [u8; 3], b: [u8; 3]) -> u32 {
    let dr = a[0] as i32 - b[0] as i32;
    let dg = a[1] as i32 - b[1] as i32;
    let db = a[2] as i32 - b[2] as i32;
    (2 * dr * dr + 4 * dg * dg + 3 * db * db) as u32
}

/// Quantizes `N` RGB pixels (`N <= 6`) into an optimal 2-color (`bg`, `fg`) partition
/// and returns `(mask, fg_rgb, bg_rgb)` where bit `i` of `mask` is `1` for `fg`.
fn quantize_two_colors<const N: usize>(pixels: &[[u8; 3]; N]) -> (u8, [u8; 3], [u8; 3]) {
    // Find the two maximally separated pixels as initial centroids.
    let mut max_dist = 0u32;
    let mut c0 = pixels[0];
    let mut c1 = pixels[0];
    for i in 0..N {
        for j in (i + 1)..N {
            let d = color_dist_sq(pixels[i], pixels[j]);
            if d > max_dist {
                max_dist = d;
                c0 = pixels[i];
                c1 = pixels[j];
            }
        }
    }

    // Flat/uniform block: emit solid background with average color.
    if max_dist <= 16 {
        let mut sum = [0u32; 3];
        for p in pixels {
            sum[0] += p[0] as u32;
            sum[1] += p[1] as u32;
            sum[2] += p[2] as u32;
        }
        let avg = [
            (sum[0] / N as u32) as u8,
            (sum[1] / N as u32) as u8,
            (sum[2] / N as u32) as u8,
        ];
        return (0, avg, avg);
    }

    // Two iterations of fast 2-means refinement.
    let mut mask = 0u8;
    for _ in 0..2 {
        let mut sum0 = [0u32; 3];
        let mut cnt0 = 0u32;
        let mut sum1 = [0u32; 3];
        let mut cnt1 = 0u32;
        mask = 0;

        for (i, &p) in pixels.iter().enumerate() {
            if color_dist_sq(p, c1) < color_dist_sq(p, c0) {
                mask |= 1 << i;
                sum1[0] += p[0] as u32;
                sum1[1] += p[1] as u32;
                sum1[2] += p[2] as u32;
                cnt1 += 1;
            } else {
                sum0[0] += p[0] as u32;
                sum0[1] += p[1] as u32;
                sum0[2] += p[2] as u32;
                cnt0 += 1;
            }
        }

        if cnt0 > 0 {
            c0 = [
                (sum0[0] / cnt0) as u8,
                (sum0[1] / cnt0) as u8,
                (sum0[2] / cnt0) as u8,
            ];
        }
        if cnt1 > 0 {
            c1 = [
                (sum1[0] / cnt1) as u8,
                (sum1[1] / cnt1) as u8,
                (sum1[2] / cnt1) as u8,
            ];
        }
    }

    (mask, c1, c0)
}

/// Quantizes a `2×3` RGB pixel block into a Unicode 13.0 Sextant [`StyledCell`].
pub fn quantize_sextant(block: &[[u8; 3]; 6]) -> StyledCell {
    let (mask, fg, bg) = quantize_two_colors(block);
    StyledCell {
        symbol: sextant_char(mask),
        fg: Color::Rgb(fg[0], fg[1], fg[2]),
        bg: Color::Rgb(bg[0], bg[1], bg[2]),
    }
}

/// Quantizes a `2×2` RGB pixel block into a Unicode Quadrant [`StyledCell`].
pub fn quantize_quadrant(block: &[[u8; 3]; 4]) -> StyledCell {
    let (mask, fg, bg) = quantize_two_colors(block);
    StyledCell {
        symbol: quadrant_char(mask),
        fg: Color::Rgb(fg[0], fg[1], fg[2]),
        bg: Color::Rgb(bg[0], bg[1], bg[2]),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn sextant_table_maps_all_64_masks_uniquely_per_unicode_13() {
        let mut seen = HashSet::new();
        for mask in 0u8..64 {
            let ch = sextant_char(mask);
            assert!(seen.insert(ch), "duplicate sextant glyph for mask {mask}");
        }
        assert_eq!(seen.len(), 64);
        assert_eq!(sextant_char(0), ' ');
        assert_eq!(sextant_char(1), '\u{1FB00}');
        assert_eq!(sextant_char(20), '\u{1FB13}');
        assert_eq!(sextant_char(21), '▌');
        assert_eq!(sextant_char(22), '\u{1FB14}');
        assert_eq!(sextant_char(41), '\u{1FB27}');
        assert_eq!(sextant_char(42), '▐');
        assert_eq!(sextant_char(43), '\u{1FB28}');
        assert_eq!(sextant_char(62), '\u{1FB3B}');
        assert_eq!(sextant_char(63), '█');
    }

    #[test]
    fn quadrant_table_maps_all_16_masks_uniquely() {
        let mut seen = HashSet::new();
        for mask in 0u8..16 {
            assert!(seen.insert(quadrant_char(mask)));
        }
        assert_eq!(seen.len(), 16);
        assert_eq!(quadrant_char(0b0011), '▀');
        assert_eq!(quadrant_char(0b0101), '▌');
        assert_eq!(quadrant_char(0b1100), '▄');
        assert_eq!(quadrant_char(0b1111), '█');
    }

    #[test]
    fn quantizes_sharp_vertical_and_uniform_blocks_accurately() {
        let red = [255, 0, 0];
        let blue = [0, 0, 255];
        // Left column red, right column blue -> must choose half-block ▌ or ▐.
        let split = [red, blue, red, blue, red, blue];
        let cell = quantize_sextant(&split);
        assert!(cell.symbol == '▌' || cell.symbol == '▐', "got {:?}", cell);
        assert_ne!(cell.fg, cell.bg);

        // Uniform gray -> space with matching bg.
        let gray = [[120, 120, 120]; 6];
        let uniform = quantize_sextant(&gray);
        assert_eq!(uniform.symbol, ' ');
        assert_eq!(uniform.bg, Color::Rgb(120, 120, 120));
    }

    #[test]
    fn bgra_fast_path_renders_into_ratatui_buffer() {
        // 4x6 solid teal BGRA frame (B=165, G=191, R=0, A=255).
        let mut bgra = Vec::with_capacity(4 * 6 * 4);
        for _ in 0..(4 * 6) {
            bgra.extend_from_slice(&[165, 191, 0, 255]);
        }
        let grid = CellGrid::from_bgra_frame(&bgra, 4, 6, 2, 2, BlockMode::Sextant);
        assert_eq!(grid.width, 2);
        assert_eq!(grid.height, 2);
        let area = Rect::new(0, 0, 2, 2);
        let mut buf = Buffer::empty(area);
        (&grid).render(area, &mut buf);
        assert_eq!(buf[(0, 0)].bg, Color::Rgb(0, 191, 165));
    }
}

