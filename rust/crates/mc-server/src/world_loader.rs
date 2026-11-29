use flate2::Compression;
use flate2::read::GzDecoder;
use flate2::write::GzEncoder;
use mc_data::block_behaviors::{
    KIND_BARREL, KIND_BEACON, KIND_BLAST_FURNACE, KIND_BREWING_STAND, KIND_CHEST, KIND_DISPENSER,
    KIND_DROPPER, KIND_FURNACE, KIND_HOPPER, KIND_JUKEBOX, KIND_SHULKER_BOX, KIND_SIGN, KIND_SMOKER,
    block_behavior,
};
use mc_data::recipes::{COOK_BLASTING, COOK_SMELTING, COOK_SMOKING};
use mc_data::{BlockStateId, LoadedDatapacks, WORLD_VERSION};
use mc_math::{BlockPos, ChunkPos};
use mc_nbt::{NbtCompound, NbtTag};
use mc_world::{
    BlockEntity, BlockEntityKind, BlockWorld, Chunk, DirtyLightSections, EntityRegionStore,
    FurnaceTickResult, LightEngine, OVERWORLD_MIN_SECTION_Y, OVERWORLD_SECTION_COUNT, RegionFile,
    best_neighbor_signal,
};
use mc_worldgen::{
    END_MIN_SECTION_Y, END_SECTION_COUNT, EndGenerator, NETHER_MIN_SECTION_Y, NETHER_SECTION_COUNT,
    NetherGenerator, OverworldGenerator,
};
use sha1::{Digest, Sha1};
use std::collections::HashMap;
use std::fs::File;
use std::io::{Read, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use tracing::{info, warn};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum DimensionId {
    #[default]
    Overworld,
    Nether,
    End,
}

impl DimensionId {
    pub fn name(self) -> &'static str {
        match self {
            Self::Overworld => "minecraft:overworld",
            Self::Nether => "minecraft:the_nether",
            Self::End => "minecraft:the_end",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s {
            "minecraft:overworld" | "overworld" => Some(Self::Overworld),
            "minecraft:the_nether" | "the_nether" | "nether" => Some(Self::Nether),
            "minecraft:the_end" | "the_end" | "end" => Some(Self::End),
            _ => None,
        }
    }

    pub fn sea_level(self) -> i32 {
        match self {
            Self::Overworld => 63,
            Self::Nether => 32,
            Self::End => 0,
        }
    }

    pub fn region_subdir(self) -> &'static str {
        match self {
            Self::Overworld => "region",
            Self::Nether => "DIM-1/region",
            Self::End => "DIM1/region",
        }
    }

    pub fn entities_subdir(self) -> &'static str {
        match self {
            Self::Overworld => "entities",
            Self::Nether => "DIM-1/entities",
            Self::End => "DIM1/entities",
        }
    }
}

/// Immutable snapshot of generators, datapacks, and region paths used by background chunk workers.
#[derive(Clone)]
pub struct ChunkWorkerContext {
    world_dir: PathBuf,
    region_dir: PathBuf,
    datapacks: Arc<LoadedDatapacks>,
    default_biome_id: u32,
    generator: Option<Arc<OverworldGenerator>>,
    nether_generator: Arc<NetherGenerator>,
    end_generator: Arc<EndGenerator>,
}

impl ChunkWorkerContext {
    pub fn load_or_generate(&self, dim: DimensionId, pos: ChunkPos) -> Chunk {
        if let Some(loaded) = load_chunk_from_mca_in(
            &self.world_dir,
            &self.region_dir,
            &self.datapacks,
            dim,
            pos,
        ) {
            return loaded;
        }
        match dim {
            DimensionId::Overworld => {
                if let Some(ref g) = self.generator {
                    g.generate_chunk(pos, &self.datapacks)
                } else {
                    Chunk::new_flat_overworld(pos, self.default_biome_id)
                }
            }
            DimensionId::Nether => self.nether_generator.generate_chunk(pos, &self.datapacks),
            DimensionId::End => self.end_generator.generate_chunk(pos, &self.datapacks),
        }
    }
}

/// Mutable multi-dimension chunk store (Overworld, Nether, The End) backed by Minecraft 26.3
/// Anvil `.mca` region files and live 26.3 terrain generators.
pub struct WorldStore {
    world_dir: PathBuf,
    region_dir: PathBuf,
    datapacks: Arc<LoadedDatapacks>,
    default_biome_id: u32,
    pub seed: i64,
    pub spawn_pos: BlockPos,
    pub hashed_seed: i64,
    pub game_time: i64,
    pub day_time: i64,
    pub raining: bool,
    pub rain_time: i32,
    pub thundering: bool,
    pub thunder_time: i32,
    pub difficulty: i32,
    pub gamerules: crate::gamerules::GameRuleStore,
    generator: Option<Arc<OverworldGenerator>>,
    nether_generator: Arc<NetherGenerator>,
    end_generator: Arc<EndGenerator>,
    chunks: HashMap<ChunkPos, Chunk>,
    nether_chunks: HashMap<ChunkPos, Chunk>,
    end_chunks: HashMap<ChunkPos, Chunk>,
}

impl WorldStore {
    pub fn open(
        world_dir: &Path,
        datapacks: Arc<LoadedDatapacks>,
        default_seed: i64,
        generator_type: &str,
    ) -> Self {
        let default_biome_id = datapacks.biome_id("minecraft:plains");
        let region_dir = world_dir.join("region");
        let mut spawn_pos = BlockPos::new(0, -60, 0);
        let mut seed = default_seed;
        let mut game_time = 0i64;
        let mut day_time = 6000i64;
        let mut raining = false;
        let mut rain_time = 24000i32;
        let mut thundering = false;
        let mut thunder_time = 24000i32;
        let mut difficulty = 2i32; // Normal
        let mut gamerules = crate::gamerules::GameRuleStore::new();
        let mut loaded_level_dat = false;

        let level_dat = world_dir.join("level.dat");
        if level_dat.is_file() {
            match Self::read_level_dat(&level_dat, &mut gamerules) {
                Ok((sp, s, gt, dt, r, rt, th, tht, diff)) => {
                    spawn_pos = sp;
                    seed = s;
                    game_time = gt;
                    day_time = dt;
                    raining = r;
                    rain_time = rt;
                    thundering = th;
                    thunder_time = tht;
                    difficulty = diff;
                    loaded_level_dat = true;
                    info!(
                        "Loaded level.dat from {}: seed={}, spawn=({}, {}, {})",
                        level_dat.display(),
                        seed,
                        spawn_pos.x,
                        spawn_pos.y,
                        spawn_pos.z
                    );
                }
                Err(e) => {
                    warn!(
                        "Could not parse {}: {e} — using configured seed",
                        level_dat.display()
                    );
                }
            }
        }

        let is_flat = generator_type.eq_ignore_ascii_case("flat")
            || generator_type.eq_ignore_ascii_case("minecraft:flat");
        let generator = if is_flat {
            None
        } else {
            let g = Arc::new(OverworldGenerator::new(seed));
            if !loaded_level_dat {
                let surf = g.sample_chunk_surface_level(0, 0, 0).round() as i32;
                spawn_pos = BlockPos::new(0, surf.max(64) + 2, 0);
            }
            Some(g)
        };

        let mut h = Sha1::new();
        h.update(seed.to_be_bytes());
        let dig = h.finalize();
        let hashed_seed = i64::from_be_bytes(dig[0..8].try_into().unwrap());

        Self {
            world_dir: world_dir.to_path_buf(),
            region_dir,
            datapacks,
            default_biome_id,
            seed,
            spawn_pos,
            hashed_seed,
            game_time,
            day_time,
            raining,
            rain_time,
            thundering,
            thunder_time,
            difficulty,
            gamerules,
            generator,
            nether_generator: Arc::new(NetherGenerator::new(seed)),
            end_generator: Arc::new(EndGenerator::new(seed)),
            chunks: HashMap::new(),
            nether_chunks: HashMap::new(),
            end_chunks: HashMap::new(),
        }
    }

