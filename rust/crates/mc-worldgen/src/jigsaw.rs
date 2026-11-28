//! Minecraft 26.3 Jigsaw Multi-Piece Structure Assembly (`TemplatePool` JSON + `.nbt` Jigsaw blocks).

use mc_data::block_props::BLOCK_STATE_NBT_PROPS;
use mc_data::{BlockStateId, default_state_id, lookup_block_state_from_nbt};
use mc_math::{BlockPos, RandomSource, XoroshiroRandomSource};
use mc_world::{BlockWorld, StructureRotation, StructureTemplate};
use serde_json::Value;
use std::collections::{HashMap, VecDeque};
use std::path::Path;

#[inline]
fn opposite_dir(d: u8) -> u8 {
    match d {
        0 => 1,
        1 => 0,
        2 => 3,
        3 => 2,
        4 => 5,
        5 => 4,
        _ => 0,
    }
}

#[inline]
fn dir_offset(d: u8) -> (i32, i32, i32) {
    match d {
        0 => (0, -1, 0),
        1 => (0, 1, 0),
        2 => (0, 0, -1),
        3 => (0, 0, 1),
        4 => (-1, 0, 0),
        5 => (1, 0, 0),
        _ => (0, 0, 0),
    }
}

#[inline]
fn rotate_horiz_dir(d: u8, rot: StructureRotation) -> u8 {
    if d < 2 {
        return d;
    }
    match (rot, d) {
        (StructureRotation::None, d) => d,
        // N(2)->E(5)->S(3)->W(4)->N(2) matches rot.transform(x, y, z) = (-z, y, x)
        (StructureRotation::Clockwise90, 2) => 5,
        (StructureRotation::Clockwise90, 5) => 3,
        (StructureRotation::Clockwise90, 3) => 4,
        (StructureRotation::Clockwise90, 4) => 2,
        (StructureRotation::Clockwise180, d) => opposite_dir(d),
        (StructureRotation::CounterClockwise90, 2) => 4,
        (StructureRotation::CounterClockwise90, 4) => 3,
        (StructureRotation::CounterClockwise90, 3) => 5,
        (StructureRotation::CounterClockwise90, 5) => 2,
        _ => d,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PoolProjection {
    Rigid,
    TerrainMatching,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PoolElement {
    pub location: String,
    pub projection: PoolProjection,
    pub weight: u32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TemplatePool {
    pub name: String,
    pub fallback: String,
    pub elements: Vec<PoolElement>,
}

/// Load a vanilla Minecraft 26.3 `worldgen/template_pool/<id>.json` file.
pub fn load_template_pool(data_dir: &Path, pool_id: &str) -> Result<TemplatePool, String> {
    let clean = pool_id
        .strip_prefix("minecraft:")
        .unwrap_or(pool_id)
        .trim_start_matches('/');
    if clean.contains("..") {
        return Err("Invalid template pool path".into());
    }
    let path = data_dir
        .join("minecraft")
        .join("worldgen")
        .join("template_pool")
        .join(format!("{clean}.json"));
    let text = std::fs::read_to_string(&path)
        .map_err(|e| format!("Cannot read template pool {}: {e}", path.display()))?;
    let val: Value = serde_json::from_str(&text)
        .map_err(|e| format!("Invalid template pool JSON {}: {e}", path.display()))?;

    let fallback = val
        .get("fallback")
        .and_then(|v| v.as_str())
        .unwrap_or("minecraft:empty")
        .to_string();

    let mut elements = Vec::new();
    if let Some(arr) = val.get("elements").and_then(|v| v.as_array()) {
        for entry in arr {
            let weight = entry
                .get("weight")
                .and_then(|v| v.as_u64())
                .unwrap_or(1)
                .max(1) as u32;
            let Some(el) = entry.get("element") else {
                continue;
            };
            let el_type = el.get("element_type").and_then(|v| v.as_str()).unwrap_or("");
            let proj = match el.get("projection").and_then(|v| v.as_str()) {
                Some("terrain_matching") => PoolProjection::TerrainMatching,
                _ => PoolProjection::Rigid,
            };
            if matches!(
                el_type,
                "minecraft:single_pool_element" | "minecraft:legacy_single_pool_element"
            ) {
                if let Some(loc) = el.get("location").and_then(|v| v.as_str()) {
                    elements.push(PoolElement {
                        location: loc.to_string(),
                        projection: proj,
                        weight,
                    });
                }
            }
        }
    }

    Ok(TemplatePool {
        name: pool_id.to_string(),
        fallback,
        elements,
    })
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct JigsawConnector {
    pub local_pos: BlockPos,
    pub front_dir: u8,
    pub name: String,
    pub target: String,
    pub pool: String,
    pub final_state: String,
    pub joint: String,
}

fn parse_jigsaw_front_dir(state: BlockStateId) -> u8 {
    let props = BLOCK_STATE_NBT_PROPS
        .get(state.0 as usize)
        .copied()
        .unwrap_or("");
    let orient = props
        .split(',')
        .find_map(|p| p.strip_prefix("orientation="))
        .unwrap_or("north_up");
    let front = orient.split('_').next().unwrap_or("north");
    match front {
        "down" => 0,
        "up" => 1,
        "north" => 2,
        "south" => 3,
        "west" => 4,
        "east" => 5,
        _ => 2,
    }
}

/// Extract all `minecraft:jigsaw` block connectors from a loaded [`StructureTemplate`].
pub fn extract_jigsaw_connectors(template: &StructureTemplate) -> Vec<JigsawConnector> {
    let mut out = Vec::new();
    for blk in &template.blocks {
        if blk.state.block_name() != "minecraft:jigsaw" {
            continue;
        }
        let Some(ref nbt) = blk.nbt else {
            continue;
        };
        out.push(JigsawConnector {
            local_pos: blk.pos,
            front_dir: parse_jigsaw_front_dir(blk.state),
            name: nbt.get_string("name").unwrap_or("minecraft:empty").to_string(),
            target: nbt
                .get_string("target")
                .unwrap_or("minecraft:empty")
                .to_string(),
            pool: nbt
                .get_string("pool")
                .unwrap_or("minecraft:empty")
                .to_string(),
            final_state: nbt
                .get_string("final_state")
                .unwrap_or("minecraft:air")
                .to_string(),
            joint: nbt.get_string("joint").unwrap_or("rollable").to_string(),
        });
    }
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BoundingBox {
    pub min_x: i32,
    pub min_y: i32,
    pub min_z: i32,
    pub max_x: i32,
    pub max_y: i32,
    pub max_z: i32,
}

impl BoundingBox {
    pub fn from_template(origin: BlockPos, size: (i32, i32, i32), rot: StructureRotation) -> Self {
        let sx = (size.0 - 1).max(0);
        let sy = (size.1 - 1).max(0);
        let sz = (size.2 - 1).max(0);
        let corners = [
            rot.transform(0, 0, 0),
            rot.transform(sx, 0, 0),
            rot.transform(0, 0, sz),
            rot.transform(sx, sy, sz),
        ];
        let mut min_x = i32::MAX;
        let mut min_y = i32::MAX;
        let mut min_z = i32::MAX;
        let mut max_x = i32::MIN;
        let mut max_y = i32::MIN;
        let mut max_z = i32::MIN;
        for (dx, dy, dz) in corners {
            let x = origin.x + dx;
            let y = origin.y + dy;
            let z = origin.z + dz;
            min_x = min_x.min(x);
            min_y = min_y.min(y);
            min_z = min_z.min(z);
            max_x = max_x.max(x);
            max_y = max_y.max(y);
            max_z = max_z.max(z);
        }
        Self {
            min_x,
            min_y,
            min_z,
            max_x,
            max_y,
            max_z,
        }
    }

    #[inline]
    pub const fn intersects(&self, other: &Self) -> bool {
        self.max_x >= other.min_x
            && self.min_x <= other.max_x
            && self.max_z >= other.min_z
            && self.min_z <= other.max_z
            && self.max_y >= other.min_y
            && self.min_y <= other.max_y
    }
}

#[derive(Debug, Clone)]
pub struct PlacedJigsawPiece {
    pub template_id: String,
    pub origin: BlockPos,
    pub rotation: StructureRotation,
    pub bounds: BoundingBox,
    pub depth: u8,
}

#[derive(Debug, Clone)]
pub struct AssembledJigsaw {
    pub pieces: Vec<PlacedJigsawPiece>,
    pub start_pool: String,
}

fn shuffle_weighted_elements(elements: &[PoolElement], rng: &mut XoroshiroRandomSource) -> Vec<PoolElement> {
    let mut expanded: Vec<PoolElement> = Vec::new();
    for el in elements {
        let copies = el.weight.min(8) as usize;
        for _ in 0..copies {
            expanded.push(el.clone());
        }
    }
    for i in (1..expanded.len()).rev() {
        let j = rng.next_int_bounded((i + 1) as i32) as usize;
        expanded.swap(i, j);
    }
    // Deduplicate preserving first randomized occurrence
    let mut seen = Vec::new();
    let mut out = Vec::new();
    for el in expanded {
        if !seen.contains(&el.location) {
            seen.push(el.location.clone());
            out.push(el);
        }
    }
    out
}

/// Assemble a multi-piece Minecraft 26.3 Jigsaw structure starting from `start_pool` at `origin`.
pub fn assemble_jigsaw_structure(
    data_dir: &Path,
    start_pool: &str,
    origin: BlockPos,
    max_depth: u8,
    max_pieces: usize,
    seed: u64,
) -> Result<AssembledJigsaw, String> {
    let mut rng = XoroshiroRandomSource::new(seed as i64);
    let mut pool_cache: HashMap<String, TemplatePool> = HashMap::new();
    let mut tpl_cache: HashMap<String, (StructureTemplate, Vec<JigsawConnector>)> = HashMap::new();

    let mut load_pool = |id: &str| -> Result<TemplatePool, String> {
        if let Some(p) = pool_cache.get(id) {
            return Ok(p.clone());
        }
        let p = load_template_pool(data_dir, id)?;
        pool_cache.insert(id.to_string(), p.clone());
        Ok(p)
    };

    let mut load_tpl = |id: &str| -> Option<(StructureTemplate, Vec<JigsawConnector>)> {
        if let Some(t) = tpl_cache.get(id) {
            return Some(t.clone());
        }
        let tpl = StructureTemplate::load_from_data_dir(data_dir, id).ok()?;
        let conns = extract_jigsaw_connectors(&tpl);
        let pair = (tpl, conns);
        tpl_cache.insert(id.to_string(), pair.clone());
        Some(pair)
    };

    let start = load_pool(start_pool)?;
    let start_shuffled = shuffle_weighted_elements(&start.elements, &mut rng);
    let start_el = start_shuffled
        .first()
        .ok_or_else(|| format!("Start pool {start_pool} has no placeable elements"))?;
    let (start_tpl, start_conns) = load_tpl(&start_el.location)
        .ok_or_else(|| format!("Cannot load start template {}", start_el.location))?;

    let rotations = [
        StructureRotation::None,
        StructureRotation::Clockwise90,
        StructureRotation::Clockwise180,
        StructureRotation::CounterClockwise90,
    ];
    let start_rot = rotations[rng.next_int_bounded(4) as usize];
    let start_bounds = BoundingBox::from_template(origin, start_tpl.size, start_rot);

    let mut pieces = vec![PlacedJigsawPiece {
        template_id: start_el.location.clone(),
        origin,
        rotation: start_rot,
        bounds: start_bounds,
        depth: 0,
    }];
    let mut queue = VecDeque::new();
    for conn in start_conns {
        queue.push_back((origin, start_rot, conn, 0_u8));
    }

    while let Some((p_origin, p_rot, p_conn, depth)) = queue.pop_front() {
        if pieces.len() >= max_pieces {
            break;
        }
        if p_conn.pool == "minecraft:empty" {
            continue;
        }
        let pool_id = if depth >= max_depth {
            let target = match load_pool(&p_conn.pool) {
                Ok(p) => p,
                Err(_) => continue,
            };
            target.fallback
        } else {
            p_conn.pool.clone()
        };
        if pool_id == "minecraft:empty" {
            continue;
        }
        let pool = match load_pool(&pool_id) {
            Ok(p) => p,
            Err(_) => continue,
        };

        let p_world_dir = rotate_horiz_dir(p_conn.front_dir, p_rot);
        let (dx, dy, dz) = dir_offset(p_world_dir);
        let (rx, ry, rz) = p_rot.transform(p_conn.local_pos.x, p_conn.local_pos.y, p_conn.local_pos.z);
        let target_world_pos = BlockPos::new(p_origin.x + rx + dx, p_origin.y + ry + dy, p_origin.z + rz + dz);
        let needed_child_dir = opposite_dir(p_world_dir);

        let mut placed_child = false;
        let candidates = shuffle_weighted_elements(&pool.elements, &mut rng);
        'outer: for el in candidates {
            let Some((c_tpl, c_conns)) = load_tpl(&el.location) else {
                continue;
            };
            for c_conn in &c_conns {
                let name_match = c_conn.name == p_conn.target
                    || (p_conn.target == "minecraft:empty" && c_conn.name == "minecraft:empty");
                if !name_match {
                    continue;
                }
                let rot_start = rng.next_int_bounded(4) as usize;
                for r_off in 0..4 {
                    let c_rot = rotations[(rot_start + r_off) % 4];
                    if rotate_horiz_dir(c_conn.front_dir, c_rot) != needed_child_dir {
                        continue;
                    }
                    let (crx, cry, crz) = c_rot.transform(
                        c_conn.local_pos.x,
                        c_conn.local_pos.y,
                        c_conn.local_pos.z,
                    );
                    let c_origin = BlockPos::new(
                        target_world_pos.x - crx,
                        target_world_pos.y - cry,
                        target_world_pos.z - crz,
                    );
                    let c_bounds = BoundingBox::from_template(c_origin, c_tpl.size, c_rot);
                    if pieces.iter().any(|p| p.bounds.intersects(&c_bounds)) {
                        continue;
                    }
                    pieces.push(PlacedJigsawPiece {
                        template_id: el.location.clone(),
                        origin: c_origin,
                        rotation: c_rot,
                        bounds: c_bounds,
                        depth: depth + 1,
                    });
                    for next_conn in &c_conns {
                        if next_conn.local_pos != c_conn.local_pos {
                            queue.push_back((c_origin, c_rot, next_conn.clone(), depth + 1));
                        }
                    }
                    placed_child = true;
                    break 'outer;
                }
            }
        }
        let _ = placed_child;
    }

    Ok(AssembledJigsaw {
        pieces,
        start_pool: start_pool.to_string(),
    })
}

fn parse_final_state_str(raw: &str) -> BlockStateId {
    if raw == "minecraft:empty" || raw == "minecraft:air" || raw.is_empty() {
        return BlockStateId::AIR;
    }
    if let Some((name, props_part)) = raw.split_once('[') {
        let trimmed = props_part.trim_end_matches(']');
        let mut nbt = mc_nbt::NbtCompound::new();
        nbt.insert("Name", mc_nbt::NbtTag::String(name.to_string()));
        let mut props = mc_nbt::NbtCompound::new();
        for pair in trimmed.split(',') {
            if let Some((k, v)) = pair.split_once('=') {
                props.insert(k.trim(), mc_nbt::NbtTag::String(v.trim().to_string()));
            }
        }
        nbt.insert("Properties", mc_nbt::NbtTag::Compound(props));
        return lookup_block_state_from_nbt(&nbt).unwrap_or(BlockStateId::AIR);
    }
    default_state_id(raw).unwrap_or(BlockStateId::AIR)
}

/// Place every piece of an [`AssembledJigsaw`] into `world`, replacing `minecraft:jigsaw` blocks
/// with their configured `final_state`.
pub fn place_assembled_jigsaw<W: BlockWorld>(
    data_dir: &Path,
    assembled: &AssembledJigsaw,
    world: &mut W,
) -> Result<Vec<(BlockPos, BlockStateId)>, String> {
    let mut cache: HashMap<String, StructureTemplate> = HashMap::new();
    let mut changed = Vec::new();
    for piece in &assembled.pieces {
        if !cache.contains_key(&piece.template_id) {
            let tpl = StructureTemplate::load_from_data_dir(data_dir, &piece.template_id)?;
            cache.insert(piece.template_id.clone(), tpl);
        }
        let tpl = &cache[&piece.template_id];
        for blk in &tpl.blocks {
            if blk.state.block_name() == "minecraft:structure_void" {
                continue;
            }
            let (rx, ry, rz) = piece.rotation.transform(blk.pos.x, blk.pos.y, blk.pos.z);
            let wp = piece.origin.offset(rx, ry, rz);
            let final_st = if blk.state.block_name() == "minecraft:jigsaw" {
                let raw = blk
                    .nbt
                    .as_ref()
                    .and_then(|n| n.get_string("final_state"))
                    .unwrap_or("minecraft:air");
                parse_final_state_str(raw)
            } else {
                blk.state
            };
            if world.set_block_state(wp, final_st) {
                changed.push((wp, final_st));
            }
        }
    }
    Ok(changed)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    struct MapWorld {
        blocks: HashMap<BlockPos, BlockStateId>,
    }
    impl MapWorld {
        fn new() -> Self {
            Self {
                blocks: HashMap::new(),
            }
        }
    }
    impl BlockWorld for MapWorld {
        fn get_block_state(&mut self, pos: BlockPos) -> BlockStateId {
            self.blocks.get(&pos).copied().unwrap_or(BlockStateId::AIR)
        }
        fn set_block_state(&mut self, pos: BlockPos, state: BlockStateId) -> bool {
            self.blocks.insert(pos, state);
            true
        }
    }

    fn repo_data_dir() -> PathBuf {
        PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("..")
            .join("..")
            .join("..")
            .join("src")
            .join("main")
            .join("resources")
            .join("data")
    }

    #[test]
    fn assembles_real_vanilla_26_3_plains_village_without_overlaps_or_leftover_jigsaws() {
        let data_dir = repo_data_dir();
        if !data_dir.is_dir() {
            return;
        }
        let pool = load_template_pool(&data_dir, "minecraft:village/plains/town_centers").unwrap();
        assert!(!pool.elements.is_empty());

        let assembled1 = assemble_jigsaw_structure(
            &data_dir,
            "minecraft:village/plains/town_centers",
            BlockPos::new(0, 64, 0),
            3,
            24,
            0x26_3_777_u64,
        )
        .unwrap();
        let assembled2 = assemble_jigsaw_structure(
            &data_dir,
            "minecraft:village/plains/town_centers",
            BlockPos::new(0, 64, 0),
            3,
            24,
            0x26_3_777_u64,
        )
        .unwrap();
        assert_eq!(assembled1.pieces.len(), assembled2.pieces.len());
        assert!(
            assembled1.pieces.len() >= 3,
            "Expected multi-piece Plains Village, got {} piece(s)",
            assembled1.pieces.len()
        );

        // Verify zero overlapping bounding boxes
        for i in 0..assembled1.pieces.len() {
            for j in (i + 1)..assembled1.pieces.len() {
                assert!(
                    !assembled1.pieces[i]
                        .bounds
                        .intersects(&assembled1.pieces[j].bounds),
                    "Pieces {i} and {j} overlapped!"
                );
            }
        }

        let mut world = MapWorld::new();
        let placed = place_assembled_jigsaw(&data_dir, &assembled1, &mut world).unwrap();
        assert!(!placed.is_empty());
        assert!(
            !world
                .blocks
                .values()
                .any(|s| s.block_name() == "minecraft:jigsaw"),
            "No minecraft:jigsaw placeholder blocks should remain after final_state replacement!"
        );
    }
}
