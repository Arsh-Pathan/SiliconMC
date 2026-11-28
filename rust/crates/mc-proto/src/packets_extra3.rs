//! Third batch of Minecraft 26.3 (Protocol 777) Play-phase packet encoders and decoders.
//!
//! Verified directly against the decompiled Java 26.3 classes in
//! `net.minecraft.network.protocol.game.*` and `net.minecraft.advancements.*`, and
//! round-trip verified byte-for-byte against live Java 26.3 `OracleMain`.
//!
//! Note: `encode_play_set_border_lerp_size` is already defined and exported by `packets_extra2`.

use crate::{InteractionHand, PacketReader, PacketWriter, ProtoError, Difficulty, SoundSource, text_component};
pub use crate::packets_extra::encode_play_initialize_border;
use mc_data::packet_ids;
use mc_math::BlockPos;

// ======================== Clientbound Packets ========================

/// `AdvancementType` ordinals for `ClientboundUpdateAdvancementsPacket`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum AdvancementFrameType {
    Task = 0,
    Challenge = 1,
    Goal = 2,
}

/// Network representation of a visible or root Minecraft 26.3 `DisplayInfo`.
#[derive(Debug, Clone, PartialEq)]
pub struct AdvancementDisplayInfo {
    pub title: String,
    pub description: String,
    /// Protocol ID in `minecraft:item` (`ItemStackTemplate.STREAM_CODEC`, count = 1).
    pub icon_item_id: i32,
    pub frame: AdvancementFrameType,
    pub background: Option<String>,
    pub show_toast: bool,
    pub hidden: bool,
}

/// Network representation of a single `AdvancementHolder` inside `ClientboundUpdateAdvancementsPacket`.
#[derive(Debug, Clone, PartialEq)]
pub struct AdvancementWireEntry {
    pub id: String,
    pub parent: Option<String>,
    pub display: Option<AdvancementDisplayInfo>,
    /// Conjunction (`AND`) of disjunctions (`OR`) of criterion names.
    pub requirements: Vec<Vec<String>>,
    pub sends_telemetry: bool,
    pub x: f32,
    pub y: f32,
}

/// Single command completion suggestion entry (`ClientboundCommandSuggestionsPacket.Entry`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CommandSuggestionEntry<'a> {
    pub text: &'a str,
    pub tooltip: Option<&'a str>,
}

/// `CommandBlockEntity.Mode` enum ordinals (`ServerboundSetCommandBlockPacket`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum CommandBlockMode {
    Sequence = 0,
    Auto = 1,
    Redstone = 2,
}

impl CommandBlockMode {
    pub fn from_id(id: i32) -> Result<Self, ProtoError> {
        match id {
            0 => Ok(Self::Sequence),
            1 => Ok(Self::Auto),
            2 => Ok(Self::Redstone),
            other => Err(ProtoError::InvalidValue(other)),
        }
    }
}

/// `ClientboundPlayerCombatKillPacket` (`minecraft:player_combat_kill`, ID 69).
/// Triggers the vanilla respawn / death screen with `message`.
pub fn encode_play_player_combat_kill(player_id: i32, message: &str) -> Result<Vec<u8>, ProtoError> {
    let mut w = PacketWriter::with_capacity(32 + message.len());
    w.write_varint(packet_ids::play::clientbound::PLAYER_COMBAT_KILL);
    w.write_varint(player_id);
    w.write_nbt_network(&text_component(message))?;
    Ok(w.into_bytes())
}

/// `ClientboundPlayerCombatEnterPacket` (`minecraft:player_combat_enter`, ID 68, 0 bytes).
pub fn encode_play_player_combat_enter() -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(4);
    w.write_varint(packet_ids::play::clientbound::PLAYER_COMBAT_ENTER);
    w.into_bytes()
}

/// `ClientboundPlayerCombatEndPacket` (`minecraft:player_combat_end`, ID 67).
pub fn encode_play_player_combat_end(duration: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(8);
    w.write_varint(packet_ids::play::clientbound::PLAYER_COMBAT_END);
    w.write_varint(duration);
    w.into_bytes()
}

/// `ClientboundTickingStatePacket` (`minecraft:ticking_state`, ID 130).
pub fn encode_play_ticking_state(tick_rate: f32, is_frozen: bool) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(8);
    w.write_varint(packet_ids::play::clientbound::TICKING_STATE);
    w.write_f32(tick_rate);
    w.write_bool(is_frozen);
    w.into_bytes()
}