    pub fn world_dir(&self) -> &Path {
        &self.world_dir
    }

    pub fn is_flat(&self) -> bool {
        self.generator.is_none()
    }

    fn read_level_dat(
        path: &Path,
        gamerules: &mut crate::gamerules::GameRuleStore,
    ) -> Result<(BlockPos, i64, i64, i64, bool, i32, bool, i32, i32), String> {
        let file = File::open(path).map_err(|e| e.to_string())?;
        let mut gz = GzDecoder::new(file);
        let mut raw = Vec::new();
        gz.read_to_end(&mut raw).map_err(|e| e.to_string())?;
        let (_, root) = mc_nbt::read_file_bytes(&raw).map_err(|e| e.to_string())?;
        let data = root
            .get_compound("Data")
            .ok_or("Missing Data compound in level.dat")?;
        let sx = data.get_int("SpawnX").unwrap_or(0);
        let sy = data.get_int("SpawnY").unwrap_or(80);
        let sz = data.get_int("SpawnZ").unwrap_or(0);
        let seed = data
            .get_compound("WorldGenSettings")
            .and_then(|w| w.get_long("seed"))
            .unwrap_or(0);
        let game_time = data.get_long("Time").unwrap_or(0);
        let day_time = data.get_long("DayTime").unwrap_or(6000);
        let raining = data.get_byte("raining").unwrap_or(0) != 0;
        let rain_time = data.get_int("rainTime").unwrap_or(24000);
        let thundering = data.get_byte("thundering").unwrap_or(0) != 0;
        let thunder_time = data.get_int("thunderTime").unwrap_or(24000);
        let difficulty = data.get_byte("Difficulty").map(|b| b as i32).unwrap_or(2);
        if let Some(gr) = data
            .get_compound("game_rules")
            .or_else(|| data.get_compound("GameRules"))
        {
            gamerules.load_from_nbt(gr);
        }
        Ok((
            BlockPos::new(sx, sy, sz),
            seed,
            game_time,
            day_time,
            raining,
            rain_time,
            thundering,
            thunder_time,
            difficulty,
        ))
    }

    /// Write exact Minecraft 26.3 gzipped NBT `level.dat`.
    pub fn write_level_dat(&self) -> Result<(), String> {
        std::fs::create_dir_all(&self.world_dir).map_err(|e| e.to_string())?;
        let path = self.world_dir.join("level.dat");
        let tmp = self.world_dir.join("level.dat.tmp");

        let mut wgs = NbtCompound::new();
        wgs.insert("seed", NbtTag::Long(self.seed));
        wgs.insert("generate_features", NbtTag::Byte(1));

        let mut version = NbtCompound::new();
        version.insert("Id", NbtTag::Int(WORLD_VERSION));
        version.insert("Name", NbtTag::String("26.3".into()));
        version.insert("Series", NbtTag::String("main".into()));
        version.insert("Snapshot", NbtTag::Byte(0));

        let mut data = NbtCompound::new();
        data.insert("DataVersion", NbtTag::Int(WORLD_VERSION));
        data.insert("version", NbtTag::Int(19133));
        data.insert("Version", NbtTag::Compound(version));
        data.insert(
            "LevelName",
            NbtTag::String(
                self.world_dir
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("world")
                    .to_string(),
            ),
        );
        data.insert("Time", NbtTag::Long(self.game_time));
        data.insert("DayTime", NbtTag::Long(self.day_time));
        data.insert("SpawnX", NbtTag::Int(self.spawn_pos.x));
        data.insert("SpawnY", NbtTag::Int(self.spawn_pos.y));
        data.insert("SpawnZ", NbtTag::Int(self.spawn_pos.z));
        data.insert("raining", NbtTag::Byte(if self.raining { 1 } else { 0 }));
        data.insert("rainTime", NbtTag::Int(self.rain_time));
        data.insert(
            "thundering",
            NbtTag::Byte(if self.thundering { 1 } else { 0 }),
        );
        data.insert("thunderTime", NbtTag::Int(self.thunder_time));
        data.insert("Difficulty", NbtTag::Byte(self.difficulty as i8));
        data.insert("game_rules", NbtTag::Compound(self.gamerules.save_to_nbt()));
        data.insert("WorldGenSettings", NbtTag::Compound(wgs));

        let mut root = NbtCompound::new();
        root.insert("Data", NbtTag::Compound(data));

        let raw = mc_nbt::write_file_bytes("", &root).map_err(|e| e.to_string())?;
        {
            let file = File::create(&tmp).map_err(|e| e.to_string())?;
            let mut gz = GzEncoder::new(file, Compression::default());
            gz.write_all(&raw).map_err(|e| e.to_string())?;
            gz.finish().map_err(|e| e.to_string())?;
        }
        std::fs::rename(&tmp, &path).map_err(|e| e.to_string())?;
        Ok(())
    }

