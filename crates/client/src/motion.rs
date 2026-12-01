//! Weighty player locomotion.
//!
//! Turn time, acceleration and stopping time come from the champion's
//! `weight` (or explicit timings), so a king turns like a king instead of
//! snapping to a new heading. The walk animation advances from distance
//! covered rather than wall-clock time, which keeps the feet planted while
//! speeding up, slowing down and turning.
//!
//! This is deliberately float-based and lives on the render tick; minions and
//! structures keep their existing simple movement.

use std::f32::consts::{PI, TAU};

use glam::Vec3;

use crate::champion::{ChampionConfig, Gait};
use crate::scene::{HeightGrid, WorldCollision};

/// The most a step lifts the lightest champion, in world units.
const STEP_LIFT: f32 = 14.0;
/// Default peak of a long bound, world units.
const BOUND_LIFT: f32 = 52.0;
/// Default peak of a heavy stomp, world units.
const STOMP_LIFT: f32 = 5.0;
const SETTLE_LIFT: f32 = 10.0;
const HOVER_LIFT: f32 = 7.0;
const HOVER_PERIOD: f32 = 2.6;

#[derive(Debug, Clone, Copy)]
pub struct Locomotion {
    /// Radians per second. A heavy champion needs longer to come round.
    pub turn_rate: f32,
    pub accel: f32,
    pub decel: f32,
    pub stride: f32,
    /// 1 for a feather, 0 for a colossus.
    pub lightness: f32,
    pub bounce: f32,
    pub gait: Gait,
    pub step_lift: f32,
    pub weight: f32,
}

impl Locomotion {
    pub fn new(champion: &ChampionConfig, walk_loop_ms: f32) -> Self {
        let handling = champion.handling();
        let turn_time = handling.turn_time.max(0.02);
        let accel_time = handling.accel_time.max(0.001);
        let stop_time = handling.stop_time.max(0.001);
        let stride = if champion.stride > 0.0 {
            champion.stride
        } else {
            champion.speed * walk_loop_ms / 1000.0
        };
        let gait = champion.gait();
        let step_lift = if champion.step_lift > 0.0 {
            champion.step_lift
        } else {
            match gait {
                Gait::Bound => BOUND_LIFT,
                Gait::Stomp => STOMP_LIFT,
                Gait::Glide => 0.0,
                Gait::Stride => STEP_LIFT,
            }
        };
        Self {
            // handling.turn_time is the time for a half turn.
            turn_rate: PI / turn_time,
            accel: champion.speed / accel_time,
            decel: champion.speed / stop_time,
            stride: stride.max(1.0),
            lightness: handling.lightness,
            bounce: champion.bounce.max(0.0),
            gait,
            step_lift,
            weight: champion.weight.unwrap_or(0.0).clamp(0.0, 100.0),
        }
    }
}

pub struct PlayerMotion {
    locomotion: Locomotion,
    speed: f32,
    travelled: f32,
    resting: f32,
    was_moving: bool,
    pub lift: f32,
    stretch: f32,
    step_index: i64,
    footfall: f32,
}

#[derive(Debug, Clone, Copy)]
pub struct StepResult {
    pub pos: Vec3,
    pub yaw: f32,
    pub moving: bool,
    /// Remaining angle to the requested heading, in radians.
    pub facing_error: f32,
    /// Strength of a footfall this frame (0 none, 1 a hard landing), for
    /// dust and landing sounds. Drawing only.
    pub footfall: f32,
}

fn angle_delta(target: f32, current: f32) -> f32 {
    let mut delta = (target - current) % TAU;
    if delta > PI {
        delta -= TAU;
    } else if delta < -PI {
        delta += TAU;
    }
    delta
}

impl PlayerMotion {
    pub fn new(champion: &ChampionConfig, walk_loop_ms: f32) -> Self {
        Self {
            locomotion: Locomotion::new(champion, walk_loop_ms),
            speed: 0.0,
            travelled: 0.0,
            resting: 0.0,
            was_moving: false,
            lift: 0.0,
            stretch: 1.0,
            step_index: 0,
            footfall: 0.0,
        }
    }

    pub fn reset(&mut self) {
        self.speed = 0.0;
        self.travelled = 0.0;
        self.resting = 0.0;
        self.was_moving = false;
        self.lift = 0.0;
        self.stretch = 1.0;
        self.step_index = 0;
        self.footfall = 0.0;
    }

    /// Vertical squash (below 1) or stretch (above 1) of the drawn body.
    /// Feet stay at the ground; this never changes the match position.
    pub fn stretch(&self) -> f32 {
        self.stretch
    }

    pub fn gait(&self) -> Gait {
        self.locomotion.gait
    }

