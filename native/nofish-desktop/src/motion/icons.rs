//! Console 图标的两条独立时间线。悬停控制放大程度，按压控制相对收缩和回弹。

// 临界阻尼跟随悬停目标。约 50 毫秒到达目标距离的六成，移动时保留当前速度。
const RESPONSE: f64 = 42.0;

#[derive(Clone, Copy, Default)]
struct Focus {
    value: f64,
    velocity: f64,
}

impl Focus {
    fn follow(&mut self, target: f64, dt: f64) -> bool {
        let offset = self.value - target;
        if offset == 0. && self.velocity == 0. {
            return false;
        }
        if dt <= 0. {
            return true;
        }
        // 用解析解按实际间隔推进，目标改变时不重新开始计时，也不引入弹跳。
        let decay = (-RESPONSE * dt).exp();
        let step = (self.velocity + RESPONSE * offset) * dt;
        self.value = target + (offset + step) * decay;
        self.velocity = (self.velocity - RESPONSE * step) * decay;
        if (self.value - target).abs() < 0.0001 && self.velocity.abs() < 0.004 {
            self.value = target;
            self.velocity = 0.;
            return false;
        }
        true
    }
}

const PUSH_SECONDS: f32 = 0.128;
const SETTLE_SECONDS: f32 = 0.096;

// 两端的速度为零，接合处不产生突跳。
fn smooth(t: f32) -> f32 {
    t * t * (3. - 2. * t)
}

#[derive(Clone, Copy, Default)]
struct Track {
    start: f32,
    goal: f32,
    elapsed: f32,
    value: f32,
}

impl Track {
    fn sample(&mut self, goal: f32, dt: f32, length: f32, curve: impl FnOnce(f32) -> f32) -> bool {
        if self.goal != goal {
            // 快速扫过或中途反向，从最后显示的位置接续。
            self.start = self.value;
            self.goal = goal;
            self.elapsed = 0.;
        }
        if self.start == goal {
            return false;
        }
        self.elapsed += dt;
        if self.elapsed >= length {
            self.value = goal;
            self.start = goal;
            return false;
        }
        self.value = self.start + (goal - self.start) * curve(self.elapsed);
        true
    }
}

#[derive(Clone, Copy, Default)]
pub(super) struct IconMotion {
    focus: Focus,
    push: Track,
}

impl IconMotion {
    pub(super) fn advance(&mut self, focus: f64, down: bool, dt: f64) -> bool {
        let tracking = self.focus.follow(focus, dt);
        let dt = dt as f32;
        let pressing = self.push.sample(
            if down { 1. } else { 0. },
            dt,
            PUSH_SECONDS + SETTLE_SECONDS,
            |time| {
                // 先稍微越过落点，再沿第二段曲线回正。松开时沿相同节奏反向。
                if time < PUSH_SECONDS {
                    let p = time / PUSH_SECONDS;
                    1.05 * smooth(p + p * (1. - p) * (2. / 3.))
                } else {
                    1. + 0.05 * smooth(1. - (time - PUSH_SECONDS) / SETTLE_SECONDS)
                }
            },
        );
        tracking || pressing
    }

    pub(super) fn scale(&self) -> f32 {
        let zoom = 1. + 0.58 * self.focus.value;
        (zoom * (1. - 0.06 * f64::from(self.push.value))) as f32
    }

    pub(super) fn glow(&self) -> u32 {
        (self.push.value.clamp(0., 1.) * 116.).round() as u32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hover_and_release_follow_time_across_refresh_rates() {
        // 同一时刻的图标大小不应依赖屏幕刷新率。
        let mut samples = Vec::new();
        for hz in [60, 90, 120, 144, 165, 240] {
            let mut icon = IconMotion::default();
            let mut run = |goal, down, ms: f64| {
                let frames = (ms * hz as f64 / 1000.).floor() as usize;
                let dt = 1. / hz as f64;
                for _ in 0..frames {
                    icon.advance(goal, down, dt);
                }
                icon.advance(goal, down, (ms / 1000. - frames as f64 * dt).max(0.));
                icon.scale()
            };
            let values = [
                run(1., false, 50.),
                run(1., false, 300.),
                run(1., true, 128.),
                run(1., true, 100.),
                run(1., false, 128.),
                run(1., false, 100.),
                run(0., false, 200.),
                run(0., false, 150.),
            ];
            let [enter, peak, pushed, held, rebound, returned, leaving, idle] = values;
            assert!((1.34..1.4).contains(&enter));
            assert_eq!(peak, 1.58);
            assert!(pushed < held && (1.47..1.50).contains(&held));
            assert!(rebound > peak && rebound < 1.60);
            assert_eq!(returned, peak);
            assert!((1.0..1.02).contains(&leaving));
            assert_eq!(idle, 1.);
            assert!(!icon.advance(0., false, 0.));
            samples.push(values);
        }
        for other in &samples[1..] {
            for (a, b) in samples[0].iter().zip(other) {
                assert!((a - b).abs() < 0.00001);
            }
        }
    }

    #[test]
    fn moving_target_preserves_velocity_without_bouncing() {
        let mut focus = Focus::default();
        focus.follow(1., 0.035);
        let velocity = focus.velocity;
        assert!(velocity > 0.);
        let target = focus.value;
        focus.follow(target, 0.);
        assert_eq!(focus.velocity, velocity);
        focus.follow(target, 0.001);
        assert!(focus.velocity > 0.9 * velocity);
        for hz in [60, 120, 144, 240] {
            let mut icon = IconMotion::default();
            let mut previous = 1.;
            let mut falling = false;
            for frame in 0..=hz {
                let t = frame as f64 / hz as f64;
                let target = 0.5 - 0.5 * (t * std::f64::consts::TAU).cos();
                icon.advance(target, false, 1. / hz as f64);
                let zoom = icon.scale();
                assert!((1.0..=1.58).contains(&zoom));
                if zoom < previous {
                    falling = true;
                }
                if falling {
                    assert!(zoom <= previous);
                }
                previous = zoom;
            }
            assert!(falling);
            assert!(!icon.advance(0., false, 0.5));
            assert_eq!(icon.scale(), 1.);
        }
    }

    #[test]
    fn rapid_retargeting_starts_at_the_visible_size_and_finishes() {
        let mut icon = IconMotion::default();
        for i in 0..160 {
            let old = icon.scale();
            let focus = if i % 5 < 3 { 1. } else { 0. };
            let down = i % 2 == 0;
            icon.advance(focus, down, 0.);
            assert_eq!(icon.scale(), old);
            icon.advance(focus, down, 1. / 120.);
            assert!((0.93..1.60).contains(&icon.scale()));
        }
        assert!(!icon.advance(0., false, 1.));
        assert_eq!(icon.scale(), 1.);
        assert_eq!(icon.glow(), 0);
    }
}
