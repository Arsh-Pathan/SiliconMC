//! Minecraft 26.3 End Dragon Fight, End Island Obsidian Pillars, and Wither Boss mechanics.

use crate::BlockWorld;
use mc_data::{BlockStateId, default_state_id, lookup_block_state_from_nbt};
use mc_math::{BlockPos, RandomSource, Vec3, XoroshiroRandomSource};
use mc_nbt::{NbtCompound, NbtTag};
use uuid::Uuid;

// ============================================================================
// Part 1: End Island Obsidian Pillars & End Dragon Fight
// ============================================================================

/// Distance of the 10 End spikes from `(0, 0)` (`EndSpikeFeature.SPIKE_DISTANCE = 42`).
pub const END_SPIKE_RADIUS_FROM_CENTER: f64 = 42.0;

/// Maximum health of the Ender Dragon (`200.0`).
pub const DRAGON_MAX_HEALTH: f32 = 200.0;

/// Experience awarded when defeating the Ender Dragon (`12,000` first kill, `500` subsequent).
pub const DRAGON_FIRST_KILL_XP: i32 = 12_000;
pub const DRAGON_RESPAWN_KILL_XP: i32 = 500;

/// One of the 10 obsidian End Island pillars surrounding the main End island podium.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EndSpike {
    pub center_x: i32,
    pub center_z: i32,
    pub radius: i32,
    pub height: i32,
    pub guarded: bool,
}

impl EndSpike {
    /// Center block position at the top of the obsidian pillar where the End Crystal's bedrock base sits.
    #[inline]
    pub const fn crystal_base_pos(self) -> BlockPos {
        BlockPos::new(self.center_x, self.height, self.center_z)
    }

    /// World position of the floating End Crystal above this pillar (`(cx + 0.5, height + 1, cz + 0.5)`).
    #[inline]
    pub const fn crystal_pos(self) -> Vec3 {
        Vec3::new(
            self.center_x as f64 + 0.5,
            self.height as f64 + 1.0,
            self.center_z as f64 + 0.5,
        )
    }
}

/// Deterministically compute the 10 seeded End Island obsidian spikes matching
/// `EndSpikeFeature.SpikeCacheLoader` (`radius = 2 + size / 3`, `height = 76 + size * 3`,
/// `guarded = (size == 1 || size == 2)`).
pub fn compute_end_spikes(seed: i64) -> [EndSpike; 10] {
    let mut seed_rng = XoroshiroRandomSource::new(seed);
    let cache_key = (seed_rng.next_long() & 65_535) as i64;
    let mut rng = XoroshiroRandomSource::new(cache_key);

    // Fisher-Yates shuffle matching vanilla Util.toShuffledList(0..10)
    let mut sizes = [0_i32, 1, 2, 3, 4, 5, 6, 7, 8, 9];
    for i in (1..10).rev() {
        let j = rng.next_int_bounded((i + 1) as i32) as usize;
        sizes.swap(i, j);
    }

    let mut out = [EndSpike {
        center_x: 0,
        center_z: 0,
        radius: 2,
        height: 76,
        guarded: false,
    }; 10];

    for (i, &size) in sizes.iter().enumerate() {
        let angle = 2.0 * (-std::f64::consts::PI + (std::f64::consts::PI / 10.0) * i as f64);
        let center_x = (END_SPIKE_RADIUS_FROM_CENTER * angle.cos()).floor() as i32;
        let center_z = (END_SPIKE_RADIUS_FROM_CENTER * angle.sin()).floor() as i32;
        let radius = 2 + size / 3;
        let height = 76 + size * 3;
        let guarded = size == 1 || size == 2;
        out[i] = EndSpike {
            center_x,
            center_z,
            radius,
            height,
            guarded,
        };
    }

    out
}

