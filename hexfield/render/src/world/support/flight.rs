//! 空袭演出时间轴。载机、弹药和防空交火都在同一条路径上采样。
use crate::hexmap::{HEX_RADIUS, SQRT3};
use bevy::prelude::*;
use std::f32::consts::{PI, TAU};

pub(super) const BOMB_FLIGHT: f32 = 0.95;
pub(super) const AA_FLIGHT: f32 = 0.42;
const ENTRY_TIME: f32 = 1.8;
const DROP_RANGE: f32 = 5.5 * SQRT3 * HEX_RADIUS;
const BOMB_SPEED: f32 = 24.0;
const ORBIT_RADIUS: f32 = 32.0;
const ORBIT_TIME: f32 = 3.8;
const BURST_INTERVAL: f32 = 0.105;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum AirRun {
    Strafe,
    Bomb,
}

#[derive(Clone, Copy)]
pub(super) struct Action {
    pub at: f32,
    pub target: Vec3,
    pub pulse: usize,
}

pub(super) struct Flight {
    pub run: AirRun,
    pub dir: Vec3,
    pub right: Vec3,
    origin: Vec3,
    turn_at: f32,
    pub exit_at: f32,
    pub actions: Vec<Action>,
}

fn smooth(x: f32) -> f32 {
    let x = x.clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

// 美术模型以局部 +X 为机头，+Y 为机背。
pub(super) fn orientation(direction: Vec3, bank: f32) -> Quat {
    let yaw = -direction.z.atan2(direction.x);
    let pitch = direction.y.atan2(direction.xz().length());
    Quat::from_rotation_y(yaw) * Quat::from_rotation_z(pitch) * Quat::from_rotation_x(bank)
}

impl Flight {
    pub fn new(run: AirRun, center: Vec3, dir: Vec3, targets: &[Vec3]) -> Self {
        let right = Vec3::new(-dir.z, 0.0, dir.x);
        let mut actions = Vec::new();
        let mut origin = center;
        origin.y = targets.iter().map(|p| p.y).fold(center.y, f32::max);
        let (turn_at, exit_at) = match run {
            AirRun::Strafe => {
                origin.y += 29.0;
                // 稀疏区域也要看得到几组点射。密集区域则按规则层顺序逐目标扫过。
                let groups = targets.len().max(3);
                for i in 0..groups {
                    let target = targets[i * targets.len() / groups];
                    for pulse in 0..3 {
                        actions.push(Action {
                            at: ENTRY_TIME
                                + 0.32
                                + i as f32 * (ORBIT_TIME - 0.65) / groups as f32
                                + pulse as f32 * BURST_INTERVAL,
                            target,
                            pulse,
                        });
                    }
                }
                // 扫射结束后沿盘旋弧再转半圈，在朝向来袭一侧的切线上离场。
                let end = ENTRY_TIME + 1.5 * ORBIT_TIME;
                (end, end + 2.1)
            }
            AirRun::Bomb => {
                origin.y += 34.0;
                // 取各目标的释放圆与进场直线的近端交点，侧方目标也保持相同投放距离。
                for &target in targets {
                    let offset = target - center;
                    let side = offset.dot(right);
                    let along =
                        offset.dot(dir) - (DROP_RANGE.powi(2) - side * side).max(0.0).sqrt();
                    actions.push(Action {
                        at: along / BOMB_SPEED,
                        target,
                        pulse: 0,
                    });
                }
                actions.sort_by(|a, b| a.at.total_cmp(&b.at));
                let first = actions[0].at;
                origin += dir * (first * BOMB_SPEED);
                for a in &mut actions {
                    a.at += ENTRY_TIME - first;
                }
                let turn = actions.last().unwrap().at + BOMB_FLIGHT + 0.14;
                (turn, turn + PI * 15.0 / BOMB_SPEED + 3.5)
            }
        };
        Self {
            run,
            dir,
            right,
            origin,
            turn_at,
            exit_at,
            actions,
        }
    }

    /// 位置、机头朝向和滚转角；交火时的闪避/受创叠加在这条基础航线上。
    pub fn pose(&self, t: f32) -> (Vec3, Quat) {
        let d = self.dir;
        let r = self.right;
        match self.run {
            AirRun::Strafe => {
                let elapsed = t - ENTRY_TIME;
                let angle = TAU * (elapsed / ORBIT_TIME).clamp(0.0, 1.5);
                let (sin, cos) = angle.sin_cos();
                let outward = d * sin - r * cos;
                let tangent = d * cos + r * sin;
                // 在盘旋弧上两次压低高度、向圈内切入，再拉起进入下一段。
                let dip = (angle.sin()).powi(2);
                let radius = ORBIT_RADIUS - 8.0 * dip;
                let slope = (2.0 * angle).sin();
                let track = tangent * radius - outward * (8.0 * slope) - Vec3::Y * (4.0 * slope);
                let home_leg = (t - self.turn_at).max(0.0);
                let orbit_speed = TAU * ORBIT_RADIUS / ORBIT_TIME;
                let pos = self.origin + outward * radius - Vec3::Y * (4.0 * dip)
                    + d * (elapsed.min(0.0) - home_leg) * orbit_speed
                    + (-d * 25.0 + Vec3::Y * 4.0) * home_leg.powi(2);
                let bank = smooth(elapsed / 0.26) * smooth((self.turn_at - t) / 0.38);
                let mut rotation = orientation(track, 0.48 * bank);
                // 相邻点射之间逐渐换瞄；点射期间机头与曳光共线。
                let next = self.actions.partition_point(|a| a.at < t);
                let aimed = |a: &Action| orientation(a.target - pos, 0.48 * bank);
                rotation = match (next.checked_sub(1), self.actions.get(next)) {
                    (None, Some(a)) => rotation.slerp(aimed(a), smooth((t - a.at + 0.45) / 0.45)),
                    (Some(i), Some(a)) => {
                        let prev = &self.actions[i];
                        aimed(prev).slerp(aimed(a), smooth((t - prev.at) / (a.at - prev.at)))
                    }
                    (Some(i), None) => aimed(&self.actions[i])
                        .slerp(rotation, smooth((t - self.actions[i].at) / 0.42)),
                    _ => rotation,
                };
                (pos, rotation)
            }
            AirRun::Bomb => {
                let elapsed = (t - self.turn_at).max(0.0);
                let angle = (elapsed * BOMB_SPEED / 15.0).min(PI);
                let (sin, cos) = angle.sin_cos();
                let home_leg = (elapsed - PI * 15.0 / BOMB_SPEED).max(0.0);
                let pos = self.origin
                    + d * ((t.min(self.turn_at) - ENTRY_TIME - home_leg) * BOMB_SPEED)
                    + (d * sin + r * (1.0 - cos)) * 15.0
                    + (-d * 14.0 + Vec3::Y * 2.0) * home_leg.powi(2);
                (pos, orientation(d * cos + r * sin, 0.8 * sin))
            }
        }
    }
}

pub(super) fn aa_impact_times(count: usize, first_action: f32) -> impl Iterator<Item = f32> {
    let last = first_action - 0.42;
    let gap = ((last - 0.85) / count.saturating_sub(1).max(1) as f32).clamp(0.0, 0.2);
    (0..count).map(move |i| last - (count - 1 - i) as f32 * gap)
}

pub(super) fn bomb_pose(from: Vec3, to: Vec3, age: f32) -> (Vec3, Quat) {
    let t = (age / BOMB_FLIGHT).clamp(0.0, 1.0);
    let mut pos = from.lerp(to, t);
    pos.y = from.y + (to.y - from.y) * t * t;
    let mut tangent = to - from;
    tangent.y *= 2.0 * t;
    (pos, orientation(tangent, 0.0))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cannon_tracks_the_target_through_each_burst() {
        let center = Vec3::new(43.0, 2.0, -24.0);
        let targets = [center + Vec3::X * 13.0, center - Vec3::Z * 20.0];
        let flight = Flight::new(AirRun::Strafe, center, Vec3::Z, &targets);
        for a in &flight.actions {
            let (pos, rotation) = flight.pose(a.at);
            let aim = (a.target - pos).normalize();
            assert!(aim.y < 0.0 && (rotation * Vec3::X).dot(aim) > 0.999);
        }
        let orbit_point =
            |fraction| flight.pose(ENTRY_TIME + ORBIT_TIME * fraction).0.xz() - center.xz();
        for quarter in 0..4 {
            assert!(
                orbit_point(quarter as f32 / 4.0)
                    .dot(orbit_point((quarter + 1) as f32 / 4.0))
                    .abs()
                    < 0.01
            );
        }
    }

    #[test]
    fn cannon_sortie_finishes_its_bursts_and_heads_back_to_the_callers_side() {
        let dir = Vec3::new(0.6, 0.0, -0.8);
        let flight = Flight::new(AirRun::Strafe, Vec3::ZERO, dir, &[Vec3::ZERO]);
        assert!(flight.actions.last().unwrap().at < flight.turn_at);
        let (before, _) = flight.pose(flight.turn_at - 0.001);
        let (turn, _) = flight.pose(flight.turn_at);
        let (after, _) = flight.pose(flight.turn_at + 0.001);
        assert!((turn - before).normalize().dot(-dir) > 0.999);
        assert!((after - turn).distance(turn - before) < 0.001);

        let (exit, heading) = flight.pose(flight.exit_at);
        assert!((exit - before).dot(dir) < -ORBIT_RADIUS);
        assert!((heading * Vec3::X).dot(-dir) > 0.999);
    }

    #[test]
    fn bombs_reach_offset_targets_before_the_aircraft_turns_home() {
        let center = Vec3::new(-22.0, 8.0, 55.0);
        let dir = Vec3::new(-0.6, 0.0, 0.8);
        let targets = [center + Vec3::new(26.0, 12.0, 0.0), center - Vec3::Z * 24.0];
        let flight = Flight::new(AirRun::Bomb, center, dir, &targets);
        for action in &flight.actions {
            let (from, _) = flight.pose(action.at);
            assert!((from.xz().distance(action.target.xz()) - DROP_RANGE).abs() < 0.001);
            let (impact, _) = bomb_pose(from, action.target, BOMB_FLIGHT + 0.23);
            assert!(impact.distance(action.target) < 0.001);
            let (jet, rot) = flight.pose(action.at + BOMB_FLIGHT);
            let advance = (jet - from).dot(dir);
            assert!(advance > 0.0 && advance < DROP_RANGE * 0.5);
            assert!((rot * Vec3::X).dot(dir) > 0.999);
        }
        let (_, homeward) = flight.pose(flight.exit_at);
        assert!((homeward * Vec3::X).dot(dir) < -0.999);
    }
}
