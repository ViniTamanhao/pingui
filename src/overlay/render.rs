use crate::{animation::Rect, config::Ring};

#[derive(Clone, Copy, PartialEq)]
pub(super) struct Frame {
    pub bounds: Rect,
    pub radius: f64,
    pub ring_alpha: f64,
    pub scrim: u8,
}

#[derive(Clone, Copy, Default)]
pub(super) struct Damage {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

impl Damage {
    fn full(size: (i32, i32)) -> Self {
        Self {
            left: 0,
            top: 0,
            right: size.0,
            bottom: size.1,
        }
    }

    fn union(self, other: Self) -> Self {
        Self {
            left: self.left.min(other.left),
            top: self.top.min(other.top),
            right: self.right.max(other.right),
            bottom: self.bottom.max(other.bottom),
        }
    }

    pub fn empty(self) -> bool {
        self.left >= self.right || self.top >= self.bottom
    }
}

impl Frame {
    pub const TRANSPARENT: Self = Self {
        bounds: Rect {
            x: 0.,
            y: 0.,
            width: 1.,
            height: 1.,
        },
        radius: 0.,
        ring_alpha: 0.,
        scrim: 0,
    };

    fn padding(self, ring: &Ring) -> f64 {
        if self.ring_alpha > 0. {
            ring.width + ring.glow_radius + 1.
        } else {
            1.
        }
    }

    fn area(self, size: (i32, i32), ring: &Ring) -> Damage {
        let pad = self.padding(ring);
        let Rect {
            x,
            y,
            width,
            height,
        } = self.bounds;
        Damage {
            left: (x - pad).floor().clamp(0., f64::from(size.0)) as i32,
            right: (x + width + pad).ceil().clamp(0., f64::from(size.0)) as i32,
            top: (y - pad).floor().clamp(0., f64::from(size.1)) as i32,
            bottom: (y + height + pad).ceil().clamp(0., f64::from(size.1)) as i32,
        }
    }

    fn perimeter(self, size: (i32, i32), ring: &Ring) -> [Damage; 4] {
        if self.ring_alpha == 0. {
            return [Damage::default(); 4];
        }
        let area = self.area(size, ring);
        let Rect {
            x,
            y,
            width,
            height,
        } = self.bounds;
        let inset = self.radius + 1.;
        let top_end = ((y + inset).ceil() as i32).clamp(area.top, area.bottom);
        let bottom_start = ((y + height - inset).floor() as i32).clamp(top_end, area.bottom);
        let left_end = ((x + inset).ceil() as i32).clamp(area.left, area.right);
        let right_start = ((x + width - inset).floor() as i32).clamp(left_end, area.right);
        [
            Damage {
                bottom: top_end,
                ..area
            },
            Damage {
                top: bottom_start,
                ..area
            },
            Damage {
                right: left_end,
                top: top_end,
                bottom: bottom_start,
                ..area
            },
            Damage {
                left: right_start,
                top: top_end,
                bottom: bottom_start,
                ..area
            },
        ]
    }