/// Build the blocks forming an [`EndSpike`]: obsidian cylinder from `y = 0..height`,
/// bedrock crystal base at `(cx, height, cz)`, fire at `height + 1`, and iron-bar cage if guarded.
pub fn build_end_spike_blocks(spike: &EndSpike) -> Vec<(BlockPos, BlockStateId)> {
    let obsidian = default_state_id("minecraft:obsidian").unwrap_or(BlockStateId::STONE);
    let bedrock = default_state_id("minecraft:bedrock").unwrap_or(BlockStateId::BEDROCK);
    let fire = default_state_id("minecraft:fire").unwrap_or(BlockStateId::AIR);
    let iron_bars = default_state_id("minecraft:iron_bars").unwrap_or(BlockStateId::STONE);

    let r = spike.radius;
    let r2_plus_1 = r * r + 1;
    let mut blocks = Vec::new();

    for dx in -r..=r {
        for dz in -r..=r {
            if dx * dx + dz * dz <= r2_plus_1 {
                for y in 0..spike.height {
                    blocks.push((
                        BlockPos::new(spike.center_x + dx, y, spike.center_z + dz),
                        obsidian,
                    ));
                }
            }
        }
    }

    if spike.guarded {
        for dx in -2_i32..=2 {
            for dz in -2_i32..=2 {
                for dy in 0_i32..=3 {
                    let is_x_side = dx.abs() == 2;
                    let is_z_side = dz.abs() == 2;
                    let top = dy == 3;
                    if is_x_side || is_z_side || top {
                        let x_edge = dx == -2 || dx == 2 || top;
                        let z_edge = dz == -2 || dz == 2 || top;
                        let mut nbt = NbtCompound::new();
                        nbt.insert("Name", NbtTag::String("minecraft:iron_bars".to_string()));
                        let mut props = NbtCompound::new();
                        props.insert(
                            "north",
                            NbtTag::String((if x_edge && dz != -2 { "true" } else { "false" }).into()),
                        );
                        props.insert(
                            "south",
                            NbtTag::String((if x_edge && dz != 2 { "true" } else { "false" }).into()),
                        );
                        props.insert(
                            "west",
                            NbtTag::String((if z_edge && dx != -2 { "true" } else { "false" }).into()),
                        );
                        props.insert(
                            "east",
                            NbtTag::String((if z_edge && dx != 2 { "true" } else { "false" }).into()),
                        );
                        nbt.insert("Properties", NbtTag::Compound(props));
                        let state = lookup_block_state_from_nbt(&nbt).unwrap_or(iron_bars);
                        blocks.push((
                            BlockPos::new(
                                spike.center_x + dx,
                                spike.height + dy,
                                spike.center_z + dz,
                            ),
                            state,
                        ));
                    }
                }
            }
        }
    }

    let crystal_pos = BlockPos::new(spike.center_x, spike.height + 1, spike.center_z);
    blocks.push((crystal_pos.offset(0, -1, 0), bedrock));
    if !fire.is_air() {
        blocks.push((crystal_pos, fire));
    }

    blocks
}

/// Build the vanilla End Exit Portal fountain centered at `origin` (`EndPodiumFeature`).
///
/// When `active` is `true`, fills the basin with `minecraft:end_portal` blocks;
/// when `with_egg` is `true`, places `minecraft:dragon_egg` atop the central pillar (`origin + (0, 4, 0)`).
pub fn build_exit_portal_blocks(
    origin: BlockPos,
    active: bool,
    with_egg: bool,
) -> Vec<(BlockPos, BlockStateId)> {
    let bedrock = default_state_id("minecraft:bedrock").unwrap_or(BlockStateId::BEDROCK);
    let end_stone = default_state_id("minecraft:end_stone").unwrap_or(BlockStateId::STONE);
    let end_portal = default_state_id("minecraft:end_portal").unwrap_or(BlockStateId::AIR);
    let dragon_egg = default_state_id("minecraft:dragon_egg").unwrap_or(bedrock);

    let mut blocks = Vec::new();
    for x in (origin.x - 4)..=(origin.x + 4) {
        for z in (origin.z - 4)..=(origin.z + 4) {
            for y in (origin.y - 1)..=(origin.y + 4) {
                let dx = (x - origin.x) as f64;
                let dy = (y - origin.y) as f64;
                let dz = (z - origin.z) as f64;
                let dist = (dx * dx + dy * dy + dz * dz).sqrt();
                let inside_rim = dist < 2.5;
                let in_podium = inside_rim || dist < 3.5;
                if !in_podium {
                    continue;
                }
                let pos = BlockPos::new(x, y, z);
                if y < origin.y {
                    blocks.push((pos, if inside_rim { bedrock } else { end_stone }));
                } else if y > origin.y {
                    blocks.push((pos, BlockStateId::AIR));
                } else if !inside_rim {
                    blocks.push((pos, bedrock));
                } else if active {
                    blocks.push((pos, end_portal));
                } else {
                    blocks.push((pos, BlockStateId::AIR));
                }
            }
        }
    }

    for dy in 0..4 {
        blocks.push((origin.offset(0, dy, 0), bedrock));
    }

    for (dir_name, ox, oz) in [
        ("north", 0, -1),
        ("south", 0, 1),
        ("west", -1, 0),
        ("east", 1, 0),
    ] {
        let mut nbt = NbtCompound::new();
        nbt.insert("Name", NbtTag::String("minecraft:wall_torch".into()));
        let mut props = NbtCompound::new();
        props.insert("facing", NbtTag::String(dir_name.into()));
        nbt.insert("Properties", NbtTag::Compound(props));
        let torch = lookup_block_state_from_nbt(&nbt)
            .or_else(|| default_state_id("minecraft:wall_torch"))
            .unwrap_or(BlockStateId::AIR);
        blocks.push((origin.offset(ox, 2, oz), torch));
    }

    if with_egg {
        blocks.push((origin.offset(0, 4, 0), dragon_egg));
    }

    blocks
}

