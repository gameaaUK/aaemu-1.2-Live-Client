//! Geodata (navmesh) for the AI: the CryEngine `.bai` files ([`bai`]), `AiGeoDataManager`
//! ([`manager`]) and the A* `PathNode` ([`astar`]), plus the world-side entry points the AI and
//! the height queries use (`Npc.FindPath`, `WorldTemplate.GeoData.GetHeight`).
//!
//! Every world template gets an `AiGeoData` at startup (`WorldManager.LoadWorlds`); the `.bai`
//! files are only read with `World.GeoDataMode` (zone folders at startup like
//! `LoadZoneBaiFiles`, the 4x4 path blocks of a cell when the cell is first used).

pub mod astar;
pub mod bai;
pub mod funnel;
pub mod graph;
pub mod manager;
#[cfg(test)]
mod corridor_tests;
#[cfg(test)]
mod real_data;

use std::collections::{HashMap, VecDeque};
use std::sync::{Arc, RwLock};
use std::time::Duration;

use crate::systems::ai::collision;

use crate::data::client_files::ClientFileManager;
use crate::server::GameServer;
use crate::systems::npcs::heightmap::HeightmapWorlds;
use crate::systems::skills::controllers::Vec3;
use crate::world::WorldObject;

use self::bai::{BaiFiles, UsedAreaNames};
use self::graph::DEFAULT_AGENT_RADIUS;
use self::manager::{AiGeoData, GeoError, TerrainHeights};
use super::framework::AiCtx;

/// The client files as a bai source.
pub struct ClientBaiFiles(pub Arc<ClientFileManager>);

impl BaiFiles for ClientBaiFiles {
    fn files_in_directory(&self, dir: &str, pattern: &str) -> Vec<String> {
        self.0.files_in_directory(dir, pattern, true)
    }

    fn file_exists(&self, name: &str) -> bool {
        self.0.file_exists(name)
    }

    fn read_file(&self, name: &str) -> Option<Vec<u8>> {
        self.0.read_file(name)
    }
}

/// The heightmap of one world template as the geodata's terrain fallback.
pub struct HeightmapTerrain {
    pub worlds: Arc<HeightmapWorlds>,
    pub template_id: u32,
}

impl TerrainHeights for HeightmapTerrain {
    fn raw_height(&self, x: i32, y: i32) -> Result<f32, GeoError> {
        match self.worlds.template(self.template_id) {
            Some(t) => t
                .get_raw_height_map_height(self.worlds.files(), x, y)
                .map_err(|_| GeoError),
            None => Ok(0.0),
        }
    }

    fn height(&self, x: f32, y: f32) -> Result<f32, GeoError> {
        self.worlds
            .world_height(self.template_id, x, y)
            .map_err(|_| GeoError)
    }
}

/// `WorldTemplate.GeoData` of every template (`server.systems.ai.geodata`).
#[derive(Debug, Default)]
pub struct GeoDataStore {
    by_template: RwLock<HashMap<u32, Arc<AiGeoData>>>,
}

impl GeoDataStore {
    /// The geodata of a world template.
    pub fn get(&self, template_id: u32) -> Option<Arc<AiGeoData>> {
        self.by_template
            .read()
            .expect("geodata poisoned")
            .get(&template_id)
            .cloned()
    }

    /// Installs one template's geodata (startup / tests).
    pub fn install(&self, g: Arc<AiGeoData>) {
        self.by_template
            .write()
            .expect("geodata poisoned")
            .insert(g.template_id, g);
    }

    pub fn len(&self) -> usize {
        self.by_template.read().expect("geodata poisoned").len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }
}

/// Startup: an `AiGeoDataManager` per world template (`worldTemplate.GeoData.Load()` is a
/// no-op) and, with `GeoDataMode`, `LoadZoneBaiFiles` for every template.
pub fn start(server: &Arc<GameServer>) {
    let Some(heights) = server.systems.npcs.heightmaps.get() else {
        return;
    };
    let enabled = server.config.world.geo_data_mode;
    let files: Arc<dyn BaiFiles + Send + Sync> = Arc::new(ClientBaiFiles(heights.files().clone()));
    let used = Arc::new(UsedAreaNames::default());
    let mut all: HashMap<u32, Arc<AiGeoData>> = HashMap::new();
    for t in server.game_data.worlds.templates() {
        let terrain: Arc<dyn TerrainHeights> = Arc::new(HeightmapTerrain {
            worlds: heights.clone(),
            template_id: t.id,
        });
        let g = Arc::new(AiGeoData::new(
            t,
            enabled,
            files.clone(),
            used.clone(),
            Some(terrain),
        ));
        if enabled {
            g.zone_bai();
            if server.config.world.pre_load_geodata {
                let t0 = std::time::Instant::now();
                let n = g.prewarm();
                tracing::info!(
                    "geodata pre-warm: {} cells of {} in {} ms",
                    n,
                    t.name,
                    t0.elapsed().as_millis()
                );
            }
        }
        all.insert(t.id, g.clone());
        server.systems.ai.geodata.install(g);
    }
    // WorldManager.GetHeight: the navmesh first with GeoDataMode
    heights.install_geo_data(Arc::new(move |template_id, x, y, z| {
        all.get(&template_id)
            .map_or(0.0, |g| g.get_height(Vec3::new(x, y, z)))
    }));
}