    pub fn damage(
        self,
        old: Option<Self>,
        size: (i32, i32),
        ring: &Ring,
    ) -> impl Iterator<Item = Damage> {
        let old_scrim = old.map_or(0, |old| old.scrim);
        let (before, after) = if old_scrim == self.scrim && self.scrim == 0 {
            (
                old.map_or([Damage::default(); 4], |old| old.perimeter(size, ring)),
                self.perimeter(size, ring),
            )
        } else {
            let mut after = [Damage::default(); 4];
            after[0] = if old_scrim != self.scrim {
                Damage::full(size)
            } else {
                let new_area = self.area(size, ring);
                old.map_or(new_area, |old| new_area.union(old.area(size, ring)))
            };
            ([Damage::default(); 4], after)
        };
        before
            .into_iter()
            .chain(after)
            .filter(|damage| !damage.empty())
    }
}

pub(super) fn draw(
    pixels: &mut [u32],
    size: (i32, i32),
    damage: Damage,
    frame: Frame,
    ring: &Ring,
) {
    let stride = size.0 as usize;
    let area = frame.area(size, ring);
    let Rect {
        x,
        y,
        width,
        height,
    } = frame.bounds;
    let radius = frame.radius;
    let [from, to] = ring
        .gradient
        .unwrap_or([ring.color; 2])
        .map(|color| color.0);
    let background = u32::from(frame.scrim) << 24;
    let alpha = frame.ring_alpha;
    let glow = if ring.glow_radius > 0. {
        ring.glow_opacity
    } else {
        0.
    };
    for row in damage.top..damage.bottom {
        let start = row as usize * stride;
        let pixels = &mut pixels[start..start + stride];
        pixels[damage.left as usize..damage.right as usize].fill(background);
        if row < area.top || row >= area.bottom || alpha == 0. && frame.scrim == 0 {
            continue;
        }
        let py = f64::from(row) + 0.5;
        let qy = (py - (y + height / 2.)).abs() - height / 2. + radius;
        let left = area.left.max(damage.left);
        let right = area.right.min(damage.right);
        if left >= right {
            continue;
        }
        // Most rows have a broad, wholly transparent center. Only sample their edges.
        let inner_left = ((x + radius + 1.).ceil() as i32).clamp(left, right);
        let inner_right = ((x + width - radius - 1.).floor() as i32).clamp(inner_left, right);
        let spans = if py >= y + 1. && py <= y + height - 1. {
            pixels[inner_left as usize..inner_right as usize].fill(0);
            [left..inner_left, inner_right..right]
        } else {
            [left..right, right..right]
        };
        for span in spans {
            for col in span {
                let px = f64::from(col) + 0.5;
                let qx = (px - (x + width / 2.)).abs() - width / 2. + radius;
                let distance = if qx > 0. && qy > 0. {
                    (qx * qx + qy * qy).sqrt()
                } else {
                    qx.max(qy)
                } - radius;
                let scrim = f64::from(frame.scrim) * (distance + 0.5).clamp(0., 1.);
                let coverage =
                    (distance + 0.5).clamp(0., 1.) * (ring.width - distance + 0.5).clamp(0., 1.);
                let outer = distance - ring.width;
                let halo = if glow > 0. && outer > -0.5 && outer < ring.glow_radius {
                    let t = outer.max(0.) / ring.glow_radius;
                    glow * ((-4.5 * t * t).exp() - (-4.5_f64).exp())
                } else {
                    0.
                };
                let t = ((px - x) / width).clamp(0., 1.);
                let color =
                    |index: usize| f64::from(from[index]) * (1. - t) + f64::from(to[index]) * t;
                let opacity = alpha * color(3) / 255. * (coverage + (1. - coverage) * halo);
                let a = (opacity * 255. + (1. - opacity) * scrim).round() as u32;
                let rgb = |index| (opacity * color(index)).round() as u32;
                pixels[col as usize] = (a << 24) | (rgb(0) << 16) | (rgb(1) << 8) | rgb(2);
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn scrim_keeps_the_cutout_clear_and_clears_old_pixels() {
        let size = (64, 64);
        let ring = Ring::default();
        let mut pixels = vec![0; 64 * 64];
        let first = Frame {
            bounds: Rect {
                x: 10.,
                y: 10.,
                width: 20.,
                height: 20.,
            },
            radius: 4.,
            ring_alpha: 1.,
            scrim: 40,
        };
        for damage in first.damage(None, size, &ring) {
            draw(&mut pixels, size, damage, first, &ring);
        }
        assert_eq!(pixels[0], 40 << 24);
        assert_eq!(pixels[20 * 64 + 20], 0);
        assert_ne!(pixels[20 * 64 + 31] & 0x00ff_ffff, 0);
        let second = Frame {
            ring_alpha: 0.,
            scrim: 0,
            ..first
        };
        for damage in second.damage(Some(first), size, &ring) {
            draw(&mut pixels, size, damage, second, &ring);
        }
        assert!(pixels.iter().all(|&pixel| pixel == 0));
    }
}
