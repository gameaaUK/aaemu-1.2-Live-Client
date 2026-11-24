//! `Core/Managers/AiGeodataManager` (`AiGeoDataManager`, one per world template) and the
//! navmesh part of `WorldTemplate` / `WorldCell` (`LoadZoneBaiFiles`, `WorldCell.LoadBaiFiles`,
//! `GetBaiByPos`).
//!
//! Every folder that loads is also merged into the template's [`NavGraph`] (engine-style
//! cross-sector graph, see [`super::graph`]); A* and `GetHeight` use it.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, MutexGuard};

use crate::data::world_templates::{WorldTemplate, CELL_SIZE, REGION_SIZE, SECTORS_PER_CELL};
use crate::systems::skills::controllers::{calculate_distance, Vec3};

use super::bai::{
    length, sub, AreasMission, BaiFiles, BaiWorld, BaseBaiLoader, LinkDescriptor, NodeRef,
    PolygonArea, UsedAreaNames,
};
use super::graph::NavGraph;

/// navType of a triangle node.
pub const NAV_TRIANGULAR: u16 = 2;

/// `Vector3.ToCellIndex()`.
pub fn to_cell_index(p: Vec3) -> (i32, i32) {
    (
        (f64::from(p.x / 1024.0)).floor() as i32,
        (f64::from(p.y / 1024.0)).floor() as i32,
    )
}

/// `Vector3.ToPathsIndex()`.
pub fn to_paths_index(p: Vec3) -> (i32, i32) {
    (
        (f64::from(p.x / 256.0)).floor() as i32,
        (f64::from(p.y / 256.0)).floor() as i32,
    )
}

/// An exception thrown inside a geodata lookup (`IndexOutOfRangeException`,
/// `NullReferenceException`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GeoError;

impl std::fmt::Display for GeoError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("geodata lookup failed")
    }
}

impl std::error::Error for GeoError {}

/// The raw heightmap height lookup the geodata falls back to
/// (`WorldTemplate.GetRawHeightMapHeight(x, y)` / `GetHeight(x, y)`), provided by the
/// heightmap owner.
pub trait TerrainHeights: Send + Sync {
    /// `GetRawHeightMapHeight((int)x, (int)y)` (`Err` = the C# exception).
    fn raw_height(&self, x: i32, y: i32) -> Result<f32, GeoError>;
    /// `WorldTemplate.GetHeight(x, y)` (bilinear).
    fn height(&self, x: f32, y: f32) -> Result<f32, GeoError>;
}

/// A loaded bai set shared by a zone or a path block.
pub type BaiRef = Arc<BaseBaiLoader>;

/// Logs how long a lazy cell load took when it is dropped (`min_ms` = quiet below that); one
/// shared shape for the navmesh, heightmap and collision cell loads that happen on first contact
/// inside the AI tick (a slow one stalls the whole sequential pass).
pub struct LoadTimer<'a> {
    pub what: &'static str,
    pub world: &'a str,
    pub cell: (i32, i32),
    pub started: std::time::Instant,
    pub min_ms: u128,
}

impl Drop for LoadTimer<'_> {
    fn drop(&mut self) {
        let ms = self.started.elapsed().as_millis();
        if ms >= self.min_ms {
            tracing::info!(
                "lazy cell load: {} {:?} of {} took {ms} ms",
                self.what,
                self.cell,
                self.world
            );
        }
    }
}

/// The whole bai state of a template in ONE lock domain.
pub struct GeoState {
    /// Every loaded folder merged into one graph.
    pub nav: NavGraph,
    /// `PathBaiLoader`.
    pub path_bai: HashMap<(u32, u32), BaiRef>,
    /// `ZoneBaiLoader` (zone key -> loader), in `ZoneKeys` order.
    pub zone_bai: Vec<(u32, BaiRef)>,
    pub zone_loaded: bool,
    /// `WorldCell.BaiLoader[4, 4]` per loaded cell (`x * cell_y + y`).
    pub cells: Vec<Option<[[Option<BaiRef>; 4]; 4]>>,
    /// Designer patrol paths cached per zone (`areasmission0.bai`, #153).
    pub zone_designer_paths: HashMap<u32, Vec<PolygonArea>>,
}

/// So existing `graph().nodes` / `.stats` / `.enclosing` call sites keep working on the guard.
impl std::ops::Deref for GeoState {
    type Target = NavGraph;
    fn deref(&self) -> &NavGraph {
        &self.nav
    }
}

/// `AiGeoDataManager` + the bai data of its `WorldTemplate`.
pub struct AiGeoData {
    pub template_id: u32,
    pub world_name: String,
    /// `CellX` / `CellY`.
    pub cell_x: i32,
    pub cell_y: i32,
    /// `ZoneKeyByRegions` (the same sector grid `WorldTemplate::zone_id_at` uses), copied once.
    zone_key_by_regions: Vec<u32>,
    /// `regions_y` (`CellY * SECTORS_PER_CELL`) for the sector index of [`Self::zone_key_of`].
    regions_y: i32,
    /// `ZoneKeyByRegions[cellX * 16, cellY * 16]` for every cell (`x * cell_y + y`).
    cell_zone_keys: Vec<u32>,
    zone_keys: Vec<u32>,
    zone_origins: HashMap<u32, (i32, i32)>,
    terrain: Option<Arc<dyn TerrainHeights>>,
    /// `GeoDataMode` (bai files are only read when set).
    pub enabled: bool,
    files: Arc<dyn BaiFiles + Send + Sync>,
    used_names: Arc<UsedAreaNames>,
    /// Hang fix 2026-11-07 (deliberate deviation from the C# lock shapes, documented in
    /// `todo/geodata_fix_server_hung`): the old design was `RwLock` graph + `OnceLock`
    /// zone/cell caches + `path_bai` `Mutex` + the shared `used_names` `Mutex`, entered
    /// from the AI tick, the Physics thread and EnterWorld workers; a first-contact cell
    /// load took `graph.write()` while another thread held a `graph.read()` guard and the
    /// cycle hung the process forever (`futex_wait`, 0% CPU). Single lock domain here:
    /// no lock ordering exists, so no cycle can form. Every public method takes `lock()`
    /// exactly once and calls internal `_locked` helpers that assume the guard is held.
    state: Mutex<GeoState>,
    contended_warned: std::sync::atomic::AtomicBool,
}

impl std::fmt::Debug for AiGeoData {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("AiGeoData")
            .field("template_id", &self.template_id)
            .field("world_name", &self.world_name)
            .field("enabled", &self.enabled)
            .finish()
    }
}

