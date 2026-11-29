use crate::admin::AdminStore;
use crate::advancements::{PlayerAdvancements, load_vanilla_advancement_trees};
use crate::auth::{ServerKeypair, verify_mojang_session};
use crate::commands::{self, CommandAction};
use crate::config::ServerConfig;
use crate::extra_commands::{BossBarProperty, ExtraCommandAction, FillMode, TitleSlot, parse_extra_command};
use crate::gameplay_extras::{
    FishingManager, FishingReelResult, SHIELD_DISABLE_TICKS, SelectorCandidate, SelectorContext,
    crossbow_projectile_velocities, evaluate_shield_block, parse_target_selector,
    resolve_selector, riptide_boost_velocity, trident_throw_velocity,
};
use crate::jsonrpc::JsonRpcServer;
use crate::live_entities::{
    LiveEntityManager, MobInteractOutcome, plan_natural_spawns, vehicle_kind_from_item,
};
use crate::playerdata::{SavedPlayerData, add_experience_points, load_player_data, save_player_data};
use crate::query::{QueryServer, QuerySnapshot};
use crate::rcon::RconServer;
use crate::scoreboard::ScoreboardStore;
use crate::workstation_menus::{
    WorkstationMenu, brewing_handle_click, brewing_open_packets, brewing_sync_packets,
    count_bookshelves_around, read_item_enchantments,
};
use crate::world_loader::{DimensionId, WorldStore};
use anyhow::{Context, Result};
use mc_data::block_behaviors::{
    KIND_ANVIL, KIND_BARREL, KIND_BEACON, KIND_BED, KIND_BLAST_FURNACE, KIND_BREWING_STAND,
    KIND_CHEST, KIND_CRAFTING_TABLE, KIND_DISPENSER, KIND_DROPPER, KIND_ENCHANTING_TABLE,
    KIND_END_PORTAL, KIND_FURNACE, KIND_HOPPER, KIND_JUKEBOX, KIND_LAVA, KIND_NETHER_PORTAL,
    KIND_SHULKER_BOX, KIND_SIGN, KIND_SMITHING_TABLE, KIND_SMOKER, KIND_STONECUTTER, KIND_WATER,
    LAVA_STATES, WATER_STATES, block_behavior, resolve_placement,
};
use mc_data::block_extra::{FIRE_STATE_ID, is_tnt};
use mc_data::block_props::{BlockStateProps, FLAG_REQUIRES_CORRECT_TOOL};
use mc_data::gameplay_tables::enchantment_by_id;
use mc_data::items::item_by_id;
use mc_data::loot_and_tools::{block_loot, entity_loot, item_combat_stats};
use mc_data::recipes::{block_entity_types, food_info, match_crafting, menu_types};
use mc_data::{
    BlockStateId, ENTITY_TYPE_PLAYER_ID, LoadedDatapacks, PROTOCOL_VERSION, VERSION_NAME,
    lookup_block_state_from_nbt, static_registry_protocol_id,
};
use mc_math::{BlockPos, ChunkPos, Vec3};
use mc_nbt::{NbtCompound, NbtTag};
use mc_proto::{
    AdvancementWireEntry, AttributeSnapshotWire, BossBarColor, BossBarOverlay,
    ClientCommandAction, ClientIntent, CommandSuggestionEntry, ConfigExtraServerbound,
    ConfigServerbound, Difficulty, DisplaySlot, EntityDataValue, EquipmentSlot, FramedConnection,
    GameProfile, HandshakeIntention, InteractionHand, KnownPack, LoginExtraServerbound,
    LoginServerbound, ObjectiveMethod, ObjectiveRenderType, PackedRegistryEntry, PacketWriter,
    PlayExtra2Serverbound, PlayExtra3Serverbound, PlayExtra4Serverbound, PlayExtra5Serverbound,
    PlayExtra6Serverbound, PlayExtraServerbound, PlayLoginPacket, PlayRespawnPacket,
    PlayServerbound, PlayerActionType, PlayerTeamParams, RecipeBookEntryWire,
    RecipeBookSettingsWire, RecipeDisplayWire, SlotDisplayWire, SoundSource, StatusServerbound,
    SwingAnimationType, TeamCollisionRule, TeamColor, TeamVisibility, animate_action,
    decode_config_extra_serverbound, decode_login_extra_serverbound,
    decode_play_extra2_serverbound, decode_play_extra3_serverbound,
    decode_play_extra4_serverbound, decode_play_extra5_serverbound,
    decode_play_extra6_serverbound, encode_config_custom_payload_brand, encode_config_finish,
    encode_config_registry_data, encode_config_select_known_packs,
    encode_config_update_enabled_features, encode_config_update_tags_raw,
    encode_login_compression, encode_login_disconnect, encode_login_finished, encode_login_hello,
    encode_play_add_entity, encode_play_animate, encode_play_block_changed_ack,
    encode_play_block_entity_data, encode_play_block_event, encode_play_block_update,
    encode_play_boss_event_add, encode_play_boss_event_remove, encode_play_boss_event_update_name,
    encode_play_boss_event_update_progress, encode_play_boss_event_update_style,
    encode_play_change_difficulty, encode_play_chunk_batch_finished, encode_play_chunk_batch_start,
    encode_play_clear_titles, encode_play_command_suggestions, encode_play_container_close,
    encode_play_container_set_content, encode_play_container_set_data,
    encode_play_container_set_slot, encode_play_disconnect, encode_play_entity_event,
    encode_play_entity_position_sync, encode_play_explode, encode_play_forget_level_chunk,
    encode_play_game_event, encode_play_game_rule_values, encode_play_hurt_animation,
    encode_play_initialize_border, encode_play_keep_alive, encode_play_level_chunk_with_light,
    encode_play_level_event, encode_play_light_update, encode_play_open_screen,
    encode_play_open_sign_editor, encode_play_place_ghost_recipe_wire,
    encode_play_player_abilities, encode_play_player_combat_kill, encode_play_player_info_add,
    encode_play_player_info_remove, encode_play_player_position, encode_play_pong_response,
    encode_play_recipe_book_add, encode_play_recipe_book_settings, encode_play_remove_entities,
    encode_play_remove_mob_effect, encode_play_reset_score, encode_play_select_advancements_tab,
    encode_play_server_data, encode_play_set_action_bar_text, encode_play_set_border_size,
    encode_play_set_chunk_cache_center, encode_play_set_default_spawn,
    encode_play_set_display_objective, encode_play_set_entity_data,
    encode_play_set_entity_motion, encode_play_set_equipment, encode_play_set_experience,
    encode_play_set_health, encode_play_set_held_slot, encode_play_set_objective,
    encode_play_set_passengers, encode_play_set_player_team_create,
    encode_play_set_player_team_join, encode_play_set_player_team_leave,
    encode_play_set_player_team_remove, encode_play_set_score, encode_play_set_subtitle_text,
    encode_play_set_time, encode_play_set_title_text, encode_play_set_titles_animation,
    encode_play_sound, encode_play_stop_sound, encode_play_swing_animation,
    encode_play_system_chat, encode_play_tab_list, encode_play_tag_query,
    encode_play_take_item_entity, encode_play_update_attributes, encode_play_update_mob_effect,
    encode_play_update_recipes, encode_status_pong, encode_status_response, offline_player_uuid,
    player_command_action, player_input_flags, text_component,
};
use mc_world::{
    Arena, BED_EXPLOSION_POWER, BedInteractResult, BlockEntityKind, BlockWorld,
    ChunkTicketManager, ContainerClickType, DirtyLightSections, DispenserAction, DragonAction,
    EndDragonFight, EntityKind, EntityTickOutcome, Handle, ItemStack, PlayerInventory,
    ScheduledTickKind, SleepManager, StructureRotation, StructureTemplate, TickScheduler,
    WitherAction, WitherBossState, WorldEntity, apply_container_click, build_end_spawn_platform,
    build_end_spike_blocks, build_exit_portal_blocks, compute_and_apply_explosion,
    compute_end_spikes, compute_entity_explosion_knockback, create_nether_portal_frame,
    dispense_from_slots, dispenser_facing, execute_scheduled_tick_ex, facing_offset,
    find_nearby_nether_portal, fluid::schedule_adjacent_fluids, interact_block, is_container_block,
    item_damage, item_potion_id, lookup_music_disc, propagate_neighbor_updates_ex,
    run_chunk_random_ticks, scale_portal_coords, set_item_damage, shulker_box_may_place,
    trigger_pressure_plate, try_detect_wither_pattern, try_ignite_nether_portal,
};
use mc_worldgen::{assemble_jigsaw_structure, place_assembled_jigsaw};
use rand::RngCore;
use std::collections::{HashMap, HashSet};
use std::net::SocketAddr;
use std::sync::Arc;
use std::sync::atomic::{AtomicI32, Ordering};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tokio::net::{TcpListener, TcpStream};
use tokio::sync::{mpsc, oneshot};
use tracing::{error, info, warn};
use uuid::Uuid;

#[derive(Debug, Clone)]
enum OpenMenu {
    Chest { container_id: i32, pos: BlockPos },
    EnderChest { container_id: i32, pos: BlockPos },
    Barrel { container_id: i32, pos: BlockPos },
    ShulkerBox { container_id: i32, pos: BlockPos },
    Furnace { container_id: i32, pos: BlockPos },
    Hopper { container_id: i32, pos: BlockPos },
    Dispenser { container_id: i32, pos: BlockPos },
    Beacon { container_id: i32, pos: BlockPos, payment: ItemStack },
    CraftingTable { container_id: i32, slots: Vec<ItemStack> },
    Workstation(WorkstationMenu),
}

impl OpenMenu {
    fn container_id(&self) -> i32 {
        match self {
            Self::Chest { container_id, .. }
            | Self::EnderChest { container_id, .. }
            | Self::Barrel { container_id, .. }
            | Self::ShulkerBox { container_id, .. }
            | Self::Furnace { container_id, .. }
            | Self::Hopper { container_id, .. }
            | Self::Dispenser { container_id, .. }
            | Self::Beacon { container_id, .. }
            | Self::CraftingTable { container_id, .. } => *container_id,
            Self::Workstation(ws) => ws.container_id(),
        }
    }

    fn block_pos(&self) -> Option<BlockPos> {
        match self {
            Self::Chest { pos, .. }
            | Self::EnderChest { pos, .. }
            | Self::Barrel { pos, .. }
            | Self::ShulkerBox { pos, .. }
            | Self::Furnace { pos, .. }
            | Self::Hopper { pos, .. }
            | Self::Dispenser { pos, .. }
            | Self::Beacon { pos, .. } => Some(*pos),
            Self::CraftingTable { .. } => None,
            Self::Workstation(ws) => ws.block_pos(),
        }
    }
}

#[derive(Debug, Clone)]
struct ActiveEffect {
    effect_id: i32,
    name: String,
    amplifier: i32,
    duration: i32,
}

struct PlayerEntity {
    entity_id: i32,
    profile: GameProfile,
    gamemode: i32,
    dimension: DimensionId,
    pos: Vec3,
    yaw: f32,
    pitch: f32,
    on_ground: bool,
    health: f32,
    food: i32,
    saturation: f32,
    food_exhaustion: f32,
    food_tick_timer: u32,
    xp_level: i32,
    xp_progress: f32,
    xp_total: i32,
    enchantment_seed: i32,
    portal_cooldown: u32,
    effects: Vec<ActiveEffect>,
    advancements: PlayerAdvancements,
    spawnpoint: Option<BlockPos>,
    fall_distance: f64,
    dead: bool,
    last_death: Option<(String, BlockPos)>,
    is_blocking: bool,
    shield_cooldown_ticks: i32,
    is_fall_flying: bool,
    is_flying: bool,
    is_sneaking: bool,
    is_sprinting: bool,
    is_swimming: bool,
    air_ticks: i32,
    fire_ticks: i32,
    recipe_book_settings: RecipeBookSettingsWire,
    seen_recipes: HashSet<i32>,
    bundle_selections: HashMap<i32, i32>,
    center_chunk: ChunkPos,
    loaded_chunks: HashSet<ChunkPos>,
    pending_chunks: HashSet<ChunkPos>,
    desired_chunks_per_tick: f32,
    batch_quota: f32,
    unacknowledged_batches: u32,
    max_unacknowledged_batches: u32,
    view_distance: i32,
    inventory: PlayerInventory,
    ender_chest: Vec<ItemStack>,
    next_teleport_id: i32,
    next_container_id: i32,
    open_menu: Option<OpenMenu>,
    tx: mpsc::UnboundedSender<Vec<u8>>,
}

impl PlayerEntity {
    fn to_saved_data(&self) -> SavedPlayerData {
        SavedPlayerData {
            dimension: self.dimension,
            pos: self.pos,
            yaw: self.yaw,
            pitch: self.pitch,
            gamemode: self.gamemode,
            health: self.health,
            food: self.food,
            saturation: self.saturation,
            food_exhaustion: self.food_exhaustion,
            xp_level: self.xp_level,
            xp_progress: self.xp_progress,
            xp_total: self.xp_total,
            selected_hotbar: self.inventory.selected_hotbar,
            slots: self.inventory.slots.clone(),
            ender_items: self.ender_chest.clone(),
        }
    }
}

type PlayerHandle = Handle<PlayerEntity>;

enum TickEvent {
    CheckLogin {
        name: String,
        reply: oneshot::Sender<Option<String>>,
    },
    Join {
        profile: GameProfile,
        view_distance: i32,
        tx: mpsc::UnboundedSender<Vec<u8>>,
        reply: oneshot::Sender<PlayerHandle>,
    },
    Packet {
        handle: PlayerHandle,
        packet: PlayServerbound,
    },
    ExtraPacket {
        handle: PlayerHandle,
        packet: PlayExtraServerbound,
    },
    Extra2Packet {
        handle: PlayerHandle,
        packet: PlayExtra2Serverbound,
    },
    Extra3Packet {
        handle: PlayerHandle,
        packet: PlayExtra3Serverbound,
    },
    Extra4Packet {
        handle: PlayerHandle,
        packet: PlayExtra4Serverbound,
    },
    Extra5Packet {
        handle: PlayerHandle,
        packet: PlayExtra5Serverbound,
    },
    Extra6Packet {
        handle: PlayerHandle,
        packet: PlayExtra6Serverbound,
    },
    Disconnect {
        handle: PlayerHandle,
    },
    ChunkReady {
        dim: DimensionId,
        pos: ChunkPos,
        chunk: mc_world::Chunk,
    },
    ConsoleCommand {
        command: String,
        reply: oneshot::Sender<String>,
    },
    JsonRpc {
        method: String,
        params: serde_json::Value,
        reply: oneshot::Sender<Result<serde_json::Value, (i32, String)>>,
    },
    QueryStatus {
        reply: oneshot::Sender<QuerySnapshot>,
    },
    Shutdown {
        done: oneshot::Sender<()>,
    },
}

/// Handle for sending synchronous console commands from stdin or external threads.
#[derive(Clone)]
pub struct ConsoleHandle {
    tick_tx: mpsc::UnboundedSender<TickEvent>,
}

impl ConsoleHandle {
    pub fn exec_blocking(&self, command: String) -> String {
        let (tx, rx) = oneshot::channel();
        if self
            .tick_tx
            .send(TickEvent::ConsoleCommand { command, reply: tx })
            .is_err()
        {
            return "Server is shutting down.".into();
        }
        rx.blocking_recv()
            .unwrap_or_else(|_| "Server closed.".into())
    }
}

struct SharedContext {
    config: ServerConfig,
    keypair: ServerKeypair,
    datapacks: Arc<LoadedDatapacks>,
    advancement_trees: Arc<Vec<AdvancementWireEntry>>,
    network_tags_payload: Option<Vec<u8>>,
    commands_packet: Vec<u8>,
    online_count: AtomicI32,
    tick_tx: mpsc::UnboundedSender<TickEvent>,
}

pub struct MinecraftServer {
    listener: TcpListener,
    local_addr: SocketAddr,
    rcon_server: Option<RconServer>,
    rcon_addr: Option<SocketAddr>,
    query_server: Option<QueryServer>,
    query_addr: Option<SocketAddr>,
    jsonrpc_server: Option<JsonRpcServer>,
    jsonrpc_addr: Option<SocketAddr>,
    ctx: Arc<SharedContext>,
    tick_rx: Option<mpsc::UnboundedReceiver<TickEvent>>,
    world_store: Option<WorldStore>,
}

impl MinecraftServer {
    pub async fn bind(config: ServerConfig) -> Result<Self> {
        let datapacks = Arc::new(LoadedDatapacks::load_from_data_dir(&config.data_dir)?);
        info!(
            "Loaded {} synchronized dynamic registries from {}",
            datapacks.registries.len(),
            config.data_dir.display()
        );
        if datapacks.registries.is_empty() {
            warn!(
                "No synchronized dynamic registries found under {} — clients will fail Configuration!",
                config.data_dir.display()
            );
        }
        let keypair = ServerKeypair::generate()?;
        let world_store = WorldStore::open(
            &config.world_dir,
            Arc::clone(&datapacks),
            config.level_seed,
            &config.generator_type,
        );
        let network_tags_payload = config
            .network_tags_path
            .as_ref()
            .and_then(|p| std::fs::read(p).ok())
            .or_else(|| {
                if !mc_data::EMBEDDED_NETWORK_TAGS_BIN.is_empty() {
                    Some(mc_data::EMBEDDED_NETWORK_TAGS_BIN.to_vec())
                } else {
                    None
                }
            });
        if let Some(ref bytes) = network_tags_payload {
            info!("Loaded vanilla network tags payload ({} bytes)", bytes.len());
        } else {
            warn!("vanilla_network_tags.bin not found — UpdateTags packet will be skipped");
        }

        let commands_packet = commands::build_commands_packet();
        let advancement_trees = Arc::new(load_vanilla_advancement_trees(&config.data_dir));
        info!("Loaded {} vanilla advancement tree nodes", advancement_trees.len());

        let addr = format!("{}:{}", config.bind_addr, config.port);
        let listener = TcpListener::bind(&addr).await?;
        let local_addr = listener.local_addr()?;
        let (tick_tx, tick_rx) = mpsc::unbounded_channel();

        let (rcon_server, rcon_addr) = if config.enable_rcon {
            let tx_clone = tick_tx.clone();
            let handler = Arc::new(move |cmd: String, reply: oneshot::Sender<String>| {
                let _ = tx_clone.send(TickEvent::ConsoleCommand {
                    command: cmd,
                    reply,
                });
            });
            let srv =
                RconServer::bind(&config.bind_addr, config.rcon_port, config.rcon_password.clone(), handler)
                    .await?;
            let raddr = srv.local_addr();
            (Some(srv), Some(raddr))
        } else {
            (None, None)
        };

        let (jsonrpc_server, jsonrpc_addr) = if config.management_server_enabled {
            let tx_clone = tick_tx.clone();
            let disp = Arc::new(
                move |method: String,
                      params: serde_json::Value,
                      reply: oneshot::Sender<Result<serde_json::Value, (i32, String)>>| {
                    let _ = tx_clone.send(TickEvent::JsonRpc {
                        method,
                        params,
                        reply,
                    });
                },
            );
            let srv = JsonRpcServer::bind(
                &config.bind_addr,
                config.management_server_port,
                config.management_server_secret.clone(),
                disp,
            )
            .await?;
            let jaddr = srv.local_addr();
            (Some(srv), Some(jaddr))
        } else {
            (None, None)
        };

        let (query_server, query_addr) = if config.enable_query {
            let tx_clone = tick_tx.clone();
            let cb = Arc::new(move |reply: oneshot::Sender<QuerySnapshot>| {
                let _ = tx_clone.send(TickEvent::QueryStatus { reply });
            });
            let srv = QueryServer::bind(&config.bind_addr, config.query_port, cb).await?;
            let qaddr = srv.local_addr();
            (Some(srv), Some(qaddr))
        } else {
            (None, None)
        };

        let ctx = Arc::new(SharedContext {
            config,
            keypair,
            datapacks,
            advancement_trees,
            network_tags_payload,
            commands_packet,
            online_count: AtomicI32::new(0),
            tick_tx,
        });

        Ok(Self {
            listener,
            local_addr,
            rcon_server,
            rcon_addr,
            query_server,
            query_addr,
            jsonrpc_server,
            jsonrpc_addr,
            ctx,
            tick_rx: Some(tick_rx),
            world_store: Some(world_store),
        })
    }

    pub fn local_addr(&self) -> SocketAddr {
        self.local_addr
    }

    pub fn rcon_addr(&self) -> Option<SocketAddr> {
        self.rcon_addr
    }

    pub fn query_addr(&self) -> Option<SocketAddr> {
        self.query_addr
    }

    pub fn jsonrpc_addr(&self) -> Option<SocketAddr> {
        self.jsonrpc_addr
    }

    pub fn console_handle(&self) -> ConsoleHandle {
        ConsoleHandle {
            tick_tx: self.ctx.tick_tx.clone(),
        }
    }

    /// Run the server until the shutdown signal completes (or `/stop` is issued).
    pub async fn run(mut self, shutdown: Option<oneshot::Receiver<()>>) -> Result<()> {
        let tick_rx = self.tick_rx.take().unwrap();
        let world_store = self.world_store.take().unwrap();
        let tick_ctx = Arc::clone(&self.ctx);
        let (stop_tx, stop_rx) = oneshot::channel();

        let tick_tx_for_loop = self.ctx.tick_tx.clone();
        let tick_handle = tokio::spawn(async move {
            run_tick_loop(tick_ctx, world_store, tick_tx_for_loop, tick_rx, Some(stop_tx)).await;
        });
        let rcon_handle = self
            .rcon_server
            .take()
            .map(|srv| tokio::spawn(async move { srv.run().await }));
        let query_handle = self
            .query_server
            .take()
            .map(|srv| tokio::spawn(async move { srv.run().await }));
        let jsonrpc_handle = self
            .jsonrpc_server
            .take()
            .map(|srv| tokio::spawn(async move { srv.run().await }));

        info!(
            "SiliconMC Rust server ({VERSION_NAME} / protocol {PROTOCOL_VERSION}) listening on {}",
            self.local_addr
        );

        let accept_loop = async {
            loop {
                match self.listener.accept().await {
                    Ok((stream, peer)) => {
                        let ctx = Arc::clone(&self.ctx);
                        tokio::spawn(async move {
                            if let Err(e) = handle_connection(stream, peer, ctx).await {
                                warn!("Connection {peer} closed: {e:#}");
                            }
                        });
                    }
                    Err(e) => error!("TCP accept error: {e}"),
                }
            }
        };

        if let Some(rx) = shutdown {
            tokio::select! {
                _ = accept_loop => {}
                _ = rx => {
                    info!("Shutting down SiliconMC Rust server");
                }
                _ = stop_rx => {
                    info!("Server stopped via /stop command");
                }
            }
        } else {
            tokio::select! {
                _ = accept_loop => {}
                _ = stop_rx => {
                    info!("Server stopped via /stop command");
                }
            }
        }

        let (done_tx, done_rx) = oneshot::channel();
        if self.ctx.tick_tx.send(TickEvent::Shutdown { done: done_tx }).is_ok() {
            let _ = tokio::time::timeout(Duration::from_secs(5), done_rx).await;
        }
        if let Some(h) = rcon_handle {
            h.abort();
        }
        if let Some(h) = query_handle {
            h.abort();
        }
        if let Some(h) = jsonrpc_handle {
            h.abort();
        }
        tick_handle.abort();
        Ok(())
    }
}

fn dim_index(dim: DimensionId) -> usize {
    match dim {
        DimensionId::Overworld => 0,
        DimensionId::Nether => 1,
        DimensionId::End => 2,
    }
}

struct SimState {
    world: WorldStore,
    chunk_worker: crate::world_loader::ChunkWorkerContext,
    in_flight_chunks: HashSet<(DimensionId, ChunkPos)>,
    tick_tx: mpsc::UnboundedSender<TickEvent>,
    admin: AdminStore,
    scoreboard: ScoreboardStore,
    players: Arena<PlayerEntity>,
    entities: Arena<WorldEntity>,
    entity_dims: HashMap<i32, DimensionId>,
    command_minecarts: HashMap<i32, (String, bool)>,
    live_entities: LiveEntityManager,
    sleep_manager: SleepManager,
    dim_tickets: [ChunkTicketManager; 3],
    loaded_entity_chunks: HashSet<(DimensionId, ChunkPos)>,
    dim_schedulers: [TickScheduler; 3],
    next_entity_id: i32,
    overworld_dim_id: i32,
    nether_dim_id: i32,
    end_dim_id: i32,
    overworld_clock_id: i32,
    dragon_fight: Option<EndDragonFight>,
    dragon_boss_uuid: Uuid,
    wither_bosses: Vec<WitherBossState>,
    fishing: FishingManager,
    world_border_size: f64,
}

impl SimState {
    fn save_all_players(&self) {
        let dir = self.world.world_dir();
        for (_, p) in self.players.iter() {
            if let Err(e) = save_player_data(dir, p.profile.uuid, &p.to_saved_data()) {
                warn!("Failed saving playerdata for {}: {e}", p.profile.name);
            }
            if let Err(e) = p.advancements.save(dir) {
                warn!("Failed saving advancements for {}: {e}", p.profile.name);
            }
        }
        self.save_all_entities();
    }

    fn entity_dim(&self, entity_id: i32) -> DimensionId {
        self.entity_dims
            .get(&entity_id)
            .copied()
            .unwrap_or(DimensionId::Overworld)
    }

    fn sea_level_for(&self, dim: DimensionId) -> i32 {
        if dim == DimensionId::Overworld && self.world.is_flat() {
            -63
        } else {
            dim.sea_level()
        }
    }

    fn is_flat_dim(&self, _dim: DimensionId) -> bool {
        self.world.is_flat()
    }

    fn tickets_mut(&mut self, dim: DimensionId) -> &mut ChunkTicketManager {
        &mut self.dim_tickets[dim_index(dim)]
    }

    fn tick_command_blocks(&mut self, now: u64) {
        let due = self.world.collect_due_command_blocks_all_dims();
        for (dim, pos, raw_cmd) in due {
            let trimmed = raw_cmd.trim().strip_prefix('/').unwrap_or(raw_cmd.trim());
            let origin = Vec3::new(pos.x as f64 + 0.5, pos.y as f64 + 0.5, pos.z as f64 + 0.5);
            let (dim_min_y, dim_max_y) = match dim {
                DimensionId::Overworld => (-64, 320),
                DimensionId::Nether => (0, 128),
                DimensionId::End => (0, 256),
            };
            if let Some(extra) = parse_extra_command(trimmed, origin) {
                match extra {
                    ExtraCommandAction::Fill { min, max, state, mode } => {
                        let min_x = min.x.min(max.x);
                        let max_x = min.x.max(max.x);
                        let min_y = min.y.min(max.y).max(dim_min_y);
                        let max_y = min.y.max(max.y).min(dim_max_y - 1);
                        let min_z = min.z.min(max.z);
                        let max_z = min.z.max(max.z);
                        let mut changes = Vec::new();
                        let mut seeds = Vec::new();
                        for y in min_y..=max_y {
                            for z in min_z..=max_z {
                                for x in min_x..=max_x {
                                    let bp = BlockPos::new(x, y, z);
                                    let existing = self.world.get_block_in(dim, bp);
                                    let place = match mode {
                                        FillMode::Keep => existing.is_air(),
                                        _ => true,
                                    };
                                    if place && self.world.set_block_and_relight_in(dim, bp, state).is_some() {
                                        changes.push((bp, state));
                                        seeds.push(bp);
                                    }
                                }
                            }
                        }
                        if !seeds.is_empty() {
                            let mut dw = self.world.as_dim_world(dim);
                            changes.extend(propagate_neighbor_updates_ex(
                                &mut dw,
                                &mut self.dim_schedulers[dim_index(dim)],
                                now,
                                &seeds,
                                dim == DimensionId::Nether,
                            ));
                        }
                        self.broadcast_block_changes_in(dim, &changes);
                    }
                    ExtraCommandAction::SetDifficulty(d) => {
                        self.world.difficulty = d;
                        let diff = match d {
                            0 => Difficulty::Peaceful,
                            1 => Difficulty::Easy,
                            2 => Difficulty::Normal,
                            _ => Difficulty::Hard,
                        };
                        let dpkt = encode_play_change_difficulty(diff, false);
                        for (_, p) in self.players.iter() {
                            let _ = p.tx.send(dpkt.clone());
                        }
                    }
                    ExtraCommandAction::GameRule { rule, value: Some(val) } => {
                        let _ = self.world.gamerules.set_from_str(&rule, &val);
                    }
                    _ => {}
                }
                continue;
            }
            match commands::parse_command(trimmed, origin) {
                CommandAction::SetBlock { pos: bpos, state } => {
                    if self.world.set_block_and_relight_in(dim, bpos, state).is_some() {
                        let mut changes = vec![(bpos, state)];
                        {
                            let mut dw = self.world.as_dim_world(dim);
                            changes.extend(propagate_neighbor_updates_ex(
                                &mut dw,
                                &mut self.dim_schedulers[dim_index(dim)],
                                now,
                                &[bpos],
                                dim == DimensionId::Nether,
                            ));
                        }
                        self.broadcast_block_changes_in(dim, &changes);
                    }
                }
                CommandAction::SetTime(ticks) => {
                    self.world.day_time = ticks;
                    let tpkt = encode_play_set_time(
                        self.world.game_time,
                        &[(self.overworld_clock_id, ticks, 0.0, 1.0)],
                    );
                    for (_, p) in self.players.iter() {
                        let _ = p.tx.send(tpkt.clone());
                    }
                }
                CommandAction::Summon { entity_type, pos: spos } => {
                    let eid = self.alloc_entity_id();
                    if let Some(ent) = WorldEntity::spawn_mob(eid, &entity_type, spos) {
                        self.spawn_world_entity_in(dim, ent);
                    }
                }
                CommandAction::Reply(msg) => {
                    if let Ok(pkt) = encode_play_system_chat(&format!("[@] {msg}"), false) {
                        for (_, p) in self.players.iter() {
                            let _ = p.tx.send(pkt.clone());
                        }
                    }
                }
                _ => {}
            }
        }
    }

    fn set_player_gamemode(&mut self, handle: PlayerHandle, gm: i32, announce: bool) {
        let gm = gm.clamp(0, 3);
        if let Some(p) = self.players.get_mut(handle) {
            p.gamemode = gm;
            if gm == 3 {
                p.is_flying = true;
                p.fall_distance = 0.0;
            } else if gm == 0 || gm == 2 {
                p.is_flying = false;
            }
            let _ = p.tx.send(encode_play_game_event(3, gm as f32));
            let _ = p.tx.send(abilities_packet_for_gamemode(gm));
            if announce {
                let label = match gm {
                    0 => "Survival",
                    1 => "Creative",
                    2 => "Adventure",
                    3 => "Spectator",
                    _ => "Unknown",
                };
                if let Ok(pkt) = encode_play_system_chat(
                    &format!("Set own game mode to {label} Mode"),
                    false,
                ) {
                    let _ = p.tx.send(pkt);
                }
            }
        }
    }

    fn spectate_teleport(&mut self, handle: PlayerHandle, dest_dim: DimensionId, target_pos: Vec3) {
        let cur = self
            .players
            .get(handle)
            .filter(|p| p.gamemode == 3)
            .map(|p| p.dimension);
        let Some(cur_dim) = cur else {
            return;
        };
        if cur_dim != dest_dim {
            self.switch_dimension(handle, dest_dim);
        }
        if let Some(p) = self.players.get_mut(handle) {
            p.pos = target_pos;
            let tp_id = p.next_teleport_id;
            p.next_teleport_id += 1;
            let _ = p.tx.send(encode_play_player_position(
                tp_id,
                target_pos,
                Vec3::ZERO,
                p.yaw,
                p.pitch,
                0,
            ));
            stream_chunks_for_player(p, &mut self.dim_tickets);
        }
    }

    fn apply_wither_damage(&mut self, w_idx: usize, dmg: f32) {
        let weid = self.wither_bosses[w_idx].entity_id;
        let wdim = self.entity_dim(weid);
        let wact = self.wither_bosses[w_idx].damage(dmg, false);
        let (wuuid, wprog) = (
            self.wither_bosses[w_idx].boss_uuid,
            self.wither_bosses[w_idx].boss_progress(),
        );
        if let WitherAction::Died { pos, xp_reward, .. } = wact {
            self.wither_bosses.remove(w_idx);
            let wh_opt = self
                .entities
                .iter()
                .find_map(|(h, e)| if e.entity_id == weid { Some(h) } else { None });
            if let Some(wh) = wh_opt {
                self.remove_world_entity(wh);
                let rm_ent = encode_play_remove_entities(&[weid]);
                for (_, other) in self.players.iter() {
                    if other.dimension == wdim {
                        let _ = other.tx.send(rm_ent.clone());
                    }
                }
            }
            let rm_bar = encode_play_boss_event_remove(wuuid);
            for (_, other) in self.players.iter() {
                if other.dimension == wdim {
                    let _ = other.tx.send(rm_bar.clone());
                }
            }
            if let Some(star) = mc_data::items::item_by_name("minecraft:nether_star") {
                let se = self.alloc_entity_id();
                self.spawn_world_entity_in(
                    wdim,
                    WorldEntity::spawn_item(
                        se,
                        pos,
                        Vec3::new(0.0, 0.2, 0.0),
                        ItemStack::new(star.id, 1),
                        10,
                    ),
                );
            }
            for (_, p) in self.players.iter_mut() {
                if p.dimension == wdim {
                    add_experience_points(&mut p.xp_level, &mut p.xp_progress, &mut p.xp_total, xp_reward);
                    let _ = p.tx.send(encode_play_set_experience(
                        p.xp_progress,
                        p.xp_level,
                        p.xp_total,
                    ));
                }
            }
        } else {
            let bpkt = encode_play_boss_event_update_progress(wuuid, wprog);
            for (_, other) in self.players.iter() {
                if other.dimension == wdim {
                    let _ = other.tx.send(bpkt.clone());
                }
            }
        }
    }

    fn apply_dragon_damage(&mut self, dragon_eid: i32, dmg: f32) {
        let Some(ref mut fight) = self.dragon_fight else {
            return;
        };
        let dact = fight.damage_dragon(dmg);
        let dprog = fight.boss_progress();
        let duuid = self.dragon_boss_uuid;
        if let DragonAction::Defeated {
            xp_reward,
            exit_portal_blocks,
            ..
        } = dact
        {
            {
                let mut dw = self.world.as_dim_world(DimensionId::End);
                for (bp, st) in exit_portal_blocks {
                    dw.set_block_state(bp, st);
                }
            }
            let rm_bar = encode_play_boss_event_remove(duuid);
            let rm_dragon = encode_play_remove_entities(&[dragon_eid]);
            let mut end_killers = Vec::new();
            for (ph, p) in self.players.iter_mut() {
                let _ = p.tx.send(rm_bar.clone());
                if p.dimension == DimensionId::End {
                    let _ = p.tx.send(rm_dragon.clone());
                    add_experience_points(&mut p.xp_level, &mut p.xp_progress, &mut p.xp_total, xp_reward);
                    let _ = p.tx.send(encode_play_set_experience(
                        p.xp_progress,
                        p.xp_level,
                        p.xp_total,
                    ));
                    end_killers.push(ph);
                }
            }
            for ph in end_killers {
                self.award_player_advancements(ph, |adv| {
                    adv.check_entity_killed("minecraft:ender_dragon")
                });
            }
        } else {
            let bpkt = encode_play_boss_event_update_progress(duuid, dprog);
            for (_, p) in self.players.iter() {
                if p.dimension == DimensionId::End {
                    let _ = p.tx.send(bpkt.clone());
                }
            }
        }
    }

    fn destroy_end_crystal(&mut self, crystal_eid: i32) {
        let crystal_pos = {
            let Some(ref mut fight) = self.dragon_fight else {
                return;
            };
            let pos = fight
                .crystals
                .iter()
                .find(|c| c.alive && c.entity_id == crystal_eid)
                .map(|c| c.pos);
            let _ = fight.destroy_crystal(crystal_eid);
            pos
        };
        let dprog = self
            .dragon_fight
            .as_ref()
            .map(|f| f.boss_progress())
            .unwrap_or(0.0);
        let duuid = self.dragon_boss_uuid;
        let rm_crystal = encode_play_remove_entities(&[crystal_eid]);
        let bpkt = encode_play_boss_event_update_progress(duuid, dprog);
        for (_, p) in self.players.iter() {
            if p.dimension == DimensionId::End {
                let _ = p.tx.send(rm_crystal.clone());
                let _ = p.tx.send(bpkt.clone());
            }
        }
        if let Some(cpos) = crystal_pos {
            self.trigger_explosion_in(DimensionId::End, cpos, 6.0, false);
        }
    }

    fn remove_world_entity(&mut self, handle: Handle<WorldEntity>) -> Option<i32> {
        let removed = self.entities.remove(handle)?;
        self.entity_dims.remove(&removed.entity_id);
        self.command_minecarts.remove(&removed.entity_id);
        self.live_entities.remove_entity(removed.entity_id);
        Some(removed.entity_id)
    }

    fn save_all_entities(&self) {
        for dim in [DimensionId::Overworld, DimensionId::Nether, DimensionId::End] {
            let store = self.world.entity_store(dim);
            let mut by_chunk: HashMap<ChunkPos, Vec<&WorldEntity>> = HashMap::new();
            for (_, ent) in self.entities.iter() {
                if self.entity_dim(ent.entity_id) != dim {
                    continue;
                }
                let cp = ChunkPos::new(
                    (ent.pos.x.floor() as i32) >> 4,
                    (ent.pos.z.floor() as i32) >> 4,
                );
                by_chunk.entry(cp).or_default().push(ent);
            }
            for (cp, list) in by_chunk {
                if let Err(e) = store.save_chunk_entities(cp, &list) {
                    warn!(
                        "Failed saving entities for {:?} chunk ({}, {}): {e}",
                        dim, cp.x, cp.z
                    );
                }
            }
        }
    }

    fn load_entities_for_chunks_in(&mut self, dim: DimensionId, chunks: &[ChunkPos]) {
        let store = self.world.entity_store(dim);
        for &cp in chunks {
            if !self.loaded_entity_chunks.insert((dim, cp)) {
                continue;
            }
            let mut next_id = || {
                let id = self.next_entity_id;
                self.next_entity_id += 1;
                id
            };
            match store.load_chunk_entities(cp, &mut next_id) {
                Ok(loaded) => {
                    for ent in loaded {
                        self.spawn_world_entity_in(dim, ent);
                    }
                }
                Err(e) => warn!(
                    "Failed loading entities for {:?} chunk ({}, {}): {e}",
                    dim, cp.x, cp.z
                ),
            }
        }
    }

    fn announce_advancements(&self, player_name: &str, awarded: Vec<(&'static str, &'static str)>) {
        if awarded.is_empty() {
            return;
        }
        // Always sync advancement progress toast packet directly to the unlocking player
        for (_, other) in self.players.iter() {
            if other.profile.name == player_name {
                let sync = other.advancements.encode_sync_packet(false, true);
                if !sync.is_empty() {
                    let _ = other.tx.send(sync);
                }
            }
        }
        if !self.world.gamerules.show_advancement_messages() {
            return;
        }
        for (_, title) in awarded {
            let msg = format!("{player_name} has made the advancement [{title}]");
            if let Ok(pkt) = encode_play_system_chat(&msg, false) {
                for (_, other) in self.players.iter() {
                    let _ = other.tx.send(pkt.clone());
                }
            }
        }
    }

    fn send_end_boss_entities(&self, tx: &mpsc::UnboundedSender<Vec<u8>>) {
        let Some(ref fight) = self.dragon_fight else {
            return;
        };
        if !fight.dragon_killed {
            if let Ok(bpkt) = encode_play_boss_event_add(
                self.dragon_boss_uuid,
                &text_component("Ender Dragon"),
                fight.boss_progress(),
                BossBarColor::Pink,
                BossBarOverlay::Progress,
                false,
                true,
                false,
            ) {
                let _ = tx.send(bpkt);
            }
            if let (Some(deid), Some(dtid)) = (
                fight.dragon_eid,
                static_registry_protocol_id("minecraft:entity_type", "minecraft:ender_dragon"),
            ) {
                let pkt = encode_play_add_entity(
                    deid,
                    Uuid::new_v3(&Uuid::NAMESPACE_DNS, b"siliconmc:ender_dragon"),
                    dtid,
                    fight.pos,
                    Vec3::ZERO,
                    0.0,
                    fight.yaw,
                    fight.yaw,
                    0,
                );
                let _ = tx.send(pkt);
            }
        }
        if let Some(ctid) = static_registry_protocol_id("minecraft:entity_type", "minecraft:end_crystal") {
            for c in &fight.crystals {
                if c.alive {
                    let uuid = Uuid::new_v3(
                        &Uuid::NAMESPACE_DNS,
                        format!("siliconmc:crystal:{}", c.entity_id).as_bytes(),
                    );
                    let pkt = encode_play_add_entity(
                        c.entity_id,
                        uuid,
                        ctid,
                        c.pos,
                        Vec3::ZERO,
                        0.0,
                        0.0,
                        0.0,
                        0,
                    );
                    let _ = tx.send(pkt);
                }
            }
        }
    }

    fn award_player_advancements<F>(&mut self, handle: PlayerHandle, f: F)
    where
        F: FnOnce(&mut PlayerAdvancements) -> Vec<(&'static str, &'static str)>,
    {
        let res = self.players.get_mut(handle).map(|p| {
            let awarded = f(&mut p.advancements);
            (p.profile.name.clone(), awarded)
        });
        if let Some((pname, awarded)) = res {
            self.announce_advancements(&pname, awarded);
        }
    }

    fn span_to_slot_display(span: mc_data::recipes::IngredientSpan) -> SlotDisplayWire {
        let pool = &mc_data::recipes::INGREDIENT_POOL;
        let s = span.start as usize;
        let e = (s + span.len as usize).min(pool.len());
        if span.len == 0 || s >= pool.len() {
            SlotDisplayWire::Empty
        } else if e - s == 1 {
            SlotDisplayWire::Item(pool[s] as i32)
        } else {
            SlotDisplayWire::Composite(pool[s..e].iter().map(|&id| SlotDisplayWire::Item(id as i32)).collect())
        }
    }

    fn span_to_req_items(span: mc_data::recipes::IngredientSpan) -> Option<Vec<i32>> {
        let pool = &mc_data::recipes::INGREDIENT_POOL;
        let s = span.start as usize;
        let e = (s + span.len as usize).min(pool.len());
        if span.len == 0 || s >= e {
            None
        } else {
            Some(pool[s..e].iter().map(|&id| id as i32).collect())
        }
    }

    fn build_recipe_book_entry(recipe_id: i32) -> Option<RecipeBookEntryWire> {
        let craft_table_id = mc_data::items::item_by_name("minecraft:crafting_table")
            .map(|i| i.id as i32)
            .unwrap_or(1);
        let furnace_id = mc_data::items::item_by_name("minecraft:furnace")
            .map(|i| i.id as i32)
            .unwrap_or(craft_table_id);
        let blast_id = mc_data::items::item_by_name("minecraft:blast_furnace")
            .map(|i| i.id as i32)
            .unwrap_or(furnace_id);
        let smoker_id = mc_data::items::item_by_name("minecraft:smoker")
            .map(|i| i.id as i32)
            .unwrap_or(furnace_id);

        let cat_craft = static_registry_protocol_id(
            "minecraft:recipe_book_category",
            "minecraft:crafting_misc",
        )
        .or_else(|| {
            static_registry_protocol_id(
                "minecraft:recipe_book_category",
                "minecraft:crafting_building_blocks",
            )
        })
        .unwrap_or(0);
        let cat_furnace = static_registry_protocol_id(
            "minecraft:recipe_book_category",
            "minecraft:furnace_misc",
        )
        .unwrap_or(cat_craft);
        let cat_blast = static_registry_protocol_id(
            "minecraft:recipe_book_category",
            "minecraft:blast_furnace_misc",
        )
        .unwrap_or(cat_furnace);
        let cat_smoker = static_registry_protocol_id(
            "minecraft:recipe_book_category",
            "minecraft:smoker_food",
        )
        .unwrap_or(cat_furnace);

        if recipe_id < 1 {
            return None;
        }
        let idx0 = (recipe_id - 1) as usize;
        let shaped_len = mc_data::recipes::SHAPED_RECIPES.len();
        let shapeless_len = mc_data::recipes::SHAPELESS_RECIPES.len();
        if idx0 < shaped_len {
            let r = &mc_data::recipes::SHAPED_RECIPES[idx0];
            let w = (r.width as usize).clamp(1, 3);
            let h = (r.height as usize).clamp(1, 3);
            let mut ings = Vec::with_capacity(w * h);
            let mut reqs = Vec::new();
            for row in 0..h {
                for col in 0..w {
                    let span = r.cells[row * w + col];
                    ings.push(Self::span_to_slot_display(span));
                    if let Some(items) = Self::span_to_req_items(span) {
                        reqs.push(items);
                    }
                }
            }
            return Some(RecipeBookEntryWire {
                id: recipe_id,
                display: RecipeDisplayWire::CraftingShaped {
                    width: w as i32,
                    height: h as i32,
                    ingredients: ings,
                    result: SlotDisplayWire::ItemStack {
                        item_id: r.result_item as i32,
                        count: r.result_count.max(1) as i32,
                    },
                    crafting_station: SlotDisplayWire::Item(craft_table_id),
                },
                group: None,
                category_id: cat_craft,
                requirements: if reqs.is_empty() { None } else { Some(reqs) },
                notification: false,
                highlight: false,
            });
        }

        let sl_idx = idx0 - shaped_len;
        if sl_idx < shapeless_len {
            let r = &mc_data::recipes::SHAPELESS_RECIPES[sl_idx];
            let mut ings = Vec::with_capacity(r.len as usize);
            let mut reqs = Vec::new();
            for j in 0..(r.len as usize).min(9) {
                let span = r.ingredients[j];
                ings.push(Self::span_to_slot_display(span));
                if let Some(items) = Self::span_to_req_items(span) {
                    reqs.push(items);
                }
            }
            if ings.is_empty() {
                return None;
            }
            return Some(RecipeBookEntryWire {
                id: recipe_id,
                display: RecipeDisplayWire::CraftingShapeless {
                    ingredients: ings,
                    result: SlotDisplayWire::ItemStack {
                        item_id: r.result_item as i32,
                        count: r.result_count.max(1) as i32,
                    },
                    crafting_station: SlotDisplayWire::Item(craft_table_id),
                },
                group: None,
                category_id: cat_craft,
                requirements: if reqs.is_empty() { None } else { Some(reqs) },
                notification: false,
                highlight: false,
            });
        }

        let ck_idx = sl_idx - shapeless_len;
        let r = mc_data::recipes::COOKING_RECIPES.get(ck_idx)?;
        let (station, cat_id) = match r.kind {
            0 => (furnace_id, cat_furnace),
            1 => (blast_id, cat_blast),
            2 => (smoker_id, cat_smoker),
            _ => return None,
        };
        let reqs = Self::span_to_req_items(r.ingredient).map(|v| vec![v]);
        Some(RecipeBookEntryWire {
            id: recipe_id,
            display: RecipeDisplayWire::Furnace {
                ingredient: Self::span_to_slot_display(r.ingredient),
                fuel: SlotDisplayWire::AnyFuel,
                result: SlotDisplayWire::ItemStack {
                    item_id: r.result_item as i32,
                    count: r.result_count.max(1) as i32,
                },
                crafting_station: SlotDisplayWire::Item(station),
                duration: r.cook_time as i32,
                experience: r.experience,
            },
            group: None,
            category_id: cat_id,
            requirements: reqs,
            notification: false,
            highlight: false,
        })
    }

    fn collect_cooking_inputs(kind: u8) -> Vec<i32> {
        let pool = &mc_data::recipes::INGREDIENT_POOL;
        let mut out: Vec<i32> = mc_data::recipes::COOKING_RECIPES
            .iter()
            .filter(|r| r.kind == kind)
            .flat_map(|r| {
                let s = r.ingredient.start as usize;
                let e = (s + r.ingredient.len as usize).min(pool.len());
                pool[s..e].iter().map(|&id| id as i32)
            })
            .collect();
        out.sort_unstable();
        out.dedup();
        out
    }

    fn send_recipe_book_init(tx: &mpsc::UnboundedSender<Vec<u8>>, settings: RecipeBookSettingsWire) {
        let furnace_inputs = Self::collect_cooking_inputs(mc_data::recipes::COOK_SMELTING);
        let blast_inputs = Self::collect_cooking_inputs(mc_data::recipes::COOK_BLASTING);
        let smoker_inputs = Self::collect_cooking_inputs(mc_data::recipes::COOK_SMOKING);
        let pool = &mc_data::recipes::INGREDIENT_POOL;
        let sc_inputs: Vec<(Vec<i32>, SlotDisplayWire)> = mc_data::recipes::STONECUTTING_RECIPES
            .iter()
            .filter_map(|r| {
                let s = r.ingredient.start as usize;
                let e = (s + r.ingredient.len as usize).min(pool.len());
                if r.ingredient.len == 0 || s >= e {
                    return None;
                }
                let items: Vec<i32> = pool[s..e].iter().map(|&id| id as i32).collect();
                Some((
                    items,
                    SlotDisplayWire::ItemStack {
                        item_id: r.result_item as i32,
                        count: r.result_count.max(1) as i32,
                    },
                ))
            })
            .collect();
        let sc_refs: Vec<(&[i32], SlotDisplayWire)> = sc_inputs
            .iter()
            .map(|(v, d)| (v.as_slice(), d.clone()))
            .collect();

        let _ = tx.send(encode_play_update_recipes(
            &[
                ("minecraft:furnace_input", &furnace_inputs),
                ("minecraft:blast_furnace_input", &blast_inputs),
                ("minecraft:smoker_input", &smoker_inputs),
            ],
            &sc_refs,
        ));
        let _ = tx.send(encode_play_recipe_book_settings(settings));

        let total = mc_data::recipes::SHAPED_RECIPES.len()
            + mc_data::recipes::SHAPELESS_RECIPES.len()
            + mc_data::recipes::COOKING_RECIPES.len();
        let entries: Vec<RecipeBookEntryWire> = (1..=total as i32)
            .filter_map(Self::build_recipe_book_entry)
            .collect();
        if !entries.is_empty() {
            let _ = tx.send(encode_play_recipe_book_add(&entries, true));
        }
    }

    fn handle_place_recipe(
        &mut self,
        handle: PlayerHandle,
        container_id: i32,
        recipe_id: i32,
        use_max_items: bool,
    ) {
        let Some(entry) = Self::build_recipe_book_entry(recipe_id) else {
            return;
        };
        let Some(p) = self.players.get_mut(handle) else {
            return;
        };
        let (grid_w, grid_h) = if container_id == 0 {
            (2usize, 2usize)
        } else if let Some(OpenMenu::CraftingTable {
            container_id: cid, ..
        }) = p.open_menu
        {
            if cid == container_id {
                (3, 3)
            } else {
                return;
            }
        } else {
            return;
        };

        let idx0 = (recipe_id - 1) as usize;
        let shaped_len = mc_data::recipes::SHAPED_RECIPES.len();
        let shapeless_len = mc_data::recipes::SHAPELESS_RECIPES.len();
        let grid_len = grid_w * grid_h;
        let mut required_spans = vec![mc_data::recipes::IngredientSpan { start: 0, len: 0 }; grid_len];
        if idx0 < shaped_len {
            let r = &mc_data::recipes::SHAPED_RECIPES[idx0];
            if (r.width as usize) > grid_w || (r.height as usize) > grid_h {
                let _ = p.tx.send(encode_play_place_ghost_recipe_wire(container_id, &entry.display));
                return;
            }
            for row in 0..r.height as usize {
                for col in 0..r.width as usize {
                    required_spans[row * grid_w + col] = r.cells[row * (r.width as usize) + col];
                }
            }
        } else if idx0 - shaped_len < shapeless_len {
            let r = &mc_data::recipes::SHAPELESS_RECIPES[idx0 - shaped_len];
            if (r.len as usize) > grid_len {
                let _ = p.tx.send(encode_play_place_ghost_recipe_wire(container_id, &entry.display));
                return;
            }
            for j in 0..r.len as usize {
                required_spans[j] = r.ingredients[j];
            }
        } else {
            let _ = p.tx.send(encode_play_place_ghost_recipe_wire(container_id, &entry.display));
            return;
        }

        // Simulate returning current grid items to player storage (slots 9..45), then placing recipe
        let mut sim_inv = p.inventory.clone();
        if container_id == 0 {
            for s in 1..=4 {
                if !sim_inv.slots[s].is_empty() {
                    let st = std::mem::take(&mut sim_inv.slots[s]);
                    sim_inv.give_item(st.item_id, st.count as u32);
                }
            }
        } else if let Some(OpenMenu::CraftingTable { slots, .. }) = &p.open_menu {
            for st in slots.iter().skip(1) {
                if !st.is_empty() {
                    sim_inv.give_item(st.item_id, st.count as u32);
                }
            }
        }

        let mut grid = vec![ItemStack::EMPTY; grid_len];
        let max_sets = if use_max_items { 64u8 } else { 1u8 };
        let mut placed_any = false;
        for set_idx in 0..max_sets {
            let mut candidate_inv = sim_inv.clone();
            let mut set_items = vec![None::<ItemStack>; grid_len];
            let mut ok = true;
            for (gi, span) in required_spans.iter().enumerate() {
                if span.is_empty() {
                    continue;
                }
                let found_slot = (9..45usize).find(|&si| {
                    let st = &candidate_inv.slots[si];
                    !st.is_empty()
                        && span.matches(st.item_id)
                        && (grid[gi].is_empty()
                            || (grid[gi].item_id == st.item_id
                                && grid[gi].count < grid[gi].max_stack_size()))
                });
                if let Some(si) = found_slot {
                    let taken_id = candidate_inv.slots[si].item_id;
                    let taken_comp_added = candidate_inv.slots[si].added_components.clone();
                    let taken_comp_removed = candidate_inv.slots[si].removed_components.clone();
                    if candidate_inv.slots[si].count <= 1 {
                        candidate_inv.slots[si] = ItemStack::EMPTY;
                    } else {
                        candidate_inv.slots[si].count -= 1;
                    }
                    let mut one = ItemStack::new(taken_id, 1);
                    one.added_components = taken_comp_added;
                    one.removed_components = taken_comp_removed;
                    set_items[gi] = Some(one);
                } else {
                    ok = false;
                    break;
                }
            }
            if !ok {
                if set_idx == 0 {
                    let _ = p.tx.send(encode_play_place_ghost_recipe_wire(
                        container_id,
                        &entry.display,
                    ));
                    return;
                }
                break;
            }
            placed_any = true;
            sim_inv = candidate_inv;
            for (gi, maybe_one) in set_items.into_iter().enumerate() {
                if let Some(one) = maybe_one {
                    if grid[gi].is_empty() {
                        grid[gi] = one;
                    } else {
                        grid[gi].count += 1;
                    }
                }
            }
        }
        if !placed_any {
            let _ = p.tx.send(encode_play_place_ghost_recipe_wire(container_id, &entry.display));
            return;
        }

        let grid_ids: Vec<u16> = grid.iter().map(|s| s.item_id).collect();
        let craft_out = match_crafting(grid_w, grid_h, &grid_ids)
            .map(|(id, cnt)| ItemStack::new(id, cnt))
            .unwrap_or(ItemStack::EMPTY);

        p.inventory.slots[9..45].clone_from_slice(&sim_inv.slots[9..45]);
        let sid = p.inventory.next_state_id();
        if container_id == 0 {
            p.inventory.slots[0] = craft_out;
            for (i, st) in grid.into_iter().enumerate() {
                p.inventory.slots[1 + i] = st;
            }
            let _ = p.tx.send(encode_play_container_set_content(
                0,
                sid,
                &p.inventory.slots,
                &p.inventory.carried,
            ));
        } else if let Some(OpenMenu::CraftingTable { ref mut slots, .. }) = p.open_menu {
            slots[0] = craft_out;
            for (i, st) in grid.into_iter().enumerate() {
                slots[1 + i] = st;
            }
            let mut flat = Vec::with_capacity(10 + 36);
            flat.extend_from_slice(slots);
            flat.extend_from_slice(&p.inventory.slots[9..45]);
            let _ = p.tx.send(encode_play_container_set_content(
                container_id,
                sid,
                &flat,
                &p.inventory.carried,
            ));
        }
    }

    fn trigger_explosion_in(
        &mut self,
        dim: DimensionId,
        center: Vec3,
        power: f32,
        fire: bool,
    ) {
        let break_blocks = self.world.gamerules.tnt_explodes();
        let seed = (self.world.game_time as u64)
            .wrapping_mul(6364136223846793005)
            .wrapping_add(0x9E37_79B9_7F4A_7C15);
        let res = {
            let mut dw = self.world.as_dim_world(dim);
            compute_and_apply_explosion(&mut dw, center, power, fire, break_blocks, seed)
        };
        let destroyed_count = res.destroyed_blocks.len() as i32;

        let mut changed: Vec<(BlockPos, BlockStateId)> = res
            .destroyed_blocks
            .iter()
            .map(|(bp, _)| (*bp, BlockStateId::AIR))
            .collect();
        changed.extend(res.fire_blocks.iter().copied());
        self.broadcast_block_changes_in(dim, &changed);

        let particle_id =
            static_registry_protocol_id("minecraft:particle_type", "minecraft:explosion_emitter")
                .unwrap_or(0);
        let sound_id =
            static_registry_protocol_id("minecraft:sound_event", "minecraft:entity.generic.explode")
                .unwrap_or(0);

        let phandles: Vec<PlayerHandle> = self
            .players
            .iter()
            .filter_map(|(h, p)| if p.dimension == dim { Some(h) } else { None })
            .collect();
        let mut dmg_targets = Vec::new();
        for ph in phandles {
            if let Some(p) = self.players.get(ph) {
                let kb_opt = compute_entity_explosion_knockback(center, power, p.pos);
                let kb_vec = kb_opt.map(|(_, v)| v);
                if let Some((dmg, _)) = kb_opt {
                    if dmg > 0.0 {
                        dmg_targets.push((ph, dmg));
                    }
                }
                let pkt = encode_play_explode(
                    center,
                    power,
                    destroyed_count,
                    kb_vec,
                    particle_id,
                    sound_id,
                    &[],
                    true,
                );
                let _ = p.tx.send(pkt);
            }
        }
        for (ph, dmg) in dmg_targets {
            self.damage_player(ph, dmg, "blew up");
        }
    }

    fn execute_extra_command(&mut self, handle: PlayerHandle, action: ExtraCommandAction) -> String {
        let mut block_changes: Vec<(BlockPos, BlockStateId)> = Vec::new();
        let pdim = self
            .players
            .get(handle)
            .map(|p| p.dimension)
            .unwrap_or(DimensionId::Overworld);
        let msg = match action {
            ExtraCommandAction::Reply(s) => s,
            ExtraCommandAction::Fill {
                min,
                max,
                state,
                mode,
            } => {
                let mut count = 0usize;
                for y in min.y..=max.y {
                    for z in min.z..=max.z {
                        for x in min.x..=max.x {
                            let is_shell = x == min.x
                                || x == max.x
                                || y == min.y
                                || y == max.y
                                || z == min.z
                                || z == max.z;
                            let bp = BlockPos::new(x, y, z);
                            let place = match mode {
                                FillMode::Replace { filter } => {
                                    if let Some(f) = filter {
                                        if self.world.get_block_in(pdim, bp).block_name()
                                            != f.block_name()
                                        {
                                            continue;
                                        }
                                    }
                                    state
                                }
                                FillMode::Keep => {
                                    if !self.world.get_block_in(pdim, bp).is_air() {
                                        continue;
                                    }
                                    state
                                }
                                FillMode::Hollow => {
                                    if is_shell { state } else { BlockStateId::AIR }
                                }
                                FillMode::Outline => {
                                    if !is_shell {
                                        continue;
                                    }
                                    state
                                }
                                FillMode::Destroy => state,
                            };
                            if self.world.set_block_and_relight_in(pdim, bp, place).is_some() {
                                block_changes.push((bp, place));
                                count += 1;
                            }
                        }
                    }
                }
                format!("Successfully filled {count} block(s)")
            }
            ExtraCommandAction::Clone {
                src_min,
                src_max,
                dst,
                masked,
            } => {
                let mut buf = Vec::new();
                for y in src_min.y..=src_max.y {
                    for z in src_min.z..=src_max.z {
                        for x in src_min.x..=src_max.x {
                            let st = self.world.get_block_in(pdim, BlockPos::new(x, y, z));
                            if masked && st.is_air() {
                                continue;
                            }
                            buf.push((
                                BlockPos::new(
                                    dst.x + (x - src_min.x),
                                    dst.y + (y - src_min.y),
                                    dst.z + (z - src_min.z),
                                ),
                                st,
                            ));
                        }
                    }
                }
                let count = buf.len();
                for (bp, st) in buf {
                    if self.world.set_block_and_relight_in(pdim, bp, st).is_some() {
                        block_changes.push((bp, st));
                    }
                }
                format!("Successfully cloned {count} block(s)")
            }
            ExtraCommandAction::GameRuleList => {
                let names = self.world.gamerules.list_names();
                format!("Game rules ({}): {}", names.len(), names.join(", "))
            }
            ExtraCommandAction::GameRule { rule, value } => match value {
                None => match self.world.gamerules.get_str(&rule) {
                    Some(v) => format!("Gamerule {rule} is currently set to: {v}"),
                    None => format!("Unknown gamerule: {rule}"),
                },
                Some(v) => match self.world.gamerules.set_from_str(&rule, &v) {
                    Ok(nv) => format!("Gamerule {rule} is now set to: {nv}"),
                    Err(e) => e,
                },
            },
            ExtraCommandAction::ScoreboardObjectivesList => {
                let names: Vec<&str> = self
                    .scoreboard
                    .list_objectives()
                    .iter()
                    .map(|o| o.name.as_str())
                    .collect();
                format!("There are {} objective(s): {}", names.len(), names.join(", "))
            }
            ExtraCommandAction::ScoreboardObjectivesAdd {
                name,
                criteria,
                display_name,
            } => {
                let disp = display_name.unwrap_or_else(|| name.clone());
                match self
                    .scoreboard
                    .add_objective(&name, &criteria, Some(&disp))
                {
                    Ok(_) => {
                        if let Ok(pkt) = encode_play_set_objective(
                            &name,
                            ObjectiveMethod::Add,
                            Some(&text_component(&disp)),
                            ObjectiveRenderType::Integer,
                            None,
                        ) {
                            for (_, p) in self.players.iter() {
                                let _ = p.tx.send(pkt.clone());
                            }
                        }
                        format!("Created new objective [{disp}]")
                    }
                    Err(e) => e,
                }
            }
            ExtraCommandAction::ScoreboardObjectivesRemove { name } => {
                match self.scoreboard.remove_objective(&name) {
                    Ok(_) => {
                        if let Ok(pkt) = encode_play_set_objective(
                            &name,
                            ObjectiveMethod::Remove,
                            None,
                            ObjectiveRenderType::Integer,
                            None,
                        ) {
                            for (_, p) in self.players.iter() {
                                let _ = p.tx.send(pkt.clone());
                            }
                        }
                        format!("Removed objective {name}")
                    }
                    Err(e) => e,
                }
            }
            ExtraCommandAction::ScoreboardObjectivesSetDisplay { slot, objective } => {
                match self
                    .scoreboard
                    .set_display_slot(slot, objective.as_deref())
                {
                    Ok(()) => {
                        let dslot = match slot {
                            0 => DisplaySlot::List,
                            2 => DisplaySlot::BelowName,
                            _ => DisplaySlot::Sidebar,
                        };
                        let pkt = encode_play_set_display_objective(
                            dslot,
                            objective.as_deref().unwrap_or(""),
                        );
                        for (_, p) in self.players.iter() {
                            let _ = p.tx.send(pkt.clone());
                        }
                        format!(
                            "Set display slot {slot} to {}",
                            objective.as_deref().unwrap_or("(cleared)")
                        )
                    }
                    Err(e) => e,
                }
            }
            ExtraCommandAction::ScoreboardPlayersSet {
                target,
                objective,
                score,
            } => match self.scoreboard.set_score(&target, &objective, score) {
                Ok(val) => {
                    if let Ok(pkt) = encode_play_set_score(&target, &objective, val, None, None) {
                        for (_, p) in self.players.iter() {
                            let _ = p.tx.send(pkt.clone());
                        }
                    }
                    format!("Set [{objective}] for {target} to {val}")
                }
                Err(e) => e,
            },
            ExtraCommandAction::ScoreboardPlayersAdd {
                target,
                objective,
                amount,
            } => match self.scoreboard.add_score(&target, &objective, amount) {
                Ok(ns) => {
                    if let Ok(pkt) = encode_play_set_score(&target, &objective, ns, None, None) {
                        for (_, p) in self.players.iter() {
                            let _ = p.tx.send(pkt.clone());
                        }
                    }
                    format!("Added {amount} to [{objective}] for {target} (now {ns})")
                }
                Err(e) => e,
            },
            ExtraCommandAction::ScoreboardPlayersRemove {
                target,
                objective,
                amount,
            } => match self.scoreboard.remove_score(&target, &objective, amount) {
                Ok(ns) => {
                    if let Ok(pkt) = encode_play_set_score(&target, &objective, ns, None, None) {
                        for (_, p) in self.players.iter() {
                            let _ = p.tx.send(pkt.clone());
                        }
                    }
                    format!("Removed {amount} from [{objective}] for {target} (now {ns})")
                }
                Err(e) => e,
            },
            ExtraCommandAction::ScoreboardPlayersReset { target, objective } => {
                let _ = self
                    .scoreboard
                    .reset_score(&target, objective.as_deref());
                let pkt = encode_play_reset_score(&target, objective.as_deref());
                for (_, p) in self.players.iter() {
                    let _ = p.tx.send(pkt.clone());
                }
                format!("Reset score(s) for {target}")
            }
            ExtraCommandAction::ScoreboardPlayersGet { target, objective } => {
                let val = self.scoreboard.get_score(&target, &objective).unwrap_or(0);
                format!("{target} has {val} [{objective}]")
            }
            ExtraCommandAction::TeamList => {
                let names: Vec<&str> = self
                    .scoreboard
                    .list_teams()
                    .iter()
                    .map(|t| t.name.as_str())
                    .collect();
                format!("There are {} team(s): {}", names.len(), names.join(", "))
            }
            ExtraCommandAction::TeamAdd { name, display_name } => {
                let disp = display_name.unwrap_or_else(|| name.clone());
                match self.scoreboard.add_team(&name, Some(&disp)) {
                    Ok(_) => {
                        let params = PlayerTeamParams {
                            display_name: text_component(&disp),
                            player_prefix: text_component(""),
                            player_suffix: text_component(""),
                            name_tag_visibility: TeamVisibility::Always,
                            collision_rule: TeamCollisionRule::Always,
                            color: Some(TeamColor::White),
                            options: 0x03,
                        };
                        if let Ok(pkt) = encode_play_set_player_team_create(&name, &params, &[]) {
                            for (_, p) in self.players.iter() {
                                let _ = p.tx.send(pkt.clone());
                            }
                        }
                        format!("Created team [{disp}]")
                    }
                    Err(e) => e,
                }
            }
            ExtraCommandAction::TeamRemove { name } => {
                match self.scoreboard.remove_team(&name) {
                    Ok(_) => {
                        let pkt = encode_play_set_player_team_remove(&name);
                        for (_, p) in self.players.iter() {
                            let _ = p.tx.send(pkt.clone());
                        }
                        format!("Removed team {name}")
                    }
                    Err(e) => e,
                }
            }
            ExtraCommandAction::TeamJoin { team, member } => {
                match self.scoreboard.join_team(&team, &member) {
                    Ok(()) => {
                        let pkt = encode_play_set_player_team_join(&team, &[member.as_str()]);
                        for (_, p) in self.players.iter() {
                            let _ = p.tx.send(pkt.clone());
                        }
                        format!("Added {member} to team {team}")
                    }
                    Err(e) => e,
                }
            }
            ExtraCommandAction::TeamLeave { member } => {
                if let Some(old_team) = self
                    .scoreboard
                    .team_of_member(&member)
                    .map(|t| t.name.clone())
                {
                    self.scoreboard.leave_team(&member);
                    let pkt = encode_play_set_player_team_leave(&old_team, &[member.as_str()]);
                    for (_, p) in self.players.iter() {
                        let _ = p.tx.send(pkt.clone());
                    }
                    format!("Removed {member} from team {old_team}")
                } else {
                    format!("{member} is not on any team")
                }
            }
            ExtraCommandAction::TeamModifyColor { team, color } => {
                if let Some(t) = self.scoreboard.get_team_mut(&team) {
                    t.color = color;
                    format!("Updated team {team} color")
                } else {
                    format!("Unknown team '{team}'")
                }
            }
            ExtraCommandAction::BossBarList => {
                let ids: Vec<&str> = self
                    .scoreboard
                    .list_bossbars()
                    .iter()
                    .map(|b| b.id.as_str())
                    .collect();
                format!("There are {} bossbar(s): {}", ids.len(), ids.join(", "))
            }
            ExtraCommandAction::BossBarAdd { id, name } => {
                match self.scoreboard.add_bossbar(&id, &name) {
                    Ok(bb) => {
                        let uuid = bb.uuid;
                        if let Ok(pkt) = encode_play_boss_event_add(
                            uuid,
                            &text_component(&name),
                            0.0,
                            BossBarColor::White,
                            BossBarOverlay::Progress,
                            false,
                            false,
                            false,
                        ) {
                            for (_, p) in self.players.iter() {
                                let _ = p.tx.send(pkt.clone());
                            }
                        }
                        format!("Created custom bossbar [{name}]")
                    }
                    Err(e) => e,
                }
            }
            ExtraCommandAction::BossBarRemove { id } => {
                match self.scoreboard.remove_bossbar(&id) {
                    Ok(removed) => {
                        let pkt = encode_play_boss_event_remove(removed.uuid);
                        for (_, p) in self.players.iter() {
                            let _ = p.tx.send(pkt.clone());
                        }
                        format!("Removed custom bossbar [{id}]")
                    }
                    Err(e) => e,
                }
            }
            ExtraCommandAction::BossBarSet { id, property } => {
                let res = match &property {
                    BossBarProperty::Name(n) => self.scoreboard.set_bossbar_name(&id, n),
                    BossBarProperty::Value(v) => self.scoreboard.set_bossbar_value(&id, *v),
                    BossBarProperty::Max(m) => self.scoreboard.set_bossbar_max(&id, *m),
                    BossBarProperty::Visible(vis) => self.scoreboard.set_bossbar_visible(&id, *vis),
                    BossBarProperty::Color(c) => self.scoreboard.set_bossbar_color(&id, *c),
                    BossBarProperty::Overlay(ov) => self.scoreboard.set_bossbar_overlay(&id, *ov),
                };
                match res {
                    Ok(bb) => {
                        let pkt_opt = match property {
                            BossBarProperty::Name(_) => {
                                encode_play_boss_event_update_name(bb.uuid, &text_component(&bb.name)).ok()
                            }
                            BossBarProperty::Value(_) | BossBarProperty::Max(_) => {
                                Some(encode_play_boss_event_update_progress(bb.uuid, bb.progress))
                            }
                            BossBarProperty::Visible(true) => encode_play_boss_event_add(
                                bb.uuid,
                                &text_component(&bb.name),
                                bb.progress,
                                int_to_bossbar_color(bb.color),
                                int_to_bossbar_overlay(bb.overlay),
                                false,
                                false,
                                false,
                            )
                            .ok(),
                            BossBarProperty::Visible(false) => {
                                Some(encode_play_boss_event_remove(bb.uuid))
                            }
                            BossBarProperty::Color(_) | BossBarProperty::Overlay(_) => {
                                Some(encode_play_boss_event_update_style(
                                    bb.uuid,
                                    int_to_bossbar_color(bb.color),
                                    int_to_bossbar_overlay(bb.overlay),
                                ))
                            }
                        };
                        if let Some(pkt) = pkt_opt {
                            for (_, p) in self.players.iter() {
                                let _ = p.tx.send(pkt.clone());
                            }
                        }
                        format!("Updated bossbar {id}")
                    }
                    Err(e) => e,
                }
            }
            ExtraCommandAction::TitleText { slot, text, .. } => {
                let pkt = match slot {
                    TitleSlot::Title => encode_play_set_title_text(&text),
                    TitleSlot::Subtitle => encode_play_set_subtitle_text(&text),
                    TitleSlot::ActionBar => encode_play_set_action_bar_text(&text),
                };
                if let Ok(bytes) = pkt {
                    for (_, p) in self.players.iter() {
                        let _ = p.tx.send(bytes.clone());
                    }
                }
                format!("Showing title '{text}'")
            }
            ExtraCommandAction::TitleClear { reset, .. } => {
                let pkt = encode_play_clear_titles(reset);
                for (_, p) in self.players.iter() {
                    let _ = p.tx.send(pkt.clone());
                }
                "Cleared titles".into()
            }
            ExtraCommandAction::TitleTimes {
                fade_in,
                stay,
                fade_out,
                ..
            } => {
                let pkt = encode_play_set_titles_animation(fade_in, stay, fade_out);
                for (_, p) in self.players.iter() {
                    let _ = p.tx.send(pkt.clone());
                }
                format!("Updated title display times ({fade_in}, {stay}, {fade_out})")
            }
            ExtraCommandAction::ClearInventory {
                target,
                item_id,
                max_count,
            } => {
                let targets = self.resolve_target_players(handle, target.as_deref());
                let mut cleared = 0u32;
                let tcount = targets.len();
                for th in targets {
                    if let Some(p) = self.players.get_mut(th) {
                        let mut rem_cap = max_count.unwrap_or(u32::MAX);
                        for s in p.inventory.slots.iter_mut() {
                            if rem_cap == 0 || s.is_empty() {
                                continue;
                            }
                            if item_id.map_or(true, |id| s.item_id == id) {
                                let take = (s.count as u32).min(rem_cap);
                                s.count = (s.count as u32 - take) as u8;
                                if s.count == 0 {
                                    *s = ItemStack::EMPTY;
                                }
                                cleared += take;
                                rem_cap -= take;
                            }
                        }
                        let sid = p.inventory.next_state_id();
                        let _ = p.tx.send(encode_play_container_set_content(
                            0,
                            sid,
                            &p.inventory.slots,
                            &p.inventory.carried,
                        ));
                    }
                }
                format!("Removed {cleared} item(s) across {tcount} player(s)")
            }
            ExtraCommandAction::SetSpawnpoint { pos, .. } => {
                if let Some(p) = self.players.get_mut(handle) {
                    p.spawnpoint = Some(pos);
                }
                format!("Set spawn point to {}, {}, {}", pos.x, pos.y, pos.z)
            }
            ExtraCommandAction::SetWorldSpawn { pos } => {
                self.world.spawn_pos = pos;
                let pkt = encode_play_set_default_spawn("minecraft:overworld", pos, 0.0, 0.0);
                for (_, p) in self.players.iter() {
                    let _ = p.tx.send(pkt.clone());
                }
                format!("Set the world spawn point to {}, {}, {}", pos.x, pos.y, pos.z)
            }
            ExtraCommandAction::QueryDifficulty => {
                let label = match self.world.difficulty {
                    0 => "Peaceful",
                    1 => "Easy",
                    3 => "Hard",
                    _ => "Normal",
                };
                format!("The difficulty is {label}")
            }
            ExtraCommandAction::SetDifficulty(d) => {
                self.world.difficulty = d.clamp(0, 3);
                let diff = Difficulty::from_id(self.world.difficulty).unwrap_or(Difficulty::Normal);
                let pkt = encode_play_change_difficulty(diff, false);
                for (_, p) in self.players.iter() {
                    let _ = p.tx.send(pkt.clone());
                }
                format!("The difficulty has been set to {diff:?}")
            }
            ExtraCommandAction::Enchant {
                enchantment, level, ..
            } => {
                if let Some(spec) = enchantment_by_id(&enchantment) {
                    let clamped = (level.max(1) as u8).min(spec.max_level);
                    let awarded = self.players.get_mut(handle).and_then(|p| {
                        let name = p.profile.name.clone();
                        p.advancements.check_enchanted_item().map(|a| (name, vec![a]))
                    });
                    if let Some((pname, list)) = awarded {
                        self.announce_advancements(&pname, list);
                    }
                    format!("Applied enchantment {} level {clamped}", spec.id)
                } else {
                    format!("Unknown enchantment: {enchantment}")
                }
            }
            ExtraCommandAction::Advancement {
                grant,
                advancement_id,
                ..
            } => {
                let mut msg_out = String::new();
                if let Some(p) = self.players.get_mut(handle) {
                    if grant {
                        match advancement_id {
                            None => {
                                let n = p.advancements.grant_all();
                                msg_out = format!("Granted {n} advancement(s) to {}", p.profile.name);
                            }
                            Some(id) => {
                                p.advancements.grant_advancement(&id);
                                msg_out = format!("Granted advancement {id} to {}", p.profile.name);
                            }
                        }
                    } else {
                        match advancement_id {
                            None => {
                                let n = p.advancements.revoke_all();
                                msg_out = format!("Revoked {n} advancement(s) from {}", p.profile.name);
                            }
                            Some(id) => {
                                p.advancements.revoke(&id);
                                msg_out = format!("Revoked advancement {id} from {}", p.profile.name);
                            }
                        }
                    }
                }
                msg_out
            }
            ExtraCommandAction::WorldBorderGet => {
                format!("The world border is currently {:.1} blocks wide", self.world_border_size)
            }
            ExtraCommandAction::WorldBorderSet { size_bits } => {
                let new_size = f64::from_bits(size_bits).clamp(1.0, 59_999_968.0);
                self.world_border_size = new_size;
                let pkt = encode_play_set_border_size(new_size);
                for (_, p) in self.players.iter() {
                    let _ = p.tx.send(pkt.clone());
                }
                format!("Set the world border to {new_size:.1} blocks wide")
            }
        };
        self.broadcast_block_changes_in(pdim, &block_changes);
        msg
    }

    fn apply_weather(&mut self, raining: bool, thundering: bool, duration_ticks: i32) {
        self.world.raining = raining;
        self.world.rain_time = duration_ticks;
        self.world.thundering = raining && thundering;
        self.world.thunder_time = duration_ticks;

        let ev_pkt = encode_play_game_event(if raining { 1 } else { 2 }, 0.0);
        let rain_pkt = encode_play_game_event(7, if raining { 1.0 } else { 0.0 });
        let thunder_pkt = encode_play_game_event(8, if raining && thundering { 1.0 } else { 0.0 });
        for (_, p) in self.players.iter() {
            let _ = p.tx.send(ev_pkt.clone());
            let _ = p.tx.send(rain_pkt.clone());
            let _ = p.tx.send(thunder_pkt.clone());
        }
    }

    fn alloc_entity_id(&mut self) -> i32 {
        let id = self.next_entity_id;
        self.next_entity_id += 1;
        id
    }

    fn resolve_target_players(
        &self,
        sender: PlayerHandle,
        spec: Option<&str>,
    ) -> Vec<PlayerHandle> {
        let Some(raw) = spec else {
            return vec![sender];
        };
        let sel = match parse_target_selector(raw) {
            Ok(s) => s,
            Err(_) => return Vec::new(),
        };
        let (sender_eid, origin) = self
            .players
            .get(sender)
            .map(|p| (Some(p.entity_id), p.pos))
            .unwrap_or((None, Vec3::ZERO));
        let candidates: Vec<SelectorCandidate> = self
            .players
            .iter()
            .map(|(_, p)| SelectorCandidate {
                entity_id: p.entity_id,
                name: p.profile.name.clone(),
                entity_type: "minecraft:player".into(),
                pos: p.pos,
                is_player: true,
                gamemode: Some(p.gamemode),
                tags: Vec::new(),
            })
            .collect();
        let ctx = SelectorContext {
            sender_eid,
            origin,
            seed: self.world.game_time as u64,
        };
        let matched = resolve_selector(&sel, &ctx, &candidates);
        matched
            .into_iter()
            .filter_map(|c| {
                self.players
                    .iter()
                    .find_map(|(h, p)| if p.entity_id == c.entity_id { Some(h) } else { None })
            })
            .collect()
    }

    fn resolve_target_entity_ids(&self, sender: PlayerHandle, raw: &str) -> Vec<i32> {
        let Ok(sel) = parse_target_selector(raw) else {
            return Vec::new();
        };
        let (sender_eid, origin) = self
            .players
            .get(sender)
            .map(|p| (Some(p.entity_id), p.pos))
            .unwrap_or((None, Vec3::ZERO));
        let mut candidates: Vec<SelectorCandidate> = self
            .players
            .iter()
            .map(|(_, p)| SelectorCandidate {
                entity_id: p.entity_id,
                name: p.profile.name.clone(),
                entity_type: "minecraft:player".into(),
                pos: p.pos,
                is_player: true,
                gamemode: Some(p.gamemode),
                tags: Vec::new(),
            })
            .collect();
        for (_, e) in self.entities.iter() {
            let (ename, etype) = match &e.kind {
                EntityKind::Mob { type_name, .. } => (type_name.clone(), type_name.clone()),
                EntityKind::Item { .. } => ("Item".into(), "minecraft:item".into()),
                EntityKind::FallingBlock { .. } => ("Falling Block".into(), "minecraft:falling_block".into()),
                EntityKind::Projectile { kind_name, .. } => (kind_name.clone(), kind_name.clone()),
            };
            candidates.push(SelectorCandidate {
                entity_id: e.entity_id,
                name: ename,
                entity_type: etype,
                pos: e.pos,
                is_player: false,
                gamemode: None,
                tags: Vec::new(),
            });
        }
        let ctx = SelectorContext {
            sender_eid,
            origin,
            seed: self.world.game_time as u64,
        };
        resolve_selector(&sel, &ctx, &candidates)
            .into_iter()
            .map(|c| c.entity_id)
            .collect()
    }

    fn mob_effect_name_by_proto_id(id: i32) -> Option<&'static str> {
        const BEACON_EFFECTS: [&str; 6] = [
            "minecraft:speed",
            "minecraft:haste",
            "minecraft:resistance",
            "minecraft:jump_boost",
            "minecraft:strength",
            "minecraft:regeneration",
        ];
        BEACON_EFFECTS.into_iter().find(|&name| {
            static_registry_protocol_id("minecraft:mob_effect", name) == Some(id)
        })
    }

    fn spawn_world_entity_in(
        &mut self,
        dim: DimensionId,
        ent: WorldEntity,
    ) -> Handle<WorldEntity> {
        let add_pkt = encode_play_add_entity(
            ent.entity_id,
            ent.uuid,
            ent.entity_type_id,
            ent.pos,
            ent.vel,
            ent.pitch,
            ent.yaw,
            ent.yaw,
            ent.add_entity_data_field(),
        );
        let meta_pkt = match &ent.kind {
            EntityKind::Item { stack, .. } => Some(encode_play_set_entity_data(
                ent.entity_id,
                &[EntityDataValue::ItemStack(8, stack.clone())],
            )),
            EntityKind::Mob { health, .. } => Some(encode_play_set_entity_data(
                ent.entity_id,
                &[EntityDataValue::Float(9, *health)],
            )),
            EntityKind::FallingBlock { .. } | EntityKind::Projectile { .. } => None,
        };
        for (_, p) in self.players.iter() {
            if p.dimension == dim {
                let _ = p.tx.send(add_pkt.clone());
                if let Some(ref mp) = meta_pkt {
                    let _ = p.tx.send(mp.clone());
                }
            }
        }
        self.entity_dims.insert(ent.entity_id, dim);
        self.entities.insert(ent)
    }

    fn broadcast_block_changes_in(
        &mut self,
        dim: DimensionId,
        changes: &[(BlockPos, BlockStateId)],
    ) {
        if changes.is_empty() {
            return;
        }
        let mut combined_light = DirtyLightSections::default();
        for &(pos, state) in changes {
            let dirty = self.world.relight_block_in(dim, pos);
            for (cp, (sm, bm)) in dirty.chunks {
                let entry = combined_light.chunks.entry(cp).or_insert((0, 0));
                entry.0 |= sm;
                entry.1 |= bm;
            }
            let block_pkt = encode_play_block_update(pos, state.0);
            let bcp = pos.chunk_pos();
            for (_, p) in self.players.iter() {
                if p.dimension == dim && p.loaded_chunks.contains(&bcp) {
                    let _ = p.tx.send(block_pkt.clone());
                }
            }
        }
        for (&cp, &(sky_mask, block_mask)) in &combined_light.chunks {
            if sky_mask == 0 && block_mask == 0 {
                continue;
            }
            if let Some(chunk) = self.world.get_chunk_in(dim, cp) {
                let lpkt = encode_play_light_update(chunk, sky_mask, block_mask);
                for (_, p) in self.players.iter() {
                    if p.dimension == dim && p.loaded_chunks.contains(&cp) {
                        let _ = p.tx.send(lpkt.clone());
                    }
                }
            }
        }
    }

    fn player_flags_byte(p: &PlayerEntity) -> i8 {
        let mut flags = 0u8;
        if p.fire_ticks > 0 {
            flags |= 0x01;
        }
        if p.is_sneaking {
            flags |= 0x02;
        }
        if p.is_sprinting {
            flags |= 0x08;
        }
        if p.is_swimming {
            flags |= 0x10;
        }
        if p.effects.iter().any(|e| e.name == "minecraft:invisibility") {
            flags |= 0x20;
        }
        if p.is_fall_flying {
            flags |= 0x80;
        }
        flags as i8
    }

    fn build_player_attributes_pkt(p: &PlayerEntity) -> Vec<u8> {
        Self::build_player_attributes_for(p.entity_id, &p.effects, &p.inventory)
    }

    fn build_player_attributes_for(
        entity_id: i32,
        effects: &[ActiveEffect],
        inventory: &PlayerInventory,
    ) -> Vec<u8> {
        let mut attrs = Vec::new();
        if let Some(id) = static_registry_protocol_id("minecraft:attribute", "minecraft:max_health") {
            let bonus: f64 = effects
                .iter()
                .filter(|e| e.name == "minecraft:health_boost")
                .map(|e| 4.0 * (e.amplifier + 1) as f64)
                .sum();
            attrs.push(AttributeSnapshotWire {
                attribute_id: id,
                base: 20.0 + bonus,
                modifiers: Vec::new(),
            });
        }
        if let Some(id) =
            static_registry_protocol_id("minecraft:attribute", "minecraft:movement_speed")
        {
            let mut mult = 1.0_f64;
            for e in effects {
                if e.name == "minecraft:speed" {
                    mult *= 1.0 + 0.2 * (e.amplifier + 1) as f64;
                } else if e.name == "minecraft:slowness" {
                    mult *= (1.0 - 0.15 * (e.amplifier + 1) as f64).max(0.0);
                }
            }
            attrs.push(AttributeSnapshotWire {
                attribute_id: id,
                base: 0.1 * mult,
                modifiers: Vec::new(),
            });
        }
        if let Some(id) = static_registry_protocol_id("minecraft:attribute", "minecraft:armor") {
            let mut armor = 0.0_f64;
            for slot in 5..=8 {
                if !inventory.slots[slot].is_empty() {
                    armor += item_combat_stats(inventory.slots[slot].item_id).armor as f64;
                }
            }
            attrs.push(AttributeSnapshotWire {
                attribute_id: id,
                base: armor,
                modifiers: Vec::new(),
            });
        }
        if let Some(id) =
            static_registry_protocol_id("minecraft:attribute", "minecraft:attack_damage")
        {
            attrs.push(AttributeSnapshotWire {
                attribute_id: id,
                base: 1.0,
                modifiers: Vec::new(),
            });
        }
        encode_play_update_attributes(entity_id, &attrs)
    }

    fn player_equipment_pairs(p: &PlayerEntity) -> Vec<(EquipmentSlot, ItemStack)> {
        vec![
            (EquipmentSlot::MainHand, p.inventory.held_item().clone()),
            (EquipmentSlot::OffHand, p.inventory.offhand_item().clone()),
            (EquipmentSlot::Head, p.inventory.slots[5].clone()),
            (EquipmentSlot::Chest, p.inventory.slots[6].clone()),
            (EquipmentSlot::Legs, p.inventory.slots[7].clone()),
            (EquipmentSlot::Feet, p.inventory.slots[8].clone()),
        ]
    }

    fn apply_item_durability(stack: &mut ItemStack, uses: i32, seed: u64) -> bool {
        if stack.is_empty() || uses <= 0 {
            return false;
        }
        let max_dmg = item_combat_stats(stack.item_id).max_damage as i32;
        if max_dmg <= 0 {
            return false;
        }
        let enchants = read_item_enchantments(stack);
        let unbreaking = enchants
            .iter()
            .find(|(n, _)| n == "minecraft:unbreaking")
            .map(|(_, l)| *l as u64)
            .unwrap_or(0);
        let mut applied = 0i32;
        for i in 0..uses as u64 {
            let h = seed
                .wrapping_add(i)
                .wrapping_mul(6364136223846793005)
                .wrapping_add(0x9E37_79B9_7F4A_7C15);
            if unbreaking == 0 || (h % (unbreaking + 1)) == 0 {
                applied += 1;
            }
        }
        if applied == 0 {
            return false;
        }
        let new_dmg = item_damage(stack) + applied;
        if new_dmg >= max_dmg {
            *stack = ItemStack::EMPTY;
            true
        } else {
            set_item_damage(stack, new_dmg);
            false
        }
    }

    fn give_player_effect(
        &mut self,
        handle: PlayerHandle,
        effect_name: &str,
        duration_ticks: i32,
        amplifier: i32,
    ) -> Result<(), String> {
        let Some(effect_id) = static_registry_protocol_id("minecraft:mob_effect", effect_name)
        else {
            return Err(format!("Unknown mob effect: {effect_name}"));
        };
        if effect_name == "minecraft:instant_health" {
            if let Some(p) = self.players.get_mut(handle) {
                let heal = (4 << amplifier.clamp(0, 5)) as f32;
                p.health = (p.health + heal).min(20.0);
                let _ = p.tx.send(encode_play_set_health(p.health, p.food, p.saturation));
            }
            return Ok(());
        }
        if effect_name == "minecraft:instant_damage" {
            let dmg = (6 << amplifier.clamp(0, 5)) as f32;
            self.damage_player(handle, dmg, "was killed by magic");
            return Ok(());
        }
        if let Some(p) = self.players.get_mut(handle) {
            if let Some(existing) = p.effects.iter_mut().find(|e| e.effect_id == effect_id) {
                existing.amplifier = existing.amplifier.max(amplifier);
                existing.duration = existing.duration.max(duration_ticks);
            } else {
                p.effects.push(ActiveEffect {
                    effect_id,
                    name: effect_name.to_string(),
                    amplifier,
                    duration: duration_ticks,
                });
            }
            let _ = p.tx.send(encode_play_update_mob_effect(
                p.entity_id,
                effect_id,
                amplifier,
                duration_ticks,
                0x06, // visible | show_icon
            ));
            let _ = p.tx.send(Self::build_player_attributes_pkt(p));
        }
        Ok(())
    }

    fn clear_player_effects(&mut self, handle: PlayerHandle) -> usize {
        let Some(p) = self.players.get_mut(handle) else {
            return 0;
        };
        let removed: Vec<ActiveEffect> = std::mem::take(&mut p.effects);
        let n = removed.len();
        for ef in removed {
            let _ = p
                .tx
                .send(encode_play_remove_mob_effect(p.entity_id, ef.effect_id));
        }
        n
    }

    fn tick_scheduled_and_entities(&mut self) {
        let now = self.world.game_time as u64;

        // 1. Deterministic scheduled block ticks per dimension (buttons, torches, repeaters, fluids, dispensers, falling blocks)
        for dim in [DimensionId::Overworld, DimensionId::Nether, DimensionId::End] {
            let idx = dim_index(dim);
            let due = self.dim_schedulers[idx].drain_due(now);
            if due.is_empty() {
                continue;
            }
            let mut all_block_changes = Vec::new();
            let mut falling_spawns = Vec::new();
            let mut dispenser_fires = Vec::new();
            for tick in due {
                if tick.kind == ScheduledTickKind::DispenserFire {
                    dispenser_fires.push(tick.pos);
                    continue;
                }
                let (changes, falling) = {
                    let mut dw = self.world.as_dim_world(dim);
                    execute_scheduled_tick_ex(
                        &mut dw,
                        &mut self.dim_schedulers[idx],
                        now,
                        tick,
                        dim == DimensionId::Nether,
                    )
                };
                all_block_changes.extend(changes);
                if let Some(fb) = falling {
                    falling_spawns.push(fb);
                }
            }
            self.broadcast_block_changes_in(dim, &all_block_changes);
            for dpos in dispenser_fires {
                self.execute_dispenser_fire_in(dim, dpos, now);
            }
            for (pos, state) in falling_spawns {
                let eid = self.alloc_entity_id();
                let ent = WorldEntity::spawn_falling_block(eid, pos, state);
                self.spawn_world_entity_in(dim, ent);
            }
        }

        // 2. Step physics & AI for all live world entities (Items, FallingBlocks, Mobs)
        let handles: Vec<Handle<WorldEntity>> = self.entities.iter().map(|(h, _)| h).collect();
        let mut to_remove: Vec<(Handle<WorldEntity>, DimensionId, i32)> = Vec::new();
        let mut landed_blocks: Vec<(DimensionId, BlockPos, BlockStateId)> = Vec::new();
        let mut projectile_hits: Vec<(DimensionId, Vec3, String, i32, f32)> = Vec::new();
        let mut moved_pkts: Vec<(DimensionId, Vec<u8>)> = Vec::new();

        for h in handles {
            let Some(eid) = self.entities.get(h).map(|e| e.entity_id) else {
                continue;
            };
            let edim = self.entity_dim(eid);
            let Some(ent) = self.entities.get_mut(h) else {
                continue;
            };
            let outcome = {
                let mut dw = self.world.as_dim_world(edim);
                ent.tick(&mut dw, now)
            };
            match outcome {
                EntityTickOutcome::Despawn => {
                    to_remove.push((h, edim, ent.entity_id));
                }
                EntityTickOutcome::LandedFallingBlock { pos, state } => {
                    to_remove.push((h, edim, ent.entity_id));
                    landed_blocks.push((edim, pos, state));
                }
                EntityTickOutcome::ProjectileHit {
                    hit_pos,
                    kind_name,
                    owner_eid,
                    damage,
                } => {
                    to_remove.push((h, edim, ent.entity_id));
                    projectile_hits.push((edim, hit_pos, kind_name, owner_eid, damage));
                }
                EntityTickOutcome::Alive { moved } => {
                    if moved {
                        moved_pkts.push((
                            edim,
                            encode_play_entity_position_sync(
                                ent.entity_id,
                                ent.pos,
                                ent.yaw,
                                ent.pitch,
                                ent.on_ground,
                            ),
                        ));
                    }
                }
            }
        }

        // Broadcast moved entities scoped to matching dimension
        if !moved_pkts.is_empty() {
            for (_, p) in self.players.iter() {
                for (edim, pkt) in &moved_pkts {
                    if p.dimension == *edim {
                        let _ = p.tx.send(pkt.clone());
                    }
                }
            }
        }

        // 3. Automatic ItemEntity pickup by nearby players in the same dimension
        let item_handles: Vec<Handle<WorldEntity>> = self
            .entities
            .iter()
            .filter_map(|(h, e)| match &e.kind {
                EntityKind::Item { pickup_delay: 0, .. } => Some(h),
                _ => None,
            })
            .collect();

        for ih in item_handles {
            if to_remove.iter().any(|(rh, _, _)| *rh == ih) {
                continue;
            }
            let Some(ent) = self.entities.get(ih) else {
                continue;
            };
            let item_pos = ent.pos;
            let item_eid = ent.entity_id;
            let edim = self.entity_dim(item_eid);
            let EntityKind::Item { ref stack, .. } = ent.kind else {
                continue;
            };
            let stack_clone = stack.clone();

            // Find closest player in same dimension within 1.5 blocks
            let mut picker: Option<PlayerHandle> = None;
            for (ph, p) in self.players.iter() {
                if p.dimension != edim {
                    continue;
                }
                let dx = p.pos.x - item_pos.x;
                let dy = (p.pos.y + 0.5) - item_pos.y;
                let dz = p.pos.z - item_pos.z;
                if dx * dx + dy * dy + dz * dz <= 2.25 {
                    picker = Some(ph);
                    break;
                }
            }
            if let Some(ph) = picker {
                if let Some(p) = self.players.get_mut(ph) {
                    let changed = p
                        .inventory
                        .give_item(stack_clone.item_id, stack_clone.count as u32);
                    if !changed.is_empty() {
                        let p_eid = p.entity_id;
                        let pname = p.profile.name.clone();
                        let awarded = item_by_id(stack_clone.item_id)
                            .map(|i| p.advancements.check_item_obtained(i.name))
                            .unwrap_or_default();
                        for (slot_idx, st) in changed {
                            let sid = p.inventory.next_state_id();
                            let _ = p
                                .tx
                                .send(encode_play_container_set_slot(0, sid, slot_idx, &st));
                        }
                        let take_pkt =
                            encode_play_take_item_entity(item_eid, p_eid, stack_clone.count as i32);
                        for (_, other) in self.players.iter() {
                            if other.dimension == edim {
                                let _ = other.tx.send(take_pkt.clone());
                            }
                        }
                        to_remove.push((ih, edim, item_eid));
                        if !awarded.is_empty() {
                            self.announce_advancements(&pname, awarded);
                        }
                    }
                }
            }
        }

        // Remove despawned / picked-up / landed entities per dimension
        if !to_remove.is_empty() {
            let mut rm_by_dim: [Vec<i32>; 3] = [Vec::new(), Vec::new(), Vec::new()];
            for (h, edim, _) in to_remove {
                if let Some(eid) = self.remove_world_entity(h) {
                    rm_by_dim[dim_index(edim)].push(eid);
                }
            }
            for dim in [DimensionId::Overworld, DimensionId::Nether, DimensionId::End] {
                let ids = &rm_by_dim[dim_index(dim)];
                if !ids.is_empty() {
                    let rm_pkt = encode_play_remove_entities(ids);
                    for (_, p) in self.players.iter() {
                        if p.dimension == dim {
                            let _ = p.tx.send(rm_pkt.clone());
                        }
                    }
                }
            }
        }

        // Solidify landed FallingBlocks and propagate neighbor updates in matching dimension
        if !landed_blocks.is_empty() {
            let mut by_dim: [Vec<(BlockPos, BlockStateId)>; 3] = [Vec::new(), Vec::new(), Vec::new()];
            for (edim, pos, state) in landed_blocks {
                by_dim[dim_index(edim)].push((pos, state));
            }
            for dim in [DimensionId::Overworld, DimensionId::Nether, DimensionId::End] {
                let list = std::mem::take(&mut by_dim[dim_index(dim)]);
                if list.is_empty() {
                    continue;
                }
                let mut placed_changes = Vec::new();
                let mut seeds = Vec::new();
                for (pos, state) in list {
                    if self.world.set_block_and_relight_in(dim, pos, state).is_some() {
                        placed_changes.push((pos, state));
                        seeds.push(pos);
                    }
                }
                {
                    let mut dw = self.world.as_dim_world(dim);
                    placed_changes.extend(propagate_neighbor_updates_ex(
                        &mut dw,
                        &mut self.dim_schedulers[dim_index(dim)],
                        now,
                        &seeds,
                        dim == DimensionId::Nether,
                    ));
                }
                self.broadcast_block_changes_in(dim, &placed_changes);
            }
        }

        // Resolve projectile impacts (Ender Pearl teleport + Arrow/Snowball mob hits)
        for (edim, hit_pos, kind_name, owner_eid, damage) in projectile_hits {
            if kind_name == "minecraft:ender_pearl" {
                let owner_h = self.players.iter().find_map(|(ph, p)| {
                    if p.entity_id == owner_eid && p.dimension == edim {
                        Some(ph)
                    } else {
                        None
                    }
                });
                if let Some(oh) = owner_h {
                    let tp_pos = Vec3::new(hit_pos.x, hit_pos.y + 0.1, hit_pos.z);
                    let mut sync_pkt = None;
                    if let Some(p) = self.players.get_mut(oh) {
                        p.pos = tp_pos;
                        p.fall_distance = 0.0;
                        let tp_id = p.next_teleport_id;
                        p.next_teleport_id += 1;
                        let _ = p.tx.send(encode_play_player_position(
                            tp_id,
                            tp_pos,
                            Vec3::ZERO,
                            p.yaw,
                            p.pitch,
                            0,
                        ));
                        let bp = BlockPos::new(
                            tp_pos.x.floor() as i32,
                            tp_pos.y.floor() as i32,
                            tp_pos.z.floor() as i32,
                        );
                        let _ = p.tx.send(encode_play_level_event(2003, bp, 0, false));
                        stream_chunks_for_player(p, &mut self.dim_tickets);
                        sync_pkt = Some(encode_play_entity_position_sync(
                            p.entity_id,
                            p.pos,
                            p.yaw,
                            p.pitch,
                            true,
                        ));
                    }
                    if let Some(sp) = sync_pkt {
                        for (ph, other) in self.players.iter() {
                            if ph != oh && other.dimension == edim {
                                let _ = other.tx.send(sp.clone());
                            }
                        }
                    }
                    self.damage_player(oh, 5.0, "hit the ground too hard");
                }
            } else if damage > 0.0 {
                // Check mobs in same dimension within 2.5 blocks of arrow impact
                let hit_mob = self.entities.iter().find_map(|(eh, e)| {
                    if self.entity_dim(e.entity_id) == edim && matches!(e.kind, EntityKind::Mob { .. })
                    {
                        let d2 = (e.pos.x - hit_pos.x).powi(2)
                            + (e.pos.y + 0.9 - hit_pos.y).powi(2)
                            + (e.pos.z - hit_pos.z).powi(2);
                        if d2 <= 6.25 { Some(eh) } else { None }
                    } else {
                        None
                    }
                });
                if let Some(mh) = hit_mob {
                    let mut died_info: Option<(i32, String)> = None;
                    if let Some(ent) = self.entities.get_mut(mh) {
                        if let EntityKind::Mob {
                            ref type_name,
                            ref mut health,
                            ..
                        } = ent.kind
                        {
                            *health = (*health - damage).max(0.0);
                            if *health <= 0.0 {
                                died_info = Some((ent.entity_id, type_name.clone()));
                            }
                        }
                    }
                    if let Some((eid, mtype)) = died_info {
                        self.remove_world_entity(mh);
                        let rm = encode_play_remove_entities(&[eid]);
                        for (_, p) in self.players.iter() {
                            if p.dimension == edim {
                                let _ = p.tx.send(rm.clone());
                            }
                        }
                        let killer_h = self
                            .players
                            .iter()
                            .find_map(|(ph, p)| if p.entity_id == owner_eid { Some(ph) } else { None });
                        if let Some(oh) = killer_h {
                            self.award_player_advancements(oh, |adv| adv.check_entity_killed(&mtype));
                        }
                    }
                } else if let Some(w_idx) = self.wither_bosses.iter().position(|w| {
                    self.entity_dim(w.entity_id) == edim && w.pos.distance_to_sqr(hit_pos) <= 12.25
                }) {
                    self.apply_wither_damage(w_idx, damage);
                } else if edim == DimensionId::End {
                    let crystal_eid = self.dragon_fight.as_ref().and_then(|f| {
                        f.crystals.iter().find_map(|c| {
                            if c.alive && c.pos.distance_to_sqr(hit_pos) <= 9.0 {
                                Some(c.entity_id)
                            } else {
                                None
                            }
                        })
                    });
                    if let Some(ceid) = crystal_eid {
                        self.destroy_end_crystal(ceid);
                    } else {
                        let dragon_hit = self.dragon_fight.as_ref().and_then(|f| {
                            if !f.dragon_killed && f.pos.distance_to_sqr(hit_pos) <= 36.0 {
                                f.dragon_eid
                            } else {
                                None
                            }
                        });
                        if let Some(deid) = dragon_hit {
                            self.apply_dragon_damage(deid, damage);
                        }
                    }
                }
            }
        }

        // 4. Tick all loaded furnace block entities across all dimensions (smelting, fuel, lit state, viewer sync)
        let furnace_updates = self.world.tick_furnaces_all_dims();
        let mut lit_changes: Vec<(DimensionId, BlockPos, BlockStateId)> = Vec::new();
        for (dim, pos, res, data) in furnace_updates {
            if let Some(now_lit) = res.lit_changed_to {
                let st = self.world.get_block_in(dim, pos);
                let beh = block_behavior(st.0);
                if beh.is_lit() != now_lit {
                    if let Some(toggled) = beh.toggled_lit() {
                        let ns = BlockStateId(toggled);
                        if self.world.set_block_and_relight_in(dim, pos, ns).is_some() {
                            lit_changes.push((dim, pos, ns));
                        }
                    }
                }
            }
            if res.data_changed {
                for (_, p) in self.players.iter() {
                    if p.dimension == dim {
                        if let Some(OpenMenu::Furnace {
                            container_id,
                            pos: fpos,
                        }) = &p.open_menu
                        {
                            if *fpos == pos {
                                for (idx, &val) in data.iter().enumerate() {
                                    let _ = p.tx.send(encode_play_container_set_data(
                                        *container_id,
                                        idx as i16,
                                        val,
                                    ));
                                }
                            }
                        }
                    }
                }
            }
            if res.slots_changed {
                self.sync_open_block_container_in(dim, pos);
            }
        }
        for dim in [DimensionId::Overworld, DimensionId::Nether, DimensionId::End] {
            let dim_ch: Vec<(BlockPos, BlockStateId)> = lit_changes
                .iter()
                .filter_map(|&(d, p, s)| if d == dim { Some((p, s)) } else { None })
                .collect();
            self.broadcast_block_changes_in(dim, &dim_ch);
        }

        // 5. Tick all loaded hoppers & brewing stands across all dimensions and sync modified container viewers
        let hopper_modified = self.world.tick_hoppers_all_dims();
        for (dim, pos) in hopper_modified {
            self.sync_open_block_container_in(dim, pos);
        }

        let brew_updates = self.world.tick_brewing_stands_all_dims();
        let mut brew_winners = Vec::new();
        for (dim, pos, brew_time, fuel, slots_changed) in brew_updates {
            for (ph, p) in self.players.iter() {
                if p.dimension == dim {
                    if let Some(OpenMenu::Workstation(WorkstationMenu::BrewingStand {
                        container_id,
                        pos: bpos,
                    })) = &p.open_menu
                    {
                        if *bpos == pos {
                            let _ = p.tx.send(encode_play_container_set_data(*container_id, 0, brew_time));
                            let _ = p.tx.send(encode_play_container_set_data(*container_id, 1, fuel as i16));
                            if slots_changed && brew_time == 0 {
                                brew_winners.push(ph);
                            }
                        }
                    }
                }
            }
            if slots_changed {
                self.sync_open_block_container_in(dim, pos);
            }
        }
        for ph in brew_winners {
            self.award_player_advancements(ph, |adv| adv.check_brewed_potion());
        }

        // 5b-cmd. Execute any newly-powered or repeating command blocks across all dimensions
        self.tick_command_blocks(now);

        // 5b. Tick Jukeboxes & Beacon pyramids (every 80 ticks aura pulse + sky check)
        let beacon_pulses = self.world.tick_jukeboxes_and_beacons();
        let mut beacon_effects: Vec<(PlayerHandle, &'static str, i32, i32)> = Vec::new();
        for (bdim, bpos, lvl, pri_opt, sec_opt) in beacon_pulses {
            let bstate = mc_world::BeaconState {
                levels: lvl as u8,
                primary_effect: pri_opt,
                secondary_effect: sec_opt,
            };
            let range2 = bstate.effect_range_blocks().powi(2);
            let center = Vec3::new(bpos.x as f64 + 0.5, bpos.y as f64 + 0.5, bpos.z as f64 + 0.5);
            for (ename, dur, amp) in bstate.active_effects() {
                let static_name = Self::mob_effect_name_by_proto_id(
                    static_registry_protocol_id("minecraft:mob_effect", ename).unwrap_or(-1),
                );
                if let Some(sname) = static_name {
                    for (ph, p) in self.players.iter() {
                        if !p.dead && p.dimension == bdim && p.pos.distance_to_sqr(center) <= range2 {
                            beacon_effects.push((ph, sname, dur, amp));
                        }
                    }
                }
            }
        }
        for (ph, ename, dur, amp) in beacon_effects {
            let _ = self.give_player_effect(ph, ename, dur, amp);
        }

        // 5c. Tick player shield cooldowns and Fishing bobbers
        for (_, p) in self.players.iter_mut() {
            if p.shield_cooldown_ticks > 0 {
                p.shield_cooldown_ticks -= 1;
            }
        }
        let world_mut = &mut self.world;
        let bites = self.fishing.tick(|bpos| {
            let bp = BlockPos::new(bpos.x.floor() as i32, bpos.y.floor() as i32, bpos.z.floor() as i32);
            world_mut.get_block(bp).is_fluid_block()
        });
        for (owner_eid, _bpos) in bites {
            if let Some((_, p)) = self.players.iter().find(|(_, pl)| pl.entity_id == owner_eid) {
                if let Ok(pkt) = encode_play_set_action_bar_text("Fish biting! Reel in now!") {
                    let _ = p.tx.send(pkt);
                }
            }
        }

        // 5d. Tick Ender Dragon Fight when players are in The End
        let end_players: Vec<(i32, Vec3)> = self
            .players
            .iter()
            .filter(|(_, p)| !p.dead && p.dimension == DimensionId::End)
            .map(|(_, p)| (p.entity_id, p.pos))
            .collect();
        if !end_players.is_empty() {
            let d_act = if let Some(ref mut fight) = self.dragon_fight {
                Some((
                    fight.tick(&end_players, now),
                    fight.boss_progress(),
                    fight.dragon_eid,
                    fight.pos,
                    fight.yaw,
                    fight.dragon_killed,
                ))
            } else {
                None
            };
            if let Some((act, dprog, deid_opt, dpos, dyaw, killed)) = d_act {
                let d_uuid = self.dragon_boss_uuid;
                let sync_pkt = if !killed {
                    deid_opt.map(|deid| encode_play_entity_position_sync(deid, dpos, dyaw, 0.0, false))
                } else {
                    None
                };
                for (_, p) in self.players.iter() {
                    if p.dimension == DimensionId::End {
                        let _ = p.tx.send(encode_play_boss_event_update_progress(d_uuid, dprog));
                        if let Some(ref sp) = sync_pkt {
                            let _ = p.tx.send(sp.clone());
                        }
                    }
                }
                match act {
                    DragonAction::Fireball { origin, target } => {
                        let dx = target.x - origin.x;
                        let dy = target.y - origin.y;
                        let dz = target.z - origin.z;
                        let hd = (dx * dx + dz * dz).sqrt().max(0.001);
                        let yaw = (-dx).atan2(dz).to_degrees() as f32;
                        let pitch = (-dy.atan2(hd)).to_degrees() as f32;
                        let deid = self.dragon_fight.as_ref().and_then(|f| f.dragon_eid).unwrap_or(0);
                        let eid = self.alloc_entity_id();
                        if let Some(fb) = WorldEntity::spawn_projectile(
                            eid,
                            "minecraft:dragon_fireball",
                            deid,
                            origin,
                            yaw,
                            pitch,
                            1.2,
                            6.0,
                        ) {
                            self.spawn_world_entity_in(DimensionId::End, fb);
                        }
                    }
                    DragonAction::Defeated {
                        xp_reward,
                        exit_portal_blocks,
                        ..
                    } => {
                        {
                            let mut dw = self.world.as_dim_world(DimensionId::End);
                            for (bp, st) in exit_portal_blocks {
                                dw.set_block_state(bp, st);
                            }
                        }
                        let rm_bar = encode_play_boss_event_remove(d_uuid);
                        for (_, p) in self.players.iter_mut() {
                            let _ = p.tx.send(rm_bar.clone());
                            if p.dimension == DimensionId::End {
                                add_experience_points(
                                    &mut p.xp_level,
                                    &mut p.xp_progress,
                                    &mut p.xp_total,
                                    xp_reward,
                                );
                                let _ = p.tx.send(encode_play_set_experience(
                                    p.xp_progress,
                                    p.xp_level,
                                    p.xp_total,
                                ));
                            }
                        }
                    }
                    _ => {}
                }
            }
        }

        // 5e. Tick active Wither bosses
        if !self.wither_bosses.is_empty() {
            let mut birth_explosions = Vec::new();
            let mut skulls_to_shoot = Vec::new();
            let mut bar_updates = Vec::new();
            for w in &mut self.wither_bosses {
                let wdim = self
                    .entity_dims
                    .get(&w.entity_id)
                    .copied()
                    .unwrap_or(DimensionId::Overworld);
                let nearest = self
                    .players
                    .iter()
                    .filter(|(_, p)| !p.dead && p.dimension == wdim)
                    .map(|(_, p)| p.pos)
                    .min_by(|a, b| a.distance_to_sqr(w.pos).total_cmp(&b.distance_to_sqr(w.pos)));
                match w.tick(nearest, now) {
                    WitherAction::BirthExplosion { pos, power } => {
                        birth_explosions.push((wdim, pos, power));
                    }
                    WitherAction::ShootSkull { origin, target, .. } => {
                        skulls_to_shoot.push((wdim, w.entity_id, origin, target));
                    }
                    _ => {}
                }
                bar_updates.push((wdim, w.boss_uuid, w.boss_progress(), w.entity_id, w.pos));
            }
            for (wdim, uuid, prog, eid, pos) in bar_updates {
                let bpkt = encode_play_boss_event_update_progress(uuid, prog);
                let spkt = encode_play_entity_position_sync(eid, pos, 0.0, 0.0, false);
                for (_, p) in self.players.iter() {
                    if p.dimension == wdim {
                        let _ = p.tx.send(bpkt.clone());
                        let _ = p.tx.send(spkt.clone());
                    }
                }
            }
            for (wdim, pos, power) in birth_explosions {
                self.trigger_explosion_in(wdim, pos, power, false);
            }
            for (wdim, weid, origin, target) in skulls_to_shoot {
                let dx = target.x - origin.x;
                let dy = target.y - origin.y;
                let dz = target.z - origin.z;
                let hd = (dx * dx + dz * dz).sqrt().max(0.001);
                let yaw = (-dx).atan2(dz).to_degrees() as f32;
                let pitch = (-dy.atan2(hd)).to_degrees() as f32;
                let eid = self.alloc_entity_id();
                if let Some(sk) = WorldEntity::spawn_projectile(
                    eid,
                    "minecraft:wither_skull",
                    weid,
                    origin,
                    yaw,
                    pitch,
                    1.3,
                    8.0,
                ) {
                    self.spawn_world_entity_in(wdim, sk);
                }
            }
        }

        // 6. Tick vanilla FoodData (exhaustion, natural regen, starvation) for survival players
        let nat_regen = self.world.gamerules.natural_regeneration();
        let player_handles: Vec<PlayerHandle> = self.players.iter().map(|(h, _)| h).collect();
        let mut starve_targets = Vec::new();
        for ph in player_handles {
            if let Some(p) = self.players.get_mut(ph) {
                if p.dead || p.gamemode != 0 {
                    continue;
                }
                let mut health_dirty = false;
                if p.food_exhaustion > 4.0 {
                    p.food_exhaustion -= 4.0;
                    if p.saturation > 0.0 {
                        p.saturation = (p.saturation - 1.0).max(0.0);
                    } else {
                        p.food = (p.food - 1).max(0);
                    }
                    health_dirty = true;
                }
                if nat_regen && p.saturation > 0.0 && p.food >= 20 && p.health < 20.0 {
                    p.food_tick_timer += 1;
                    if p.food_tick_timer >= 10 {
                        let spent = p.saturation.min(6.0);
                        p.health = (p.health + spent / 6.0).min(20.0);
                        p.food_exhaustion = (p.food_exhaustion + spent).min(40.0);
                        p.food_tick_timer = 0;
                        health_dirty = true;
                    }
                } else if nat_regen && p.food >= 18 && p.health < 20.0 {
                    p.food_tick_timer += 1;
                    if p.food_tick_timer >= 80 {
                        p.health = (p.health + 1.0).min(20.0);
                        p.food_exhaustion = (p.food_exhaustion + 6.0).min(40.0);
                        p.food_tick_timer = 0;
                        health_dirty = true;
                    }
                } else if p.food <= 0 {
                    p.food_tick_timer += 1;
                    if p.food_tick_timer >= 80 {
                        p.food_tick_timer = 0;
                        if p.health > 1.0 {
                            starve_targets.push(ph);
                        }
                    }
                } else {
                    p.food_tick_timer = 0;
                }
                if health_dirty {
                    let _ = p
                        .tx
                        .send(encode_play_set_health(p.health, p.food, p.saturation));
                }
            }
        }
        for ph in starve_targets {
            self.damage_player(ph, 1.0, "starved to death");
        }

        // 6b. Tick active player MobEffects (Regeneration, Poison, Wither, Hunger, Saturation, Expiration)
        let eff_handles: Vec<PlayerHandle> = self.players.iter().map(|(h, _)| h).collect();
        let mut effect_damages: Vec<(PlayerHandle, f32, &'static str)> = Vec::new();
        for ph in eff_handles {
            if let Some(p) = self.players.get_mut(ph) {
                if p.dead || p.effects.is_empty() {
                    continue;
                }
                let mut health_dirty = false;
                let mut expired = Vec::new();
                for ef in p.effects.iter_mut() {
                    let amp = ef.amplifier.clamp(0, 5);
                    match ef.name.as_str() {
                        "minecraft:regeneration" => {
                            let interval = (50 >> amp).max(1);
                            if ef.duration % interval == 0 && p.health < 20.0 {
                                p.health = (p.health + 1.0).min(20.0);
                                health_dirty = true;
                            }
                        }
                        "minecraft:poison" => {
                            let interval = (25 >> amp).max(1);
                            if ef.duration % interval == 0 && p.health > 1.0 {
                                effect_damages.push((ph, 1.0, "died of poison"));
                            }
                        }
                        "minecraft:wither" => {
                            let interval = (40 >> amp).max(1);
                            if ef.duration % interval == 0 {
                                effect_damages.push((ph, 1.0, "withered away"));
                            }
                        }
                        "minecraft:hunger" => {
                            p.food_exhaustion += 0.005 * (amp + 1) as f32;
                        }
                        "minecraft:saturation" => {
                            p.food = (p.food + amp + 1).min(20);
                            p.saturation = (p.saturation + 2.0 * (amp + 1) as f32).min(p.food as f32);
                            health_dirty = true;
                        }
                        _ => {}
                    }
                    ef.duration -= 1;
                    if ef.duration <= 0 {
                        expired.push(ef.effect_id);
                    }
                }
                if !expired.is_empty() {
                    p.effects.retain(|e| e.duration > 0);
                    for eid in expired {
                        let _ = p.tx.send(encode_play_remove_mob_effect(p.entity_id, eid));
                    }
                    let _ = p.tx.send(Self::build_player_attributes_pkt(p));
                }
                if health_dirty {
                    let _ = p.tx.send(encode_play_set_health(p.health, p.food, p.saturation));
                }
            }
        }
        for (ph, dmg, reason) in effect_damages {
            self.damage_player(ph, dmg, reason);
        }

        // 6c. Environmental Hazards (Void, Lava, Fire, Rain extinguish, Water Drowning + Air supply)
        let mut hazard_damages: Vec<(PlayerHandle, f32, &'static str)> = Vec::new();
        let mut meta_updates: Vec<Vec<u8>> = Vec::new();
        let is_raining_now = self.world.raining;
        for (ph, p) in self.players.iter_mut() {
            if p.dead {
                continue;
            }
            let min_y = if p.dimension == DimensionId::Overworld {
                -64.0
            } else {
                0.0
            };
            if p.pos.y < min_y - 16.0 && (self.world.game_time % 10 == 0) {
                hazard_damages.push((ph, 4.0, "fell out of the world"));
            }
            if p.gamemode != 0 {
                continue;
            }
            let feet_bp = BlockPos::new(
                p.pos.x.floor() as i32,
                p.pos.y.floor() as i32,
                p.pos.z.floor() as i32,
            );
            let body_bp = BlockPos::new(
                p.pos.x.floor() as i32,
                (p.pos.y + 0.8).floor() as i32,
                p.pos.z.floor() as i32,
            );
            let eye_bp = BlockPos::new(
                p.pos.x.floor() as i32,
                (p.pos.y + 1.62).floor() as i32,
                p.pos.z.floor() as i32,
            );
            let feet_st = self.world.as_dim_world(p.dimension).get_block_state(feet_bp);
            let body_st = self.world.as_dim_world(p.dimension).get_block_state(body_bp);
            let eye_st = self.world.as_dim_world(p.dimension).get_block_state(eye_bp);
            let in_water_body = block_behavior(feet_st.0).kind == KIND_WATER
                || block_behavior(body_st.0).kind == KIND_WATER;
            let in_lava = block_behavior(feet_st.0).kind == KIND_LAVA
                || block_behavior(body_st.0).kind == KIND_LAVA;
            let in_fire = matches!(
                feet_st.block_name(),
                "minecraft:fire" | "minecraft:soul_fire" | "minecraft:campfire" | "minecraft:soul_campfire"
            );
            let has_fire_res = p.effects.iter().any(|e| e.name == "minecraft:fire_resistance");
            let has_water_breath = p.effects.iter().any(|e| e.name == "minecraft:water_breathing");

            let old_fire = p.fire_ticks > 0;
            let old_air = p.air_ticks;

            if in_lava {
                p.fire_ticks = p.fire_ticks.max(300);
                if !has_fire_res && (self.world.game_time % 10 == 0) {
                    hazard_damages.push((ph, 4.0, "tried to swim in lava"));
                }
            } else if in_water_body || is_raining_now {
                p.fire_ticks = 0;
            } else if in_fire {
                p.fire_ticks = p.fire_ticks.max(160);
                if !has_fire_res && (self.world.game_time % 20 == 0) {
                    hazard_damages.push((ph, 1.0, "went up in flames"));
                }
            }
            if p.fire_ticks > 0 {
                p.fire_ticks -= 1;
                if !has_fire_res && !in_fire && !in_lava && (p.fire_ticks % 20 == 0) {
                    hazard_damages.push((ph, 1.0, "burned to death"));
                }
            }

            let eye_in_water = block_behavior(eye_st.0).kind == KIND_WATER;
            if eye_in_water && !has_water_breath {
                let resp = read_item_enchantments(&p.inventory.slots[5])
                    .iter()
                    .find(|(n, _)| n == "minecraft:respiration")
                    .map(|(_, l)| *l as i64)
                    .unwrap_or(0);
                if resp == 0 || (self.world.game_time % (resp + 1) == 0) {
                    p.air_ticks -= 1;
                }
                if p.air_ticks <= -20 {
                    p.air_ticks = 0;
                    hazard_damages.push((ph, 2.0, "drowned"));
                }
            } else if p.air_ticks < 300 {
                p.air_ticks = (p.air_ticks + 4).min(300);
            }

            if (p.fire_ticks > 0) != old_fire || p.air_ticks != old_air {
                meta_updates.push(encode_play_set_entity_data(
                    p.entity_id,
                    &[
                        EntityDataValue::Byte(0, Self::player_flags_byte(p)),
                        EntityDataValue::Int(1, p.air_ticks),
                    ],
                ));
            }
        }
        for mpkt in meta_updates {
            for (_, p) in self.players.iter() {
                let _ = p.tx.send(mpkt.clone());
            }
        }
        for (ph, dmg, reason) in hazard_damages {
            self.damage_player(ph, dmg, reason);
        }

        // 7. Full Live Mob AI (Creeper fuse/explode, Skeleton ranged arrows, Zombie sun-burn,
        //    Enderman teleport, hostile melee, breeding pairs) + Natural Mob Spawner + SleepManager
        let overworld_players_count = self
            .players
            .iter()
            .filter(|(_, p)| p.dimension == DimensionId::Overworld)
            .count();
        let sleep_pct = self.world.gamerules.players_sleeping_percentage();
        let sleep_res = self.sleep_manager.tick(
            overworld_players_count,
            sleep_pct,
            self.world.day_time,
            self.world.raining,
            self.world.thundering,
        );
        if sleep_res.skip_night {
            if let Some(new_dt) = sleep_res.new_day_time {
                self.world.day_time = new_dt;
                let tpkt = encode_play_set_time(
                    self.world.game_time,
                    &[(self.overworld_clock_id, self.world.day_time, 0.0, 1.0)],
                );
                for (_, p) in self.players.iter() {
                    let _ = p.tx.send(tpkt.clone());
                }
            }
            if sleep_res.clear_weather {
                self.apply_weather(false, false, 24000);
            }
            if let Ok(gm_pkt) = encode_play_system_chat("Sleeping through this night", false) {
                for (_, p) in self.players.iter() {
                    let _ = p.tx.send(gm_pkt.clone());
                }
            }
        }
        for woke_eid in sleep_res.woke_players {
            let wake_pkt = encode_play_animate(woke_eid, animate_action::WAKE_UP);
            for (_, p) in self.players.iter() {
                let _ = p.tx.send(wake_pkt.clone());
            }
        }

        // Step live mob AI per dimension (Overworld, Nether, End)
        let is_daytime = (self.world.day_time.rem_euclid(24000)) < 12542 && !self.world.raining;
        for dim in [DimensionId::Overworld, DimensionId::Nether, DimensionId::End] {
            let entity_handles: Vec<Handle<WorldEntity>> = self
                .entities
                .iter()
                .filter_map(|(h, e)| {
                    if self.entity_dim(e.entity_id) == dim {
                        Some(h)
                    } else {
                        None
                    }
                })
                .collect();
            if entity_handles.is_empty() {
                continue;
            }
            let survival_player_targets: Vec<(i32, Vec3)> = self
                .players
                .iter()
                .filter_map(|(_, p)| {
                    if !p.dead && p.gamemode == 0 && p.dimension == dim {
                        Some((p.entity_id, p.pos))
                    } else {
                        None
                    }
                })
                .collect();
            let mut entity_buf: Vec<WorldEntity> = entity_handles
                .iter()
                .filter_map(|&h| self.entities.get(h).cloned())
                .collect();
            let ai_out = {
                let world_ref = &self.world;
                let check_sun = dim == DimensionId::Overworld && is_daytime;
                self.live_entities.step_all_mobs(
                    &mut entity_buf,
                    &survival_player_targets,
                    check_sun,
                    |pos| {
                        dim == DimensionId::Overworld
                            && world_ref.is_sky_exposed(BlockPos::new(
                                pos.x.floor() as i32,
                                (pos.y + 1.0).floor() as i32,
                                pos.z.floor() as i32,
                            ))
                    },
                    now,
                )
            };
            for (h, updated) in entity_handles.into_iter().zip(entity_buf.into_iter()) {
                if let Some(slot) = self.entities.get_mut(h) {
                    *slot = updated;
                }
            }

            for (target_eid, dmg) in ai_out.melee_attacks {
                let ph_opt = self.players.iter().find_map(|(h, p)| {
                    if p.entity_id == target_eid && p.dimension == dim {
                        Some(h)
                    } else {
                        None
                    }
                });
                if let Some(ph) = ph_opt {
                    self.damage_player(ph, dmg, "was slain by a mob");
                }
            }
            for (shooter_eid, origin, target) in ai_out.arrows_to_spawn {
                let dx = target.x - origin.x;
                let dy = target.y - origin.y;
                let dz = target.z - origin.z;
                let hdist = (dx * dx + dz * dz).sqrt().max(0.001);
                let yaw = (-dx).atan2(dz).to_degrees() as f32;
                let pitch = (-dy.atan2(hdist)).to_degrees() as f32;
                let eid = self.alloc_entity_id();
                if let Some(arrow) = WorldEntity::spawn_projectile(
                    eid,
                    "minecraft:arrow",
                    shooter_eid,
                    origin,
                    yaw,
                    pitch,
                    1.6,
                    4.0,
                ) {
                    self.spawn_world_entity_in(dim, arrow);
                }
            }
            for (creeper_eid, pos, power) in ai_out.creeper_explosions {
                let ch_opt = self
                    .entities
                    .iter()
                    .find_map(|(h, e)| if e.entity_id == creeper_eid { Some(h) } else { None });
                if let Some(ch) = ch_opt {
                    self.remove_world_entity(ch);
                    let rm = encode_play_remove_entities(&[creeper_eid]);
                    for (_, p) in self.players.iter() {
                        if p.dimension == dim {
                            let _ = p.tx.send(rm.clone());
                        }
                    }
                }
                let grief = self.world.gamerules.mob_griefing();
                if grief {
                    self.trigger_explosion_in(dim, pos, power, false);
                }
            }
            for (mob_eid, dmg) in ai_out.sun_burn_mobs {
                if dim != DimensionId::Overworld {
                    continue;
                }
                let mh_opt = self
                    .entities
                    .iter()
                    .find_map(|(h, e)| if e.entity_id == mob_eid { Some(h) } else { None });
                if let Some(mh) = mh_opt {
                    let mut died = false;
                    if let Some(ent) = self.entities.get_mut(mh) {
                        if let EntityKind::Mob { ref mut health, .. } = ent.kind {
                            *health = (*health - dmg).max(0.0);
                            died = *health <= 0.0;
                        }
                    }
                    if died {
                        self.remove_world_entity(mh);
                        let rm = encode_play_remove_entities(&[mob_eid]);
                        for (_, p) in self.players.iter() {
                            if p.dimension == dim {
                                let _ = p.tx.send(rm.clone());
                            }
                        }
                    }
                }
            }
            for (baby_type, pos) in ai_out.babies_to_spawn {
                let eid = self.alloc_entity_id();
                if let Some(baby) = WorldEntity::spawn_mob(eid, &baby_type, pos) {
                    self.live_entities.ensure_mob_ai(eid, &baby_type, now).is_baby = true;
                    self.spawn_world_entity_in(dim, baby);
                }
            }
            for (mob_eid, new_pos) in ai_out.teleported_mobs {
                let sp = encode_play_entity_position_sync(mob_eid, new_pos, 0.0, 0.0, true);
                for (_, p) in self.players.iter() {
                    if p.dimension == dim {
                        let _ = p.tx.send(sp.clone());
                    }
                }
            }
        }

        // 7b. Natural mob spawning every 200 ticks across all active dimensions when enabled
        if now > 0 && now % 200 == 0 && self.world.gamerules.do_mob_spawning() && !self.players.is_empty() {
            let is_night = (self.world.day_time.rem_euclid(24000)) >= 12542;
            let is_peaceful = self.world.difficulty == 0;
            for dim in [DimensionId::Overworld, DimensionId::Nether, DimensionId::End] {
                let player_positions: Vec<Vec3> = self
                    .players
                    .iter()
                    .filter_map(|(_, p)| {
                        if p.dimension == dim {
                            Some(p.pos)
                        } else {
                            None
                        }
                    })
                    .collect();
                if player_positions.is_empty() {
                    continue;
                }
                let existing: Vec<WorldEntity> = self
                    .entities
                    .iter()
                    .filter(|(_, e)| self.entity_dim(e.entity_id) == dim)
                    .map(|(_, e)| e.clone())
                    .collect();
                let spawn_hostiles = is_night || dim != DimensionId::Overworld;
                let dim_seed = now ^ (dim_index(dim) as u64).wrapping_mul(0x9E37_79B9_7F4A_7C15);
                let planned = plan_natural_spawns(
                    &player_positions,
                    &existing,
                    spawn_hostiles,
                    is_peaceful,
                    |x, y, z| self.world.biome_name_in(dim, x, y, z),
                    |x, z| self.world.surface_y_in_loaded_chunk_in(dim, x, z),
                    dim_seed,
                );
                for (mtype, spos) in planned.into_iter().take(4) {
                    let eid = self.alloc_entity_id();
                    if let Some(mob) = WorldEntity::spawn_mob(eid, &mtype, spos) {
                        self.spawn_world_entity_in(dim, mob);
                    }
                }
            }
        }

        // 7c. Chunk ticket expiration -> save entities to .mca & unload distant chunks across all dimensions
        for dim in [DimensionId::Overworld, DimensionId::Nether, DimensionId::End] {
            let expired_chunks = self.dim_tickets[dim_index(dim)].tick();
            if expired_chunks.is_empty() {
                continue;
            }
            let ent_store = self.world.entity_store(dim);
            for cp in expired_chunks {
                let in_chunk: Vec<(Handle<WorldEntity>, i32)> = self
                    .entities
                    .iter()
                    .filter_map(|(h, e)| {
                        if self.entity_dim(e.entity_id) != dim {
                            return None;
                        }
                        let ecp = ChunkPos::new(
                            (e.pos.x.floor() as i32) >> 4,
                            (e.pos.z.floor() as i32) >> 4,
                        );
                        if ecp == cp { Some((h, e.entity_id)) } else { None }
                    })
                    .collect();
                if !in_chunk.is_empty() {
                    let refs: Vec<&WorldEntity> = in_chunk
                        .iter()
                        .filter_map(|(h, _)| self.entities.get(*h))
                        .collect();
                    if let Err(e) = ent_store.save_chunk_entities(cp, &refs) {
                        warn!(
                            "Failed saving entities during unload of {:?} ({}, {}): {e}",
                            dim, cp.x, cp.z
                        );
                    }
                    let mut removed_ids = Vec::with_capacity(in_chunk.len());
                    for (h, _) in in_chunk {
                        if let Some(eid) = self.remove_world_entity(h) {
                            removed_ids.push(eid);
                        }
                    }
                    if !removed_ids.is_empty() {
                        let rm = encode_play_remove_entities(&removed_ids);
                        for (_, p) in self.players.iter() {
                            if p.dimension == dim {
                                let _ = p.tx.send(rm.clone());
                            }
                        }
                    }
                }
                self.loaded_entity_chunks.remove(&(dim, cp));
                if let Err(e) = self.world.unload_chunk(dim, cp) {
                    warn!("Failed unloading {:?} chunk ({}, {}): {e}", dim, cp.x, cp.z);
                }
            }
        }

        // 8. Weather countdown, random block ticks & Nether/End portal entry teleportation
        if self.world.gamerules.do_weather_cycle() && self.world.raining && self.world.rain_time > 0 {
            self.world.rain_time -= 1;
            if self.world.rain_time == 0 {
                self.apply_weather(false, false, 24000);
            }
        }

        let rts = self.world.gamerules.random_tick_speed().max(0) as u32;
        if rts > 0 && now % 20 == 0 {
            let active_centers: Vec<(DimensionId, ChunkPos)> = self
                .players
                .iter()
                .map(|(_, p)| (p.dimension, p.center_chunk))
                .collect();
            for dim in [DimensionId::Overworld, DimensionId::Nether, DimensionId::End] {
                let (min_y, max_y) = match dim {
                    DimensionId::Overworld => (-64, 320),
                    DimensionId::Nether => (0, 128),
                    DimensionId::End => (0, 256),
                };
                let mut rt_changes = Vec::new();
                for &(d, cp) in &active_centers {
                    if d == dim {
                        let mut dw = self.world.as_dim_world(dim);
                        rt_changes.extend(run_chunk_random_ticks(
                            &mut dw,
                            cp.x,
                            cp.z,
                            min_y,
                            max_y,
                            rts,
                            now.wrapping_mul(1_000_003),
                        ));
                    }
                }
                self.broadcast_block_changes_in(dim, &rt_changes);
            }
        }

        let portal_candidates: Vec<(PlayerHandle, DimensionId, BlockPos)> = self
            .players
            .iter_mut()
            .filter_map(|(ph, p)| {
                if p.portal_cooldown > 0 {
                    p.portal_cooldown -= 1;
                    return None;
                }
                if p.dead {
                    return None;
                }
                Some((
                    ph,
                    p.dimension,
                    BlockPos::new(
                        p.pos.x.floor() as i32,
                        p.pos.y.floor() as i32,
                        p.pos.z.floor() as i32,
                    ),
                ))
            })
            .collect();
        for (ph, dim, bp) in portal_candidates {
            let chunk = self.world.get_or_load_chunk_in(dim, bp.chunk_pos());
            let st = chunk.get_block((bp.x & 15) as usize, bp.y, (bp.z & 15) as usize);
            let kind = block_behavior(st.0).kind;
            let target_dim = if kind == KIND_NETHER_PORTAL {
                Some(if dim == DimensionId::Nether {
                    DimensionId::Overworld
                } else {
                    DimensionId::Nether
                })
            } else if kind == KIND_END_PORTAL {
                Some(if dim == DimensionId::End {
                    DimensionId::Overworld
                } else {
                    DimensionId::End
                })
            } else {
                None
            };
            if let Some(tdim) = target_dim {
                if let Some(p) = self.players.get_mut(ph) {
                    p.portal_cooldown = 80;
                }
                self.switch_dimension(ph, tdim);
            }
        }
    }

    fn build_menu_slots(&self, p: &PlayerEntity, menu: &OpenMenu) -> Option<Vec<ItemStack>> {
        let mut out = match menu {
            OpenMenu::Chest { pos, .. }
            | OpenMenu::Barrel { pos, .. }
            | OpenMenu::ShulkerBox { pos, .. }
            | OpenMenu::Furnace { pos, .. }
            | OpenMenu::Hopper { pos, .. }
            | OpenMenu::Dispenser { pos, .. } => {
                let be = self.world.get_block_entity_in(p.dimension, *pos)?;
                be.items_slice()?.to_vec()
            }
            OpenMenu::EnderChest { .. } => p.ender_chest.clone(),
            OpenMenu::Beacon { payment, .. } => vec![payment.clone()],
            OpenMenu::CraftingTable { slots, .. } => slots.clone(),
            OpenMenu::Workstation(WorkstationMenu::BrewingStand { pos, .. }) => {
                let be = self.world.get_block_entity_in(p.dimension, *pos)?;
                be.items_slice()?.to_vec()
            }
            OpenMenu::Workstation(_) => return None,
        };
        // Append player main inventory (9..36) + hotbar (36..45)
        out.extend_from_slice(&p.inventory.slots[9..45]);
        Some(out)
    }

    fn sync_open_block_container_in(&mut self, dim: DimensionId, pos: BlockPos) {
        let viewers: Vec<(PlayerHandle, i32)> = self
            .players
            .iter()
            .filter_map(|(h, p)| {
                if p.dimension != dim {
                    return None;
                }
                let m = p.open_menu.as_ref()?;
                if m.block_pos() == Some(pos) {
                    Some((h, m.container_id()))
                } else {
                    None
                }
            })
            .collect();
        for (vh, cid) in viewers {
            let menu_dim = self
                .players
                .get(vh)
                .and_then(|p| Some((p.dimension, p.open_menu.clone()?)));
            if let Some((vdim, menu)) = menu_dim {
                if matches!(menu, OpenMenu::Workstation(WorkstationMenu::BrewingStand { .. })) {
                    let bstate = self.world.get_block_entity_in(vdim, pos).and_then(|be| {
                        if let BlockEntityKind::BrewingStand { ref state } = be.kind {
                            Some(state.clone())
                        } else {
                            None
                        }
                    });
                    if let (Some(st), Some(p)) = (bstate, self.players.get_mut(vh)) {
                        p.inventory.next_state_id();
                        for pkt in brewing_sync_packets(&st, cid, &p.inventory) {
                            let _ = p.tx.send(pkt);
                        }
                    }
                    continue;
                }
                if let Some(slots) = self
                    .players
                    .get(vh)
                    .and_then(|p| self.build_menu_slots(p, &menu))
                {
                    if let Some(p) = self.players.get_mut(vh) {
                        let sid = p.inventory.next_state_id();
                        let _ = p.tx.send(encode_play_container_set_content(
                            cid,
                            sid,
                            &slots,
                            &p.inventory.carried,
                        ));
                    }
                }
            }
        }
    }

    fn open_block_menu(&mut self, handle: PlayerHandle, pos: BlockPos) -> bool {
        let Some(dim) = self.players.get(handle).map(|p| p.dimension) else {
            return false;
        };
        let st = self.world.get_block_in(dim, pos);
        let bname = st.block_name();
        let kind = block_behavior(st.0).kind;

        let is_named_ws = matches!(
            bname,
            "minecraft:grindstone"
                | "minecraft:cartography_table"
                | "minecraft:loom"
                | "minecraft:crafter"
        );

        // Interactive workstations handled by WorkstationMenu
        if is_named_ws
            || matches!(
                kind,
                KIND_BREWING_STAND
                    | KIND_ENCHANTING_TABLE
                    | KIND_ANVIL
                    | KIND_SMITHING_TABLE
                    | KIND_STONECUTTER
            )
        {
            let bstate = if kind == KIND_BREWING_STAND {
                let Some(be) = self.world.ensure_block_entity_in(dim, pos) else {
                    return false;
                };
                if let BlockEntityKind::BrewingStand { ref state } = be.kind {
                    Some(state.clone())
                } else {
                    return false;
                }
            } else {
                None
            };
            let bookshelves = if kind == KIND_ENCHANTING_TABLE {
                count_bookshelves_around(&mut self.world.as_dim_world(dim), pos)
            } else {
                0
            };
            let Some(p) = self.players.get_mut(handle) else {
                return false;
            };
            let cid = p.next_container_id;
            p.next_container_id = (p.next_container_id % 100) + 1;
            let ws = match bname {
                "minecraft:grindstone" => WorkstationMenu::new_grindstone(cid),
                "minecraft:cartography_table" => WorkstationMenu::new_cartography(cid),
                "minecraft:loom" => WorkstationMenu::new_loom(cid),
                "minecraft:crafter" => WorkstationMenu::new_crafter(cid, pos),
                _ => match kind {
                    KIND_BREWING_STAND => WorkstationMenu::new_brewing_stand(cid, pos),
                    KIND_ENCHANTING_TABLE => {
                        WorkstationMenu::new_enchanting(cid, pos, p.enchantment_seed, bookshelves)
                    }
                    KIND_ANVIL => WorkstationMenu::new_anvil(cid, pos),
                    KIND_SMITHING_TABLE => WorkstationMenu::new_smithing(cid),
                    _ => WorkstationMenu::new_stonecutter(cid),
                },
            };
            p.inventory.next_state_id();
            let packets = if let Some(ref st) = bstate {
                brewing_open_packets(st, cid, &p.inventory)
            } else {
                ws.open_packets(&p.inventory)
            };
            p.open_menu = Some(OpenMenu::Workstation(ws));
            for pkt in packets {
                let _ = p.tx.send(pkt);
            }
            return true;
        }

        let (menu_type, title, is_be) = if bname == "minecraft:ender_chest" {
            (menu_types::GENERIC_9X3, "Ender Chest", false)
        } else {
            match kind {
                KIND_CHEST => (menu_types::GENERIC_9X3, "Chest", true),
                KIND_BARREL => (menu_types::GENERIC_9X3, "Barrel", true),
                KIND_SHULKER_BOX => (menu_types::SHULKER_BOX, "Shulker Box", true),
                KIND_FURNACE => (menu_types::FURNACE, "Furnace", true),
                KIND_BLAST_FURNACE => (menu_types::BLAST_FURNACE, "Blast Furnace", true),
                KIND_SMOKER => (menu_types::SMOKER, "Smoker", true),
                KIND_HOPPER => (menu_types::HOPPER, "Item Hopper", true),
                KIND_DISPENSER => (menu_types::GENERIC_3X3, "Dispenser", true),
                KIND_DROPPER => (menu_types::GENERIC_3X3, "Dropper", true),
                KIND_BEACON => (menu_types::BEACON, "Beacon", true),
                KIND_CRAFTING_TABLE => (menu_types::CRAFTING, "Crafting", false),
                _ => return false,
            }
        };

        let mut furnace_data: Option<[i16; 4]> = None;
        let mut beacon_data: Option<[i16; 3]> = None;
        if is_be {
            let Some(be) = self.world.ensure_block_entity_in(dim, pos) else {
                return false;
            };
            match &be.kind {
                BlockEntityKind::Furnace {
                    lit_time,
                    lit_duration,
                    cook_progress,
                    cook_total,
                    ..
                } => {
                    furnace_data = Some([*lit_time, *lit_duration, *cook_progress, *cook_total]);
                }
                BlockEntityKind::Beacon { state } => {
                    let pid = state
                        .primary_effect
                        .as_deref()
                        .and_then(|n| static_registry_protocol_id("minecraft:mob_effect", n))
                        .unwrap_or(-1) as i16;
                    let sid = state
                        .secondary_effect
                        .as_deref()
                        .and_then(|n| static_registry_protocol_id("minecraft:mob_effect", n))
                        .unwrap_or(-1) as i16;
                    beacon_data = Some([state.levels as i16, pid, sid]);
                }
                _ => {}
            }
        }

        let cid = {
            let Some(p) = self.players.get_mut(handle) else {
                return false;
            };
            let id = p.next_container_id;
            p.next_container_id = (p.next_container_id % 100) + 1;
            let menu = if bname == "minecraft:ender_chest" {
                OpenMenu::EnderChest {
                    container_id: id,
                    pos,
                }
            } else {
                match kind {
                    KIND_CHEST => OpenMenu::Chest {
                        container_id: id,
                        pos,
                    },
                    KIND_BARREL => OpenMenu::Barrel {
                        container_id: id,
                        pos,
                    },
                    KIND_SHULKER_BOX => OpenMenu::ShulkerBox {
                        container_id: id,
                        pos,
                    },
                    KIND_FURNACE | KIND_BLAST_FURNACE | KIND_SMOKER => OpenMenu::Furnace {
                        container_id: id,
                        pos,
                    },
                    KIND_HOPPER => OpenMenu::Hopper {
                        container_id: id,
                        pos,
                    },
                    KIND_DISPENSER | KIND_DROPPER => OpenMenu::Dispenser {
                        container_id: id,
                        pos,
                    },
                    KIND_BEACON => OpenMenu::Beacon {
                        container_id: id,
                        pos,
                        payment: ItemStack::EMPTY,
                    },
                    _ => OpenMenu::CraftingTable {
                        container_id: id,
                        slots: vec![ItemStack::EMPTY; 10],
                    },
                }
            };
            p.open_menu = Some(menu);
            id
        };

        let menu_clone = self
            .players
            .get(handle)
            .and_then(|p| p.open_menu.clone())
            .unwrap();
        let slots = self
            .players
            .get(handle)
            .and_then(|p| self.build_menu_slots(p, &menu_clone))
            .unwrap_or_default();

        if let Some(p) = self.players.get_mut(handle) {
            if let Ok(open_pkt) = encode_play_open_screen(cid, menu_type, title) {
                let _ = p.tx.send(open_pkt);
            }
            let sid = p.inventory.next_state_id();
            let _ = p.tx.send(encode_play_container_set_content(
                cid,
                sid,
                &slots,
                &p.inventory.carried,
            ));
            if let Some(data) = furnace_data {
                for (i, &v) in data.iter().enumerate() {
                    let _ = p.tx.send(encode_play_container_set_data(cid, i as i16, v));
                }
            }
            if let Some(data) = beacon_data {
                for (i, &v) in data.iter().enumerate() {
                    let _ = p.tx.send(encode_play_container_set_data(cid, i as i16, v));
                }
            }
        }
        if matches!(bname, "minecraft:chest" | "minecraft:trapped_chest" | "minecraft:ender_chest")
            || kind == KIND_SHULKER_BOX
        {
            if let Some(bid) = static_registry_protocol_id("minecraft:block", bname) {
                let pkt = encode_play_block_event(pos, 1, 1, bid);
                for (_, other) in self.players.iter() {
                    let _ = other.tx.send(pkt.clone());
                }
            }
        }
        true
    }

    fn handle_container_click(
        &mut self,
        handle: PlayerHandle,
        container_id: i32,
        slot_num: i16,
        button_num: i8,
        click_type: ContainerClickType,
    ) {
        let mut dropped_item: Option<(Vec3, Vec3, ItemStack)> = None;

        if container_id == 0 {
            let mut crafted_item: Option<&'static str> = None;
            if let Some(p) = self.players.get_mut(handle) {
                let before_out = p.inventory.slots[0].clone();
                let is_creative = p.gamemode == 1;
                let res = apply_container_click(
                    &mut p.inventory.slots,
                    &mut p.inventory.carried,
                    slot_num,
                    button_num,
                    click_type,
                    9,
                    Some((2, 2)),
                    36,
                    is_creative,
                );
                if slot_num == 0
                    && !before_out.is_empty()
                    && (p.inventory.slots[0].is_empty()
                        || p.inventory.slots[0].count < before_out.count
                        || p.inventory.slots[0].item_id != before_out.item_id)
                {
                    crafted_item = item_by_id(before_out.item_id).map(|i| i.name);
                }
                if let Some(item) = res.dropped {
                    let yaw_rad = (p.yaw as f64).to_radians();
                    dropped_item = Some((
                        Vec3::new(p.pos.x, p.pos.y + 1.3, p.pos.z),
                        Vec3::new(-yaw_rad.sin() * 0.3, 0.2, yaw_rad.cos() * 0.3),
                        item,
                    ));
                }
                let sid = p.inventory.next_state_id();
                if p.inventory.slots[0] != before_out {
                    let _ = p.tx.send(encode_play_container_set_slot(
                        0,
                        sid,
                        0,
                        &p.inventory.slots[0],
                    ));
                }
                let _ = p.tx.send(encode_play_container_set_content(
                    0,
                    sid,
                    &p.inventory.slots,
                    &p.inventory.carried,
                ));
            }
            if let Some(cname) = crafted_item {
                self.award_player_advancements(handle, |adv| adv.check_item_obtained(cname));
            }
        } else {
            let pdim_opt = self.players.get(handle).map(|p| p.dimension);
            let menu_opt = self.players.get(handle).and_then(|p| p.open_menu.clone());
            if let (Some(pdim), Some(mut menu)) = (pdim_opt, menu_opt) {
                if menu.container_id() == container_id {
                    // Handle WorkstationMenu variants (BrewingStand, Enchanting, Anvil, Smithing, Stonecutter, Merchant)
                    if let OpenMenu::Workstation(ws) = &mut menu {
                        let mut extra_drops: Vec<(Vec3, Vec3, ItemStack)> = Vec::new();
                        let mut sync_pos: Option<BlockPos> = None;
                        let mut trade_villager: Option<i32> = None;

                        if let WorkstationMenu::BrewingStand { pos, .. } = ws {
                            let bp = *pos;
                            if let (Some(be), Some(p)) =
                                (self.world.get_block_entity_mut_in(pdim, bp), self.players.get_mut(handle))
                            {
                                if let BlockEntityKind::BrewingStand { ref mut state } = be.kind {
                                    let is_creative = p.gamemode == 1;
                                    let out = brewing_handle_click(
                                        state,
                                        container_id,
                                        &mut p.inventory,
                                        slot_num,
                                        button_num,
                                        click_type,
                                        is_creative,
                                    );
                                    for pkt in out.packets {
                                        let _ = p.tx.send(pkt);
                                    }
                                    let yaw_rad = (p.yaw as f64).to_radians();
                                    for item in out.dropped_items {
                                        extra_drops.push((
                                            Vec3::new(p.pos.x, p.pos.y + 1.3, p.pos.z),
                                            Vec3::new(-yaw_rad.sin() * 0.3, 0.2, yaw_rad.cos() * 0.3),
                                            item,
                                        ));
                                    }
                                    sync_pos = Some(bp);
                                }
                            }
                        } else if let Some(p) = self.players.get_mut(handle) {
                            let is_creative = p.gamemode == 1;
                            let out = ws.handle_click(
                                &mut p.inventory,
                                slot_num,
                                button_num,
                                click_type,
                                p.xp_level,
                                is_creative,
                            );
                            if out.xp_level_delta != 0 {
                                p.xp_level = (p.xp_level + out.xp_level_delta).max(0);
                                let _ = p.tx.send(encode_play_set_experience(
                                    p.xp_progress,
                                    p.xp_level,
                                    p.xp_total,
                                ));
                            }
                            if let Some(seed) = out.new_enchant_seed {
                                p.enchantment_seed = seed;
                            }
                            if out.completed_trade {
                                if let WorkstationMenu::Merchant { villager_eid, .. } = ws {
                                    trade_villager = Some(*villager_eid);
                                }
                            }
                            let yaw_rad = (p.yaw as f64).to_radians();
                            for item in out.dropped_items {
                                extra_drops.push((
                                    Vec3::new(p.pos.x, p.pos.y + 1.3, p.pos.z),
                                    Vec3::new(-yaw_rad.sin() * 0.3, 0.2, yaw_rad.cos() * 0.3),
                                    item,
                                ));
                            }
                            for pkt in out.packets {
                                let _ = p.tx.send(pkt);
                            }
                            p.open_menu = Some(menu);
                        }

                        if let Some(veid) = trade_villager {
                            self.live_entities.add_villager_xp(veid, 5);
                            self.award_player_advancements(handle, |adv| adv.check_traded_villager());
                        }
                        if let Some(bp) = sync_pos {
                            self.sync_open_block_container_in(pdim, bp);
                        }
                        for (pos, vel, stack) in extra_drops {
                            let eid = self.alloc_entity_id();
                            self.spawn_world_entity_in(
                                pdim,
                                WorldEntity::spawn_item(eid, pos, vel, stack, 40),
                            );
                        }
                        return;
                    }

                    let (top_count, crafting_grid, hotbar_start, block_pos) = match &menu {
                        OpenMenu::Chest { pos, .. }
                        | OpenMenu::Barrel { pos, .. }
                        | OpenMenu::ShulkerBox { pos, .. } => (27, None, 54, Some(*pos)),
                        OpenMenu::EnderChest { .. } => (27, None, 54, None),
                        OpenMenu::Furnace { pos, .. } => (3, None, 30, Some(*pos)),
                        OpenMenu::Hopper { pos, .. } => (5, None, 32, Some(*pos)),
                        OpenMenu::Dispenser { pos, .. } => (9, None, 36, Some(*pos)),
                        OpenMenu::Beacon { .. } => (1, None, 28, None),
                        OpenMenu::CraftingTable { .. } => (10, Some((3, 3)), 37, None),
                        OpenMenu::Workstation(_) => unreachable!(),
                    };
                    if let Some(mut flat) = self
                        .players
                        .get(handle)
                        .and_then(|p| self.build_menu_slots(p, &menu))
                    {
                        let mut carried = self
                            .players
                            .get(handle)
                            .map(|p| p.inventory.carried.clone())
                            .unwrap_or(ItemStack::EMPTY);
                        let is_creative = self
                            .players
                            .get(handle)
                            .map(|p| p.gamemode == 1)
                            .unwrap_or(false);

                        // Vanilla anti-nesting check for Shulker Box containers
                        let blocked_shulker = matches!(menu, OpenMenu::ShulkerBox { .. })
                            && ((slot_num >= 0
                                && (slot_num as usize) < top_count
                                && !carried.is_empty()
                                && !shulker_box_may_place(&carried))
                                || (click_type == ContainerClickType::QuickMove
                                    && slot_num >= top_count as i16
                                    && (slot_num as usize) < flat.len()
                                    && !flat[slot_num as usize].is_empty()
                                    && !shulker_box_may_place(&flat[slot_num as usize])));

                        let before_res_slot = match &menu {
                            OpenMenu::CraftingTable { .. } => flat.first().cloned(),
                            OpenMenu::Furnace { .. } => flat.get(2).cloned(),
                            _ => None,
                        };
                        let res_dropped = if blocked_shulker {
                            None
                        } else {
                            apply_container_click(
                                &mut flat,
                                &mut carried,
                                slot_num,
                                button_num,
                                click_type,
                                top_count,
                                crafting_grid,
                                hotbar_start,
                                is_creative,
                            )
                            .dropped
                        };
                        let mut output_taken: Option<(&'static str, i32)> = None;
                        if let Some(before) = before_res_slot {
                            let res_idx = if matches!(menu, OpenMenu::Furnace { .. }) { 2 } else { 0 };
                            if slot_num == res_idx as i16 && !before.is_empty() {
                                let after_cnt = flat.get(res_idx).map(|s| if s.is_empty() || s.item_id != before.item_id { 0 } else { s.count }).unwrap_or(0);
                                if after_cnt < before.count {
                                    if let Some(name) = item_by_id(before.item_id).map(|i| i.name) {
                                        let xp = if matches!(menu, OpenMenu::Furnace { .. }) {
                                            2 * (before.count - after_cnt) as i32
                                        } else {
                                            0
                                        };
                                        output_taken = Some((name, xp));
                                    }
                                }
                            }
                        }

                        // Write back top slots to EnderChest, BlockEntity, Beacon payment, or CraftingTable
                        if let OpenMenu::Beacon { ref mut payment, .. } = menu {
                            *payment = flat[0].clone();
                        } else if matches!(menu, OpenMenu::EnderChest { .. }) {
                            if let Some(p) = self.players.get_mut(handle) {
                                p.ender_chest.clone_from_slice(&flat[..top_count]);
                            }
                        } else if let Some(bp) = block_pos {
                            if let Some(be) = self.world.get_block_entity_mut_in(pdim, bp) {
                                if let Some(be_slots) = be.items_slice_mut() {
                                    be_slots.clone_from_slice(&flat[..top_count]);
                                }
                            }
                        } else if let OpenMenu::CraftingTable { ref mut slots, .. } = menu {
                            slots.clone_from_slice(&flat[..top_count]);
                        }

                        // Write back player inventory slots (9..45) + carried
                        if let Some(p) = self.players.get_mut(handle) {
                            p.inventory.slots[9..45]
                                .clone_from_slice(&flat[top_count..top_count + 36]);
                            p.inventory.carried = carried;
                            p.open_menu = Some(menu);
                            if let Some(item) = res_dropped {
                                let yaw_rad = (p.yaw as f64).to_radians();
                                dropped_item = Some((
                                    Vec3::new(p.pos.x, p.pos.y + 1.3, p.pos.z),
                                    Vec3::new(-yaw_rad.sin() * 0.3, 0.2, yaw_rad.cos() * 0.3),
                                    item,
                                ));
                            }
                            let sid = p.inventory.next_state_id();
                            let _ = p.tx.send(encode_play_container_set_content(
                                container_id,
                                sid,
                                &flat,
                                &p.inventory.carried,
                            ));
                        }

                        if let Some(bp) = block_pos {
                            self.sync_open_block_container_in(pdim, bp);
                        }
                        if let Some((out_name, xp)) = output_taken {
                            if xp > 0 {
                                if let Some(p) = self.players.get_mut(handle) {
                                    add_experience_points(&mut p.xp_level, &mut p.xp_progress, &mut p.xp_total, xp);
                                    let _ = p.tx.send(encode_play_set_experience(
                                        p.xp_progress,
                                        p.xp_level,
                                        p.xp_total,
                                    ));
                                }
                            }
                            self.award_player_advancements(handle, |adv| adv.check_item_obtained(out_name));
                        }
                    }
                }
            }
        }

        if let Some((pos, vel, stack)) = dropped_item {
            let pdim = self
                .players
                .get(handle)
                .map(|p| p.dimension)
                .unwrap_or(DimensionId::Overworld);
            let eid = self.alloc_entity_id();
            self.spawn_world_entity_in(pdim, WorldEntity::spawn_item(eid, pos, vel, stack, 40));
        }
    }

    fn handle_container_close(&mut self, handle: PlayerHandle, container_id: i32) {
        let mut to_return: Vec<ItemStack> = Vec::new();
        let mut closed_anim_pos: Option<BlockPos> = None;
        if let Some(p) = self.players.get_mut(handle) {
            if container_id == 0 {
                // Return any items in 2x2 crafting grid (slots 1..=4)
                for i in 1..=4 {
                    if !p.inventory.slots[i].is_empty() {
                        to_return.push(std::mem::take(&mut p.inventory.slots[i]));
                    }
                }
                p.inventory.slots[0] = ItemStack::EMPTY;
            } else if let Some(menu) = p.open_menu.take() {
                match menu {
                    OpenMenu::Chest { pos, .. }
                    | OpenMenu::EnderChest { pos, .. }
                    | OpenMenu::ShulkerBox { pos, .. } => {
                        closed_anim_pos = Some(pos);
                    }
                    OpenMenu::CraftingTable { slots, .. } => {
                        for item in slots.into_iter().skip(1) {
                            if !item.is_empty() {
                                to_return.push(item);
                            }
                        }
                    }
                    OpenMenu::Beacon { payment, .. } => {
                        if !payment.is_empty() {
                            to_return.push(payment);
                        }
                    }
                    OpenMenu::Workstation(mut ws) => {
                        to_return.extend(ws.close_drops());
                    }
                    _ => {}
                }
            }
            if !p.inventory.carried.is_empty() {
                to_return.push(std::mem::take(&mut p.inventory.carried));
            }
            for stack in &to_return {
                p.inventory.give_item(stack.item_id, stack.count as u32);
            }
            if !to_return.is_empty() {
                let sid = p.inventory.next_state_id();
                let _ = p.tx.send(encode_play_container_set_content(
                    0,
                    sid,
                    &p.inventory.slots,
                    &p.inventory.carried,
                ));
            }
        }
        if let Some(cpos) = closed_anim_pos {
            let pdim = self
                .players
                .get(handle)
                .map(|p| p.dimension)
                .unwrap_or(DimensionId::Overworld);
            let open_cnt = self
                .players
                .iter()
                .filter(|(_, p)| {
                    p.dimension == pdim && p.open_menu.as_ref().and_then(|m| m.block_pos()) == Some(cpos)
                })
                .count()
                .min(255) as u8;
            let bname = self.world.get_block_in(pdim, cpos).block_name();
            if let Some(bid) = static_registry_protocol_id("minecraft:block", bname) {
                let pkt = encode_play_block_event(cpos, 1, open_cnt, bid);
                for (_, other) in self.players.iter() {
                    if other.dimension == pdim {
                        let _ = other.tx.send(pkt.clone());
                    }
                }
            }
        }
    }

    fn execute_dispenser_fire_in(&mut self, dim: DimensionId, pos: BlockPos, now: u64) {
        let st = self.world.get_block_in(dim, pos);
        let Some(facing) = dispenser_facing(st) else {
            return;
        };
        let (dx, dy, dz) = facing_offset(facing);
        let front_pos = pos.offset(dx, dy, dz);
        let front_state = self.world.get_block_in(dim, front_pos);
        let front_has_container = is_container_block(front_state);

        let seed = now
            .wrapping_mul(6364136223846793005)
            .wrapping_add((pos.x as u64).wrapping_mul(31))
            .wrapping_add((pos.y as u64).wrapping_mul(131))
            .wrapping_add((pos.z as u64).wrapping_mul(997));

        let action = {
            let Some(be) = self.world.ensure_block_entity_in(dim, pos) else {
                return;
            };
            let BlockEntityKind::Dispenser {
                is_dropper,
                ref mut items,
            } = be.kind
            else {
                return;
            };
            dispense_from_slots(
                is_dropper,
                pos,
                facing,
                items,
                front_state,
                front_has_container,
                seed,
            )
        };

        let mut sound_event = 1000_i32; // DISPENSER_DISPENSE
        match action {
            DispenserAction::EmptyClick { pos } => {
                sound_event = 1001; // DISPENSER_FAIL
                let lp = encode_play_level_event(sound_event, pos, 0, false);
                for (_, p) in self.players.iter() {
                    if p.dimension == dim {
                        let _ = p.tx.send(lp.clone());
                    }
                }
                return;
            }
            DispenserAction::DropItem { pos: dpos, vel, stack } => {
                let eid = self.alloc_entity_id();
                self.spawn_world_entity_in(dim, WorldEntity::spawn_item(eid, dpos, vel, stack, 10));
            }
            DispenserAction::TransferToContainer { target_pos, stack } => {
                let inserted = self
                    .world
                    .ensure_block_entity_in(dim, target_pos)
                    .map(|dst| dst.try_insert_one(&stack, dy == -1))
                    .unwrap_or(false);
                if inserted {
                    self.sync_open_block_container_in(dim, target_pos);
                } else {
                    let eid = self.alloc_entity_id();
                    let dpos = Vec3::new(
                        front_pos.x as f64 + 0.5,
                        front_pos.y as f64 + 0.5,
                        front_pos.z as f64 + 0.5,
                    );
                    self.spawn_world_entity_in(
                        dim,
                        WorldEntity::spawn_item(
                            eid,
                            dpos,
                            Vec3::new(dx as f64 * 0.2, 0.15, dz as f64 * 0.2),
                            stack,
                            10,
                        ),
                    );
                }
            }
            DispenserAction::SpawnProjectile {
                kind_name,
                pos: spos,
                vel,
                damage,
            } => {
                sound_event = 1002; // DISPENSER_LAUNCH
                let eid = self.alloc_entity_id();
                if let Some(mut proj) =
                    WorldEntity::spawn_projectile(eid, kind_name, 0, spos, 0.0, 0.0, 0.0, damage)
                {
                    proj.vel = vel;
                    self.spawn_world_entity_in(dim, proj);
                }
            }
            DispenserAction::IgniteTnt { pos: tpos } => {
                let _ = self.world.set_block_and_relight_in(dim, tpos, BlockStateId::AIR);
                self.broadcast_block_changes_in(dim, &[(tpos, BlockStateId::AIR)]);
                self.trigger_explosion_in(
                    dim,
                    Vec3::new(tpos.x as f64 + 0.5, tpos.y as f64 + 0.5, tpos.z as f64 + 0.5),
                    4.0,
                    false,
                );
            }
            DispenserAction::PlaceBlock { pos: bpos, state } => {
                if self.world.set_block_and_relight_in(dim, bpos, state).is_some() {
                    let mut ch = vec![(bpos, state)];
                    {
                        let mut dw = self.world.as_dim_world(dim);
                        ch.extend(propagate_neighbor_updates_ex(
                            &mut dw,
                            &mut self.dim_schedulers[dim_index(dim)],
                            now,
                            &[bpos],
                            dim == DimensionId::Nether,
                        ));
                    }
                    self.broadcast_block_changes_in(dim, &ch);
                }
            }
            DispenserAction::PickupFluid { pos: bpos } => {
                if self.world.set_block_and_relight_in(dim, bpos, BlockStateId::AIR).is_some() {
                    let mut ch = vec![(bpos, BlockStateId::AIR)];
                    {
                        let mut dw = self.world.as_dim_world(dim);
                        ch.extend(propagate_neighbor_updates_ex(
                            &mut dw,
                            &mut self.dim_schedulers[dim_index(dim)],
                            now,
                            &[bpos],
                            dim == DimensionId::Nether,
                        ));
                    }
                    self.broadcast_block_changes_in(dim, &ch);
                }
            }
            DispenserAction::SpawnMobEgg { entity_type, pos: spos } => {
                let eid = self.alloc_entity_id();
                if let Some(mob) = WorldEntity::spawn_mob(eid, &entity_type, spos) {
                    self.spawn_world_entity_in(dim, mob);
                }
            }
        }

        let lp = encode_play_level_event(sound_event, pos, 0, false);
        for (_, p) in self.players.iter() {
            if p.dimension == dim {
                let _ = p.tx.send(lp.clone());
            }
        }
        self.sync_open_block_container_in(dim, pos);
    }

    fn handle_bed_interact(&mut self, handle: PlayerHandle, bed_pos: BlockPos) {
        let Some((player_eid, player_pos, pdim)) = self
            .players
            .get(handle)
            .map(|p| (p.entity_id, p.pos, p.dimension))
        else {
            return;
        };
        let is_overworld = pdim == DimensionId::Overworld;
        let total_overworld = self
            .players
            .iter()
            .filter(|(_, p)| p.dimension == DimensionId::Overworld)
            .count()
            .max(1);
        let pct = self.world.gamerules.players_sleeping_percentage();

        match self.sleep_manager.try_sleep(
            player_eid,
            player_pos,
            bed_pos,
            is_overworld,
            self.world.day_time,
            self.world.raining,
            self.world.thundering,
            total_overworld,
            pct,
        ) {
            BedInteractResult::ExplodeInDimension { pos } => {
                let _ = self.world.set_block_and_relight_in(pdim, pos, BlockStateId::AIR);
                self.broadcast_block_changes_in(pdim, &[(pos, BlockStateId::AIR)]);
                self.trigger_explosion_in(
                    pdim,
                    Vec3::new(pos.x as f64 + 0.5, pos.y as f64 + 0.5, pos.z as f64 + 0.5),
                    BED_EXPLOSION_POWER,
                    true,
                );
            }
            BedInteractResult::SetSpawnAndNotNight { spawn_pos } => {
                if let Some(p) = self.players.get_mut(handle) {
                    p.spawnpoint = Some(spawn_pos);
                    if let Ok(pkt) = encode_play_system_chat("Respawn point set", false) {
                        let _ = p.tx.send(pkt);
                    }
                    if let Ok(pkt) = encode_play_set_action_bar_text(
                        "You can sleep only at night or during thunderstorms",
                    ) {
                        let _ = p.tx.send(pkt);
                    }
                }
            }
            BedInteractResult::TooFar => {
                if let Some(p) = self.players.get(handle) {
                    if let Ok(pkt) = encode_play_set_action_bar_text(
                        "You may not rest now; the bed is too far away",
                    ) {
                        let _ = p.tx.send(pkt);
                    }
                }
            }
            BedInteractResult::StartedSleeping {
                bed_pos,
                sleeping_count,
                required_count,
            } => {
                if let Some(p) = self.players.get_mut(handle) {
                    p.spawnpoint = Some(bed_pos);
                }
                self.award_player_advancements(handle, |adv| adv.check_slept_in_bed());
                let bar_msg = if required_count == usize::MAX {
                    format!("{sleeping_count} player(s) sleeping (night skip disabled)")
                } else {
                    format!("{sleeping_count}/{required_count} players sleeping")
                };
                if let Ok(pkt) = encode_play_set_action_bar_text(&bar_msg) {
                    for (_, p) in self.players.iter() {
                        let _ = p.tx.send(pkt.clone());
                    }
                }
            }
        }
    }

    fn handle_entity_interact(
        &mut self,
        handle: PlayerHandle,
        target_eid: i32,
        hand: InteractionHand,
    ) {
        let Some((player_eid, player_uuid, held_name, offhand, is_survival)) =
            self.players.get(handle).map(|p| {
                let off = hand == InteractionHand::OffHand;
                let st = if off {
                    p.inventory.offhand_item()
                } else {
                    p.inventory.held_item()
                };
                let name = item_by_id(st.item_id).map(|i| i.name.to_string());
                (p.entity_id, p.profile.uuid, name, off, p.gamemode == 0)
            })
        else {
            return;
        };

        let Some(ent_clone) = self
            .entities
            .iter()
            .find_map(|(_, e)| if e.entity_id == target_eid { Some(e.clone()) } else { None })
        else {
            return;
        };

        let now = self.world.game_time as u64;
        let outcome = self.live_entities.interact_entity(
            &ent_clone,
            player_eid,
            player_uuid,
            held_name.as_deref(),
            now,
        );

        match outcome {
            MobInteractOutcome::None => {}
            MobInteractOutcome::ConsumedItem {
                hearts,
                tamed,
                toggled_sit,
            } => {
                if !toggled_sit && is_survival {
                    if let Some(p) = self.players.get_mut(handle) {
                        if let Some((slot_idx, updated)) = p.inventory.consume_one(offhand) {
                            let sid = p.inventory.next_state_id();
                            let _ = p.tx.send(encode_play_container_set_slot(
                                0, sid, slot_idx, &updated,
                            ));
                        }
                    }
                }
                if hearts || tamed {
                    let ev_status = if tamed { 7_i8 } else { 18_i8 }; // TAME_SUCCEEDED / LOVE_HEARTS
                    let ev = encode_play_entity_event(target_eid, ev_status);
                    for (_, p) in self.players.iter() {
                        let _ = p.tx.send(ev.clone());
                    }
                    self.award_player_advancements(handle, |adv| {
                        if tamed {
                            adv.check_tamed_animal()
                        } else {
                            adv.check_bred_animals()
                        }
                    });
                }
            }
            MobInteractOutcome::OpenVillagerTrade {
                villager_eid,
                profession,
                level,
                xp,
            } => {
                if let Some(p) = self.players.get_mut(handle) {
                    let cid = p.next_container_id;
                    p.next_container_id = (p.next_container_id % 100) + 1;
                    let ws = WorkstationMenu::new_merchant_default(
                        cid,
                        villager_eid,
                        profession,
                        level,
                        xp,
                    );
                    p.inventory.next_state_id();
                    let packets = ws.open_packets(&p.inventory);
                    p.open_menu = Some(OpenMenu::Workstation(ws));
                    for pkt in packets {
                        let _ = p.tx.send(pkt);
                    }
                }
            }
            MobInteractOutcome::MountedVehicle {
                vehicle_eid,
                passengers,
            } => {
                let pkt = encode_play_set_passengers(vehicle_eid, &passengers);
                for (_, p) in self.players.iter() {
                    let _ = p.tx.send(pkt.clone());
                }
            }
        }
    }

    fn damage_player(&mut self, handle: PlayerHandle, amount: f32, reason: &str) {
        self.damage_player_from(handle, amount, reason, None);
    }

    fn damage_player_from(
        &mut self,
        handle: PlayerHandle,
        amount: f32,
        reason: &str,
        attacker: Option<(Vec3, Option<&str>)>,
    ) {
        if amount <= 0.0 {
            return;
        }
        if reason.contains("fell") && !self.world.gamerules.fall_damage() {
            return;
        }
        let keep_inv = self.world.gamerules.keep_inventory();
        let immediate_respawn = self.world.gamerules.immediate_respawn();
        let mut hurt_pkt = None;
        let mut totem_used = false;
        let mut totem_eid = 0i32;
        let mut death_info: Option<(i32, String, Vec3, Vec<ItemStack>)> = None;

        if let Some(p) = self.players.get_mut(handle) {
            if p.dead || p.gamemode != 0 {
                return;
            }
            let bypasses_armor = reason.contains("fell")
                || reason.contains("starved")
                || reason.contains("magic")
                || reason.contains("withered")
                || reason.contains("poison");
            if !bypasses_armor && p.is_blocking && p.shield_cooldown_ticks == 0 {
                let (apos, weapon) = attacker.unwrap_or((
                    Vec3::new(
                        p.pos.x - (p.yaw as f64).to_radians().sin() * 2.0,
                        p.pos.y,
                        p.pos.z + (p.yaw as f64).to_radians().cos() * 2.0,
                    ),
                    None,
                ));
                let s_out = evaluate_shield_block(
                    p.pos,
                    p.yaw,
                    p.is_blocking,
                    p.shield_cooldown_ticks,
                    apos,
                    weapon,
                    amount,
                );
                if s_out.blocked {
                    let shield_slot = {
                        let off = &p.inventory.slots[PlayerInventory::OFFHAND_SLOT];
                        let held_idx = p.inventory.held_slot_index();
                        let off_is_shield = !off.is_empty()
                            && item_by_id(off.item_id)
                                .map(|i| i.name == "minecraft:shield")
                                .unwrap_or(false);
                        if off_is_shield {
                            Some(PlayerInventory::OFFHAND_SLOT)
                        } else if !p.inventory.slots[held_idx].is_empty()
                            && item_by_id(p.inventory.slots[held_idx].item_id)
                                .map(|i| i.name == "minecraft:shield")
                                .unwrap_or(false)
                        {
                            Some(held_idx)
                        } else {
                            None
                        }
                    };
                    if let Some(ss) = shield_slot {
                        let dmg_uses = (amount.floor() as i32).max(1);
                        let seed = (self.world.game_time as u64).wrapping_add(p.entity_id as u64);
                        if Self::apply_item_durability(&mut p.inventory.slots[ss], dmg_uses, seed)
                            || !p.inventory.slots[ss].is_empty()
                        {
                            let updated = p.inventory.slots[ss].clone();
                            let sid = p.inventory.next_state_id();
                            let _ = p.tx.send(encode_play_container_set_slot(0, sid, ss as i16, &updated));
                        }
                    }
                    if s_out.shield_disabled {
                        p.shield_cooldown_ticks = SHIELD_DISABLE_TICKS;
                        p.is_blocking = false;
                        let _ = p.tx.send(encode_play_entity_event(p.entity_id, 30));
                    } else {
                        let _ = p.tx.send(encode_play_entity_event(p.entity_id, 29));
                    }
                    return;
                }
            }
            // Exact vanilla armor mitigation (CombatRules.getDamageAfterAbsorb) unless bypasses_armor
            let after_armor = if bypasses_armor {
                amount
            } else {
                let mut total_armor = 0.0_f32;
                let mut total_tough = 0.0_f32;
                for slot in 5..=8 {
                    let st = &p.inventory.slots[slot];
                    if !st.is_empty() {
                        let cs = item_combat_stats(st.item_id);
                        total_armor += cs.armor;
                        total_tough += cs.armor_toughness;
                    }
                }
                let f = (total_armor / 5.0)
                    .max(total_armor - 4.0 * amount / (total_tough + 8.0))
                    .clamp(0.0, 20.0);
                amount * (1.0 - f / 25.0)
            };
            // Vanilla Resistance effect (20% reduction per level) + Protection EPF
            let res_amp = p
                .effects
                .iter()
                .find(|e| e.name == "minecraft:resistance")
                .map(|e| (e.amplifier + 1).clamp(1, 5))
                .unwrap_or(0);
            let after_res = if res_amp > 0 && !reason.contains("command") && !reason.contains("starved") {
                after_armor * (1.0 - 0.2 * (res_amp as f32)).max(0.0)
            } else {
                after_armor
            };
            let is_fall = reason.contains("fell");
            let is_fire = reason.contains("burn") || reason.contains("lava") || reason.contains("fire");
            let is_blast = reason.contains("blew");
            let is_proj = reason.contains("shot") || reason.contains("arrow");
            let mut epf = 0i32;
            if !reason.contains("command") && !reason.contains("starved") {
                for slot in 5..=8 {
                    let st = &p.inventory.slots[slot];
                    if st.is_empty() {
                        continue;
                    }
                    for (eid, lvl) in read_item_enchantments(st) {
                        let l = lvl as i32;
                        match eid.as_str() {
                            "minecraft:protection" => epf += l,
                            "minecraft:feather_falling" if is_fall => epf += l * 3,
                            "minecraft:fire_protection" if is_fire => epf += l * 2,
                            "minecraft:blast_protection" if is_blast => epf += l * 2,
                            "minecraft:projectile_protection" if is_proj => epf += l * 2,
                            _ => {}
                        }
                    }
                }
            }
            let effective = after_res * (1.0 - (epf.min(20) as f32) / 25.0);

            if (p.health - effective) <= 0.0 && !reason.contains("command") && !reason.contains("void") {
                let totem_id = mc_data::items::item_by_name("minecraft:totem_of_undying").map(|i| i.id);
                let held_idx = p.inventory.held_slot_index();
                let totem_slot = totem_id.and_then(|tid| {
                    if p.inventory.slots[PlayerInventory::OFFHAND_SLOT].item_id == tid
                        && !p.inventory.slots[PlayerInventory::OFFHAND_SLOT].is_empty()
                    {
                        Some(PlayerInventory::OFFHAND_SLOT)
                    } else if p.inventory.slots[held_idx].item_id == tid
                        && !p.inventory.slots[held_idx].is_empty()
                    {
                        Some(held_idx)
                    } else {
                        None
                    }
                });
                if let Some(tslot) = totem_slot {
                    let off = tslot == PlayerInventory::OFFHAND_SLOT;
                    if let Some((si, updated)) = p.inventory.consume_one(off) {
                        let sid = p.inventory.next_state_id();
                        let _ = p.tx.send(encode_play_container_set_slot(0, sid, si, &updated));
                    }
                    p.health = 1.0;
                    p.fall_distance = 0.0;
                    let removed_ids: Vec<i32> = p.effects.iter().map(|e| e.effect_id).collect();
                    p.effects.clear();
                    for eid in removed_ids {
                        let _ = p.tx.send(encode_play_remove_mob_effect(p.entity_id, eid));
                    }
                    let _ = p.tx.send(encode_play_set_health(p.health, p.food, p.saturation));
                    totem_used = true;
                    totem_eid = p.entity_id;
                }
            }

            if !totem_used {
                if !bypasses_armor && amount > 0.0 {
                    let armor_wear = ((amount / 4.0).floor() as i32).max(1);
                    let seed_base = self.world.game_time as u64;
                    for aslot in 5..=8usize {
                        if p.inventory.slots[aslot].is_empty() {
                            continue;
                        }
                        if Self::apply_item_durability(
                            &mut p.inventory.slots[aslot],
                            armor_wear,
                            seed_base.wrapping_add(aslot as u64),
                        ) || !p.inventory.slots[aslot].is_empty()
                        {
                            let updated = p.inventory.slots[aslot].clone();
                            let sid = p.inventory.next_state_id();
                            let _ = p.tx.send(encode_play_container_set_slot(
                                0,
                                sid,
                                aslot as i16,
                                &updated,
                            ));
                        }
                    }
                }
                p.health = (p.health - effective).max(0.0);
                p.food_exhaustion = (p.food_exhaustion + 0.1).min(40.0);
                let _ = p
                    .tx
                    .send(encode_play_set_health(p.health, p.food, p.saturation));
                hurt_pkt = Some(encode_play_hurt_animation(p.entity_id, 0.0));
                if p.health <= 0.0 {
                    p.dead = true;
                    let death_bp = BlockPos::new(
                        p.pos.x.floor() as i32,
                        p.pos.y.floor() as i32,
                        p.pos.z.floor() as i32,
                    );
                    p.last_death = Some(("minecraft:overworld".into(), death_bp));
                    if let Some(menu) = p.open_menu.take() {
                        let _ = p.tx.send(encode_play_container_close(menu.container_id()));
                    }
                    let mut drops = Vec::new();
                    if !keep_inv {
                        for s in p.inventory.slots.iter_mut() {
                            if !s.is_empty() {
                                drops.push(std::mem::take(s));
                            }
                        }
                    }
                    death_info = Some((
                        p.entity_id,
                        format!("{} {reason}", p.profile.name),
                        p.pos,
                        drops,
                    ));
                }
            }
        }

        if totem_used {
            let pkt = encode_play_entity_event(totem_eid, 35);
            for (_, other) in self.players.iter() {
                let _ = other.tx.send(pkt.clone());
            }
            let _ = self.give_player_effect(handle, "minecraft:regeneration", 900, 1);
            let _ = self.give_player_effect(handle, "minecraft:absorption", 100, 1);
            let _ = self.give_player_effect(handle, "minecraft:fire_resistance", 800, 0);
            self.award_player_advancements(handle, |adv| adv.check_used_totem());
            return;
        }

        if let Some(hp) = hurt_pkt {
            for (_, other) in self.players.iter() {
                let _ = other.tx.send(hp.clone());
            }
        }
        if let Some((eid, msg, pos, drops)) = death_info {
            let death_ev = encode_play_entity_event(eid, 3);
            let chat_pkt = encode_play_system_chat(&msg, false).unwrap_or_default();
            for (ph, other) in self.players.iter() {
                let _ = other.tx.send(death_ev.clone());
                let _ = other.tx.send(chat_pkt.clone());
                if ph == handle && !immediate_respawn {
                    if let Ok(kill_pkt) = encode_play_player_combat_kill(eid, &msg) {
                        let _ = other.tx.send(kill_pkt);
                    }
                }
            }
            let pdim = self
                .players
                .get(handle)
                .map(|p| p.dimension)
                .unwrap_or(DimensionId::Overworld);
            for stack in drops {
                let ieid = self.alloc_entity_id();
                self.spawn_world_entity_in(
                    pdim,
                    WorldEntity::spawn_item(
                        ieid,
                        Vec3::new(pos.x, pos.y + 0.5, pos.z),
                        Vec3::new(0.0, 0.2, 0.0),
                        stack,
                        10,
                    ),
                );
            }
            if immediate_respawn {
                self.handle_respawn(handle);
            }
        }
    }

    fn handle_respawn(&mut self, handle: PlayerHandle) {
        let old_dim = self
            .players
            .get(handle)
            .map(|p| p.dimension)
            .unwrap_or(DimensionId::Overworld);
        let spawn_pos = self
            .players
            .get(handle)
            .and_then(|p| p.spawnpoint)
            .unwrap_or(self.world.spawn_pos);
        let spawn_vec = Vec3::new(
            spawn_pos.x as f64 + 0.5,
            spawn_pos.y as f64,
            spawn_pos.z as f64 + 0.5,
        );
        let hashed_seed = self.world.hashed_seed;
        let dim_type = self.overworld_dim_id;
        let respawn_is_flat = self.is_flat_dim(DimensionId::Overworld);
        let respawn_sea_level = self.sea_level_for(DimensionId::Overworld);

        if let Some(p) = self.players.get_mut(handle) {
            if p.dimension != DimensionId::Overworld {
                let old_dim = p.dimension;
                for &old_cp in &p.loaded_chunks {
                    self.dim_tickets[dim_index(old_dim)].remove_player_ticket(old_cp);
                }
                p.dimension = DimensionId::Overworld;
                p.loaded_chunks.clear();
                p.pending_chunks.clear();
            }
            p.health = 20.0;
            p.food = 20;
            p.saturation = 5.0;
            p.fall_distance = 0.0;
            p.air_ticks = 300;
            p.fire_ticks = 0;
            p.effects.clear();
            p.dead = false;
            p.pos = spawn_vec;
            p.on_ground = true;

            let respawn = PlayRespawnPacket {
                dimension_type_id: dim_type,
                dimension_name: "minecraft:overworld".into(),
                hashed_seed,
                game_type: p.gamemode,
                previous_game_type: Some(p.gamemode),
                is_debug: false,
                is_flat: respawn_is_flat,
                last_death_location: p.last_death.clone(),
                portal_cooldown: 0,
                sea_level: respawn_sea_level,
                data_to_keep: 0,
            };
            let _ = p.tx.send(respawn.encode());
            let _ = p
                .tx
                .send(encode_play_set_health(p.health, p.food, p.saturation));
            let _ = p.tx.send(abilities_packet_for_gamemode(p.gamemode));
            let tp_id = p.next_teleport_id;
            p.next_teleport_id += 1;
            let _ = p.tx.send(encode_play_player_position(
                tp_id,
                spawn_vec,
                Vec3::ZERO,
                0.0,
                0.0,
                0,
            ));
            let sid = p.inventory.next_state_id();
            let _ = p.tx.send(encode_play_container_set_content(
                0,
                sid,
                &p.inventory.slots,
                &p.inventory.carried,
            ));
            stream_chunks_for_player(p, &mut self.dim_tickets);
        }
        self.sync_player_dim_transition(handle, old_dim, DimensionId::Overworld);
    }

    fn sync_player_dim_transition(
        &self,
        handle: PlayerHandle,
        old_dim: DimensionId,
        new_dim: DimensionId,
    ) {
        let Some(p) = self.players.get(handle) else {
            return;
        };
        let p_eid = p.entity_id;
        let p_tx = p.tx.clone();
        let spawn_pkt = encode_play_add_entity(
            p_eid,
            p.profile.uuid,
            ENTITY_TYPE_PLAYER_ID,
            p.pos,
            Vec3::ZERO,
            p.pitch,
            p.yaw,
            p.yaw,
            0,
        );
        let equip_pkt = encode_play_set_equipment(p_eid, &Self::player_equipment_pairs(p)).ok();
        let flags_pkt = encode_play_set_entity_data(
            p_eid,
            &[EntityDataValue::Byte(0, Self::player_flags_byte(p))],
        );
        let rm_pkt = if old_dim != new_dim {
            Some(encode_play_remove_entities(&[p_eid]))
        } else {
            None
        };

        for (other_h, other) in self.players.iter() {
            if other_h == handle {
                continue;
            }
            if other.dimension == new_dim {
                let _ = other.tx.send(spawn_pkt.clone());
                if let Some(ref ep) = equip_pkt {
                    let _ = other.tx.send(ep.clone());
                }
                let _ = other.tx.send(flags_pkt.clone());

                let _ = p_tx.send(encode_play_add_entity(
                    other.entity_id,
                    other.profile.uuid,
                    ENTITY_TYPE_PLAYER_ID,
                    other.pos,
                    Vec3::ZERO,
                    other.pitch,
                    other.yaw,
                    other.yaw,
                    0,
                ));
                if let Ok(ep) =
                    encode_play_set_equipment(other.entity_id, &Self::player_equipment_pairs(other))
                {
                    let _ = p_tx.send(ep);
                }
                let _ = p_tx.send(encode_play_set_entity_data(
                    other.entity_id,
                    &[EntityDataValue::Byte(0, Self::player_flags_byte(other))],
                ));
            } else if let Some(ref rm) = rm_pkt {
                if other.dimension == old_dim {
                    let _ = other.tx.send(rm.clone());
                }
            }
        }

        for (_, ent) in self.entities.iter() {
            if self.entity_dim(ent.entity_id) != new_dim {
                continue;
            }
            let _ = p_tx.send(encode_play_add_entity(
                ent.entity_id,
                ent.uuid,
                ent.entity_type_id,
                ent.pos,
                ent.vel,
                ent.pitch,
                ent.yaw,
                ent.yaw,
                ent.add_entity_data_field(),
            ));
            if let EntityKind::Item { ref stack, .. } = ent.kind {
                let _ = p_tx.send(encode_play_set_entity_data(
                    ent.entity_id,
                    &[EntityDataValue::ItemStack(8, stack.clone())],
                ));
            }
        }
    }

    fn dim_type_id(&self, dim: DimensionId) -> i32 {
        match dim {
            DimensionId::Overworld => self.overworld_dim_id,
            DimensionId::Nether => self.nether_dim_id,
            DimensionId::End => self.end_dim_id,
        }
    }

    fn switch_dimension(&mut self, handle: PlayerHandle, target: DimensionId) {
        let Some((old_dim, old_pos)) = self.players.get(handle).map(|p| (p.dimension, p.pos)) else {
            return;
        };
        let old_bp = BlockPos::new(
            old_pos.x.floor() as i32,
            old_pos.y.floor() as i32,
            old_pos.z.floor() as i32,
        );
        let dest_bp = match (old_dim, target) {
            (DimensionId::Overworld, DimensionId::Nether)
            | (DimensionId::Nether, DimensionId::Overworld) => {
                let from_nether = old_dim == DimensionId::Nether;
                let scaled = scale_portal_coords(old_bp, from_nether);
                let (min_y, max_y) = if target == DimensionId::Nether {
                    (1, 120)
                } else {
                    (-60, 250)
                };
                let mut dw = self.world.as_dim_world(target);
                if let Some(found) = find_nearby_nether_portal(&mut dw, scaled, 16, min_y, max_y) {
                    found
                } else {
                    let _ = create_nether_portal_frame(&mut dw, scaled, true);
                    scaled
                }
            }
            (_, DimensionId::End) => {
                {
                    let mut dw = self.world.as_dim_world(DimensionId::End);
                    let _ = build_end_spawn_platform(&mut dw);
                }
                if self.dragon_fight.is_none() {
                    let portal_origin = BlockPos::new(0, 64, 0);
                    let mut fight = EndDragonFight::new(self.world.seed, portal_origin);
                    let deid = self.alloc_entity_id();
                    fight.dragon_eid = Some(deid);
                    let spikes = compute_end_spikes(self.world.seed);
                    let exit_blocks = build_exit_portal_blocks(portal_origin, false, false);
                    {
                        let mut dw = self.world.as_dim_world(DimensionId::End);
                        for sp in spikes {
                            for (bp, st) in build_end_spike_blocks(&sp) {
                                dw.set_block_state(bp, st);
                            }
                        }
                        for (bp, st) in exit_blocks {
                            dw.set_block_state(bp, st);
                        }
                    }
                    for sp in spikes {
                        let ceid = self.alloc_entity_id();
                        fight.crystals.push(mc_world::EndCrystalState {
                            entity_id: ceid,
                            pos: sp.crystal_pos(),
                            alive: true,
                        });
                    }
                    self.dragon_fight = Some(fight);
                }
                BlockPos::new(100, 50, 0)
            }
            (_, DimensionId::Overworld) => self.world.spawn_pos,
            (_, DimensionId::Nether) => BlockPos::new(0, 64, 0),
        };
        let dest_vec = Vec3::new(
            dest_bp.x as f64 + 0.5,
            dest_bp.y as f64,
            dest_bp.z as f64 + 0.5,
        );
        let center = dest_bp.chunk_pos();
        let dim_type_id = self.dim_type_id(target);
        let hashed_seed = self.world.hashed_seed;
        let dragon_boss_bar = self
            .dragon_fight
            .as_ref()
            .filter(|f| !f.dragon_killed && target == DimensionId::End)
            .map(|f| (self.dragon_boss_uuid, f.boss_progress()));
        let dragon_uuid = self.dragon_boss_uuid;
        let target_is_flat = self.is_flat_dim(target);
        let target_sea_level = self.sea_level_for(target);

        let mut init_target_chunks: Vec<ChunkPos> = Vec::new();
        if let Some(p) = self.players.get_mut(handle) {
            for &old_cp in &p.loaded_chunks {
                self.dim_tickets[dim_index(old_dim)].remove_player_ticket(old_cp);
            }
            if old_dim == DimensionId::End && target != DimensionId::End {
                let _ = p.tx.send(encode_play_boss_event_remove(dragon_uuid));
            }
            p.dimension = target;
            p.pos = dest_vec;
            p.fall_distance = 0.0;
            p.portal_cooldown = p.portal_cooldown.max(80);
            p.center_chunk = center;
            p.loaded_chunks.clear();
            p.pending_chunks.clear();
            p.open_menu = None;

            let respawn = PlayRespawnPacket {
                dimension_type_id: dim_type_id,
                dimension_name: target.name().to_string(),
                hashed_seed,
                game_type: p.gamemode,
                previous_game_type: Some(p.gamemode),
                is_debug: false,
                is_flat: target_is_flat,
                last_death_location: p.last_death.clone(),
                portal_cooldown: p.portal_cooldown as i32,
                sea_level: target_sea_level,
                data_to_keep: 3, // KEEP_ALL_DATA
            };
            let _ = p.tx.send(respawn.encode());
            if let Some((duuid, dprog)) = dragon_boss_bar {
                if let Ok(bpkt) = encode_play_boss_event_add(
                    duuid,
                    &text_component("Ender Dragon"),
                    dprog,
                    BossBarColor::Pink,
                    BossBarOverlay::Progress,
                    false,
                    true,
                    false,
                ) {
                    let _ = p.tx.send(bpkt);
                }
            }
            let _ = p.tx.send(abilities_packet_for_gamemode(p.gamemode));
            let _ = p
                .tx
                .send(encode_play_set_health(p.health, p.food, p.saturation));
            let _ = p
                .tx
                .send(encode_play_set_chunk_cache_center(center.x, center.z));

            let init_r = p.view_distance.min(2);
            let _ = p.tx.send(encode_play_chunk_batch_start());
            let mut sent = 0;
            for dz in -p.view_distance..=p.view_distance {
                for dx in -p.view_distance..=p.view_distance {
                    let cp = ChunkPos::new(center.x + dx, center.z + dz);
                    p.loaded_chunks.insert(cp);
                    self.dim_tickets[dim_index(target)].add_player_ticket(cp);
                    if dx.abs().max(dz.abs()) <= init_r {
                        let chunk = self.world.get_or_load_chunk_in(target, cp);
                        let _ = p.tx.send(encode_play_level_chunk_with_light(chunk));
                        init_target_chunks.push(cp);
                        sent += 1;
                    } else {
                        p.pending_chunks.insert(cp);
                    }
                }
            }
            let _ = p.tx.send(encode_play_chunk_batch_finished(sent));
            p.unacknowledged_batches = p.unacknowledged_batches.saturating_add(1);

            let tp_id = p.next_teleport_id;
            p.next_teleport_id += 1;
            let _ = p.tx.send(encode_play_player_position(
                tp_id,
                dest_vec,
                Vec3::ZERO,
                p.yaw,
                p.pitch,
                0,
            ));
            let pname = p.profile.name.clone();
            let p_tx = p.tx.clone();
            let awarded = p.advancements.check_dimension_entered(target.name());
            if !awarded.is_empty() {
                self.announce_advancements(&pname, awarded);
            }
            if target == DimensionId::End {
                self.send_end_boss_entities(&p_tx);
            }
        }
        if !init_target_chunks.is_empty() {
            self.load_entities_for_chunks_in(target, &init_target_chunks);
        }
        self.sync_player_dim_transition(handle, old_dim, target);
    }

    fn kick_player_by_name(&mut self, name: &str, reason: &str) -> bool {
        let target = self
            .players
            .iter()
            .find_map(|(h, p)| {
                if p.profile.name.eq_ignore_ascii_case(name) {
                    Some(h)
                } else {
                    None
                }
            });
        if let Some(h) = target {
            if let Some(p) = self.players.get(h) {
                if let Ok(pkt) = encode_play_disconnect(reason) {
                    let _ = p.tx.send(pkt);
                }
            }
            true
        } else {
            false
        }
    }

    fn execute_admin_or_console(
        &mut self,
        raw: &str,
        ctx: &SharedContext,
        stop_signal: &mut Option<oneshot::Sender<()>>,
    ) -> (String, bool) {
        let action = commands::parse_command(raw, Vec3::ZERO);
        match action {
            CommandAction::Reply(msg) => (msg, false),
            CommandAction::ListPlayers => {
                let names: Vec<String> = self
                    .players
                    .iter()
                    .map(|(_, pl)| pl.profile.name.clone())
                    .collect();
                (
                    format!(
                        "There are {} of a max of {} players online: {}",
                        names.len(),
                        ctx.config.max_players,
                        names.join(", ")
                    ),
                    false,
                )
            }
            CommandAction::Seed => (format!("Seed: [{}]", self.world.seed), false),
            CommandAction::SaveAll => {
                self.save_all_players();
                match self.world.save_dirty_chunks() {
                    Ok(n) => (
                        format!("Saved the game ({n} dirty chunk(s), level.dat, and playerdata)"),
                        false,
                    ),
                    Err(e) => (format!("Save failed: {e}"), false),
                }
            }
            CommandAction::SetWeather {
                raining,
                thundering,
                duration_ticks,
            } => {
                self.apply_weather(raining, thundering, duration_ticks);
                let label = if !raining {
                    "clear"
                } else if thundering {
                    "rain & thunder"
                } else {
                    "rain"
                };
                (format!("Set the weather to {label}"), false)
            }
            CommandAction::SetTime(ticks) => {
                self.world.day_time = ticks;
                let tp = encode_play_set_time(
                    self.world.game_time,
                    &[(self.overworld_clock_id, ticks, 0.0, 1.0)],
                );
                for (_, other) in self.players.iter() {
                    let _ = other.tx.send(tp.clone());
                }
                (format!("Set the time to {ticks}"), false)
            }
            CommandAction::QueryTime => (
                format!(
                    "The time is {} (game_time={})",
                    self.world.day_time % 24000,
                    self.world.game_time
                ),
                false,
            ),
            CommandAction::Op(name) => {
                let uuid = offline_player_uuid(&name);
                if self.admin.add_op(uuid, &name) {
                    (format!("Made {name} a server operator"), false)
                } else {
                    (format!("{name} is already an operator"), false)
                }
            }
            CommandAction::Deop(name) => {
                if self.admin.remove_op(&name) {
                    (format!("Made {name} no longer a server operator"), false)
                } else {
                    (format!("{name} is not an operator"), false)
                }
            }
            CommandAction::Ban { player, reason } => {
                let uuid = offline_player_uuid(&player);
                self.admin.add_ban(uuid, &player, &reason, "Server");
                self.kick_player_by_name(&player, &format!("You are banned: {reason}"));
                (format!("Banned {player}: {reason}"), false)
            }
            CommandAction::Pardon(player) => {
                if self.admin.remove_ban(&player) {
                    (format!("Unbanned {player}"), false)
                } else {
                    (format!("{player} is not banned"), false)
                }
            }
            CommandAction::Kick { player, reason } => {
                if self.kick_player_by_name(&player, &reason) {
                    (format!("Kicked {player}: {reason}"), false)
                } else {
                    (format!("Player {player} is not online"), false)
                }
            }
            CommandAction::Whitelist { action, player } => match action.as_str() {
                "on" => {
                    self.admin.whitelist_enabled = true;
                    ("Whitelist is now turned on".into(), false)
                }
                "off" => {
                    self.admin.whitelist_enabled = false;
                    ("Whitelist is now turned off".into(), false)
                }
                "list" => {
                    let names: Vec<&str> = self
                        .admin
                        .whitelist
                        .iter()
                        .map(|w| w.name.as_str())
                        .collect();
                    (
                        format!(
                            "There are {} whitelisted player(s): {}",
                            names.len(),
                            names.join(", ")
                        ),
                        false,
                    )
                }
                "add" => {
                    if let Some(name) = player {
                        let uuid = offline_player_uuid(&name);
                        self.admin.add_whitelist(uuid, &name);
                        (format!("Added {name} to the whitelist"), false)
                    } else {
                        ("Usage: /whitelist add <player>".into(), false)
                    }
                }
                "remove" => {
                    if let Some(name) = player {
                        self.admin.remove_whitelist(&name);
                        (format!("Removed {name} from the whitelist"), false)
                    } else {
                        ("Usage: /whitelist remove <player>".into(), false)
                    }
                }
                _ => ("Usage: /whitelist <on|off|list|add|remove> [player]".into(), false),
            },
            CommandAction::StopServer => {
                self.save_all_players();
                let _ = self.world.save_dirty_chunks();
                if let Ok(pkt) = encode_play_system_chat("Stopping the server", false) {
                    for (_, other) in self.players.iter() {
                        let _ = other.tx.send(pkt.clone());
                    }
                }
                if let Some(sig) = stop_signal.take() {
                    let _ = sig.send(());
                }
                ("Stopping the server".into(), true)
            }
            _ => ("That command requires an in-game player context.".into(), false),
        }
    }

    fn handle_jsonrpc(
        &mut self,
        method: &str,
        params: serde_json::Value,
        stop_signal: &mut Option<oneshot::Sender<()>>,
    ) -> (Result<serde_json::Value, (i32, String)>, bool) {
        use serde_json::json;
        match method {
            "minecraft:server/status" => {
                let players: Vec<serde_json::Value> = self
                    .players
                    .iter()
                    .map(|(_, p)| json!({ "id": p.profile.uuid.to_string(), "name": p.profile.name }))
                    .collect();
                (
                    Ok(json!({
                        "started": true,
                        "players": players,
                        "version": {
                            "name": VERSION_NAME,
                            "protocol": PROTOCOL_VERSION
                        }
                    })),
                    false,
                )
            }
            "minecraft:players" => {
                let players: Vec<serde_json::Value> = self
                    .players
                    .iter()
                    .map(|(_, p)| json!({ "id": p.profile.uuid.to_string(), "name": p.profile.name }))
                    .collect();
                (Ok(json!(players)), false)
            }
            "minecraft:server/save" => {
                self.save_all_players();
                match self.world.save_dirty_chunks() {
                    Ok(_) => (Ok(json!(true)), false),
                    Err(e) => (Err((-32000, e)), false),
                }
            }
            "minecraft:server/stop" => {
                self.save_all_players();
                let _ = self.world.save_dirty_chunks();
                if let Some(sig) = stop_signal.take() {
                    let _ = sig.send(());
                }
                (Ok(json!(true)), true)
            }
            "minecraft:server/system_message" => {
                let msg = params
                    .pointer("/message/literal")
                    .or_else(|| params.get("message"))
                    .and_then(|v| v.as_str())
                    .unwrap_or("");
                if let Ok(pkt) = encode_play_system_chat(msg, false) {
                    for (_, other) in self.players.iter() {
                        let _ = other.tx.send(pkt.clone());
                    }
                }
                (Ok(json!(true)), false)
            }
            "minecraft:operators" => {
                let ops: Vec<serde_json::Value> = self
                    .admin
                    .ops
                    .iter()
                    .map(|o| {
                        json!({
                            "player": { "id": o.uuid, "name": o.name },
                            "permissionLevel": o.level,
                            "bypassesPlayerLimit": o.bypasses_player_limit
                        })
                    })
                    .collect();
                (Ok(json!(ops)), false)
            }
            "minecraft:operators/add" => {
                if let Some(name) = params.pointer("/add/0/player/name").or_else(|| params.get("name")).and_then(|v| v.as_str()) {
                    self.admin.add_op(offline_player_uuid(name), name);
                }
                (Ok(json!(true)), false)
            }
            "minecraft:operators/remove" => {
                if let Some(name) = params.pointer("/remove/0/name").or_else(|| params.get("name")).and_then(|v| v.as_str()) {
                    self.admin.remove_op(name);
                }
                (Ok(json!(true)), false)
            }
            "minecraft:allowlist" => {
                let list: Vec<serde_json::Value> = self
                    .admin
                    .whitelist
                    .iter()
                    .map(|w| json!({ "id": w.uuid, "name": w.name }))
                    .collect();
                (Ok(json!(list)), false)
            }
            "minecraft:bans" => {
                let list: Vec<serde_json::Value> = self
                    .admin
                    .bans
                    .iter()
                    .map(|b| {
                        json!({
                            "player": { "id": b.uuid, "name": b.name },
                            "reason": b.reason,
                            "source": b.source,
                            "expires": b.expires
                        })
                    })
                    .collect();
                (Ok(json!(list)), false)
            }
            other => (Err((-32601, format!("Method not found: {other}"))), false),
        }
    }
}

fn int_to_bossbar_color(c: i32) -> BossBarColor {
    match c {
        0 => BossBarColor::Pink,
        1 => BossBarColor::Blue,
        2 => BossBarColor::Red,
        3 => BossBarColor::Green,
        4 => BossBarColor::Yellow,
        5 => BossBarColor::Purple,
        _ => BossBarColor::White,
    }
}

fn int_to_bossbar_overlay(o: i32) -> BossBarOverlay {
    match o {
        1 => BossBarOverlay::Notched6,
        2 => BossBarOverlay::Notched10,
        3 => BossBarOverlay::Notched12,
        4 => BossBarOverlay::Notched20,
        _ => BossBarOverlay::Progress,
    }
}

fn resolve_player_movement(
    p: &mut PlayerEntity,
    world: &mut WorldStore,
    prev_pos: Vec3,
    prev_on_ground: bool,
) -> f32 {
    let feet = BlockPos::new(
        p.pos.x.floor() as i32,
        p.pos.y.floor() as i32,
        p.pos.z.floor() as i32,
    );
    let below = BlockPos::new(
        p.pos.x.floor() as i32,
        (p.pos.y - 0.2).floor() as i32,
        p.pos.z.floor() as i32,
    );
    let feet_st = world.get_block_in(p.dimension, feet);
    let below_st = world.get_block_in(p.dimension, below);
    let feet_name = feet_st.block_name();
    let below_name = below_st.block_name();
    let in_water = block_behavior(feet_st.0).kind == KIND_WATER || feet_name == "minecraft:bubble_column";
    let in_fall_resetter = in_water
        || matches!(
            feet_name,
            "minecraft:cobweb"
                | "minecraft:ladder"
                | "minecraft:vine"
                | "minecraft:weeping_vines"
                | "minecraft:twisting_vines"
                | "minecraft:scaffolding"
                | "minecraft:sweet_berry_bush"
                | "minecraft:powder_snow"
        )
        || p.effects.iter().any(|e| e.name == "minecraft:slow_falling");

    p.is_swimming = p.is_sprinting && in_water;

    let dx = p.pos.x - prev_pos.x;
    let dz = p.pos.z - prev_pos.z;
    let horiz = (dx * dx + dz * dz).sqrt() as f32;
    if p.gamemode == 0 && !p.dead {
        if in_water && horiz > 0.0 {
            p.food_exhaustion = (p.food_exhaustion + 0.01 * horiz).min(40.0);
        } else if p.is_sprinting && horiz > 0.0 {
            p.food_exhaustion = (p.food_exhaustion + 0.1 * horiz).min(40.0);
        }
        if prev_on_ground && !p.on_ground && p.pos.y > prev_pos.y {
            let jump_ex = if p.is_sprinting { 0.2 } else { 0.05 };
            p.food_exhaustion = (p.food_exhaustion + jump_ex).min(40.0);
        }
    }

    if p.gamemode != 0 || p.dead || in_fall_resetter {
        p.fall_distance = 0.0;
        return 0.0;
    }

    if p.pos.y < prev_pos.y {
        p.fall_distance += prev_pos.y - p.pos.y;
    }
    let mut damage = 0.0_f32;
    if p.on_ground {
        p.is_fall_flying = false;
        if p.fall_distance > 3.0 {
            let raw = (p.fall_distance - 3.0).floor() as f32;
            damage = if below_name == "minecraft:slime_block" && !p.is_sneaking {
                0.0
            } else if matches!(below_name, "minecraft:hay_block" | "minecraft:honey_block") {
                raw * 0.2
            } else if below_name.ends_with("_bed") {
                raw * 0.5
            } else {
                raw
            };
        }
        p.fall_distance = 0.0;
    } else if p.pos.y > prev_pos.y {
        p.fall_distance = 0.0;
    }
    damage
}

fn pickaxe_harvest_tier(tool_name: &str) -> u8 {
    match tool_name {
        "minecraft:wooden_pickaxe" | "minecraft:golden_pickaxe" => 1,
        "minecraft:stone_pickaxe" | "minecraft:copper_pickaxe" => 2,
        "minecraft:iron_pickaxe" => 3,
        "minecraft:diamond_pickaxe" => 4,
        "minecraft:netherite_pickaxe" => 5,
        _ => 0,
    }
}

fn can_harvest_block(block_name: &str, props: BlockStateProps, tool_name: &str) -> bool {
    if (props.flags & FLAG_REQUIRES_CORRECT_TOOL) == 0 {
        return true;
    }
    if block_name == "minecraft:cobweb" {
        return tool_name == "minecraft:shears" || tool_name.ends_with("_sword");
    }
    let tier = pickaxe_harvest_tier(tool_name);
    let required_tier = if matches!(
        block_name,
        "minecraft:obsidian"
            | "minecraft:crying_obsidian"
            | "minecraft:ancient_debris"
            | "minecraft:respawn_anchor"
            | "minecraft:netherite_block"
    ) {
        4
    } else if matches!(
        block_name,
        "minecraft:diamond_ore"
            | "minecraft:deepslate_diamond_ore"
            | "minecraft:emerald_ore"
            | "minecraft:deepslate_emerald_ore"
            | "minecraft:gold_ore"
            | "minecraft:deepslate_gold_ore"
            | "minecraft:redstone_ore"
            | "minecraft:deepslate_redstone_ore"
            | "minecraft:diamond_block"
            | "minecraft:emerald_block"
            | "minecraft:gold_block"
            | "minecraft:redstone_block"
            | "minecraft:raw_gold_block"
    ) {
        3
    } else if matches!(
        block_name,
        "minecraft:iron_ore"
            | "minecraft:deepslate_iron_ore"
            | "minecraft:lapis_ore"
            | "minecraft:deepslate_lapis_ore"
            | "minecraft:copper_ore"
            | "minecraft:deepslate_copper_ore"
            | "minecraft:iron_block"
            | "minecraft:lapis_block"
            | "minecraft:copper_block"
            | "minecraft:raw_iron_block"
            | "minecraft:raw_copper_block"
    ) {
        2
    } else {
        1
    };
    tier >= required_tier
}

fn potion_effects_from_id(pid: &str) -> &'static [(&'static str, i32, i32)] {
    match pid {
        "minecraft:swiftness" => &[("minecraft:speed", 3600, 0)],
        "minecraft:long_swiftness" => &[("minecraft:speed", 9600, 0)],
        "minecraft:strong_swiftness" => &[("minecraft:speed", 1800, 1)],
        "minecraft:slowness" => &[("minecraft:slowness", 1800, 0)],
        "minecraft:long_slowness" => &[("minecraft:slowness", 4800, 0)],
        "minecraft:strong_slowness" => &[("minecraft:slowness", 400, 3)],
        "minecraft:leaping" => &[("minecraft:jump_boost", 3600, 0)],
        "minecraft:long_leaping" => &[("minecraft:jump_boost", 9600, 0)],
        "minecraft:strong_leaping" => &[("minecraft:jump_boost", 1800, 1)],
        "minecraft:strength" => &[("minecraft:strength", 3600, 0)],
        "minecraft:long_strength" => &[("minecraft:strength", 9600, 0)],
        "minecraft:strong_strength" => &[("minecraft:strength", 1800, 1)],
        "minecraft:healing" => &[("minecraft:instant_health", 1, 0)],
        "minecraft:strong_healing" => &[("minecraft:instant_health", 1, 1)],
        "minecraft:harming" => &[("minecraft:instant_damage", 1, 0)],
        "minecraft:strong_harming" => &[("minecraft:instant_damage", 1, 1)],
        "minecraft:poison" => &[("minecraft:poison", 900, 0)],
        "minecraft:long_poison" => &[("minecraft:poison", 1800, 0)],
        "minecraft:strong_poison" => &[("minecraft:poison", 432, 1)],
        "minecraft:regeneration" => &[("minecraft:regeneration", 900, 0)],
        "minecraft:long_regeneration" => &[("minecraft:regeneration", 1800, 0)],
        "minecraft:strong_regeneration" => &[("minecraft:regeneration", 450, 1)],
        "minecraft:fire_resistance" => &[("minecraft:fire_resistance", 3600, 0)],
        "minecraft:long_fire_resistance" => &[("minecraft:fire_resistance", 9600, 0)],
        "minecraft:water_breathing" => &[("minecraft:water_breathing", 3600, 0)],
        "minecraft:long_water_breathing" => &[("minecraft:water_breathing", 9600, 0)],
        "minecraft:invisibility" => &[("minecraft:invisibility", 3600, 0)],
        "minecraft:long_invisibility" => &[("minecraft:invisibility", 9600, 0)],
        "minecraft:night_vision" => &[("minecraft:night_vision", 3600, 0)],
        "minecraft:long_night_vision" => &[("minecraft:night_vision", 9600, 0)],
        "minecraft:weakness" => &[("minecraft:weakness", 1800, 0)],
        "minecraft:long_weakness" => &[("minecraft:weakness", 4800, 0)],
        "minecraft:slow_falling" => &[("minecraft:slow_falling", 1800, 0)],
        "minecraft:long_slow_falling" => &[("minecraft:slow_falling", 4800, 0)],
        "minecraft:turtle_master" => &[
            ("minecraft:slowness", 400, 3),
            ("minecraft:resistance", 400, 2),
        ],
        "minecraft:long_turtle_master" => &[
            ("minecraft:slowness", 800, 3),
            ("minecraft:resistance", 800, 2),
        ],
        "minecraft:strong_turtle_master" => &[
            ("minecraft:slowness", 400, 5),
            ("minecraft:resistance", 400, 3),
        ],
        _ => &[],
    }
}

fn abilities_packet_for_gamemode(gamemode: i32) -> Vec<u8> {
    let (invulnerable, flying, may_fly, instabuild) = match gamemode {
        1 => (true, false, true, true),
        3 => (true, true, true, false),
        _ => (false, false, false, false),
    };
    encode_play_player_abilities(invulnerable, flying, may_fly, instabuild, 0.05, 0.1)
}

fn stream_chunks_for_player(
    p: &mut PlayerEntity,
    dim_tickets: &mut [ChunkTicketManager; 3],
) {
    stream_chunks_for_player_ex(p, dim_tickets, false);
}

fn stream_chunks_for_player_ex(
    p: &mut PlayerEntity,
    dim_tickets: &mut [ChunkTicketManager; 3],
    force: bool,
) {
    let tickets = &mut dim_tickets[dim_index(p.dimension)];
    let new_center = ChunkPos::new(
        (p.pos.x.floor() as i32) >> 4,
        (p.pos.z.floor() as i32) >> 4,
    );
    if new_center == p.center_chunk && !force {
        return;
    }
    let center_changed = new_center != p.center_chunk;
    p.center_chunk = new_center;
    if center_changed {
        let _ = p
            .tx
            .send(encode_play_set_chunk_cache_center(new_center.x, new_center.z));
    }
    let r = p.view_distance;
    for dz in -r..=r {
        for dx in -r..=r {
            let cp = ChunkPos::new(new_center.x + dx, new_center.z + dz);
            if p.loaded_chunks.insert(cp) {
                tickets.add_player_ticket(cp);
                p.pending_chunks.insert(cp);
            }
        }
    }

    // Evict chunks outside view_distance + 1 and send ClientboundForgetLevelChunkPacket if already sent
    let keep_radius = r + 1;
    let to_unload: Vec<ChunkPos> = p
        .loaded_chunks
        .iter()
        .copied()
        .filter(|cp| {
            (cp.x - new_center.x).abs() > keep_radius || (cp.z - new_center.z).abs() > keep_radius
        })
        .collect();
    for cp in to_unload {
        p.loaded_chunks.remove(&cp);
        let was_unsent = p.pending_chunks.remove(&cp);
        if !was_unsent {
            let _ = p.tx.send(encode_play_forget_level_chunk(cp.x, cp.z));
        }
        tickets.remove_player_ticket(cp);
    }
}

impl SimState {
    fn tick_chunk_streaming(&mut self) {
        const MAX_IN_FLIGHT_CHUNKS: usize = 12;

        // 1. Dispatch missing chunks closest-first to background blocking workers
        if self.in_flight_chunks.len() < MAX_IN_FLIGHT_CHUNKS {
            let mut missing: Vec<(i32, DimensionId, ChunkPos)> = Vec::new();
            for (_, p) in self.players.iter() {
                for &cp in &p.pending_chunks {
                    if !self.world.has_chunk_in(p.dimension, cp)
                        && !self.in_flight_chunks.contains(&(p.dimension, cp))
                    {
                        let dx = cp.x - p.center_chunk.x;
                        let dz = cp.z - p.center_chunk.z;
                        missing.push((dx * dx + dz * dz, p.dimension, cp));
                    }
                }
            }
            missing.sort_unstable_by_key(|(d, _, _)| *d);
            for (_, dim, cp) in missing {
                if self.in_flight_chunks.len() >= MAX_IN_FLIGHT_CHUNKS {
                    break;
                }
                if self.in_flight_chunks.insert((dim, cp)) {
                    let worker = self.chunk_worker.clone();
                    let tx = self.tick_tx.clone();
                    tokio::spawn(async move {
                        if let Ok(chunk) =
                            tokio::task::spawn_blocking(move || worker.load_or_generate(dim, cp))
                                .await
                        {
                            let _ = tx.send(TickEvent::ChunkReady { dim, pos: cp, chunk });
                        }
                    });
                }
            }
        }

        // 2. Stream already-ready chunks cleanly using Vanilla PlayerChunkSender batch flow control
        let mut new_entity_chunks: Vec<(DimensionId, ChunkPos)> = Vec::new();
        {
            let world = &self.world;
            for (_, p) in self.players.iter_mut() {
                if p.pending_chunks.is_empty()
                    || p.unacknowledged_batches >= p.max_unacknowledged_batches
                {
                    continue;
                }
                let max_batch_cap = p.desired_chunks_per_tick.clamp(1.0, 16.0);
                p.batch_quota = (p.batch_quota + p.desired_chunks_per_tick).min(max_batch_cap);
                let max_send = (p.batch_quota.floor() as usize).max(1);

                let center = p.center_chunk;
                let mut ready: Vec<(i32, ChunkPos)> = p
                    .pending_chunks
                    .iter()
                    .copied()
                    .filter(|cp| world.has_chunk_in(p.dimension, *cp))
                    .map(|cp| {
                        let dx = cp.x - center.x;
                        let dz = cp.z - center.z;
                        (dx * dx + dz * dz, cp)
                    })
                    .collect();
                if ready.is_empty() {
                    continue;
                }
                ready.sort_unstable_by_key(|(d, _)| *d);
                ready.truncate(max_send);

                let _ = p.tx.send(encode_play_chunk_batch_start());
                let mut sent = 0i32;
                for (_, cp) in &ready {
                    if let Some(chunk) = world.get_chunk_in(p.dimension, *cp) {
                        let _ = p.tx.send(encode_play_level_chunk_with_light(chunk));
                        p.pending_chunks.remove(cp);
                        new_entity_chunks.push((p.dimension, *cp));
                        sent += 1;
                    }
                }
                let _ = p.tx.send(encode_play_chunk_batch_finished(sent));
                if sent > 0 {
                    p.unacknowledged_batches = p.unacknowledged_batches.saturating_add(1);
                    p.batch_quota = (p.batch_quota - sent as f32).max(0.0);
                }
            }
        }
        for (dim, cp) in new_entity_chunks {
            self.load_entities_for_chunks_in(dim, &[cp]);
        }
    }
}

async fn run_tick_loop(
    ctx: Arc<SharedContext>,
    world: WorldStore,
    tick_tx: mpsc::UnboundedSender<TickEvent>,
    mut rx: mpsc::UnboundedReceiver<TickEvent>,
    mut stop_signal: Option<oneshot::Sender<()>>,
) {
    let overworld_dim_id = ctx.datapacks.dimension_type_id("minecraft:overworld") as i32;
    let nether_dim_id = ctx.datapacks.dimension_type_id("minecraft:the_nether") as i32;
    let end_dim_id = ctx.datapacks.dimension_type_id("minecraft:the_end") as i32;
    let overworld_clock_id = ctx.datapacks.world_clock_id("minecraft:overworld") as i32;
    let admin = AdminStore::load(&ctx.config.world_dir, ctx.config.white_list);
    let mut overworld_tickets = ChunkTicketManager::new();
    overworld_tickets.pin_chunk(world.spawn_pos.chunk_pos());
    let dim_tickets = [
        overworld_tickets,
        ChunkTicketManager::new(),
        ChunkTicketManager::new(),
    ];
    let chunk_worker = world.worker_context();
    let mut sim = SimState {
        world,
        chunk_worker,
        in_flight_chunks: HashSet::new(),
        tick_tx,
        admin,
        scoreboard: ScoreboardStore::new(),
        players: Arena::new(),
        entities: Arena::new(),
        entity_dims: HashMap::new(),
        command_minecarts: HashMap::new(),
        live_entities: LiveEntityManager::new(),
        sleep_manager: SleepManager::new(),
        dim_tickets,
        loaded_entity_chunks: HashSet::new(),
        dim_schedulers: [
            TickScheduler::new(),
            TickScheduler::new(),
            TickScheduler::new(),
        ],
        next_entity_id: 1,
        overworld_dim_id,
        nether_dim_id,
        end_dim_id,
        overworld_clock_id,
        dragon_fight: None,
        dragon_boss_uuid: Uuid::new_v3(&Uuid::NAMESPACE_DNS, b"siliconmc:ender_dragon"),
        wither_bosses: Vec::new(),
        fishing: FishingManager::new(),
        world_border_size: 59_999_968.0,
    };
    let mut ticker = tokio::time::interval(Duration::from_millis(50)); // 20 TPS
    let mut last_keepalive = tokio::time::Instant::now();

    loop {
        tokio::select! {
            Some(ev) = rx.recv() => {
                if process_event(ev, &ctx, &mut sim, &mut stop_signal) {
                    break;
                }
            }
            _ = ticker.tick() => {
                sim.world.game_time += 1;
                if sim.world.gamerules.do_daylight_cycle() {
                    sim.world.day_time += 1;
                }

                let mut should_exit = false;
                while let Ok(ev) = rx.try_recv() {
                    if process_event(ev, &ctx, &mut sim, &mut stop_signal) {
                        should_exit = true;
                        break;
                    }
                }
                if should_exit {
                    break;
                }

                // Stream chunks asynchronously and run deterministic scheduled ticks + entity physics/AI
                sim.tick_chunk_streaming();
                sim.tick_scheduled_and_entities();

                if sim.world.game_time % 20 == 0 && !sim.players.is_empty() {
                    let time_pkt = encode_play_set_time(
                        sim.world.game_time,
                        &[(sim.overworld_clock_id, sim.world.day_time, 0.0, 1.0)],
                    );
                    for (_, p) in sim.players.iter() {
                        let _ = p.tx.send(time_pkt.clone());
                    }
                }

                if last_keepalive.elapsed() >= Duration::from_secs(10) && !sim.players.is_empty() {
                    last_keepalive = tokio::time::Instant::now();
                    let now_ms = SystemTime::now()
                        .duration_since(UNIX_EPOCH)
                        .map(|d| d.as_millis() as i64)
                        .unwrap_or(sim.world.game_time);
                    let ka = encode_play_keep_alive(now_ms);
                    for (_, p) in sim.players.iter() {
                        let _ = p.tx.send(ka.clone());
                    }
                }
            }
        }
    }
}

fn process_event(
    ev: TickEvent,
    ctx: &SharedContext,
    sim: &mut SimState,
    stop_signal: &mut Option<oneshot::Sender<()>>,
) -> bool {
    match ev {
        TickEvent::CheckLogin { name, reply } => {
            let deny = if let Some(reason) = sim.admin.ban_reason(&name) {
                Some(format!("You are banned from this server: {reason}"))
            } else if !sim.admin.is_whitelisted(&name) {
                Some("You are not white-listed on this server!".into())
            } else {
                None
            };
            let _ = reply.send(deny);
        }

        TickEvent::ConsoleCommand { command, reply } => {
            let (msg, should_stop) = sim.execute_admin_or_console(&command, ctx, stop_signal);
            let _ = reply.send(msg);
            if should_stop {
                return true;
            }
        }

        TickEvent::JsonRpc {
            method,
            params,
            reply,
        } => {
            let (res, should_stop) = sim.handle_jsonrpc(&method, params, stop_signal);
            let _ = reply.send(res);
            if should_stop {
                return true;
            }
        }

        TickEvent::QueryStatus { reply } => {
            let players: Vec<String> = sim
                .players
                .iter()
                .map(|(_, p)| p.profile.name.clone())
                .collect();
            let world_name = sim
                .world
                .world_dir()
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("world")
                .to_string();
            let _ = reply.send(QuerySnapshot {
                motd: ctx.config.motd.clone(),
                world_name,
                max_players: ctx.config.max_players,
                server_port: ctx.config.port,
                host_ip: ctx.config.bind_addr.clone(),
                players,
            });
        }

        TickEvent::Shutdown { done } => {
            sim.save_all_players();
            if let Err(e) = sim.world.save_dirty_chunks() {
                error!("Failed saving dirty chunks on shutdown: {e}");
            }
            let _ = done.send(());
            return true;
        }

        TickEvent::Join {
            profile,
            view_distance,
            tx,
            reply,
        } => {
            let entity_id = sim.alloc_entity_id();
            let saved_opt = load_player_data(sim.world.world_dir(), profile.uuid);

            let spawn_pos = sim.world.spawn_pos;
            let default_spawn_vec = Vec3::new(
                spawn_pos.x as f64 + 0.5,
                spawn_pos.y as f64,
                spawn_pos.z as f64 + 0.5,
            );
            let (
                dimension,
                spawn_vec,
                yaw,
                pitch,
                gamemode,
                health,
                food,
                saturation,
                food_exhaustion,
                xp_level,
                xp_progress,
                xp_total,
                inventory,
                ender_chest,
            ) = if let Some(s) = saved_opt {
                let mut inv = PlayerInventory::new();
                inv.slots = s.slots;
                inv.selected_hotbar = s.selected_hotbar;
                (
                    s.dimension,
                    s.pos,
                    s.yaw,
                    s.pitch,
                    s.gamemode,
                    s.health,
                    s.food,
                    s.saturation,
                    s.food_exhaustion,
                    s.xp_level,
                    s.xp_progress,
                    s.xp_total,
                    inv,
                    s.ender_items,
                )
            } else {
                (
                    DimensionId::Overworld,
                    default_spawn_vec,
                    0.0_f32,
                    0.0_f32,
                    ctx.config.gamemode,
                    20.0_f32,
                    20_i32,
                    5.0_f32,
                    0.0_f32,
                    0_i32,
                    0.0_f32,
                    0_i32,
                    PlayerInventory::new(),
                    vec![ItemStack::EMPTY; 27],
                )
            };

            let center_chunk = ChunkPos::new(
                (spawn_vec.x.floor() as i32) >> 4,
                (spawn_vec.z.floor() as i32) >> 4,
            );
            let radius = view_distance.min(ctx.config.view_distance).clamp(1, 16);

            let login_pkt = PlayLoginPacket {
                player_id: entity_id,
                hardcore: false,
                levels: vec![
                    "minecraft:overworld".into(),
                    "minecraft:the_nether".into(),
                    "minecraft:the_end".into(),
                ],
                max_players: ctx.config.max_players,
                chunk_radius: radius,
                simulation_distance: ctx.config.simulation_distance,
                reduced_debug_info: sim.world.gamerules.get_str("reduced_debug_info").as_deref() == Some("true"),
                show_death_screen: !sim.world.gamerules.immediate_respawn(),
                do_limited_crafting: sim.world.gamerules.get_str("limited_crafting").as_deref() == Some("true"),
                dimension_type_id: sim.dim_type_id(dimension),
                dimension_name: dimension.name().to_string(),
                hashed_seed: sim.world.hashed_seed,
                game_type: gamemode,
                previous_game_type: None,
                is_debug: false,
                is_flat: ctx.config.generator_type == "flat",
                last_death_location: None,
                portal_cooldown: 0,
                sea_level: if ctx.config.generator_type == "flat" && dimension == DimensionId::Overworld {
                    -63
                } else {
                    dimension.sea_level()
                },
                online_mode: ctx.config.online_mode,
                enforces_secure_chat: false,
            };
            let _ = tx.send(login_pkt.encode());

            let diff = Difficulty::from_id(sim.world.difficulty).unwrap_or(Difficulty::Normal);
            let _ = tx.send(encode_play_change_difficulty(diff, false));
            let _ = tx.send(abilities_packet_for_gamemode(gamemode));
            let perm_event = if sim.admin.is_op(&profile.name) { 28 } else { 24 };
            let _ = tx.send(encode_play_entity_event(entity_id, perm_event));
            let _ = tx.send(encode_play_set_health(health, food, saturation));
            let _ = tx.send(encode_play_set_experience(xp_progress, xp_level, xp_total));
            let _ = tx.send(encode_play_set_held_slot(inventory.selected_hotbar as i32));
            let _ = tx.send(ctx.commands_packet.clone());
            if let Ok(srv_pkt) = encode_play_server_data(&ctx.config.motd, None) {
                let _ = tx.send(srv_pkt);
            }
            let _ = tx.send(encode_play_set_time(
                sim.world.game_time,
                &[(sim.overworld_clock_id, sim.world.day_time, 0.0, 1.0)],
            ));
            let _ = tx.send(encode_play_container_set_content(
                0,
                inventory.state_id,
                &inventory.slots,
                &inventory.carried,
            ));

            let _ = tx.send(encode_play_set_default_spawn(
                "minecraft:overworld",
                spawn_pos,
                0.0,
                0.0,
            ));
            let _ = tx.send(encode_play_initialize_border(
                0.0,
                0.0,
                sim.world_border_size,
                sim.world_border_size,
                0,
                29_999_984,
                5,
                15,
            ));
            SimState::send_recipe_book_init(&tx, RecipeBookSettingsWire::default());
            let advancements = PlayerAdvancements::load(sim.world.world_dir(), profile.uuid);
            let adv_sync = advancements.encode_sync_packet_with_trees(&ctx.advancement_trees, true, false);
            if !adv_sync.is_empty() {
                let _ = tx.send(adv_sync);
            }
            let _ = tx.send(encode_play_select_advancements_tab(Some("minecraft:story/root")));
            if dimension == DimensionId::End {
                sim.send_end_boss_entities(&tx);
            }
            let _ = tx.send(encode_play_game_event(13, 0.0));
            if sim.world.raining {
                let _ = tx.send(encode_play_game_event(1, 0.0));
                let _ = tx.send(encode_play_game_event(7, 1.0));
                if sim.world.thundering {
                    let _ = tx.send(encode_play_game_event(8, 1.0));
                }
            }
            let _ = tx.send(encode_play_set_chunk_cache_center(
                center_chunk.x,
                center_chunk.z,
            ));

            let mut loaded_chunks = HashSet::new();
            let mut pending_chunks = HashSet::new();
            let mut initial_chunks = Vec::new();
            let init_r = radius.min(2);
            let _ = tx.send(encode_play_chunk_batch_start());
            let mut sent_chunks = 0;
            for dz in -radius..=radius {
                for dx in -radius..=radius {
                    let cp = ChunkPos::new(center_chunk.x + dx, center_chunk.z + dz);
                    loaded_chunks.insert(cp);
                    sim.tickets_mut(dimension).add_player_ticket(cp);
                    if dx.abs().max(dz.abs()) <= init_r {
                        let chunk = sim.world.get_or_load_chunk_in(dimension, cp);
                        let _ = tx.send(encode_play_level_chunk_with_light(chunk));
                        initial_chunks.push(cp);
                        sent_chunks += 1;
                    } else {
                        pending_chunks.insert(cp);
                    }
                }
            }
            let _ = tx.send(encode_play_chunk_batch_finished(sent_chunks));
            if !initial_chunks.is_empty() {
                sim.load_entities_for_chunks_in(dimension, &initial_chunks);
            }

            let _ = tx.send(encode_play_player_position(
                1,
                spawn_vec,
                Vec3::ZERO,
                yaw,
                pitch,
                0,
            ));

            let mut existing_profiles: Vec<(GameProfile, i32, i32, DimensionId, Vec3, f32, f32, Vec<(EquipmentSlot, ItemStack)>)> = Vec::new();
            for (_, other) in sim.players.iter() {
                existing_profiles.push((
                    other.profile.clone(),
                    other.entity_id,
                    other.gamemode,
                    other.dimension,
                    other.pos,
                    other.yaw,
                    other.pitch,
                    SimState::player_equipment_pairs(other),
                ));
            }

            let new_info_pkt = encode_play_player_info_add(&[(&profile, gamemode, 0)]);
            let spawn_new_entity_pkt = encode_play_add_entity(
                entity_id,
                profile.uuid,
                ENTITY_TYPE_PLAYER_ID,
                spawn_vec,
                Vec3::ZERO,
                0.0,
                0.0,
                0.0,
                0,
            );
            let new_equip_pairs = [
                (EquipmentSlot::MainHand, inventory.held_item().clone()),
                (EquipmentSlot::OffHand, inventory.offhand_item().clone()),
                (EquipmentSlot::Head, inventory.slots[5].clone()),
                (EquipmentSlot::Chest, inventory.slots[6].clone()),
                (EquipmentSlot::Legs, inventory.slots[7].clone()),
                (EquipmentSlot::Feet, inventory.slots[8].clone()),
            ];
            let new_equip_pkt = encode_play_set_equipment(entity_id, &new_equip_pairs).ok();
            for (_, other) in sim.players.iter() {
                let _ = other.tx.send(new_info_pkt.clone());
                if other.dimension == dimension {
                    let _ = other.tx.send(spawn_new_entity_pkt.clone());
                    if let Some(ref epkt) = new_equip_pkt {
                        let _ = other.tx.send(epkt.clone());
                    }
                }
            }

            let mut all_refs: Vec<(&GameProfile, i32, i32)> = existing_profiles
                .iter()
                .map(|(p, _, gm, _, _, _, _, _)| (p, *gm, 0))
                .collect();
            all_refs.push((&profile, gamemode, 0));
            let _ = tx.send(encode_play_player_info_add(&all_refs));

            for (other_profile, other_eid, _, other_dim, other_pos, other_yaw, other_pitch, equip_pairs) in
                &existing_profiles
            {
                if *other_dim != dimension {
                    continue;
                }
                let _ = tx.send(encode_play_add_entity(
                    *other_eid,
                    other_profile.uuid,
                    ENTITY_TYPE_PLAYER_ID,
                    *other_pos,
                    Vec3::ZERO,
                    *other_pitch,
                    *other_yaw,
                    *other_yaw,
                    0,
                ));
                if let Ok(epkt) = encode_play_set_equipment(*other_eid, equip_pairs) {
                    let _ = tx.send(epkt);
                }
            }

            // Spawn existing world entities in joining player's dimension
            for (_, ent) in sim.entities.iter() {
                if sim.entity_dim(ent.entity_id) != dimension {
                    continue;
                }
                let _ = tx.send(encode_play_add_entity(
                    ent.entity_id,
                    ent.uuid,
                    ent.entity_type_id,
                    ent.pos,
                    ent.vel,
                    ent.pitch,
                    ent.yaw,
                    ent.yaw,
                    ent.add_entity_data_field(),
                ));
                if let EntityKind::Item { ref stack, .. } = ent.kind {
                    let _ = tx.send(encode_play_set_entity_data(
                        ent.entity_id,
                        &[EntityDataValue::ItemStack(8, stack.clone())],
                    ));
                }
            }

            if let Ok(tab_pkt) = encode_play_tab_list("SiliconMC 26.3", "Powered by Rust") {
                let _ = tx.send(tab_pkt);
            }
            let _ = tx.send(SimState::build_player_attributes_for(
                entity_id,
                &[],
                &inventory,
            ));

            let join_msg = format!("{} joined the game", profile.name);
            let _ = tx.send(encode_play_system_chat(&join_msg, false).unwrap_or_default());
            for (_, other) in sim.players.iter() {
                let _ = other
                    .tx
                    .send(encode_play_system_chat(&join_msg, false).unwrap_or_default());
            }

            let enchantment_seed =
                i32::from_be_bytes(profile.uuid.as_bytes()[0..4].try_into().unwrap_or([1, 2, 3, 4]));
            let name = profile.name.clone();
            let handle = sim.players.insert(PlayerEntity {
                entity_id,
                profile,
                gamemode,
                dimension,
                pos: spawn_vec,
                yaw,
                pitch,
                on_ground: true,
                health,
                food,
                saturation,
                food_exhaustion,
                food_tick_timer: 0,
                xp_level,
                xp_progress,
                xp_total,
                enchantment_seed,
                portal_cooldown: 0,
                effects: Vec::new(),
                advancements,
                spawnpoint: None,
                fall_distance: 0.0,
                dead: false,
                last_death: None,
                is_blocking: false,
                shield_cooldown_ticks: 0,
                is_fall_flying: false,
                is_flying: false,
                is_sneaking: false,
                is_sprinting: false,
                is_swimming: false,
                air_ticks: 300,
                fire_ticks: 0,
                recipe_book_settings: RecipeBookSettingsWire::default(),
                seen_recipes: HashSet::new(),
                bundle_selections: HashMap::new(),
                center_chunk,
                loaded_chunks,
                pending_chunks,
                desired_chunks_per_tick: 9.0,
                batch_quota: 9.0,
                unacknowledged_batches: if sent_chunks > 0 { 1 } else { 0 },
                max_unacknowledged_batches: 4,
                view_distance: radius,
                inventory,
                ender_chest,
                next_teleport_id: 2,
                next_container_id: 1,
                open_menu: None,
                tx,
            });
            ctx.online_count
                .store(sim.players.len() as i32, Ordering::Relaxed);
            info!("Player {name} (entity #{entity_id}) entered Play");
            let _ = reply.send(handle);
        }

        TickEvent::Packet { handle, packet } => {
            let now = sim.world.game_time as u64;
            let mut moved: Option<(i32, Vec3, f32, f32, bool)> = None;
            let mut chat_broadcast: Option<String> = None;
            let mut block_changes: Vec<(BlockPos, BlockStateId)> = Vec::new();
            let mut drop_spawns: Vec<(Vec3, Vec3, ItemStack, u16)> = Vec::new();
            let mut time_broadcast: Option<i64> = None;
            let mut pending_command: Option<(String, Vec3)> = None;
            let mut pending_attack: Option<i32> = None;
            let mut pending_interact: Option<(i32, InteractionHand)> = None;
            let mut pending_bed_use: Option<BlockPos> = None;
            let mut pending_vehicle_spawn: Option<(mc_world::VehicleKind, &'static str, Vec3, f32)> =
                None;
            let mut pending_fall_damage: f32 = 0.0;
            let mut pending_open_menu: Option<BlockPos> = None;
            let mut pending_container_click: Option<(i32, i16, i8, ContainerClickType)> = None;
            let mut pending_container_close: Option<i32> = None;
            let mut pending_respawn = false;
            let mut pending_effects: Vec<(&'static str, i32, i32)> = Vec::new();
            let mut pending_projectiles: Vec<(&'static str, i32, Vec3, f32, f32, f64, f32)> =
                Vec::new();
            let mut pending_level_events: Vec<(i32, BlockPos, i32)> = Vec::new();
            let mut pending_sign_update: Option<(BlockPos, [String; 4], bool)> = None;
            let mut pending_explosion: Option<(Vec3, f32, bool)> = None;
            let mut pending_wither_spawn: Option<Vec3> = None;
            let mut pending_equip_sync: Vec<(i32, EquipmentSlot, ItemStack)> = Vec::new();
            let mut pending_splash: Option<(DimensionId, Vec3, &'static str)> = None;
            let mut pdim = DimensionId::Overworld;

            if let Some(p) = sim.players.get_mut(handle) {
                pdim = p.dimension;
                match packet {
                    PlayServerbound::MovePlayerPos {
                        x,
                        y,
                        z,
                        on_ground,
                        ..
                    } => {
                        let prev_pos = p.pos;
                        let prev_on_ground = p.on_ground;
                        p.pos = Vec3::new(x, y, z);
                        p.on_ground = on_ground;
                        pending_fall_damage =
                            resolve_player_movement(p, &mut sim.world, prev_pos, prev_on_ground);
                        moved = Some((p.entity_id, p.pos, p.yaw, p.pitch, p.on_ground));
                        let feet = BlockPos::new(x.floor() as i32, y.floor() as i32, z.floor() as i32);
                        block_changes.extend(trigger_pressure_plate(
                            &mut sim.world.as_dim_world(pdim),
                            &mut sim.dim_schedulers[dim_index(pdim)],
                            now,
                            feet,
                        ));
                    }
                    PlayServerbound::MovePlayerPosRot {
                        x,
                        y,
                        z,
                        yaw,
                        pitch,
                        on_ground,
                        ..
                    } => {
                        let prev_pos = p.pos;
                        let prev_on_ground = p.on_ground;
                        p.pos = Vec3::new(x, y, z);
                        p.yaw = yaw;
                        p.pitch = pitch;
                        p.on_ground = on_ground;
                        pending_fall_damage =
                            resolve_player_movement(p, &mut sim.world, prev_pos, prev_on_ground);
                        moved = Some((p.entity_id, p.pos, p.yaw, p.pitch, p.on_ground));
                        let feet = BlockPos::new(x.floor() as i32, y.floor() as i32, z.floor() as i32);
                        block_changes.extend(trigger_pressure_plate(
                            &mut sim.world.as_dim_world(pdim),
                            &mut sim.dim_schedulers[dim_index(pdim)],
                            now,
                            feet,
                        ));
                    }
                    PlayServerbound::MovePlayerRot {
                        yaw,
                        pitch,
                        on_ground,
                        ..
                    } => {
                        p.yaw = yaw;
                        p.pitch = pitch;
                        p.on_ground = on_ground;
                        moved = Some((p.entity_id, p.pos, p.yaw, p.pitch, p.on_ground));
                    }
                    PlayServerbound::MovePlayerStatusOnly { on_ground, .. } => {
                        p.on_ground = on_ground;
                    }
                    PlayServerbound::Chat { message } => {
                        chat_broadcast = Some(format!("<{}> {message}", p.profile.name));
                    }
                    PlayServerbound::ChatCommand { command } => {
                        pending_command = Some((command, p.pos));
                    }
                    PlayServerbound::Attack { entity_id } => {
                        pending_attack = Some(entity_id);
                    }
                    PlayServerbound::Interact {
                        entity_id, hand, ..
                    } => {
                        pending_interact = Some((entity_id, hand));
                    }
                    PlayServerbound::ContainerClick {
                        container_id,
                        slot_num,
                        button_num,
                        click_type,
                        ..
                    } => {
                        pending_container_click =
                            Some((container_id, slot_num, button_num, click_type));
                    }
                    PlayServerbound::ContainerClose { container_id } => {
                        pending_container_close = Some(container_id);
                    }
                    PlayServerbound::ClientCommand {
                        action: ClientCommandAction::PerformRespawn,
                    } => {
                        pending_respawn = true;
                    }
                    PlayServerbound::SignUpdate {
                        pos,
                        lines,
                        is_front,
                    } => {
                        pending_sign_update = Some((pos, lines, is_front));
                    }
                    PlayServerbound::SetCarriedItem { slot } => {
                        p.inventory.set_selected_hotbar(slot);
                        pending_equip_sync.push((
                            p.entity_id,
                            EquipmentSlot::MainHand,
                            p.inventory.held_item().clone(),
                        ));
                    }
                    PlayServerbound::SetCreativeModeSlot { slot, stack } => {
                        if p.gamemode == 1 && slot >= 0 {
                            if p.inventory.set_slot(slot as usize, stack.clone()) {
                                let sid = p.inventory.next_state_id();
                                let _ = p.tx.send(encode_play_container_set_slot(
                                    0,
                                    sid,
                                    slot,
                                    &p.inventory.slots[slot as usize],
                                ));
                            }
                        }
                    }
                    PlayServerbound::PlayerAction {
                        action,
                        pos,
                        sequence,
                        ..
                    } => {
                        match action {
                            PlayerActionType::StartDestroyBlock if p.gamemode == 1 => {
                                if let Some((old, _)) =
                                    sim.world.set_block_and_relight_in(pdim, pos, BlockStateId::AIR)
                                {
                                    if old != BlockStateId::AIR {
                                        pending_level_events.push((2001, pos, old.0 as i32));
                                        block_changes.push((pos, BlockStateId::AIR));
                                        block_changes.extend(propagate_neighbor_updates_ex(
                                            &mut sim.world.as_dim_world(pdim),
                                            &mut sim.dim_schedulers[dim_index(pdim)],
                                            now,
                                            &[pos],
                                            pdim == DimensionId::Nether,
                                        ));
                                    }
                                }
                            }
                            PlayerActionType::StopDestroyBlock if p.gamemode == 0 => {
                                let cur = sim.world.get_block_in(pdim, pos);
                                if !cur.is_air() && cur.props().destroy_speed >= 0.0 {
                                    let held_idx = p.inventory.held_slot_index();
                                    let enchants = read_item_enchantments(&p.inventory.slots[held_idx]);
                                    let silk_touch = enchants
                                        .iter()
                                        .any(|(n, l)| n == "minecraft:silk_touch" && *l > 0);
                                    let fortune = enchants
                                        .iter()
                                        .find(|(n, _)| n == "minecraft:fortune")
                                        .map(|(_, l)| *l)
                                        .unwrap_or(0);
                                    let removed_be = sim.world.take_block_entity_in(pdim, pos);
                                    if let Some((old, _)) =
                                        sim.world.set_block_and_relight_in(pdim, pos, BlockStateId::AIR)
                                    {
                                        pending_level_events.push((2001, pos, old.0 as i32));
                                        block_changes.push((pos, BlockStateId::AIR));
                                        block_changes.extend(propagate_neighbor_updates_ex(
                                            &mut sim.world.as_dim_world(pdim),
                                            &mut sim.dim_schedulers[dim_index(pdim)],
                                            now,
                                            &[pos],
                                            pdim == DimensionId::Nether,
                                        ));
                                        if cur.props().destroy_speed > 0.0 {
                                            let tool = &mut p.inventory.slots[held_idx];
                                            if SimState::apply_item_durability(
                                                tool,
                                                1,
                                                now ^ (pos.x as u64).wrapping_mul(31),
                                            ) || !tool.is_empty()
                                            {
                                                let st_sync = tool.clone();
                                                let sid = p.inventory.next_state_id();
                                                let _ = p.tx.send(encode_play_container_set_slot(
                                                    0,
                                                    sid,
                                                    held_idx as i16,
                                                    &st_sync,
                                                ));
                                            }
                                        }
                                        let drop_pos = Vec3::new(
                                            pos.x as f64 + 0.5,
                                            pos.y as f64 + 0.5,
                                            pos.z as f64 + 0.5,
                                        );
                                        let bname = old.block_name();
                                        let held_tool_name = item_by_id(p.inventory.slots[held_idx].item_id)
                                            .map(|i| i.name)
                                            .unwrap_or("");
                                        p.food_exhaustion = (p.food_exhaustion + 0.005).min(40.0);
                                        let can_harvest =
                                            can_harvest_block(bname, old.props(), held_tool_name);
                                        let silk_eligible = can_harvest
                                            && silk_touch
                                            && old.props().item_id > 0
                                            && (bname.ends_with("_ore")
                                                || matches!(
                                                    bname,
                                                    "minecraft:stone"
                                                        | "minecraft:deepslate"
                                                        | "minecraft:grass_block"
                                                        | "minecraft:mycelium"
                                                        | "minecraft:podzol"
                                                        | "minecraft:glass"
                                                        | "minecraft:ice"
                                                        | "minecraft:packed_ice"
                                                        | "minecraft:blue_ice"
                                                        | "minecraft:glowstone"
                                                        | "minecraft:sea_lantern"
                                                        | "minecraft:bookshelf"
                                                        | "minecraft:melon"
                                                )
                                                || bname.ends_with("_glass")
                                                || bname.ends_with("_glass_pane"));
                                        if silk_eligible {
                                            drop_spawns.push((
                                                drop_pos,
                                                Vec3::new(0.0, 0.2, 0.0),
                                                ItemStack::new(old.props().item_id, 1),
                                                10,
                                            ));
                                        } else if can_harvest {
                                            if let Some(loot) = block_loot(bname) {
                                                let base_cnt = loot.min_count.max(1);
                                                let cnt = if fortune > 0
                                                    && (bname.ends_with("_ore") || bname == "minecraft:amethyst_cluster")
                                                    && loot.item_id != old.props().item_id
                                                {
                                                    let bonus = ((now
                                                        .wrapping_add(pos.x as u64 * 17)
                                                        .wrapping_add(pos.z as u64 * 53))
                                                        % (fortune as u64 + 2))
                                                        as u8;
                                                    base_cnt.saturating_add(bonus)
                                                } else {
                                                    base_cnt
                                                };
                                                drop_spawns.push((
                                                    drop_pos,
                                                    Vec3::new(0.0, 0.2, 0.0),
                                                    ItemStack::new(loot.item_id, cnt),
                                                    10,
                                                ));
                                            } else if old.props().item_id > 0 {
                                                drop_spawns.push((
                                                    drop_pos,
                                                    Vec3::new(0.0, 0.2, 0.0),
                                                    ItemStack::new(old.props().item_id, 1),
                                                    10,
                                                ));
                                            }
                                        }
                                        if can_harvest && !silk_touch {
                                            let ore_xp = match bname {
                                                "minecraft:coal_ore" | "minecraft:deepslate_coal_ore" | "minecraft:nether_gold_ore" => 1,
                                                "minecraft:redstone_ore" | "minecraft:deepslate_redstone_ore" | "minecraft:lapis_ore" | "minecraft:deepslate_lapis_ore" | "minecraft:nether_quartz_ore" => 3,
                                                "minecraft:diamond_ore" | "minecraft:deepslate_diamond_ore" | "minecraft:emerald_ore" | "minecraft:deepslate_emerald_ore" => 5,
                                                _ => 0,
                                            };
                                            if ore_xp > 0 {
                                                add_experience_points(&mut p.xp_level, &mut p.xp_progress, &mut p.xp_total, ore_xp);
                                                let _ = p.tx.send(encode_play_set_experience(
                                                    p.xp_progress,
                                                    p.xp_level,
                                                    p.xp_total,
                                                ));
                                            }
                                        }
                                        if let Some(be) = removed_be {
                                            if let Some(items) = be.items_slice() {
                                                for st in items {
                                                    if !st.is_empty() {
                                                        drop_spawns.push((
                                                            drop_pos,
                                                            Vec3::new(0.0, 0.2, 0.0),
                                                            st.clone(),
                                                            10,
                                                        ));
                                                    }
                                                }
                                            }
                                        }
                                    }
                                }
                            }
                            PlayerActionType::DropItem | PlayerActionType::DropAllItems => {
                                let drop_all = action == PlayerActionType::DropAllItems;
                                let held_idx = p.inventory.held_slot_index();
                                let cur = p.inventory.slots[held_idx].clone();
                                if !cur.is_empty() {
                                    let drop_cnt = if drop_all { cur.count } else { 1 };
                                    let mut dropped = cur.clone();
                                    dropped.count = drop_cnt;
                                    if cur.count <= drop_cnt {
                                        p.inventory.slots[held_idx] = ItemStack::EMPTY;
                                    } else {
                                        p.inventory.slots[held_idx].count -= drop_cnt;
                                    }
                                    let sid = p.inventory.next_state_id();
                                    let _ = p.tx.send(encode_play_container_set_slot(
                                        0,
                                        sid,
                                        held_idx as i16,
                                        &p.inventory.slots[held_idx],
                                    ));
                                    let yaw_rad = (p.yaw as f64).to_radians();
                                    let vel = Vec3::new(-yaw_rad.sin() * 0.3, 0.2, yaw_rad.cos() * 0.3);
                                    drop_spawns.push((
                                        Vec3::new(p.pos.x, p.pos.y + 1.3, p.pos.z),
                                        vel,
                                        dropped,
                                        40,
                                    ));
                                }
                            }
                            PlayerActionType::SwapItemWithOffhand => {
                                let held_idx = p.inventory.held_slot_index();
                                p.inventory
                                    .slots
                                    .swap(held_idx, PlayerInventory::OFFHAND_SLOT);
                                let sid1 = p.inventory.next_state_id();
                                let _ = p.tx.send(encode_play_container_set_slot(
                                    0,
                                    sid1,
                                    held_idx as i16,
                                    &p.inventory.slots[held_idx],
                                ));
                                let sid2 = p.inventory.next_state_id();
                                let _ = p.tx.send(encode_play_container_set_slot(
                                    0,
                                    sid2,
                                    PlayerInventory::OFFHAND_SLOT as i16,
                                    &p.inventory.slots[PlayerInventory::OFFHAND_SLOT],
                                ));
                                pending_equip_sync.push((
                                    p.entity_id,
                                    EquipmentSlot::MainHand,
                                    p.inventory.slots[held_idx].clone(),
                                ));
                                pending_equip_sync.push((
                                    p.entity_id,
                                    EquipmentSlot::OffHand,
                                    p.inventory.slots[PlayerInventory::OFFHAND_SLOT].clone(),
                                ));
                            }
                            PlayerActionType::ReleaseUseItem => {
                                p.is_blocking = false;
                            }
                            _ => {}
                        }
                        if sequence > 0 {
                            let _ = p.tx.send(encode_play_block_changed_ack(sequence));
                        }
                    }
                    PlayServerbound::UseItemOn {
                        hand,
                        hit,
                        sequence,
                    } => {
                        let hit_st = sim.world.get_block_in(pdim, hit.pos);
                        let clicked_kind = block_behavior(hit_st.0).kind;
                        let clicked_name = hit_st.block_name();
                        let opens_screen = matches!(
                            clicked_name,
                            "minecraft:grindstone"
                                | "minecraft:cartography_table"
                                | "minecraft:loom"
                                | "minecraft:crafter"
                                | "minecraft:ender_chest"
                        ) || matches!(
                            clicked_kind,
                            KIND_CHEST
                                | KIND_BARREL
                                | KIND_SHULKER_BOX
                                | KIND_FURNACE
                                | KIND_BLAST_FURNACE
                                | KIND_SMOKER
                                | KIND_HOPPER
                                | KIND_DISPENSER
                                | KIND_DROPPER
                                | KIND_BREWING_STAND
                                | KIND_ENCHANTING_TABLE
                                | KIND_ANVIL
                                | KIND_SMITHING_TABLE
                                | KIND_STONECUTTER
                                | KIND_BEACON
                                | KIND_CRAFTING_TABLE
                        );
                        if opens_screen {
                            pending_open_menu = Some(hit.pos);
                        } else if clicked_kind == KIND_JUKEBOX {
                            let offhand = hand == InteractionHand::OffHand;
                            let held = if offhand {
                                p.inventory.offhand_item().clone()
                            } else {
                                p.inventory.held_item().clone()
                            };
                            let held_name = item_by_id(held.item_id).map(|i| i.name).unwrap_or("");
                            let mut ejected: Option<ItemStack> = None;
                            let mut inserted = false;
                            if let Some(be) = sim.world.ensure_block_entity_in(pdim, hit.pos) {
                                if let BlockEntityKind::Jukebox { ref mut state } = be.kind {
                                    if !state.record.is_empty() {
                                        ejected = state.eject_disc();
                                    } else if lookup_music_disc(held_name).is_some() {
                                        inserted = state.insert_disc(held.clone());
                                    }
                                }
                            }
                            if let Some(disc) = ejected {
                                let dpos = Vec3::new(
                                    hit.pos.x as f64 + 0.5,
                                    hit.pos.y as f64 + 1.05,
                                    hit.pos.z as f64 + 0.5,
                                );
                                drop_spawns.push((dpos, Vec3::new(0.0, 0.2, 0.0), disc, 10));
                                let _ = p.tx.send(encode_play_stop_sound(None, Some(SoundSource::Records)));
                            } else if inserted {
                                pending_level_events.push((1010, hit.pos, held.item_id as i32));
                                if p.gamemode == 0 {
                                    if let Some((slot_idx, updated)) = p.inventory.consume_one(offhand) {
                                        let sid = p.inventory.next_state_id();
                                        let _ = p.tx.send(encode_play_container_set_slot(
                                            0, sid, slot_idx, &updated,
                                        ));
                                    }
                                }
                            }
                        } else if clicked_kind == KIND_BED {
                            pending_bed_use = Some(hit.pos);
                        } else if clicked_kind == KIND_SIGN {
                            let _ = p.tx.send(encode_play_open_sign_editor(hit.pos, true));
                        } else if clicked_name == "minecraft:bell" {
                            if let Some(bid) = static_registry_protocol_id("minecraft:block", clicked_name) {
                                let _ = p.tx.send(encode_play_block_event(hit.pos, 1, 0, bid));
                            }
                            if let Some(snd) = static_registry_protocol_id("minecraft:sound_event", "minecraft:block.bell.use") {
                                let _ = p.tx.send(encode_play_sound(
                                    snd,
                                    SoundSource::Blocks,
                                    hit.pos.x as f64 + 0.5,
                                    hit.pos.y as f64 + 0.5,
                                    hit.pos.z as f64 + 0.5,
                                    2.0,
                                    1.0,
                                    now as i64,
                                ));
                            }
                        } else if clicked_name == "minecraft:note_block" {
                            let mut nbt = hit_st.to_nbt();
                            let cur_note: u8 = nbt
                                .get_compound("Properties")
                                .and_then(|pr| pr.get_string("note"))
                                .and_then(|s| s.parse().ok())
                                .unwrap_or(0);
                            let next_note = (cur_note + 1) % 25;
                            let mut props = nbt.get_compound("Properties").cloned().unwrap_or_default();
                            props.insert("note", NbtTag::String(next_note.to_string()));
                            nbt.insert("Properties", NbtTag::Compound(props));
                            if let Some(ns) = lookup_block_state_from_nbt(&nbt) {
                                if sim.world.set_block_and_relight_in(pdim, hit.pos, ns).is_some() {
                                    block_changes.push((hit.pos, ns));
                                }
                            }
                            if let Some(bid) = static_registry_protocol_id("minecraft:block", clicked_name) {
                                let _ = p.tx.send(encode_play_block_event(hit.pos, 0, next_note, bid));
                            }
                            if let Some(snd) = static_registry_protocol_id("minecraft:sound_event", "minecraft:block.note_block.harp") {
                                let pitch = 2.0_f32.powf((next_note as f32 - 12.0) / 12.0);
                                let _ = p.tx.send(encode_play_sound(
                                    snd,
                                    SoundSource::Records,
                                    hit.pos.x as f64 + 0.5,
                                    hit.pos.y as f64 + 0.5,
                                    hit.pos.z as f64 + 0.5,
                                    3.0,
                                    pitch,
                                    now as i64,
                                ));
                            }
                        } else if clicked_name == "minecraft:respawn_anchor" {
                            let offhand = hand == InteractionHand::OffHand;
                            let held = if offhand {
                                p.inventory.offhand_item()
                            } else {
                                p.inventory.held_item()
                            };
                            let held_name = item_by_id(held.item_id).map(|i| i.name).unwrap_or("");
                            let mut nbt = hit_st.to_nbt();
                            let charges: u8 = nbt
                                .get_compound("Properties")
                                .and_then(|pr| pr.get_string("charges"))
                                .and_then(|s| s.parse().ok())
                                .unwrap_or(0);
                            if held_name == "minecraft:glowstone" && charges < 4 {
                                let next_c = charges + 1;
                                let mut props = nbt.get_compound("Properties").cloned().unwrap_or_default();
                                props.insert("charges", NbtTag::String(next_c.to_string()));
                                nbt.insert("Properties", NbtTag::Compound(props));
                                if let Some(ns) = lookup_block_state_from_nbt(&nbt) {
                                    if sim.world.set_block_and_relight_in(pdim, hit.pos, ns).is_some() {
                                        block_changes.push((hit.pos, ns));
                                    }
                                }
                                if p.gamemode == 0 {
                                    if let Some((si, updated)) = p.inventory.consume_one(offhand) {
                                        let sid = p.inventory.next_state_id();
                                        let _ = p.tx.send(encode_play_container_set_slot(0, sid, si, &updated));
                                    }
                                }
                            } else if charges > 0 {
                                if p.dimension == DimensionId::Nether {
                                    p.spawnpoint = Some(hit.pos);
                                    if let Ok(pkt) = encode_play_system_chat("Respawn point set", false) {
                                        let _ = p.tx.send(pkt);
                                    }
                                } else {
                                    let _ = sim.world.set_block_and_relight_in(pdim, hit.pos, BlockStateId::AIR);
                                    block_changes.push((hit.pos, BlockStateId::AIR));
                                    pending_explosion = Some((
                                        Vec3::new(hit.pos.x as f64 + 0.5, hit.pos.y as f64 + 0.5, hit.pos.z as f64 + 0.5),
                                        5.0,
                                        true,
                                    ));
                                }
                            }
                        } else if let Some(interacted) = interact_block(
                            &mut sim.world.as_dim_world(pdim),
                            &mut sim.dim_schedulers[dim_index(pdim)],
                            now,
                            hit.pos,
                        ) {
                            block_changes.extend(interacted);
                        } else {
                            let offhand = hand == InteractionHand::OffHand;
                            let item = if offhand {
                                p.inventory.offhand_item()
                            } else {
                                p.inventory.held_item()
                            };
                            let held_name = item_by_id(item.item_id).map(|i| i.name).unwrap_or("");
                            if let Some((vkind, etype)) = vehicle_kind_from_item(held_name) {
                                let spawn_bp = hit.direction.offset_pos(hit.pos);
                                pending_vehicle_spawn = Some((
                                    vkind,
                                    etype,
                                    Vec3::new(
                                        spawn_bp.x as f64 + 0.5,
                                        spawn_bp.y as f64 + 0.1,
                                        spawn_bp.z as f64 + 0.5,
                                    ),
                                    p.yaw,
                                ));
                                if p.gamemode == 0 {
                                    if let Some((slot_idx, updated)) = p.inventory.consume_one(offhand) {
                                        let sid = p.inventory.next_state_id();
                                        let _ = p.tx.send(encode_play_container_set_slot(
                                            0, sid, slot_idx, &updated,
                                        ));
                                    }
                                }
                            } else if held_name == "minecraft:flint_and_steel" {
                                let clicked_state = sim.world.get_block_in(pdim, hit.pos);
                                if is_tnt(clicked_state.0) {
                                    let _ = sim.world.set_block_and_relight_in(pdim, hit.pos, BlockStateId::AIR);
                                    block_changes.push((hit.pos, BlockStateId::AIR));
                                    pending_explosion = Some((
                                        Vec3::new(
                                            hit.pos.x as f64 + 0.5,
                                            hit.pos.y as f64 + 0.5,
                                            hit.pos.z as f64 + 0.5,
                                        ),
                                        4.0,
                                        false,
                                    ));
                                } else {
                                    let fire_pos = hit.direction.offset_pos(hit.pos);
                                    if let Some(portal_blocks) =
                                        try_ignite_nether_portal(&mut sim.world.as_dim_world(pdim), fire_pos)
                                    {
                                        block_changes.extend(portal_blocks);
                                    } else if sim.world.get_block_in(pdim, fire_pos).is_air() {
                                        let fire_st = BlockStateId(FIRE_STATE_ID);
                                        if sim.world.set_block_and_relight_in(pdim, fire_pos, fire_st).is_some() {
                                            block_changes.push((fire_pos, fire_st));
                                        }
                                    }
                                }
                            } else if held_name == "minecraft:water_bucket"
                                || held_name == "minecraft:lava_bucket"
                            {
                                let fpos = hit.direction.offset_pos(hit.pos);
                                let is_lava = held_name == "minecraft:lava_bucket";
                                if is_lava || p.dimension != DimensionId::Nether {
                                    let existing = sim.world.get_block_in(pdim, fpos);
                                    if existing.is_air() || existing.props().can_be_replaced() {
                                        let fstate = BlockStateId(if is_lava {
                                            LAVA_STATES[0]
                                        } else {
                                            WATER_STATES[0]
                                        });
                                        if sim.world.set_block_and_relight_in(pdim, fpos, fstate).is_some() {
                                            block_changes.push((fpos, fstate));
                                            let mut dw = sim.world.as_dim_world(pdim);
                                            schedule_adjacent_fluids(
                                                &mut dw,
                                                &mut sim.dim_schedulers[dim_index(pdim)],
                                                now,
                                                fpos,
                                                pdim == DimensionId::Nether,
                                            );
                                        }
                                    }
                                } else {
                                    pending_level_events.push((1009, fpos, 0)); // Nether water fizz
                                }
                                if p.gamemode == 0 {
                                    if let Some(empty_b) = mc_data::items::item_by_name("minecraft:bucket") {
                                        let slot_idx = if offhand {
                                            PlayerInventory::OFFHAND_SLOT
                                        } else {
                                            p.inventory.held_slot_index()
                                        };
                                        p.inventory.slots[slot_idx] = ItemStack::new(empty_b.id, 1);
                                        let sid = p.inventory.next_state_id();
                                        let _ = p.tx.send(encode_play_container_set_slot(
                                            0,
                                            sid,
                                            slot_idx as i16,
                                            &p.inventory.slots[slot_idx],
                                        ));
                                    }
                                }
                            } else if held_name == "minecraft:bucket" {
                                let fpos = hit.direction.offset_pos(hit.pos);
                                let fst = sim.world.get_block_in(pdim, fpos);
                                let fbeh = block_behavior(fst.0);
                                let pickup_name = if (fbeh.kind == KIND_WATER || fbeh.kind == KIND_LAVA)
                                    && fbeh.power() == 0
                                {
                                    Some(if fbeh.kind == KIND_WATER {
                                        "minecraft:water_bucket"
                                    } else {
                                        "minecraft:lava_bucket"
                                    })
                                } else {
                                    None
                                };
                                if let Some(new_item) = pickup_name {
                                    if sim.world.set_block_and_relight_in(pdim, fpos, BlockStateId::AIR).is_some() {
                                        block_changes.push((fpos, BlockStateId::AIR));
                                        let mut dw = sim.world.as_dim_world(pdim);
                                        schedule_adjacent_fluids(
                                            &mut dw,
                                            &mut sim.dim_schedulers[dim_index(pdim)],
                                            now,
                                            fpos,
                                            pdim == DimensionId::Nether,
                                        );
                                        if p.gamemode == 0 {
                                            if let Some(ni) = mc_data::items::item_by_name(new_item) {
                                                let slot_idx = if offhand {
                                                    PlayerInventory::OFFHAND_SLOT
                                                } else {
                                                    p.inventory.held_slot_index()
                                                };
                                                p.inventory.slots[slot_idx] = ItemStack::new(ni.id, 1);
                                                let sid = p.inventory.next_state_id();
                                                let _ = p.tx.send(encode_play_container_set_slot(
                                                    0,
                                                    sid,
                                                    slot_idx as i16,
                                                    &p.inventory.slots[slot_idx],
                                                ));
                                                let aw = p.advancements.check_item_obtained(new_item);
                                                let sync = p.advancements.encode_sync_packet(false, true);
                                                if !sync.is_empty() {
                                                    let _ = p.tx.send(sync);
                                                }
                                                let _ = aw;
                                            }
                                        }
                                    }
                                }
                            } else if held_name.ends_with("_axe") {
                                let short = clicked_name.strip_prefix("minecraft:").unwrap_or(clicked_name);
                                if !short.starts_with("stripped_")
                                    && (short.ends_with("_log")
                                        || short.ends_with("_wood")
                                        || short.ends_with("_stem")
                                        || short.ends_with("_hyphae")
                                        || short == "bamboo_block")
                                {
                                    let mut nbt = hit_st.to_nbt();
                                    nbt.insert("Name", NbtTag::String(format!("minecraft:stripped_{short}")));
                                    if let Some(ns) = lookup_block_state_from_nbt(&nbt) {
                                        if sim.world.set_block_and_relight_in(pdim, hit.pos, ns).is_some() {
                                            block_changes.push((hit.pos, ns));
                                            if p.gamemode == 0 {
                                                let sidx = if offhand { PlayerInventory::OFFHAND_SLOT } else { p.inventory.held_slot_index() };
                                                let tool = &mut p.inventory.slots[sidx];
                                                if SimState::apply_item_durability(tool, 1, now) || !tool.is_empty() {
                                                    let st_sync = tool.clone();
                                                    let sid = p.inventory.next_state_id();
                                                    let _ = p.tx.send(encode_play_container_set_slot(0, sid, sidx as i16, &st_sync));
                                                }
                                            }
                                        }
                                    }
                                }
                            } else if held_name.ends_with("_shovel")
                                && matches!(clicked_name, "minecraft:grass_block" | "minecraft:dirt" | "minecraft:coarse_dirt" | "minecraft:podzol" | "minecraft:mycelium")
                                && sim.world.get_block_in(pdim, hit.pos.offset(0, 1, 0)).is_air()
                            {
                                if let Some(ns) = mc_data::default_state_id("minecraft:dirt_path") {
                                    if sim.world.set_block_and_relight_in(pdim, hit.pos, ns).is_some() {
                                        block_changes.push((hit.pos, ns));
                                        if p.gamemode == 0 {
                                            let sidx = if offhand { PlayerInventory::OFFHAND_SLOT } else { p.inventory.held_slot_index() };
                                            let tool = &mut p.inventory.slots[sidx];
                                            if SimState::apply_item_durability(tool, 1, now) || !tool.is_empty() {
                                                let st_sync = tool.clone();
                                                let sid = p.inventory.next_state_id();
                                                let _ = p.tx.send(encode_play_container_set_slot(0, sid, sidx as i16, &st_sync));
                                            }
                                        }
                                    }
                                }
                            } else if held_name.ends_with("_hoe")
                                && matches!(clicked_name, "minecraft:grass_block" | "minecraft:dirt" | "minecraft:dirt_path" | "minecraft:coarse_dirt")
                                && sim.world.get_block_in(pdim, hit.pos.offset(0, 1, 0)).is_air()
                            {
                                let next_name = if clicked_name == "minecraft:coarse_dirt" { "minecraft:dirt" } else { "minecraft:farmland" };
                                if let Some(ns) = mc_data::default_state_id(next_name) {
                                    if sim.world.set_block_and_relight_in(pdim, hit.pos, ns).is_some() {
                                        block_changes.push((hit.pos, ns));
                                        if p.gamemode == 0 {
                                            let sidx = if offhand { PlayerInventory::OFFHAND_SLOT } else { p.inventory.held_slot_index() };
                                            let tool = &mut p.inventory.slots[sidx];
                                            if SimState::apply_item_durability(tool, 1, now) || !tool.is_empty() {
                                                let st_sync = tool.clone();
                                                let sid = p.inventory.next_state_id();
                                                let _ = p.tx.send(encode_play_container_set_slot(0, sid, sidx as i16, &st_sync));
                                            }
                                        }
                                    }
                                }
                            } else if held_name == "minecraft:bone_meal"
                                && matches!(clicked_name, "minecraft:wheat" | "minecraft:carrots" | "minecraft:potatoes" | "minecraft:beetroots" | "minecraft:melon_stem" | "minecraft:pumpkin_stem")
                            {
                                let mut nbt = hit_st.to_nbt();
                                let cur_age: u8 = nbt
                                    .get_compound("Properties")
                                    .and_then(|pr| pr.get_string("age"))
                                    .and_then(|s| s.parse().ok())
                                    .unwrap_or(0);
                                let max_age = if clicked_name == "minecraft:beetroots" { 3 } else { 7 };
                                if cur_age < max_age {
                                    let next_age = (cur_age + 2).min(max_age);
                                    let mut props = nbt.get_compound("Properties").cloned().unwrap_or_default();
                                    props.insert("age", NbtTag::String(next_age.to_string()));
                                    nbt.insert("Properties", NbtTag::Compound(props));
                                    if let Some(ns) = lookup_block_state_from_nbt(&nbt) {
                                        if sim.world.set_block_and_relight_in(pdim, hit.pos, ns).is_some() {
                                            block_changes.push((hit.pos, ns));
                                            pending_level_events.push((1505, hit.pos, 0));
                                            if p.gamemode == 0 {
                                                if let Some((si, updated)) = p.inventory.consume_one(offhand) {
                                                    let sid = p.inventory.next_state_id();
                                                    let _ = p.tx.send(encode_play_container_set_slot(0, sid, si, &updated));
                                                }
                                            }
                                        }
                                    }
                                }
                            } else if let Some(default_place) = item.placed_block_state() {
                                let clicked_state = sim.world.get_block_in(pdim, hit.pos);
                                let outcome = resolve_placement(
                                    default_place.0,
                                    hit.direction as u8,
                                    hit.click_y,
                                    p.yaw,
                                    p.pitch,
                                    clicked_state.0,
                                );
                                let place_state = BlockStateId(outcome.primary_state);
                                let target_pos = if outcome.replace_clicked
                                    || clicked_state.props().can_be_replaced()
                                {
                                    hit.pos
                                } else {
                                    hit.direction.offset_pos(hit.pos)
                                };
                                let existing = sim.world.get_block_in(pdim, target_pos);
                                let sec_ok = outcome.secondary.map_or(true, |(dx, dy, dz, _)| {
                                    sim.world
                                        .get_block_in(pdim, target_pos.offset(dx, dy, dz))
                                        .props()
                                        .can_be_replaced()
                                });
                                if (outcome.replace_clicked || existing.props().can_be_replaced())
                                    && sec_ok
                                {
                                    if sim.world.set_block_and_relight_in(pdim, target_pos, place_state).is_some()
                                    {
                                        let mut seeds = vec![target_pos];
                                        block_changes.push((target_pos, place_state));
                                        if block_behavior(place_state.0).kind == KIND_SIGN {
                                            let _ = p
                                                .tx
                                                .send(encode_play_open_sign_editor(target_pos, true));
                                        }
                                        if let Some((dx, dy, dz, sec_id)) = outcome.secondary {
                                            let sec_pos = target_pos.offset(dx, dy, dz);
                                            let sec_st = BlockStateId(sec_id);
                                            if sim.world.set_block_and_relight_in(pdim, sec_pos, sec_st).is_some() {
                                                block_changes.push((sec_pos, sec_st));
                                                seeds.push(sec_pos);
                                            }
                                        }
                                        block_changes.extend(propagate_neighbor_updates_ex(
                                            &mut sim.world.as_dim_world(pdim),
                                            &mut sim.dim_schedulers[dim_index(pdim)],
                                            now,
                                            &seeds,
                                            pdim == DimensionId::Nether,
                                        ));
                                        if p.gamemode == 0 {
                                            if let Some((slot_idx, updated)) =
                                                p.inventory.consume_one(offhand)
                                            {
                                                let sid = p.inventory.next_state_id();
                                                let _ = p.tx.send(encode_play_container_set_slot(
                                                    0, sid, slot_idx, &updated,
                                                ));
                                            }
                                        }
                                        if sim.world.difficulty != 0
                                            && matches!(
                                                place_state.block_name(),
                                                "minecraft:wither_skeleton_skull"
                                                    | "minecraft:wither_skeleton_wall_skull"
                                            )
                                        {
                                            if let Some(cleared) =
                                                try_detect_wither_pattern(&mut sim.world.as_dim_world(pdim), target_pos)
                                            {
                                                for cpos in cleared {
                                                    let _ = sim.world.set_block_and_relight_in(
                                                        pdim,
                                                        cpos,
                                                        BlockStateId::AIR,
                                                    );
                                                    block_changes.push((cpos, BlockStateId::AIR));
                                                }
                                                let wpos = Vec3::new(
                                                    target_pos.x as f64 + 0.5,
                                                    target_pos.y as f64 - 1.5,
                                                    target_pos.z as f64 + 0.5,
                                                );
                                                pending_wither_spawn = Some(wpos);
                                            }
                                        }
                                    }
                                } else {
                                    let _ = p
                                        .tx
                                        .send(encode_play_block_update(target_pos, existing.0));
                                }
                            }
                        }
                        if sequence > 0 {
                            let _ = p.tx.send(encode_play_block_changed_ack(sequence));
                        }
                    }
                    PlayServerbound::UseItem {
                        hand,
                        sequence,
                        yaw,
                        pitch,
                    } => {
                        let offhand = hand == InteractionHand::OffHand;
                        let slot_idx = if offhand {
                            PlayerInventory::OFFHAND_SLOT
                        } else {
                            p.inventory.held_slot_index()
                        };
                        let held = p.inventory.slots[slot_idx].clone();
                        if !held.is_empty() {
                            let item_name = item_by_id(held.item_id).map(|i| i.name).unwrap_or("");
                            let cs = item_combat_stats(held.item_id);
                            let throw_spec = match item_name {
                                "minecraft:snowball" => Some(("minecraft:snowball", 1.5, 0.0, true)),
                                "minecraft:egg" => Some(("minecraft:egg", 1.5, 0.0, true)),
                                "minecraft:ender_pearl" => Some(("minecraft:ender_pearl", 1.5, 0.0, true)),
                                "minecraft:bow" => Some(("minecraft:arrow", 2.2, 6.0, false)),
                                _ => None,
                            };
                            if item_name == "minecraft:bow" {
                                let enchants = read_item_enchantments(&held);
                                let power_lvl = enchants
                                    .iter()
                                    .find(|(n, _)| n == "minecraft:power")
                                    .map(|(_, l)| *l as f32)
                                    .unwrap_or(0.0);
                                let infinity = enchants.iter().any(|(n, l)| n == "minecraft:infinity" && *l > 0);
                                let arrow_id = mc_data::items::item_by_name("minecraft:arrow").map(|i| i.id).unwrap_or(0);
                                let arrow_slot = (9..=45usize).find(|&i| {
                                    let st = &p.inventory.slots[i];
                                    !st.is_empty() && st.item_id == arrow_id
                                });
                                if p.gamemode != 0 || arrow_slot.is_some() {
                                    if p.gamemode == 0 && !infinity {
                                        if let Some(asi) = arrow_slot {
                                            if p.inventory.slots[asi].count <= 1 {
                                                p.inventory.slots[asi] = ItemStack::EMPTY;
                                            } else {
                                                p.inventory.slots[asi].count -= 1;
                                            }
                                            let ast = p.inventory.slots[asi].clone();
                                            let sid = p.inventory.next_state_id();
                                            let _ = p.tx.send(encode_play_container_set_slot(0, sid, asi as i16, &ast));
                                        }
                                    }
                                    if p.gamemode == 0 {
                                        let tool = &mut p.inventory.slots[slot_idx];
                                        if SimState::apply_item_durability(tool, 1, now) || !tool.is_empty() {
                                            let st = tool.clone();
                                            let sid = p.inventory.next_state_id();
                                            let _ = p.tx.send(encode_play_container_set_slot(0, sid, slot_idx as i16, &st));
                                        }
                                    }
                                    let eye = Vec3::new(p.pos.x, p.pos.y + 1.52, p.pos.z);
                                    let bow_dmg = 6.0 + if power_lvl > 0.0 { 1.5 * power_lvl } else { 0.0 };
                                    pending_projectiles.push(("minecraft:arrow", p.entity_id, eye, yaw, pitch, 2.5, bow_dmg));
                                }
                            } else if let Some((proj_kind, speed, dmg, consume_self)) = throw_spec {
                                let eye = Vec3::new(p.pos.x, p.pos.y + 1.52, p.pos.z);
                                pending_projectiles.push((
                                    proj_kind,
                                    p.entity_id,
                                    eye,
                                    yaw,
                                    pitch,
                                    speed,
                                    dmg,
                                ));
                                if consume_self && p.gamemode == 0 {
                                    if let Some((si, updated)) = p.inventory.consume_one(offhand) {
                                        let sid = p.inventory.next_state_id();
                                        let _ = p.tx.send(encode_play_container_set_slot(
                                            0, sid, si, &updated,
                                        ));
                                    }
                                }
                            } else if item_name == "minecraft:shield" {
                                if p.shield_cooldown_ticks == 0 {
                                    p.is_blocking = true;
                                }
                            } else if item_name == "minecraft:crossbow" {
                                let enchants = read_item_enchantments(&held);
                                let multishot = enchants
                                    .iter()
                                    .any(|(name, _)| name == "minecraft:multishot");
                                let eye = Vec3::new(p.pos.x, p.pos.y + 1.52, p.pos.z);
                                for (_, py, pp) in crossbow_projectile_velocities(yaw, pitch, multishot) {
                                    pending_projectiles.push((
                                        "minecraft:arrow",
                                        p.entity_id,
                                        eye,
                                        py,
                                        pp,
                                        3.15,
                                        9.0,
                                    ));
                                }
                            } else if item_name == "minecraft:trident" {
                                let enchants = read_item_enchantments(&held);
                                let riptide_lvl = enchants
                                    .iter()
                                    .find(|(name, _)| name == "minecraft:riptide")
                                    .map(|(_, lvl)| *lvl)
                                    .unwrap_or(0);
                                if riptide_lvl > 0 {
                                    let vel = riptide_boost_velocity(yaw, pitch, riptide_lvl);
                                    let _ = p.tx.send(encode_play_set_entity_motion(p.entity_id, vel));
                                } else {
                                    let _vel = trident_throw_velocity(yaw, pitch);
                                    let eye = Vec3::new(p.pos.x, p.pos.y + 1.52, p.pos.z);
                                    pending_projectiles.push((
                                        "minecraft:trident",
                                        p.entity_id,
                                        eye,
                                        yaw,
                                        pitch,
                                        2.5,
                                        8.0,
                                    ));
                                }
                            } else if item_name == "minecraft:fishing_rod" {
                                let peid = p.entity_id;
                                if sim.fishing.is_fishing(peid) {
                                    match sim.fishing.reel_in(peid, now ^ (peid as u64)) {
                                        FishingReelResult::Caught {
                                            bobber_eid,
                                            item,
                                            xp_reward,
                                        } => {
                                            let rm = encode_play_remove_entities(&[bobber_eid]);
                                            let _ = p.tx.send(rm);
                                            let changed =
                                                p.inventory.give_item(item.item_id, item.count as u32);
                                            for (si, st) in changed {
                                                let sid = p.inventory.next_state_id();
                                                let _ = p.tx.send(encode_play_container_set_slot(
                                                    0, sid, si, &st,
                                                ));
                                            }
                                            add_experience_points(
                                                &mut p.xp_level,
                                                &mut p.xp_progress,
                                                &mut p.xp_total,
                                                xp_reward,
                                            );
                                            let _ = p.tx.send(encode_play_set_experience(
                                                p.xp_progress,
                                                p.xp_level,
                                                p.xp_total,
                                            ));
                                        }
                                        FishingReelResult::NoBite { bobber_eid } => {
                                            let _ = p.tx.send(encode_play_remove_entities(&[bobber_eid]));
                                        }
                                        FishingReelResult::NotFishing => {}
                                    }
                                } else {
                                    let bobber_eid = sim.next_entity_id;
                                    sim.next_entity_id += 1;
                                    let yr = (yaw as f64).to_radians();
                                    let bpos = Vec3::new(
                                        p.pos.x - yr.sin() * 2.0,
                                        p.pos.y + 0.5,
                                        p.pos.z + yr.cos() * 2.0,
                                    );
                                    let enchants = read_item_enchantments(&held);
                                    let lure = enchants
                                        .iter()
                                        .find(|(n, _)| n == "minecraft:lure")
                                        .map(|(_, l)| *l)
                                        .unwrap_or(0);
                                    let lots = enchants
                                        .iter()
                                        .find(|(n, _)| n == "minecraft:luck_of_the_sea")
                                        .map(|(_, l)| *l)
                                        .unwrap_or(0);
                                    sim.fishing.cast(peid, bobber_eid, bpos, lure, lots, now);
                                    if let Some(btid) = static_registry_protocol_id(
                                        "minecraft:entity_type",
                                        "minecraft:fishing_bobber",
                                    ) {
                                        let pkt = encode_play_add_entity(
                                            bobber_eid,
                                            Uuid::new_v4(),
                                            btid,
                                            bpos,
                                            Vec3::ZERO,
                                            0.0,
                                            yaw,
                                            yaw,
                                            peid,
                                        );
                                        let _ = p.tx.send(pkt);
                                    }
                                }
                            } else if (5..=8).contains(&cs.armor_slot) {
                                // Quick-equip armor into vanilla armor slot 5..=8!
                                let aslot = cs.armor_slot as usize;
                                p.inventory.slots.swap(slot_idx, aslot);
                                let s1 = p.inventory.next_state_id();
                                let _ = p.tx.send(encode_play_container_set_slot(
                                    0,
                                    s1,
                                    slot_idx as i16,
                                    &p.inventory.slots[slot_idx],
                                ));
                                let s2 = p.inventory.next_state_id();
                                let _ = p.tx.send(encode_play_container_set_slot(
                                    0,
                                    s2,
                                    aslot as i16,
                                    &p.inventory.slots[aslot],
                                ));
                                let hand_slot = if offhand {
                                    EquipmentSlot::OffHand
                                } else {
                                    EquipmentSlot::MainHand
                                };
                                let armor_eslot = match aslot {
                                    5 => EquipmentSlot::Head,
                                    6 => EquipmentSlot::Chest,
                                    7 => EquipmentSlot::Legs,
                                    _ => EquipmentSlot::Feet,
                                };
                                pending_equip_sync.push((
                                    p.entity_id,
                                    hand_slot,
                                    p.inventory.slots[slot_idx].clone(),
                                ));
                                pending_equip_sync.push((
                                    p.entity_id,
                                    armor_eslot,
                                    p.inventory.slots[aslot].clone(),
                                ));
                            } else if item_name == "minecraft:experience_bottle" {
                                let grant = 3 + ((now % 9) as i32);
                                add_experience_points(
                                    &mut p.xp_level,
                                    &mut p.xp_progress,
                                    &mut p.xp_total,
                                    grant,
                                );
                                let _ = p.tx.send(encode_play_set_experience(
                                    p.xp_progress,
                                    p.xp_level,
                                    p.xp_total,
                                ));
                                let bp = BlockPos::new(
                                    p.pos.x.floor() as i32,
                                    p.pos.y.floor() as i32,
                                    p.pos.z.floor() as i32,
                                );
                                pending_level_events.push((2002, bp, 0x385DC6));
                                if p.gamemode == 0 {
                                    if let Some((si, updated)) = p.inventory.consume_one(offhand) {
                                        let sid = p.inventory.next_state_id();
                                        let _ = p.tx.send(encode_play_container_set_slot(
                                            0, sid, si, &updated,
                                        ));
                                    }
                                }
                            } else if item_name == "minecraft:splash_potion" {
                                if let Some(pid) = item_potion_id(&held) {
                                    pending_splash = Some((p.dimension, p.pos, pid));
                                    let bp = BlockPos::new(
                                        p.pos.x.floor() as i32,
                                        p.pos.y.floor() as i32,
                                        p.pos.z.floor() as i32,
                                    );
                                    pending_level_events.push((2002, bp, 0x385DC6));
                                    if p.gamemode == 0 {
                                        if let Some((si, updated)) = p.inventory.consume_one(offhand)
                                        {
                                            let sid = p.inventory.next_state_id();
                                            let _ = p.tx.send(encode_play_container_set_slot(
                                                0, sid, si, &updated,
                                            ));
                                        }
                                    }
                                }
                            } else if item_name == "minecraft:firework_rocket" && p.is_fall_flying {
                                let yr = (yaw as f64).to_radians();
                                let pr = (pitch as f64).to_radians();
                                let look = Vec3::new(
                                    -yr.sin() * pr.cos(),
                                    -pr.sin(),
                                    yr.cos() * pr.cos(),
                                );
                                let boost = Vec3::new(look.x * 1.5, look.y * 1.5, look.z * 1.5);
                                let _ = p.tx.send(encode_play_set_entity_motion(p.entity_id, boost));
                                if p.gamemode == 0 {
                                    if let Some((si, updated)) = p.inventory.consume_one(offhand) {
                                        let sid = p.inventory.next_state_id();
                                        let _ = p.tx.send(encode_play_container_set_slot(
                                            0, sid, si, &updated,
                                        ));
                                    }
                                }
                            } else if item_name == "minecraft:milk_bucket" {
                                let removed_ids: Vec<i32> =
                                    p.effects.iter().map(|e| e.effect_id).collect();
                                p.effects.clear();
                                for eid in removed_ids {
                                    let _ = p.tx.send(encode_play_remove_mob_effect(p.entity_id, eid));
                                }
                                let _ = p.tx.send(SimState::build_player_attributes_pkt(p));
                                if p.gamemode == 0 {
                                    if let Some(empty_b) = mc_data::items::item_by_name("minecraft:bucket") {
                                        p.inventory.slots[slot_idx] = ItemStack::new(empty_b.id, 1);
                                        let sid = p.inventory.next_state_id();
                                        let _ = p.tx.send(encode_play_container_set_slot(
                                            0,
                                            sid,
                                            slot_idx as i16,
                                            &p.inventory.slots[slot_idx],
                                        ));
                                    }
                                }
                            } else if item_name == "minecraft:potion" {
                                if let Some(pid) = item_potion_id(&held) {
                                    for &(eff_name, dur, amp) in potion_effects_from_id(pid) {
                                        pending_effects.push((eff_name, dur, amp));
                                    }
                                    if p.gamemode == 0 {
                                        if let Some(gb) = mc_data::items::item_by_name("minecraft:glass_bottle") {
                                            p.inventory.slots[slot_idx] = ItemStack::new(gb.id, 1);
                                            let sid = p.inventory.next_state_id();
                                            let _ = p.tx.send(encode_play_container_set_slot(
                                                0,
                                                sid,
                                                slot_idx as i16,
                                                &p.inventory.slots[slot_idx],
                                            ));
                                        }
                                    }
                                }
                            } else if let Some(fi) = food_info(held.item_id) {
                                let always_edible = matches!(
                                    item_name,
                                    "minecraft:golden_apple" | "minecraft:enchanted_golden_apple"
                                );
                                if p.food < 20 || p.gamemode == 1 || always_edible {
                                    p.food = (p.food + fi.nutrition as i32).min(20);
                                    p.saturation =
                                        (p.saturation + fi.saturation).min(p.food as f32);
                                    let _ = p.tx.send(encode_play_set_health(
                                        p.health,
                                        p.food,
                                        p.saturation,
                                    ));
                                    if item_name == "minecraft:golden_apple" {
                                        pending_effects.push(("minecraft:regeneration", 100, 1));
                                        pending_effects.push(("minecraft:absorption", 2400, 0));
                                    } else if item_name == "minecraft:enchanted_golden_apple" {
                                        pending_effects.push(("minecraft:regeneration", 400, 1));
                                        pending_effects.push(("minecraft:resistance", 6000, 0));
                                        pending_effects.push(("minecraft:fire_resistance", 6000, 0));
                                        pending_effects.push(("minecraft:absorption", 2400, 3));
                                    }
                                    if p.gamemode == 0 {
                                        if let Some((si, updated)) =
                                            p.inventory.consume_one(offhand)
                                        {
                                            let sid = p.inventory.next_state_id();
                                            let _ = p.tx.send(encode_play_container_set_slot(
                                                0, sid, si, &updated,
                                            ));
                                        }
                                    }
                                }
                            }
                        }
                        if sequence > 0 {
                            let _ = p.tx.send(encode_play_block_changed_ack(sequence));
                        }
                    }
                    PlayServerbound::ChunkBatchReceived {
                        desired_chunks_per_tick,
                    } => {
                        p.unacknowledged_batches = p.unacknowledged_batches.saturating_sub(1);
                        p.max_unacknowledged_batches = 10;
                        p.desired_chunks_per_tick = if desired_chunks_per_tick.is_nan() {
                            0.01
                        } else {
                            desired_chunks_per_tick.clamp(0.01, 64.0)
                        };
                        if p.unacknowledged_batches == 0 {
                            p.batch_quota = p.batch_quota.max(1.0);
                        }
                    }
                    _ => {}
                }

                stream_chunks_for_player(p, &mut sim.dim_tickets);
            }

            if let Some(pos) = pending_open_menu {
                sim.open_block_menu(handle, pos);
            }

            if let Some(bed_pos) = pending_bed_use {
                sim.handle_bed_interact(handle, bed_pos);
            }

            if let Some((target_eid, hand)) = pending_interact {
                sim.handle_entity_interact(handle, target_eid, hand);
            }

            if let Some((vkind, etype, vpos, vyaw)) = pending_vehicle_spawn {
                let eid = sim.alloc_entity_id();
                if let Some(vent) = sim.live_entities.spawn_vehicle(eid, vkind, etype, vpos, vyaw) {
                    sim.spawn_world_entity_in(pdim, vent);
                }
            }

            if let Some((cid, slot_num, button_num, click_type)) = pending_container_click {
                sim.handle_container_click(handle, cid, slot_num, button_num, click_type);
            }

            if let Some(cid) = pending_container_close {
                sim.handle_container_close(handle, cid);
            }

            if pending_fall_damage > 0.0 {
                sim.damage_player(handle, pending_fall_damage, "fell from a high place");
            }

            if pending_respawn {
                sim.handle_respawn(handle);
            }

            if let Some((spos, lines, is_front)) = pending_sign_update {
                if let Some(be) = sim.world.ensure_block_entity_in(pdim, spos) {
                    if let BlockEntityKind::Sign {
                        ref mut front_lines,
                        ref mut back_lines,
                        is_waxed,
                    } = be.kind
                    {
                        if !is_waxed {
                            if is_front {
                                *front_lines = lines;
                            } else {
                                *back_lines = lines;
                            }
                            let nbt = be.save_to_nbt();
                            if let Ok(pkt) = encode_play_block_entity_data(
                                spos,
                                block_entity_types::SIGN,
                                &nbt,
                            ) {
                                for (_, other) in sim.players.iter() {
                                    let _ = other.tx.send(pkt.clone());
                                }
                            }
                        }
                    }
                }
            }

            for (eff_name, dur, amp) in pending_effects {
                let _ = sim.give_player_effect(handle, eff_name, dur, amp);
            }

            if let Some((sdim, spos, pid)) = pending_splash {
                let splash_targets: Vec<PlayerHandle> = sim
                    .players
                    .iter()
                    .filter(|(_, pl)| {
                        pl.dimension == sdim
                            && !pl.dead
                            && (pl.pos.x - spos.x).powi(2)
                                + (pl.pos.y - spos.y).powi(2)
                                + (pl.pos.z - spos.z).powi(2)
                                <= 16.0
                    })
                    .map(|(h, _)| h)
                    .collect();
                for &(eff_name, dur, amp) in potion_effects_from_id(pid) {
                    for &th in &splash_targets {
                        let _ = sim.give_player_effect(th, eff_name, dur, amp);
                    }
                }
            }

            for (pkind, owner_eid, origin, pyaw, ppitch, speed, dmg) in pending_projectiles {
                let eid = sim.alloc_entity_id();
                if let Some(ent) = WorldEntity::spawn_projectile(
                    eid, pkind, owner_eid, origin, pyaw, ppitch, speed, dmg,
                ) {
                    sim.spawn_world_entity_in(pdim, ent);
                }
            }

            for (ev_type, ev_pos, ev_data) in pending_level_events {
                let lpkt = encode_play_level_event(ev_type, ev_pos, ev_data, false);
                for (_, other) in sim.players.iter() {
                    if other.dimension == pdim {
                        let _ = other.tx.send(lpkt.clone());
                    }
                }
            }

            if let Some((center, power, fire)) = pending_explosion {
                sim.trigger_explosion_in(pdim, center, power, fire);
            }

            if let Some(wpos) = pending_wither_spawn {
                let weid = sim.alloc_entity_id();
                if let Some(mut went) = WorldEntity::spawn_mob(weid, "minecraft:wither", wpos) {
                    if let EntityKind::Mob {
                        ref mut health,
                        ref mut max_health,
                        ..
                    } = went.kind
                    {
                        *max_health = 300.0;
                        *health = 100.0;
                    }
                    let wstate = WitherBossState::spawn(weid, wpos);
                    let add_bar = encode_play_boss_event_add(
                        wstate.boss_uuid,
                        &text_component("Wither"),
                        wstate.boss_progress(),
                        BossBarColor::Purple,
                        BossBarOverlay::Progress,
                        false,
                        true,
                        false,
                    )
                    .ok();
                    sim.wither_bosses.push(wstate);
                    sim.spawn_world_entity_in(pdim, went);
                    if let Some(bpkt) = add_bar {
                        for (_, other) in sim.players.iter() {
                            if other.dimension == pdim {
                                let _ = other.tx.send(bpkt.clone());
                            }
                        }
                    }
                }
            }

            if !pending_equip_sync.is_empty() {
                let eid = pending_equip_sync[0].0;
                let pairs: Vec<(EquipmentSlot, ItemStack)> = pending_equip_sync
                    .into_iter()
                    .map(|(_, s, st)| (s, st))
                    .collect();
                if let Ok(epkt) = encode_play_set_equipment(eid, &pairs) {
                    for (other_h, other) in sim.players.iter() {
                        if other_h != handle && other.dimension == pdim {
                            let _ = other.tx.send(epkt.clone());
                        }
                    }
                }
            }

            for (pos, vel, stack, delay) in drop_spawns {
                let eid = sim.alloc_entity_id();
                let ent = WorldEntity::spawn_item(eid, pos, vel, stack, delay);
                sim.spawn_world_entity_in(pdim, ent);
            }

            if let Some(target_eid) = pending_attack {
                let (attacker_yaw, attack_dmg, kb_bonus, looting_lvl, fire_aspect, is_crit) = sim
                    .players
                    .get_mut(handle)
                    .map(|p| {
                        let held_idx = p.inventory.held_slot_index();
                        let held_stack = &p.inventory.slots[held_idx];
                        let held_id = held_stack.item_id;
                        let bonus = if held_id > 0 {
                            item_combat_stats(held_id).attack_damage
                        } else {
                            0.0
                        };
                        let enchants = read_item_enchantments(held_stack);
                        let sharp = enchants
                            .iter()
                            .find(|(n, _)| n == "minecraft:sharpness")
                            .map(|(_, l)| 0.5 * (*l as f32) + 0.5)
                            .unwrap_or(0.0);
                        let mut kb = enchants
                            .iter()
                            .find(|(n, _)| n == "minecraft:knockback")
                            .map(|(_, l)| *l as f64)
                            .unwrap_or(0.0);
                        let loot = enchants
                            .iter()
                            .find(|(n, _)| n == "minecraft:looting")
                            .map(|(_, l)| *l)
                            .unwrap_or(0);
                        let fire_asp = enchants
                            .iter()
                            .find(|(n, _)| n == "minecraft:fire_aspect")
                            .map(|(_, l)| *l as i32)
                            .unwrap_or(0);
                        let str_bonus: f32 = p
                            .effects
                            .iter()
                            .filter(|e| e.name == "minecraft:strength")
                            .map(|e| 3.0 * (e.amplifier + 1) as f32)
                            .sum();
                        let weak_pen: f32 = p
                            .effects
                            .iter()
                            .filter(|e| e.name == "minecraft:weakness")
                            .map(|e| 4.0 * (e.amplifier + 1) as f32)
                            .sum();
                        let crit = !p.dead && !p.on_ground && p.fall_distance > 0.0 && !p.is_fall_flying;
                        if p.is_sprinting {
                            kb += 1.0;
                            p.is_sprinting = false;
                        }
                        if p.gamemode == 0 {
                            p.food_exhaustion = (p.food_exhaustion + 0.1).min(40.0);
                            let tool = &mut p.inventory.slots[held_idx];
                            if SimState::apply_item_durability(tool, 1, now ^ 0x55AA) || !tool.is_empty()
                            {
                                let st = tool.clone();
                                let sid = p.inventory.next_state_id();
                                let _ = p.tx.send(encode_play_container_set_slot(
                                    0,
                                    sid,
                                    held_idx as i16,
                                    &st,
                                ));
                            }
                        }
                        let mut total_dmg = (1.0 + bonus + sharp + str_bonus - weak_pen).max(0.5);
                        if crit {
                            total_dmg *= 1.5;
                        }
                        ((p.yaw as f64).to_radians(), total_dmg, kb, loot, fire_asp, crit)
                    })
                    .unwrap_or((0.0, 1.0, 0.0, 0, 0, false));
                if is_crit {
                    let crit_pkt = encode_play_animate(target_eid, animate_action::CRITICAL_HIT);
                    for (_, p) in sim.players.iter() {
                        let _ = p.tx.send(crit_pkt.clone());
                    }
                }
                let _ = fire_aspect;
                let target_h = sim
                    .entities
                    .iter()
                    .find_map(|(h, e)| if e.entity_id == target_eid { Some(h) } else { None });
                if let Some(th) = target_h {
                    let mut died = false;
                    let mut mob_death_drop: Option<(Vec3, String)> = None;
                    let mut knock_pkt = None;
                    let mut health_pkt = None;
                    if let Some(ent) = sim.entities.get_mut(th) {
                        if let EntityKind::Mob {
                            ref type_name,
                            ref mut health,
                            ref mut hurt_ticks,
                            ..
                        } = ent.kind
                        {
                            if *hurt_ticks == 0 {
                                *health = (*health - attack_dmg).max(0.0);
                                *hurt_ticks = 10;
                                let kb_scale = 0.4 + 0.5 * kb_bonus;
                                ent.vel.x += -attacker_yaw.sin() * kb_scale;
                                ent.vel.y = 0.35 + 0.05 * kb_bonus;
                                ent.vel.z += attacker_yaw.cos() * kb_scale;
                                knock_pkt = Some(encode_play_set_entity_motion(ent.entity_id, ent.vel));
                                health_pkt = Some(encode_play_set_entity_data(
                                    ent.entity_id,
                                    &[EntityDataValue::Float(9, *health)],
                                ));
                                died = *health <= 0.0;
                                if died {
                                    mob_death_drop = Some((ent.pos, type_name.clone()));
                                }
                            }
                        }
                    }
                    for (_, p) in sim.players.iter() {
                        if let Some(ref kp) = knock_pkt {
                            let _ = p.tx.send(kp.clone());
                        }
                        if let Some(ref hp) = health_pkt {
                            let _ = p.tx.send(hp.clone());
                        }
                    }
                    if died {
                        let mdim = sim.entity_dim(target_eid);
                        sim.remove_world_entity(th);
                        let rm = encode_play_remove_entities(&[target_eid]);
                        for (_, p) in sim.players.iter() {
                            if p.dimension == mdim {
                                let _ = p.tx.send(rm.clone());
                            }
                        }
                        if let Some((dpos, mtype)) = mob_death_drop {
                            for drop in entity_loot(&mtype) {
                                let bonus = if looting_lvl > 0 {
                                    ((now.wrapping_add(drop.item_id as u64)) % (looting_lvl as u64 + 1)) as u8
                                } else {
                                    0
                                };
                                let cnt = drop.min_count.max(1).saturating_add(bonus);
                                let ieid = sim.alloc_entity_id();
                                sim.spawn_world_entity_in(
                                    mdim,
                                    WorldEntity::spawn_item(
                                        ieid,
                                        Vec3::new(dpos.x, dpos.y + 0.5, dpos.z),
                                        Vec3::new(0.0, 0.2, 0.0),
                                        ItemStack::new(drop.item_id, cnt),
                                        10,
                                    ),
                                );
                            }
                            // Grant vanilla mob-kill experience (+5 XP)
                            if let Some(p) = sim.players.get_mut(handle) {
                                add_experience_points(
                                    &mut p.xp_level,
                                    &mut p.xp_progress,
                                    &mut p.xp_total,
                                    5,
                                );
                                let _ = p.tx.send(encode_play_set_experience(
                                    p.xp_progress,
                                    p.xp_level,
                                    p.xp_total,
                                ));
                            }
                            sim.award_player_advancements(handle, |adv| adv.check_entity_killed(&mtype));
                        }
                    }
                } else {
                    // Check PvP player target
                    let victim_h = sim.players.iter().find_map(|(ph, pl)| {
                        if pl.entity_id == target_eid && ph != handle {
                            Some(ph)
                        } else {
                            None
                        }
                    });
                    if let Some(vh) = victim_h {
                        if sim.world.gamerules.pvp() {
                            let (attacker_name, attacker_pos, weapon_name) = sim
                                .players
                                .get(handle)
                                .map(|p| {
                                    let held_id = p.inventory.held_item().item_id;
                                    let wname = if held_id > 0 {
                                        item_by_id(held_id).map(|i| i.name)
                                    } else {
                                        None
                                    };
                                    (p.profile.name.clone(), p.pos, wname)
                                })
                                .unwrap_or_else(|| ("a player".into(), Vec3::ZERO, None));
                            if fire_aspect > 0 {
                                if let Some(vp) = sim.players.get_mut(vh) {
                                    vp.fire_ticks = vp.fire_ticks.max(fire_aspect * 80);
                                }
                            }
                            sim.damage_player_from(
                                vh,
                                attack_dmg,
                                &format!("was slain by {attacker_name}"),
                                Some((attacker_pos, weapon_name)),
                            );
                        }
                    } else if let Some(w_idx) = sim.wither_bosses.iter().position(|w| w.entity_id == target_eid) {
                        sim.apply_wither_damage(w_idx, attack_dmg);
                    } else if let Some((dragon_hit, crystal_hit)) = sim.dragon_fight.as_ref().map(|f| {
                        (
                            f.dragon_eid == Some(target_eid),
                            f.crystals.iter().any(|c| c.alive && c.entity_id == target_eid),
                        )
                    }) {
                        if dragon_hit {
                            sim.apply_dragon_damage(target_eid, attack_dmg);
                        } else if crystal_hit {
                            sim.destroy_end_crystal(target_eid);
                        }
                    }
                }
            }

            if let Some((cmd_raw, sender_pos)) = pending_command {
                if let Some(extra_action) = parse_extra_command(&cmd_raw, sender_pos) {
                    let reply_msg = sim.execute_extra_command(handle, extra_action);
                    if let Some(p) = sim.players.get(handle) {
                        if let Ok(pkt) = encode_play_system_chat(&reply_msg, false) {
                            let _ = p.tx.send(pkt);
                        }
                    }
                } else {
                let action = commands::parse_command(&cmd_raw, sender_pos);
                match action {
                    CommandAction::Reply(msg) => {
                        if let Some(p) = sim.players.get(handle) {
                            if let Ok(pkt) = encode_play_system_chat(&msg, false) {
                                let _ = p.tx.send(pkt);
                            }
                        }
                    }
                    CommandAction::SetGamemode(gm) => {
                        sim.set_player_gamemode(handle, gm, true);
                    }
                    CommandAction::Teleport { target, pos: dest } => {
                        let targets = sim.resolve_target_players(handle, target.as_deref());
                        let tcount = targets.len();
                        for th in targets {
                            if let Some(p) = sim.players.get_mut(th) {
                                p.pos = dest;
                                let tp_id = p.next_teleport_id;
                                p.next_teleport_id += 1;
                                let _ = p.tx.send(encode_play_player_position(
                                    tp_id,
                                    dest,
                                    Vec3::ZERO,
                                    p.yaw,
                                    p.pitch,
                                    0,
                                ));
                                stream_chunks_for_player(p, &mut sim.dim_tickets);
                                if th == handle {
                                    moved = Some((p.entity_id, p.pos, p.yaw, p.pitch, p.on_ground));
                                }
                            }
                        }
                        if let Some(p) = sim.players.get(handle) {
                            if let Ok(pkt) = encode_play_system_chat(
                                &format!("Teleported {tcount} target(s) to {:.2}, {:.2}, {:.2}", dest.x, dest.y, dest.z),
                                false,
                            ) {
                                let _ = p.tx.send(pkt);
                            }
                        }
                    }
                    CommandAction::SetBlock { pos, state } => {
                        if sim.world.set_block_and_relight_in(pdim, pos, state).is_some() {
                            block_changes.push((pos, state));
                            block_changes.extend(propagate_neighbor_updates_ex(
                                &mut sim.world.as_dim_world(pdim),
                                &mut sim.dim_schedulers[dim_index(pdim)],
                                now,
                                &[pos],
                                pdim == DimensionId::Nether,
                            ));
                            if let Some(p) = sim.players.get(handle) {
                                if let Ok(pkt) = encode_play_system_chat(
                                    &format!(
                                        "Changed the block at {}, {}, {} to {}",
                                        pos.x,
                                        pos.y,
                                        pos.z,
                                        state.block_name()
                                    ),
                                    false,
                                ) {
                                    let _ = p.tx.send(pkt);
                                }
                            }
                        }
                    }
                    CommandAction::Give {
                        target,
                        item_id,
                        item_name,
                        count,
                    } => {
                        let targets = sim.resolve_target_players(handle, target.as_deref());
                        let mut adv_outs = Vec::new();
                        let tcount = targets.len();
                        for th in targets {
                            if let Some(p) = sim.players.get_mut(th) {
                                let changed = p.inventory.give_item(item_id, count);
                                for (slot_idx, st) in changed {
                                    let sid = p.inventory.next_state_id();
                                    let _ = p.tx.send(encode_play_container_set_slot(
                                        0, sid, slot_idx, &st,
                                    ));
                                }
                                let awarded = p.advancements.check_item_obtained(item_name);
                                if !awarded.is_empty() {
                                    adv_outs.push((p.profile.name.clone(), awarded));
                                }
                            }
                        }
                        for (pname, awarded) in adv_outs {
                            sim.announce_advancements(&pname, awarded);
                        }
                        if let Some(p) = sim.players.get(handle) {
                            if let Ok(pkt) = encode_play_system_chat(
                                &format!("Gave {count} [{item_name}] to {tcount} target(s)"),
                                false,
                            ) {
                                let _ = p.tx.send(pkt);
                            }
                        }
                    }
                    CommandAction::SetTime(ticks) => {
                        sim.world.day_time = ticks;
                        time_broadcast = Some(ticks);
                        if let Some(p) = sim.players.get(handle) {
                            if let Ok(pkt) =
                                encode_play_system_chat(&format!("Set the time to {ticks}"), false)
                            {
                                let _ = p.tx.send(pkt);
                            }
                        }
                    }
                    CommandAction::QueryTime => {
                        if let Some(p) = sim.players.get(handle) {
                            if let Ok(pkt) = encode_play_system_chat(
                                &format!(
                                    "The time is {} (game_time={})",
                                    sim.world.day_time % 24000,
                                    sim.world.game_time
                                ),
                                false,
                            ) {
                                let _ = p.tx.send(pkt);
                            }
                        }
                    }
                    CommandAction::SaveAll => {
                        sim.save_all_players();
                        let msg = match sim.world.save_dirty_chunks() {
                            Ok(n) => format!(
                                "Saved the game ({n} dirty chunk(s), level.dat, and playerdata)"
                            ),
                            Err(e) => format!("Save failed: {e}"),
                        };
                        if let Some(p) = sim.players.get(handle) {
                            if let Ok(pkt) = encode_play_system_chat(&msg, false) {
                                let _ = p.tx.send(pkt);
                            }
                        }
                    }
                    CommandAction::SetWeather {
                        raining,
                        thundering,
                        duration_ticks,
                    } => {
                        sim.apply_weather(raining, thundering, duration_ticks);
                        let label = if !raining {
                            "clear"
                        } else if thundering {
                            "rain & thunder"
                        } else {
                            "rain"
                        };
                        if let Some(p) = sim.players.get(handle) {
                            if let Ok(pkt) =
                                encode_play_system_chat(&format!("Set the weather to {label}"), false)
                            {
                                let _ = p.tx.send(pkt);
                            }
                        }
                    }
                    CommandAction::Xp {
                        set_mode,
                        amount,
                        is_levels,
                    } => {
                        if let Some(p) = sim.players.get_mut(handle) {
                            if set_mode {
                                if is_levels {
                                    p.xp_level = amount.max(0);
                                } else {
                                    p.xp_level = 0;
                                    p.xp_progress = 0.0;
                                    p.xp_total = 0;
                                    if amount > 0 {
                                        add_experience_points(
                                            &mut p.xp_level,
                                            &mut p.xp_progress,
                                            &mut p.xp_total,
                                            amount,
                                        );
                                    }
                                }
                            } else if is_levels {
                                p.xp_level = p.xp_level.saturating_add(amount).max(0);
                                if p.xp_level == 0 && amount < 0 {
                                    p.xp_progress = 0.0;
                                    p.xp_total = 0;
                                }
                            } else {
                                add_experience_points(
                                    &mut p.xp_level,
                                    &mut p.xp_progress,
                                    &mut p.xp_total,
                                    amount,
                                );
                            }
                            let _ = p.tx.send(encode_play_set_experience(
                                p.xp_progress,
                                p.xp_level,
                                p.xp_total,
                            ));
                            if let Ok(pkt) = encode_play_system_chat(
                                &format!(
                                    "Experience updated: level {} ({} total XP)",
                                    p.xp_level, p.xp_total
                                ),
                                false,
                            ) {
                                let _ = p.tx.send(pkt);
                            }
                        }
                    }
                    CommandAction::EffectGive {
                        target,
                        effect,
                        seconds,
                        amplifier,
                    } => {
                        let targets = sim.resolve_target_players(handle, target.as_deref());
                        let mut ok_count = 0usize;
                        let mut last_err = None;
                        for th in targets {
                            match sim.give_player_effect(th, &effect, seconds * 20, amplifier) {
                                Ok(()) => ok_count += 1,
                                Err(e) => last_err = Some(e),
                            }
                        }
                        let msg = if let (0, Some(e)) = (ok_count, last_err) {
                            e
                        } else {
                            format!("Applied effect {effect} ({seconds}s, amp {amplifier}) to {ok_count} target(s)")
                        };
                        if let Some(p) = sim.players.get(handle) {
                            if let Ok(pkt) = encode_play_system_chat(&msg, false) {
                                let _ = p.tx.send(pkt);
                            }
                        }
                    }
                    CommandAction::EffectClear { target } => {
                        let targets = sim.resolve_target_players(handle, target.as_deref());
                        let mut total = 0usize;
                        for th in targets {
                            total += sim.clear_player_effects(th);
                        }
                        if let Some(p) = sim.players.get(handle) {
                            if let Ok(pkt) = encode_play_system_chat(
                                &format!("Removed {total} active effect(s)"),
                                false,
                            ) {
                                let _ = p.tx.send(pkt);
                            }
                        }
                    }
                    CommandAction::ListPlayers => {
                        let names: Vec<String> = sim
                            .players
                            .iter()
                            .map(|(_, pl)| pl.profile.name.clone())
                            .collect();
                        let msg = format!(
                            "There are {} of a max of {} players online: {}",
                            names.len(),
                            ctx.config.max_players,
                            names.join(", ")
                        );
                        if let Some(p) = sim.players.get(handle) {
                            if let Ok(pkt) = encode_play_system_chat(&msg, false) {
                                let _ = p.tx.send(pkt);
                            }
                        }
                    }
                    CommandAction::Seed => {
                        if let Some(p) = sim.players.get(handle) {
                            if let Ok(pkt) = encode_play_system_chat(
                                &format!("Seed: [{}]", sim.world.seed),
                                false,
                            ) {
                                let _ = p.tx.send(pkt);
                            }
                        }
                    }
                    CommandAction::Biome => {
                        if let Some(p) = sim.players.get(handle) {
                            let bx = p.pos.x.floor() as i32;
                            let by = p.pos.y.floor() as i32;
                            let bz = p.pos.z.floor() as i32;
                            let bname = sim.world.biome_name_in(p.dimension, bx, by, bz);
                            if let Ok(pkt) = encode_play_system_chat(
                                &format!("Biome at ({bx}, {by}, {bz}): {bname}"),
                                false,
                            ) {
                                let _ = p.tx.send(pkt);
                            }
                        }
                    }
                    CommandAction::SwitchDimension(dim_name) => {
                        if let Some(target) = DimensionId::from_name(&dim_name) {
                            sim.switch_dimension(handle, target);
                            if let Some(p) = sim.players.get(handle) {
                                if let Ok(pkt) = encode_play_system_chat(
                                    &format!("Switched dimension to {}", target.name()),
                                    false,
                                ) {
                                    let _ = p.tx.send(pkt);
                                }
                            }
                        }
                    }
                    CommandAction::Op(_)
                    | CommandAction::Deop(_)
                    | CommandAction::Ban { .. }
                    | CommandAction::Pardon(_)
                    | CommandAction::Kick { .. }
                    | CommandAction::Whitelist { .. } => {
                        let (msg, _) = sim.execute_admin_or_console(&cmd_raw, ctx, stop_signal);
                        if let Some(p) = sim.players.get(handle) {
                            if let Ok(pkt) = encode_play_system_chat(&msg, false) {
                                let _ = p.tx.send(pkt);
                            }
                        }
                    }
                    CommandAction::PlaceTemplate {
                        template_id,
                        pos,
                        rotation_deg,
                    } => {
                        let msg = match StructureTemplate::load_from_data_dir(
                            &ctx.config.data_dir,
                            &template_id,
                        ) {
                            Ok(tpl) => {
                                let rot = StructureRotation::from_degrees(rotation_deg);
                                let (placed, bes) = tpl.place(&mut sim.world, pos, rot);
                                let count = placed.len();
                                for be in bes {
                                    sim.world.insert_block_entity(be);
                                }
                                block_changes.extend(placed);
                                format!(
                                    "Placed template {template_id} ({count} blocks) at {}, {}, {}",
                                    pos.x, pos.y, pos.z
                                )
                            }
                            Err(e) => format!("Failed to load template {template_id}: {e}"),
                        };
                        if let Some(p) = sim.players.get(handle) {
                            if let Ok(pkt) = encode_play_system_chat(&msg, false) {
                                let _ = p.tx.send(pkt);
                            }
                        }
                    }
                    CommandAction::PlaceJigsaw {
                        pool,
                        max_depth,
                        pos,
                    } => {
                        let msg = match assemble_jigsaw_structure(
                            &ctx.config.data_dir,
                            &pool,
                            pos,
                            max_depth.clamp(1, 7) as u8,
                            48,
                            sim.world.seed as u64,
                        ) {
                            Ok(assembled) => {
                                let piece_count = assembled.pieces.len();
                                match place_assembled_jigsaw(
                                    &ctx.config.data_dir,
                                    &assembled,
                                    &mut sim.world,
                                ) {
                                    Ok(placed) => {
                                        let block_count = placed.len();
                                        block_changes.extend(placed);
                                        format!(
                                            "Placed jigsaw {pool} ({piece_count} pieces, {block_count} blocks) at {}, {}, {}",
                                            pos.x, pos.y, pos.z
                                        )
                                    }
                                    Err(e) => format!("Failed to place jigsaw {pool}: {e}"),
                                }
                            }
                            Err(e) => format!("Failed to assemble jigsaw {pool}: {e}"),
                        };
                        if let Some(p) = sim.players.get(handle) {
                            if let Ok(pkt) = encode_play_system_chat(&msg, false) {
                                let _ = p.tx.send(pkt);
                            }
                        }
                    }
                    CommandAction::Summon { entity_type, pos } => {
                        let eid = sim.alloc_entity_id();
                        let msg = if let Some(ent) = WorldEntity::spawn_mob(eid, &entity_type, pos) {
                            sim.spawn_world_entity_in(pdim, ent);
                            format!("Summoned new {entity_type} (entity #{eid})")
                        } else {
                            format!("Unknown entity type: {entity_type}")
                        };
                        if let Some(p) = sim.players.get(handle) {
                            if let Ok(pkt) = encode_play_system_chat(&msg, false) {
                                let _ = p.tx.send(pkt);
                            }
                        }
                    }
                    CommandAction::KillEntities { target } => {
                        let mut killed_eids = Vec::new();
                        let mut kill_players = Vec::new();
                        if let Some(ref sel_str) = target {
                            let target_eids: HashSet<i32> =
                                sim.resolve_target_entity_ids(handle, sel_str).into_iter().collect();
                            let to_rm: Vec<(Handle<WorldEntity>, i32)> = sim
                                .entities
                                .iter()
                                .filter(|(_, e)| target_eids.contains(&e.entity_id))
                                .map(|(h, e)| (h, e.entity_id))
                                .collect();
                            for (h, eid) in to_rm {
                                sim.remove_world_entity(h);
                                killed_eids.push(eid);
                            }
                            for (ph, p) in sim.players.iter() {
                                if target_eids.contains(&p.entity_id) {
                                    kill_players.push(ph);
                                }
                            }
                        } else {
                            let all_handles: Vec<(Handle<WorldEntity>, i32)> = sim
                                .entities
                                .iter()
                                .map(|(h, e)| (h, e.entity_id))
                                .collect();
                            for (h, eid) in all_handles {
                                sim.remove_world_entity(h);
                                killed_eids.push(eid);
                            }
                        }
                        let total = killed_eids.len() + kill_players.len();
                        if !killed_eids.is_empty() {
                            let rm = encode_play_remove_entities(&killed_eids);
                            for (_, other) in sim.players.iter() {
                                let _ = other.tx.send(rm.clone());
                            }
                        }
                        for kh in kill_players {
                            sim.damage_player(kh, 1000.0, "was killed by command");
                        }
                        if let Some(p) = sim.players.get(handle) {
                            if let Ok(pkt) =
                                encode_play_system_chat(&format!("Killed {total} entity(s)"), false)
                            {
                                let _ = p.tx.send(pkt);
                            }
                        }
                    }
                    CommandAction::Execute { dim, subcommand } => {
                        let target_dim = dim
                            .as_deref()
                            .and_then(DimensionId::from_name)
                            .unwrap_or(pdim);
                        let sub_action = commands::parse_command(&subcommand, sender_pos);
                        match sub_action {
                            CommandAction::Teleport { target, pos: dest } => {
                                let targets = sim.resolve_target_players(handle, target.as_deref());
                                for th in targets {
                                    let cur_dim = sim.players.get(th).map(|p| p.dimension);
                                    if cur_dim.is_some() && cur_dim != Some(target_dim) {
                                        sim.switch_dimension(th, target_dim);
                                    }
                                    if let Some(p) = sim.players.get_mut(th) {
                                        p.pos = dest;
                                        let tp_id = p.next_teleport_id;
                                        p.next_teleport_id += 1;
                                        let _ = p.tx.send(encode_play_player_position(
                                            tp_id,
                                            dest,
                                            Vec3::ZERO,
                                            p.yaw,
                                            p.pitch,
                                            0,
                                        ));
                                        stream_chunks_for_player(p, &mut sim.dim_tickets);
                                        if th == handle && target_dim == pdim {
                                            moved = Some((p.entity_id, p.pos, p.yaw, p.pitch, p.on_ground));
                                        }
                                    }
                                }
                            }
                            CommandAction::SetBlock { pos, state } => {
                                if sim.world.set_block_and_relight_in(target_dim, pos, state).is_some() {
                                    let gt = sim.world.game_time as u64;
                                    let mut ch = vec![(pos, state)];
                                    ch.extend(propagate_neighbor_updates_ex(
                                        &mut sim.world.as_dim_world(target_dim),
                                        &mut sim.dim_schedulers[dim_index(target_dim)],
                                        gt,
                                        &[pos],
                                        target_dim == DimensionId::Nether,
                                    ));
                                    sim.broadcast_block_changes_in(target_dim, &ch);
                                }
                            }
                            _ => {
                                if let Some(extra) = parse_extra_command(&subcommand, sender_pos) {
                                    let msg = sim.execute_extra_command(handle, extra);
                                    if let Some(p) = sim.players.get(handle) {
                                        if let Ok(pkt) = encode_play_system_chat(&msg, false) {
                                            let _ = p.tx.send(pkt);
                                        }
                                    }
                                } else {
                                    let (msg, _) = sim.execute_admin_or_console(&subcommand, ctx, stop_signal);
                                    if let Some(p) = sim.players.get(handle) {
                                        if let Ok(pkt) = encode_play_system_chat(&msg, false) {
                                            let _ = p.tx.send(pkt);
                                        }
                                    }
                                }
                            }
                        }
                    }
                    CommandAction::StopServer => {
                        sim.save_all_players();
                        let _ = sim.world.save_dirty_chunks();
                        if let Ok(pkt) = encode_play_system_chat("Stopping the server", false) {
                            for (_, other) in sim.players.iter() {
                                let _ = other.tx.send(pkt.clone());
                            }
                        }
                        if let Some(sig) = stop_signal.take() {
                            let _ = sig.send(());
                        }
                        return true;
                    }
                }
                }
            }

            sim.broadcast_block_changes_in(pdim, &block_changes);

            if let Some(ticks) = time_broadcast {
                let time_pkt = encode_play_set_time(
                    sim.world.game_time,
                    &[(sim.overworld_clock_id, ticks, 0.0, 1.0)],
                );
                for (_, other) in sim.players.iter() {
                    let _ = other.tx.send(time_pkt.clone());
                }
            }

            if let Some((eid, pos, yaw, pitch, on_ground)) = moved {
                let sync_pkt = encode_play_entity_position_sync(eid, pos, yaw, pitch, on_ground);
                for (other_h, other) in sim.players.iter() {
                    if other_h != handle && other.dimension == pdim {
                        let _ = other.tx.send(sync_pkt.clone());
                    }
                }
            }

            if let Some(msg) = chat_broadcast {
                info!("[Chat] {msg}");
                if let Ok(pkt) = encode_play_system_chat(&msg, false) {
                    for (_, other) in sim.players.iter() {
                        let _ = other.tx.send(pkt.clone());
                    }
                }
            }
        }

        TickEvent::ExtraPacket { handle, packet } => match packet {
            PlayExtraServerbound::Swing { hand } => {
                if let Some((eid, pdim)) = sim.players.get(handle).map(|p| (p.entity_id, p.dimension)) {
                    let spkt = encode_play_swing_animation(eid, hand, SwingAnimationType::Whack, 6);
                    for (other_h, other) in sim.players.iter() {
                        if other_h != handle && other.dimension == pdim {
                            let _ = other.tx.send(spkt.clone());
                        }
                    }
                }
            }
            PlayExtraServerbound::ContainerButtonClick {
                container_id,
                button_id,
            } => {
                let mut enchanted = false;
                if let Some(p) = sim.players.get_mut(handle) {
                    if let Some(OpenMenu::Workstation(ref mut ws)) = p.open_menu {
                        if ws.container_id() == container_id {
                            let is_creative = p.gamemode == 1;
                            let is_enchant = matches!(ws, WorkstationMenu::Enchanting { .. });
                            let out = ws.handle_button_click(
                                &mut p.inventory,
                                button_id,
                                p.xp_level,
                                is_creative,
                            );
                            if is_enchant && out.xp_level_delta < 0 {
                                enchanted = true;
                            }
                            if out.xp_level_delta != 0 {
                                p.xp_level = (p.xp_level + out.xp_level_delta).max(0);
                                let _ = p.tx.send(encode_play_set_experience(
                                    p.xp_progress,
                                    p.xp_level,
                                    p.xp_total,
                                ));
                            }
                            if let Some(seed) = out.new_enchant_seed {
                                p.enchantment_seed = seed;
                            }
                            for pkt in out.packets {
                                let _ = p.tx.send(pkt);
                            }
                        }
                    }
                }
                if enchanted {
                    sim.award_player_advancements(handle, |adv| {
                        adv.check_enchanted_item().into_iter().collect()
                    });
                }
            }
            PlayExtraServerbound::RenameItem { name } => {
                if let Some(p) = sim.players.get_mut(handle) {
                    if let Some(OpenMenu::Workstation(ref mut ws)) = p.open_menu {
                        p.inventory.next_state_id();
                        let packets = ws.handle_rename_item(&p.inventory, name);
                        for pkt in packets {
                            let _ = p.tx.send(pkt);
                        }
                    }
                }
            }
            PlayExtraServerbound::SelectTrade { item } => {
                if let Some(p) = sim.players.get_mut(handle) {
                    if let Some(OpenMenu::Workstation(ref mut ws)) = p.open_menu {
                        let packets = ws.handle_select_trade(&mut p.inventory, item);
                        for pkt in packets {
                            let _ = p.tx.send(pkt);
                        }
                    }
                }
            }
            PlayExtraServerbound::MoveVehicle {
                x,
                y,
                z,
                yaw,
                pitch,
                on_ground,
            } => {
                let rider_eid = sim.players.get(handle).map(|p| p.entity_id);
                if let Some(reid) = rider_eid {
                    let new_pos = Vec3::new(x, y, z);
                    let handles: Vec<Handle<WorldEntity>> =
                        sim.entities.iter().map(|(h, _)| h).collect();
                    let mut buf: Vec<WorldEntity> = handles
                        .iter()
                        .filter_map(|&h| sim.entities.get(h).cloned())
                        .collect();
                    if let Some(vid) =
                        sim.live_entities
                            .handle_move_vehicle(reid, new_pos, yaw, pitch, &mut buf)
                    {
                        for (h, ent) in handles.into_iter().zip(buf.into_iter()) {
                            if let Some(slot) = sim.entities.get_mut(h) {
                                *slot = ent;
                            }
                        }
                        if let Some(p) = sim.players.get_mut(handle) {
                            p.pos = new_pos;
                            p.yaw = yaw;
                            p.pitch = pitch;
                            stream_chunks_for_player(p, &mut sim.dim_tickets);
                        }
                        let pdim = sim
                            .players
                            .get(handle)
                            .map(|p| p.dimension)
                            .unwrap_or(DimensionId::Overworld);
                        let vp =
                            encode_play_entity_position_sync(vid, new_pos, yaw, pitch, on_ground);
                        for (_, other) in sim.players.iter() {
                            if other.dimension == pdim {
                                let _ = other.tx.send(vp.clone());
                            }
                        }
                    }
                }
            }
            PlayExtraServerbound::PlayerInput { flags } => {
                let mut dismount_pkt = None;
                let mut flags_sync = None;
                let mut pdim = DimensionId::Overworld;
                let new_sneak = (flags & player_input_flags::SHIFT) != 0;
                let new_sprint = (flags & player_input_flags::SPRINT) != 0;
                if let Some(p) = sim.players.get_mut(handle) {
                    pdim = p.dimension;
                    let changed = p.is_sneaking != new_sneak || p.is_sprinting != new_sprint;
                    p.is_sneaking = new_sneak;
                    p.is_sprinting = new_sprint;
                    if changed {
                        let byte0 = SimState::player_flags_byte(p);
                        flags_sync = Some(encode_play_set_entity_data(
                            p.entity_id,
                            &[EntityDataValue::Byte(0, byte0)],
                        ));
                    }
                    if new_sneak {
                        if let Some((vid, remaining)) = sim.live_entities.dismount_rider(p.entity_id) {
                            dismount_pkt = Some(encode_play_set_passengers(vid, &remaining));
                        }
                    }
                }
                for (_, other) in sim.players.iter() {
                    if other.dimension != pdim {
                        continue;
                    }
                    if let Some(ref pkt) = dismount_pkt {
                        let _ = other.tx.send(pkt.clone());
                    }
                    if let Some(ref fpkt) = flags_sync {
                        let _ = other.tx.send(fpkt.clone());
                    }
                }
            }
            PlayExtraServerbound::PlayerCommand { action_id, .. } => {
                if action_id == player_command_action::STOP_SLEEPING {
                    if let Some((eid, pdim)) = sim.players.get(handle).map(|p| (p.entity_id, p.dimension)) {
                        if sim.sleep_manager.wake_player(eid) {
                            let pkt = encode_play_animate(eid, animate_action::WAKE_UP);
                            for (_, other) in sim.players.iter() {
                                if other.dimension == pdim {
                                    let _ = other.tx.send(pkt.clone());
                                }
                            }
                        }
                    }
                } else if matches!(
                    action_id,
                    player_command_action::START_SPRINTING
                        | player_command_action::STOP_SPRINTING
                        | player_command_action::START_FALL_FLYING
                ) {
                    let mut flags_sync = None;
                    let mut pdim = DimensionId::Overworld;
                    if let Some(p) = sim.players.get_mut(handle) {
                        pdim = p.dimension;
                        let mut changed = false;
                        if action_id == player_command_action::START_SPRINTING {
                            if !p.is_sprinting {
                                p.is_sprinting = true;
                                changed = true;
                            }
                        } else if action_id == player_command_action::STOP_SPRINTING {
                            if p.is_sprinting {
                                p.is_sprinting = false;
                                changed = true;
                            }
                        } else {
                            let wearing_elytra = !p.inventory.slots[6].is_empty()
                                && item_by_id(p.inventory.slots[6].item_id)
                                    .map(|i| i.name == "minecraft:elytra")
                                    .unwrap_or(false);
                            if !p.dead && !p.on_ground && wearing_elytra {
                                p.is_fall_flying = !p.is_fall_flying;
                                changed = true;
                            }
                        }
                        if changed {
                            let byte0 = SimState::player_flags_byte(p);
                            flags_sync = Some(encode_play_set_entity_data(
                                p.entity_id,
                                &[EntityDataValue::Byte(0, byte0)],
                            ));
                        }
                    }
                    if let Some(pkt) = flags_sync {
                        for (_, other) in sim.players.iter() {
                            if other.dimension == pdim {
                                let _ = other.tx.send(pkt.clone());
                            }
                        }
                    }
                }
            }
            PlayExtraServerbound::PlayerAbilities { flags } => {
                if let Some(p) = sim.players.get_mut(handle) {
                    let can_fly = p.gamemode == 1 || p.gamemode == 3;
                    p.is_flying = can_fly && (flags & 0x02) != 0;
                    if p.is_flying {
                        p.fall_distance = 0.0;
                    }
                }
            }
        },

        TickEvent::Extra2Packet { handle, packet } => match packet {
            PlayExtra2Serverbound::SetBeacon { primary, secondary } => {
                let mut beacon_update: Option<(BlockPos, ItemStack, i32)> = None;
                if let Some(p) = sim.players.get_mut(handle) {
                    if let Some(OpenMenu::Beacon {
                        container_id,
                        pos,
                        ref mut payment,
                    }) = p.open_menu
                    {
                        if p.gamemode == 1 || !payment.is_empty() {
                            let pay = if p.gamemode == 1 {
                                ItemStack::EMPTY
                            } else {
                                std::mem::take(payment)
                            };
                            beacon_update = Some((pos, pay, container_id));
                        }
                    }
                }
                if let Some((bpos, _pay, cid)) = beacon_update {
                    let bdim = sim
                        .players
                        .get(handle)
                        .map(|p| p.dimension)
                        .unwrap_or(DimensionId::Overworld);
                    let p_name = primary.and_then(SimState::mob_effect_name_by_proto_id);
                    let s_name = secondary.and_then(SimState::mob_effect_name_by_proto_id);
                    let max_y = 319;
                    let lvl = {
                        let mut dw = sim.world.as_dim_world(bdim);
                        let l = mc_world::compute_beacon_level(&mut dw, bpos);
                        if l > 0 && mc_world::beacon_has_clear_sky(&mut dw, bpos, max_y) {
                            l
                        } else {
                            0
                        }
                    };
                    if let Some(be) = sim.world.get_block_entity_mut_in(bdim, bpos) {
                        if let BlockEntityKind::Beacon { ref mut state } = be.kind {
                            state.levels = lvl;
                            let _ = state.set_effects(p_name, s_name);
                        }
                    }
                    if let Some(p) = sim.players.get_mut(handle) {
                        p.open_menu = None;
                        let _ = p.tx.send(encode_play_container_close(cid));
                    }
                }
            }
            PlayExtra2Serverbound::EditBook { slot, pages, title } => {
                let inv_idx = if slot == 40 {
                    Some(PlayerInventory::OFFHAND_SLOT)
                } else if (0..9).contains(&slot) {
                    Some(36 + slot as usize)
                } else {
                    None
                };
                if let (Some(idx), Some(p)) = (inv_idx, sim.players.get_mut(handle)) {
                    let cur = &mut p.inventory.slots[idx];
                    let is_book = !cur.is_empty()
                        && item_by_id(cur.item_id)
                            .map(|i| i.name == "minecraft:writable_book")
                            .unwrap_or(false);
                    if is_book {
                        if let Some(book_title) = title {
                            if let Some(written_info) = mc_data::items::item_by_name("minecraft:written_book") {
                                cur.item_id = written_info.id;
                            }
                            let mut w = PacketWriter::with_capacity(64);
                            w.write_string(&book_title.chars().take(32).collect::<String>());
                            w.write_bool(false); // filtered title optional
                            w.write_string(&p.profile.name);
                            w.write_varint(0); // generation = original
                            w.write_varint(pages.len().min(100) as i32);
                            for page in pages.iter().take(100) {
                                if w.write_nbt_network(&text_component(page)).is_err() {
                                    w.write_u8(8);
                                    w.write_u16(0);
                                }
                                w.write_bool(false); // filtered optional
                            }
                            w.write_bool(true); // resolved
                            cur.added_components.retain(|(id, _)| *id != 56 && *id != 57);
                            cur.added_components.push((57, w.into_bytes()));
                        } else {
                            let mut w = PacketWriter::with_capacity(64);
                            w.write_varint(pages.len().min(100) as i32);
                            for page in pages.iter().take(100) {
                                w.write_string(&page.chars().take(1024).collect::<String>());
                                w.write_bool(false); // filtered optional
                            }
                            cur.added_components.retain(|(id, _)| *id != 56);
                            cur.added_components.push((56, w.into_bytes()));
                        }
                        let updated = cur.clone();
                        let sid = p.inventory.next_state_id();
                        let _ = p.tx.send(encode_play_container_set_slot(
                            0,
                            sid,
                            idx as i16,
                            &updated,
                        ));
                    }
                }
            }
            PlayExtra2Serverbound::SeenAdvancements { action, tab } => {
                if let (mc_proto::SeenAdvancementsAction::OpenedTab, Some(t), Some(p)) =
                    (action, tab, sim.players.get(handle))
                {
                    let _ = p.tx.send(encode_play_select_advancements_tab(Some(&t)));
                }
            }
            _ => {}
        },

        TickEvent::Extra3Packet { handle, packet } => match packet {
            PlayExtra3Serverbound::CommandSuggestion { id, command } => {
                let trimmed = command.trim_start_matches('/');
                let prefix = trimmed.split_whitespace().next().unwrap_or("");
                let candidates = [
                    "gamemode", "tp", "setblock", "give", "time", "save-all", "list", "help",
                    "stop", "seed", "biome", "summon", "kill", "dimension", "op", "deop", "ban",
                    "pardon", "kick", "whitelist", "place", "weather", "xp", "effect", "fill",
                    "clone", "gamerule", "scoreboard", "team", "bossbar", "title", "clear",
                    "spawnpoint", "setworldspawn", "difficulty", "enchant", "advancement",
                    "worldborder",
                ];
                let mut suggestions: Vec<CommandSuggestionEntry<'_>> = candidates
                    .iter()
                    .filter(|c| c.starts_with(prefix))
                    .map(|c| CommandSuggestionEntry {
                        text: c,
                        tooltip: None,
                    })
                    .collect();
                let player_names: Vec<String> = sim
                    .players
                    .iter()
                    .map(|(_, p)| p.profile.name.clone())
                    .collect();
                if trimmed.contains(' ') {
                    let last = trimmed.split_whitespace().last().unwrap_or("");
                    for name in &player_names {
                        if name.starts_with(last) {
                            suggestions.push(CommandSuggestionEntry {
                                text: name,
                                tooltip: None,
                            });
                        }
                    }
                }
                if let Some(p) = sim.players.get(handle) {
                    if let Ok(pkt) =
                        encode_play_command_suggestions(id, 0, command.len() as i32, &suggestions)
                    {
                        let _ = p.tx.send(pkt);
                    }
                }
            }
            PlayExtra3Serverbound::PickItemFromBlock { pos, .. } => {
                let pdim = sim
                    .players
                    .get(handle)
                    .map(|p| p.dimension)
                    .unwrap_or(DimensionId::Overworld);
                let item_id = sim.world.get_block_in(pdim, pos).props().item_id;
                if item_id > 0 {
                    if let Some(p) = sim.players.get_mut(handle) {
                        if p.gamemode == 1 {
                            let hotbar = p.inventory.held_slot_index();
                            p.inventory.slots[hotbar] = ItemStack::new(item_id, 1);
                            let sid = p.inventory.next_state_id();
                            let _ = p.tx.send(encode_play_container_set_slot(
                                0,
                                sid,
                                hotbar as i16,
                                &p.inventory.slots[hotbar],
                            ));
                        }
                    }
                }
            }
            PlayExtra3Serverbound::PickItemFromEntity { entity_id, .. } => {
                let pdim = sim
                    .players
                    .get(handle)
                    .map(|p| p.dimension)
                    .unwrap_or(DimensionId::Overworld);
                let egg_name = sim.entities.iter().find_map(|(_, e)| {
                    if e.entity_id == entity_id && sim.entity_dim(e.entity_id) == pdim {
                        if let EntityKind::Mob { ref type_name, .. } = e.kind {
                            let short = type_name.strip_prefix("minecraft:").unwrap_or(type_name);
                            Some(format!("minecraft:{short}_spawn_egg"))
                        } else {
                            None
                        }
                    } else {
                        None
                    }
                });
                if let Some(item) = egg_name.and_then(|n| ItemStack::from_name(&n, 1)) {
                    if let Some(p) = sim.players.get_mut(handle) {
                        if p.gamemode == 1 {
                            let hotbar = p.inventory.held_slot_index();
                            p.inventory.slots[hotbar] = item;
                            let sid = p.inventory.next_state_id();
                            let _ = p.tx.send(encode_play_container_set_slot(
                                0,
                                sid,
                                hotbar as i16,
                                &p.inventory.slots[hotbar],
                            ));
                        }
                    }
                }
            }
            PlayExtra3Serverbound::SetCommandBlock {
                pos,
                command,
                mode,
                track_output,
                conditional,
                automatic,
            } => {
                let player_info = sim
                    .players
                    .get(handle)
                    .filter(|p| p.gamemode == 1 || sim.admin.is_op(&p.profile.name))
                    .map(|p| p.dimension);
                if let Some(pdim) = player_info {
                    if let Some(be) = sim.world.ensure_block_entity_in(pdim, pos) {
                        let mut c = NbtCompound::new();
                        c.insert("Command", NbtTag::String(command));
                        c.insert("Mode", NbtTag::Int(mode as i32));
                        c.insert("TrackOutput", NbtTag::Byte(i8::from(track_output)));
                        c.insert("conditional", NbtTag::Byte(i8::from(conditional)));
                        c.insert("auto", NbtTag::Byte(i8::from(automatic)));
                        be.kind = BlockEntityKind::Raw {
                            id: "minecraft:command_block".into(),
                            nbt: c,
                        };
                    }
                }
            }
            PlayExtra3Serverbound::ChangeDifficulty { difficulty } => {
                sim.world.difficulty = difficulty as i32;
                let pkt = encode_play_change_difficulty(difficulty, false);
                for (_, p) in sim.players.iter() {
                    let _ = p.tx.send(pkt.clone());
                }
            }
            PlayExtra3Serverbound::RecipeBookChangeSettings {
                book_type,
                is_open,
                is_filtering,
            } => {
                if let Some(p) = sim.players.get_mut(handle) {
                    let s = match book_type {
                        0 => &mut p.recipe_book_settings.crafting,
                        1 => &mut p.recipe_book_settings.furnace,
                        2 => &mut p.recipe_book_settings.blast_furnace,
                        3 => &mut p.recipe_book_settings.smoker,
                        _ => &mut p.recipe_book_settings.crafting,
                    };
                    s.open = is_open;
                    s.filtering = is_filtering;
                }
            }
            PlayExtra3Serverbound::RecipeBookSeenRecipe { recipe_id } => {
                if let Some(p) = sim.players.get_mut(handle) {
                    p.seen_recipes.insert(recipe_id);
                }
            }
            PlayExtra3Serverbound::PlaceRecipe {
                container_id,
                recipe_id,
                use_max_items,
            } => {
                sim.handle_place_recipe(handle, container_id, recipe_id, use_max_items);
            }
            _ => {}
        },

        TickEvent::Extra4Packet { handle, packet } => match packet {
            PlayExtra4Serverbound::ChangeGameMode { gamemode } => {
                sim.set_player_gamemode(handle, gamemode, false);
            }
            PlayExtra4Serverbound::SetGameRule { entries } => {
                let mut applied: Vec<(String, String)> = Vec::new();
                for (key, val) in entries {
                    if sim.world.gamerules.set_from_str(&key, &val).is_ok() {
                        if let Some(canon) = crate::gamerules::GameRuleStore::canonical_name(&key) {
                            if let Some(canon_val) = sim.world.gamerules.get_str(canon) {
                                applied.push((format!("minecraft:{canon}"), canon_val));
                            }
                        }
                    }
                }
                if !applied.is_empty() {
                    let refs: Vec<(&str, &str)> =
                        applied.iter().map(|(k, v)| (k.as_str(), v.as_str())).collect();
                    let pkt = encode_play_game_rule_values(&refs);
                    for (_, p) in sim.players.iter() {
                        let _ = p.tx.send(pkt.clone());
                    }
                }
            }
            PlayExtra4Serverbound::ClientInformation { view_distance, .. } => {
                if let Some(p) = sim.players.get_mut(handle) {
                    p.view_distance = (view_distance as i32)
                        .min(ctx.config.view_distance)
                        .clamp(1, 16);
                    stream_chunks_for_player_ex(p, &mut sim.dim_tickets, true);
                }
            }
            PlayExtra4Serverbound::PlayerLoaded => {}
            PlayExtra4Serverbound::PingRequest { time } => {
                if let Some(p) = sim.players.get(handle) {
                    let _ = p.tx.send(encode_play_pong_response(time));
                }
            }
            PlayExtra4Serverbound::ContainerSlotStateChanged {
                slot_id,
                container_id,
                new_state,
            } => {
                if let Some(p) = sim.players.get_mut(handle) {
                    if let Some(OpenMenu::Workstation(ref mut ws)) = p.open_menu {
                        if ws.container_id() == container_id {
                            let packets = ws.handle_slot_state_changed(&p.inventory, slot_id, new_state);
                            for pkt in packets {
                                let _ = p.tx.send(pkt);
                            }
                        }
                    }
                }
            }
            PlayExtra4Serverbound::BundleItemSelected {
                slot_id,
                selected_item_index,
            } => {
                if let Some(p) = sim.players.get_mut(handle) {
                    if selected_item_index < 0 {
                        p.bundle_selections.remove(&slot_id);
                    } else {
                        p.bundle_selections.insert(slot_id, selected_item_index);
                    }
                }
            }
            PlayExtra4Serverbound::BlockEntityTagQuery { transaction_id, pos } => {
                let pdim = sim
                    .players
                    .get(handle)
                    .map(|p| p.dimension)
                    .unwrap_or(DimensionId::Overworld);
                let tag = sim.world.get_block_entity_in(pdim, pos).map(|be| {
                    let mut c = match &be.kind {
                        BlockEntityKind::Raw { id, nbt } => {
                            let mut clone = nbt.clone();
                            clone.insert("id", NbtTag::String(id.clone()));
                            clone
                        }
                        other => {
                            let id_str = match other {
                                BlockEntityKind::Chest { .. } => "minecraft:chest",
                                BlockEntityKind::Barrel { .. } => "minecraft:barrel",
                                BlockEntityKind::Furnace { cook_kind, .. } => match *cook_kind {
                                    1 => "minecraft:blast_furnace",
                                    2 => "minecraft:smoker",
                                    _ => "minecraft:furnace",
                                },
                                BlockEntityKind::Hopper { .. } => "minecraft:hopper",
                                BlockEntityKind::BrewingStand { .. } => "minecraft:brewing_stand",
                                BlockEntityKind::Dispenser { is_dropper: true, .. } => {
                                    "minecraft:dropper"
                                }
                                BlockEntityKind::Dispenser { .. } => "minecraft:dispenser",
                                BlockEntityKind::ShulkerBox { .. } => "minecraft:shulker_box",
                                BlockEntityKind::Beacon { .. } => "minecraft:beacon",
                                BlockEntityKind::Jukebox { .. } => "minecraft:jukebox",
                                BlockEntityKind::Sign { .. } => "minecraft:sign",
                                BlockEntityKind::Raw { .. } => unreachable!(),
                            };
                            let mut c = NbtCompound::new();
                            c.insert("id", NbtTag::String(id_str.into()));
                            c
                        }
                    };
                    c.insert("x", NbtTag::Int(pos.x));
                    c.insert("y", NbtTag::Int(pos.y));
                    c.insert("z", NbtTag::Int(pos.z));
                    c
                });
                if let Some(p) = sim.players.get(handle) {
                    if let Ok(pkt) = encode_play_tag_query(transaction_id, tag.as_ref()) {
                        let _ = p.tx.send(pkt);
                    }
                }
            }
            PlayExtra4Serverbound::EntityTagQuery {
                transaction_id,
                entity_id,
            } => {
                let tag = sim
                    .players
                    .iter()
                    .find_map(|(_, pl)| {
                        if pl.entity_id == entity_id {
                            let mut c = NbtCompound::new();
                            c.insert("id", NbtTag::String("minecraft:player".into()));
                            c.insert(
                                "Pos",
                                NbtTag::List(vec![
                                    NbtTag::Double(pl.pos.x),
                                    NbtTag::Double(pl.pos.y),
                                    NbtTag::Double(pl.pos.z),
                                ]),
                            );
                            Some(c)
                        } else {
                            None
                        }
                    })
                    .or_else(|| {
                        sim.entities.iter().find_map(|(_, ent)| {
                            if ent.entity_id == entity_id {
                                let mut c = NbtCompound::new();
                                let eid_name = match &ent.kind {
                                    EntityKind::Mob { type_name, .. } => type_name.as_str(),
                                    EntityKind::Item { .. } => "minecraft:item",
                                    EntityKind::FallingBlock { .. } => "minecraft:falling_block",
                                    EntityKind::Projectile { kind_name, .. } => kind_name.as_str(),
                                };
                                c.insert("id", NbtTag::String(eid_name.to_string()));
                                c.insert(
                                    "Pos",
                                    NbtTag::List(vec![
                                        NbtTag::Double(ent.pos.x),
                                        NbtTag::Double(ent.pos.y),
                                        NbtTag::Double(ent.pos.z),
                                    ]),
                                );
                                Some(c)
                            } else {
                                None
                            }
                        })
                    });
                if let Some(p) = sim.players.get(handle) {
                    if let Ok(pkt) = encode_play_tag_query(transaction_id, tag.as_ref()) {
                        let _ = p.tx.send(pkt);
                    }
                }
            }
            PlayExtra4Serverbound::TeleportToEntity { uuid } => {
                let dest = sim
                    .players
                    .iter()
                    .find_map(|(_, pl)| {
                        if pl.profile.uuid == uuid {
                            Some((pl.dimension, pl.pos))
                        } else {
                            None
                        }
                    })
                    .or_else(|| {
                        sim.entities.iter().find_map(|(_, ent)| {
                            if ent.uuid == uuid {
                                Some((sim.entity_dim(ent.entity_id), ent.pos))
                            } else {
                                None
                            }
                        })
                    });
                if let Some((target_dim, target_pos)) = dest {
                    sim.spectate_teleport(handle, target_dim, target_pos);
                }
            }
            PlayExtra4Serverbound::SetJigsawBlock {
                pos,
                name,
                target,
                pool,
                final_state,
                joint,
                selection_priority,
                placement_priority,
            } => {
                let pdim = sim
                    .players
                    .get(handle)
                    .map(|p| p.dimension)
                    .unwrap_or(DimensionId::Overworld);
                if let Some(be) = sim.world.ensure_block_entity_in(pdim, pos) {
                    let mut c = NbtCompound::new();
                    c.insert("name", NbtTag::String(name));
                    c.insert("target", NbtTag::String(target));
                    c.insert("pool", NbtTag::String(pool));
                    c.insert("final_state", NbtTag::String(final_state));
                    c.insert("joint", NbtTag::String(joint));
                    c.insert("selection_priority", NbtTag::Int(selection_priority));
                    c.insert("placement_priority", NbtTag::Int(placement_priority));
                    be.kind = BlockEntityKind::Raw {
                        id: "minecraft:jigsaw".into(),
                        nbt: c,
                    };
                }
            }
        },

        TickEvent::Extra5Packet { handle, packet } => match packet {
            PlayExtra5Serverbound::Pong { .. }
            | PlayExtra5Serverbound::ResourcePack { .. }
            | PlayExtra5Serverbound::CookieResponse { .. }
            | PlayExtra5Serverbound::ConfigurationAcknowledged => {}
            PlayExtra5Serverbound::SpectatorAction { entity_id } => {
                if let Some(teid) = entity_id {
                    let dest = sim
                        .players
                        .iter()
                        .find_map(|(_, pl)| {
                            if pl.entity_id == teid {
                                Some((pl.dimension, pl.pos))
                            } else {
                                None
                            }
                        })
                        .or_else(|| {
                            sim.entities.iter().find_map(|(_, ent)| {
                                if ent.entity_id == teid {
                                    Some((sim.entity_dim(ent.entity_id), ent.pos))
                                } else {
                                    None
                                }
                            })
                        });
                    if let Some((target_dim, target_pos)) = dest {
                        sim.spectate_teleport(handle, target_dim, target_pos);
                    }
                }
            }
            PlayExtra5Serverbound::SetCommandMinecart {
                entity_id,
                command,
                track_output,
            } => {
                let allowed = sim
                    .players
                    .get(handle)
                    .map(|p| p.gamemode == 1 || sim.admin.is_op(&p.profile.name))
                    .unwrap_or(false);
                if allowed && sim.entities.iter().any(|(_, e)| e.entity_id == entity_id) {
                    sim.command_minecarts
                        .insert(entity_id, (command.clone(), track_output));
                    if let Some(p) = sim.players.get(handle) {
                        if let Ok(pkt) = encode_play_system_chat(
                            &format!("Command set: {command}"),
                            false,
                        ) {
                            let _ = p.tx.send(pkt);
                        }
                    }
                }
            }
            PlayExtra5Serverbound::SetStructureBlock {
                pos,
                name,
                offset_x,
                offset_y,
                offset_z,
                size_x,
                size_y,
                size_z,
                mirror,
                rotation,
                mode,
                seed,
                integrity,
                flags,
                ..
            } => {
                let pdim = sim
                    .players
                    .get(handle)
                    .map(|p| p.dimension)
                    .unwrap_or(DimensionId::Overworld);
                if let Some(be) = sim.world.ensure_block_entity_in(pdim, pos) {
                    let mut c = NbtCompound::new();
                    c.insert("name", NbtTag::String(name));
                    c.insert("posX", NbtTag::Int(offset_x as i32));
                    c.insert("posY", NbtTag::Int(offset_y as i32));
                    c.insert("posZ", NbtTag::Int(offset_z as i32));
                    c.insert("sizeX", NbtTag::Int(size_x as i32));
                    c.insert("sizeY", NbtTag::Int(size_y as i32));
                    c.insert("sizeZ", NbtTag::Int(size_z as i32));
                    c.insert("mirror", NbtTag::Int(mirror));
                    c.insert("rotation", NbtTag::Int(rotation));
                    c.insert("mode", NbtTag::Int(mode));
                    c.insert("seed", NbtTag::Long(seed));
                    c.insert("integrity", NbtTag::Float(integrity));
                    c.insert("flags", NbtTag::Byte(flags as i8));
                    be.kind = BlockEntityKind::Raw {
                        id: "minecraft:structure_block".into(),
                        nbt: c,
                    };
                }
            }
        },

        TickEvent::Extra6Packet { handle, packet } => match packet {
            PlayExtra6Serverbound::CustomPayload { .. }
            | PlayExtra6Serverbound::CustomClickAction { .. }
            | PlayExtra6Serverbound::DebugSubscriptionRequest { .. }
            | PlayExtra6Serverbound::ChatSessionUpdate { .. } => {}
            PlayExtra6Serverbound::TestInstanceBlockAction {
                pos,
                action,
                test,
                size_x,
                size_y,
                size_z,
                rotation,
                ignore_entities,
                status,
                error_message,
            } => {
                let allowed = sim
                    .players
                    .get(handle)
                    .map(|p| p.gamemode == 1 || sim.admin.is_op(&p.profile.name))
                    .unwrap_or(false);
                if allowed {
                    let pdim = sim
                        .players
                        .get(handle)
                        .map(|p| p.dimension)
                        .unwrap_or(DimensionId::Overworld);
                    if let Some(be) = sim.world.ensure_block_entity_in(pdim, pos) {
                        let mut c = NbtCompound::new();
                        if let Some(t) = test {
                            c.insert("test", NbtTag::String(t));
                        }
                        c.insert("action", NbtTag::Int(action));
                        c.insert("sizeX", NbtTag::Int(size_x));
                        c.insert("sizeY", NbtTag::Int(size_y));
                        c.insert("sizeZ", NbtTag::Int(size_z));
                        c.insert("rotation", NbtTag::Int(rotation));
                        c.insert("ignore_entities", NbtTag::Byte(if ignore_entities { 1 } else { 0 }));
                        c.insert("status", NbtTag::Int(status));
                        if let Some(err) = error_message {
                            c.insert("error_message", err);
                        }
                        be.kind = BlockEntityKind::Raw {
                            id: "minecraft:test_instance_block".into(),
                            nbt: c,
                        };
                    }
                }
            }
            PlayExtra6Serverbound::SetTestBlock { pos, mode, message } => {
                let allowed = sim
                    .players
                    .get(handle)
                    .map(|p| p.gamemode == 1 || sim.admin.is_op(&p.profile.name))
                    .unwrap_or(false);
                if allowed {
                    let pdim = sim
                    .players
                    .get(handle)
                    .map(|p| p.dimension)
                    .unwrap_or(DimensionId::Overworld);
                if let Some(be) = sim.world.ensure_block_entity_in(pdim, pos) {
                        let mut c = NbtCompound::new();
                        c.insert("mode", NbtTag::Int(mode));
                        c.insert("message", NbtTag::String(message));
                        be.kind = BlockEntityKind::Raw {
                            id: "minecraft:test_block".into(),
                            nbt: c,
                        };
                    }
                }
            }
        },

        TickEvent::Disconnect { handle } => {
            if let Some(removed) = sim.players.remove(handle) {
                sim.fishing.cancel(removed.entity_id);
                for &cp in &removed.loaded_chunks {
                    sim.tickets_mut(removed.dimension).remove_player_ticket(cp);
                }
                sim.sleep_manager.wake_player(removed.entity_id);
                if let Some((vid, remaining)) = sim.live_entities.dismount_rider(removed.entity_id) {
                    let ppkt = encode_play_set_passengers(vid, &remaining);
                    for (_, other) in sim.players.iter() {
                        let _ = other.tx.send(ppkt.clone());
                    }
                }
                if let Err(e) = save_player_data(
                    sim.world.world_dir(),
                    removed.profile.uuid,
                    &removed.to_saved_data(),
                ) {
                    warn!("Failed saving playerdata for {}: {e}", removed.profile.name);
                }
                let _ = removed.advancements.save(sim.world.world_dir());
                ctx.online_count
                    .store(sim.players.len() as i32, Ordering::Relaxed);
                let rm_ent = encode_play_remove_entities(&[removed.entity_id]);
                let rm_info = encode_play_player_info_remove(&[removed.profile.uuid]);
                let left_msg = encode_play_system_chat(
                    &format!("{} left the game", removed.profile.name),
                    false,
                )
                .unwrap_or_default();
                for (_, other) in sim.players.iter() {
                    let _ = other.tx.send(rm_ent.clone());
                    let _ = other.tx.send(rm_info.clone());
                    let _ = other.tx.send(left_msg.clone());
                }
                info!("Player {} disconnected", removed.profile.name);
            }
        }

        TickEvent::ChunkReady { dim, pos, chunk } => {
            sim.in_flight_chunks.remove(&(dim, pos));
            sim.world.insert_chunk_if_absent_in(dim, pos, chunk);
        }
    }
    false
}

async fn handle_connection(
    stream: TcpStream,
    peer: SocketAddr,
    ctx: Arc<SharedContext>,
) -> Result<()> {
    let mut conn = FramedConnection::new(stream);

    // 1. Handshake
    let raw_hs = match conn.read_raw_packet().await {
        Ok(b) => b,
        Err(mc_proto::ProtoError::Eof) => return Ok(()),
        Err(e) => return Err(e).context("reading handshake packet"),
    };
    let hs = HandshakeIntention::decode(&raw_hs).context("decoding handshake intention")?;

    match hs.intent {
        ClientIntent::Status => {
            handle_status(&mut conn, &ctx).await?;
            return Ok(());
        }
        ClientIntent::Login | ClientIntent::Transfer => {
            if hs.protocol_version != PROTOCOL_VERSION {
                let msg = serde_json::json!({
                    "text": format!("Incompatible client! Expected Minecraft {VERSION_NAME} (protocol {PROTOCOL_VERSION}), got {}", hs.protocol_version)
                })
                .to_string();
                conn.write_raw_packet(&encode_login_disconnect(&msg)).await?;
                return Ok(());
            }
        }
    }

    // 2. Login
    let raw_hello = conn.read_raw_packet().await.context("login: reading Hello")?;
    let LoginServerbound::Hello {
        name,
        profile_id: _,
    } = LoginServerbound::decode(&raw_hello).context("login: decoding Hello")?
    else {
        return Ok(());
    };

    let profile = if ctx.config.online_mode {
        let mut challenge = [0u8; 4];
        rand::thread_rng().fill_bytes(&mut challenge);
        conn.write_raw_packet(&encode_login_hello(
            "",
            ctx.keypair.public_key_der(),
            &challenge,
            true,
        ))
        .await?;

        let raw_key = conn.read_raw_packet().await.context("login: reading Key")?;
        let LoginServerbound::Key {
            encrypted_secret,
            encrypted_challenge,
        } = LoginServerbound::decode(&raw_key).context("login: decoding Key")?
        else {
            return Ok(());
        };
        let dec_challenge = ctx.keypair.decrypt_pkcs1v15(&encrypted_challenge)?;
        if dec_challenge != challenge {
            conn.write_raw_packet(&encode_login_disconnect(
                r#"{"text":"Invalid encryption challenge"}"#,
            ))
            .await?;
            return Ok(());
        }
        let secret_vec = ctx.keypair.decrypt_pkcs1v15(&encrypted_secret)?;
        let secret: [u8; 16] = secret_vec
            .try_into()
            .map_err(|_| anyhow::anyhow!("Invalid AES secret length"))?;
        conn.enable_encryption(secret);

        verify_mojang_session(&name, "", &secret, ctx.keypair.public_key_der()).await?
    } else {
        GameProfile {
            uuid: offline_player_uuid(&name),
            name,
            properties: vec![],
        }
    };

    // Enforce banned-players.json & whitelist.json during Login!
    let (chk_tx, chk_rx) = oneshot::channel();
    let _ = ctx.tick_tx.send(TickEvent::CheckLogin {
        name: profile.name.clone(),
        reply: chk_tx,
    });
    if let Ok(Some(deny_reason)) = chk_rx.await {
        let json = serde_json::json!({ "text": deny_reason }).to_string();
        conn.write_raw_packet(&encode_login_disconnect(&json))
            .await?;
        return Ok(());
    }

    if ctx.config.compression_threshold >= 0 {
        let thr = ctx.config.compression_threshold;
        conn.write_raw_packet(&encode_login_compression(thr)).await?;
        conn.set_compression_threshold(Some(thr as usize));
    }

    let session_id = Uuid::new_v4();
    conn.write_raw_packet(&encode_login_finished(&profile, session_id))
        .await?;

    let raw_ack = loop {
        let pkt = conn
            .read_raw_packet()
            .await
            .with_context(|| format!("login ({}): reading LoginAcknowledged", profile.name))?;
        match LoginServerbound::decode(&pkt) {
            Ok(LoginServerbound::LoginAcknowledged) => break pkt,
            Ok(_) => return Ok(()),
            Err(_) => {
                let mut r = mc_proto::PacketReader::new(&pkt);
                if let Ok(pid) = r.read_varint() {
                    let body = &pkt[pkt.len() - r.remaining()..];
                    if matches!(
                        decode_login_extra_serverbound(pid, body),
                        Ok(Some(
                            LoginExtraServerbound::CookieResponse(_)
                                | LoginExtraServerbound::CustomQueryAnswer { .. }
                        ))
                    ) {
                        continue;
                    }
                }
                anyhow::bail!("login ({}): unexpected packet during Login", profile.name);
            }
        }
    };
    let _ = raw_ack;

    // 3. Configuration Phase
    info!("Login succeeded for {} ({peer}), starting Configuration", profile.name);
    conn.write_raw_packet(&encode_config_custom_payload_brand("SiliconMC-Rust"))
        .await?;
    conn.write_raw_packet(&encode_config_update_enabled_features(&["minecraft:vanilla"]))
        .await?;
    let vanilla_pack = KnownPack {
        namespace: "minecraft".into(),
        id: "core".into(),
        version: VERSION_NAME.into(),
    };
    conn.write_raw_packet(&encode_config_select_known_packs(&[vanilla_pack.clone()]))
        .await?;

    let mut client_view_distance = ctx.config.view_distance;
    let mut client_has_vanilla_pack = false;

    loop {
        let raw = conn
            .read_raw_packet()
            .await
            .with_context(|| format!("config ({}): awaiting SelectKnownPacks", profile.name))?;
        match ConfigServerbound::decode(&raw).context("config: decoding packet before KnownPacks")? {
            ConfigServerbound::ClientInformation { view_distance, .. } => {
                client_view_distance = view_distance as i32;
            }
            ConfigServerbound::SelectKnownPacks { packs } => {
                client_has_vanilla_pack = packs.iter().any(|p| *p == vanilla_pack);
                if !client_has_vanilla_pack {
                    warn!(
                        "Client {} did not match vanilla KnownPack {:?}; received {:?}",
                        profile.name, vanilla_pack, packs
                    );
                }
                break;
            }
            ConfigServerbound::KeepAlive { .. }
            | ConfigServerbound::Pong { .. }
            | ConfigServerbound::CustomPayload { .. } => {}
            ConfigServerbound::Other(pid) => {
                let mut r = mc_proto::PacketReader::new(&raw);
                let _ = r.read_varint();
                let body = &raw[raw.len() - r.remaining()..];
                if let Ok(Some(extra)) = decode_config_extra_serverbound(pid, body) {
                    match extra {
                        ConfigExtraServerbound::CookieResponse(_)
                        | ConfigExtraServerbound::ResourcePack { .. }
                        | ConfigExtraServerbound::CustomClickAction { .. }
                        | ConfigExtraServerbound::AcceptCodeOfConduct => {}
                    }
                }
            }
            ConfigServerbound::FinishConfiguration => break,
        }
    }

    for reg in ctx.datapacks.registries.values() {
        let entries: Vec<PackedRegistryEntry> = reg
            .entries
            .iter()
            .map(|e| PackedRegistryEntry {
                id: e.id.clone(),
                data: if client_has_vanilla_pack {
                    None
                } else {
                    e.data.clone()
                },
            })
            .collect();
        let pkt = encode_config_registry_data(&reg.registry_id, &entries)?;
        conn.write_raw_packet(&pkt).await?;
    }

    if let Some(ref tags_payload) = ctx.network_tags_payload {
        conn.write_raw_packet(&encode_config_update_tags_raw(tags_payload))
            .await?;
    }

    conn.write_raw_packet(&encode_config_finish()).await?;

    loop {
        let raw = conn
            .read_raw_packet()
            .await
            .with_context(|| format!("config ({}): awaiting FinishConfiguration", profile.name))?;
        match ConfigServerbound::decode(&raw).context("config: decoding packet before FinishConfiguration")? {
            ConfigServerbound::FinishConfiguration => break,
            ConfigServerbound::ClientInformation { view_distance, .. } => {
                client_view_distance = view_distance as i32;
            }
            ConfigServerbound::Other(pid) => {
                let mut r = mc_proto::PacketReader::new(&raw);
                let _ = r.read_varint();
                let body = &raw[raw.len() - r.remaining()..];
                let _ = decode_config_extra_serverbound(pid, body);
            }
            _ => {}
        }
    }

    // 4. Play Phase — split TCP read/write halves so outbound chunk bursts never cancel `read_raw_packet`
    let (mut reader, mut writer) = conn.into_split();
    let (out_tx, mut out_rx) = mpsc::unbounded_channel::<Vec<u8>>();
    let (join_tx, join_rx) = oneshot::channel();
    ctx.tick_tx.send(TickEvent::Join {
        profile,
        view_distance: client_view_distance,
        tx: out_tx,
        reply: join_tx,
    })?;
    let player_handle = join_rx.await?;

    info!("Entering Play loop for {peer}");

    let writer_task = tokio::spawn(async move {
        let mut batch: Vec<Vec<u8>> = Vec::with_capacity(64);
        while let Some(first) = out_rx.recv().await {
            batch.clear();
            batch.push(first);
            while batch.len() < 64 {
                match out_rx.try_recv() {
                    Ok(pkt) => batch.push(pkt),
                    Err(_) => break,
                }
            }
            if let Err(e) = writer.write_raw_packet_batch(&batch).await {
                return Err::<(), anyhow::Error>(e.into());
            }
        }
        Ok(())
    });

    let res: Result<()> = loop {
        match reader.read_raw_packet().await {
            Ok(raw) => match PlayServerbound::decode(&raw) {
                Ok(PlayServerbound::Other(_)) => {
                    if let Ok(Some(epkt)) = PlayExtraServerbound::decode(&raw) {
                        let _ = ctx.tick_tx.send(TickEvent::ExtraPacket {
                            handle: player_handle,
                            packet: epkt,
                        });
                    } else {
                        let mut r = mc_proto::PacketReader::new(&raw);
                        if let Ok(pid) = r.read_varint() {
                            let body = &raw[raw.len() - r.remaining()..];
                            if let Ok(Some(e2)) = decode_play_extra2_serverbound(pid, body) {
                                let _ = ctx.tick_tx.send(TickEvent::Extra2Packet {
                                    handle: player_handle,
                                    packet: e2,
                                });
                            } else if let Ok(Some(e3)) =
                                decode_play_extra3_serverbound(pid, body)
                            {
                                let _ = ctx.tick_tx.send(TickEvent::Extra3Packet {
                                    handle: player_handle,
                                    packet: e3,
                                });
                            } else if let Ok(Some(e4)) =
                                decode_play_extra4_serverbound(pid, body)
                            {
                                let _ = ctx.tick_tx.send(TickEvent::Extra4Packet {
                                    handle: player_handle,
                                    packet: e4,
                                });
                            } else if let Ok(Some(e5)) =
                                decode_play_extra5_serverbound(pid, body)
                            {
                                let _ = ctx.tick_tx.send(TickEvent::Extra5Packet {
                                    handle: player_handle,
                                    packet: e5,
                                });
                            } else if let Ok(Some(e6)) =
                                decode_play_extra6_serverbound(pid, body)
                            {
                                let _ = ctx.tick_tx.send(TickEvent::Extra6Packet {
                                    handle: player_handle,
                                    packet: e6,
                                });
                            }
                        }
                    }
                }
                Ok(pkt) => {
                    let _ = ctx.tick_tx.send(TickEvent::Packet {
                        handle: player_handle,
                        packet: pkt,
                    });
                }
                Err(e) => warn!("Ignoring malformed play packet from {peer}: {e}"),
            },
            Err(mc_proto::ProtoError::Eof) => {
                info!("Play reader reached EOF for {peer}");
                break Ok(());
            }
            Err(e) => break Err(e.into()),
        }
    };

    writer_task.abort();
    let _ = ctx.tick_tx.send(TickEvent::Disconnect {
        handle: player_handle,
    });
    res
}

async fn handle_status(conn: &mut FramedConnection, ctx: &SharedContext) -> Result<()> {
    for _ in 0..2 {
        let raw = match conn.read_raw_packet().await {
            Ok(b) => b,
            Err(mc_proto::ProtoError::Eof) => return Ok(()),
            Err(e) => return Err(e.into()),
        };
        match StatusServerbound::decode(&raw)? {
            StatusServerbound::StatusRequest => {
                let online = ctx.online_count.load(Ordering::Relaxed);
                let json = serde_json::json!({
                    "version": {
                        "name": VERSION_NAME,
                        "protocol": PROTOCOL_VERSION
                    },
                    "players": {
                        "max": ctx.config.max_players,
                        "online": online,
                        "sample": []
                    },
                    "description": {
                        "text": ctx.config.motd
                    },
                    "enforcesSecureChat": false
                })
                .to_string();
                conn.write_raw_packet(&encode_status_response(&json)).await?;
            }
            StatusServerbound::PingRequest { time } => {
                conn.write_raw_packet(&encode_status_pong(time)).await?;
                return Ok(());
            }
        }
    }
    Ok(())
}
