use mc_data::WORLD_VERSION;
use mc_data::items::item_by_name;
use mc_proto::{
    AdvancementDisplayInfo, AdvancementFrameType, AdvancementWireEntry,
    encode_play_update_advancements,
};
use serde_json::{Map, Value, json};
use std::collections::BTreeMap;
use std::fs;
use std::path::Path;
use std::time::{SystemTime, UNIX_EPOCH};
use uuid::Uuid;

/// Per-advancement progress record persisted in `world/advancements/<uuid>.json`.
#[derive(Debug, Clone, PartialEq, Eq, Default)]
pub struct AdvancementEntry {
    pub criteria: BTreeMap<String, String>,
    pub done: bool,
}

/// Built-in vanilla story advancement definitions: `(advancement_id, default_criterion, title)`.
pub const VANILLA_STORY_ADVANCEMENTS: &[(&str, &str, &str)] = &[
    ("minecraft:story/root", "crafting_table", "Minecraft"),
    ("minecraft:story/mine_stone", "get_stone", "Stone Age"),
    ("minecraft:story/upgrade_tools", "stone_pickaxe", "Getting an Upgrade"),
    ("minecraft:story/smelt_iron", "iron", "Acquire Hardware"),
    ("minecraft:story/iron_tools", "iron_pickaxe", "Isn't It Iron Pick"),
    ("minecraft:story/obtain_armor", "iron_chestplate", "Suit Up"),
    ("minecraft:story/lava_bucket", "lava_bucket", "Hot Stuff"),
    ("minecraft:story/form_obsidian", "obsidian", "Ice Bucket Challenge"),
    ("minecraft:story/mine_diamond", "diamond", "Diamonds!"),
    ("minecraft:story/shiny_gear", "diamond_chestplate", "Cover Me with Diamonds"),
    ("minecraft:story/enchant_item", "enchanted_item", "Enchanter"),
    ("minecraft:story/enter_the_nether", "entered_nether", "We Need to Go Deeper"),
    ("minecraft:story/enter_the_end", "entered_end", "The End?"),
];

/// Build the full Minecraft 26.3 `minecraft:story/*` wire advancement tree for `ClientboundUpdateAdvancementsPacket`.
pub fn story_advancement_wire_tree() -> Vec<AdvancementWireEntry> {
    let icon = |item_name: &str| -> i32 {
        item_by_name(item_name).map(|i| i.id as i32).unwrap_or(1)
    };
    let defs: &[(&str, Option<&str>, &str, &str, &str, &str, AdvancementFrameType, f32, f32, bool)] = &[
        ("minecraft:story/root", None, "crafting_table", "Minecraft", "The heart and story of the game", "minecraft:grass_block", AdvancementFrameType::Task, 0.0, 0.0, false),
        ("minecraft:story/mine_stone", Some("minecraft:story/root"), "get_stone", "Stone Age", "Mine Stone with your new Pickaxe", "minecraft:wooden_pickaxe", AdvancementFrameType::Task, 1.0, 0.0, true),
        ("minecraft:story/upgrade_tools", Some("minecraft:story/mine_stone"), "stone_pickaxe", "Getting an Upgrade", "Construct a better Pickaxe", "minecraft:stone_pickaxe", AdvancementFrameType::Task, 2.0, 0.0, true),
        ("minecraft:story/smelt_iron", Some("minecraft:story/upgrade_tools"), "iron", "Acquire Hardware", "Smelt an Iron Ingot", "minecraft:iron_ingot", AdvancementFrameType::Task, 3.0, 0.0, true),
        ("minecraft:story/obtain_armor", Some("minecraft:story/smelt_iron"), "iron_chestplate", "Suit Up", "Protect yourself with a piece of iron armor", "minecraft:iron_chestplate", AdvancementFrameType::Task, 4.0, -1.0, true),
        ("minecraft:story/iron_tools", Some("minecraft:story/smelt_iron"), "iron_pickaxe", "Isn't It Iron Pick", "Upgrade your Pickaxe", "minecraft:iron_pickaxe", AdvancementFrameType::Task, 4.0, 0.0, true),
        ("minecraft:story/lava_bucket", Some("minecraft:story/smelt_iron"), "lava_bucket", "Hot Stuff", "Fill a Bucket with lava", "minecraft:lava_bucket", AdvancementFrameType::Task, 4.0, 1.0, true),
        ("minecraft:story/mine_diamond", Some("minecraft:story/iron_tools"), "diamond", "Diamonds!", "Acquire diamonds", "minecraft:diamond", AdvancementFrameType::Task, 5.0, 0.0, true),
        ("minecraft:story/form_obsidian", Some("minecraft:story/lava_bucket"), "obsidian", "Ice Bucket Challenge", "Obtain a block of Obsidian", "minecraft:obsidian", AdvancementFrameType::Task, 5.0, 1.0, true),
        ("minecraft:story/shiny_gear", Some("minecraft:story/mine_diamond"), "diamond_chestplate", "Cover Me with Diamonds", "Diamond armor saves lives", "minecraft:diamond_chestplate", AdvancementFrameType::Task, 6.0, -1.0, true),
        ("minecraft:story/enchant_item", Some("minecraft:story/mine_diamond"), "enchanted_item", "Enchanter", "Enchant an item at an Enchanting Table", "minecraft:enchanted_book", AdvancementFrameType::Task, 6.0, 0.0, true),
        ("minecraft:story/enter_the_nether", Some("minecraft:story/form_obsidian"), "entered_nether", "We Need to Go Deeper", "Build, light and enter a Nether Portal", "minecraft:flint_and_steel", AdvancementFrameType::Task, 6.0, 1.0, true),
        ("minecraft:story/enter_the_end", Some("minecraft:story/enter_the_nether"), "entered_end", "The End?", "Locate and enter the End Portal", "minecraft:ender_eye", AdvancementFrameType::Goal, 7.0, 1.0, true),
    ];

    defs.iter()
        .map(
            |&(id, parent, crit, title, desc, icon_name, frame, x, y, show_toast)| {
                AdvancementWireEntry {
                    id: id.to_string(),
                    parent: parent.map(str::to_string),
                    display: Some(AdvancementDisplayInfo {
                        title: title.to_string(),
                        description: desc.to_string(),
                        icon_item_id: icon(icon_name),
                        frame,
                        background: if parent.is_none() {
                            Some("minecraft:gui/advancements/backgrounds/stone".to_string())
                        } else {
                            None
                        },
                        show_toast,
                        hidden: false,
                    }),
                    requirements: vec![vec![crit.to_string()]],
                    sends_telemetry: false,
                    x,
                    y,
                }
            },
        )
        .collect()
}