/// `ClientboundTickingStepPacket` (`minecraft:ticking_step`, ID 131).
pub fn encode_play_ticking_step(tick_steps: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(6);
    w.write_varint(packet_ids::play::clientbound::TICKING_STEP);
    w.write_varint(tick_steps);
    w.into_bytes()
}

/// `ClientboundSetCameraPacket` (`minecraft:set_camera`, ID 95).
pub fn encode_play_set_camera(camera_id: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(8);
    w.write_varint(packet_ids::play::clientbound::SET_CAMERA);
    w.write_varint(camera_id);
    w.into_bytes()
}

/// `ClientboundOpenBookPacket` (`minecraft:open_book`, ID 59).
pub fn encode_play_open_book(hand: InteractionHand) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(4);
    w.write_varint(packet_ids::play::clientbound::OPEN_BOOK);
    w.write_varint(hand as i32);
    w.into_bytes()
}

/// `ClientboundSelectAdvancementsTabPacket` (`minecraft:select_advancements_tab`, ID 87).
pub fn encode_play_select_advancements_tab(tab: Option<&str>) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(32);
    w.write_varint(packet_ids::play::clientbound::SELECT_ADVANCEMENTS_TAB);
    match tab {
        Some(id) => {
            w.write_bool(true);
            w.write_string(id);
        }
        None => w.write_bool(false),
    }
    w.into_bytes()
}

/// `ClientboundStopSoundPacket` (`minecraft:stop_sound`, ID 121).
pub fn encode_play_stop_sound(sound_id: Option<&str>, source: Option<SoundSource>) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(32);
    w.write_varint(packet_ids::play::clientbound::STOP_SOUND);
    let mut flags = 0u8;
    if source.is_some() {
        flags |= 1;
    }
    if sound_id.is_some() {
        flags |= 2;
    }
    w.write_u8(flags);
    if let Some(src) = source {
        w.write_varint(src as i32);
    }
    if let Some(name) = sound_id {
        w.write_string(name);
    }
    w.into_bytes()
}

/// `ClientboundMountScreenOpenPacket` (`minecraft:mount_screen_open`, ID 42).
pub fn encode_play_mount_screen_open(
    container_id: i32,
    inventory_columns: i32,
    entity_id: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(14);
    w.write_varint(packet_ids::play::clientbound::MOUNT_SCREEN_OPEN);
    w.write_varint(container_id);
    w.write_varint(inventory_columns);
    w.write_i32(entity_id);
    w.into_bytes()
}