/// The four cells sharing an edge with a player's current cell.
const BAI_PREWARM_NEIGHBOURS: [(i32, i32); 4] = [(-1, 0), (1, 0), (0, -1), (0, 1)];

/// Warm one cell per pass, independently of the AI and collision ticks. Await each load so a
/// slow read cannot queue duplicate or stale requests. Route lookups can still race a prewarm
/// and wait for the same cell to finish loading.
pub(super) fn start_bai_prewarm(server: &Arc<GameServer>) {
    if !(server.config.world.geo_data_mode && server.config.world.prewarm_navmesh) {
        return;
    }
    let weak = Arc::downgrade(server);
    tokio::spawn(async move {
        let mut iv = tokio::time::interval(Duration::from_millis(500));
        iv.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
        loop {
            iv.tick().await;
            let Some(server) = weak.upgrade() else { return };
            let candidate = bai_prewarm_candidate(&server);
            drop(server);
            let Some((geo, x, y)) = candidate else {
                continue;
            };
            if tokio::task::spawn_blocking(move || {
                geo.cell_bai(x, y);
                tracing::debug!(world = %geo.world_name, cell = ?(x, y), "navmesh cell prewarmed");
            })
            .await
            .is_err()
            {
                tracing::warn!(cell = ?(x, y), "navmesh prewarm task panicked");
            }
        }
    });
}

fn bai_prewarm_candidate(server: &GameServer) -> Option<(Arc<AiGeoData>, i32, i32)> {
    let mut focus = Vec::new();
    for world in server.world.worlds() {
        let Some(geo) = server.systems.ai.geodata.get(world.template.id) else {
            continue;
        };
        for p in world.all_characters() {
            let pos = world.world_pos_rot(&WorldObject::from(&p));
            let (cx, cy) = manager::to_cell_index(Vec3::new(pos.x, pos.y, pos.z));
            if geo.is_cell_prewarm_needed(cx, cy) {
                return Some((geo, cx, cy));
            }
            focus.push((geo.clone(), cx, cy));
        }
    }
    for (dx, dy) in BAI_PREWARM_NEIGHBOURS {
        for (geo, cx, cy) in &focus {
            let (x, y) = (cx + dx, cy + dy);
            if geo.is_cell_prewarm_needed(x, y) {
                return Some((geo.clone(), x, y));
            }
        }
    }
    None
}

/// The geodata of the world an object is in.
fn geo_of(server: &GameServer, obj: &WorldObject) -> Option<Arc<AiGeoData>> {
    let world = crate::systems::skills::geometry::world_of(server, obj)?;
    server.systems.ai.geodata.get(world.template.id)
}

/// `ParentWorld.Template.GeoData.GetHeight(pos)` (raw heightmap fallback; 0 without data).
pub fn geo_data_height(server: &GameServer, obj: &WorldObject, pos: Vec3) -> f32 {
    match geo_of(server, obj) {
        Some(g) => g.get_height(pos),
        None => 0.0,
    }
}

/// The route from the NPC to `target` as `FoundPath` (see [`npc_find_path`]); the number of
/// raw steps, `None` when there is no geodata or the search failed (`FoundPath` is then empty).
/// Also used for the walk home of a returning NPC, which has no victim.
pub fn plan_route(c: &mut AiCtx<'_>, target: Vec3) -> Option<usize> {
    let me = super::npc::world_pos(c.server, &c.obj);
    c.ai.path_node.start_point_pos = me;
    c.ai.path_node.end_point_pos = target;
    c.ai.path_node.zone_key = c.obj.transform().zone_id;
    c.ai.path_node.found_path.clear();
    let geo = geo_of(c.server, &c.obj)?;
    let (start, end) = (c.ai.path_node.start_point_pos, c.ai.path_node.end_point_pos);
    let smooth = match c
        .ai
        .path_node
        .find_smooth_path(&geo, start, end, DEFAULT_AGENT_RADIUS)
    {
        Ok(s) => s,
        Err(e) => {
            tracing::error!("FindPath for npc {}: {}", c.npc.obj_id, e.0);
            return None;
        }
    };
    let raw_steps = match smooth {
        Some(s) => {
            c.ai.path_node.found_path = s.points.into();
            s.corridor_len
        }
        None => fallback_path(c, &geo, start, end, me, target)?,
    };
    // `World.AiPathCollisionCheck` (Rust only): the navmesh says a corridor is walkable at the
    // probe radius, but the client stops a remote NPC on the collider entity that sits inside it
    // (brush, trunk, rock); that mismatch is what makes an aggroed NPC run in place against the
    // obstacle until the next waypoint past it. Pull the path around colliders so the polyline
    // the client walks is one its capsule can actually pass.
    if c.server.config.world.ai_path_collision_check {
        let adjusted = corridor_clear_path(c, &c.ai.path_node.found_path);
        c.ai.path_node.found_path = adjusted;
    }
    // Chase regeneration compares with the victim's actual position, not a node's centroid.
    c.ai.path_node.end_point_pos = target;
    Some(raw_steps)
}