#[derive(Debug, Clone, PartialEq)]
pub struct EndCrystalState {
    pub entity_id: i32,
    pub pos: Vec3,
    pub alive: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DragonPhase {
    HoldingPattern,
    StrafePlayer,
    LandingApproach,
    Landing,
    SittingScanning,
    SittingFlaming,
    Takeoff,
    Dying,
}

#[derive(Debug, Clone, PartialEq)]
pub enum DragonAction {
    None,
    Fireball {
        origin: Vec3,
        target: Vec3,
    },
    DragonBreath {
        pos: Vec3,
        radius: f32,
    },
    CrystalDamagedDragon {
        damage: f32,
    },
    Defeated {
        pos: Vec3,
        first_kill: bool,
        xp_reward: i32,
        exit_portal_blocks: Vec<(BlockPos, BlockStateId)>,
        gateway_pos: Option<BlockPos>,
    },
}

/// Live Ender Dragon encounter state machine (`EnderDragonFight` + `EnderDragon`).
#[derive(Debug, Clone)]
pub struct EndDragonFight {
    pub boss_uuid: Uuid,
    pub dragon_eid: Option<i32>,
    pub health: f32,
    pub max_health: f32,
    pub phase: DragonPhase,
    pub phase_ticks: u32,
    pub pos: Vec3,
    pub yaw: f32,
    pub crystals: Vec<EndCrystalState>,
    pub linked_crystal_eid: Option<i32>,
    pub previously_killed: bool,
    pub dragon_killed: bool,
    pub portal_origin: BlockPos,
    pub gateways_spawned: u8,
    gateway_order: Vec<u8>,
}

impl EndDragonFight {
    pub fn new(seed: i64, portal_origin: BlockPos) -> Self {
        let mut rng = XoroshiroRandomSource::new(seed);
        let mut gateways: Vec<u8> = (0..20).collect();
        for i in (1..gateways.len()).rev() {
            let j = rng.next_int_bounded((i + 1) as i32) as usize;
            gateways.swap(i, j);
        }

        Self {
            boss_uuid: Uuid::new_v4(),
            dragon_eid: None,
            health: DRAGON_MAX_HEALTH,
            max_health: DRAGON_MAX_HEALTH,
            phase: DragonPhase::HoldingPattern,
            phase_ticks: 0,
            pos: Vec3::new(0.0, 128.0, 0.0),
            yaw: 0.0,
            crystals: Vec::new(),
            linked_crystal_eid: None,
            previously_killed: false,
            dragon_killed: false,
            portal_origin,
            gateways_spawned: 0,
            gateway_order: gateways,
        }
    }

    #[inline]
    pub fn boss_progress(&self) -> f32 {
        if self.max_health <= 0.0 {
            0.0
        } else {
            (self.health / self.max_health).clamp(0.0, 1.0)
        }
    }