impl AiGeoData {
    /// `new AiGeoDataManager(worldTemplate)` (+ the template's bai state).
    pub fn new(
        template: &WorldTemplate,
        enabled: bool,
        files: Arc<dyn BaiFiles + Send + Sync>,
        used_names: Arc<UsedAreaNames>,
        terrain: Option<Arc<dyn TerrainHeights>>,
    ) -> Self {
        let mut cell_zone_keys = Vec::new();
        for cx in 0..template.cell_x {
            for cy in 0..template.cell_y {
                cell_zone_keys.push(
                    template
                        .zone_key_at(cx * SECTORS_PER_CELL, cy * SECTORS_PER_CELL)
                        .unwrap_or(0),
                );
            }
        }
        let count = (template.cell_x.max(0) * template.cell_y.max(0)) as usize;
        Self {
            template_id: template.id,
            world_name: template.name.clone(),
            cell_x: template.cell_x,
            cell_y: template.cell_y,
            zone_key_by_regions: template.zone_key_by_regions().to_vec(),
            regions_y: template.regions_y(),
            cell_zone_keys,
            zone_keys: template.zone_keys.clone(),
            zone_origins: template
                .xml_world
                .zones
                .iter()
                .map(|(k, z)| (*k, (z.origin_x, z.origin_y)))
                .collect(),
            enabled,
            files,
            used_names,
            terrain,
            state: Mutex::new(GeoState {
                nav: NavGraph::default(),
                path_bai: HashMap::new(),
                zone_bai: Vec::new(),
                zone_loaded: false,
                cells: (0..count).map(|_| None).collect(),
                zone_designer_paths: HashMap::new(),
            }),
            contended_warned: std::sync::atomic::AtomicBool::new(false),
        }
    }