    /// One step's worth of drawing: body lift, body stretch, and a footfall
    /// pulse for dust and sound. The three are computed together so a bound's
    /// landing squash always lands with its dust.
    fn lift_for(&mut self, dt: f32, moved: f32, moving: bool) -> f32 {
        self.footfall = 0.0;
        let gait = self.locomotion.gait;
        let spring = self.locomotion.lightness * self.locomotion.lightness * self.locomotion.bounce;
        if gait == Gait::Glide {
            self.was_moving = moving;
            self.resting += dt;
            self.travelled = 0.0;
            self.lift += (0.0 - self.lift) * (1.0 - (-dt / 0.08).exp());
            self.stretch += (1.0 - self.stretch) * (1.0 - (-dt / 0.10).exp());
            return 0.0;
        }
        if spring <= 0.0 && gait == Gait::Stride {
            return 0.0;
        }
        let (want, want_stretch) = if moving {
            self.was_moving = true;
            self.resting = 0.0;
            self.travelled += moved;
            let steps = if gait == Gait::Bound { 1.0 } else { 2.0 };
            let cycles = self.travelled / self.locomotion.stride;
            let index = (cycles * steps).floor() as i64;
            let phase = (cycles * steps).fract();
            if index != self.step_index {
                self.step_index = index;
                self.footfall = match gait {
                    Gait::Bound => 0.9,
                    Gait::Stomp => (self.locomotion.weight / 100.0).powf(1.2),
                    Gait::Stride => 0.15 + 0.5 * (self.locomotion.weight / 100.0),
                    Gait::Glide => 0.0,
                };
            }
            let wave = (phase * PI).sin().abs();
            let lift = match gait {
                // A long, hanging bound: one leap per stride, with a launch
                // stretch and a landing squash carried in `want_stretch`.
                Gait::Bound => {
                    self.locomotion.step_lift * wave.powf(0.72) * (0.55 + 0.45 * spring.min(1.2))
                }
                // The heavy champions keep their feet close to the ground
                // and put the weight into the landing instead.
                Gait::Stomp => {
                    self.locomotion.step_lift
                        * wave
                        * (0.35 + 0.65 * (1.0 - self.locomotion.lightness))
                }
                Gait::Stride | Gait::Glide => self.locomotion.step_lift * wave * spring,
            };
            let stretch = match gait {
                Gait::Bound => 1.0 + 0.11 * (phase * PI).cos(),
                Gait::Stomp => 1.0 - 0.055 * (1.0 - self.locomotion.lightness) * wave.powi(3),
                Gait::Stride => 1.0 + 0.015 * (phase * TAU).cos(),
                Gait::Glide => 1.0,
            };
            (lift, stretch)
        } else {
            if self.was_moving {
                self.was_moving = false;
                self.resting = 0.0;
                self.travelled = 0.0;
                self.step_index = 0;
            }
            self.resting += dt;
            let settle =
                SETTLE_LIFT * (-self.resting / 0.12).exp() * (self.resting * PI / 0.11).sin().abs();
            let eased = (self.resting / 0.6).min(1.0);
            let hover =
                HOVER_LIFT * eased * (0.5 - 0.5 * (self.resting * TAU / HOVER_PERIOD).cos());
            // A heavy body settles with one last small compression.
            let settle_squash = 1.0
                - 0.05
                    * (1.0 - self.locomotion.lightness)
                    * (-self.resting / 0.16).exp()
                    * (self.resting * PI / 0.12).sin().abs();
            ((settle + hover) * spring.min(1.2), settle_squash)
        };
        let blend = 1.0 - (-dt / 0.035).exp();
        self.lift += (want - self.lift) * blend;
        self.stretch += (want_stretch - self.stretch) * blend;
        self.lift.max(0.0)
    }

    /// Advance one frame. `desired` is the direction the player is pointing
    /// at; `None` means coast to a stop in the current facing.
    #[allow(clippy::too_many_arguments)]
    pub fn step(
        &mut self,
        mut pos: Vec3,
        yaw: f32,
        desired: Option<Vec3>,
        top_speed: f32,
        speed_mult: f32,
        dt: f32,
        height: &HeightGrid,
        collision: &WorldCollision,
    ) -> StepResult {
        let dt = dt.clamp(0.0, 0.25);
        let desired = desired.and_then(|direction| {
            let flat = Vec3::new(direction.x, 0.0, direction.z);
            (flat.length_squared() > 1e-6).then(|| flat.normalize())
        });

        let mut yaw = yaw;
        let (target_speed, facing_error) = if let Some(direction) = desired {
            let wanted_yaw = direction.x.atan2(direction.z);
            let delta = angle_delta(wanted_yaw, yaw);
            let max_turn = self.locomotion.turn_rate * dt;
            yaw += delta.clamp(-max_turn, max_turn);
            let error = angle_delta(wanted_yaw, yaw).abs();
            // Move while turning, but slower the further the body is from
            // the requested heading. The floor keeps the first tick moving.
            let agreement = error.cos().max(0.0);
            let scale = 0.2 + 0.8 * agreement;
            (top_speed * speed_mult * scale, error)
        } else {
            (0.0, 0.0)
        };

        if self.speed < target_speed {
            self.speed = (self.speed + self.locomotion.accel * dt).min(target_speed);
        } else {
            self.speed = (self.speed - self.locomotion.decel * dt).max(target_speed);
        }

        let facing = Vec3::new(yaw.sin(), 0.0, yaw.cos());
        let mut moved = 0.0;
        if self.speed > 0.01 {
            let next = collision.slide_move(pos, facing * self.speed * dt, height);
            moved = Vec3::new(next.x - pos.x, 0.0, next.z - pos.z).length();
            if moved <= 1e-4 && desired.is_none() {
                self.speed = 0.0;
            }
            pos = next;
            pos.y = height.height_at(pos.x, pos.z);
        }

        let moving = self.speed > 2.0;
        let footfall = self.lift_for(dt, moved, moving);

        StepResult {
            pos,
            yaw,
            moving,
            facing_error,
            footfall,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::champion::ChampionConfig;

    fn champion(weight: f32) -> ChampionConfig {
        serde_json::from_str(&format!(
            r#"{{
                "name": "test",
                "model": 1,
                "idle": 1,
                "walk": 2,
                "scale": 1.0,
                "health": 100,
                "mana": 100,
                "damage": 1,
                "attack_range": 100,
                "attack_interval": 1.0,
                "speed": 400,
                "ranged_auto": false,
                "q_damage": 1,
                "r_damage": 1,
                "e_heal": 1,
                "e_shield": 1,
                "w_distance": 1,
                "weight": {weight}
            }}"#
        ))
        .unwrap()
    }

