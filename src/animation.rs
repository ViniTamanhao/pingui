#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Rect {
    pub x: f64,
    pub y: f64,
    pub width: f64,
    pub height: f64,
}

#[derive(Clone, Copy)]
pub struct Physics {
    pub stiffness: f64,
    pub damping_ratio: f64,
    pub epsilon: f64,
    pub max_duration: f64,
}

pub struct Spring<const N: usize> {
    pub value: [f64; N],
    goal: [f64; N],
    velocity: [f64; N],
    elapsed: f64,
    pub moving: bool,
}

impl<const N: usize> Spring<N> {
    pub fn new(value: [f64; N]) -> Self {
        Self {
            value,
            goal: value,
            velocity: [0.; N],
            elapsed: 0.,
            moving: false,
        }
    }

    pub fn retarget(&mut self, goal: [f64; N]) {
        if self.goal != goal {
            self.goal = goal;
            self.elapsed = 0.;
            self.moving = true;
        }
    }

    pub fn advance(&mut self, dt: f64, physics: Physics) {
        if !self.moving {
            return;
        }
        self.elapsed += dt;
        let frequency = physics.stiffness.sqrt();
        let decay = frequency * physics.damping_ratio;
        let discriminant = decay * decay - physics.stiffness;
        let (c, s) = if discriminant < -1e-8 {
            let w = (-discriminant).sqrt();
            let e = (-decay * dt).exp();
            (e * (w * dt).cos(), e * (w * dt).sin() / w)
        } else if discriminant > 1e-8 {
            let w = discriminant.sqrt();
            let slow = (-physics.stiffness / (decay + w) * dt).exp();
            let fast = (-(decay + w) * dt).exp();
            ((slow + fast) / 2., (slow - fast) / (2. * w))
        } else {
            let e = (-decay * dt).exp();
            (e, e * dt)
        };
        let mut settled = true;
        for i in 0..N {
            let x = self.value[i] - self.goal[i];
            let v = self.velocity[i];
            let offset = (c + decay * s) * x + s * v;
            let velocity = (c - decay * s) * v - physics.stiffness * s * x;
            self.value[i] = self.goal[i] + offset;
            self.velocity[i] = velocity;
            settled &=
                offset.abs() <= physics.epsilon && velocity.abs() <= physics.epsilon * frequency;
        }
        if settled || self.elapsed >= physics.max_duration {
            self.value = self.goal;
            self.velocity = [0.; N];
            self.moving = false;
        }
    }
}

pub struct Fade {
    pub value: f64,
    from: f64,
    goal: f64,
    elapsed: f64,
}

impl Fade {
    pub fn new() -> Self {
        Self {
            value: 0.,
            from: 0.,
            goal: 0.,
            elapsed: 0.,
        }
    }

    pub fn retarget(&mut self, goal: f64) {
        if self.goal != goal {
            self.from = self.value;
            self.goal = goal;
            self.elapsed = 0.;
        }
    }

    pub fn advance(&mut self, dt: f64, duration: f64) {
        if self.moving() {
            self.elapsed += dt;
            let t = (self.elapsed / duration).min(1.);
            self.value = if t == 1. {
                self.goal
            } else {
                self.from + (self.goal - self.from) * t * t * (3. - 2. * t)
            };
        }
    }

    pub fn moving(&self) -> bool {
        self.value != self.goal
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn physics(damping_ratio: f64) -> Physics {
        Physics {
            stiffness: 260.,
            damping_ratio,
            epsilon: 0.05,
            max_duration: 5.,
        }
    }

    #[test]
    fn converges_for_all_damping_regimes() {
        for damping in [0.5, 1., 2.] {
            let mut spring = Spring::new([0.]);
            spring.retarget([100.]);
            for _ in 0..360 {
                spring.advance(1. / 120., physics(damping));
            }
            assert_eq!(spring.value, [100.]);
            assert!(!spring.moving);
        }
    }

    #[test]
    fn interpolates_bounds_and_preserves_position_when_retargeted() {
        let mut spring = Spring::new([0., 20., 50., 90., 6.]);
        spring.retarget([100., 60., 150., 190., 12.]);
        spring.advance(1. / 60., physics(1.));
        let [x, y, width, height, radius] = spring.value;
        assert!((0. ..100.).contains(&x));
        assert!((20. ..60.).contains(&y));
        assert!((50. ..150.).contains(&width));
        assert!((90. ..190.).contains(&height));
        assert!((6. ..12.).contains(&radius));
        let before = spring.value;
        spring.retarget([0., 20., 50., 90., 6.]);
        assert_eq!(spring.value, before);
    }

    #[test]
    fn snaps_when_duration_expires() {
        let mut spring = Spring::new([0.]);
        spring.retarget([100.]);
        spring.advance(
            0.05,
            Physics {
                max_duration: 0.05,
                ..physics(1.)
            },
        );
        assert_eq!(spring.value, [100.]);
        assert!(!spring.moving);
    }
}