// ============================================================================
// Vanilla 5-Tab Datapack Loader + Reingold-Tilford `TreeNodePosition` Layout
// ============================================================================

struct TreeLayoutNode {
    adv_idx: usize,
    parent: Option<usize>,
    prev_sibling: Option<usize>,
    child_index: usize,
    children: Vec<usize>,
    ancestor: usize,
    thread: Option<usize>,
    x: i32,
    y: f32,
    mod_val: f32,
    change: f32,
    shift: f32,
}

fn next_or_thread(nodes: &[TreeLayoutNode], idx: usize) -> Option<usize> {
    nodes[idx]
        .thread
        .or_else(|| nodes[idx].children.last().copied())
}

fn prev_or_thread(nodes: &[TreeLayoutNode], idx: usize) -> Option<usize> {
    nodes[idx]
        .thread
        .or_else(|| nodes[idx].children.first().copied())
}

fn get_ancestor(
    nodes: &[TreeLayoutNode],
    node_idx: usize,
    other_idx: usize,
    default_ancestor: usize,
) -> usize {
    let cand = nodes[node_idx].ancestor;
    if let Some(p) = nodes[other_idx].parent {
        if nodes[p].children.contains(&cand) {
            return cand;
        }
    }
    default_ancestor
}

fn move_subtree(nodes: &mut [TreeLayoutNode], left_idx: usize, right_idx: usize, shift: f32) {
    let subtrees = (nodes[right_idx].child_index as isize - nodes[left_idx].child_index as isize) as f32;
    if subtrees != 0.0 {
        nodes[right_idx].change -= shift / subtrees;
        nodes[left_idx].change += shift / subtrees;
    }
    nodes[right_idx].shift += shift;
    nodes[right_idx].y += shift;
    nodes[right_idx].mod_val += shift;
}

fn execute_shifts(nodes: &mut [TreeLayoutNode], idx: usize) {
    let mut shift = 0.0f32;
    let mut change = 0.0f32;
    let children = nodes[idx].children.clone();
    for &c in children.iter().rev() {
        nodes[c].y += shift;
        nodes[c].mod_val += shift;
        change += nodes[c].change;
        shift += nodes[c].shift + change;
    }
}

fn apportion(nodes: &mut [TreeLayoutNode], idx: usize, mut default_ancestor: usize) -> usize {
    let Some(prev_sib) = nodes[idx].prev_sibling else {
        return default_ancestor;
    };
    let mut vir = idx;
    let mut vor = idx;
    let mut vil = prev_sib;
    let mut vol = nodes[nodes[idx].parent.unwrap()].children[0];
    let mut sir = nodes[idx].mod_val;
    let mut sor = nodes[idx].mod_val;
    let mut sil = nodes[vil].mod_val;
    let mut sol = nodes[vol].mod_val;

    while let (Some(n_vil), Some(p_vir)) = (next_or_thread(nodes, vil), prev_or_thread(nodes, vir)) {
        vil = n_vil;
        vir = p_vir;
        vol = prev_or_thread(nodes, vol).unwrap();
        vor = next_or_thread(nodes, vor).unwrap();
        nodes[vor].ancestor = idx;
        let shift = (nodes[vil].y + sil) - (nodes[vir].y + sir) + 1.0;
        if shift > 0.0 {
            let anc = get_ancestor(nodes, vil, idx, default_ancestor);
            move_subtree(nodes, anc, idx, shift);
            sir += shift;
            sor += shift;
        }
        sil += nodes[vil].mod_val;
        sir += nodes[vir].mod_val;
        sol += nodes[vol].mod_val;
        sor += nodes[vor].mod_val;
    }

    if next_or_thread(nodes, vil).is_some() && next_or_thread(nodes, vor).is_none() {
        nodes[vor].thread = next_or_thread(nodes, vil);
        nodes[vor].mod_val += sil - sor;
    } else {
        if prev_or_thread(nodes, vir).is_some() && prev_or_thread(nodes, vol).is_none() {
            nodes[vol].thread = prev_or_thread(nodes, vir);
            nodes[vol].mod_val += sir - sol;
        }
        default_ancestor = idx;
    }
    default_ancestor
}