/// `ClientboundCommandSuggestionsPacket` (`minecraft:command_suggestions`, ID 15).
pub fn encode_play_command_suggestions(
    id: i32,
    start: i32,
    length: i32,
    suggestions: &[CommandSuggestionEntry<'_>],
) -> Result<Vec<u8>, ProtoError> {
    let mut w = PacketWriter::with_capacity(32 + suggestions.len() * 16);
    w.write_varint(packet_ids::play::clientbound::COMMAND_SUGGESTIONS);
    w.write_varint(id);
    w.write_varint(start);
    w.write_varint(length);
    w.write_varint(suggestions.len() as i32);
    for s in suggestions {
        w.write_string(s.text);
        match s.tooltip {
            Some(tip) => {
                w.write_bool(true);
                w.write_nbt_network(&text_component(tip))?;
            }
            None => w.write_bool(false),
        }
    }
    Ok(w.into_bytes())
}

/// `ClientboundUpdateAdvancementsPacket` (`minecraft:update_advancements`, ID 133).
///
/// `progress` maps `(advancement_id, [(criterion_id, Option<epoch_millis>)])`.
pub fn encode_play_update_advancements(
    should_reset: bool,
    added: &[AdvancementWireEntry],
    removed: &[&str],
    progress: &[(&str, &[(&str, Option<i64>)])],
    show_advancements: bool,
) -> Result<Vec<u8>, ProtoError> {
    let mut w = PacketWriter::with_capacity(64);
    w.write_varint(packet_ids::play::clientbound::UPDATE_ADVANCEMENTS);
    w.write_bool(should_reset);

    // 1. Added positioned advancements
    w.write_varint(added.len() as i32);
    for adv in added {
        w.write_string(&adv.id);
        match &adv.parent {
            Some(p) => {
                w.write_bool(true);
                w.write_string(p);
            }
            None => w.write_bool(false),
        }
        match &adv.display {
            Some(d) => {
                let comp = |s: &str| {
                    if let Some(key) = s.strip_prefix("translate:") {
                        let mut c = mc_nbt::NbtCompound::new();
                        c.insert("translate", mc_nbt::NbtTag::String(key.to_string()));
                        mc_nbt::NbtTag::Compound(c)
                    } else {
                        text_component(s)
                    }
                };
                w.write_bool(true);
                w.write_nbt_network(&comp(&d.title))?;
                w.write_nbt_network(&comp(&d.description))?;
                // 26.3 ItemStackTemplate.STREAM_CODEC: item_id VarInt + count VarInt + 0 added + 0 removed
                w.write_varint(d.icon_item_id);
                w.write_varint(1);
                w.write_varint(0);
                w.write_varint(0);
                w.write_varint(d.frame as i32);
                let mut flags = 0_i32;
                if d.background.is_some() {
                    flags |= 1;
                }
                if d.show_toast {
                    flags |= 2;
                }
                if d.hidden {
                    flags |= 4;
                }
                w.write_i32(flags);
                if let Some(ref bg) = d.background {
                    w.write_string(bg);
                }
            }
            None => w.write_bool(false),
        }
        w.write_varint(adv.requirements.len() as i32);
        for req_group in &adv.requirements {
            w.write_varint(req_group.len() as i32);
            for crit in req_group {
                w.write_string(crit);
            }
        }
        w.write_bool(adv.sends_telemetry);
        w.write_f32(adv.x);
        w.write_f32(adv.y);
    }

    // 2. Removed identifiers
    w.write_varint(removed.len() as i32);
    for id in removed {
        w.write_string(id);
    }

    // 3. Progress map (Identifier -> Map<String, Optional<Instant millis>>)
    w.write_varint(progress.len() as i32);
    for &(adv_id, criteria) in progress {
        w.write_string(adv_id);
        w.write_varint(criteria.len() as i32);
        for &(crit_name, obtained_ms) in criteria {
            w.write_string(crit_name);
            match obtained_ms {
                Some(ms) => {
                    w.write_bool(true);
                    w.write_i64(ms);
                }
                None => w.write_bool(false),
            }
        }
    }

    w.write_bool(show_advancements);
    Ok(w.into_bytes())
}

// ---------------- Recipe Book & UpdateRecipes Packets ----------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RecipeBookTypeSettings {
    pub open: bool,
    pub filtering: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct RecipeBookSettingsWire {
    pub crafting: RecipeBookTypeSettings,
    pub furnace: RecipeBookTypeSettings,
    pub blast_furnace: RecipeBookTypeSettings,
    pub smoker: RecipeBookTypeSettings,
}

/// `ClientboundRecipeBookSettingsPacket` (`minecraft:recipe_book_settings`, ID 77).
pub fn encode_play_recipe_book_settings(settings: RecipeBookSettingsWire) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(12);
    w.write_varint(packet_ids::play::clientbound::RECIPE_BOOK_SETTINGS);
    for s in [
        settings.crafting,
        settings.furnace,
        settings.blast_furnace,
        settings.smoker,
    ] {
        w.write_bool(s.open);
        w.write_bool(s.filtering);
    }
    w.into_bytes()
}

/// `ClientboundRecipeBookRemovePacket` (`minecraft:recipe_book_remove`, ID 76).
pub fn encode_play_recipe_book_remove(recipe_ids: &[i32]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(8 + recipe_ids.len() * 3);
    w.write_varint(packet_ids::play::clientbound::RECIPE_BOOK_REMOVE);
    w.write_varint(recipe_ids.len() as i32);
    for &id in recipe_ids {
        w.write_varint(id);
    }
    w.into_bytes()
}

#[derive(Debug, Clone, PartialEq)]
pub enum SlotDisplayWire {
    Empty,
    AnyFuel,
    Item(i32),
    ItemStack { item_id: i32, count: i32 },
    Composite(Vec<SlotDisplayWire>),
}

