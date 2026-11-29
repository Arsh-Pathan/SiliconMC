use serde::Deserialize;
use std::collections::BTreeMap;
use std::env;
use std::fs::{self, File};
use std::io::{BufWriter, Write};
use std::path::PathBuf;

#[derive(Deserialize)]
struct BlockEntry {
    states: Vec<BlockStateEntry>,
}

#[derive(Deserialize)]
struct BlockStateEntry {
    id: u32,
    #[serde(default)]
    default: bool,
    #[serde(default)]
    properties: BTreeMap<String, String>,
}

#[derive(Deserialize)]
struct RegistryEntry {
    protocol_id: i32,
}

#[derive(Deserialize)]
struct RegistryDump {
    entries: BTreeMap<String, RegistryEntry>,
}

#[derive(Deserialize)]
struct PacketEntry {
    protocol_id: i32,
}

fn to_const_ident(mc_id: &str) -> String {
    let name = mc_id.strip_prefix("minecraft:").unwrap_or(mc_id);
    name.chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() {
                c.to_ascii_uppercase()
            } else {
                '_'
            }
        })
        .collect()
}

fn main() {
    let manifest_dir = PathBuf::from(env::var("CARGO_MANIFEST_DIR").unwrap());
    let repo_root = manifest_dir
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .parent()
        .unwrap();
    let reports_dir = repo_root.join("generated").join("reports");

    let blocks_path = reports_dir.join("blocks.json");
    let registries_path = reports_dir.join("registries.json");
    let packets_path = reports_dir.join("packets.json");

    println!("cargo:rerun-if-changed={}", blocks_path.display());
    println!("cargo:rerun-if-changed={}", registries_path.display());
    println!("cargo:rerun-if-changed={}", packets_path.display());

    let out_dir = PathBuf::from(env::var("OUT_DIR").unwrap());
    let out_file = File::create(out_dir.join("generated_data.rs")).unwrap();
    let mut w = BufWriter::new(out_file);

    writeln!(w, "pub const VERSION_NAME: &str = \"26.3\";").unwrap();
    writeln!(w, "pub const PROTOCOL_VERSION: i32 = 777;").unwrap();
    writeln!(w, "pub const WORLD_VERSION: i32 = 5023;").unwrap();

    // 1. Parse blocks.json
    let blocks_str = fs::read_to_string(&blocks_path)
        .expect("Run `net.minecraft.data.Main --reports --output generated` first");
    let blocks: BTreeMap<String, BlockEntry> = serde_json::from_str(&blocks_str).unwrap();

    let mut max_state_id: u32 = 0;
    for entry in blocks.values() {
        for s in &entry.states {
            if s.id > max_state_id {
                max_state_id = s.id;
            }
        }
    }
    let total_states = (max_state_id + 1) as usize;
    let mut state_to_block = vec!["minecraft:air"; total_states];
    let mut default_states: Vec<(&str, u32)> = Vec::with_capacity(blocks.len());
    let mut key_to_state: Vec<(String, u32)> = Vec::with_capacity(total_states);

    let mut air_id = 0u32;
    let mut cave_air_id = 0u32;
    let mut void_air_id = 0u32;
    let mut stone_id = 1u32;
    let mut grass_block_id = 0u32;
    let mut dirt_id = 0u32;
    let mut bedrock_id = 0u32;
    let mut water_id = 0u32;
    let mut lava_id = 0u32;

    for (block_name, entry) in &blocks {
        let mut def_id = entry.states[0].id;
        for s in &entry.states {
            state_to_block[s.id as usize] = block_name.as_str();
            if s.default {
                def_id = s.id;
            }
            if !s.properties.is_empty() {
                let mut key = String::with_capacity(block_name.len() + 32);
                key.push_str(block_name);
                key.push('|');
                for (idx, (pk, pv)) in s.properties.iter().enumerate() {
                    if idx > 0 {
                        key.push(',');
                    }
                    key.push_str(pk);
                    key.push('=');
                    key.push_str(pv);
                }
                key_to_state.push((key, s.id));
            }
        }
        default_states.push((block_name.as_str(), def_id));
        match block_name.as_str() {
            "minecraft:air" => air_id = def_id,
            "minecraft:cave_air" => cave_air_id = def_id,
            "minecraft:void_air" => void_air_id = def_id,
            "minecraft:stone" => stone_id = def_id,
            "minecraft:grass_block" => grass_block_id = def_id,
            "minecraft:dirt" => dirt_id = def_id,
            "minecraft:bedrock" => bedrock_id = def_id,
            "minecraft:water" => water_id = def_id,
            "minecraft:lava" => lava_id = def_id,
            _ => {}
        }
    }

    default_states.sort_unstable_by(|a, b| a.0.cmp(b.0));
    key_to_state.sort_unstable_by(|a, b| a.0.cmp(&b.0));

    writeln!(w, "pub const TOTAL_BLOCK_STATES: usize = {total_states};").unwrap();
    writeln!(w, "pub const AIR_STATE_ID: u32 = {air_id};").unwrap();
    writeln!(w, "pub const CAVE_AIR_STATE_ID: u32 = {cave_air_id};").unwrap();
    writeln!(w, "pub const VOID_AIR_STATE_ID: u32 = {void_air_id};").unwrap();
    writeln!(w, "pub const STONE_STATE_ID: u32 = {stone_id};").unwrap();
    writeln!(w, "pub const GRASS_BLOCK_STATE_ID: u32 = {grass_block_id};").unwrap();
    writeln!(w, "pub const DIRT_STATE_ID: u32 = {dirt_id};").unwrap();
    writeln!(w, "pub const BEDROCK_STATE_ID: u32 = {bedrock_id};").unwrap();
    writeln!(w, "pub const WATER_STATE_ID: u32 = {water_id};").unwrap();
    writeln!(w, "pub const LAVA_STATE_ID: u32 = {lava_id};").unwrap();

    writeln!(w, "pub static BLOCK_DEFAULT_STATE: &[(&str, u32)] = &[").unwrap();
    for (name, id) in &default_states {
        writeln!(w, "    ({name:?}, {id}),").unwrap();
    }
    writeln!(w, "];").unwrap();

    writeln!(w, "pub static BLOCK_STATE_BY_KEY: &[(&str, u32)] = &[").unwrap();
    for (key, id) in &key_to_state {
        writeln!(w, "    ({key:?}, {id}),").unwrap();
    }
    writeln!(w, "];").unwrap();

    // Compact table mapping state id -> default block index (u16)
    let mut block_names_vec: Vec<&str> = default_states.iter().map(|(n, _)| *n).collect();
    block_names_vec.sort_unstable();
    writeln!(w, "pub static BLOCK_NAMES: &[&str] = &[").unwrap();
    for name in &block_names_vec {
        writeln!(w, "    {name:?},").unwrap();
    }
    writeln!(w, "];").unwrap();

    writeln!(w, "pub static STATE_TO_BLOCK_IDX: &[u16] = &[").unwrap();
    for bname in &state_to_block {
        let bidx = block_names_vec.binary_search(bname).unwrap();
        writeln!(w, "    {bidx},").unwrap();
    }
    writeln!(w, "];").unwrap();

    // 2. Parse packets.json
    let packets_str = fs::read_to_string(&packets_path).unwrap();
    let packets: BTreeMap<String, BTreeMap<String, BTreeMap<String, PacketEntry>>> =
        serde_json::from_str(&packets_str).unwrap();

    writeln!(w, "pub mod packet_ids {{").unwrap();
    for (phase, dirs) in &packets {
        writeln!(w, "    pub mod {phase} {{").unwrap();
        for (dir, entries) in dirs {
            writeln!(w, "        pub mod {dir} {{").unwrap();
            for (pkt_name, info) in entries {
                let ident = to_const_ident(pkt_name);
                writeln!(w, "            pub const {ident}: i32 = {};", info.protocol_id).unwrap();
            }
            writeln!(w, "        }}").unwrap();
        }
        writeln!(w, "    }}").unwrap();
    }
    writeln!(w, "}}").unwrap();

    // 3. Parse registries.json
    let registries_str = fs::read_to_string(&registries_path).unwrap();
    let registries: BTreeMap<String, RegistryDump> = serde_json::from_str(&registries_str).unwrap();

    let player_entity_id = registries
        .get("minecraft:entity_type")
        .and_then(|r| r.entries.get("minecraft:player"))
        .map(|e| e.protocol_id)
        .unwrap_or(0);
    writeln!(w, "pub const ENTITY_TYPE_PLAYER_ID: i32 = {player_entity_id};").unwrap();

    writeln!(w, "pub static STATIC_REGISTRIES: &[(&str, &[(&str, i32)])] = &[").unwrap();
    for (reg_name, dump) in &registries {
        writeln!(w, "    ({reg_name:?}, &[").unwrap();
        for (entry_name, info) in &dump.entries {
            writeln!(w, "        ({entry_name:?}, {}),", info.protocol_id).unwrap();
        }
        writeln!(w, "    ]),").unwrap();
    }
    writeln!(w, "];").unwrap();

    w.flush().unwrap();

    write_embedded_registries(repo_root, &out_dir);
    write_embedded_network_tags(repo_root, &out_dir);
}

