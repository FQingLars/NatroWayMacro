//! RGBA image buffer, PNG/base64 decoding and a port of NatroMacro's
//! Gdip_ImageSearch algorithm (variation, transparent colour, search directions).

use anyhow::{anyhow, Result};
use base64::Engine;

#[derive(Clone, Debug)]
pub struct Image {
    pub width: usize,
    pub height: usize,
    /// RGBA8, row-major, tightly packed.
    pub data: Vec<u8>,
}

impl Image {
    pub fn new(width: usize, height: usize, data: Vec<u8>) -> Self {
        debug_assert_eq!(data.len(), width * height * 4);
        Self {
            width,
            height,
            data,
        }
    }

    pub fn solid(width: usize, height: usize, rgba: [u8; 4]) -> Self {
        let mut data = Vec::with_capacity(width * height * 4);
        for _ in 0..width * height {
            data.extend_from_slice(&rgba);
        }
        Self {
            width,
            height,
            data,
        }
    }

    pub fn from_png_bytes(bytes: &[u8]) -> Result<Self> {
        let img = image::load_from_memory_with_format(bytes, image::ImageFormat::Png)
            .map_err(|e| anyhow!("PNG decode failed: {e}"))?
            .to_rgba8();
        let (w, h) = img.dimensions();
        Ok(Self {
            width: w as usize,
            height: h as usize,
            data: img.into_raw(),
        })
    }

    pub fn from_base64(b64: &str) -> Result<Self> {
        let bytes = base64::engine::general_purpose::STANDARD
            .decode(b64.trim())
            .map_err(|e| anyhow!("base64 decode failed: {e}"))?;
        Self::from_png_bytes(&bytes)
    }

    pub fn from_file(path: &std::path::Path) -> Result<Self> {
        let bytes = std::fs::read(path)?;
        Self::from_png_bytes(&bytes)
    }

    #[inline]
    pub fn pixel(&self, x: usize, y: usize) -> [u8; 4] {
        let i = (y * self.width + x) * 4;
        [
            self.data[i],
            self.data[i + 1],
            self.data[i + 2],
            self.data[i + 3],
        ]
    }

    /// Crop a sub-rectangle. Out-of-bounds parts are filled with transparent black,
    /// matching how Gdip_BitmapFromScreen of a partially off-screen rectangle behaves
    /// closely enough for our region searches.
    pub fn crop(&self, x: i32, y: i32, w: usize, h: usize) -> Image {
        let mut data = vec![0u8; w * h * 4];
        for row in 0..h {
            let sy = y + row as i32;
            if sy < 0 || sy >= self.height as i32 {
                continue;
            }
            for col in 0..w {
                let sx = x + col as i32;
                if sx < 0 || sx >= self.width as i32 {
                    continue;
                }
                let si = ((sy as usize) * self.width + sx as usize) * 4;
                let di = (row * w + col) * 4;
                data[di..di + 4].copy_from_slice(&self.data[si..si + 4]);
            }
        }
        Image::new(w, h, data)
    }

    /// Scale the image (nearest neighbour), used if a portal stream is scaled.
    pub fn scale_nearest(&self, w: usize, h: usize) -> Image {
        let mut data = vec![0u8; w * h * 4];
        for y in 0..h {
            let sy = y * self.height / h;
            for x in 0..w {
                let sx = x * self.width / w;
                let si = (sy * self.width + sx) * 4;
                let di = (y * w + x) * 4;
                data[di..di + 4].copy_from_slice(&self.data[si..si + 4]);
            }
        }
        Image::new(w, h, data)
    }
}

pub fn parse_trans(trans: &str) -> Option<[u8; 3]> {
    let t = trans.trim();
    if t.is_empty() {
        return None;
    }
    let v = if let Some(hex) = t.strip_prefix("0x").or_else(|| t.strip_prefix("0X")) {
        u32::from_str_radix(hex, 16).ok()?
    } else {
        t.parse::<u32>().ok()?
    };
    if v > 0xFF_FFFF {
        return None;
    }
    Some([(v >> 16) as u8, (v >> 8) as u8, v as u8])
}

#[inline]
fn matches_at(
    hay: &Image,
    needle: &Image,
    sx: usize,
    sy: usize,
    variation: u32,
    trans: Option<[u8; 3]>,
) -> bool {
    let nw = needle.width;
    let nh = needle.height;
    for ny in 0..nh {
        let hrow = (sy + ny) * hay.width + sx;
        let nrow = ny * nw;
        for nx in 0..nw {
            let np = nrow + nx;
            let nd = &needle.data[np * 4..np * 4 + 4];
            if nd[3] == 0 {
                continue;
            }
            if let Some(t) = trans {
                if nd[0] == t[0] && nd[1] == t[1] && nd[2] == t[2] {
                    continue;
                }
            }
            let hp = (hrow + nx) * 4;
            let hd = &hay.data[hp..hp + 4];
            if (hd[0] as i32 - nd[0] as i32).unsigned_abs() > variation
                || (hd[1] as i32 - nd[1] as i32).unsigned_abs() > variation
                || (hd[2] as i32 - nd[2] as i32).unsigned_abs() > variation
            {
                return false;
            }
        }
    }
    true
}