impl SlotDisplayWire {
    fn write_to(&self, w: &mut PacketWriter) {
        match self {
            Self::Empty => w.write_varint(0),
            Self::AnyFuel => w.write_varint(1),
            Self::Item(item_id) => {
                w.write_varint(4);
                w.write_varint(*item_id);
            }
            Self::ItemStack { item_id, count } => {
                w.write_varint(5);
                w.write_varint(*item_id);
                w.write_varint(*count);
                w.write_varint(0);
                w.write_varint(0);
            }
            Self::Composite(items) => {
                w.write_varint(10);
                w.write_varint(items.len() as i32);
                for it in items {
                    it.write_to(w);
                }
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum RecipeDisplayWire {
    CraftingShapeless {
        ingredients: Vec<SlotDisplayWire>,
        result: SlotDisplayWire,
        crafting_station: SlotDisplayWire,
    },
    CraftingShaped {
        width: i32,
        height: i32,
        ingredients: Vec<SlotDisplayWire>,
        result: SlotDisplayWire,
        crafting_station: SlotDisplayWire,
    },
    Furnace {
        ingredient: SlotDisplayWire,
        fuel: SlotDisplayWire,
        result: SlotDisplayWire,
        crafting_station: SlotDisplayWire,
        duration: i32,
        experience: f32,
    },
}

impl RecipeDisplayWire {
    fn write_to(&self, w: &mut PacketWriter) {
        match self {
            Self::CraftingShapeless {
                ingredients,
                result,
                crafting_station,
            } => {
                w.write_varint(0);
                w.write_varint(ingredients.len() as i32);
                for ing in ingredients {
                    ing.write_to(w);
                }
                result.write_to(w);
                crafting_station.write_to(w);
            }
            Self::CraftingShaped {
                width,
                height,
                ingredients,
                result,
                crafting_station,
            } => {
                w.write_varint(1);
                w.write_varint(*width);
                w.write_varint(*height);
                w.write_varint(ingredients.len() as i32);
                for ing in ingredients {
                    ing.write_to(w);
                }
                result.write_to(w);
                crafting_station.write_to(w);
            }
            Self::Furnace {
                ingredient,
                fuel,
                result,
                crafting_station,
                duration,
                experience,
            } => {
                w.write_varint(2);
                ingredient.write_to(w);
                fuel.write_to(w);
                result.write_to(w);
                crafting_station.write_to(w);
                w.write_varint(*duration);
                w.write_f32(*experience);
            }
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct RecipeBookEntryWire {
    pub id: i32,
    pub display: RecipeDisplayWire,
    pub group: Option<i32>,
    pub category_id: i32,
    /// Optional crafting requirements (`Vec<Vec<item_id>>`).
    pub requirements: Option<Vec<Vec<i32>>>,
    pub notification: bool,
    pub highlight: bool,
}

fn write_item_holder_set(w: &mut PacketWriter, item_ids: &[i32]) {
    w.write_varint((item_ids.len() + 1) as i32);
    for &id in item_ids {
        w.write_varint(id);
    }
}

/// `ClientboundRecipeBookAddPacket` (`minecraft:recipe_book_add`, ID 75).
pub fn encode_play_recipe_book_add(entries: &[RecipeBookEntryWire], replace: bool) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(64 + entries.len() * 32);
    w.write_varint(packet_ids::play::clientbound::RECIPE_BOOK_ADD);
    w.write_varint(entries.len() as i32);
    for entry in entries {
        w.write_varint(entry.id);
        entry.display.write_to(&mut w);
        match entry.group {
            Some(g) => w.write_varint(g + 1),
            None => w.write_varint(0),
        }
        w.write_varint(entry.category_id);
        match &entry.requirements {
            Some(reqs) => {
                w.write_bool(true);
                w.write_varint(reqs.len() as i32);
                for ing_items in reqs {
                    write_item_holder_set(&mut w, ing_items);
                }
            }
            None => w.write_bool(false),
        }
        let mut flags = 0u8;
        if entry.notification {
            flags |= 1;
        }
        if entry.highlight {
            flags |= 2;
        }
        w.write_u8(flags);
    }
    w.write_bool(replace);
    w.into_bytes()
}

/// `ClientboundUpdateRecipesPacket` (`minecraft:update_recipes`, ID 136).
pub fn encode_play_update_recipes(
    item_sets: &[(&str, &[i32])],
    stonecutter: &[(&[i32], SlotDisplayWire)],
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(64);
    w.write_varint(packet_ids::play::clientbound::UPDATE_RECIPES);
    w.write_varint(item_sets.len() as i32);
    for &(key, items) in item_sets {
        w.write_string(key);
        w.write_varint(items.len() as i32);
        for &item_id in items {
            w.write_varint(item_id);
        }
    }
    w.write_varint(stonecutter.len() as i32);
    for (input_items, display) in stonecutter {
        write_item_holder_set(&mut w, input_items);
        display.write_to(&mut w);
    }
    w.into_bytes()
}

/// `ClientboundPlaceGhostRecipePacket` (`minecraft:place_ghost_recipe`) taking `RecipeDisplayWire`.
pub fn encode_play_place_ghost_recipe_wire(container_id: i32, display: &RecipeDisplayWire) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(64);
    w.write_varint(packet_ids::play::clientbound::PLACE_GHOST_RECIPE);
    w.write_varint(container_id);
    display.write_to(&mut w);
    w.into_bytes()
}

// ======================== Serverbound Packets ========================

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayExtra3Serverbound {
    CommandSuggestion {
        id: i32,
        command: String,
    },
    PickItemFromBlock {
        pos: BlockPos,
        include_data: bool,
    },
    PickItemFromEntity {
        entity_id: i32,
        include_data: bool,
    },
    SetCommandBlock {
        pos: BlockPos,
        command: String,
        mode: CommandBlockMode,
        track_output: bool,
        conditional: bool,
        automatic: bool,
    },
    ChangeDifficulty {
        difficulty: Difficulty,
    },
    LockDifficulty {
        locked: bool,
    },
    RecipeBookChangeSettings {
        book_type: i32,
        is_open: bool,
        is_filtering: bool,
    },
    RecipeBookSeenRecipe {
        recipe_id: i32,
    },
    PlaceRecipe {
        container_id: i32,
        recipe_id: i32,
        use_max_items: bool,
    },
}

pub fn decode_play_extra3_serverbound(
    packet_id: i32,
    body: &[u8],
) -> Result<Option<PlayExtra3Serverbound>, ProtoError> {
    let mut r = PacketReader::new(body);
    match packet_id {
        packet_ids::play::serverbound::COMMAND_SUGGESTION => Ok(Some(
            PlayExtra3Serverbound::CommandSuggestion {
                id: r.read_varint()?,
                command: r.read_string(32500)?,
            },
        )),
        packet_ids::play::serverbound::PICK_ITEM_FROM_BLOCK => Ok(Some(
            PlayExtra3Serverbound::PickItemFromBlock {
                pos: r.read_block_pos()?,
                include_data: r.read_bool()?,
            },
        )),
        packet_ids::play::serverbound::PICK_ITEM_FROM_ENTITY => Ok(Some(
            PlayExtra3Serverbound::PickItemFromEntity {
                entity_id: r.read_varint()?,
                include_data: r.read_bool()?,
            },
        )),
        packet_ids::play::serverbound::SET_COMMAND_BLOCK => {
            let pos = r.read_block_pos()?;
            let command = r.read_string(32767)?;
            let mode = CommandBlockMode::from_id(r.read_varint()?)?;
            let flags = r.read_u8()?;
            Ok(Some(PlayExtra3Serverbound::SetCommandBlock {
                pos,
                command,
                mode,
                track_output: (flags & 1) != 0,
                conditional: (flags & 2) != 0,
                automatic: (flags & 4) != 0,
            }))
        }
        packet_ids::play::serverbound::CHANGE_DIFFICULTY => Ok(Some(
            PlayExtra3Serverbound::ChangeDifficulty {
                difficulty: Difficulty::from_id(r.read_varint()?)?,
            },
        )),
        packet_ids::play::serverbound::LOCK_DIFFICULTY => {
            Ok(Some(PlayExtra3Serverbound::LockDifficulty {
                locked: r.read_bool()?,
            }))
        }
        packet_ids::play::serverbound::RECIPE_BOOK_CHANGE_SETTINGS => Ok(Some(
            PlayExtra3Serverbound::RecipeBookChangeSettings {
                book_type: r.read_varint()?,
                is_open: r.read_bool()?,
                is_filtering: r.read_bool()?,
            },
        )),
        packet_ids::play::serverbound::RECIPE_BOOK_SEEN_RECIPE => Ok(Some(
            PlayExtra3Serverbound::RecipeBookSeenRecipe {
                recipe_id: r.read_varint()?,
            },
        )),
        packet_ids::play::serverbound::PLACE_RECIPE => Ok(Some(
            PlayExtra3Serverbound::PlaceRecipe {
                container_id: r.read_varint()?,
                recipe_id: r.read_varint()?,
                use_max_items: r.read_bool()?,
            },
        )),
        _ => Ok(None),
    }
}

pub fn encode_sb_command_suggestion(id: i32, command: &str) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(8 + command.len());
    w.write_varint(packet_ids::play::serverbound::COMMAND_SUGGESTION);
    w.write_varint(id);
    w.write_string(command);
    w.into_bytes()
}

pub fn encode_sb_pick_item_from_block(pos: BlockPos, include_data: bool) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(12);
    w.write_varint(packet_ids::play::serverbound::PICK_ITEM_FROM_BLOCK);
    w.write_block_pos(pos);
    w.write_bool(include_data);
    w.into_bytes()
}

pub fn encode_sb_pick_item_from_entity(entity_id: i32, include_data: bool) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(8);
    w.write_varint(packet_ids::play::serverbound::PICK_ITEM_FROM_ENTITY);
    w.write_varint(entity_id);
    w.write_bool(include_data);
    w.into_bytes()
}

pub fn encode_sb_set_command_block(
    pos: BlockPos,
    command: &str,
    mode: CommandBlockMode,
    track_output: bool,
    conditional: bool,
    automatic: bool,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16 + command.len());
    w.write_varint(packet_ids::play::serverbound::SET_COMMAND_BLOCK);
    w.write_block_pos(pos);
    w.write_string(command);
    w.write_varint(mode as i32);
    let mut flags = 0u8;
    if track_output {
        flags |= 1;
    }
    if conditional {
        flags |= 2;
    }
    if automatic {
        flags |= 4;
    }
    w.write_u8(flags);
    w.into_bytes()
}

pub fn encode_sb_change_difficulty(difficulty: Difficulty) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(4);
    w.write_varint(packet_ids::play::serverbound::CHANGE_DIFFICULTY);
    w.write_varint(difficulty as i32);
    w.into_bytes()
}

