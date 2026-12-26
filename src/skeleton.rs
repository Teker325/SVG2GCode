//! Скелетизация Чжан-Суэня (утоньшение до 1 пикселя с полной сходимостью).

/// Двумерная булева маска (строки × столбцы).
#[derive(Clone, Debug)]
pub struct Mask {
    pub width: usize,
    pub height: usize,
    pub data: Vec<u8>,
}

impl Mask {
    pub fn new(width: usize, height: usize) -> Self {
        Self {
            width,
            height,
            data: vec![0; width * height],
        }
    }

    #[inline]
    pub fn get(&self, x: usize, y: usize) -> bool {
        self.data[y * self.width + x] != 0
    }

    #[inline]
    pub fn set(&mut self, x: usize, y: usize, val: bool) {
        self.data[y * self.width + x] = u8::from(val);
    }

    pub fn any(&self) -> bool {
        self.data.iter().any(|&v| v != 0)
    }

    pub fn count(&self) -> usize {
        self.data.iter().filter(|&&v| v != 0).count()
    }
}

/// Утоньшение булевой маски алгоритмом Чжан-Суэня до 1-пиксельного скелета.
/// При `max_iter == None` работает до полной сходимости.
pub fn thin(mask: &Mask, max_iter: Option<usize>) -> Mask {
    let w = mask.width;
    let h = mask.height;
    let mut out = Mask::new(w, h);
    if w == 0 || h == 0 {
        return out;
    }

    // Находим плотный bbox непустых пикселей
    let mut x0 = w;
    let mut y0 = h;
    let mut x1 = 0usize;
    let mut y1 = 0usize;
    for y in 0..h {
        let row = &mask.data[y * w..(y + 1) * w];
        for (x, &v) in row.iter().enumerate() {
            if v != 0 {
                if x < x0 {
                    x0 = x;
                }
                if x + 1 > x1 {
                    x1 = x + 1;
                }
                if y < y0 {
                    y0 = y;
                }
                if y + 1 > y1 {
                    y1 = y + 1;
                }
            }
        }
    }
    if x0 >= x1 || y0 >= y1 {
        return out;
    }

    let cw = x1 - x0;
    let ch = y1 - y0;
    let pw = cw + 2;
    let ph = ch + 2;
    let mut img = vec![0u8; pw * ph];
    for cy in 0..ch {
        let src_row = &mask.data[(y0 + cy) * w + x0..(y0 + cy) * w + x1];
        let dst_off = (cy + 1) * pw + 1;
        for (cx, &v) in src_row.iter().enumerate() {
            img[dst_off + cx] = u8::from(v != 0);
        }
    }

    let limit = match max_iter {
        Some(m) if m > 0 => m,
        _ => cw.max(ch) + 2,
    };

    let mut to_clear: Vec<usize> = Vec::with_capacity(cw.max(ch) * 4);
    let mut it = 0usize;
    let mut changed = true;

    while changed && it < limit {
        changed = false;
        for step in 0..2 {
            to_clear.clear();
            for y in 1..=ch {
                let row_off = y * pw;
                let up_off = (y - 1) * pw;
                let dn_off = (y + 1) * pw;
                for x in 1..=cw {
                    let idx = row_off + x;
                    if img[idx] == 0 {
                        continue;
                    }
                    let p2 = img[up_off + x];
                    let p3 = img[up_off + x + 1];
                    let p4 = img[row_off + x + 1];
                    let p5 = img[dn_off + x + 1];
                    let p6 = img[dn_off + x];
                    let p7 = img[dn_off + x - 1];
                    let p8 = img[row_off + x - 1];
                    let p9 = img[up_off + x - 1];

                    let b = p2 + p3 + p4 + p5 + p6 + p7 + p8 + p9;
                    if !(2..=6).contains(&b) {
                        continue;
                    }
                    let a = u8::from(p2 == 0 && p3 == 1)
                        + u8::from(p3 == 0 && p4 == 1)
                        + u8::from(p4 == 0 && p5 == 1)
                        + u8::from(p5 == 0 && p6 == 1)
                        + u8::from(p6 == 0 && p7 == 1)
                        + u8::from(p7 == 0 && p8 == 1)
                        + u8::from(p8 == 0 && p9 == 1)
                        + u8::from(p9 == 0 && p2 == 1);
                    if a != 1 {
                        continue;
                    }
                    let cond = if step == 0 {
                        (p2 * p4 * p6 == 0) && (p4 * p6 * p8 == 0)
                    } else {
                        (p2 * p4 * p8 == 0) && (p2 * p6 * p8 == 0)
                    };
                    if cond {
                        to_clear.push(idx);
                    }
                }
            }
            if !to_clear.is_empty() {
                for &idx in &to_clear {
                    img[idx] = 0;
                }
                changed = true;
            }
        }
        it += 1;
    }

    for cy in 0..ch {
        let src_off = (cy + 1) * pw + 1;
        let dst_off = (y0 + cy) * w + x0;
        out.data[dst_off..dst_off + cw].copy_from_slice(&img[src_off..src_off + cw]);
    }
    out
}