    fn bai_world(&self) -> BaiWorld<'_> {
        BaiWorld {
            world_name: &self.world_name,
            zone_origins: &self.zone_origins,
            used_area_names: &self.used_names,
        }
    }

    /// Watchdog lock of the single state domain (hang fix, pathway 2). No lock ordering
    /// exists inside the domain, so no cycle can form; a long wait is either a slow cell
    /// load or a load call made while a guard is already held on the same thread — the
    /// watchdog turns the old silent permanent hang into a visible log line.
    pub fn lock(&self) -> MutexGuard<'_, GeoState> {
        let start = std::time::Instant::now();
        loop {
            if let Ok(g) = self.state.try_lock() {
                self.contended_warned.store(false, Ordering::Relaxed);
                return g;
            }
            let ms = start.elapsed().as_millis();
            if ms >= 2000 && !self.contended_warned.swap(true, Ordering::Relaxed) {
                tracing::warn!(
                    "geodata lock watchdog: waited {ms} ms for the state lock of {} \
                     (single lock domain: a long load, or a load function called while a \
                     guard is held on the same thread)",
                    self.world_name
                );
            }
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
    }

    /// `WorldTemplate.LoadZoneBaiFiles()` (done once; nothing without `GeoDataMode`), guard
    /// already held.
    fn load_zone(&self, s: &mut GeoState) {
        if s.zone_loaded {
            return;
        }
        if self.enabled {
            for &zone_key in &self.zone_keys {
                let folder = format!("game/worlds/{}/zone/{zone_key}", self.world_name);
                // GetFilesInDirectory(folder, "*.bai", false)
                if self.files.files_in_directory(&folder, "*.bai").is_empty() {
                    continue;
                }
                let loader = BaseBaiLoader::load_from_folder(
                    &self.bai_world(),
                    &*self.files,
                    &zone_key.to_string(),
                );
                s.zone_bai.push((zone_key, Arc::new(loader)));
            }
            for (_, l) in &s.zone_bai {
                s.nav.merge(l);
            }
        }
        s.zone_loaded = true;
    }

    /// Public `zone_bai`: returns an owned copy, so no guard escapes past the call.
    pub fn zone_bai(&self) -> Vec<(u32, BaiRef)> {
        let mut s = self.lock();
        self.load_zone(&mut s);
        s.zone_bai.clone()
    }

    /// Read a named patrol from the client in the NPC's own zone. Explicit patrols are
    /// independent of GeoDataMode, which controls navigation meshes and height lookups
    /// (#153; cache kept inside the single lock domain — `areasmission0.bai` reads go
    /// through `files`, never a second lock).
    pub(crate) fn designer_path(&self, name: &str, near: Vec3) -> Vec<Vec3> {
        let zone = self.zone_key_of(near);
        let mut s = self.lock();
        let paths = s.zone_designer_paths.entry(zone).or_insert_with(|| {
            let file = format!(
                "game/worlds/{}/zone/{zone}/areasmission0.bai",
                self.world_name
            );
            let (x, y) = self.zone_origins.get(&zone).copied().unwrap_or_default();
            let offset = Vec3::new(
                x as f32 * CELL_SIZE as f32,
                y as f32 * CELL_SIZE as f32,
                0.0,
            );
            self.files
                .read_file(&file)
                .and_then(|data| {
                    AreasMission::read(&data, zone, offset, &UsedAreaNames::default()).ok()
                })
                .map_or_else(Vec::new, |areas| areas.designer_paths)
        });
        paths
            .iter()
            .find(|path| path.name == name)
            .map_or_else(Vec::new, |path| path.points.clone())
    }

    /// The state guard (`graph()` keeps its historical name; `GeoState` derefs to `NavGraph`).
    /// Do not call the loading functions (`load_zone`, `load_cell`, `bai_by_pos`,
    /// `get_height`, ...) while holding it.
    pub fn graph(&self) -> MutexGuard<'_, GeoState> {
        self.lock()
    }

    /// `WorldTemplate.zone_key_at` for one sector, on the already-copied region array.
    fn zone_key_at_sector(&self, sx: i32, sy: i32) -> Option<u32> {
        let regions_x = self.cell_x * SECTORS_PER_CELL;
        if sx < 0 || sy < 0 || sx >= regions_x || sy >= self.regions_y {
            return None;
        }
        self.zone_key_by_regions
            .get((sx * self.regions_y + sy) as usize)
            .copied()
    }

    /// `WorldCell.LoadBaiFiles()` for one cell (once), guard already held.
    fn load_cell<'a>(
        &self,
        s: &'a mut GeoState,
        cx: i32,
        cy: i32,
        log_min_ms: u128,
    ) -> &'a [[Option<BaiRef>; 4]; 4] {
        let idx = (cx * self.cell_y + cy) as usize;
        if s.cells[idx].is_none() {
            let mut grid: [[Option<BaiRef>; 4]; 4] = Default::default();
            if self.enabled {
                // Lazy first-contact load, logged once per cell so a stall can be matched to
                // its cause (`log_min_ms` silences the startup pre-warm pass).
                let _log_load = LoadTimer {
                    what: "navmesh (bai) cell",
                    world: &self.world_name,
                    cell: (cx, cy),
                    started: std::time::Instant::now(),
                    min_ms: log_min_ms,
                };
                self.load_zone(s);
                if !s.zone_bai.is_empty() {
                    let zone_key = self.cell_zone_keys[idx];
                    let mut loaded = s
                        .zone_bai
                        .iter()
                        .find(|(k, _)| *k == zone_key)
                        .cloned();
                    if loaded.is_none() {
                        // The corner sector can sit outside every zone rect while the cell
                        // still contains zone bai: a single-zone instance's zone may start
                        // away from the world origin, so the Sharpwind Mine's interior cell
                        // (0-1024 m, the whole dungeon) resolved to zone key 0 and had no
                        // navmesh on the cell side — its mobs could not chase. Retry the
                        // cell center's sector, then a single-zone world's only zone, the
                        // same two answers `zone_key_of` gives for positions.
                        let center = self
                            .zone_key_at_sector(
                                cx * SECTORS_PER_CELL + SECTORS_PER_CELL / 2,
                                cy * SECTORS_PER_CELL + SECTORS_PER_CELL / 2,
                            )
                            .filter(|k| *k != 0);
                        let retry = center.or_else(|| {
                            s.zone_bai
                                .first()
                                .filter(|_| s.zone_bai.len() == 1)
                                .map(|(k, _)| *k)
                        });
                        loaded = retry.and_then(|k| {
                            s.zone_bai.iter().find(|(zk, _)| *zk == k).cloned()
                        });
                        if let Some((k, _)) = &loaded {
                            tracing::debug!(
                                "cell ({cx},{cy}) of {} uses zone {k} bai (corner sector maps to zone {zone_key})",
                                self.world_name
                            );
                        }
                    }
                    match loaded {
                        Some((_, l)) => {
                            let l = l.clone();
                            for row in grid.iter_mut() {
                                for slot in row.iter_mut() {
                                    *slot = Some(l.clone());
                                }
                            }
                        }
                        None => tracing::warn!(
                            "WorldTemplate {} has Zone bai files data loaded ({} zones), but could not find a matching file for this cell {zone_key}",
                            self.world_name,
                            s.zone_bai.len()
                        ),
                    }
                } else {
                    // Load the 4x4 grid of path folders into this cell
                    for y in 0..4 {
                        for x in 0..4 {
                            let path_x = (cx * 4 + x) as u32;
                            let path_y = (cy * 4 + y) as u32;
                            let folder = format!("{path_x:03}_{path_y:03}");
                            let loader = Arc::new(BaseBaiLoader::load_from_folder(
                                &self.bai_world(),
                                &*self.files,
                                &folder,
                            ));
                            s.nav.merge(&loader);
                            grid[x as usize][y as usize] = Some(loader.clone());
                            match s.path_bai.entry((path_x, path_y)) {
                                std::collections::hash_map::Entry::Occupied(_) => tracing::warn!(
                                    "PathBaiLoader already contains key ({path_x}, {path_y}) for template {}",
                                    self.world_name
                                ),
                                std::collections::hash_map::Entry::Vacant(e) => {
                                    e.insert(loader.clone());
                                }
                            }
                        }
                    }
                }
            }
            s.cells[idx] = Some(grid);
        }
        s.cells[idx].as_ref().expect("just set")
    }

    /// Public `cell_bai` (bounds check as before): returns an owned copy so no guard
    /// escapes past the call.
    pub fn cell_bai(&self, cell_x: i32, cell_y: i32) -> Option<[[Option<BaiRef>; 4]; 4]> {
        if cell_x < 0 || cell_y < 0 || cell_x >= self.cell_x || cell_y >= self.cell_y {
            return None;
        }
        let mut s = self.lock();
        Some(self.load_cell(&mut s, cell_x, cell_y, 0).clone())
    }

    /// Pathway 1 (2026-11-07, documented deviation from the lazy C# shape): load every
    /// cell once, single-threaded, before bots can enter — first-contact loads can then
    /// never race with graph readers at runtime.
    pub fn prewarm(&self) -> usize {
        let mut s = self.lock();
        if !self.enabled {
            return 0;
        }
        self.load_zone(&mut s);
        let count = (self.cell_x.max(0) * self.cell_y.max(0)) as usize;
            let cy_max = self.cell_y.max(1) as usize;
            for idx in 0..count {
                let cx = (idx / cy_max) as i32;
                let cy = (idx % cy_max) as i32;
                self.load_cell(&mut s, cx, cy, u128::MAX);
            }
        count
    }

    /// `WorldTemplate.GetZoneId(x, y)`: the zone key of the 64 m sector containing `pos` (0 when
    /// the sector is outside the world), the same lookup `WorldTemplate::zone_id_at` uses. A
    /// single-zone world (every instance map) is that zone outside the sector grid too, like
    /// `WorldInstance::zone_id_at`.
    fn zone_key_of(&self, pos: Vec3) -> u32 {
        if let [zone_key] = self.zone_keys.as_slice() {
            return *zone_key;
        }
        let sx = (pos.x / REGION_SIZE as f32) as i32;
        let sy = (pos.y / REGION_SIZE as f32) as i32;
        let regions_x = self.cell_x * SECTORS_PER_CELL;
        if sx < 0 || sy < 0 || sx >= regions_x || sy >= self.regions_y {
            return 0;
        }
        self.zone_key_by_regions
            .get((sx * self.regions_y + sy) as usize)
            .copied()
            .unwrap_or(0)
    }

    /// `WorldTemplate.GetBaiByPos(pos)` (`Err` = `IndexOutOfRangeException` for a cell outside
    /// the world).
    pub fn bai_by_pos(&self, pos: Vec3) -> Result<Option<BaiRef>, GeoError> {
        let mut s = self.lock();
        self.bai_by_pos_locked(&mut s, pos)
    }

    fn bai_by_pos_locked(&self, s: &mut GeoState, pos: Vec3) -> Result<Option<BaiRef>, GeoError> {
        self.load_zone(s);
        if !s.zone_bai.is_empty() {
            let zone_key = self.zone_key_of(pos);
            if let Some((_, l)) = s.zone_bai.iter().find(|(k, _)| *k == zone_key) {
                return Ok(Some(l.clone()));
            }
            // The position's zone ships no zone `.bai` of its own: keep the inherited C# TODO
            // behaviour (the first loaded zone) rather than returning no navmesh at all.
            tracing::debug!(
                "{} has zone bai files but none for zone {zone_key}; using the first zone",
                self.world_name
            );
            return Ok(s.zone_bai.first().map(|(_, l)| l.clone()));
        }
        let (cx, cy) = to_cell_index(pos);
        if cx < 0 || cy < 0 || cx >= self.cell_x || cy >= self.cell_y {
            return Err(GeoError);
        }
        self.load_cell(s, cx, cy, 0);
        let (px, py) = to_paths_index(pos);
        Ok(s.path_bai.get(&(px as u32, py as u32)).cloned())
    }

    /// `GetAvailablePoints(point)`: the links whose source is the node.
    pub fn available_points<'a>(
        &self,
        bai: &'a BaseBaiLoader,
        node: NodeRef,
    ) -> Vec<&'a LinkDescriptor> {
        let reader = &bai.net_mission_readers[node.reader];
        let id = i64::from(reader.nodes[node.node].id);
        reader
            .links_by_source
            .get(&id)
            .map(|v| v.iter().map(|i| &reader.links[*i]).collect())
            .unwrap_or_default()
    }

    /// `CheckImpossibleWalk(point)`: inside a forbidden area of the position's bai.
    pub fn check_impossible_walk(&self, point: Vec3) -> bool {
        if let Ok(Some(bai)) = self.bai_by_pos(point) {
            for area in &bai.areas_mission_readers {
                for f in &area.forbidden_areas {
                    if is_in_polygon(point, &f.points) {
                        return true;
                    }
                }
            }
        }
        false
    }

    /// `FindСlosestToTheCurrent(zoneKey, pos)`: the nearest net node of the cell's bai (the
    /// zone's when `zoneKey` has a zone bai).
    pub fn find_closest_to_the_current(
        &self,
        zone_key: u32,
        pos: Vec3,
    ) -> Option<(BaiRef, NodeRef)> {
        let mut s = self.lock();
        self.find_closest_locked(&mut s, zone_key, pos)
    }

    fn find_closest_locked(
        &self,
        s: &mut GeoState,
        zone_key: u32,
        pos: Vec3,
    ) -> Option<(BaiRef, NodeRef)> {
        let (cx, cy) = to_cell_index(pos);
        // GetCell: `cellX > CellX` bound (== CellX throws in C#)
        if cx < 0 || cx > self.cell_x || cy < 0 || cy > self.cell_y {
            return None;
        }
        self.load_zone(s);
        let mut check: Vec<BaiRef> = Vec::new();
        if !s.zone_bai.is_empty() {
            match s.zone_bai.iter().find(|(k, _)| *k == zone_key) {
                Some((_, l)) => check.push(l.clone()),
                None => check.extend(s.zone_bai.iter().map(|(_, l)| l.clone())),
            }
        } else {
            let grid = self.load_cell(s, cx, cy, 0);
            // foreach (var bai in cell.BaiLoader): row-major over [x, y]
            for row in grid {
                for l in row.iter().flatten() {
                    check.push(l.clone());
                }
            }
        }
        let mut best: Option<(BaiRef, NodeRef)> = None;
        let mut min_dist = 99999.0f32;
        for l in &check {
            for (ri, reader) in l.net_mission_readers.iter().enumerate() {
                for (ni, n) in reader.nodes.iter().enumerate() {
                    let d = length(sub(n.pos, pos));
                    if d < min_dist {
                        best = Some((
                            l.clone(),
                            NodeRef {
                                reader: ri,
                                node: ni,
                            },
                        ));
                        min_dist = d;
                    }
                }
            }
        }
        best
    }

    /// Loads the cells a graph node's triangle touches (+0.5 m), so the copies of a border
    /// triangle in the neighbouring sectors are merged before its links are followed.
    pub fn ensure_node_cells(&self, node: u32) {
        let mut s = self.lock();
        self.load_zone(&mut s);
        if !self.enabled || !s.zone_bai.is_empty() {
            return;
        }
        let Some(((x0, y0), (x1, y1))) = s.nav.node_bounds(node) else {
            return;
        };
        let cell = |v: f64| (v / f64::from(CELL_SIZE)).floor() as i32;
        let (cx0, cy0) = (cell(x0 - 0.5), cell(y0 - 0.5));
        let (cx1, cy1) = (cell(x1 + 0.5).min(cx0 + 2), cell(y1 + 0.5).min(cy0 + 2));
        for cx in cx0..=cx1 {
            for cy in cy0..=cy1 {
                if cx < 0 || cy < 0 || cx >= self.cell_x || cy >= self.cell_y {
                    continue; // the old public `cell_bai` returned None out of bounds
                }
                self.load_cell(&mut s, cx, cy, 0);
            }
        }
    }

    /// The graph node a path search starts / ends at: the triangle enclosing the point
    /// (engine `GetEnclosing`), else the C# `FindClosestToTheCurrent` node. Returns the graph
    /// node and its position.
    ///
    /// The enclosing triangle is not used when the C# nearest node is not a triangle node: the
    /// zone instances navigate indoors on human waypoints (navType 4) under a handful of huge
    /// placeholder triangles, where the waypoint graph is the right one (the engine selects it
    /// through the indoor navigation modifiers, which are not modelled).
    pub fn resolve_nav_node(&self, zone_key: u32, pos: Vec3) -> Option<(u32, Vec3)> {
        // loads the cell like the C#
        let mut s = self.lock();
        let closest = self.find_closest_locked(&mut s, zone_key, pos);
        let waypoints = closest
            .as_ref()
            .is_some_and(|(bai, r)| bai.node(*r).nav_type() != NAV_TRIANGULAR);
        if !waypoints {
            if let Some((n, _)) = s.nav.enclosing(pos) {
                return Some((n, s.nav.nodes[n as usize].pos));
            }
        }
        let (bai, r) = closest?;
        let n = s.nav.node_for(&bai.folder, r)?;
        Some((n, s.nav.nodes[n as usize].pos))
    }

    /// Whether the navigation node nearest to `pos` (as [`Self::resolve_nav_node`] picks it) is
    /// an indoor waypoint rather than a triangle of the outdoor navmesh.
    pub fn is_indoor(&self, zone_key: u32, pos: Vec3) -> bool {
        self.find_closest_to_the_current(zone_key, pos)
            .is_some_and(|(bai, r)| bai.node(r).nav_type() != NAV_TRIANGULAR)
    }

    /// The navmesh height at a point: the plane of the enclosing triangle (`GetEnclosing`).
    /// Only looks at loaded data.
    pub fn enclosing_height(&self, pos: Vec3) -> Option<f32> {
        let s = self.lock();
        s.nav.enclosing(pos).map(|(_, z)| z)
    }

    /// `GetHeight(pos)`: the height of the navmesh triangle enclosing the point (interpolated
    /// on its plane, engine `GetEnclosing`) unless the nearest node of the position's bai is a
    /// waypoint (see [`Self::resolve_nav_node`]); otherwise the Z of
    /// the nearest navmesh node / obstacle vertex of the position's bai (the C#), else the raw
    /// heightmap height at the rounded position (0 on an exception).
    pub fn get_height(&self, pos: Vec3) -> f32 {
        let mut s = self.lock();
        let bai = match self.bai_by_pos_locked(&mut s, pos) {
            Err(GeoError) => return 0.0,
            Ok(bai) => bai,
        };
        let mut closest_point = Vec3::default();
        let mut closest_distance = f32::MAX;
        if let Some(bai) = &bai {
            let mut closest_nav_type = 0u16;
            let mut exact = false;
            'nodes: for net in &bai.net_mission_readers {
                for n in &net.nodes {
                    let d = length(sub(n.pos, pos));
                    if d < closest_distance {
                        closest_distance = d;
                        closest_point = n.pos;
                        closest_nav_type = n.nav_type();
                        if closest_distance < 0.01 {
                            exact = true;
                            break 'nodes;
                        }
                    }
                }
            }
            // no node in this sector (a neighbour's triangle may cover it) or a triangle
            if closest_distance == f32::MAX || closest_nav_type == NAV_TRIANGULAR {
                if let Some((_, z)) = s.nav.enclosing(pos) {
                    return z;
                }
            }
            if exact {
                return closest_point.z;
            }
            for v in &bai.vertex_mission_readers {
                for o in &v.obstacles {
                    let d = length(sub(o.pos, pos));
                    if d < closest_distance {
                        closest_distance = d;
                        closest_point = o.pos;
                        if closest_distance < 0.01 {
                            return closest_point.z;
                        }
                    }
                }
            }
        }
        if closest_distance >= f32::MAX {
            // Fall back to raw heightmap data (the heightmap is its own lock domain, never
            // taken together with this one)
            let raw = match &self.terrain {
                Some(t) => t.raw_height(
                    pos.x.round_ties_even() as i32,
                    pos.y.round_ties_even() as i32,
                ),
                None => Ok(0.0),
            };
            return raw.unwrap_or(0.0);
        }
        closest_point.z
    }

    /// `ReducePath(foundPath, maxNodeSkipCount)`.
    pub fn reduce_path(
        &self,
        found: &[Vec3],
        max_node_skip: usize,
    ) -> Result<VecDeque<Vec3>, GeoError> {
        let mut res = VecDeque::new();
        let mut start = 0usize;
        while start < found.len() {
            let start_node = found[start];
            res.push_back(start_node);
            let mut end = start + max_node_skip;
            while end > start {
                if end < found.len() {
                    let end_node = found[end];
                    let delta = sub(end_node, start_node);
                    let len = length(delta);
                    let angle_rate = if len > 0.0 { delta.z / len } else { 0.0 };
                    if !(angle_rate >= 0.2 || angle_rate <= -0.5)
                        && !self.line_passes_through_forbidden_area(start_node, end_node)?
                    {
                        res.push_back(end_node);
                        start = end;
                        break;
                    }
                }
                end -= 1;
            }
            start += 1;
        }
        Ok(res)
    }

    /// `LinePassesThroughForbiddenArea(start, end)` (the start node's bai; `Err` = the C#
    /// `NullReferenceException` when there is none).
    pub(super) fn line_passes_through_forbidden_area(
        &self,
        start: Vec3,
        end: Vec3,
    ) -> Result<bool, GeoError> {
        let bai = self.bai_by_pos(start)?.ok_or(GeoError)?;
        for area in &bai.areas_mission_readers {
            for shape in area
                .forbidden_areas
                .iter()
                .chain(&area.forbidden_boundaries)
                .chain(&area.designer_forbidden_areas)
            {
                if line_passes_through_ai_shape(start, end, &shape.points, true, 8.0) {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }

    /// Sets the heights of the way points between the first and the last one: the terrain's raw
    /// heightmap height when there is one, else interpolated along the route between the two
    /// end points. (The navmesh z of a large triangle can be off by tens of metres, so neither
    /// the triangle plane nor the node z is used.)
    pub fn set_corner_heights(&self, points: &mut [Vec3]) {
        let n = points.len();
        if n < 3 {
            return;
        }
        let (first, last) = (points[0], points[n - 1]);
        let total: f32 = points
            .windows(2)
            .map(|w| ((w[1].x - w[0].x).powi(2) + (w[1].y - w[0].y).powi(2)).sqrt())
            .sum();
        let mut walked = 0.0f32;
        for i in 1..n - 1 {
            walked += ((points[i].x - points[i - 1].x).powi(2)
                + (points[i].y - points[i - 1].y).powi(2))
            .sqrt();
            let t = if total > 0.0 { walked / total } else { 0.0 };
            let terrain = self.terrain.as_ref().and_then(|t| {
                t.raw_height(
                    points[i].x.round_ties_even() as i32,
                    points[i].y.round_ties_even() as i32,
                )
                .ok()
            });
            points[i].z = terrain
                .filter(|z| *z != 0.0)
                .unwrap_or(first.z + (last.z - first.z) * t);
        }
    }

    /// `StickToFloor(point)`.
    pub fn stick_to_floor(&self, point: Vec3) -> Vec3 {
        let floor = self
            .terrain
            .as_ref()
            .and_then(|t| t.height(point.x, point.y).ok())
            .unwrap_or(0.0);
        if floor < point.z {
            Vec3::new(point.x, point.y, floor)
        } else {
            point
        }
    }

    /// The number of loaded cells (diagnostics).
    pub fn loaded_cells(&self) -> usize {
        self.lock().cells.iter().filter(|c| c.is_some()).count()
    }

    /// Whether cell `(cx, cy)` should be prewarmed: geodata is enabled, the world uses
    /// per-cell path blocks (not zone-bai, which is loaded at startup), the cell is in
    /// bounds, and its `OnceLock` has not been populated yet.
    ///
    /// The check is advisory: the AI tick may start loading the cell before prewarming does.
    pub(super) fn is_cell_prewarm_needed(&self, cx: i32, cy: i32) -> bool {
        if !self.enabled {
            return false;
        }
        if cx < 0 || cy < 0 || cx >= self.cell_x || cy >= self.cell_y {
            return false;
        }
        let s = self.lock();
        // Zone-bai worlds are fully loaded at startup via zone_bai(); no per-cell I/O.
        if !s.zone_bai.is_empty() {
            return false;
        }
        let idx = (cx * self.cell_y + cy) as usize;
        s.cells[idx].is_none()
    }
}

/// `IsInPolygon(point, polygon)` (2D, edges and vertices count as inside).
pub fn is_in_polygon(point: Vec3, polygon: &[Vec3]) -> bool {
    let Some(&last) = polygon.last() else {
        // polygon.Last() throws on an empty list; no forbidden area has no points
        return false;
    };
    let mut result = false;
    let mut a = last;
    for &b in polygon {
        if b.x == point.x && b.y == point.y {
            return true;
        }
        if b.y == a.y && point.y == a.y {
            if a.x <= point.x && point.x <= b.x {
                return true;
            }
            if b.x <= point.x && point.x <= a.x {
                return true;
            }
        }
        if ((b.y < point.y && a.y >= point.y) || (a.y < point.y && b.y >= point.y))
            && b.x + (point.y - b.y) / (a.y - b.y) * (a.x - b.x) <= point.x
        {
            result = !result;
        }
        a = b;
    }
    result
}

/// `TriangleCenter(p1, p2, p3)`.
pub fn triangle_center(a: Vec3, b: Vec3, c: Vec3) -> Vec3 {
    Vec3::new(
        (a.x + b.x + c.x) / 3.0,
        (a.y + b.y + c.y) / 3.0,
        (a.z + b.z + c.z) / 3.0,
    )
}

/// `DouglasPeuckerReduction(points, tolerance)`.
pub fn douglas_peucker_reduction(points: &[Vec3], tolerance: f64) -> Vec<Vec3> {
    if points.len() < 3 {
        return points.to_vec();
    }
    let first = 0usize;
    let mut last = points.len() - 1;
    // The first and the last point cannot be the same
    while points[first] == points[last] {
        if last == 0 {
            // C#: index -1 throws; only a list of identical points gets here
            return vec![points[0]];
        }
        last -= 1;
    }
    let mut keep = vec![first, last];
    dp_reduce(points, first, last, tolerance, &mut keep);
    keep.sort_unstable();
    keep.into_iter().map(|i| points[i]).collect()
}

fn dp_reduce(points: &[Vec3], first: usize, last: usize, tolerance: f64, keep: &mut Vec<usize>) {
    let mut max_distance = 0f64;
    let mut farthest = 0usize;
    if last - first > 1 {
        for (i, p) in points.iter().enumerate().take(last).skip(first) {
            let d = perpendicular_distance(points[first], points[last], *p);
            if d > max_distance {
                max_distance = d;
                farthest = i;
            }
        }
        if max_distance > tolerance && farthest != first {
            keep.push(farthest);
            dp_reduce(points, first, farthest, tolerance, keep);
            dp_reduce(points, farthest, last, tolerance, keep);
        }
    }
}

/// `PerpendicularDistance(p1, p2, target)` (2D, double precision).
fn perpendicular_distance(p1: Vec3, p2: Vec3, t: Vec3) -> f64 {
    let (x1, y1, x2, y2, x3, y3) = (
        f64::from(p1.x),
        f64::from(p1.y),
        f64::from(p2.x),
        f64::from(p2.y),
        f64::from(t.x),
        f64::from(t.y),
    );
    let area = (0.5 * (x1 * y2 + x2 * y3 + x3 * y1 - x2 * y1 - x3 * y2 - x1 * y3)).abs();
    let bottom = ((x1 - x2).powi(2) + (y1 - y2).powi(2)).sqrt();
    area / bottom * 2.0
}

/// `DistanceBetweenPoints` (squared 2D).
fn distance_between_points(p: Vec3, c: Vec3) -> f32 {
    (c.x - p.x) * (c.x - p.x) + (c.y - p.y) * (c.y - p.y)
}

/// `FindClosestIndexPoint(searchIn, compareTo)` (C# quirk mirrored: the running minimum starts
/// at 0, so only exact matches move the index).
pub fn find_closest_index_point(search: &[Vec3], compare_to: Vec3) -> u32 {
    let mut min_distance = 0f32;
    let mut point_n = 0u32;
    for (i, p) in search.iter().enumerate() {
        let d = distance_between_points(*p, compare_to);
        if d > min_distance {
            continue;
        }
        point_n = i as u32;
        min_distance = d;
    }
    point_n
}

/// `LinePassesThroughAiShape(start, end, shape, closedLoop, maxHeightOffset)`.
fn line_passes_through_ai_shape(
    start: Vec3,
    end: Vec3,
    pts: &[Vec3],
    closed: bool,
    max_h: f32,
) -> bool {
    let n = pts.len() as i64 + if closed { 0 } else { -1 };
    for index in 0..n.max(0) as usize {
        let ls = pts[index];
        let le = if index < pts.len() - 1 {
            pts[index + 1]
        } else {
            pts[0]
        };
        let ip = find_line_intersection(start, end, ls, le);
        if ip != Vec3::default()
            && (max_h == 0.0 || (ip.z - start.z).abs() <= max_h || (ip.z - end.z).abs() <= max_h)
        {
            return true;
        }
    }
    false
}

/// `FindLineIntersection(start1, end1, start2, end2)` (2D; `Vector3.Zero` = none).
fn find_line_intersection(s1: Vec3, e1: Vec3, s2: Vec3, e2: Vec3) -> Vec3 {
    let denominator = (e1.x - s1.x) * (e2.y - s2.y) - (e1.y - s1.y) * (e2.x - s2.x);
    if denominator == 0.0 {
        return Vec3::default();
    }
    let numerator1 = (s1.y - s2.y) * (e2.x - s2.x) - (s1.x - s2.x) * (e2.y - s2.y);
    let r = numerator1 / denominator;
    let numerator2 = (s1.y - s2.y) * (e1.x - s1.x) - (s1.x - s2.x) * (e1.y - s1.y);
    let s = numerator2 / denominator;
    if !(0.0..=1.0).contains(&r) || !(0.0..=1.0).contains(&s) {
        return Vec3::default();
    }
    Vec3::new(
        s1.x + r * (e1.x - s1.x),
        s1.y + r * (e1.y - s1.y),
        s1.z + r * (e1.z - s1.z),
    )
}

/// The cell world size (`CELL_SIZE`).
pub const fn cell_size() -> i32 {
    CELL_SIZE
}

/// `MathUtil.CalculateDistance(a, b)` (2D).
pub fn distance_2d(a: Vec3, b: Vec3) -> f32 {
    calculate_distance(a, b, false)
}

#[cfg(test)]
mod tests {
    use std::collections::HashMap;

    use super::super::bai::test_files::{net_mission_full, TNode};
    use super::*;
    use crate::data::world_templates::{WorldSpawnPosition, XmlWorldZone};

    /// An in-memory client file set for the `.bai` loaders.
    struct MemFiles(HashMap<String, Vec<u8>>);

    impl BaiFiles for MemFiles {
        fn files_in_directory(&self, dir: &str, pattern: &str) -> Vec<String> {
            let dir = dir.to_lowercase();
            let pat = pattern.to_lowercase().replace('*', "");
            let (pre, post) = pat.split_once('.').unwrap_or((&pat, ""));
            let suffix = format!(".{post}");
            let mut v: Vec<String> = self
                .0
                .keys()
                .filter(|k| k.to_lowercase().starts_with(&dir))
                .filter(|k| {
                    let name = k.rsplit('/').next().unwrap_or("").to_lowercase();
                    name.starts_with(pre) && name.ends_with(&suffix)
                })
                .cloned()
                .collect();
            v.sort();
            v
        }
        fn file_exists(&self, name: &str) -> bool {
            self.0.contains_key(name)
        }
        fn read_file(&self, name: &str) -> Option<Vec<u8>> {
            self.0.get(name).cloned()
        }
    }

    fn zone_bai_geo() -> AiGeoData {
        let mut t = WorldTemplate::synthetic(0, "w", 2, 2, 100);
        // Sector x=16 (1024..1087 m), y=0 is zone 200; every other sector stays zone 100.
        assert!(t.set_zone_key_at(16, 0, 200));
        t.zone_keys.push(200);
        t.xml_world.zones.insert(
            200,
            XmlWorldZone {
                zone_key: 200,
                name: "two".into(),
                origin_x: 0,
                origin_y: 0,
                cells: Default::default(),
                spawn_position: WorldSpawnPosition::default(),
            },
        );
        let mut files = HashMap::new();
        files.insert(
            "game/worlds/w/zone/100/netmission0.bai".into(),
            net_mission_full(&[TNode::tri(1, [10.0, 10.0, 5.0], [0, 1, 2])], &[]),
        );
        files.insert(
            "game/worlds/w/zone/200/netmission0.bai".into(),
            net_mission_full(&[TNode::tri(1, [1030.0, 10.0, 7.0], [0, 1, 2])], &[]),
        );
        AiGeoData::new(
            &t,
            true,
            Arc::new(MemFiles(files)),
            Arc::new(UsedAreaNames::default()),
            None,
        )
    }

    /// WP-5c: `GetBaiByPos` picks the zone `.bai` of the position's sector, not the first zone.
    #[test]
    fn bai_by_pos_uses_the_position_zone() {
        let g = zone_bai_geo();
        assert_eq!(g.zone_key_of(Vec3::new(10.0, 10.0, 0.0)), 100);
        assert_eq!(g.zone_key_of(Vec3::new(1030.0, 10.0, 0.0)), 200);
        assert_eq!(
            g.bai_by_pos(Vec3::new(10.0, 10.0, 0.0))
                .unwrap()
                .unwrap()
                .folder,
            "100"
        );
        assert_eq!(
            g.bai_by_pos(Vec3::new(1030.0, 10.0, 0.0))
                .unwrap()
                .unwrap()
                .folder,
            "200"
        );
    }

    /// Step 0 / real data: the 1.2 pak ships zone `.bai` files (`instance_library`: zones
    /// 296-298 and 303-306); the zone of a position selects its loader. Needs the real pak:
    /// `AAEMU_GAME_PAK=D:/AA1.2/game_pak cargo test -p aaemu-game real_zone_bai -- --ignored`.
    #[test]
    #[ignore = "needs AAEMU_GAME_PAK"]
    fn real_zone_bai_files_are_selected_by_position() {
        let Ok(pak) = std::env::var("AAEMU_GAME_PAK") else {
            return;
        };
        let app = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("app");
        let files = Arc::new(crate::data::client_files::ClientFileManager::from_sources(
            &[pak],
            &app,
        ));
        let worlds =
            crate::data::world_templates::WorldTemplates::load(&files, &app).expect("worlds");
        let library = worlds
            .get_world_template_by_name("instance_library")
            .expect("instance_library");
        // Step 0 through the client file manager: how many worlds ship zone `.bai` files.
        let all_bai = files.files_in_directory("game/worlds", "*.bai", true);
        let zone_bai: Vec<&String> = all_bai
            .iter()
            .filter(|n| n.to_lowercase().contains("/zone/"))
            .collect();
        let worlds: std::collections::BTreeSet<&str> = zone_bai
            .iter()
            .filter_map(|n| n.split('/').nth(2))
            .collect();
        println!(
            "zone bai files: {} in {} worlds: {:?}",
            zone_bai.len(),
            worlds.len(),
            worlds
        );
        assert_eq!(zone_bai.len(), 161);
        assert_eq!(worlds.len(), 16);
        let bai: Arc<dyn BaiFiles + Send + Sync> =
            Arc::new(crate::systems::ai::geodata::ClientBaiFiles(files.clone()));
        let g = AiGeoData::new(library, true, bai, Arc::new(UsedAreaNames::default()), None);
        let zones = g.zone_bai();
        println!(
            "instance_library zone bai: {:?}",
            zones.iter().map(|(k, _)| *k).collect::<Vec<_>>()
        );
        assert_eq!(zones.len(), 7, "zones 296-298, 303-306");
        let (sx, sy) = (0..library.regions_x())
            .flat_map(|x| (0..library.regions_y()).map(move |y| (x, y)))
            .find(|&(x, y)| library.zone_key_at(x, y) == Some(306))
            .expect("zone 306 sector");
        let pos = Vec3::new(
            (sx as f32 + 0.5) * REGION_SIZE as f32,
            (sy as f32 + 0.5) * REGION_SIZE as f32,
            0.0,
        );
        assert_eq!(g.zone_key_of(pos), 306);
        assert_eq!(g.bai_by_pos(pos).unwrap().unwrap().folder, "306");
    }

    fn v(x: f32, y: f32) -> Vec3 {
        Vec3::new(x, y, 0.0)
    }

    #[test]
    fn polygon_inclusion() {
        let sq = [v(0.0, 0.0), v(10.0, 0.0), v(10.0, 10.0), v(0.0, 10.0)];
        assert!(is_in_polygon(v(5.0, 5.0), &sq));
        assert!(!is_in_polygon(v(15.0, 5.0), &sq));
        assert!(is_in_polygon(v(10.0, 10.0), &sq), "vertex");
        assert!(is_in_polygon(v(5.0, 0.0), &sq), "horizontal edge");
        assert!(!is_in_polygon(v(5.0, 5.0), &[]));
    }

    #[test]
    fn douglas_peucker() {
        let pts = [
            v(0.0, 0.0),
            v(1.0, 0.1),
            v(2.0, -0.1),
            v(3.0, 5.0),
            v(4.0, 6.0),
            v(5.0, 7.0),
        ];
        let r = douglas_peucker_reduction(&pts, 1.0);
        assert_eq!(r.first(), Some(&pts[0]));
        assert_eq!(r.last(), Some(&pts[5]));
        assert!(r.contains(&pts[2]) || r.contains(&pts[3]));
        assert!(r.len() < pts.len());
        // < 3 points unchanged
        assert_eq!(douglas_peucker_reduction(&pts[..2], 1.0), pts[..2].to_vec());
    }

    #[test]
    fn line_intersections() {
        let p = find_line_intersection(v(0.0, 0.0), v(10.0, 10.0), v(0.0, 10.0), v(10.0, 0.0));
        assert_eq!(p, v(5.0, 5.0));
        assert_eq!(
            find_line_intersection(v(0.0, 0.0), v(1.0, 1.0), v(0.0, 10.0), v(10.0, 0.0)),
            Vec3::default()
        );
        let sq = [v(0.0, 0.0), v(10.0, 0.0), v(10.0, 10.0), v(0.0, 10.0)];
        assert!(line_passes_through_ai_shape(
            v(-5.0, 5.0),
            v(5.0, 5.0),
            &sq,
            true,
            8.0
        ));
        assert!(!line_passes_through_ai_shape(
            v(-5.0, 5.0),
            v(-1.0, 5.0),
            &sq,
            true,
            8.0
        ));
    }

    #[test]
    fn closest_index_quirk() {
        let pts = [v(5.0, 5.0), v(1.0, 1.0), v(2.0, 2.0)];
        assert_eq!(find_closest_index_point(&pts, v(1.0, 1.0)), 1);
        assert_eq!(find_closest_index_point(&pts, v(1.1, 1.0)), 0);
    }

    #[test]
    fn cell_and_path_index() {
        assert_eq!(to_cell_index(Vec3::new(2048.5, 1023.9, 0.0)), (2, 0));
        assert_eq!(to_paths_index(Vec3::new(2048.5, 1023.9, 0.0)), (8, 3));
        assert_eq!(to_cell_index(Vec3::new(-1.0, 0.0, 0.0)), (-1, 0));
        assert_eq!(
            triangle_center(v(0.0, 0.0), v(3.0, 0.0), v(0.0, 3.0)),
            v(1.0, 1.0)
        );
    }

    /// Prewarm predicate: `is_cell_prewarm_needed` returns `true` before loading and `false`
    /// after. The loaded cell is returned identically on a second call (OnceLock idempotent).
    /// No wall-clock assertions; exercises the flag logic only.
    #[test]
    fn prewarm_needed_before_load_not_after() {
        let t = crate::data::world_templates::WorldTemplate::synthetic(0, "pw", 2, 2, 100);
        // No `.bai` files: zone_bai() will be empty, so this is a path-block world.
        let g = AiGeoData::new(
            &t,
            true,
            Arc::new(MemFiles(HashMap::new())),
            Arc::new(UsedAreaNames::default()),
            None,
        );
        // Prime the zone_bai OnceLock with an empty vec (simulates a world without zone .bai
        // files; geodata::start() calls zone_bai() on enabled worlds at startup).
        let _ = g.zone_bai();

        assert!(
            g.is_cell_prewarm_needed(0, 0),
            "unloaded cell should need prewarm"
        );
        assert!(
            g.is_cell_prewarm_needed(1, 0),
            "unloaded cell should need prewarm"
        );

        // Out-of-bounds and disabled: never needed.
        assert!(!g.is_cell_prewarm_needed(-1, 0));
        assert!(!g.is_cell_prewarm_needed(2, 0));

        // Load cell (0, 0).
        let bai_first = g.cell_bai(0, 0);

        assert!(
            !g.is_cell_prewarm_needed(0, 0),
            "loaded cell must not need prewarm"
        );
        assert!(
            g.is_cell_prewarm_needed(1, 0),
            "unrelated cell is unchanged"
        );

        // The grid itself is a copy (snapshot-finalize shape), but each slot still references
        // the same loader Arc on every call.
        let bai_second = g.cell_bai(0, 0);
        assert!(
            bai_first
                .expect("cell (0,0) must exist")
                .iter()
                .flatten()
                .zip(bai_second.expect("cell (0,0) must exist").iter().flatten())
                .all(|(a, b)| match (a, b) {
                    (None, None) => true,
                    (Some(x), Some(y)) => Arc::ptr_eq(x, y),
                    _ => false,
                }),
            "cell_bai must return the same loader allocations on every call"
        );
    }

    /// Zone-bai worlds never need per-cell prewarm: zone data is loaded at startup.
    #[test]
    fn prewarm_not_needed_for_zone_bai_worlds() {
        let g = zone_bai_geo();
        // zone_bai() is called by zone_bai_geo() (via bai_by_pos_uses_the_position_zone).
        // Force it in case the test runs standalone.
        let _ = g.zone_bai();
        // Both cells are in a zone-bai world; prewarm would be a no-op anyway.
        assert!(!g.is_cell_prewarm_needed(0, 0));
        assert!(!g.is_cell_prewarm_needed(1, 0));
    }
}