    pub fn biome_name_at(&self, x: i32, y: i32, z: i32) -> &'static str {
        self.biome_name_in(DimensionId::Overworld, x, y, z)
    }

    pub fn biome_name_in(&self, dim: DimensionId, x: i32, y: i32, z: i32) -> &'static str {
        match dim {
            DimensionId::Overworld => {
                if let Some(ref g) = self.generator {
                    g.sample_biome_name(x, y, z)
                } else {
                    "minecraft:plains"
                }
            }
            DimensionId::Nether => self.nether_generator.sample_biome_name(x, z),
            DimensionId::End => self.end_generator.sample_biome_name(x, z),
        }
    }

    pub fn get_or_load_chunk(&mut self, pos: ChunkPos) -> &Chunk {
        self.get_or_load_chunk_in(DimensionId::Overworld, pos)
    }

    pub fn get_or_load_chunk_in(&mut self, dim: DimensionId, pos: ChunkPos) -> &Chunk {
        match dim {
            DimensionId::Overworld => {
                if !self.chunks.contains_key(&pos) {
                    let loaded = self
                        .try_load_from_mca_in(dim, pos)
                        .unwrap_or_else(|| {
                            if let Some(ref g) = self.generator {
                                g.generate_chunk(pos, &self.datapacks)
                            } else {
                                Chunk::new_flat_overworld(pos, self.default_biome_id)
                            }
                        });
                    self.chunks.insert(pos, loaded);
                }
                self.chunks.get(&pos).unwrap()
            }
            DimensionId::Nether => {
                if !self.nether_chunks.contains_key(&pos) {
                    let loaded = self
                        .try_load_from_mca_in(dim, pos)
                        .unwrap_or_else(|| self.nether_generator.generate_chunk(pos, &self.datapacks));
                    self.nether_chunks.insert(pos, loaded);
                }
                self.nether_chunks.get(&pos).unwrap()
            }
            DimensionId::End => {
                if !self.end_chunks.contains_key(&pos) {
                    let loaded = self
                        .try_load_from_mca_in(dim, pos)
                        .unwrap_or_else(|| self.end_generator.generate_chunk(pos, &self.datapacks));
                    self.end_chunks.insert(pos, loaded);
                }
                self.end_chunks.get(&pos).unwrap()
            }
        }
    }

    pub fn worker_context(&self) -> ChunkWorkerContext {
        ChunkWorkerContext {
            world_dir: self.world_dir.clone(),
            region_dir: self.region_dir.clone(),
            datapacks: Arc::clone(&self.datapacks),
            default_biome_id: self.default_biome_id,
            generator: self.generator.clone(),
            nether_generator: Arc::clone(&self.nether_generator),
            end_generator: Arc::clone(&self.end_generator),
        }
    }

    pub fn has_chunk_in(&self, dim: DimensionId, pos: ChunkPos) -> bool {
        match dim {
            DimensionId::Overworld => self.chunks.contains_key(&pos),
            DimensionId::Nether => self.nether_chunks.contains_key(&pos),
            DimensionId::End => self.end_chunks.contains_key(&pos),
        }
    }

    pub fn get_chunk_in(&self, dim: DimensionId, pos: ChunkPos) -> Option<&Chunk> {
        match dim {
            DimensionId::Overworld => self.chunks.get(&pos),
            DimensionId::Nether => self.nether_chunks.get(&pos),
            DimensionId::End => self.end_chunks.get(&pos),
        }
    }

    pub fn insert_chunk_if_absent_in(&mut self, dim: DimensionId, pos: ChunkPos, chunk: Chunk) {
        let map = match dim {
            DimensionId::Overworld => &mut self.chunks,
            DimensionId::Nether => &mut self.nether_chunks,
            DimensionId::End => &mut self.end_chunks,
        };
        map.entry(pos).or_insert(chunk);
    }

    pub fn get_chunk(&self, pos: ChunkPos) -> Option<&Chunk> {
        self.chunks.get(&pos)
    }

    pub fn get_block(&mut self, pos: BlockPos) -> BlockStateId {
        let cp = pos.chunk_pos();
        let chunk = self.get_or_load_chunk(cp);
        chunk.get_block((pos.x & 15) as usize, pos.y, (pos.z & 15) as usize)
    }

    pub fn get_block_in(&mut self, dim: DimensionId, pos: BlockPos) -> BlockStateId {
        let cp = pos.chunk_pos();
        let chunk = self.get_or_load_chunk_in(dim, cp);
        chunk.get_block((pos.x & 15) as usize, pos.y, (pos.z & 15) as usize)
    }

    pub fn set_block_in(
        &mut self,
        dim: DimensionId,
        pos: BlockPos,
        state: BlockStateId,
    ) -> Option<BlockStateId> {
        let cp = pos.chunk_pos();
        let _ = self.get_or_load_chunk_in(dim, cp);
        let map = match dim {
            DimensionId::Overworld => &mut self.chunks,
            DimensionId::Nether => &mut self.nether_chunks,
            DimensionId::End => &mut self.end_chunks,
        };
        let chunk = map.get_mut(&cp)?;
        let old = chunk.set_block((pos.x & 15) as usize, pos.y, (pos.z & 15) as usize, state)?;
        if old.block_name() != state.block_name() {
            chunk.block_entities.remove(&pos);
            if let Some(be) = Self::default_block_entity(pos, state) {
                chunk.block_entities.insert(pos, be);
            }
        }
        Some(old)
    }

    pub fn as_dim_world(&mut self, dim: DimensionId) -> DimBlockWorld<'_> {
        DimBlockWorld { store: self, dim }
    }

    pub fn relight_block(&mut self, pos: BlockPos) -> DirtyLightSections {
        self.relight_block_in(DimensionId::Overworld, pos)
    }

    pub fn relight_block_in(&mut self, dim: DimensionId, pos: BlockPos) -> DirtyLightSections {
        let cp = pos.chunk_pos();
        let _ = self.get_or_load_chunk_in(dim, cp);
        let map = match dim {
            DimensionId::Overworld => &mut self.chunks,
            DimensionId::Nether => &mut self.nether_chunks,
            DimensionId::End => &mut self.end_chunks,
        };
        LightEngine::update_at(map, pos)
    }

    pub fn set_block_and_relight(
        &mut self,
        pos: BlockPos,
        state: BlockStateId,
    ) -> Option<(BlockStateId, DirtyLightSections)> {
        self.set_block_and_relight_in(DimensionId::Overworld, pos, state)
    }

    pub fn set_block_and_relight_in(
        &mut self,
        dim: DimensionId,
        pos: BlockPos,
        state: BlockStateId,
    ) -> Option<(BlockStateId, DirtyLightSections)> {
        let cp = pos.chunk_pos();
        let _ = self.get_or_load_chunk_in(dim, cp);
        let map = match dim {
            DimensionId::Overworld => &mut self.chunks,
            DimensionId::Nether => &mut self.nether_chunks,
            DimensionId::End => &mut self.end_chunks,
        };
        let chunk = map.get_mut(&cp)?;
        let old = chunk.set_block((pos.x & 15) as usize, pos.y, (pos.z & 15) as usize, state)?;
        if old.block_name() != state.block_name() {
            chunk.block_entities.remove(&pos);
            if let Some(be) = Self::default_block_entity(pos, state) {
                chunk.block_entities.insert(pos, be);
            }
        }
        let dirty_light = if old != state {
            LightEngine::update_at(map, pos)
        } else {
            DirtyLightSections::default()
        };
        Some((old, dirty_light))
    }

    fn default_block_entity(pos: BlockPos, state: BlockStateId) -> Option<BlockEntity> {
        match block_behavior(state.0).kind {
            KIND_CHEST => Some(BlockEntity::new_chest(pos)),
            KIND_BARREL => Some(BlockEntity::new_barrel(pos)),
            KIND_FURNACE => Some(BlockEntity::new_furnace(pos, COOK_SMELTING)),
            KIND_BLAST_FURNACE => Some(BlockEntity::new_furnace(pos, COOK_BLASTING)),
            KIND_SMOKER => Some(BlockEntity::new_furnace(pos, COOK_SMOKING)),
            KIND_HOPPER => Some(BlockEntity::new_hopper(pos)),
            KIND_BREWING_STAND => Some(BlockEntity::new_brewing_stand(pos)),
            KIND_DISPENSER => Some(BlockEntity::new_dispenser(pos, false)),
            KIND_DROPPER => Some(BlockEntity::new_dispenser(pos, true)),
            KIND_SIGN => Some(BlockEntity::new_sign(pos)),
            KIND_BEACON => Some(BlockEntity::new_beacon(pos)),
            KIND_SHULKER_BOX => Some(BlockEntity::new_shulker_box(pos)),
            KIND_JUKEBOX => Some(BlockEntity::new_jukebox(pos)),
            _ => None,
        }
    }

    pub fn ensure_block_entity(&mut self, pos: BlockPos) -> Option<&mut BlockEntity> {
        self.ensure_block_entity_in(DimensionId::Overworld, pos)
    }

    pub fn ensure_block_entity_in(
        &mut self,
        dim: DimensionId,
        pos: BlockPos,
    ) -> Option<&mut BlockEntity> {
        let state = self.get_block_in(dim, pos);
        let cp = pos.chunk_pos();
        let map = match dim {
            DimensionId::Overworld => &mut self.chunks,
            DimensionId::Nether => &mut self.nether_chunks,
            DimensionId::End => &mut self.end_chunks,
        };
        let chunk = map.get_mut(&cp)?;
        if !chunk.block_entities.contains_key(&pos) {
            if let Some(be) = Self::default_block_entity(pos, state) {
                chunk.block_entities.insert(pos, be);
                chunk.dirty = true;
            }
        }
        chunk.block_entities.get_mut(&pos)
    }

    pub fn get_block_entity(&self, pos: BlockPos) -> Option<&BlockEntity> {
        self.get_block_entity_in(DimensionId::Overworld, pos)
    }

    pub fn get_block_entity_in(&self, dim: DimensionId, pos: BlockPos) -> Option<&BlockEntity> {
        let map = match dim {
            DimensionId::Overworld => &self.chunks,
            DimensionId::Nether => &self.nether_chunks,
            DimensionId::End => &self.end_chunks,
        };
        map.get(&pos.chunk_pos())?.block_entities.get(&pos)
    }

    pub fn get_block_entity_mut(&mut self, pos: BlockPos) -> Option<&mut BlockEntity> {
        self.get_block_entity_mut_in(DimensionId::Overworld, pos)
    }

    pub fn get_block_entity_mut_in(
        &mut self,
        dim: DimensionId,
        pos: BlockPos,
    ) -> Option<&mut BlockEntity> {
        let cp = pos.chunk_pos();
        let map = match dim {
            DimensionId::Overworld => &mut self.chunks,
            DimensionId::Nether => &mut self.nether_chunks,
            DimensionId::End => &mut self.end_chunks,
        };
        let chunk = map.get_mut(&cp)?;
        chunk.dirty = true;
        chunk.block_entities.get_mut(&pos)
    }

    pub fn take_block_entity(&mut self, pos: BlockPos) -> Option<BlockEntity> {
        self.take_block_entity_in(DimensionId::Overworld, pos)
    }

    pub fn take_block_entity_in(
        &mut self,
        dim: DimensionId,
        pos: BlockPos,
    ) -> Option<BlockEntity> {
        let cp = pos.chunk_pos();
        let map = match dim {
            DimensionId::Overworld => &mut self.chunks,
            DimensionId::Nether => &mut self.nether_chunks,
            DimensionId::End => &mut self.end_chunks,
        };
        let chunk = map.get_mut(&cp)?;
        let removed = chunk.block_entities.remove(&pos);
        if removed.is_some() {
            chunk.dirty = true;
        }
        removed
    }

    pub fn insert_block_entity(&mut self, be: BlockEntity) {
        let cp = be.pos.chunk_pos();
        let _ = self.get_or_load_chunk(cp);
        if let Some(chunk) = self.chunks.get_mut(&cp) {
            chunk.block_entities.insert(be.pos, be);
            chunk.dirty = true;
        }
    }

    /// Tick all loaded furnace block entities across Overworld, Nether, and End for 1 server tick.
    pub fn tick_furnaces_all_dims(
        &mut self,
    ) -> Vec<(DimensionId, BlockPos, FurnaceTickResult, [i16; 4])> {
        let mut updates = Vec::new();
        for (dim, map) in [
            (DimensionId::Overworld, &mut self.chunks),
            (DimensionId::Nether, &mut self.nether_chunks),
            (DimensionId::End, &mut self.end_chunks),
        ] {
            for chunk in map.values_mut() {
                let mut chunk_dirty = false;
                for (&pos, be) in chunk.block_entities.iter_mut() {
                    if matches!(be.kind, BlockEntityKind::Furnace { .. }) {
                        let res = be.tick_furnace();
                        if res.changed {
                            chunk_dirty = true;
                            let data = match &be.kind {
                                BlockEntityKind::Furnace {
                                    lit_time,
                                    lit_duration,
                                    cook_progress,
                                    cook_total,
                                    ..
                                } => [*lit_time, *lit_duration, *cook_progress, *cook_total],
                                _ => [0; 4],
                            };
                            updates.push((dim, pos, res, data));
                        }
                    }
                }
                if chunk_dirty {
                    chunk.dirty = true;
                }
            }
        }
        updates
    }

    /// Tick all loaded Overworld furnace block entities for 1 server tick.
    pub fn tick_furnaces(&mut self) -> Vec<(BlockPos, FurnaceTickResult, [i16; 4])> {
        self.tick_furnaces_all_dims()
            .into_iter()
            .filter_map(|(dim, pos, res, data)| {
                if dim == DimensionId::Overworld {
                    Some((pos, res, data))
                } else {
                    None
                }
            })
            .collect()
    }

    /// Tick all loaded Brewing Stand block entities across Overworld, Nether, and End for 1 server tick.
    pub fn tick_brewing_stands_all_dims(&mut self) -> Vec<(DimensionId, BlockPos, i16, u8, bool)> {
        let mut updates = Vec::new();
        for (dim, map) in [
            (DimensionId::Overworld, &mut self.chunks),
            (DimensionId::Nether, &mut self.nether_chunks),
            (DimensionId::End, &mut self.end_chunks),
        ] {
            for chunk in map.values_mut() {
                let mut chunk_dirty = false;
                for (&pos, be) in chunk.block_entities.iter_mut() {
                    if let BlockEntityKind::BrewingStand { state } = &mut be.kind {
                        let prev_slots = state.slots.clone();
                        if state.tick_brewing() {
                            chunk_dirty = true;
                            let slots_changed = state.slots != prev_slots;
                            updates.push((dim, pos, state.brew_time, state.fuel, slots_changed));
                        }
                    }
                }
                if chunk_dirty {
                    chunk.dirty = true;
                }
            }
        }
        updates
    }

    /// Tick all loaded Overworld Brewing Stand block entities for 1 server tick.
    pub fn tick_brewing_stands(&mut self) -> Vec<(BlockPos, i16, u8, bool)> {
        self.tick_brewing_stands_all_dims()
            .into_iter()
            .filter_map(|(dim, pos, bt, fuel, sc)| {
                if dim == DimensionId::Overworld {
                    Some((pos, bt, fuel, sc))
                } else {
                    None
                }
            })
            .collect()
    }

    /// Tick loaded Jukeboxes (record playback counters) and Beacons (recompute pyramid level
    /// every 80 ticks when clear sky exists). Returns `(dim, pos, level, primary, secondary)`
    /// for each active beacon that pulsed this tick.
    pub fn tick_jukeboxes_and_beacons(&mut self) -> Vec<(DimensionId, BlockPos, i32, Option<String>, Option<String>)> {
        let pulse_beacons = self.game_time % 80 == 0;
        let mut active_beacons = Vec::new();
        let mut candidate_beacons = Vec::new();

        for (dim, chunks_map) in [
            (DimensionId::Overworld, &mut self.chunks),
            (DimensionId::Nether, &mut self.nether_chunks),
            (DimensionId::End, &mut self.end_chunks),
        ] {
            for chunk in chunks_map.values_mut() {
                let mut chunk_dirty = false;
                for (&pos, be) in chunk.block_entities.iter_mut() {
                    match &mut be.kind {
                        BlockEntityKind::Jukebox { state } => {
                            if state.tick() {
                                chunk_dirty = true;
                            }
                        }
                        BlockEntityKind::Beacon { state } if pulse_beacons => {
                            candidate_beacons.push((dim, pos, state.primary_effect.clone(), state.secondary_effect.clone()));
                        }
                        _ => {}
                    }
                }
                if chunk_dirty {
                    chunk.dirty = true;
                }
            }
        }

        for (dim, pos, _, _) in candidate_beacons {
            let max_y = match dim {
                DimensionId::Overworld => 319,
                DimensionId::Nether => 127,
                DimensionId::End => 255,
            };
            let (level, clear_sky) = {
                let mut dw = self.as_dim_world(dim);
                let lvl = mc_world::compute_beacon_level(&mut dw, pos);
                let sky = if lvl > 0 {
                    mc_world::beacon_has_clear_sky(&mut dw, pos, max_y)
                } else {
                    false
                };
                (lvl, sky)
            };
            let effective_level = if clear_sky { level } else { 0 };
            let map = match dim {
                DimensionId::Overworld => &mut self.chunks,
                DimensionId::Nether => &mut self.nether_chunks,
                DimensionId::End => &mut self.end_chunks,
            };
            if let Some(chunk) = map.get_mut(&pos.chunk_pos())
                && let Some(be) = chunk.block_entities.get_mut(&pos)
                && let BlockEntityKind::Beacon { state } = &mut be.kind
            {
                if state.levels != effective_level {
                    state.levels = effective_level;
                    chunk.dirty = true;
                }
                if state.levels > 0 {
                    active_beacons.push((
                        dim,
                        pos,
                        state.levels as i32,
                        state.primary_effect.clone(),
                        state.secondary_effect.clone(),
                    ));
                }
            }
        }

        active_beacons
    }

    /// Return the per-dimension Entity `.mca` region store (`<dim_dir>/entities/r.<rx>.<rz>.mca`).
    pub fn entity_store(&self, dim: DimensionId) -> EntityRegionStore {
        EntityRegionStore::new(self.world_dir.join(dim.entities_subdir()))
    }

    /// Save a chunk if dirty and remove it from memory. Returns `Ok(true)` if it was loaded.
    pub fn unload_chunk(&mut self, dim: DimensionId, pos: ChunkPos) -> Result<bool, String> {
        let (rdir, map) = match dim {
            DimensionId::Overworld => (self.region_dir.clone(), &mut self.chunks),
            DimensionId::Nether => (
                self.world_dir.join(DimensionId::Nether.region_subdir()),
                &mut self.nether_chunks,
            ),
            DimensionId::End => (
                self.world_dir.join(DimensionId::End.region_subdir()),
                &mut self.end_chunks,
            ),
        };
        let Some(chunk) = map.remove(&pos) else {
            return Ok(false);
        };
        if chunk.dirty {
            std::fs::create_dir_all(&rdir).map_err(|e| e.to_string())?;
            let mca_path = rdir.join(format!("r.{}.{}.mca", pos.region_x(), pos.region_z()));
            let mut rf = RegionFile::open(&mca_path).map_err(|e| e.to_string())?;
            let nbt = chunk.to_nbt(&self.datapacks);
            rf.write_chunk_nbt(pos, &nbt).map_err(|e| e.to_string())?;
        }
        Ok(true)
    }

    /// Find the highest safe air-above-solid Y coordinate in an already-loaded Overworld chunk.
    pub fn surface_y_in_loaded_chunk(&self, x: i32, z: i32) -> Option<i32> {
        self.surface_y_in_loaded_chunk_in(DimensionId::Overworld, x, z)
    }

    /// Find a safe air-above-solid Y spawn coordinate in an already-loaded chunk of `dim`.
    /// Scans top-down for Overworld/End and scans open caverns below bedrock roof (`31..=118`) for Nether.
    pub fn surface_y_in_loaded_chunk_in(
        &self,
        dim: DimensionId,
        x: i32,
        z: i32,
    ) -> Option<i32> {
        let cp = ChunkPos::new(x >> 4, z >> 4);
        let map = match dim {
            DimensionId::Overworld => &self.chunks,
            DimensionId::Nether => &self.nether_chunks,
            DimensionId::End => &self.end_chunks,
        };
        let chunk = map.get(&cp)?;
        let lx = (x & 15) as usize;
        let lz = (z & 15) as usize;
        if dim == DimensionId::Nether {
            let max_y = chunk.max_y().min(121);
            for wy in 31..max_y.saturating_sub(2) {
                let ground = chunk.get_block(lx, wy, lz);
                if ground.is_air() || ground.is_fluid_block() || ground.props().can_be_replaced() {
                    continue;
                }
                let feet = chunk.get_block(lx, wy + 1, lz);
                let head = chunk.get_block(lx, wy + 2, lz);
                if feet.is_air() && head.is_air() {
                    return Some(wy + 1);
                }
            }
            return None;
        }
        let max_y = chunk.max_y();
        let min_y = chunk.min_y();
        for sec in chunk.sections.iter().rev() {
            if sec.non_empty_block_count <= 0 {
                continue;
            }
            let base_y = (sec.y as i32) << 4;
            for ly in (0..16).rev() {
                let wy = base_y + ly as i32;
                if wy < min_y || wy + 2 >= max_y {
                    continue;
                }
                let ground = sec.get_block(lx, ly, lz);
                if ground.is_air() {
                    continue;
                }
                if ground.is_fluid_block() || ground.props().can_be_replaced() {
                    return None;
                }
                let feet = chunk.get_block(lx, wy + 1, lz);
                let head = chunk.get_block(lx, wy + 2, lz);
                if feet.is_air() && head.is_air() {
                    return Some(wy + 1);
                }
                return None;
            }
        }
        None
    }

    /// Returns `true` if `pos` in an already-loaded Overworld chunk has clear sky above it.
    pub fn is_sky_exposed(&self, pos: BlockPos) -> bool {
        let Some(chunk) = self.chunks.get(&pos.chunk_pos()) else {
            return false;
        };
        let lx = (pos.x & 15) as usize;
        let lz = (pos.z & 15) as usize;
        chunk.get_sky_light(lx, pos.y.clamp(chunk.min_y(), chunk.max_y() - 1), lz) >= 15
    }

    /// Tick all loaded hoppers (8-tick transfer cooldown, redstone lock, pull from above, push to facing).
    /// Returns positions of all containers whose contents changed.
    pub fn tick_hoppers(&mut self) -> Vec<BlockPos> {
        self.tick_hoppers_all_dims()
            .into_iter()
            .filter_map(|(dim, pos)| {
                if dim == DimensionId::Overworld {
                    Some(pos)
                } else {
                    None
                }
            })
            .collect()
    }

    pub fn tick_hoppers_all_dims(&mut self) -> Vec<(DimensionId, BlockPos)> {
        let hopper_positions: Vec<(DimensionId, BlockPos)> = [
            (DimensionId::Overworld, &self.chunks),
            (DimensionId::Nether, &self.nether_chunks),
            (DimensionId::End, &self.end_chunks),
        ]
        .into_iter()
        .flat_map(|(dim, map)| {
            map.values().flat_map(move |c| {
                c.block_entities.iter().filter_map(move |(&pos, be)| {
                    if matches!(be.kind, BlockEntityKind::Hopper { .. }) {
                        Some((dim, pos))
                    } else {
                        None
                    }
                })
            })
        })
        .collect();

        let mut modified = Vec::new();
        for (dim, pos) in hopper_positions {
            let ready = {
                let Some(be) = self.get_block_entity_mut_in(dim, pos) else {
                    continue;
                };
                let BlockEntityKind::Hopper { transfer_cooldown, .. } = &mut be.kind else {
                    continue;
                };
                if *transfer_cooldown > 0 {
                    *transfer_cooldown -= 1;
                    false
                } else {
                    true
                }
            };
            if !ready {
                continue;
            }
            // Redstone-locked hoppers pause transfer
            let is_locked = {
                let mut dw = self.as_dim_world(dim);
                best_neighbor_signal(&mut dw, pos) > 0
            };
            if is_locked {
                continue;
            }
            let st = self.get_block_in(dim, pos);
            let facing = block_behavior(st.0).facing;
            let (dx, dy, dz) = match facing {
                0 => (0, -1, 0),
                2 => (0, 0, -1),
                3 => (0, 0, 1),
                4 => (-1, 0, 0),
                5 => (1, 0, 0),
                _ => (0, -1, 0),
            };
            let target_pos = pos.offset(dx, dy, dz);
            let mut moved = false;

            // 1. Push 1 item from hopper -> target container
            let candidate = self
                .get_block_entity_in(dim, pos)
                .and_then(|be| be.items_slice())
                .and_then(|slots| slots.iter().enumerate().find(|(_, s)| !s.is_empty()).map(|(i, s)| (i, s.clone())));
            if let Some((slot_idx, item)) = candidate {
                let inserted = self
                    .get_block_entity_mut_in(dim, target_pos)
                    .map(|dst| dst.try_insert_one(&item, dy == -1))
                    .unwrap_or(false);
                if inserted {
                    if let Some(src) = self.get_block_entity_mut_in(dim, pos) {
                        if let Some(slots) = src.items_slice_mut() {
                            if slots[slot_idx].count <= 1 {
                                slots[slot_idx] = mc_world::ItemStack::EMPTY;
                            } else {
                                slots[slot_idx].count -= 1;
                            }
                        }
                    }
                    modified.push((dim, pos));
                    modified.push((dim, target_pos));
                    moved = true;
                }
            }

            // 2. Pull 1 item from container directly above -> hopper
            let above_pos = pos.offset(0, 1, 0);
            let pulled = self
                .get_block_entity_mut_in(dim, above_pos)
                .and_then(|src| src.try_extract_one());
            if let Some(item) = pulled {
                let ok = self
                    .get_block_entity_mut_in(dim, pos)
                    .map(|dst| dst.try_insert_one(&item, true))
                    .unwrap_or(false);
                if ok {
                    modified.push((dim, above_pos));
                    modified.push((dim, pos));
                    moved = true;
                } else if let Some(src) = self.get_block_entity_mut_in(dim, above_pos) {
                    // Put back if hopper was full
                    let _ = src.try_insert_one(&item, true);
                }
            }

            if moved {
                if let Some(be) = self.get_block_entity_mut_in(dim, pos) {
                    if let BlockEntityKind::Hopper { transfer_cooldown, .. } = &mut be.kind {
                        *transfer_cooldown = 8;
                    }
                }
            }
        }
        modified
    }

    /// Evaluate all loaded command block entities across all dimensions and return commands that should execute this tick.
    pub fn collect_due_command_blocks_all_dims(&mut self) -> Vec<(DimensionId, BlockPos, String)> {
        let cmd_positions: Vec<(DimensionId, BlockPos)> = [
            (DimensionId::Overworld, &self.chunks),
            (DimensionId::Nether, &self.nether_chunks),
            (DimensionId::End, &self.end_chunks),
        ]
        .into_iter()
        .flat_map(|(dim, map)| {
            map.values().flat_map(move |c| {
                c.block_entities.iter().filter_map(move |(&pos, be)| {
                    if let BlockEntityKind::Raw { id, .. } = &be.kind {
                        if id == "minecraft:command_block" {
                            return Some((dim, pos));
                        }
                    }
                    None
                })
            })
        })
        .collect();

        let mut to_run = Vec::new();
        for (dim, pos) in cmd_positions {
            let bname = self.get_block_in(dim, pos).block_name();
            if !matches!(
                bname,
                "minecraft:command_block"
                    | "minecraft:repeating_command_block"
                    | "minecraft:chain_command_block"
            ) {
                continue;
            }
            let sig = {
                let mut dw = self.as_dim_world(dim);
                best_neighbor_signal(&mut dw, pos) > 0
            };
            let is_repeat = bname == "minecraft:repeating_command_block";
            let Some(be) = self.get_block_entity_mut_in(dim, pos) else {
                continue;
            };
            let BlockEntityKind::Raw { nbt, .. } = &mut be.kind else {
                continue;
            };
            let cmd = match nbt.get("Command") {
                Some(mc_nbt::NbtTag::String(s)) if !s.trim().is_empty() => s.clone(),
                _ => continue,
            };
            let auto_mode = matches!(nbt.get("auto"), Some(mc_nbt::NbtTag::Byte(1)));
            let was_powered = matches!(nbt.get("powered"), Some(mc_nbt::NbtTag::Byte(1)));
            let active = sig || auto_mode;
            let should_fire = if is_repeat { active } else { active && !was_powered };
            nbt.insert("powered", mc_nbt::NbtTag::Byte(i8::from(sig)));
            if should_fire {
                to_run.push((dim, pos, cmd));
            }
        }
        to_run
    }

    fn save_dim_dirty(
        rdir: &Path,
        map: &mut HashMap<ChunkPos, Chunk>,
        datapacks: &LoadedDatapacks,
    ) -> Result<usize, String> {
        let dirty_positions: Vec<ChunkPos> = map
            .iter()
            .filter_map(|(&pos, c)| if c.dirty { Some(pos) } else { None })
            .collect();
        if dirty_positions.is_empty() {
            return Ok(0);
        }
        std::fs::create_dir_all(rdir).map_err(|e| e.to_string())?;

        let mut by_region: HashMap<(i32, i32), Vec<ChunkPos>> = HashMap::new();
        for pos in dirty_positions {
            by_region
                .entry((pos.region_x(), pos.region_z()))
                .or_default()
                .push(pos);
        }

        let mut saved = 0usize;
        for ((rx, rz), positions) in by_region {
            let mca_path = rdir.join(format!("r.{rx}.{rz}.mca"));
            let mut rf = RegionFile::open(&mca_path).map_err(|e| e.to_string())?;
            for pos in positions {
                if let Some(chunk) = map.get_mut(&pos) {
                    let nbt = chunk.to_nbt(datapacks);
                    rf.write_chunk_nbt(pos, &nbt).map_err(|e| e.to_string())?;
                    chunk.dirty = false;
                    saved += 1;
                }
            }
        }
        Ok(saved)
    }

    pub fn save_dirty_chunks(&mut self) -> Result<usize, String> {
        let mut total = 0usize;
        total += Self::save_dim_dirty(&self.region_dir, &mut self.chunks, &self.datapacks)?;
        let nether_dir = self.world_dir.join(DimensionId::Nether.region_subdir());
        total += Self::save_dim_dirty(&nether_dir, &mut self.nether_chunks, &self.datapacks)?;
        let end_dir = self.world_dir.join(DimensionId::End.region_subdir());
        total += Self::save_dim_dirty(&end_dir, &mut self.end_chunks, &self.datapacks)?;
        self.write_level_dat()?;
        if total > 0 {
            info!("Saved {total} dirty chunk(s) and level.dat under {}", self.world_dir.display());
        }
        Ok(total)
    }

    fn try_load_from_mca_in(&self, dim: DimensionId, pos: ChunkPos) -> Option<Chunk> {
        load_chunk_from_mca_in(&self.world_dir, &self.region_dir, &self.datapacks, dim, pos)
    }
}