fn first_walk(nodes: &mut [TreeLayoutNode], idx: usize) {
    let children = nodes[idx].children.clone();
    if children.is_empty() {
        if let Some(prev) = nodes[idx].prev_sibling {
            nodes[idx].y = nodes[prev].y + 1.0;
        } else {
            nodes[idx].y = 0.0;
        }
    } else {
        let mut default_ancestor = children[0];
        for &c in &children {
            first_walk(nodes, c);
            default_ancestor = apportion(nodes, c, default_ancestor);
        }
        execute_shifts(nodes, idx);
        let first_y = nodes[children[0]].y;
        let last_y = nodes[*children.last().unwrap()].y;
        let midpoint = (first_y + last_y) * 0.5;
        if let Some(prev) = nodes[idx].prev_sibling {
            nodes[idx].y = nodes[prev].y + 1.0;
            nodes[idx].mod_val = nodes[idx].y - midpoint;
        } else {
            nodes[idx].y = midpoint;
        }
    }
}

fn second_walk(nodes: &mut [TreeLayoutNode], idx: usize, mod_sum: f32, depth: i32, mut min: f32) -> f32 {
    nodes[idx].y += mod_sum;
    nodes[idx].x = depth;
    if nodes[idx].y < min {
        min = nodes[idx].y;
    }
    let next_mod = mod_sum + nodes[idx].mod_val;
    let children = nodes[idx].children.clone();
    for c in children {
        min = second_walk(nodes, c, next_mod, depth + 1, min);
    }
    min
}

fn third_walk(nodes: &mut [TreeLayoutNode], idx: usize, offset: f32) {
    nodes[idx].y += offset;
    let children = nodes[idx].children.clone();
    for c in children {
        third_walk(nodes, c, offset);
    }
}

fn build_layout_subtree(
    entries: &[AdvancementWireEntry],
    children_map: &BTreeMap<usize, Vec<usize>>,
    adv_idx: usize,
    parent_layout_idx: Option<usize>,
    prev_sibling: Option<usize>,
    child_index: usize,
    depth: i32,
    nodes: &mut Vec<TreeLayoutNode>,
) -> usize {
    let my_idx = nodes.len();
    nodes.push(TreeLayoutNode {
        adv_idx,
        parent: parent_layout_idx,
        prev_sibling,
        child_index,
        children: Vec::new(),
        ancestor: my_idx,
        thread: None,
        x: depth,
        y: -1.0,
        mod_val: 0.0,
        change: 0.0,
        shift: 0.0,
    });
    let mut prev_child: Option<usize> = None;
    let mut child_cnt = 0usize;
    if let Some(kids) = children_map.get(&adv_idx) {
        for &kid in kids {
            if entries[kid].display.is_some() {
                child_cnt += 1;
                let k_layout = build_layout_subtree(
                    entries,
                    children_map,
                    kid,
                    Some(my_idx),
                    prev_child,
                    child_cnt,
                    depth + 1,
                    nodes,
                );
                nodes[my_idx].children.push(k_layout);
                prev_child = Some(k_layout);
            }
        }
    }
    my_idx
}

fn parse_adv_component(val: &Value) -> String {
    if let Some(s) = val.as_str() {
        return s.to_string();
    }
    if let Some(key) = val.get("translate").and_then(|v| v.as_str()) {
        return format!("translate:{key}");
    }
    if let Some(txt) = val.get("text").and_then(|v| v.as_str()) {
        return txt.to_string();
    }
    String::new()
}

fn collect_advancement_jsons(base: &Path, cur: &Path, out: &mut Vec<(String, std::path::PathBuf)>) {
    let Ok(rd) = fs::read_dir(cur) else { return };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_advancement_jsons(base, &path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("json") {
            if let Ok(rel) = path.strip_prefix(base) {
                let mut key = rel.to_string_lossy().replace('\\', "/");
                if let Some(stripped) = key.strip_suffix(".json") {
                    key = stripped.to_string();
                }
                out.push((format!("minecraft:{key}"), path));
            }
        }
    }
}

