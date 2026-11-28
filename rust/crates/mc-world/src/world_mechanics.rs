//! Minecraft 26.3 8:1 Nether/End Portal Linking, Beacon Pyramids & Effects,
//! Shulker Box slot rules, and Jukebox disc playback.

use crate::{BlockWorld, ItemStack};
use mc_data::block_behaviors::{KIND_NETHER_PORTAL, block_behavior};
use mc_data::{BlockStateId, default_state_id, lookup_block_state_from_nbt};
use mc_math::BlockPos;
use mc_nbt::{NbtCompound, NbtTag};

// ============================================================================
// Part 1: 8:1 Nether Portal Linker & End Obsidian Platform
// ============================================================================

/// Scale coordinates between Overworld and Nether using vanilla's `8:1` compression factor.
#[inline]
pub fn scale_portal_coords(pos: BlockPos, from_nether: bool) -> BlockPos {
    if from_nether {
        BlockPos::new(pos.x * 8, pos.y.clamp(-54, 250), pos.z * 8)
    } else {
        BlockPos::new(
            pos.x.div_euclid(8),
            pos.y.clamp(16, 118),
            pos.z.div_euclid(8),
        )
    }
}

/// Find the closest existing `minecraft:nether_portal` block within `search_radius` columns
/// centered at `center`, returning the lowest portal block of the matched column.
pub fn find_nearby_nether_portal<W: BlockWorld>(
    world: &mut W,
    center: BlockPos,
    search_radius: i32,
    min_y: i32,
    max_y: i32,
) -> Option<BlockPos> {
    let r = search_radius.clamp(1, 128);
    let mut best: Option<(i64, BlockPos)> = None;

    for dx in -r..=r {
        for dz in -r..=r {
            let x = center.x + dx;
            let z = center.z + dz;
            for y in min_y..=max_y {
                let bp = BlockPos::new(x, y, z);
                if block_behavior(world.get_block_state(bp).0).kind == KIND_NETHER_PORTAL {
                    let dist2 = (dx as i64) * (dx as i64)
                        + ((y - center.y) as i64) * ((y - center.y) as i64)
                        + (dz as i64) * (dz as i64);
                    if best.is_none_or(|(b_d2, _)| dist2 < b_d2) {
                        best = Some((dist2, bp));
                    }
                    break; // lowest portal block in column is closest standing height
                }
            }
        }
    }

    best.map(|(_, pos)| pos)
}

/// Build a complete 4-wide × 5-tall obsidian Nether portal with 2×3 portal blocks and
/// an obsidian landing floor at `base_pos`, matching vanilla `PortalForcer.createPortal`.
pub fn create_nether_portal_frame<W: BlockWorld>(
    world: &mut W,
    base_pos: BlockPos,
    along_x: bool,
) -> Vec<(BlockPos, BlockStateId)> {
    let obsidian = default_state_id("minecraft:obsidian").unwrap_or(BlockStateId::STONE);
    let mut portal_nbt = NbtCompound::new();
    portal_nbt.insert("Name", NbtTag::String("minecraft:nether_portal".into()));
    let mut props = NbtCompound::new();
    props.insert(
        "axis",
        NbtTag::String((if along_x { "x" } else { "z" }).into()),
    );
    portal_nbt.insert("Properties", NbtTag::Compound(props));
    let portal = lookup_block_state_from_nbt(&portal_nbt)
        .or_else(|| default_state_id("minecraft:nether_portal"))
        .unwrap_or(BlockStateId::AIR);

    let (ux, uz) = if along_x { (1, 0) } else { (0, 1) };
    let (px, pz) = if along_x { (0, 1) } else { (1, 0) };
    let mut changed = Vec::new();

    // Clear landing zone & place obsidian floor underneath (-1..=1 perpendicular, 0..=1 along portal)
    for perp in -1..=1 {
        for along in 0..=1 {
            for dy in -1..=2 {
                let pos = base_pos.offset(along * ux + perp * px, dy, along * uz + perp * pz);
                let st = if dy < 0 { obsidian } else { BlockStateId::AIR };
                world.set_block_state(pos, st);
                changed.push((pos, st));
            }
        }
    }

    // 4x5 Obsidian Frame
    for w in -1..=2 {
        for h in -1..=3 {
            if w == -1 || w == 2 || h == -1 || h == 3 {
                let pos = base_pos.offset(w * ux, h, w * uz);
                world.set_block_state(pos, obsidian);
                changed.push((pos, obsidian));
            }
        }
    }

    // 2x3 Nether Portal interior
    for w in 0..=1 {
        for h in 0..=2 {
            let pos = base_pos.offset(w * ux, h, w * uz);
            world.set_block_state(pos, portal);
            changed.push((pos, portal));
        }
    }

    changed
}