fn load_chunk_from_mca_in(
    world_dir: &Path,
    region_dir: &Path,
    datapacks: &LoadedDatapacks,
    dim: DimensionId,
    pos: ChunkPos,
) -> Option<Chunk> {
    let rdir = match dim {
        DimensionId::Overworld => region_dir.to_path_buf(),
        _ => world_dir.join(dim.region_subdir()),
    };
    let mca_path = rdir.join(format!("r.{}.{}.mca", pos.region_x(), pos.region_z()));
    if !mca_path.is_file() {
        return None;
    }
    let mut rf = RegionFile::open_readonly(&mca_path).ok()?;
    let nbt = rf.read_chunk_nbt(pos).ok()??;
    let (min_sec, sec_cnt) = match dim {
        DimensionId::Overworld => (OVERWORLD_MIN_SECTION_Y, OVERWORLD_SECTION_COUNT),
        DimensionId::Nether => (NETHER_MIN_SECTION_Y, NETHER_SECTION_COUNT),
        DimensionId::End => (END_MIN_SECTION_Y, END_SECTION_COUNT),
    };
    match Chunk::from_nbt(&nbt, datapacks, min_sec, sec_cnt) {
        Ok(c) => Some(c),
        Err(e) => {
            warn!(
                "Failed to parse chunk ({}, {}) from {}: {e}",
                pos.x,
                pos.z,
                mca_path.display()
            );
            None
        }
    }
}

