//! Minecraft 26.3 Command Target Selectors (`@p`/`@a`/`@r`/`@s`/`@e[...]`),
//! Shield Blocking, Crossbow Multishot, Trident/Riptide, and Fishing mechanics.

use mc_data::items::item_by_name;
use mc_math::Vec3;
use mc_world::ItemStack;
use std::collections::HashMap;

// ============================================================================
// Part 1: Minecraft 26.3 Command Target Selector Parser & Evaluator
// ============================================================================

#[derive(Debug, Clone)]
pub struct SelectorCandidate {
    pub entity_id: i32,
    pub name: String,
    pub entity_type: String,
    pub pos: Vec3,
    pub is_player: bool,
    pub gamemode: Option<i32>,
    pub tags: Vec<String>,
}

#[derive(Debug, Clone)]
pub struct SelectorContext {
    pub sender_eid: Option<i32>,
    pub origin: Vec3,
    pub seed: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectorBase {
    NearestPlayer,
    AllPlayers,
    RandomPlayer,
    SelfEntity,
    AllEntities,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SelectorSort {
    Nearest,
    Furthest,
    Random,
    Arbitrary,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct FloatRange {
    pub min: Option<f64>,
    pub max: Option<f64>,
}

impl FloatRange {
    #[inline]
    pub fn matches(&self, val: f64) -> bool {
        self.min.is_none_or(|lo| val >= lo) && self.max.is_none_or(|hi| val <= hi)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct ParsedSelector {
    pub base: SelectorBase,
    pub limit: Option<usize>,
    pub sort: SelectorSort,
    pub distance: Option<FloatRange>,
    pub type_filters: Vec<(String, bool)>,
    pub name_filters: Vec<(String, bool)>,
    pub gamemode_filters: Vec<(i32, bool)>,
    pub tag_filters: Vec<(String, bool)>,
    pub x: Option<f64>,
    pub y: Option<f64>,
    pub z: Option<f64>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum TargetSelector {
    Literal(String),
    Parsed(ParsedSelector),
}

fn parse_float_range(s: &str) -> Result<FloatRange, String> {
    if let Some((a, b)) = s.split_once("..") {
        let min = if a.is_empty() {
            None
        } else {
            Some(a.parse::<f64>().map_err(|_| format!("Invalid range min: {a}"))?)
        };
        let max = if b.is_empty() {
            None
        } else {
            Some(b.parse::<f64>().map_err(|_| format!("Invalid range max: {b}"))?)
        };
        Ok(FloatRange { min, max })
    } else {
        let exact = s.parse::<f64>().map_err(|_| format!("Invalid number: {s}"))?;
        Ok(FloatRange {
            min: Some(exact),
            max: Some(exact),
        })
    }
}

fn parse_gamemode_val(s: &str) -> Result<i32, String> {
    match s.to_ascii_lowercase().as_str() {
        "survival" | "0" => Ok(0),
        "creative" | "1" => Ok(1),
        "adventure" | "2" => Ok(2),
        "spectator" | "3" => Ok(3),
        _ => Err(format!("Unknown gamemode in selector: {s}")),
    }
}

/// Parse a target selector expression (`@p`, `@a`, `@r`, `@s`, `@e[...]`) or plain player name.
pub fn parse_target_selector(input: &str) -> Result<TargetSelector, String> {
    let trimmed = input.trim();
    if !trimmed.starts_with('@') {
        return Ok(TargetSelector::Literal(trimmed.to_string()));
    }
    let var = trimmed.chars().nth(1).ok_or("Empty selector")?;
    let (base, default_limit, default_sort) = match var {
        'p' => (SelectorBase::NearestPlayer, Some(1), SelectorSort::Nearest),
        'a' => (SelectorBase::AllPlayers, None, SelectorSort::Arbitrary),
        'r' => (SelectorBase::RandomPlayer, Some(1), SelectorSort::Random),
        's' => (SelectorBase::SelfEntity, Some(1), SelectorSort::Arbitrary),
        'e' => (SelectorBase::AllEntities, None, SelectorSort::Arbitrary),
        _ => return Err(format!("Unknown selector variable @{var}")),
    };

    let mut sel = ParsedSelector {
        base,
        limit: default_limit,
        sort: default_sort,
        distance: None,
        type_filters: Vec::new(),
        name_filters: Vec::new(),
        gamemode_filters: Vec::new(),
        tag_filters: Vec::new(),
        x: None,
        y: None,
        z: None,
    };

    let rest = trimmed[2..].trim();
    if rest.is_empty() {
        return Ok(TargetSelector::Parsed(sel));
    }
    if !rest.starts_with('[') || !rest.ends_with(']') {
        return Err(format!("Malformed selector arguments: {rest}"));
    }
    let inner = &rest[1..rest.len() - 1];
    for part in inner.split(',').map(str::trim).filter(|s| !s.is_empty()) {
        let (k, raw_v) = part
            .split_once('=')
            .ok_or_else(|| format!("Expected key=value in selector: {part}"))?;
        let key = k.trim();
        let val_str = raw_v.trim();
        let (negated, val) = if let Some(stripped) = val_str.strip_prefix('!') {
            (true, stripped.trim())
        } else {
            (false, val_str)
        };
        match key {
            "type" => {
                let full = if val.contains(':') {
                    val.to_string()
                } else {
                    format!("minecraft:{val}")
                };
                sel.type_filters.push((full, negated));
            }
            "name" => sel.name_filters.push((val.to_string(), negated)),
            "distance" => sel.distance = Some(parse_float_range(val_str)?),
            "limit" => {
                let lim = val_str
                    .parse::<usize>()
                    .map_err(|_| format!("Invalid limit: {val_str}"))?;
                sel.limit = Some(lim);
            }
            "sort" => {
                sel.sort = match val_str {
                    "nearest" => SelectorSort::Nearest,
                    "furthest" => SelectorSort::Furthest,
                    "random" => SelectorSort::Random,
                    "arbitrary" => SelectorSort::Arbitrary,
                    _ => return Err(format!("Unknown selector sort: {val_str}")),
                };
            }
            "gamemode" => {
                let gm = parse_gamemode_val(val)?;
                sel.gamemode_filters.push((gm, negated));
            }
            "tag" => sel.tag_filters.push((val.to_string(), negated)),
            "x" => {
                sel.x = Some(val_str.parse::<f64>().map_err(|_| format!("Invalid x: {val_str}"))?)
            }
            "y" => {
                sel.y = Some(val_str.parse::<f64>().map_err(|_| format!("Invalid y: {val_str}"))?)
            }
            "z" => {
                sel.z = Some(val_str.parse::<f64>().map_err(|_| format!("Invalid z: {val_str}"))?)
            }
            _ => return Err(format!("Unsupported selector option: {key}")),
        }
    }

    Ok(TargetSelector::Parsed(sel))
}

#[inline]
fn splitmix64(mut x: u64) -> u64 {
    x = x.wrapping_add(0x9E37_79B9_7F4A_7C15);
    x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
    x ^ (x >> 31)
}

/// Evaluate a parsed [`TargetSelector`] against candidate players/entities.
pub fn resolve_selector<'a>(
    selector: &TargetSelector,
    ctx: &SelectorContext,
    candidates: &'a [SelectorCandidate],
) -> Vec<&'a SelectorCandidate> {
    match selector {
        TargetSelector::Literal(name) => candidates
            .iter()
            .filter(|c| c.is_player && c.name.eq_ignore_ascii_case(name))
            .collect(),
        TargetSelector::Parsed(sel) => {
            let ref_pos = Vec3::new(
                sel.x.unwrap_or(ctx.origin.x),
                sel.y.unwrap_or(ctx.origin.y),
                sel.z.unwrap_or(ctx.origin.z),
            );
            let mut matched: Vec<&'a SelectorCandidate> = candidates
                .iter()
                .filter(|c| {
                    match sel.base {
                        SelectorBase::NearestPlayer
                        | SelectorBase::AllPlayers
                        | SelectorBase::RandomPlayer => {
                            if !c.is_player {
                                return false;
                            }
                        }
                        SelectorBase::SelfEntity => {
                            if Some(c.entity_id) != ctx.sender_eid {
                                return false;
                            }
                        }
                        SelectorBase::AllEntities => {}
                    }
                    if let Some(ref dr) = sel.distance {
                        let d = c.pos.distance_to_sqr(ref_pos).sqrt();
                        if !dr.matches(d) {
                            return false;
                        }
                    }
                    if !sel.type_filters.is_empty() {
                        let pos_req: Vec<&str> = sel
                            .type_filters
                            .iter()
                            .filter(|(_, neg)| !*neg)
                            .map(|(t, _)| t.as_str())
                            .collect();
                        if !pos_req.is_empty() && !pos_req.contains(&c.entity_type.as_str()) {
                            return false;
                        }
                        for (t, neg) in &sel.type_filters {
                            if *neg && c.entity_type == *t {
                                return false;
                            }
                        }
                    }
                    for (name, neg) in &sel.name_filters {
                        let eq = c.name == *name;
                        if (*neg && eq) || (!*neg && !eq) {
                            return false;
                        }
                    }
                    if !sel.gamemode_filters.is_empty() {
                        let Some(gm) = c.gamemode else {
                            return false;
                        };
                        for &(want, neg) in &sel.gamemode_filters {
                            let eq = gm == want;
                            if (neg && eq) || (!neg && !eq) {
                                return false;
                            }
                        }
                    }
                    for (tag, neg) in &sel.tag_filters {
                        let has = c.tags.iter().any(|t| t == tag);
                        if (*neg && has) || (!*neg && !has) {
                            return false;
                        }
                    }
                    true
                })
                .collect();

            match sel.sort {
                SelectorSort::Nearest => matched.sort_by(|a, b| {
                    a.pos
                        .distance_to_sqr(ref_pos)
                        .total_cmp(&b.pos.distance_to_sqr(ref_pos))
                }),
                SelectorSort::Furthest => matched.sort_by(|a, b| {
                    b.pos
                        .distance_to_sqr(ref_pos)
                        .total_cmp(&a.pos.distance_to_sqr(ref_pos))
                }),
                SelectorSort::Random => matched.sort_by_key(|c| {
                    splitmix64(ctx.seed ^ ((c.entity_id as u32 as u64).wrapping_mul(0x9E37_79B9)))
                }),
                SelectorSort::Arbitrary => {}
            }

            if let Some(lim) = sel.limit {
                matched.truncate(lim);
            }
            matched
        }
    }
}

// ============================================================================
// Part 2: Shield Blocking, Crossbow Multishot & Trident Throw / Riptide
// ============================================================================

/// Vanilla Shield disable duration (`5.0` seconds = `100` ticks) when hit with an axe.
pub const SHIELD_DISABLE_TICKS: i32 = 100;

#[derive(Debug, Clone, PartialEq)]
pub struct ShieldBlockOutcome {
    pub blocked: bool,
    pub shield_disabled: bool,
    pub shield_damage: i32,
    pub attacker_knockback: Option<Vec3>,
}

/// Evaluate vanilla front-180° Shield blocking, durability cost, and axe cooldown disabling.
pub fn evaluate_shield_block(
    defender_pos: Vec3,
    defender_yaw: f32,
    is_blocking: bool,
    shield_cooldown_ticks: i32,
    attacker_pos: Vec3,
    attacker_weapon_name: Option<&str>,
    incoming_damage: f32,
) -> ShieldBlockOutcome {
    if !is_blocking || shield_cooldown_ticks > 0 || incoming_damage <= 0.0 {
        return ShieldBlockOutcome {
            blocked: false,
            shield_disabled: false,
            shield_damage: 0,
            attacker_knockback: None,
        };
    }

    let yr = (defender_yaw as f64).to_radians();
    let look_x = -yr.sin();
    let look_z = yr.cos();
    let to_att_x = attacker_pos.x - defender_pos.x;
    let to_att_z = attacker_pos.z - defender_pos.z;
    let len = (to_att_x * to_att_x + to_att_z * to_att_z).sqrt();
    let in_front = if len < 1e-6 {
        true
    } else {
        (look_x * (to_att_x / len) + look_z * (to_att_z / len)) >= 0.0
    };

    if !in_front {
        return ShieldBlockOutcome {
            blocked: false,
            shield_disabled: false,
            shield_damage: 0,
            attacker_knockback: None,
        };
    }

    let is_axe = attacker_weapon_name.is_some_and(|w| w.ends_with("_axe"));
    let shield_damage = if incoming_damage >= 3.0 {
        1 + incoming_damage.floor() as i32
    } else {
        0
    };
    let kb = if len >= 1e-6 {
        Some(Vec3::new((to_att_x / len) * 0.5, 0.25, (to_att_z / len) * 0.5))
    } else {
        Some(Vec3::new(0.0, 0.25, 0.0))
    };

    ShieldBlockOutcome {
        blocked: true,
        shield_disabled: is_axe,
        shield_damage,
        attacker_knockback: kb,
    }
}

#[inline]
fn direction_velocity(yaw: f32, pitch: f32, speed: f64) -> Vec3 {
    let yr = (yaw as f64).to_radians();
    let pr = (pitch as f64).to_radians();
    Vec3::new(
        -yr.sin() * pr.cos() * speed,
        -pr.sin() * speed,
        yr.cos() * pr.cos() * speed,
    )
}

/// Vanilla Crossbow launch velocities (`3.15` speed, `-10° / 0° / +10°` yaw spread for Multishot).
pub fn crossbow_projectile_velocities(
    yaw: f32,
    pitch: f32,
    multishot: bool,
) -> Vec<(Vec3, f32, f32)> {
    let offsets: &[f32] = if multishot { &[-10.0, 0.0, 10.0] } else { &[0.0] };
    offsets
        .iter()
        .map(|&dyaw| {
            let y = yaw + dyaw;
            (direction_velocity(y, pitch, 3.15), y, pitch)
        })
        .collect()
}

/// Vanilla Trident throw velocity (`speed = 2.5`).
#[inline]
pub fn trident_throw_velocity(yaw: f32, pitch: f32) -> Vec3 {
    direction_velocity(yaw, pitch, 2.5)
}

/// Vanilla Riptide Trident launch boost (`strength = 3.0 * ((1.0 + level) / 4.0)`).
#[inline]
pub fn riptide_boost_velocity(yaw: f32, pitch: f32, riptide_level: u8) -> Vec3 {
    let lvl = riptide_level.clamp(1, 3) as f64;
    let boost = 3.0 * ((1.0 + lvl) / 4.0);
    let mut v = direction_velocity(yaw, pitch, boost);
    v.y += 1.199999988079071 * 0.4;
    v
}

// ============================================================================
// Part 3: Fishing Manager & Exact 26.3 Fishing Loot Table
// ============================================================================

#[derive(Debug, Clone)]
pub struct FishingBobber {
    pub owner_eid: i32,
    pub bobber_eid: i32,
    pub pos: Vec3,
    pub lure_level: u8,
    pub luck_of_the_sea: u8,
    pub ticks_until_bite: u16,
    pub bite_window_ticks: u16,
    pub in_water: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub enum FishingReelResult {
    NotFishing,
    NoBite { bobber_eid: i32 },
    Caught {
        bobber_eid: i32,
        item: ItemStack,
        xp_reward: i32,
    },
}

#[derive(Debug, Default)]
pub struct FishingManager {
    active: HashMap<i32, FishingBobber>,
}

impl FishingManager {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn is_fishing(&self, owner_eid: i32) -> bool {
        self.active.contains_key(&owner_eid)
    }

    /// Cast a fishing bobber (`100..=600` base wait reduced by `lure_level * 100`, floored at 20 ticks).
    pub fn cast(
        &mut self,
        owner_eid: i32,
        bobber_eid: i32,
        pos: Vec3,
        lure_level: u8,
        luck_of_the_sea: u8,
        seed: u64,
    ) {
        let h = splitmix64(seed ^ (owner_eid as u32 as u64));
        let base_wait = 100 + (h % 501) as i32;
        let reduced = (base_wait - (lure_level as i32) * 100).max(20) as u16;
        self.active.insert(
            owner_eid,
            FishingBobber {
                owner_eid,
                bobber_eid,
                pos,
                lure_level,
                luck_of_the_sea,
                ticks_until_bite: reduced,
                bite_window_ticks: 0,
                in_water: false,
            },
        );
    }

    /// Tick all active bobbers, returning `(owner_eid, bobber_pos)` whenever a fish freshly bites.
    pub fn tick(&mut self, mut in_water_fn: impl FnMut(Vec3) -> bool) -> Vec<(i32, Vec3)> {
        let mut bites = Vec::new();
        for b in self.active.values_mut() {
            b.in_water = in_water_fn(b.pos);
            if !b.in_water {
                continue;
            }
            if b.bite_window_ticks > 0 {
                b.bite_window_ticks -= 1;
                if b.bite_window_ticks == 0 {
                    b.ticks_until_bite = 120_u16.saturating_sub((b.lure_level as u16) * 25).max(20);
                }
            } else if b.ticks_until_bite > 0 {
                b.ticks_until_bite -= 1;
                if b.ticks_until_bite == 0 {
                    b.bite_window_ticks = 40;
                    bites.push((b.owner_eid, b.pos));
                }
            }
        }
        bites
    }

    /// Reel in an owner's bobber; awards fishing loot + `1..=6` XP if within the bite window.
    pub fn reel_in(&mut self, owner_eid: i32, seed: u64) -> FishingReelResult {
        let Some(b) = self.active.remove(&owner_eid) else {
            return FishingReelResult::NotFishing;
        };
        if b.bite_window_ticks > 0 {
            let item = roll_fishing_loot(b.luck_of_the_sea, seed);
            let xp_reward = (1 + (splitmix64(seed) % 6)) as i32;
            FishingReelResult::Caught {
                bobber_eid: b.bobber_eid,
                item,
                xp_reward,
            }
        } else {
            FishingReelResult::NoBite {
                bobber_eid: b.bobber_eid,
            }
        }
    }

    /// Cancel active fishing on disconnect / held-slot change, returning the `bobber_eid` to despawn.
    pub fn cancel(&mut self, owner_eid: i32) -> Option<i32> {
        self.active.remove(&owner_eid).map(|b| b.bobber_eid)
    }
}

/// Exact vanilla 26.3 fishing loot table (`gameplay/fishing.json`: Fish 85-2L, Junk 10-2L, Treasure 5+2L).
pub fn roll_fishing_loot(luck_of_the_sea: u8, seed: u64) -> ItemStack {
    let l = luck_of_the_sea.min(5) as i32;
    let w_fish = (85 - 2 * l).max(1) as u64;
    let w_junk = (10 - 2 * l).max(0) as u64;
    let w_treasure = (5 + 2 * l).max(1) as u64;
    let total = w_fish + w_junk + w_treasure;

    let h = splitmix64(seed);
    let pick = h % total;
    let sub = splitmix64(h) as usize;

    let name = if pick < w_treasure {
        const TREASURE: [&str; 6] = [
            "minecraft:bow",
            "minecraft:enchanted_book",
            "minecraft:fishing_rod",
            "minecraft:name_tag",
            "minecraft:nautilus_shell",
            "minecraft:saddle",
        ];
        TREASURE[sub % TREASURE.len()]
    } else if pick < w_treasure + w_junk {
        const JUNK: [&str; 10] = [
            "minecraft:lily_pad",
            "minecraft:bowl",
            "minecraft:leather",
            "minecraft:leather_boots",
            "minecraft:rotten_flesh",
            "minecraft:stick",
            "minecraft:string",
            "minecraft:bone",
            "minecraft:ink_sac",
            "minecraft:tripwire_hook",
        ];
        JUNK[sub % JUNK.len()]
    } else {
        // Fish weighted 60 cod, 25 salmon, 2 tropical_fish, 13 pufferfish
        let fp = (sub % 100) as usize;
        if fp < 60 {
            "minecraft:cod"
        } else if fp < 85 {
            "minecraft:salmon"
        } else if fp < 87 {
            "minecraft:tropical_fish"
        } else {
            "minecraft:pufferfish"
        }
    };

    item_by_name(name)
        .map(|i| ItemStack::new(i.id, 1))
        .unwrap_or(ItemStack::EMPTY)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn target_selectors_handle_all_modes_and_filters() {
        let candidates = vec![
            SelectorCandidate {
                entity_id: 1,
                name: "Alice".into(),
                entity_type: "minecraft:player".into(),
                pos: Vec3::new(0.0, 64.0, 0.0),
                is_player: true,
                gamemode: Some(0),
                tags: vec!["vip".into()],
            },
            SelectorCandidate {
                entity_id: 2,
                name: "Bob".into(),
                entity_type: "minecraft:player".into(),
                pos: Vec3::new(5.0, 64.0, 0.0),
                is_player: true,
                gamemode: Some(1),
                tags: vec![],
            },
            SelectorCandidate {
                entity_id: 3,
                name: "Zombie".into(),
                entity_type: "minecraft:zombie".into(),
                pos: Vec3::new(8.0, 64.0, 0.0),
                is_player: false,
                gamemode: None,
                tags: vec![],
            },
            SelectorCandidate {
                entity_id: 4,
                name: "Zombie".into(),
                entity_type: "minecraft:zombie".into(),
                pos: Vec3::new(20.0, 64.0, 0.0),
                is_player: false,
                gamemode: None,
                tags: vec![],
            },
        ];
        let ctx = SelectorContext {
            sender_eid: Some(1),
            origin: Vec3::new(0.0, 64.0, 0.0),
            seed: 42,
        };

        let p = resolve_selector(&parse_target_selector("@p").unwrap(), &ctx, &candidates);
        assert_eq!(p.len(), 1);
        assert_eq!(p[0].name, "Alice");

        let s = resolve_selector(&parse_target_selector("@s").unwrap(), &ctx, &candidates);
        assert_eq!(s.len(), 1);
        assert_eq!(s[0].entity_id, 1);

        let a_surv = resolve_selector(
            &parse_target_selector("@a[gamemode=!creative,tag=vip]").unwrap(),
            &ctx,
            &candidates,
        );
        assert_eq!(a_surv.len(), 1);
        assert_eq!(a_surv[0].name, "Alice");

        let e_near = resolve_selector(
            &parse_target_selector("@e[type=zombie,distance=..10,sort=nearest]").unwrap(),
            &ctx,
            &candidates,
        );
        assert_eq!(e_near.len(), 1);
        assert_eq!(e_near[0].entity_id, 3);
    }

    #[test]
    fn shield_crossbow_trident_and_fishing() {
        // Player facing +Z (yaw = 0.0), attacker in front (+Z) with axe
        let res = evaluate_shield_block(
            Vec3::ZERO,
            0.0,
            true,
            0,
            Vec3::new(0.0, 0.0, 2.0),
            Some("minecraft:diamond_axe"),
            9.0,
        );
        assert!(res.blocked);
        assert!(res.shield_disabled);
        assert_eq!(res.shield_damage, 10);

        // Attacker behind (-Z) -> not blocked
        let behind = evaluate_shield_block(
            Vec3::ZERO,
            0.0,
            true,
            0,
            Vec3::new(0.0, 0.0, -2.0),
            Some("minecraft:diamond_sword"),
            6.0,
        );
        assert!(!behind.blocked);

        assert_eq!(crossbow_projectile_velocities(0.0, 0.0, true).len(), 3);
        assert!(trident_throw_velocity(0.0, 0.0).z > 2.4);
        assert!(riptide_boost_velocity(0.0, -30.0, 3).y > 0.4);

        let mut fm = FishingManager::new();
        fm.cast(1, 55, Vec3::new(0.0, 62.0, 0.0), 3, 3, 123);
        let mut bit = false;
        for _ in 0..400 {
            if !fm.tick(|_| true).is_empty() {
                bit = true;
                break;
            }
        }
        assert!(bit);
        match fm.reel_in(1, 999) {
            FishingReelResult::Caught {
                bobber_eid,
                item,
                xp_reward,
            } => {
                assert_eq!(bobber_eid, 55);
                assert!(!item.is_empty());
                assert!((1..=6).contains(&xp_reward));
            }
            other => panic!("Expected Caught, got {other:?}"),
        }
    }
}