    /// Damage the Ender Dragon by `amount` and emit `Defeated` when health reaches `0.0`.
    pub fn damage_dragon(&mut self, amount: f32) -> DragonAction {
        if self.dragon_killed || amount <= 0.0 {
            return DragonAction::None;
        }
        self.health = (self.health - amount).max(0.0);
        if self.health > 0.0 {
            return DragonAction::None;
        }

        self.phase = DragonPhase::Dying;
        self.dragon_killed = true;
        let first_kill = !self.previously_killed;
        self.previously_killed = true;
        let xp_reward = if first_kill {
            DRAGON_FIRST_KILL_XP
        } else {
            DRAGON_RESPAWN_KILL_XP
        };
        let exit_portal_blocks = build_exit_portal_blocks(self.portal_origin, true, first_kill);
        let gateway_pos = if self.gateways_spawned < 20 {
            let gw_idx = self.gateway_order.get(self.gateways_spawned as usize).copied();
            self.gateways_spawned += 1;
            gw_idx.map(|g| {
                let angle = 2.0 * (-std::f64::consts::PI + (std::f64::consts::PI / 20.0) * g as f64);
                BlockPos::new(
                    (96.0 * angle.cos()).floor() as i32,
                    75,
                    (96.0 * angle.sin()).floor() as i32,
                )
            })
        } else {
            None
        };

        DragonAction::Defeated {
            pos: self.pos,
            first_kill,
            xp_reward,
            exit_portal_blocks,
            gateway_pos,
        }
    }

    /// Mark crystal `crystal_eid` destroyed; deals 10.0 damage if it was actively healing the dragon.
    pub fn destroy_crystal(&mut self, crystal_eid: i32) -> DragonAction {
        for c in &mut self.crystals {
            if c.entity_id == crystal_eid {
                c.alive = false;
            }
        }
        if self.linked_crystal_eid == Some(crystal_eid) {
            self.linked_crystal_eid = None;
            let defeat = self.damage_dragon(10.0);
            if matches!(defeat, DragonAction::Defeated { .. }) {
                return defeat;
            }
            return DragonAction::CrystalDamagedDragon { damage: 10.0 };
        }
        DragonAction::None
    }

    /// Check vanilla 4-crystal respawn condition around the exit portal podium (`3` blocks out on N/S/E/W at `origin.y + 1`).
    pub fn can_respawn_dragon(crystal_positions: &[BlockPos], portal_origin: BlockPos) -> bool {
        let rim_y = portal_origin.y + 1;
        let required = [
            BlockPos::new(portal_origin.x, rim_y, portal_origin.z - 3),
            BlockPos::new(portal_origin.x, rim_y, portal_origin.z + 3),
            BlockPos::new(portal_origin.x - 3, rim_y, portal_origin.z),
            BlockPos::new(portal_origin.x + 3, rim_y, portal_origin.z),
        ];
        required.iter().all(|req| {
            crystal_positions
                .iter()
                .any(|p| (p.x - req.x).abs() <= 1 && (p.y - req.y).abs() <= 1 && (p.z - req.z).abs() <= 1)
        })
    }

    /// Respawn the Ender Dragon after 4-crystal activation.
    pub fn respawn_dragon(&mut self, new_dragon_eid: i32) {
        self.dragon_eid = Some(new_dragon_eid);
        self.health = DRAGON_MAX_HEALTH;
        self.dragon_killed = false;
        self.phase = DragonPhase::HoldingPattern;
        self.phase_ticks = 0;
        self.pos = Vec3::new(0.0, 128.0, 0.0);
        self.linked_crystal_eid = None;
    }

