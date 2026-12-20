//! Menu-bar icons, drawn in code: a ring (idle, template so it follows the
//! menu-bar appearance) and a solid red dot (control active).

use tray_icon::Icon;

const SIZE: u32 = 36; // 18 pt @2x

fn draw(f: impl Fn(f32) -> Option<[u8; 4]>) -> Icon {
    let c = (SIZE as f32 - 1.0) / 2.0;
    let mut rgba = Vec::with_capacity((SIZE * SIZE * 4) as usize);
    for y in 0..SIZE {
        for x in 0..SIZE {
            let d = ((x as f32 - c).powi(2) + (y as f32 - c).powi(2)).sqrt();
            rgba.extend_from_slice(&f(d).unwrap_or([0, 0, 0, 0]));
        }
    }
    Icon::from_rgba(rgba, SIZE, SIZE).expect("valid icon")
}

/// Antialiased coverage of a band between radii `r0` and `r1`.
fn band(d: f32, r0: f32, r1: f32) -> f32 {
    ((d - r0 + 0.5).clamp(0.0, 1.0)) * ((r1 - d + 0.5).clamp(0.0, 1.0))
}

pub fn idle() -> Icon {
    draw(|d| {
        let a = band(d, 10.0, 14.0).max(band(d, -1.0, 4.0));
        (a > 0.0).then_some([0, 0, 0, (a * 255.0) as u8])
    })
}

pub fn active() -> Icon {
    draw(|d| {
        let a = band(d, -1.0, 14.0);
        let inner = band(d, -1.0, 4.0);
        (a > 0.0).then(|| {
            let w = (inner * 255.0) as u16;
            let mix = |base: u16| ((base * (255 - w) + 255 * w) / 255) as u8;
            [mix(230), mix(45), mix(45), (a * 255.0) as u8]
        })
    })
}