pub fn encode_sb_lock_difficulty(locked: bool) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(4);
    w.write_varint(packet_ids::play::serverbound::LOCK_DIFFICULTY);
    w.write_bool(locked);
    w.into_bytes()
}

pub fn encode_sb_recipe_book_change_settings(book_type: i32, is_open: bool, is_filtering: bool) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(8);
    w.write_varint(packet_ids::play::serverbound::RECIPE_BOOK_CHANGE_SETTINGS);
    w.write_varint(book_type);
    w.write_bool(is_open);
    w.write_bool(is_filtering);
    w.into_bytes()
}

pub fn encode_sb_recipe_book_seen_recipe(recipe_id: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(8);
    w.write_varint(packet_ids::play::serverbound::RECIPE_BOOK_SEEN_RECIPE);
    w.write_varint(recipe_id);
    w.into_bytes()
}

pub fn encode_sb_place_recipe(container_id: i32, recipe_id: i32, use_max_items: bool) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(12);
    w.write_varint(packet_ids::play::serverbound::PLACE_RECIPE);
    w.write_varint(container_id);
    w.write_varint(recipe_id);
    w.write_bool(use_max_items);
    w.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_data::items::item_by_name;
    use mc_oracle::with_oracle;

    fn assert_oracle_roundtrip(phase: &str, dir: &str, expected_type: &str, bytes: &[u8]) {
        let (ptype, _jclass, reencoded) =
            with_oracle(|o| o.packet_roundtrip(phase, dir, bytes)).unwrap_or_else(|e| {
                panic!("Oracle failed decoding {phase}/{dir} {expected_type}: {e}")
            });
        assert_eq!(ptype, expected_type, "Packet type mismatch");
        assert_eq!(
            reencoded, bytes,
            "Wire bytes mismatch after Java roundtrip for {phase}/{dir} {expected_type}"
        );
    }

    fn decode_frame(bytes: &[u8]) -> Result<Option<PlayExtra3Serverbound>, ProtoError> {
        let mut r = PacketReader::new(bytes);
        let id = r.read_varint()?;
        let body = r.read_bytes(r.remaining())?;
        decode_play_extra3_serverbound(id, body)
    }

    #[test]
    fn diff_all_extra3_protocol_777_packets_against_java_oracle() {
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:player_combat_kill",
            &encode_play_player_combat_kill(17, "Alice fell from a high place").unwrap(),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:player_combat_enter",
            &encode_play_player_combat_enter(),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:player_combat_end",
            &encode_play_player_combat_end(140),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:ticking_state",
            &encode_play_ticking_state(20.0, false),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:ticking_step",
            &encode_play_ticking_step(10),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:initialize_border",
            &encode_play_initialize_border(0.0, 0.0, 6000.0, 5000.0, 30000, 29_999_984, 5, 15),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:set_camera",
            &encode_play_set_camera(99),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:open_book",
            &encode_play_open_book(InteractionHand::MainHand),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:select_advancements_tab",
            &encode_play_select_advancements_tab(Some("minecraft:story/root")),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:select_advancements_tab",
            &encode_play_select_advancements_tab(None),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:stop_sound",
            &encode_play_stop_sound(Some("minecraft:entity.generic.explode"), Some(SoundSource::Players)),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:stop_sound",
            &encode_play_stop_sound(None, None),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:mount_screen_open",
            &encode_play_mount_screen_open(5, 3, 402),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:command_suggestions",
            &encode_play_command_suggestions(
                7,
                1,
                3,
                &[
                    CommandSuggestionEntry {
                        text: "gamemode",
                        tooltip: Some("Change player gamemode"),
                    },
                    CommandSuggestionEntry {
                        text: "gamerule",
                        tooltip: None,
                    },
                ],
            )
            .unwrap(),
        );

        // UpdateAdvancements with full DisplayInfo + Progress timestamp
        let diamond_id = item_by_name("minecraft:diamond").unwrap().id as i32;
        let adv_pkt = encode_play_update_advancements(
            false,
            &[AdvancementWireEntry {
                id: "minecraft:story/shiny_gear".into(),
                parent: Some("minecraft:story/mine_diamond".into()),
                display: Some(AdvancementDisplayInfo {
                    title: "Diamonds!".into(),
                    description: "Acquire diamonds".into(),
                    icon_item_id: diamond_id,
                    frame: AdvancementFrameType::Task,
                    background: None,
                    show_toast: true,
                    hidden: false,
                }),
                requirements: vec![vec!["diamond".into()]],
                sends_telemetry: false,
                x: 2.0,
                y: 0.0,
            }],
            &["minecraft:story/old"],
            &[(
                "minecraft:story/shiny_gear",
                &[("diamond", Some(1_732_710_000_000_i64))],
            )],
            true,
        )
        .unwrap();
        assert_oracle_roundtrip("play", "clientbound", "minecraft:update_advancements", &adv_pkt);

        // Serverbound packets
        let sb_sugg = encode_sb_command_suggestion(42, "/tp @a ");
        assert_oracle_roundtrip("play", "serverbound", "minecraft:command_suggestion", &sb_sugg);
        assert_eq!(
            decode_frame(&sb_sugg).unwrap(),
            Some(PlayExtra3Serverbound::CommandSuggestion {
                id: 42,
                command: "/tp @a ".into(),
            })
        );

        let sb_pick_b = encode_sb_pick_item_from_block(BlockPos::new(10, 64, -5), true);
        assert_oracle_roundtrip("play", "serverbound", "minecraft:pick_item_from_block", &sb_pick_b);
        assert_eq!(
            decode_frame(&sb_pick_b).unwrap(),
            Some(PlayExtra3Serverbound::PickItemFromBlock {
                pos: BlockPos::new(10, 64, -5),
                include_data: true,
            })
        );

        let sb_pick_e = encode_sb_pick_item_from_entity(123, false);
        assert_oracle_roundtrip("play", "serverbound", "minecraft:pick_item_from_entity", &sb_pick_e);
        assert_eq!(
            decode_frame(&sb_pick_e).unwrap(),
            Some(PlayExtra3Serverbound::PickItemFromEntity {
                entity_id: 123,
                include_data: false,
            })
        );

        let sb_cmd_blk = encode_sb_set_command_block(
            BlockPos::new(1, 65, 2),
            "say Hello",
            CommandBlockMode::Auto,
            true,
            false,
            true,
        );
        assert_oracle_roundtrip("play", "serverbound", "minecraft:set_command_block", &sb_cmd_blk);
        assert_eq!(
            decode_frame(&sb_cmd_blk).unwrap(),
            Some(PlayExtra3Serverbound::SetCommandBlock {
                pos: BlockPos::new(1, 65, 2),
                command: "say Hello".into(),
                mode: CommandBlockMode::Auto,
                track_output: true,
                conditional: false,
                automatic: true,
            })
        );

        let sb_diff = encode_sb_change_difficulty(Difficulty::Hard);
        assert_oracle_roundtrip("play", "serverbound", "minecraft:change_difficulty", &sb_diff);
        assert_eq!(
            decode_frame(&sb_diff).unwrap(),
            Some(PlayExtra3Serverbound::ChangeDifficulty {
                difficulty: Difficulty::Hard,
            })
        );

        let sb_lock = encode_sb_lock_difficulty(true);
        assert_oracle_roundtrip("play", "serverbound", "minecraft:lock_difficulty", &sb_lock);
        assert_eq!(
            decode_frame(&sb_lock).unwrap(),
            Some(PlayExtra3Serverbound::LockDifficulty { locked: true })
        );

        // Recipe Book & UpdateRecipes round-trips against Java 26.3
        let rb_settings = encode_play_recipe_book_settings(RecipeBookSettingsWire {
            crafting: RecipeBookTypeSettings { open: true, filtering: false },
            furnace: RecipeBookTypeSettings { open: false, filtering: true },
            blast_furnace: RecipeBookTypeSettings::default(),
            smoker: RecipeBookTypeSettings::default(),
        });
        assert_oracle_roundtrip("play", "clientbound", "minecraft:recipe_book_settings", &rb_settings);

        let rb_rm = encode_play_recipe_book_remove(&[1, 5, 12]);
        assert_oracle_roundtrip("play", "clientbound", "minecraft:recipe_book_remove", &rb_rm);

        let oak_log_id = item_by_name("minecraft:oak_log").unwrap().id as i32;
        let oak_planks_id = item_by_name("minecraft:oak_planks").unwrap().id as i32;
        let craft_table_id = item_by_name("minecraft:crafting_table").unwrap().id as i32;
        let iron_ore_id = item_by_name("minecraft:iron_ore").unwrap().id as i32;
        let iron_ingot_id = item_by_name("minecraft:iron_ingot").unwrap().id as i32;
        let furnace_id = item_by_name("minecraft:furnace").unwrap().id as i32;
        let stone_id = item_by_name("minecraft:stone").unwrap().id as i32;
        let stone_slab_id = item_by_name("minecraft:stone_slab").unwrap().id as i32;

        let rb_add = encode_play_recipe_book_add(
            &[
                RecipeBookEntryWire {
                    id: 1,
                    display: RecipeDisplayWire::CraftingShapeless {
                        ingredients: vec![SlotDisplayWire::Item(oak_log_id)],
                        result: SlotDisplayWire::ItemStack {
                            item_id: oak_planks_id,
                            count: 4,
                        },
                        crafting_station: SlotDisplayWire::Item(craft_table_id),
                    },
                    group: None,
                    category_id: 0,
                    requirements: Some(vec![vec![oak_log_id]]),
                    notification: true,
                    highlight: true,
                },
                RecipeBookEntryWire {
                    id: 2,
                    display: RecipeDisplayWire::Furnace {
                        ingredient: SlotDisplayWire::Item(iron_ore_id),
                        fuel: SlotDisplayWire::AnyFuel,
                        result: SlotDisplayWire::ItemStack {
                            item_id: iron_ingot_id,
                            count: 1,
                        },
                        crafting_station: SlotDisplayWire::Item(furnace_id),
                        duration: 200,
                        experience: 0.7,
                    },
                    group: Some(3),
                    category_id: 0,
                    requirements: None,
                    notification: false,
                    highlight: false,
                },
            ],
            true,
        );
        assert_oracle_roundtrip("play", "clientbound", "minecraft:recipe_book_add", &rb_add);

        let upd_recipes = encode_play_update_recipes(
            &[("minecraft:furnace_input", &[iron_ore_id])],
            &[(&[stone_id], SlotDisplayWire::ItemStack { item_id: stone_slab_id, count: 2 })],
        );
        assert_oracle_roundtrip("play", "clientbound", "minecraft:update_recipes", &upd_recipes);

        let sb_rb_settings = encode_sb_recipe_book_change_settings(0, true, false);
        assert_oracle_roundtrip("play", "serverbound", "minecraft:recipe_book_change_settings", &sb_rb_settings);
        assert_eq!(
            decode_frame(&sb_rb_settings).unwrap(),
            Some(PlayExtra3Serverbound::RecipeBookChangeSettings {
                book_type: 0,
                is_open: true,
                is_filtering: false,
            })
        );

        let sb_rb_seen = encode_sb_recipe_book_seen_recipe(42);
        assert_oracle_roundtrip("play", "serverbound", "minecraft:recipe_book_seen_recipe", &sb_rb_seen);
        assert_eq!(
            decode_frame(&sb_rb_seen).unwrap(),
            Some(PlayExtra3Serverbound::RecipeBookSeenRecipe { recipe_id: 42 })
        );

        let ghost = encode_play_place_ghost_recipe_wire(
            1,
            &RecipeDisplayWire::CraftingShapeless {
                ingredients: vec![SlotDisplayWire::Item(oak_log_id)],
                result: SlotDisplayWire::ItemStack {
                    item_id: oak_planks_id,
                    count: 4,
                },
                crafting_station: SlotDisplayWire::Item(craft_table_id),
            },
        );
        assert_oracle_roundtrip("play", "clientbound", "minecraft:place_ghost_recipe", &ghost);

        let sb_place = encode_sb_place_recipe(1, 7, true);
        assert_oracle_roundtrip("play", "serverbound", "minecraft:place_recipe", &sb_place);
        assert_eq!(
            decode_frame(&sb_place).unwrap(),
            Some(PlayExtra3Serverbound::PlaceRecipe {
                container_id: 1,
                recipe_id: 7,
                use_max_items: true,
            })
        );
    }
}