/// Load and position all 5 vanilla advancement tabs (`story`, `nether`, `end`, `adventure`, `husbandry`)
/// from `data_dir`, falling back cleanly to `story_advancement_wire_tree()` if no datapack exists.
pub fn load_vanilla_advancement_trees(data_dir: &Path) -> Vec<AdvancementWireEntry> {
    let adv_root = data_dir.join("minecraft").join("advancement");
    let mut files = Vec::new();
    for tab in ["story", "nether", "end", "adventure", "husbandry"] {
        let dir = adv_root.join(tab);
        if dir.is_dir() {
            collect_advancement_jsons(&adv_root, &dir, &mut files);
        }
    }
    if files.is_empty() {
        return story_advancement_wire_tree();
    }
    files.sort_by(|a, b| a.0.cmp(&b.0));

    let mut entries = Vec::with_capacity(files.len());
    for (id, path) in files {
        let Ok(raw) = fs::read_to_string(&path) else { continue };
        let Ok(json) = serde_json::from_str::<Value>(&raw) else { continue };

        let parent = json.get("parent").and_then(|v| v.as_str()).map(str::to_string);
        let display = json.get("display").and_then(|d| {
            let icon_id = d
                .get("icon")
                .and_then(|i| i.get("id"))
                .and_then(|v| v.as_str())
                .and_then(item_by_name)
                .map(|it| it.id as i32)
                .unwrap_or(1);
            let frame = match d.get("frame").and_then(|v| v.as_str()) {
                Some("challenge") => AdvancementFrameType::Challenge,
                Some("goal") => AdvancementFrameType::Goal,
                _ => AdvancementFrameType::Task,
            };
            Some(AdvancementDisplayInfo {
                title: d.get("title").map(parse_adv_component).unwrap_or_default(),
                description: d
                    .get("description")
                    .map(parse_adv_component)
                    .unwrap_or_default(),
                icon_item_id: icon_id,
                frame,
                background: d
                    .get("background")
                    .and_then(|v| v.as_str())
                    .map(str::to_string),
                show_toast: d.get("show_toast").and_then(|v| v.as_bool()).unwrap_or(true),
                hidden: d.get("hidden").and_then(|v| v.as_bool()).unwrap_or(false),
            })
        });

        let mut requirements: Vec<Vec<String>> = Vec::new();
        if let Some(reqs) = json.get("requirements").and_then(|v| v.as_array()) {
            for grp in reqs {
                if let Some(arr) = grp.as_array() {
                    let g: Vec<String> = arr
                        .iter()
                        .filter_map(|x| x.as_str().map(str::to_string))
                        .collect();
                    if !g.is_empty() {
                        requirements.push(g);
                    }
                }
            }
        }
        if requirements.is_empty() {
            if let Some(crits) = json.get("criteria").and_then(|v| v.as_object()) {
                for ck in crits.keys() {
                    requirements.push(vec![ck.clone()]);
                }
            }
        }
        let sends_telemetry = json
            .get("sends_telemetry_event")
            .and_then(|v| v.as_bool())
            .unwrap_or(false);

        entries.push(AdvancementWireEntry {
            id,
            parent,
            display,
            requirements,
            sends_telemetry,
            x: 0.0,
            y: 0.0,
        });
    }

    // Topological sort (roots/parents before children) + TreeNodePosition layout
    let id_to_raw_idx: BTreeMap<String, usize> = entries
        .iter()
        .enumerate()
        .map(|(i, e)| (e.id.clone(), i))
        .collect();
    let mut children_map: BTreeMap<usize, Vec<usize>> = BTreeMap::new();
    let mut roots = Vec::new();
    for (i, e) in entries.iter().enumerate() {
        if let Some(ref pid) = e.parent {
            if let Some(&pidx) = id_to_raw_idx.get(pid) {
                children_map.entry(pidx).or_default().push(i);
                continue;
            }
        }
        roots.push(i);
    }

    for &root_idx in &roots {
        if entries[root_idx].display.is_some() {
            let mut layout_nodes = Vec::new();
            build_layout_subtree(
                &entries,
                &children_map,
                root_idx,
                None,
                None,
                1,
                0,
                &mut layout_nodes,
            );
            first_walk(&mut layout_nodes, 0);
            let root_y = layout_nodes[0].y;
            let min = second_walk(&mut layout_nodes, 0, 0.0, 0, root_y);
            if min < 0.0 {
                third_walk(&mut layout_nodes, 0, -min);
            }
            for ln in layout_nodes {
                entries[ln.adv_idx].x = ln.x as f32;
                entries[ln.adv_idx].y = ln.y;
            }
        }
    }

    entries
}

fn normalize_mc_id(raw: &str) -> String {
    if raw.contains(':') {
        raw.to_string()
    } else {
        format!("minecraft:{raw}")
    }
}

/// Format a Unix timestamp (seconds) into Minecraft's exact advancement timestamp format:
/// `yyyy-MM-dd HH:mm:ss +0000` (see `AdvancementProgress.OBTAINED_TIME_FORMAT`).
pub fn format_vanilla_timestamp(unix_secs: i64) -> String {
    let days = unix_secs.div_euclid(86_400);
    let secs_of_day = unix_secs.rem_euclid(86_400);
    let hour = secs_of_day / 3_600;
    let minute = (secs_of_day % 3_600) / 60;
    let second = secs_of_day % 60;

    // Howard Hinnant's civil-from-days algorithm (proleptic Gregorian calendar).
    let z = days + 719_468;
    let era = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let doe = (z - era * 146_097) as u64;
    let yoe = (doe - doe / 1_460 + doe / 36_524 - doe / 146_096) / 365;
    let y_base = yoe as i64 + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = y_base + if month <= 2 { 1 } else { 0 };

    format!("{year:04}-{month:02}-{day:02} {hour:02}:{minute:02}:{second:02} +0000")
}

fn now_vanilla_timestamp() -> String {
    let secs = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    format_vanilla_timestamp(secs)
}

/// Look up the display title of a built-in advancement ID (or return the ID if custom).
pub fn advancement_title(adv_id: &str) -> &'static str {
    for &(id, _, title) in VANILLA_STORY_ADVANCEMENTS {
        if id == adv_id {
            return title;
        }
    }
    "Advancement"
}

/// Look up the default criterion name for a built-in advancement ID.
pub fn default_criterion(adv_id: &str) -> &'static str {
    for &(id, criterion, _) in VANILLA_STORY_ADVANCEMENTS {
        if id == adv_id {
            return criterion;
        }
    }
    "granted"
}

/// Per-player advancement progress tracker persisting in exact vanilla
/// `world/advancements/<uuid>.json` format with `"DataVersion": 5023`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PlayerAdvancements {
    pub player_uuid: Uuid,
    entries: BTreeMap<String, AdvancementEntry>,
}

impl PlayerAdvancements {
    pub fn new(player_uuid: Uuid) -> Self {
        Self {
            player_uuid,
            entries: BTreeMap::new(),
        }
    }

    pub fn entries(&self) -> &BTreeMap<String, AdvancementEntry> {
        &self.entries
    }

    pub fn completed_count(&self) -> usize {
        self.entries.values().filter(|e| e.done).count()
    }