    /// Advance the dragon fight by 1 server tick.
    pub fn tick(&mut self, players: &[(i32, Vec3)], tick_count: u64) -> DragonAction {
        if self.dragon_killed {
            return DragonAction::None;
        }
        self.phase_ticks = self.phase_ticks.saturating_add(1);

        // Find nearest alive End Crystal within 32 blocks -> heal +1.0 HP every 10 ticks
        let nearest_crystal = self
            .crystals
            .iter()
            .filter(|c| c.alive && c.pos.distance_to_sqr(self.pos) <= 32.0 * 32.0)
            .min_by(|a, b| {
                a.pos
                    .distance_to_sqr(self.pos)
                    .total_cmp(&b.pos.distance_to_sqr(self.pos))
            })
            .map(|c| c.entity_id);
        self.linked_crystal_eid = nearest_crystal;
        if nearest_crystal.is_some() && tick_count % 10 == 0 && self.health < self.max_health {
            self.health = (self.health + 1.0).min(self.max_health);
        }

        let nearest_player = players.iter().copied().min_by(|a, b| {
            a.1.distance_to_sqr(self.pos)
                .total_cmp(&b.1.distance_to_sqr(self.pos))
        });

        match self.phase {
            DragonPhase::HoldingPattern => {
                let angle = (tick_count as f64) * 0.03;
                self.pos = Vec3::new(
                    angle.cos() * 45.0,
                    92.0 + (angle * 2.0).sin() * 6.0,
                    angle.sin() * 45.0,
                );
                self.yaw = (angle.to_degrees() as f32).rem_euclid(360.0);
                if self.phase_ticks >= 120 && nearest_player.is_some() {
                    self.phase = DragonPhase::StrafePlayer;
                    self.phase_ticks = 0;
                }
                DragonAction::None
            }
            DragonPhase::StrafePlayer => {
                if let Some((_, ppos)) = nearest_player {
                    let dx = ppos.x - self.pos.x;
                    let dz = ppos.z - self.pos.z;
                    self.yaw = (-dx).atan2(dz).to_degrees() as f32;
                    if self.phase_ticks % 40 == 20 {
                        let origin = Vec3::new(self.pos.x, self.pos.y + 1.0, self.pos.z);
                        self.phase = DragonPhase::LandingApproach;
                        self.phase_ticks = 0;
                        return DragonAction::Fireball {
                            origin,
                            target: ppos,
                        };
                    }
                }
                if self.phase_ticks >= 80 {
                    self.phase = DragonPhase::LandingApproach;
                    self.phase_ticks = 0;
                }
                DragonAction::None
            }
            DragonPhase::LandingApproach => {
                let perch = Vec3::new(
                    self.portal_origin.x as f64 + 0.5,
                    (self.portal_origin.y + 4) as f64,
                    self.portal_origin.z as f64 + 0.5,
                );
                self.pos = Vec3::new(
                    self.pos.x + (perch.x - self.pos.x) * 0.15,
                    self.pos.y + (perch.y - self.pos.y) * 0.15,
                    self.pos.z + (perch.z - self.pos.z) * 0.15,
                );
                if self.pos.distance_to_sqr(perch) <= 4.0 || self.phase_ticks >= 60 {
                    self.pos = perch;
                    self.phase = DragonPhase::Landing;
                    self.phase_ticks = 0;
                }
                DragonAction::None
            }
            DragonPhase::Landing => {
                self.phase = DragonPhase::SittingScanning;
                self.phase_ticks = 0;
                DragonAction::None
            }
            DragonPhase::SittingScanning => {
                if self.phase_ticks >= 25 {
                    self.phase = DragonPhase::SittingFlaming;
                    self.phase_ticks = 0;
                }
                DragonAction::None
            }
            DragonPhase::SittingFlaming => {
                if self.phase_ticks == 10 {
                    return DragonAction::DragonBreath {
                        pos: Vec3::new(
                            self.portal_origin.x as f64 + 0.5,
                            (self.portal_origin.y + 1) as f64,
                            self.portal_origin.z as f64 + 0.5,
                        ),
                        radius: 4.5,
                    };
                }
                if self.phase_ticks >= 60 {
                    self.phase = DragonPhase::Takeoff;
                    self.phase_ticks = 0;
                }
                DragonAction::None
            }
            DragonPhase::Takeoff => {
                self.pos.y += 1.5;
                if self.phase_ticks >= 20 {
                    self.phase = DragonPhase::HoldingPattern;
                    self.phase_ticks = 0;
                }
                DragonAction::None
            }
            DragonPhase::Dying => DragonAction::None,
        }
    }
}

// ============================================================================
// Part 2: Wither Boss & Multi-Block Summoning Pattern
// ============================================================================

pub const WITHER_MAX_HEALTH: f32 = 300.0;
pub const WITHER_INVULN_TICKS: u16 = 220;
pub const WITHER_XP_REWARD: i32 = 50;

#[inline]
fn is_wither_base(state: BlockStateId) -> bool {
    matches!(
        state.block_name(),
        "minecraft:soul_sand" | "minecraft:soul_soil"
    )
}

#[inline]
fn is_wither_skull(state: BlockStateId) -> bool {
    matches!(
        state.block_name(),
        "minecraft:wither_skeleton_skull" | "minecraft:wither_skeleton_wall_skull"
    )
}

/// Detect the vanilla Wither T-summoning structure (`4` soul_sand/soul_soil + `3` wither_skeleton_skull)
/// anchored near `skull_pos` along either X or Z axis, returning all 7 blocks to clear to air.
pub fn try_detect_wither_pattern<W: BlockWorld>(
    world: &mut W,
    skull_pos: BlockPos,
) -> Option<Vec<BlockPos>> {
    if !is_wither_skull(world.get_block_state(skull_pos)) {
        return None;
    }

    // Center top T block can be shifted -1, 0, or +1 along whichever axis the T spans.
    for &(ax, az) in &[(1_i32, 0_i32), (0_i32, 1_i32)] {
        for shift in -1_i32..=1 {
            let top_center = skull_pos.offset(ax * shift, 0, az * shift);
            let skulls = [
                top_center.offset(-ax, 0, -az),
                top_center,
                top_center.offset(ax, 0, az),
            ];
            let bases = [
                top_center.offset(-ax, -1, -az),
                top_center.offset(0, -1, 0),
                top_center.offset(ax, -1, az),
                top_center.offset(0, -2, 0),
            ];
            let air_sides = [
                top_center.offset(-ax, -2, -az),
                top_center.offset(ax, -2, az),
            ];

            if skulls.iter().all(|&p| is_wither_skull(world.get_block_state(p)))
                && bases.iter().all(|&p| is_wither_base(world.get_block_state(p)))
                && air_sides.iter().all(|&p| world.get_block_state(p).is_air())
            {
                let mut all = Vec::with_capacity(7);
                all.extend_from_slice(&skulls);
                all.extend_from_slice(&bases);
                return Some(all);
            }
        }
    }
    None
}

#[derive(Debug, Clone, PartialEq)]
pub enum WitherAction {
    None,
    BirthExplosion {
        pos: Vec3,
        power: f32,
    },
    ShootSkull {
        origin: Vec3,
        target: Vec3,
        dangerous_blue: bool,
    },
    Died {
        pos: Vec3,
        drop_item: &'static str,
        xp_reward: i32,
    },
}

#[derive(Debug, Clone)]
pub struct WitherBossState {
    pub boss_uuid: Uuid,
    pub entity_id: i32,
    pub pos: Vec3,
    pub health: f32,
    pub max_health: f32,
    pub invuln_ticks: u16,
    pub shoot_cooldown: u16,
    pub blue_skull_counter: u8,
}

impl WitherBossState {
    /// Spawn a new Wither in vanilla birth invulnerability (`health = 100.0`, `invuln_ticks = 220`).
    pub fn spawn(entity_id: i32, pos: Vec3) -> Self {
        Self {
            boss_uuid: Uuid::new_v4(),
            entity_id,
            pos,
            health: 100.0,
            max_health: WITHER_MAX_HEALTH,
            invuln_ticks: WITHER_INVULN_TICKS,
            shoot_cooldown: 40,
            blue_skull_counter: 0,
        }
    }