/// Walking ray height (m) above the path points for the corridor check.
const PATH_RAY_HEIGHT: f32 = 0.5;
/// A collider hit within this distance (m) of the segment end is fine: the waypoint is past it.
const PATH_END_MARGIN: f32 = 0.3;
/// Offsets (m) tried around a blocking collider, nearest first.
const DETOUR_RADII: [f32; 4] = [0.5, 1.0, 1.5, 2.0];
/// Ray budget of one corridor pass so a heavily blocked path cannot make a plan arbitrarily
/// expensive; the remaining segments keep the old behavior when the budget is spent.
const PATH_MAX_RAYS: usize = 24;

/// One raycast of the corridor pass. `ray` receives the segment at the walking ray height and
/// reports the raw hit; a hit within `PATH_END_MARGIN` of the segment end does not block.
fn blocking_hit(
    rays: &mut usize,
    ray: &mut dyn FnMut(Vec3, Vec3) -> Option<collision::query::Hit>,
    a: Vec3,
    b: Vec3,
) -> Option<collision::query::Hit> {
    *rays += 1;
    let hit = ray(a, b)?;
    (hit.dist < segment_len(a, b) - PATH_END_MARGIN).then_some(hit)
}

fn segment_len(a: Vec3, b: Vec3) -> f32 {
    ((b.x - a.x).powi(2) + (b.y - a.y).powi(2) + (b.z - a.z).powi(2)).sqrt()
}

/// Detour candidates around a blocking hit on the segment `from` -> `to`, ordered by the walk
/// length they add (tie-break deterministic). The hit normal points back at the ray origin, so
/// the open side is the normal side; candidates fan out along it toward the obstacle edge.
pub fn detour_candidates(from: Vec3, to: Vec3, hit: &collision::query::Hit) -> Vec<Vec3> {
    let dx = to.x - from.x;
    let dy = to.y - from.y;
    let dl = (dx * dx + dy * dy).sqrt();
    let mut out = Vec::new();
    for &r in &DETOUR_RADII {
        // Normal fan: straight off the hit face, then the two tangential sides.
        let mut dirs: Vec<(f32, f32)> = vec![(hit.normal.x, hit.normal.y)];
        if dl > 0.0 {
            dirs.push((-dy / dl, dx / dl));
            dirs.push((dy / dl, -dx / dl));
        }
        for (nx, ny) in dirs {
            let p = Vec3::new(hit.pos.x + nx * r, hit.pos.y + ny * r, hit.pos.z);
            let cost = hypot_xy(from.x, from.y, hit.pos.x, hit.pos.y)
                + hypot_xy(hit.pos.x, hit.pos.y, p.x, p.y)
                + hypot_xy(p.x, p.y, to.x, to.y);
            out.push((cost, p));
        }
    }
    out.sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
    out.into_iter().map(|(_, p)| p).collect()
}

fn hypot_xy(ax: f32, ay: f32, bx: f32, by: f32) -> f32 {
    ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt()
}