    /// Grant a criterion on `adv_id`. Returns `true` ONLY when this call completes
    /// the advancement for the first time.
    pub fn grant_criterion(&mut self, adv_id: &str, criterion: &str) -> bool {
        let id = normalize_mc_id(adv_id);
        let entry = self.entries.entry(id).or_default();
        let was_done = entry.done;
        entry
            .criteria
            .entry(criterion.to_string())
            .or_insert_with(now_vanilla_timestamp);
        entry.done = true;
        !was_done
    }

    /// Grant an advancement by ID using its built-in default criterion (or `"granted"`).
    /// Returns `true` on first completion.
    pub fn grant_advancement(&mut self, adv_id: &str) -> bool {
        let id = normalize_mc_id(adv_id);
        let criterion = default_criterion(&id);
        self.grant_criterion(&id, criterion)
    }

    /// Grant all built-in vanilla story advancements. Returns the number newly completed.
    pub fn grant_all(&mut self) -> usize {
        let mut newly_granted = 0usize;
        for &(id, criterion, _) in VANILLA_STORY_ADVANCEMENTS {
            if self.grant_criterion(id, criterion) {
                newly_granted += 1;
            }
        }
        newly_granted
    }

    /// Revoke an advancement completely. Returns `true` if it existed and was removed.
    pub fn revoke(&mut self, adv_id: &str) -> bool {
        let id = normalize_mc_id(adv_id);
        self.entries.remove(&id).is_some()
    }

    /// Revoke all advancements. Returns the number of entries removed.
    pub fn revoke_all(&mut self) -> usize {
        let n = self.entries.len();
        self.entries.clear();
        n
    }

    /// Check whether an advancement is marked `done`.
    pub fn has_done(&self, adv_id: &str) -> bool {
        let id = normalize_mc_id(adv_id);
        self.entries.get(&id).map(|e| e.done).unwrap_or(false)
    }

    /// Check and award classic vanilla item-acquisition advancements for `item_name`.
    /// Returns newly completed `(advancement_id, display_title)` pairs.
    pub fn check_item_obtained(&mut self, item_name: &str) -> Vec<(&'static str, &'static str)> {
        let norm = normalize_mc_id(item_name);
        let mut awarded = Vec::new();

        let triggers: &[(&str, &str, &str)] = match norm.as_str() {
            "minecraft:crafting_table" => {
                &[("minecraft:story/root", "crafting_table", "Minecraft")]
            }
            "minecraft:cobblestone"
            | "minecraft:cobbled_deepslate"
            | "minecraft:blackstone" => {
                &[("minecraft:story/mine_stone", "get_stone", "Stone Age")]
            }
            "minecraft:stone_pickaxe" => &[
                ("minecraft:story/upgrade_tools", "stone_pickaxe", "Getting an Upgrade"),
            ],
            "minecraft:iron_ingot" => {
                &[("minecraft:story/smelt_iron", "iron", "Acquire Hardware")]
            }
            "minecraft:iron_pickaxe" => {
                &[("minecraft:story/iron_tools", "iron_pickaxe", "Isn't It Iron Pick")]
            }
            "minecraft:iron_helmet" => {
                &[("minecraft:story/obtain_armor", "iron_helmet", "Suit Up")]
            }
            "minecraft:iron_chestplate" => {
                &[("minecraft:story/obtain_armor", "iron_chestplate", "Suit Up")]
            }
            "minecraft:iron_leggings" => {
                &[("minecraft:story/obtain_armor", "iron_leggings", "Suit Up")]
            }
            "minecraft:iron_boots" => {
                &[("minecraft:story/obtain_armor", "iron_boots", "Suit Up")]
            }
            "minecraft:lava_bucket" => {
                &[("minecraft:story/lava_bucket", "lava_bucket", "Hot Stuff")]
            }
            "minecraft:obsidian" => &[
                ("minecraft:story/form_obsidian", "obsidian", "Ice Bucket Challenge"),
            ],
            "minecraft:diamond" => {
                &[("minecraft:story/mine_diamond", "diamond", "Diamonds!")]
            }
            "minecraft:diamond_helmet" => &[
                ("minecraft:story/shiny_gear", "diamond_helmet", "Cover Me with Diamonds"),
            ],
            "minecraft:diamond_chestplate" => &[
                ("minecraft:story/shiny_gear", "diamond_chestplate", "Cover Me with Diamonds"),
            ],
            "minecraft:diamond_leggings" => &[
                ("minecraft:story/shiny_gear", "diamond_leggings", "Cover Me with Diamonds"),
            ],
            "minecraft:diamond_boots" => &[
                ("minecraft:story/shiny_gear", "diamond_boots", "Cover Me with Diamonds"),
            ],
            "minecraft:enchanted_book" => {
                &[("minecraft:story/enchant_item", "enchanted_item", "Enchanter")]
            }
            "minecraft:ancient_debris" => &[
                ("minecraft:nether/obtain_ancient_debris", "ancient_debris", "Hidden in the Depths"),
            ],
            "minecraft:netherite_helmet"
            | "minecraft:netherite_chestplate"
            | "minecraft:netherite_leggings"
            | "minecraft:netherite_boots" => &[
                ("minecraft:nether/netherite_armor", "netherite_armor", "Cover Me in Debris"),
            ],
            "minecraft:blaze_rod" => &[
                ("minecraft:nether/obtain_blaze_rod", "blaze_rod", "Into Fire"),
            ],
            "minecraft:wither_skeleton_skull" => &[
                ("minecraft:nether/get_wither_skull", "wither_skull", "Spooky Scary Skeleton"),
            ],
            "minecraft:nether_star" => &[
                ("minecraft:nether/summon_wither", "summoned", "Withering Heights"),
            ],
            "minecraft:elytra" => &[
                ("minecraft:end/elytra", "elytra", "Sky's the Limit"),
            ],
            "minecraft:dragon_egg" => &[
                ("minecraft:end/dragon_egg", "dragon_egg", "The Next Generation"),
            ],
            "minecraft:dragon_breath" => &[
                ("minecraft:end/dragon_breath", "dragon_breath", "You Need a Mint"),
            ],
            "minecraft:shulker_shell" => &[
                ("minecraft:end/levitate", "levitated", "Great View From Up Here"),
            ],
            "minecraft:hay_block" => &[
                ("minecraft:husbandry/plant_seed", "wheat", "A Seedy Place"),
            ],
            "minecraft:honey_bottle" => &[
                ("minecraft:husbandry/safely_harvest_honey", "safely_harvest_honey", "Bee Our Guest"),
            ],
            _ => &[],
        };

        for &(adv_id, criterion, title) in triggers {
            if self.grant_criterion(adv_id, criterion) {
                awarded.push((adv_id, title));
            }
        }
        awarded
    }