impl BlockWorld for WorldStore {
    fn get_block_state(&mut self, pos: BlockPos) -> BlockStateId {
        self.get_block(pos)
    }

    fn set_block_state(&mut self, pos: BlockPos, state: BlockStateId) -> bool {
        let cp = pos.chunk_pos();
        let _ = self.get_or_load_chunk(cp);
        let Some(chunk) = self.chunks.get_mut(&cp) else {
            return false;
        };
        chunk
            .set_block((pos.x & 15) as usize, pos.y, (pos.z & 15) as usize, state)
            .is_some()
    }

    fn container_comparator_signal(&self, pos: BlockPos) -> u8 {
        self.get_block_entity(pos)
            .map(|be| be.comparator_signal())
            .unwrap_or(0)
    }
}

/// Dimension-scoped adapter implementing `mc_world::BlockWorld` for `Overworld`, `Nether`, or `End`.
pub struct DimBlockWorld<'a> {
    pub store: &'a mut WorldStore,
    pub dim: DimensionId,
}

impl BlockWorld for DimBlockWorld<'_> {
    fn get_block_state(&mut self, pos: BlockPos) -> BlockStateId {
        self.store.get_block_in(self.dim, pos)
    }

    fn set_block_state(&mut self, pos: BlockPos, state: BlockStateId) -> bool {
        self.store.set_block_in(self.dim, pos, state).is_some()
    }

    fn container_comparator_signal(&self, pos: BlockPos) -> u8 {
        self.store
            .get_block_entity_in(self.dim, pos)
            .map(|be| be.comparator_signal())
            .unwrap_or(0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_oracle::{OracleClient, with_oracle};
    use mc_proto::encode_play_level_chunk_with_light;
    use std::time::Instant;

    #[test]
    fn nether_furnace_and_hopper_tick_all_dims() {
        let root = OracleClient::repo_root();
        let data_dir = root.join("src").join("main").join("resources").join("data");
        let datapacks = Arc::new(LoadedDatapacks::load_from_data_dir(&data_dir).unwrap());
        let tmp_dir = std::env::temp_dir().join("siliconmc_test_nether_be_tick");
        let _ = std::fs::remove_dir_all(&tmp_dir);
        let mut store = WorldStore::open(&tmp_dir, datapacks, 42, "flat");

        let furnace_pos = BlockPos::new(4, 64, 4);
        let hopper_pos = BlockPos::new(5, 65, 4);
        let chest_pos = BlockPos::new(5, 64, 4);

        let furnace_st = mc_data::default_state_id("minecraft:furnace").unwrap();
        let hopper_st = mc_data::default_state_id("minecraft:hopper").unwrap();
        let chest_st = mc_data::default_state_id("minecraft:chest").unwrap();
        store.set_block_and_relight_in(DimensionId::Nether, furnace_pos, furnace_st);
        store.set_block_and_relight_in(DimensionId::Nether, chest_pos, chest_st);
        store.set_block_and_relight_in(DimensionId::Nether, hopper_pos, hopper_st);

        let raw_iron = mc_world::ItemStack::from_name("minecraft:raw_iron", 1).unwrap();
        let coal = mc_world::ItemStack::from_name("minecraft:coal", 1).unwrap();
        {
            let be = store.ensure_block_entity_in(DimensionId::Nether, furnace_pos).unwrap();
            let slots = be.items_slice_mut().unwrap();
            slots[0] = raw_iron;
            slots[1] = coal;
        }
        {
            let be = store.ensure_block_entity_in(DimensionId::Nether, hopper_pos).unwrap();
            be.items_slice_mut().unwrap()[0] =
                mc_world::ItemStack::from_name("minecraft:gold_ingot", 1).unwrap();
        }

        let furn_updates = store.tick_furnaces_all_dims();
        assert!(
            furn_updates.iter().any(|(d, p, _, _)| *d == DimensionId::Nether && *p == furnace_pos),
            "Expected Nether furnace tick update"
        );
        let hop_updates = store.tick_hoppers_all_dims();
        assert!(
            hop_updates.iter().any(|(d, p)| *d == DimensionId::Nether && *p == chest_pos),
            "Expected Nether hopper to transfer into Nether chest below"
        );
        let chest_be = store.get_block_entity_in(DimensionId::Nether, chest_pos).unwrap();
        assert_eq!(chest_be.items_slice().unwrap()[0].count, 1);

        let _ = std::fs::remove_dir_all(&tmp_dir);
    }

    #[test]
    fn generated_overworld_chunks_roundtrip_oracle_and_measure_timing() {
        let root = OracleClient::repo_root();
        let data_dir = root.join("src").join("main").join("resources").join("data");
        let datapacks = Arc::new(LoadedDatapacks::load_from_data_dir(&data_dir).unwrap());
        let ow_gen = OverworldGenerator::new(263_2026);

        let t0 = Instant::now();
        let mut total = 0;
        let mut with_be = 0;
        for cz in -1..=1 {
            for cx in -1..=1 {
                let cp = ChunkPos::new(cx, cz);
                let chunk = ow_gen.generate_chunk(cp, &datapacks);
                if !chunk.block_entities.is_empty() {
                    with_be += 1;
                }
                let pkt = encode_play_level_chunk_with_light(&chunk);
                let (pt, _, reenc) =
                    with_oracle(|o| o.packet_roundtrip("play", "clientbound", &pkt)).unwrap();
                assert_eq!(pt, "minecraft:level_chunk_with_light");
                assert_eq!(reenc.len(), pkt.len(), "Length mismatch for generated chunk {cp:?}");
                total += 1;
            }
        }
        eprintln!(
            "Generated & oracle-roundtripped {total} Overworld chunks ({with_be} with block entities) in {:?}",
            t0.elapsed()
        );
    }

    #[test]
    fn nether_cavern_surface_skips_bedrock_roof_and_plans_nether_spawns() {
        let root = OracleClient::repo_root();
        let data_dir = root.join("src").join("main").join("resources").join("data");
        let datapacks = Arc::new(LoadedDatapacks::load_from_data_dir(&data_dir).unwrap());
        let tmp_dir = std::env::temp_dir().join(format!("siliconmc_nether_spawn_{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&tmp_dir);
        let mut store = WorldStore::open(&tmp_dir, datapacks, 42, "default");

        let netherrack = mc_data::default_state_id("minecraft:netherrack").unwrap();
        let bedrock = mc_data::default_state_id("minecraft:bedrock").unwrap();
        // Build Nether column at (8, y, 8): bedrock ceiling at 127, open air cavern at 46..120, netherrack floor at 45
        for y in 0..=127 {
            let st = if y == 127 || y == 0 {
                bedrock
            } else if y <= 45 {
                netherrack
            } else {
                BlockStateId::AIR
            };
            let _ = store.set_block_and_relight_in(DimensionId::Nether, BlockPos::new(8, y, 8), st);
        }
        let sy = store.surface_y_in_loaded_chunk_in(DimensionId::Nether, 8, 8).unwrap();
        assert_eq!(sy, 46, "Nether surface must land at cavern floor (46), not bedrock roof (127)");

        let table = mc_data::mob_spawns::biome_spawn_table("minecraft:nether_wastes").unwrap();
        assert!(
            !table.monsters.is_empty(),
            "Expected Nether wastes biome table to include ambient monsters"
        );
        let _ = std::fs::remove_dir_all(&tmp_dir);
    }
}