/// Vanilla End entry spawn point (`ServerLevel.END_SPAWN_POINT = (100, 50, 0)`):
/// creates a 5×5 obsidian platform at `y = 48` (`x in 98..=102, z in -2..=2`) and clears `y = 49..=51`.
pub fn build_end_spawn_platform<W: BlockWorld>(world: &mut W) -> Vec<(BlockPos, BlockStateId)> {
    let obsidian = default_state_id("minecraft:obsidian").unwrap_or(BlockStateId::STONE);
    let mut changed = Vec::new();
    for x in 98..=102 {
        for z in -2..=2 {
            for y in 48..=51 {
                let pos = BlockPos::new(x, y, z);
                let st = if y == 48 { obsidian } else { BlockStateId::AIR };
                world.set_block_state(pos, st);
                changed.push((pos, st));
            }
        }
    }
    changed
}

// ============================================================================
// Part 2: Beacon Pyramids & Aura Effects
// ============================================================================

/// Returns `true` if `state` belongs to `#minecraft:beacon_base_blocks`.
#[inline]
pub fn is_beacon_base_block(state: BlockStateId) -> bool {
    matches!(
        state.block_name(),
        "minecraft:iron_block"
            | "minecraft:gold_block"
            | "minecraft:emerald_block"
            | "minecraft:diamond_block"
            | "minecraft:netherite_block"
    )
}

/// Compute Beacon pyramid tier `0..=4` underneath `beacon_pos` (`BeaconBlockEntity.updateBase`).
pub fn compute_beacon_level<W: BlockWorld>(world: &mut W, beacon_pos: BlockPos) -> u8 {
    let mut levels = 0u8;
    for step in 1..=4_i32 {
        let ly = beacon_pos.y - step;
        let mut ok = true;
        'tier: for dx in -step..=step {
            for dz in -step..=step {
                if !is_beacon_base_block(world.get_block_state(BlockPos::new(
                    beacon_pos.x + dx,
                    ly,
                    beacon_pos.z + dz,
                ))) {
                    ok = false;
                    break 'tier;
                }
            }
        }
        if !ok {
            break;
        }
        levels = step as u8;
    }
    levels
}

/// Returns `true` if no opaque light-dampening block (except bedrock) blocks the beacon beam up to `max_y`.
pub fn beacon_has_clear_sky<W: BlockWorld>(world: &mut W, beacon_pos: BlockPos, max_y: i32) -> bool {
    for y in (beacon_pos.y + 1)..max_y {
        let st = world.get_block_state(BlockPos::new(beacon_pos.x, y, beacon_pos.z));
        if st.props().light_dampening >= 15 && st.block_name() != "minecraft:bedrock" {
            return false;
        }
    }
    true
}

#[inline]
pub fn is_valid_beacon_primary(level: u8, effect_name: &str) -> bool {
    let req = match effect_name {
        "minecraft:speed" | "minecraft:haste" => 1,
        "minecraft:resistance" | "minecraft:jump_boost" => 2,
        "minecraft:strength" => 3,
        _ => return false,
    };
    level >= req
}