    /// Award `minecraft:story/enchant_item` when a player enchants an item.
    pub fn check_enchanted_item(&mut self) -> Option<(&'static str, &'static str)> {
        if self.grant_criterion("minecraft:story/enchant_item", "enchanted_item") {
            Some(("minecraft:story/enchant_item", "Enchanter"))
        } else {
            None
        }
    }

    /// Award entity-kill advancements (`adventure/root`, `adventure/kill_a_mob`, `end/kill_dragon`).
    pub fn check_entity_killed(&mut self, entity_type: &str) -> Vec<(&'static str, &'static str)> {
        let mut awarded = Vec::new();
        let norm = normalize_mc_id(entity_type);
        if self.grant_criterion("minecraft:adventure/root", "killed_something") {
            awarded.push(("minecraft:adventure/root", "Adventure"));
        }
        if self.grant_criterion("minecraft:adventure/kill_a_mob", "killed_a_mob") {
            awarded.push(("minecraft:adventure/kill_a_mob", "Monster Hunter"));
        }
        if norm == "minecraft:ender_dragon"
            && self.grant_criterion("minecraft:end/kill_dragon", "killed_dragon")
        {
            awarded.push(("minecraft:end/kill_dragon", "Free the End"));
        }
        awarded
    }

    /// Award husbandry breeding advancement (`husbandry/root`, `husbandry/breed_an_animal`).
    pub fn check_bred_animals(&mut self) -> Vec<(&'static str, &'static str)> {
        let mut awarded = Vec::new();
        if self.grant_criterion("minecraft:husbandry/root", "consumed_item") {
            awarded.push(("minecraft:husbandry/root", "Husbandry"));
        }
        if self.grant_criterion("minecraft:husbandry/breed_an_animal", "bred") {
            awarded.push(("minecraft:husbandry/breed_an_animal", "The Parrots and the Bats"));
        }
        awarded
    }

    /// Award husbandry taming advancement (`husbandry/tame_an_animal`).
    pub fn check_tamed_animal(&mut self) -> Vec<(&'static str, &'static str)> {
        let mut awarded = Vec::new();
        if self.grant_criterion("minecraft:husbandry/tame_an_animal", "tamed_animal") {
            awarded.push(("minecraft:husbandry/tame_an_animal", "Best Friends Forever"));
        }
        awarded
    }

    /// Award `adventure/sleep_in_bed`.
    pub fn check_slept_in_bed(&mut self) -> Vec<(&'static str, &'static str)> {
        let mut awarded = Vec::new();
        if self.grant_criterion("minecraft:adventure/sleep_in_bed", "slept_in_bed") {
            awarded.push(("minecraft:adventure/sleep_in_bed", "Sweet Dreams"));
        }
        awarded
    }

    /// Award `adventure/trade`.
    pub fn check_traded_villager(&mut self) -> Vec<(&'static str, &'static str)> {
        let mut awarded = Vec::new();
        if self.grant_criterion("minecraft:adventure/trade", "traded") {
            awarded.push(("minecraft:adventure/trade", "What a Deal!"));
        }
        awarded
    }

    /// Award `nether/brew_potion`.
    pub fn check_brewed_potion(&mut self) -> Vec<(&'static str, &'static str)> {
        let mut awarded = Vec::new();
        if self.grant_criterion("minecraft:nether/brew_potion", "potion") {
            awarded.push(("minecraft:nether/brew_potion", "Local Brewery"));
        }
        awarded
    }

    /// Award `adventure/totem_of_undying`.
    pub fn check_used_totem(&mut self) -> Vec<(&'static str, &'static str)> {
        let mut awarded = Vec::new();
        if self.grant_criterion("minecraft:adventure/totem_of_undying", "used_totem") {
            awarded.push(("minecraft:adventure/totem_of_undying", "Postmortal"));
        }
        awarded
    }

