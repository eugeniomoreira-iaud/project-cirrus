//! Orthophoto export: tile layout, assembly, hole fill and coverage.

use std::sync::atomic::Ordering;

use cirrus_core::{CancelToken, Error};

pub const RENDER_TILE: u32 = 2048;
pub const SPLIT_TILE: u32 = 8192;
pub const MAX_PIXELS: u64 = 200_000_000;

/// Pixel rectangle: x, y of the top-left pixel, width, height.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PixelRect {
    pub x: u32,
    pub y: u32,
    pub w: u32,
    pub h: u32,
}

/// True above `MAX_PIXELS`.
pub fn must_split(width: u32, height: u32) -> bool {
    u64::from(width) * u64::from(height) > MAX_PIXELS
}

fn grid(width: u32, height: u32, step: u32, origin: [u32; 2]) -> Vec<PixelRect> {
    let mut out = Vec::new();
    for y in (0..height).step_by(step as usize) {
        for x in (0..width).step_by(step as usize) {
            out.push(PixelRect {
                x: origin[0] + x,
                y: origin[1] + y,
                w: step.min(width - x),
                h: step.min(height - y),
            });
        }
    }
    out
}

/// Output images, row-major from the top: one when `!split`, else
/// `SPLIT_TILE` squares cut at the edges.
pub fn output_tiles(width: u32, height: u32, split: bool) -> Vec<PixelRect> {
    if split {
        grid(width, height, SPLIT_TILE, [0, 0])
    } else {
        vec![PixelRect {
            x: 0,
            y: 0,
            w: width,
            h: height,
        }]
    }
}

/// Render tiles (`RENDER_TILE` squares, top-left origins) covering `out`.
pub fn render_tiles(out: PixelRect) -> Vec<PixelRect> {
    grid(out.w, out.h, RENDER_TILE, [out.x, out.y])
        .into_iter()
        .map(|t| PixelRect {
            w: RENDER_TILE,
            h: RENDER_TILE,
            ..t
        })
        .collect()
}

/// An output image being assembled: RGB plus the coverage mask (1 = data).
pub struct Raster {
    pub rect: PixelRect,
    pub rgb: Vec<u8>,
    pub mask: Vec<u8>,
}

impl Raster {
    pub fn new(rect: PixelRect) -> Raster {
        let n = rect.w as usize * rect.h as usize;
        Raster {
            rect,
            rgb: vec![255; n * 3],
            mask: vec![0; n],
        }
    }

    /// Copies the part of an RGBA render tile at `tile` that lies inside
    /// `self.rect`; pixels with alpha 0 stay as they are.
    pub fn blit(&mut self, tile: PixelRect, rgba: &[u8]) {
        let (x0, x1) = (
            tile.x.max(self.rect.x),
            (tile.x + tile.w).min(self.rect.x + self.rect.w),
        );
        let (y0, y1) = (
            tile.y.max(self.rect.y),
            (tile.y + tile.h).min(self.rect.y + self.rect.h),
        );
        for y in y0..y1 {
            for x in x0..x1 {
                let s = ((y - tile.y) * tile.w + (x - tile.x)) as usize * 4;
                if rgba[s + 3] == 0 {
                    continue;
                }
                let d = ((y - self.rect.y) * self.rect.w + (x - self.rect.x)) as usize;
                self.rgb[d * 3..d * 3 + 3].copy_from_slice(&rgba[s..s + 3]);
                self.mask[d] = 1;
            }
        }
    }

    /// Pixels with data, before any fill.
    pub fn covered(&self) -> u64 {
        self.mask.iter().map(|&m| u64::from(m)).sum()
    }