#[inline]
pub fn is_valid_beacon_secondary(level: u8, primary: Option<&str>, secondary: &str) -> bool {
    if level < 4 {
        return false;
    }
    secondary == "minecraft:regeneration" || primary == Some(secondary)
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct BeaconState {
    pub levels: u8,
    pub primary_effect: Option<String>,
    pub secondary_effect: Option<String>,
}

impl BeaconState {
    pub fn new() -> Self {
        Self::default()
    }

    #[inline]
    pub fn effect_range_blocks(&self) -> f64 {
        (self.levels as f64) * 10.0 + 10.0
    }

    #[inline]
    pub fn effect_duration_ticks(&self) -> i32 {
        (9 + (self.levels as i32) * 2) * 20
    }

    /// Attempt to configure primary/secondary beacon effects matching current pyramid `levels`.
    pub fn set_effects(&mut self, primary: Option<&str>, secondary: Option<&str>) -> bool {
        if let Some(p) = primary {
            if !is_valid_beacon_primary(self.levels, p) {
                return false;
            }
        }
        if let Some(s) = secondary {
            if !is_valid_beacon_secondary(self.levels, primary, s) {
                return false;
            }
        }
        self.primary_effect = primary.map(str::to_string);
        self.secondary_effect = secondary.map(str::to_string);
        true
    }

    /// Active status effects emitted by this beacon: `(effect_name, duration_ticks, amplifier)`.
    pub fn active_effects(&self) -> Vec<(&str, i32, i32)> {
        if self.levels == 0 {
            return Vec::new();
        }
        let Some(ref pri) = self.primary_effect else {
            return Vec::new();
        };
        let dur = self.effect_duration_ticks();
        let doubled = self.levels >= 4 && self.secondary_effect.as_deref() == Some(pri.as_str());
        let mut out = vec![(pri.as_str(), dur, if doubled { 1 } else { 0 })];
        if self.levels >= 4 {
            if let Some(ref sec) = self.secondary_effect {
                if sec.as_str() != pri.as_str() {
                    out.push((sec.as_str(), dur, 0));
                }
            }
        }
        out
    }

    pub fn save_to_nbt(&self) -> NbtCompound {
        let mut c = NbtCompound::new();
        c.insert("id", NbtTag::String("minecraft:beacon".into()));
        c.insert("Levels", NbtTag::Int(self.levels as i32));
        if let Some(ref p) = self.primary_effect {
            c.insert("primary_effect", NbtTag::String(p.clone()));
        }
        if let Some(ref s) = self.secondary_effect {
            c.insert("secondary_effect", NbtTag::String(s.clone()));
        }
        c
    }

    pub fn load_from_nbt(nbt: &NbtCompound) -> Self {
        Self {
            levels: nbt.get_int("Levels").unwrap_or(0).clamp(0, 4) as u8,
            primary_effect: nbt.get_string("primary_effect").map(str::to_string),
            secondary_effect: nbt.get_string("secondary_effect").map(str::to_string),
        }
    }
}

// ============================================================================
// Part 3: Shulker Box Rules & Jukebox Playback
// ============================================================================

pub const SHULKER_BOX_SLOTS: usize = 27;

#[inline]
pub fn is_shulker_box_item(item_name: &str) -> bool {
    item_name == "minecraft:shulker_box" || item_name.ends_with("_shulker_box")
}

/// Vanilla `ShulkerBoxSlot.mayPlace`: disallows nesting any Shulker Box inside another Shulker Box.
#[inline]
pub fn shulker_box_may_place(stack: &ItemStack) -> bool {
    if stack.is_empty() {
        return true;
    }
    mc_data::items::item_by_id(stack.item_id)
        .map(|i| !is_shulker_box_item(i.name))
        .unwrap_or(true)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct JukeboxDiscInfo {
    pub item_name: &'static str,
    pub comparator_signal: u8,
    pub length_ticks: u32,
}

pub fn lookup_music_disc(item_name: &str) -> Option<JukeboxDiscInfo> {
    let (sig, secs) = match item_name {
        "minecraft:music_disc_13" => (1, 178),
        "minecraft:music_disc_cat" => (2, 185),
        "minecraft:music_disc_blocks" => (3, 345),
        "minecraft:music_disc_chirp" => (4, 185),
        "minecraft:music_disc_far" => (5, 174),
        "minecraft:music_disc_mall" => (6, 197),
        "minecraft:music_disc_mellohi" => (7, 96),
        "minecraft:music_disc_stal" => (8, 150),
        "minecraft:music_disc_strad" => (9, 188),
        "minecraft:music_disc_ward" => (10, 251),
        "minecraft:music_disc_11" => (11, 71),
        "minecraft:music_disc_wait" => (12, 238),
        "minecraft:music_disc_otherside" => (14, 195),
        "minecraft:music_disc_5" => (15, 178),
        "minecraft:music_disc_pigstep" => (13, 149),
        "minecraft:music_disc_relic" => (14, 218),
        "minecraft:music_disc_creator" => (12, 176),
        "minecraft:music_disc_creator_music_box" => (11, 73),
        "minecraft:music_disc_precipice" => (13, 299),
        "minecraft:music_disc_lava_chicken" => (9, 134),
        "minecraft:music_disc_tears" => (10, 175),
        _ => return None,
    };
    Some(JukeboxDiscInfo {
        item_name: mc_data::items::item_by_name(item_name)?.name,
        comparator_signal: sig,
        length_ticks: secs * 20,
    })
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct JukeboxState {
    pub record: ItemStack,
    pub ticks_since_song_started: u32,
    pub playing: bool,
}

impl JukeboxState {
    pub fn insert_disc(&mut self, mut stack: ItemStack) -> bool {
        if !self.record.is_empty() || stack.is_empty() {
            return false;
        }
        let Some(info) = mc_data::items::item_by_id(stack.item_id) else {
            return false;
        };
        if lookup_music_disc(info.name).is_none() {
            return false;
        }
        stack.count = 1;
        self.record = stack;
        self.ticks_since_song_started = 0;
        self.playing = true;
        true
    }

    pub fn eject_disc(&mut self) -> Option<ItemStack> {
        if self.record.is_empty() {
            return None;
        }
        self.playing = false;
        self.ticks_since_song_started = 0;
        Some(std::mem::take(&mut self.record))
    }

    pub fn comparator_signal(&self) -> u8 {
        if self.record.is_empty() {
            return 0;
        }
        mc_data::items::item_by_id(self.record.item_id)
            .and_then(|i| lookup_music_disc(i.name))
            .map(|d| d.comparator_signal)
            .unwrap_or(0)
    }

    pub fn tick(&mut self) -> bool {
        if !self.playing || self.record.is_empty() {
            return false;
        }
        let length = mc_data::items::item_by_id(self.record.item_id)
            .and_then(|i| lookup_music_disc(i.name))
            .map(|d| d.length_ticks)
            .unwrap_or(0);
        self.ticks_since_song_started += 1;
        if self.ticks_since_song_started >= length {
            self.playing = false;
            return true;
        }
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashMap;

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

    #[test]
    fn nether_portal_scaling_creation_and_end_platform() {
        assert_eq!(scale_portal_coords(BlockPos::new(800, 70, -160), false), BlockPos::new(100, 70, -20));
        assert_eq!(scale_portal_coords(BlockPos::new(100, 70, -20), true), BlockPos::new(800, 70, -160));

        let mut world = MapWorld::new();
        assert!(find_nearby_nether_portal(&mut world, BlockPos::new(10, 64, 10), 16, 0, 128).is_none());
        let created = create_nether_portal_frame(&mut world, BlockPos::new(10, 64, 10), true);
        assert!(created.iter().any(|(_, b)| b.block_name() == "minecraft:nether_portal"));
        assert!(created.iter().any(|(_, b)| b.block_name() == "minecraft:obsidian"));

        let found = find_nearby_nether_portal(&mut world, BlockPos::new(12, 65, 12), 16, 50, 80);
        assert!(found.is_some());

        let end_plat = build_end_spawn_platform(&mut world);
        assert_eq!(
            world.get_block_state(BlockPos::new(100, 48, 0)).block_name(),
            "minecraft:obsidian"
        );
        assert!(world.get_block_state(BlockPos::new(100, 50, 0)).is_air());
        assert_eq!(end_plat.len(), 5 * 5 * 4);
    }

    #[test]
    fn beacon_pyramid_effects_shulker_and_jukebox() {
        let mut world = MapWorld::new();
        let iron = default_state_id("minecraft:iron_block").unwrap();
        let beacon_pos = BlockPos::new(0, 70, 0);

        for step in 1..=4_i32 {
            for dx in -step..=step {
                for dz in -step..=step {
                    world.set_block_state(BlockPos::new(dx, beacon_pos.y - step, dz), iron);
                }
            }
        }
        assert_eq!(compute_beacon_level(&mut world, beacon_pos), 4);
        assert!(beacon_has_clear_sky(&mut world, beacon_pos, 320));

        let mut bs = BeaconState::new();
        bs.levels = 4;
        assert!(bs.set_effects(Some("minecraft:haste"), Some("minecraft:haste")));
        assert_eq!(bs.effect_range_blocks(), 50.0);
        assert_eq!(bs.active_effects(), vec![("minecraft:haste", 340, 1)]);

        // Shulker anti-nesting
        let shulker = ItemStack::from_name("minecraft:blue_shulker_box", 1).unwrap();
        let diamond = ItemStack::from_name("minecraft:diamond", 1).unwrap();
        assert!(!shulker_box_may_place(&shulker));
        assert!(shulker_box_may_place(&diamond));

        // Jukebox
        let mut jb = JukeboxState::default();
        let disc = ItemStack::from_name("minecraft:music_disc_otherside", 1).unwrap();
        assert!(jb.insert_disc(disc));
        assert_eq!(jb.comparator_signal(), 14);
        assert!(jb.playing);
        assert!(jb.eject_disc().is_some());
        assert_eq!(jb.comparator_signal(), 0);
    }
}
