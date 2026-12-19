//! Early status strip. The output callback receives only validated byte offsets.
use crate::Framebuffer;
const TEXT: [[u8; 7]; 9] = [
    [14, 17, 17, 17, 21, 18, 13], // Q
    [17, 17, 17, 17, 17, 17, 14],
    [14, 17, 17, 31, 17, 17, 17],
    [30, 17, 17, 30, 20, 18, 17],
    [31, 4, 4, 4, 4, 4, 4],
    [31, 1, 2, 4, 8, 16, 31],
    [0; 7],
    [14, 17, 17, 17, 17, 17, 14],
    [17, 18, 20, 24, 20, 18, 17],
];

fn pixel(f: Framebuffer, rgb: [u8; 3]) -> [u8; 4] {
    let mut v = 0u32;
    for (&[size, shift], c) in f.channels.as_chunks::<2>().0.iter().zip(rgb) {
        v |= ((u32::from(c) * ((1 << size) - 1) + 127) / 255) << shift;
    }
    v.to_le_bytes()
}

pub fn render(f: Option<Framebuffer>, mut write: impl FnMut(usize, u8)) -> bool {
    let Some(f) = f else {
        return false;
    };
    if f.validate().is_err()
        || f.width < 256
        || f.height < 48
        || usize::try_from(f.memory.bytes).is_err()
    {
        return false;
    }
    let ink = pixel(f, [224, 246, 255]);
    let bg = pixel(f, [12, 24, 40]);
    let green = pixel(f, [36, 224, 152]);
    let bytes = usize::from(f.bpp / 8);
    for y in 0..48usize {
        for x in 0..256usize {
            let mut color = if x < 5 { green } else { bg };
            if (20..236).contains(&x) && (10..38).contains(&y) {
                let col = (x - 20) / 4;
                if col % 6 < 5 && TEXT[col / 6][(y - 10) / 4] & (16 >> (col % 6)) != 0 {
                    color = ink;
                }
            }
            for (i, &b) in color[..bytes].iter().enumerate() {
                write(y * f.pitch as usize + x * bytes + i, b);
            }
        }
    }
    true
}