    /// Check and award vanilla dimension-entry advancements (`story/enter_the_nether`, `nether/root`,
    /// `story/enter_the_end`, `end/root`). Returns newly completed `(advancement_id, display_title)`.
    pub fn check_dimension_entered(&mut self, dim: &str) -> Vec<(&'static str, &'static str)> {
        let mut awarded = Vec::new();
        match dim.trim().to_ascii_lowercase().as_str() {
            "minecraft:the_nether" | "the_nether" | "nether" => {
                if self.grant_criterion("minecraft:story/enter_the_nether", "entered_nether") {
                    awarded.push(("minecraft:story/enter_the_nether", "We Need to Go Deeper"));
                }
                if self.grant_criterion("minecraft:nether/root", "entered_nether") {
                    awarded.push(("minecraft:nether/root", "Nether"));
                }
            }
            "minecraft:the_end" | "the_end" | "end" => {
                if self.grant_criterion("minecraft:story/enter_the_end", "entered_end") {
                    awarded.push(("minecraft:story/enter_the_end", "The End?"));
                }
                if self.grant_criterion("minecraft:end/root", "entered_end") {
                    awarded.push(("minecraft:end/root", "The End"));
                }
            }
            _ => {}
        }
        awarded
    }

    /// Serialize to exact vanilla Minecraft 26.3 JSON (`DataVersion: 5023`).
    pub fn to_json_value(&self) -> Value {
        let mut root = Map::new();
        for (adv_id, entry) in &self.entries {
            let mut criteria_map = Map::new();
            for (k, ts) in &entry.criteria {
                criteria_map.insert(k.clone(), Value::String(ts.clone()));
            }
            root.insert(
                adv_id.clone(),
                json!({
                    "criteria": criteria_map,
                    "done": entry.done,
                }),
            );
        }
        root.insert("DataVersion".to_string(), Value::from(WORLD_VERSION));
        Value::Object(root)
    }

    /// Parse from vanilla Minecraft JSON object.
    pub fn from_json_value(player_uuid: Uuid, value: &Value) -> Result<Self, String> {
        let Some(obj) = value.as_object() else {
            return Err("Advancements root JSON must be an object".into());
        };
        let mut out = Self::new(player_uuid);
        for (key, val) in obj {
            if key == "DataVersion" {
                continue;
            }
            let Some(entry_obj) = val.as_object() else {
                continue;
            };
            let mut criteria = BTreeMap::new();
            if let Some(cmap) = entry_obj.get("criteria").and_then(|v| v.as_object()) {
                for (ck, cv) in cmap {
                    if let Some(ts) = cv.as_str() {
                        criteria.insert(ck.clone(), ts.to_string());
                    }
                }
            }
            let done = entry_obj
                .get("done")
                .and_then(|v| v.as_bool())
                .unwrap_or(!criteria.is_empty());
            out.entries.insert(key.clone(), AdvancementEntry { criteria, done });
        }
        Ok(out)
    }

    /// Save atomically to `world_dir/advancements/<uuid>.json`.
    pub fn save(&self, world_dir: &Path) -> Result<(), String> {
        let dir = world_dir.join("advancements");
        fs::create_dir_all(&dir).map_err(|e| e.to_string())?;
        let path = dir.join(format!("{}.json", self.player_uuid));
        let tmp = dir.join(format!("{}.json.tmp", self.player_uuid));
        let payload =
            serde_json::to_string_pretty(&self.to_json_value()).map_err(|e| e.to_string())?;
        fs::write(&tmp, payload).map_err(|e| e.to_string())?;
        fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
        Ok(())
    }

    /// Load from `world_dir/advancements/<uuid>.json`, returning an empty store if missing.
    pub fn load(world_dir: &Path, player_uuid: Uuid) -> Self {
        let path = world_dir
            .join("advancements")
            .join(format!("{player_uuid}.json"));
        let Ok(raw) = fs::read_to_string(&path) else {
            return Self::new(player_uuid);
        };
        let Ok(val) = serde_json::from_str::<Value>(&raw) else {
            return Self::new(player_uuid);
        };
        Self::from_json_value(player_uuid, &val).unwrap_or_else(|_| Self::new(player_uuid))
    }