    #[test]
    fn heavier_champions_turn_and_accelerate_slower() {
        let light = Locomotion::new(&champion(10.0), 700.0);
        let heavy = Locomotion::new(&champion(90.0), 700.0);
        assert!(heavy.turn_rate < light.turn_rate);
        assert!(heavy.accel < light.accel);
        assert!(heavy.decel < light.decel);
        assert!(heavy.lightness < light.lightness);
    }

    #[test]
    fn default_stride_follows_top_speed_and_walk_loop() {
        let locomotion = Locomotion::new(&champion(50.0), 500.0);
        assert!((locomotion.stride - 200.0).abs() < 0.01);
    }

    #[test]
    fn angle_delta_takes_the_short_way_round() {
        assert!((angle_delta(0.1, 6.2) - 0.183).abs() < 0.01);
        assert!((angle_delta(6.2, 0.1) + 0.183).abs() < 0.01);
    }

    fn gait_champion(gait: &str, step_lift: f32, weight: f32) -> ChampionConfig {
        serde_json::from_str(&format!(
            r#"{{
                "name": "test",
                "model": 1,
                "idle": 1,
                "walk": 2,
                "scale": 1.0,
                "health": 100,
                "mana": 100,
                "damage": 1,
                "attack_range": 100,
                "attack_interval": 1.0,
                "speed": 400,
                "ranged_auto": false,
                "q_damage": 1,
                "r_damage": 1,
                "e_heal": 1,
                "e_shield": 1,
                "w_distance": 1,
                "weight": {weight},
                "gait": "{gait}",
                "step_lift": {step_lift},
                "stride": 300,
                "bounce": 1.6
            }}"#
        ))
        .unwrap()
    }

    #[test]
    fn a_bound_lifts_and_footfalls_more_than_a_stride() {
        let mut stride = PlayerMotion::new(&gait_champion("stride", 14.0, 20.0), 700.0);
        let mut bound = PlayerMotion::new(&gait_champion("bound", 58.0, 20.0), 700.0);
        let mut stride_peak = 0.0f32;
        let mut bound_peak = 0.0f32;
        let mut bound_steps = 0;
        let mut stride_steps = 0;
        for _ in 0..120 {
            stride_peak = stride_peak.max(stride.lift_for(1.0 / 60.0, 5.0, true));
            if stride.footfall > 0.0 {
                stride_steps += 1;
            }
            bound_peak = bound_peak.max(bound.lift_for(1.0 / 60.0, 5.0, true));
            if bound.footfall > 0.0 {
                bound_steps += 1;
            }
        }
        assert!(bound_peak > stride_peak * 2.0, "{bound_peak} {stride_peak}");
        assert!(bound_steps >= 1, "a bound lands");
        assert!(stride_steps >= 2, "a stride has alternating footfalls");
        assert!(bound.stretch() > 1.0 || bound.lift > 0.0);
    }

    #[test]
    fn a_heavy_champion_stomps_instead_of_bounding() {
        let heavy = gait_champion("stride", 14.0, 90.0);
        assert_eq!(heavy.gait(), Gait::Stomp);
        let monkey = gait_champion("bound", 58.0, 18.0);
        assert_eq!(monkey.gait(), Gait::Bound);
        let handling = monkey.handling();
        assert!(handling.turn_time < 0.3, "{:?}", handling);
        assert!(
            Locomotion::new(&monkey, 700.0).turn_rate
                > Locomotion::new(&champion(90.0), 700.0).turn_rate
        );
    }
}