    #[inline]
    pub fn is_powered_armor(&self) -> bool {
        self.health <= self.max_health * 0.5
    }

    #[inline]
    pub fn boss_progress(&self) -> f32 {
        if self.max_health <= 0.0 {
            0.0
        } else {
            (self.health / self.max_health).clamp(0.0, 1.0)
        }
    }

    /// Apply damage, enforcing spawn invulnerability (`invuln_ticks > 0`) and Wither Armor projectile immunity (`<= 50%` HP).
    pub fn damage(&mut self, amount: f32, is_projectile: bool) -> WitherAction {
        if self.health <= 0.0 || amount <= 0.0 || self.invuln_ticks > 0 {
            return WitherAction::None;
        }
        if is_projectile && self.is_powered_armor() {
            return WitherAction::None;
        }
        self.health = (self.health - amount).max(0.0);
        if self.health <= 0.0 {
            WitherAction::Died {
                pos: self.pos,
                drop_item: "minecraft:nether_star",
                xp_reward: WITHER_XP_REWARD,
            }
        } else {
            WitherAction::None
        }
    }

    /// Advance the Wither by 1 server tick.
    pub fn tick(&mut self, nearest_target: Option<Vec3>, tick_count: u64) -> WitherAction {
        if self.health <= 0.0 {
            return WitherAction::None;
        }
        if self.invuln_ticks > 0 {
            self.invuln_ticks -= 1;
            if self.invuln_ticks % 10 == 0 {
                self.health = (self.health + 10.0).min(self.max_health);
            }
            if self.invuln_ticks == 0 {
                self.health = self.max_health;
                return WitherAction::BirthExplosion {
                    pos: self.pos,
                    power: 7.0,
                };
            }
            return WitherAction::None;
        }

        // Passive regeneration (+1 HP per 20 ticks)
        if tick_count % 20 == 0 && self.health < self.max_health {
            self.health = (self.health + 1.0).min(self.max_health);
        }

        if let Some(target) = nearest_target {
            // Hover gently toward target while keeping vertical clearance
            let desired_y = target.y + 3.0;
            let dx = target.x - self.pos.x;
            let dz = target.z - self.pos.z;
            let horiz = (dx * dx + dz * dz).sqrt();
            if horiz > 8.0 {
                self.pos.x += (dx / horiz) * 0.12;
                self.pos.z += (dz / horiz) * 0.12;
            }
            self.pos.y += ((desired_y - self.pos.y) * 0.08).clamp(-0.2, 0.2);

            if self.shoot_cooldown > 0 {
                self.shoot_cooldown -= 1;
            }
            if self.shoot_cooldown == 0 {
                self.shoot_cooldown = 40;
                self.blue_skull_counter = self.blue_skull_counter.wrapping_add(1);
                let dangerous_blue = self.blue_skull_counter % 4 == 0;
                return WitherAction::ShootSkull {
                    origin: Vec3::new(self.pos.x, self.pos.y + 2.2, self.pos.z),
                    target,
                    dangerous_blue,
                };
            }
        }
        WitherAction::None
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
    fn end_spikes_match_vanilla_geometry_and_cages() {
        let s1 = compute_end_spikes(12345);
        let s2 = compute_end_spikes(12345);
        assert_eq!(s1, s2);
        assert_eq!(s1.len(), 10);
        let guarded_count = s1.iter().filter(|s| s.guarded).count();
        assert_eq!(guarded_count, 2);
        for sp in s1 {
            let dist = ((sp.center_x * sp.center_x + sp.center_z * sp.center_z) as f64).sqrt();
            assert!((40.0..=44.0).contains(&dist), "dist={dist}");
            assert!((2..=5).contains(&sp.radius));
            assert!((76..=103).contains(&sp.height));
        }

        let guarded = s1.iter().find(|s| s.guarded).unwrap();
        let blocks = build_end_spike_blocks(guarded);
        assert!(blocks.iter().any(|(_, b)| b.block_name() == "minecraft:iron_bars"));
        assert!(blocks.iter().any(|(_, b)| b.block_name() == "minecraft:obsidian"));
        assert!(blocks.iter().any(|(_, b)| b.block_name() == "minecraft:bedrock"));
    }

    #[test]
    fn dragon_crystal_heal_damage_defeat_and_respawn_lifecycle() {
        let origin = BlockPos::new(0, 64, 0);
        let mut fight = EndDragonFight::new(999, origin);
        fight.pos = Vec3::new(0.0, 92.0, 0.0);
        fight.crystals.push(EndCrystalState {
            entity_id: 500,
            pos: Vec3::new(10.0, 92.0, 0.0),
            alive: true,
        });
        fight.health = 180.0;
        let _ = fight.tick(&[(1, Vec3::new(0.0, 64.0, 10.0))], 10);
        assert_eq!(fight.linked_crystal_eid, Some(500));
        assert_eq!(fight.health, 181.0);

        let d_act = fight.destroy_crystal(500);
        assert_eq!(d_act, DragonAction::CrystalDamagedDragon { damage: 10.0 });
        assert_eq!(fight.health, 171.0);

        let kill = fight.damage_dragon(200.0);
        match kill {
            DragonAction::Defeated {
                first_kill,
                xp_reward,
                exit_portal_blocks,
                gateway_pos,
                ..
            } => {
                assert!(first_kill);
                assert_eq!(xp_reward, 12_000);
                assert!(gateway_pos.is_some());
                assert!(exit_portal_blocks.iter().any(|(_, b)| b.block_name() == "minecraft:end_portal"));
                assert!(exit_portal_blocks.iter().any(|(_, b)| b.block_name() == "minecraft:dragon_egg"));
            }
            other => panic!("Expected Defeated, got {other:?}"),
        }

        let crystals = [
            BlockPos::new(0, 65, -3),
            BlockPos::new(0, 65, 3),
            BlockPos::new(-3, 65, 0),
            BlockPos::new(3, 65, 0),
        ];
        assert!(EndDragonFight::can_respawn_dragon(&crystals, origin));
        assert!(!EndDragonFight::can_respawn_dragon(&crystals[..3], origin));

        fight.respawn_dragon(777);
        assert!(!fight.dragon_killed);
        assert_eq!(fight.health, DRAGON_MAX_HEALTH);
        match fight.damage_dragon(250.0) {
            DragonAction::Defeated {
                first_kill,
                xp_reward,
                exit_portal_blocks,
                ..
            } => {
                assert!(!first_kill);
                assert_eq!(xp_reward, 500);
                assert!(!exit_portal_blocks.iter().any(|(_, b)| b.block_name() == "minecraft:dragon_egg"));
            }
            other => panic!("Expected respawn Defeated, got {other:?}"),
        }
    }

    #[test]
    fn wither_t_pattern_and_boss_lifecycle() {
        let mut world = MapWorld::new();
        let soul_sand = default_state_id("minecraft:soul_sand").unwrap();
        let skull = default_state_id("minecraft:wither_skeleton_skull").unwrap();

        // Build X-axis T centered at (10, 64, 10)
        for p in [
            BlockPos::new(10, 64, 10),
            BlockPos::new(10, 65, 10),
            BlockPos::new(9, 65, 10),
            BlockPos::new(11, 65, 10),
            BlockPos::new(9, 66, 10),
            BlockPos::new(10, 66, 10),
        ] {
            world.set_block_state(p, if p.y == 66 { skull } else { soul_sand });
        }
        // Not complete yet (missing 3rd skull)
        assert!(try_detect_wither_pattern(&mut world, BlockPos::new(10, 66, 10)).is_none());

        world.set_block_state(BlockPos::new(11, 66, 10), skull);
        let matched = try_detect_wither_pattern(&mut world, BlockPos::new(11, 66, 10)).unwrap();
        assert_eq!(matched.len(), 7);

        let mut wither = WitherBossState::spawn(900, Vec3::new(10.5, 64.5, 10.5));
        assert_eq!(wither.invuln_ticks, 220);
        assert_eq!(wither.damage(50.0, false), WitherAction::None); // Invulnerable during spawn

        let mut birth_pow = None;
        for t in 1..=220 {
            if let WitherAction::BirthExplosion { power, .. } = wither.tick(None, t) {
                birth_pow = Some(power);
            }
        }
        assert_eq!(birth_pow, Some(7.0));
        assert_eq!(wither.health, 300.0);

        // Melee brings health to 140 (below 50% -> Wither Armor!)
        assert_eq!(wither.damage(160.0, false), WitherAction::None);
        assert!(wither.is_powered_armor());
        // Projectile is now blocked by Wither Armor
        assert_eq!(wither.damage(50.0, true), WitherAction::None);
        assert_eq!(wither.health, 140.0);

        // Tick 40 times targeting player -> fires Wither Skull
        let mut fired = false;
        for t in 1..=40 {
            if matches!(
                wither.tick(Some(Vec3::new(20.0, 64.0, 10.0)), t),
                WitherAction::ShootSkull { .. }
            ) {
                fired = true;
            }
        }
        assert!(fired);

        // Melee kills Wither -> drops Nether Star!
        assert_eq!(
            wither.damage(200.0, false),
            WitherAction::Died {
                pos: wither.pos,
                drop_item: "minecraft:nether_star",
                xp_reward: 50,
            }
        );
    }
}