fn collect_build_json_files(
    base: &std::path::Path,
    cur: &std::path::Path,
    out: &mut Vec<(String, PathBuf)>,
) {
    let Ok(rd) = fs::read_dir(cur) else { return };
    for entry in rd.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_build_json_files(base, &path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("json") {
            let rel = path.strip_prefix(base).unwrap();
            let mut key = rel.to_string_lossy().replace('\\', "/");
            if let Some(s) = key.strip_suffix(".json") {
                key = s.to_string();
            }
            out.push((key, path));
        }
    }
}

fn write_embedded_registries(repo_root: &std::path::Path, out_dir: &std::path::Path) {
    const REGS: &[(&str, &str)] = &[
        ("minecraft:worldgen/biome", "worldgen/biome"),
        ("minecraft:chat_type", "chat_type"),
        ("minecraft:trim_pattern", "trim_pattern"),
        ("minecraft:trim_material", "trim_material"),
        ("minecraft:wolf_variant", "wolf_variant"),
        ("minecraft:wolf_sound_variant", "wolf_sound_variant"),
        ("minecraft:pig_variant", "pig_variant"),
        ("minecraft:pig_sound_variant", "pig_sound_variant"),
        ("minecraft:frog_variant", "frog_variant"),
        ("minecraft:cat_variant", "cat_variant"),
        ("minecraft:cat_sound_variant", "cat_sound_variant"),
        ("minecraft:cow_sound_variant", "cow_sound_variant"),
        ("minecraft:cow_variant", "cow_variant"),
        ("minecraft:chicken_sound_variant", "chicken_sound_variant"),
        ("minecraft:chicken_variant", "chicken_variant"),
        ("minecraft:zombie_nautilus_variant", "zombie_nautilus_variant"),
        ("minecraft:painting_variant", "painting_variant"),
        ("minecraft:sulfur_cube_archetype", "sulfur_cube_archetype"),
        ("minecraft:dimension_type", "dimension_type"),
        ("minecraft:damage_type", "damage_type"),
        ("minecraft:banner_pattern", "banner_pattern"),
        ("minecraft:enchantment", "enchantment"),
        ("minecraft:jukebox_song", "jukebox_song"),
        ("minecraft:instrument", "instrument"),
        ("minecraft:test_environment", "test_environment"),
        ("minecraft:test_instance", "test_instance"),
        ("minecraft:dialog", "dialog"),
        ("minecraft:world_clock", "world_clock"),
        ("minecraft:timeline", "timeline"),
        ("minecraft:decorated_pot_pattern", "decorated_pot_pattern"),
        ("minecraft:block_transformer", "block_transformer"),
        ("minecraft:worldgen/block_state_provider", "worldgen/block_state_provider"),
    ];
    let mc_dir = repo_root.join("src").join("main").join("resources").join("data").join("minecraft");
    let mut regs_data: Vec<(&str, Vec<(String, String)>)> = Vec::new();
    if mc_dir.is_dir() {
        for &(reg_id, rel_dir) in REGS {
            let dir = mc_dir.join(rel_dir);
            if !dir.is_dir() {
                continue;
            }
            let mut files = Vec::new();
            collect_build_json_files(&dir, &dir, &mut files);
            files.sort();
            let mut entries = Vec::with_capacity(files.len());
            for (rel_name, full_path) in files {
                if let Ok(raw) = fs::read_to_string(&full_path) {
                    if let Ok(val) = serde_json::from_str::<serde_json::Value>(&raw) {
                        if let Ok(compact) = serde_json::to_string(&val) {
                            entries.push((format!("minecraft:{rel_name}"), compact));
                        }
                    }
                }
            }
            if !entries.is_empty() {
                regs_data.push((reg_id, entries));
            }
        }
    }
    let out_path = out_dir.join("embedded_registries.bin");
    let mut out = BufWriter::new(File::create(out_path).unwrap());
    out.write_all(&(regs_data.len() as u32).to_le_bytes()).unwrap();
    for (reg_id, entries) in regs_data {
        let rb = reg_id.as_bytes();
        out.write_all(&(rb.len() as u16).to_le_bytes()).unwrap();
        out.write_all(rb).unwrap();
        out.write_all(&(entries.len() as u32).to_le_bytes()).unwrap();
        for (eid, json_str) in entries {
            let eb = eid.as_bytes();
            let jb = json_str.as_bytes();
            out.write_all(&(eb.len() as u16).to_le_bytes()).unwrap();
            out.write_all(eb).unwrap();
            out.write_all(&(jb.len() as u32).to_le_bytes()).unwrap();
            out.write_all(jb).unwrap();
        }
    }
    out.flush().unwrap();
}

fn write_embedded_network_tags(repo_root: &std::path::Path, out_dir: &std::path::Path) {
    let tags_path = repo_root.join("rust").join("fixtures").join("vanilla_network_tags.bin");
    println!("cargo:rerun-if-changed={}", tags_path.display());
    let bytes = fs::read(&tags_path).unwrap_or_default();
    fs::write(out_dir.join("embedded_network_tags.bin"), bytes).unwrap();
}