/// Port of Gdip_ImageSearch's parameters.
///
/// `x1,y1` = top-left start coordinate; `x2,y2` = right/bottom boundary of the
/// region (0 means "up to the image edge"). `direction` 1..=8 as documented in
/// Gdip_ImageSearch.ahk. `instances` 0 = find all. Returns matching top-left
/// positions relative to the haystack.
#[allow(clippy::too_many_arguments)]
pub fn image_search(
    hay: &Image,
    needle: &Image,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    variation: u32,
    trans: Option<[u8; 3]>,
    direction: u32,
    instances: usize,
) -> Vec<(usize, usize)> {
    if needle.width == 0
        || needle.height == 0
        || needle.width > hay.width
        || needle.height > hay.height
        || x1 < 0
        || y1 < 0
    {
        return Vec::new();
    }
    let min_x = x1 as usize;
    let min_y = y1 as usize;
    let max_x_full = hay.width - needle.width;
    let max_y_full = hay.height - needle.height;
    // Gdip_ImageSearch semantics: x2 is an outer boundary inclusive pixel
    // (max start = x2 - needle_width + 1), 0 means whole haystack.
    let max_x = if x2 <= 0 {
        max_x_full
    } else {
        let v = (x2 as usize).saturating_sub(needle.width).saturating_add(1);
        v.min(max_x_full)
    };
    let max_y = if y2 <= 0 {
        max_y_full
    } else {
        let v = (y2 as usize)
            .saturating_sub(needle.height)
            .saturating_add(1);
        v.min(max_y_full)
    };
    if min_x > max_x || min_y > max_y {
        return Vec::new();
    }
    let limit = if instances == 0 {
        usize::MAX
    } else {
        instances
    };
    let mut out = Vec::new();

    // Helper mapping: build ordered iteration lazily for each direction.
    let mut try_pos = |x: usize, y: usize| -> bool {
        if matches_at(hay, needle, x, y, variation, trans) {
            out.push((x, y));
        }
        out.len() >= limit
    };

    match direction {
        1 => {
            'outer: for y in min_y..=max_y {
                for x in min_x..=max_x {
                    if try_pos(x, y) {
                        break 'outer;
                    }
                }
            }
        }
        2 => {
            'outer: for y in (min_y..=max_y).rev() {
                for x in min_x..=max_x {
                    if try_pos(x, y) {
                        break 'outer;
                    }
                }
            }
        }
        3 => {
            'outer: for y in (min_y..=max_y).rev() {
                for x in (min_x..=max_x).rev() {
                    if try_pos(x, y) {
                        break 'outer;
                    }
                }
            }
        }
        4 => {
            'outer: for y in min_y..=max_y {
                for x in (min_x..=max_x).rev() {
                    if try_pos(x, y) {
                        break 'outer;
                    }
                }
            }
        }
        5 => {
            'outer: for x in min_x..=max_x {
                for y in min_y..=max_y {
                    if try_pos(x, y) {
                        break 'outer;
                    }
                }
            }
        }
        6 => {
            'outer: for x in min_x..=max_x {
                for y in (min_y..=max_y).rev() {
                    if try_pos(x, y) {
                        break 'outer;
                    }
                }
            }
        }
        7 => {
            'outer: for x in (min_x..=max_x).rev() {
                for y in (min_y..=max_y).rev() {
                    if try_pos(x, y) {
                        break 'outer;
                    }
                }
            }
        }
        _ => {
            'outer: for x in (min_x..=max_x).rev() {
                for y in min_y..=max_y {
                    if try_pos(x, y) {
                        break 'outer;
                    }
                }
            }
        }
    }
    out
}

/// Convenience: find first match of a preloaded needle in a region.
#[allow(clippy::too_many_arguments)]
pub fn find(
    hay: &Image,
    needle: &Image,
    x1: i32,
    y1: i32,
    x2: i32,
    y2: i32,
    variation: u32,
) -> Option<(usize, usize)> {
    image_search(hay, needle, x1, y1, x2, y2, variation, None, 1, 1)
        .into_iter()
        .next()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn search_directions() {
        let mut hay = Image::solid(5, 5, [0, 0, 0, 255]);
        let needle = Image::solid(1, 1, [255, 0, 0, 255]);
        // Put two matching pixels.
        for (x, y) in [(1usize, 1usize), (3, 3)] {
            let i = (y * 5 + x) * 4;
            hay.data[i..i + 3].copy_from_slice(&[255, 0, 0]);
        }
        let a = image_search(&hay, &needle, 0, 0, 0, 0, 0, None, 1, 0);
        assert_eq!(a, vec![(1, 1), (3, 3)]);
        let b = image_search(&hay, &needle, 0, 0, 0, 0, 0, None, 3, 0);
        assert_eq!(b, vec![(3, 3), (1, 1)]);
        let c = image_search(&hay, &needle, 2, 2, 0, 0, 0, None, 1, 1);
        assert_eq!(c, vec![(3, 3)]);
    }

    #[test]
    fn trans_and_variation() {
        let hay = Image::solid(2, 1, [10, 20, 30, 255]);
        let mut n = Image::solid(2, 1, [10, 20, 30, 255]);
        n.data[4..7].copy_from_slice(&[0, 0, 0]);
        assert!(find(&hay, &n, 0, 0, 0, 0, 0).is_none());
        assert!(find(&hay, &n, 0, 0, 0, 0, 0).is_none());
        assert!(image_search(&hay, &n, 0, 0, 0, 0, 0, parse_trans("0"), 1, 1).len() == 1);
        let mut n2 = Image::solid(1, 1, [14, 20, 30, 255]);
        assert!(find(&hay, &n2, 0, 0, 0, 0, 4).is_some());
        n2.data[0] = 15;
        assert!(find(&hay, &n2, 0, 0, 0, 0, 4).is_none());
    }
}