/// The path with blocked segments pulled around colliders; segments the pass cannot fix stay as
/// planned (the old behavior). Needs the physics world of the instance; without it the path is
/// returned unchanged. `ray` receives the segment at the walking ray height and reports the
/// blocking hit (hits within `PATH_END_MARGIN` of the segment end do not block).
pub fn pull_around_colliders(
    npc_id: u32,
    start: Vec3,
    path: &VecDeque<Vec3>,
    rays: &mut usize,
    ray: &mut dyn FnMut(Vec3, Vec3) -> Option<collision::query::Hit>,
) -> VecDeque<Vec3> {
    if path.is_empty() {
        return path.clone();
    }
    let mut out: VecDeque<Vec3> = VecDeque::new();
    let mut prev = start;
    for &p in path.iter() {
        if p == prev {
            out.push_back(p);
            continue;
        }
        if *rays >= PATH_MAX_RAYS {
            out.push_back(p);
            prev = p;
            continue;
        }
        let Some(hit) = blocking_hit(rays, ray, prev, p) else {
            out.push_back(p);
            prev = p;
            continue;
        };
        for cand in detour_candidates(prev, p, &hit) {
            if *rays >= PATH_MAX_RAYS {
                break;
            }
            if blocking_hit(rays, ray, prev, cand).is_some() {
                continue;
            }
            if *rays >= PATH_MAX_RAYS {
                break;
            }
            if blocking_hit(rays, ray, cand, p).is_some() {
                continue;
            }
            out.push_back(cand);
            tracing::info!(
                npc = npc_id,
                hit = ?hit.owner,
                dist = hit.dist,
                "corridor detour inserted: {} -> {:?}",
                hit.dist,
                cand
            );
            break;
        }
        out.push_back(p);
        prev = p;
    }
    out
}

/// The `World.AiPathCollisionCheck` pass over a planned route (see `pull_around_colliders`).
pub fn corridor_clear_path(c: &AiCtx<'_>, path: &VecDeque<Vec3>) -> VecDeque<Vec3> {
    if path.is_empty() {
        return path.clone();
    }
    let instance_id = c.obj.transform().instance_id;
    if collision::phys_world(c.server, instance_id).is_none() {
        return path.clone();
    }
    let mut rays = 0usize;
    let ignored = [(collision::world::ObjKind::Unit, c.obj.obj_id())];
    let start = c.ai.path_node.start_point_pos;
    let npc_id = c.npc.obj_id;
    let result = pull_around_colliders(
        npc_id,
        start,
        path,
        &mut rays,
        &mut |a, b| {
            collision::raycast_ignoring_objects(
                c.server,
                instance_id,
                [a.x, a.y, a.z + PATH_RAY_HEIGHT],
                [b.x, b.y, b.z + PATH_RAY_HEIGHT],
                collision::query::mask::SOLID,
                collision::query::ray_flags::DEFAULT,
                &ignored,
            )
            .flatten()
        },
    );
    result
}

/// `Npc.FindPath(abuser)`: a route from the NPC to the abuser as `FoundPath`; a chased player
/// gets the debug chat lines the C# sends.
///
/// The route is the navmesh corridor pulled tight with the funnel algorithm (or the straight
/// line when it crosses only linked triangles), see [`PathNode::find_smooth_path`]. When the
/// navmesh cannot give one (waypoint zones, edges unknown, forbidden areas in the way) the C#
/// pipeline remains: the A* node positions, `ReducePath`.
pub fn npc_find_path(c: &mut AiCtx<'_>, abuser: &WorldObject) {
    let target = super::npc::world_pos(c.server, abuser);
    let Some(raw_steps) = plan_route(c, target) else {
        return;
    };
    if let Some(p) = abuser.as_player() {
        crate::world::session::send_message(
            p,
            -2,
            &format!(
                "Aggro from {}, getting attack path in {}/{} steps",
                c.npc.obj_id,
                c.ai.path_node.found_path.len(),
                raw_steps
            ),
        );
        for v in &c.ai.path_node.found_path {
            crate::world::session::send_message(
                p,
                -2,
                &format!("Path step -> <{}, {}, {}>", v.x, v.y, v.z),
            );
        }
    }
}

/// The C# route: the A* node positions with the NPC and the target as end points, reduced by
/// `ReducePath`. Returns the number of raw steps; `None` after logging an exception.
fn fallback_path(
    c: &mut AiCtx<'_>,
    geo: &AiGeoData,
    start: Vec3,
    end: Vec3,
    me: Vec3,
    target: Vec3,
) -> Option<usize> {
    let mut res_list = match c.ai.path_node.find_path(geo, start, end) {
        Ok(r) => r,
        Err(e) => {
            tracing::error!("FindPath for npc {}: {}", c.npc.obj_id, e.0);
            return None;
        }
    };
    // The enclosing nodes select topology, not mandatory detours through the start
    // and goal triangle centroids. Native direct paths (0x31062728) use actor positions.
    if let Some(first) = res_list.first_mut() {
        *first = me;
    }
    if res_list.len() > 1 {
        *res_list.last_mut().expect("nonempty path") = target;
    }
    if res_list.last() != Some(&target) {
        res_list.push(target);
    }
    match geo.reduce_path(&res_list, 10) {
        Ok(r) => c.ai.path_node.found_path = r,
        Err(GeoError) => {
            tracing::error!(
                "ReducePath for npc {}: NullReferenceException (no bai at the start node)",
                c.npc.obj_id
            );
            return None;
        }
    }
    Some(res_list.len())
}