    /// Fills each empty pixel from the nearest covered one within `radius`
    /// px (Euclidean); the mask is unchanged. `Err(Cancelled)` when `cancel`
    /// is set.
    pub fn fill_holes(&mut self, radius: u32, cancel: &CancelToken) -> cirrus_core::Result<()> {
        if radius == 0 {
            return Ok(());
        }
        let (w, h) = (self.rect.w as i64, self.rect.h as i64);
        const NONE: u32 = u32::MAX;
        let mut src: Vec<u32> = self
            .mask
            .iter()
            .enumerate()
            .map(|(i, &m)| if m != 0 { i as u32 } else { NONE })
            .collect();
        let dist = |i: i64, s: u32| -> i64 {
            let (dx, dy) = (i % w - i64::from(s) % w, i / w - i64::from(s) / w);
            dx * dx + dy * dy
        };
        // Forward over top-left neighbours, then backward over bottom-right.
        for pass in 0..2 {
            let rows: Vec<i64> = if pass == 0 {
                (0..h).collect()
            } else {
                (0..h).rev().collect()
            };
            let sign = if pass == 0 { -1 } else { 1 };
            let neighbours = [(-1, 0), (-1, sign), (0, sign), (1, sign)];
            for y in rows {
                if cancel.load(Ordering::Relaxed) {
                    return Err(Error::Cancelled);
                }
                let xs: Vec<i64> = if pass == 0 {
                    (0..w).collect()
                } else {
                    (0..w).rev().collect()
                };
                for x in xs {
                    let i = y * w + x;
                    let mut best = src[i as usize];
                    for (dx, dy) in neighbours {
                        // The in-row neighbour is the one scanned just before.
                        let dx = if dy == 0 { sign } else { dx };
                        let (nx, ny) = (x + dx, y + dy);
                        if nx < 0 || ny < 0 || nx >= w || ny >= h {
                            continue;
                        }
                        let s = src[(ny * w + nx) as usize];
                        if s != NONE && (best == NONE || dist(i, s) < dist(i, best)) {
                            best = s;
                        }
                    }
                    src[i as usize] = best;
                }
            }
        }
        let r2 = i64::from(radius) * i64::from(radius);
        for i in 0..(w * h) as usize {
            let s = src[i];
            if self.mask[i] == 0 && s != NONE && dist(i as i64, s) <= r2 {
                let s = s as usize;
                self.rgb.copy_within(s * 3..s * 3 + 3, i * 3);
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::{atomic::AtomicBool, Arc};

    fn token() -> CancelToken {
        Arc::new(AtomicBool::new(false))
    }

    fn rect(w: u32, h: u32) -> PixelRect {
        PixelRect { x: 0, y: 0, w, h }
    }

    fn put(r: &mut Raster, x: usize, rgb: [u8; 3]) {
        r.rgb[x * 3..x * 3 + 3].copy_from_slice(&rgb);
        r.mask[x] = 1;
    }

    #[test]
    fn cap_forces_split_above_200_mpx() {
        assert!(!must_split(14_142, 14_142));
        assert!(must_split(14_143, 14_143));
    }

    #[test]
    fn output_tiles_cut_at_the_edges() {
        let t = output_tiles(20_000, 9_000, true);
        assert_eq!(t.len(), 6);
        assert_eq!(
            t[0],
            PixelRect {
                x: 0,
                y: 0,
                w: 8192,
                h: 8192
            }
        );
        assert_eq!(
            t[5],
            PixelRect {
                x: 16384,
                y: 8192,
                w: 3616,
                h: 808
            }
        );
        assert_eq!(
            output_tiles(20_000, 9_000, false),
            vec![rect(20_000, 9_000)]
        );
    }

    #[test]
    fn render_tiles_cover_an_output_tile() {
        let t = render_tiles(PixelRect {
            x: 8192,
            y: 0,
            w: 8192,
            h: 8192,
        });
        assert_eq!(t.len(), 16);
        assert_eq!(
            t[0],
            PixelRect {
                x: 8192,
                y: 0,
                w: 2048,
                h: 2048
            }
        );
        assert_eq!(render_tiles(rect(3000, 100)).len(), 2);
    }

    #[test]
    fn blit_crops_and_keeps_alpha_zero() {
        let mut r = Raster::new(rect(4, 4));
        let mut rgba = vec![0u8; 2048 * 2048 * 4];
        rgba[..4].copy_from_slice(&[255, 0, 0, 255]);
        r.blit(
            PixelRect {
                x: 2,
                y: 2,
                w: 2048,
                h: 2048,
            },
            &rgba,
        );
        let i = 2 * 4 + 2;
        assert_eq!(r.rgb[i * 3..i * 3 + 3], [255, 0, 0]);
        assert_eq!(r.mask[i], 1);
        assert_eq!(r.covered(), 1);
        let j = 3 * 4 + 3;
        assert_eq!(r.rgb[j * 3..j * 3 + 3], [255, 255, 255]);
        assert_eq!(r.mask[j], 0);
    }

    #[test]
    fn fill_reaches_the_radius_and_no_further() {
        let mut r = Raster::new(rect(9, 1));
        put(&mut r, 0, [0, 0, 255]);
        r.fill_holes(3, &token()).unwrap();
        for x in 1..=3 {
            assert_eq!(r.rgb[x * 3..x * 3 + 3], [0, 0, 255]);
        }
        assert_eq!(r.rgb[12..15], [255, 255, 255]);
        assert_eq!(r.covered(), 1);
    }

    #[test]
    fn fill_takes_the_nearest_source() {
        let mut r = Raster::new(rect(5, 1));
        put(&mut r, 0, [255, 0, 0]);
        put(&mut r, 4, [0, 255, 0]);
        r.fill_holes(2, &token()).unwrap();
        assert_eq!(r.rgb[3..6], [255, 0, 0]);
        assert_eq!(r.rgb[9..12], [0, 255, 0]);
    }
}