    /// Encode `ClientboundUpdateAdvancementsPacket` syncing the given trees (`reset = true` on join)
    /// and/or incremental advancement completion progress (`show_toasts = true` on unlock).
    pub fn encode_sync_packet_with_trees(
        &self,
        trees: &[AdvancementWireEntry],
        reset: bool,
        show_toasts: bool,
    ) -> Vec<u8> {
        let now_ms = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_millis() as i64)
            .unwrap_or(1_732_710_000_000);
        let added = if reset { trees } else { &[] };
        let mut owned_crits: Vec<(&str, Vec<(&str, Option<i64>)>)> = Vec::new();
        for (adv_id, entry) in &self.entries {
            let mut crits = Vec::new();
            for crit_name in entry.criteria.keys() {
                crits.push((crit_name.as_str(), Some(now_ms)));
            }
            if !crits.is_empty() {
                owned_crits.push((adv_id.as_str(), crits));
            }
        }
        let progress_refs: Vec<(&str, &[(&str, Option<i64>)])> = owned_crits
            .iter()
            .map(|(id, list)| (*id, list.as_slice()))
            .collect();
        encode_play_update_advancements(reset, added, &[], &progress_refs, show_toasts)
            .unwrap_or_default()
    }

    /// Encode `ClientboundUpdateAdvancementsPacket` syncing the embedded story tree (`reset = true`
    /// on join) and/or incremental advancement completion progress (`show_toasts = true` on unlock).
    pub fn encode_sync_packet(&self, reset: bool, show_toasts: bool) -> Vec<u8> {
        let tree = if reset {
            story_advancement_wire_tree()
        } else {
            Vec::new()
        };
        self.encode_sync_packet_with_trees(&tree, reset, show_toasts)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vanilla_timestamp_formatting() {
        assert_eq!(format_vanilla_timestamp(0), "1970-01-01 00:00:00 +0000");
        // 2024-02-29 12:34:56 UTC = 1709210096
        assert_eq!(
            format_vanilla_timestamp(1_709_210_096),
            "2024-02-29 12:34:56 +0000"
        );
    }

    #[test]
    fn grant_revoke_item_and_dimension_triggers() {
        let uuid = Uuid::new_v4();
        let mut adv = PlayerAdvancements::new(uuid);

        assert!(adv.grant_criterion("minecraft:story/root", "crafting_table"));
        // Second call returns false (already done)
        assert!(!adv.grant_criterion("minecraft:story/root", "crafting_table"));
        assert!(adv.has_done("story/root"));

        assert_eq!(
            adv.check_item_obtained("cobblestone"),
            vec![("minecraft:story/mine_stone", "Stone Age")]
        );
        // Repeat item does not re-award
        assert!(adv.check_item_obtained("minecraft:cobblestone").is_empty());

        assert_eq!(
            adv.check_item_obtained("minecraft:stone_pickaxe"),
            vec![("minecraft:story/upgrade_tools", "Getting an Upgrade")]
        );
        assert_eq!(
            adv.check_item_obtained("minecraft:iron_ingot"),
            vec![("minecraft:story/smelt_iron", "Acquire Hardware")]
        );
        assert_eq!(
            adv.check_item_obtained("minecraft:diamond"),
            vec![("minecraft:story/mine_diamond", "Diamonds!")]
        );
        assert_eq!(
            adv.check_item_obtained("minecraft:enchanted_book"),
            vec![("minecraft:story/enchant_item", "Enchanter")]
        );

        assert_eq!(
            adv.check_dimension_entered("minecraft:the_nether"),
            vec![
                ("minecraft:story/enter_the_nether", "We Need to Go Deeper"),
                ("minecraft:nether/root", "Nether"),
            ]
        );
        assert_eq!(
            adv.check_dimension_entered("the_end"),
            vec![
                ("minecraft:story/enter_the_end", "The End?"),
                ("minecraft:end/root", "The End"),
            ]
        );
        assert!(!adv.check_entity_killed("minecraft:ender_dragon").is_empty());
        assert!(!adv.check_bred_animals().is_empty());
        assert!(!adv.check_tamed_animal().is_empty());
        assert!(!adv.check_slept_in_bed().is_empty());
        assert!(!adv.check_traded_villager().is_empty());
        assert!(!adv.check_brewed_potion().is_empty());
        assert!(!adv.check_used_totem().is_empty());

        assert!(adv.revoke("minecraft:story/mine_diamond"));
        assert!(!adv.has_done("minecraft:story/mine_diamond"));
        assert!(!adv.revoke("minecraft:story/mine_diamond"));
    }

    #[test]
    fn save_and_load_exact_vanilla_json_format() {
        let tmp = std::env::temp_dir().join("siliconmc_advancements_test");
        let _ = fs::remove_dir_all(&tmp);

        let uuid = Uuid::new_v4();
        let mut adv = PlayerAdvancements::new(uuid);
        adv.check_item_obtained("minecraft:cobblestone");
        adv.check_dimension_entered("minecraft:the_nether");
        adv.save(&tmp).unwrap();

        let file_path = tmp.join("advancements").join(format!("{uuid}.json"));
        let raw = fs::read_to_string(&file_path).unwrap();
        let parsed: Value = serde_json::from_str(&raw).unwrap();
        assert_eq!(parsed["DataVersion"], json!(5023));
        assert_eq!(parsed["minecraft:story/mine_stone"]["done"], json!(true));
        assert!(
            parsed["minecraft:story/mine_stone"]["criteria"]["get_stone"]
                .as_str()
                .unwrap()
                .ends_with(" +0000")
        );

        let loaded = PlayerAdvancements::load(&tmp, uuid);
        assert_eq!(loaded, adv);
        assert!(loaded.has_done("minecraft:story/mine_stone"));
        assert!(loaded.has_done("minecraft:story/enter_the_nether"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn encodes_story_advancement_tree_and_progress_sync() {
        let mut adv = PlayerAdvancements::new(Uuid::new_v4());
        adv.check_item_obtained("minecraft:diamond");
        let full = adv.encode_sync_packet(true, false);
        assert!(!full.is_empty());
        let delta = adv.encode_sync_packet(false, true);
        assert!(!delta.is_empty());
        assert!(full.len() > delta.len());
    }

    #[test]
    fn loads_all_five_vanilla_advancement_tabs_and_lays_out_trees() {
        let data_dir = mc_oracle::OracleClient::repo_root()
            .join("src")
            .join("main")
            .join("resources")
            .join("data");
        let trees = load_vanilla_advancement_trees(&data_dir);
        assert!(trees.len() >= 110, "Expected all 5 vanilla tabs, got {}", trees.len());
        for tab_root in [
            "minecraft:story/root",
            "minecraft:nether/root",
            "minecraft:end/root",
            "minecraft:adventure/root",
            "minecraft:husbandry/root",
        ] {
            let root = trees.iter().find(|e| e.id == tab_root).expect("Missing tab root");
            assert_eq!(root.x, 0.0);
            assert!(root.y >= 0.0);
        }
        let pkt = PlayerAdvancements::new(Uuid::new_v4())
            .encode_sync_packet_with_trees(&trees, true, false);
        let (pt, _, reenc) =
            mc_oracle::with_oracle(|o| o.packet_roundtrip("play", "clientbound", &pkt)).unwrap();
        assert_eq!(pt, "minecraft:update_advancements");
        assert_eq!(reenc.len(), pkt.len());
    }
}
