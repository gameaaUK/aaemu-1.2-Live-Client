// Corridor check tests (World.AiPathCollisionCheck): the pass with an injected ray query, so
// it runs without a physics world. The fake ray hits whenever the segment passes through the
// obstacle point within 5 cm; `ray_once` applies the end margin itself.

use std::collections::VecDeque;

use aaemu_physics::math::Vec3 as PVec3;
use aaemu_physics::world::EntIdx;

use crate::systems::ai::collision::query::Hit;
use crate::systems::ai::geodata as geo;
use crate::systems::skills::controllers::Vec3;

fn v(x: f32, y: f32) -> Vec3 {
    Vec3::new(x, y, 1.0)
}

/// A ray closure reporting a hit whenever the segment crosses `obstacle` (2D) within 5 cm.
fn hits_obstacle(obstacle: (f32, f32)) -> impl FnMut(Vec3, Vec3) -> Option<Hit> {
    move |a, b| {
        let (dx, dy) = (b.x - a.x, b.y - a.y);
        let len = ((dx * dx + dy * dy).sqrt()).max(1e-6);
        let t = ((obstacle.0 - a.x) * dx + (obstacle.1 - a.y) * dy) / (len * len);
        if t <= 0.0 || t >= 1.0 {
            return None;
        }
        let px = a.x + t * dx;
        let py = a.y + t * dy;
        let perp = ((obstacle.0 - px).powi(2) + (obstacle.1 - py).powi(2)).sqrt();
        if perp > 0.05 {
            return None;
        }
        Some(Hit {
            pos: PVec3::new(px, py, 1.0),
            normal: PVec3::new(-dx / len, -dy / len, 0.0),
            dist: t * len,
            owner: None,
            water: false,
            surface: 1,
            ent: EntIdx(1),
        })
    }
}

fn run(start: Vec3, path: Vec<Vec3>, rays: &mut usize, obstacle: (f32, f32)) -> VecDeque<Vec3> {
    let mut ray = hits_obstacle(obstacle);
    geo::pull_around_colliders(1, start, &path.into(), rays, &mut ray)
}

fn run_ray(
    start: Vec3,
    path: Vec<Vec3>,
    rays: &mut usize,
    ray: &mut dyn FnMut(Vec3, Vec3) -> Option<Hit>,
) -> VecDeque<Vec3> {
    geo::pull_around_colliders(1, start, &path.into(), rays, ray)
}

#[test]
fn blocked_segment_is_pulled_around_the_obstacle() {
    let path = vec![v(10.0, 0.0)];
    let out = run(v(0.0, 0.0), path.clone(), &mut 0, (5.0, 0.0));
    assert_eq!(out.len(), 2, "a detour point was inserted");
    assert_eq!(out[1], v(10.0, 0.0), "the original waypoint is kept");
    let detour = out[0];
    assert!(detour != path[0], "the detour replaces the straight pull");
    // The detour is on one side of the obstacle at the smallest radius (tie -> +y first).
    assert!((detour.x - 5.0).abs() < 1e-3, "detour at the obstacle line: {detour:?}");
    assert!((detour.y - 0.5).abs() < 1e-3, "nearest-side candidate: {detour:?}");
}

#[test]
fn clear_path_is_returned_unchanged() {
    let path = vec![v(4.0, 0.0), v(10.0, 2.0)];
    let out = run(v(0.0, 0.0), path.clone(), &mut 0, (5.0, 8.0));
    assert_eq!(out, VecDeque::from(path.clone()), "no segment is blocked");
}

#[test]
fn ray_budget_stops_the_pass_and_keeps_the_planned_path() {
    // Every segment reports a blocking hit, so nothing can be fixed: the path is returned as
    // planned once the budget is spent.
    let path = vec![v(10.0, 0.0), v(20.0, 0.0)];
    let mut rays = 0usize;
    let out = run_ray(v(0.0, 0.0), path.clone(), &mut rays, &mut |a, b| {
        let len = ((b.x - a.x).powi(2) + (b.y - a.y).powi(2)).sqrt().max(1e-6);
        Some(Hit {
            pos: PVec3::new(a.x, a.y, a.z),
            normal: PVec3::new(1.0, 0.0, 0.0),
            dist: 1.0,
            owner: None,
            water: false,
            surface: 1,
            ent: EntIdx(1),
        })
        .filter(|_| 1.0 < len - 0.3)
    });
    assert_eq!(out, VecDeque::from(path.clone()), "unfixable segments keep the old behavior");
    assert_eq!(rays, super::PATH_MAX_RAYS, "the pass stops at the ray budget");
}
