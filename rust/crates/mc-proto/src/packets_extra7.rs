//! Seventh batch of Minecraft 26.3 (Protocol 777) packet encoders and decoders,
//! completing 100% packet-ID coverage across Login, Configuration, and Play states.

use crate::{PacketReader, PacketWriter, ProtoError, ServerLinkLabel, text_component};
use mc_data::packet_ids;
use mc_math::BlockPos;
use mc_nbt::{NbtCompound, NbtTag};
use uuid::Uuid;

// ======================== Shared Wire Helpers ========================

fn write_server_link_entries(
    w: &mut PacketWriter,
    links: &[(ServerLinkLabel, &str)],
) -> Result<(), ProtoError> {
    w.write_varint(links.len() as i32);
    for (label, url) in links {
        match label {
            ServerLinkLabel::Known(id) => {
                w.write_bool(true);
                w.write_varint(*id);
            }
            ServerLinkLabel::Custom(text) => {
                w.write_bool(false);
                w.write_nbt_network(&text_component(text))?;
            }
        }
        w.write_string(url);
    }
    Ok(())
}

fn write_optional_bytes(w: &mut PacketWriter, bytes: Option<&[u8]>) {
    match bytes {
        Some(b) => {
            w.write_bool(true);
            w.write_byte_array(b);
        }
        None => w.write_bool(false),
    }
}

fn encode_resource_pack_push_with_id(
    packet_id: i32,
    id: Uuid,
    url: &str,
    hash: &str,
    required: bool,
    prompt: Option<&str>,
) -> Result<Vec<u8>, ProtoError> {
    let mut w = PacketWriter::with_capacity(64 + url.len() + hash.len());
    w.write_varint(packet_id);
    w.write_uuid(id);
    w.write_string(url);
    w.write_string(hash);
    w.write_bool(required);
    match prompt {
        Some(p) => {
            w.write_bool(true);
            w.write_nbt_network(&text_component(p))?;
        }
        None => w.write_bool(false),
    }
    Ok(w.into_bytes())
}

fn encode_cookie_request_with_id(packet_id: i32, key: &str) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16 + key.len());
    w.write_varint(packet_id);
    w.write_string(key);
    w.into_bytes()
}

/// Decoded `ServerboundCookieResponsePacket` payload (used in Login, Configuration, and Play).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct CookieResponseWire {
    pub key: String,
    pub payload: Option<Vec<u8>>,
}

fn read_cookie_response_body(body: &[u8]) -> Result<CookieResponseWire, ProtoError> {
    let mut r = PacketReader::new(body);
    let key = r.read_string(32767)?;
    let has_payload = r.read_bool()?;
    let payload = if has_payload {
        Some(r.read_byte_array(5120)?)
    } else {
        None
    };
    Ok(CookieResponseWire { key, payload })
}

// ======================== Login Clientbound & Serverbound ========================

/// Login `ClientboundCookieRequestPacket` (`minecraft:cookie_request`).
pub fn encode_login_cookie_request(key: &str) -> Vec<u8> {
    encode_cookie_request_with_id(packet_ids::login::clientbound::COOKIE_REQUEST, key)
}

/// Login `ClientboundCustomQueryPacket` (`minecraft:custom_query`).
pub fn encode_login_custom_query(transaction_id: i32, channel: &str, data: &[u8]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16 + channel.len() + data.len());
    w.write_varint(packet_ids::login::clientbound::CUSTOM_QUERY);
    w.write_varint(transaction_id);
    w.write_string(channel);
    w.write_raw(data);
    w.into_bytes()
}

/// Extra Login serverbound packets beyond `Hello`/`Key`/`LoginAcknowledged`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LoginExtraServerbound {
    CookieResponse(CookieResponseWire),
    CustomQueryAnswer {
        transaction_id: i32,
        payload: Option<Vec<u8>>,
    },
}

pub fn decode_login_extra_serverbound(
    id: i32,
    body: &[u8],
) -> Result<Option<LoginExtraServerbound>, ProtoError> {
    match id {
        packet_ids::login::serverbound::COOKIE_RESPONSE => {
            Ok(Some(LoginExtraServerbound::CookieResponse(
                read_cookie_response_body(body)?,
            )))
        }
        packet_ids::login::serverbound::CUSTOM_QUERY_ANSWER => {
            let mut r = PacketReader::new(body);
            let transaction_id = r.read_varint()?;
            let has_payload = r.read_bool()?;
            let payload = if has_payload {
                Some(r.read_bytes(r.remaining())?.to_vec())
            } else {
                None
            };
            Ok(Some(LoginExtraServerbound::CustomQueryAnswer {
                transaction_id,
                payload,
            }))
        }
        _ => Ok(None),
    }
}

pub fn encode_sb_login_cookie_response(key: &str, payload: Option<&[u8]>) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(32 + key.len());
    w.write_varint(packet_ids::login::serverbound::COOKIE_RESPONSE);
    w.write_string(key);
    write_optional_bytes(&mut w, payload);
    w.into_bytes()
}

pub fn encode_sb_login_custom_query_answer(transaction_id: i32, payload: Option<&[u8]>) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16);
    w.write_varint(packet_ids::login::serverbound::CUSTOM_QUERY_ANSWER);
    w.write_varint(transaction_id);
    match payload {
        Some(b) => {
            w.write_bool(true);
            w.write_raw(b);
        }
        None => w.write_bool(false),
    }
    w.into_bytes()
}

// ======================== Configuration Clientbound ========================

/// Configuration `ClientboundCookieRequestPacket` (`minecraft:cookie_request`).
pub fn encode_config_cookie_request(key: &str) -> Vec<u8> {
    encode_cookie_request_with_id(packet_ids::configuration::clientbound::COOKIE_REQUEST, key)
}

/// Configuration `ClientboundDisconnectPacket` (`minecraft:disconnect`).
pub fn encode_config_disconnect(reason: &str) -> Result<Vec<u8>, ProtoError> {
    let mut w = PacketWriter::with_capacity(64);
    w.write_varint(packet_ids::configuration::clientbound::DISCONNECT);
    w.write_nbt_network(&text_component(reason))?;
    Ok(w.into_bytes())
}

/// Configuration `ClientboundKeepAlivePacket` (`minecraft:keep_alive`).
pub fn encode_config_keep_alive(id: i64) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(12);
    w.write_varint(packet_ids::configuration::clientbound::KEEP_ALIVE);
    w.write_i64(id);
    w.into_bytes()
}

/// Configuration `ClientboundPingPacket` (`minecraft:ping`).
pub fn encode_config_ping(id: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(8);
    w.write_varint(packet_ids::configuration::clientbound::PING);
    w.write_i32(id);
    w.into_bytes()
}

/// Configuration `ClientboundResetChatPacket` (`minecraft:reset_chat`).
pub fn encode_config_reset_chat() -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(4);
    w.write_varint(packet_ids::configuration::clientbound::RESET_CHAT);
    w.into_bytes()
}

/// Configuration `ClientboundResourcePackPopPacket` (`minecraft:resource_pack_pop`).
pub fn encode_config_resource_pack_pop(id: Option<Uuid>) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(24);
    w.write_varint(packet_ids::configuration::clientbound::RESOURCE_PACK_POP);
    match id {
        Some(u) => {
            w.write_bool(true);
            w.write_uuid(u);
        }
        None => w.write_bool(false),
    }
    w.into_bytes()
}

/// Configuration `ClientboundResourcePackPushPacket` (`minecraft:resource_pack_push`).
pub fn encode_config_resource_pack_push(
    id: Uuid,
    url: &str,
    hash: &str,
    required: bool,
    prompt: Option<&str>,
) -> Result<Vec<u8>, ProtoError> {
    encode_resource_pack_push_with_id(
        packet_ids::configuration::clientbound::RESOURCE_PACK_PUSH,
        id,
        url,
        hash,
        required,
        prompt,
    )
}

/// Configuration `ClientboundPostEffectsPacket` (`minecraft:post_effects`).
pub fn encode_config_post_effects(effects: &[&str]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16 + effects.len() * 24);
    w.write_varint(packet_ids::configuration::clientbound::POST_EFFECTS);
    w.write_varint(effects.len() as i32);
    for e in effects {
        w.write_string(e);
    }
    w.into_bytes()
}

/// Configuration `ClientboundStoreCookiePacket` (`minecraft:store_cookie`).
pub fn encode_config_store_cookie(key: &str, payload: &[u8]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16 + key.len() + payload.len());
    w.write_varint(packet_ids::configuration::clientbound::STORE_COOKIE);
    w.write_string(key);
    w.write_byte_array(payload);
    w.into_bytes()
}

/// Configuration `ClientboundTransferPacket` (`minecraft:transfer`).
pub fn encode_config_transfer(host: &str, port: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16 + host.len());
    w.write_varint(packet_ids::configuration::clientbound::TRANSFER);
    w.write_string(host);
    w.write_varint(port);
    w.into_bytes()
}

/// Configuration `ClientboundCustomReportDetailsPacket` (`minecraft:custom_report_details`).
pub fn encode_config_custom_report_details(details: &[(&str, &str)]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(32 + details.len() * 32);
    w.write_varint(packet_ids::configuration::clientbound::CUSTOM_REPORT_DETAILS);
    w.write_varint(details.len() as i32);
    for &(k, v) in details {
        w.write_string(k);
        w.write_string(v);
    }
    w.into_bytes()
}

/// Configuration `ClientboundServerLinksPacket` (`minecraft:server_links`).
pub fn encode_config_server_links(links: &[(ServerLinkLabel, &str)]) -> Result<Vec<u8>, ProtoError> {
    let mut w = PacketWriter::with_capacity(32 + links.len() * 32);
    w.write_varint(packet_ids::configuration::clientbound::SERVER_LINKS);
    write_server_link_entries(&mut w, links)?;
    Ok(w.into_bytes())
}

/// Configuration `ClientboundClearDialogPacket` (`minecraft:clear_dialog`).
pub fn encode_config_clear_dialog() -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(4);
    w.write_varint(packet_ids::configuration::clientbound::CLEAR_DIALOG);
    w.into_bytes()
}

/// Helper building a minimal vanilla `minecraft:notice` dialog NBT compound.
pub fn notice_dialog_nbt(title: &str) -> NbtTag {
    let mut root = NbtCompound::new();
    root.insert("title", NbtTag::String(title.to_string()));
    root.insert("type", NbtTag::String("minecraft:notice".into()));
    NbtTag::Compound(root)
}

/// Configuration `ClientboundShowDialogPacket` (`minecraft:show_dialog`, context-free direct `Dialog` NBT).
pub fn encode_config_show_dialog(dialog: &NbtTag) -> Result<Vec<u8>, ProtoError> {
    let mut w = PacketWriter::with_capacity(64);
    w.write_varint(packet_ids::configuration::clientbound::SHOW_DIALOG);
    w.write_nbt_network(dialog)?;
    Ok(w.into_bytes())
}

/// Configuration `ClientboundCodeOfConductPacket` (`minecraft:code_of_conduct`).
pub fn encode_config_code_of_conduct(text: &str) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16 + text.len());
    w.write_varint(packet_ids::configuration::clientbound::CODE_OF_CONDUCT);
    w.write_string(text);
    w.into_bytes()
}

// ======================== Configuration Serverbound ========================

/// `ServerboundResourcePackPacket.Action` ordinal (0..=7).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum ResourcePackAction {
    SuccessfullyLoaded = 0,
    Declined = 1,
    FailedDownload = 2,
    Accepted = 3,
    Downloaded = 4,
    InvalidUrl = 5,
    FailedReload = 6,
    Discarded = 7,
}

impl ResourcePackAction {
    pub fn from_id(id: i32) -> Result<Self, ProtoError> {
        match id {
            0 => Ok(Self::SuccessfullyLoaded),
            1 => Ok(Self::Declined),
            2 => Ok(Self::FailedDownload),
            3 => Ok(Self::Accepted),
            4 => Ok(Self::Downloaded),
            5 => Ok(Self::InvalidUrl),
            6 => Ok(Self::FailedReload),
            7 => Ok(Self::Discarded),
            _ => Err(ProtoError::InvalidValue(id)),
        }
    }
}

/// Extra Configuration serverbound packets.
#[derive(Debug, Clone, PartialEq)]
pub enum ConfigExtraServerbound {
    CookieResponse(CookieResponseWire),
    ResourcePack {
        id: Uuid,
        action: ResourcePackAction,
    },
    CustomClickAction {
        id: String,
        payload: Option<NbtTag>,
    },
    AcceptCodeOfConduct,
}

pub fn decode_config_extra_serverbound(
    id: i32,
    body: &[u8],
) -> Result<Option<ConfigExtraServerbound>, ProtoError> {
    match id {
        packet_ids::configuration::serverbound::COOKIE_RESPONSE => {
            Ok(Some(ConfigExtraServerbound::CookieResponse(
                read_cookie_response_body(body)?,
            )))
        }
        packet_ids::configuration::serverbound::RESOURCE_PACK => {
            let mut r = PacketReader::new(body);
            let id = r.read_uuid()?;
            let action = ResourcePackAction::from_id(r.read_varint()?)?;
            Ok(Some(ConfigExtraServerbound::ResourcePack { id, action }))
        }
        packet_ids::configuration::serverbound::CUSTOM_CLICK_ACTION => {
            let mut r = PacketReader::new(body);
            let cid = r.read_string(32767)?;
            let inner = r.read_byte_array(65536)?;
            let payload = if inner.is_empty() || inner == [0] {
                None
            } else {
                let mut ir = PacketReader::new(&inner);
                Some(ir.read_nbt_network()?)
            };
            Ok(Some(ConfigExtraServerbound::CustomClickAction {
                id: cid,
                payload,
            }))
        }
        packet_ids::configuration::serverbound::ACCEPT_CODE_OF_CONDUCT => {
            Ok(Some(ConfigExtraServerbound::AcceptCodeOfConduct))
        }
        _ => Ok(None),
    }
}

pub fn encode_sb_config_cookie_response(key: &str, payload: Option<&[u8]>) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(32 + key.len());
    w.write_varint(packet_ids::configuration::serverbound::COOKIE_RESPONSE);
    w.write_string(key);
    write_optional_bytes(&mut w, payload);
    w.into_bytes()
}

pub fn encode_sb_config_resource_pack(id: Uuid, action: ResourcePackAction) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(24);
    w.write_varint(packet_ids::configuration::serverbound::RESOURCE_PACK);
    w.write_uuid(id);
    w.write_varint(action as i32);
    w.into_bytes()
}

pub fn encode_sb_config_custom_click_action(
    id: &str,
    payload: Option<&NbtTag>,
) -> Result<Vec<u8>, ProtoError> {
    let mut inner = PacketWriter::with_capacity(32);
    match payload {
        Some(tag) => inner.write_nbt_network(tag)?,
        None => inner.write_u8(0),
    }
    let inner_bytes = inner.into_bytes();
    let mut w = PacketWriter::with_capacity(32 + id.len() + inner_bytes.len());
    w.write_varint(packet_ids::configuration::serverbound::CUSTOM_CLICK_ACTION);
    w.write_string(id);
    w.write_byte_array(&inner_bytes);
    Ok(w.into_bytes())
}

pub fn encode_sb_config_accept_code_of_conduct() -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(4);
    w.write_varint(packet_ids::configuration::serverbound::ACCEPT_CODE_OF_CONDUCT);
    w.into_bytes()
}

// ======================== Play Clientbound (Remaining 12) ========================

/// `ClientboundAddTransientBlockPacket` (`minecraft:add_transient_block`).
pub fn encode_play_add_transient_block(pos: BlockPos, block_state_id: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16);
    w.write_varint(packet_ids::play::clientbound::ADD_TRANSIENT_BLOCK);
    w.write_block_pos(pos);
    w.write_varint(block_state_id);
    w.into_bytes()
}

/// `ClientboundGameTestHighlightPosPacket` (`minecraft:game_test_highlight_pos`).
pub fn encode_play_game_test_highlight_pos(
    absolute_pos: BlockPos,
    relative_pos: BlockPos,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(20);
    w.write_varint(packet_ids::play::clientbound::GAME_TEST_HIGHLIGHT_POS);
    w.write_block_pos(absolute_pos);
    w.write_block_pos(relative_pos);
    w.into_bytes()
}

/// `ClientboundTestInstanceBlockStatus` (`minecraft:test_instance_block_status`).
pub fn encode_play_test_instance_block_status(
    status: &str,
    size: Option<(i32, i32, i32)>,
) -> Result<Vec<u8>, ProtoError> {
    let mut w = PacketWriter::with_capacity(32 + status.len());
    w.write_varint(packet_ids::play::clientbound::TEST_INSTANCE_BLOCK_STATUS);
    w.write_nbt_network(&text_component(status))?;
    match size {
        Some((x, y, z)) => {
            w.write_bool(true);
            w.write_varint(x);
            w.write_varint(y);
            w.write_varint(z);
        }
        None => w.write_bool(false),
    }
    Ok(w.into_bytes())
}

/// `ClientboundShowDialogPacket` in Play state (`minecraft:show_dialog` via inline `Holder.direct`).
pub fn encode_play_show_dialog(dialog: &NbtTag) -> Result<Vec<u8>, ProtoError> {
    let mut w = PacketWriter::with_capacity(64);
    w.write_varint(packet_ids::play::clientbound::SHOW_DIALOG);
    w.write_varint(0); // Holder.direct
    w.write_nbt_network(dialog)?;
    Ok(w.into_bytes())
}

/// `ClientboundDeleteChatPacket` (`minecraft:delete_chat`) with full 256-byte signature or cached ID.
pub fn encode_play_delete_chat(cached_id: Option<i32>, full_signature: Option<&[u8; 256]>) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(264);
    w.write_varint(packet_ids::play::clientbound::DELETE_CHAT);
    match (cached_id, full_signature) {
        (None, Some(sig)) => {
            w.write_varint(0); // -1 + 1 => FULL_SIGNATURE
            w.write_raw(sig);
        }
        (Some(id), None) => {
            w.write_varint(id + 1);
        }
        _ => {
            w.write_varint(1); // id 0
        }
    }
    w.into_bytes()
}

/// `ClientboundPlayerChatPacket` (`minecraft:player_chat`).
pub fn encode_play_player_chat(
    global_index: i32,
    sender: Uuid,
    index: i32,
    signature: Option<&[u8; 256]>,
    content: &str,
    timestamp_secs: i64,
    timestamp_nanos: i32,
    salt: i64,
    unsigned_content: Option<&str>,
    chat_type_registry_id: i32,
    sender_name: &str,
    target_name: Option<&str>,
) -> Result<Vec<u8>, ProtoError> {
    let mut w = PacketWriter::with_capacity(128 + content.len());
    w.write_varint(packet_ids::play::clientbound::PLAYER_CHAT);
    w.write_varint(global_index);
    w.write_uuid(sender);
    w.write_varint(index);
    match signature {
        Some(sig) => {
            w.write_bool(true);
            w.write_raw(sig);
        }
        None => w.write_bool(false),
    }
    // SignedMessageBody.Packed
    w.write_string(content);
    // ByteBufCodecs.INSTANT = epochSecond * 1000? No: writeInstant writes i64 epochMilli!
    let epoch_millis = timestamp_secs
        .saturating_mul(1000)
        .saturating_add((timestamp_nanos / 1_000_000) as i64);
    w.write_i64(epoch_millis);
    w.write_i64(salt);
    w.write_varint(0); // LastSeenMessages.Packed entries count = 0
    // Optional<Component> unsignedContent
    match unsigned_content {
        Some(uc) => {
            w.write_bool(true);
            w.write_nbt_network(&text_component(uc))?;
        }
        None => w.write_bool(false),
    }
    // FilterMask.PASS_THROUGH = 0
    w.write_varint(0);
    // ChatType.Bound: Holder<ChatType> + name + Optional<targetName>
    w.write_varint(chat_type_registry_id + 1);
    w.write_nbt_network(&text_component(sender_name))?;
    match target_name {
        Some(tn) => {
            w.write_bool(true);
            w.write_nbt_network(&text_component(tn))?;
        }
        None => w.write_bool(false),
    }
    Ok(w.into_bytes())
}

/// `RemoteDebugSampleType` ordinal (`TICK_TIME = 0`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum DebugSampleType {
    TickTime = 0,
}

/// `ClientboundDebugSamplePacket` (`minecraft:debug_sample`).
pub fn encode_play_debug_sample(sample: &[i64], sample_type: DebugSampleType) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16 + sample.len() * 8);
    w.write_varint(packet_ids::play::clientbound::DEBUG_SAMPLE);
    w.write_long_array(sample);
    w.write_varint(sample_type as i32);
    w.into_bytes()
}

/// Predefined `minecraft:debug_subscription` payload variants for testing/telemetry.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DebugSubValue {
    /// Registry ID 10 (`minecraft:village_sections` -> `Unit`, empty value payload)
    VillageSections(bool),
    /// Registry ID 14 (`minecraft:neighbor_updates` -> `BlockPos`)
    NeighborUpdates(Option<BlockPos>),
}

fn write_debug_subscription_update(w: &mut PacketWriter, val: DebugSubValue) {
    match val {
        DebugSubValue::VillageSections(present) => {
            w.write_varint(10);
            w.write_bool(present);
        }
        DebugSubValue::NeighborUpdates(opt_pos) => {
            w.write_varint(14);
            match opt_pos {
                Some(bp) => {
                    w.write_bool(true);
                    w.write_block_pos(bp);
                }
                None => w.write_bool(false),
            }
        }
    }
}

/// `ClientboundDebugBlockValuePacket` (`minecraft:debug_block_value`).
pub fn encode_play_debug_block_value(pos: BlockPos, update: DebugSubValue) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(24);
    w.write_varint(packet_ids::play::clientbound::DEBUG_BLOCK_VALUE);
    w.write_block_pos(pos);
    write_debug_subscription_update(&mut w, update);
    w.into_bytes()
}

/// `ClientboundDebugChunkValuePacket` (`minecraft:debug_chunk_value`).
pub fn encode_play_debug_chunk_value(chunk_x: i32, chunk_z: i32, update: DebugSubValue) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(24);
    w.write_varint(packet_ids::play::clientbound::DEBUG_CHUNK_VALUE);
    let packed = ((chunk_x as u32) as i64) | (((chunk_z as u32) as i64) << 32);
    w.write_i64(packed);
    write_debug_subscription_update(&mut w, update);
    w.into_bytes()
}

/// `ClientboundDebugEntityValuePacket` (`minecraft:debug_entity_value`).
pub fn encode_play_debug_entity_value(entity_id: i32, update: DebugSubValue) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(24);
    w.write_varint(packet_ids::play::clientbound::DEBUG_ENTITY_VALUE);
    w.write_varint(entity_id);
    write_debug_subscription_update(&mut w, update);
    w.into_bytes()
}

/// `ClientboundDebugEventPacket` (`minecraft:debug_event`, `neighbor_updates` = subscription 14).
pub fn encode_play_debug_event_neighbor_update(pos: BlockPos) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16);
    w.write_varint(packet_ids::play::clientbound::DEBUG_EVENT);
    w.write_varint(14);
    w.write_block_pos(pos);
    w.into_bytes()
}

/// Operation for `ClientboundTrackedWaypointPacket`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum WaypointOperation {
    Track = 0,
    Untrack = 1,
    Update = 2,
}

/// Payload variant for `TrackedWaypoint`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum WaypointPayload {
    Empty,
    Vec3i(i32, i32, i32),
    Chunk(i32, i32),
    Azimuth(f32),
}

/// `ClientboundTrackedWaypointPacket` (`minecraft:waypoint`).
pub fn encode_play_waypoint(
    op: WaypointOperation,
    identifier_uuid: Uuid,
    style_asset: &str,
    rgb_color: Option<(u8, u8, u8)>,
    payload: WaypointPayload,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(48 + style_asset.len());
    w.write_varint(packet_ids::play::clientbound::WAYPOINT);
    w.write_varint(op as i32);
    // Either<UUID, String> -> Left(UUID)
    w.write_bool(true);
    w.write_uuid(identifier_uuid);
    // Waypoint.Icon
    w.write_string(style_asset);
    match rgb_color {
        Some((r, g, b)) => {
            w.write_bool(true);
            w.write_u8(r);
            w.write_u8(g);
            w.write_u8(b);
        }
        None => w.write_bool(false),
    }
    // TrackedWaypoint.Type + contents
    match payload {
        WaypointPayload::Empty => w.write_varint(0),
        WaypointPayload::Vec3i(x, y, z) => {
            w.write_varint(1);
            w.write_varint(x);
            w.write_varint(y);
            w.write_varint(z);
        }
        WaypointPayload::Chunk(cx, cz) => {
            w.write_varint(2);
            let packed = ((cx as u32) as i64) | (((cz as u32) as i64) << 32);
            w.write_i64(packed);
        }
        WaypointPayload::Azimuth(angle) => {
            w.write_varint(3);
            w.write_f32(angle);
        }
    }
    w.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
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

    #[test]
    fn diff_all_extra7_protocol_777_packets_against_java_oracle() {
        let uid = Uuid::from_u128(0x01020304_0506_4708_890a_0b0c0d0e0f10);

        // Login Clientbound + Serverbound
        assert_oracle_roundtrip(
            "login",
            "clientbound",
            "minecraft:cookie_request",
            &encode_login_cookie_request("siliconmc:token"),
        );
        // Note: Java DiscardedQueryPayload discards read bytes cleanly; verify roundtrip on empty payload
        assert_oracle_roundtrip(
            "login",
            "clientbound",
            "minecraft:custom_query",
            &encode_login_custom_query(7, "siliconmc:auth", &[]),
        );
        assert_oracle_roundtrip(
            "login",
            "serverbound",
            "minecraft:cookie_response",
            &encode_sb_login_cookie_response("siliconmc:token", Some(b"ok")),
        );
        let l_cqa = encode_sb_login_custom_query_answer(7, Some(&[]));
        assert_oracle_roundtrip("login", "serverbound", "minecraft:custom_query_answer", &l_cqa);
        assert!(matches!(
            decode_login_extra_serverbound(packet_ids::login::serverbound::COOKIE_RESPONSE, &encode_sb_login_cookie_response("k", Some(b"v"))[1..]).unwrap(),
            Some(LoginExtraServerbound::CookieResponse(cr)) if cr.key == "k" && cr.payload.as_deref() == Some(b"v")
        ));

        // Configuration Clientbound
        assert_oracle_roundtrip(
            "configuration",
            "clientbound",
            "minecraft:cookie_request",
            &encode_config_cookie_request("siliconmc:cfg"),
        );
        assert_oracle_roundtrip(
            "configuration",
            "clientbound",
            "minecraft:disconnect",
            &encode_config_disconnect("Maintenance").unwrap(),
        );
        assert_oracle_roundtrip(
            "configuration",
            "clientbound",
            "minecraft:keep_alive",
            &encode_config_keep_alive(4242),
        );
        assert_oracle_roundtrip(
            "configuration",
            "clientbound",
            "minecraft:ping",
            &encode_config_ping(-9),
        );
        assert_oracle_roundtrip(
            "configuration",
            "clientbound",
            "minecraft:reset_chat",
            &encode_config_reset_chat(),
        );
        assert_oracle_roundtrip(
            "configuration",
            "clientbound",
            "minecraft:resource_pack_pop",
            &encode_config_resource_pack_pop(Some(uid)),
        );
        assert_oracle_roundtrip(
            "configuration",
            "clientbound",
            "minecraft:resource_pack_push",
            &encode_config_resource_pack_push(uid, "https://example.com/pack.zip", "0123456789abcdef", false, Some("Pack")).unwrap(),
        );
        assert_oracle_roundtrip(
            "configuration",
            "clientbound",
            "minecraft:post_effects",
            &encode_config_post_effects(&["minecraft:blur"]),
        );
        assert_oracle_roundtrip(
            "configuration",
            "clientbound",
            "minecraft:store_cookie",
            &encode_config_store_cookie("siliconmc:cfg", b"123"),
        );
        assert_oracle_roundtrip(
            "configuration",
            "clientbound",
            "minecraft:transfer",
            &encode_config_transfer("play.example.com", 25565),
        );
        assert_oracle_roundtrip(
            "configuration",
            "clientbound",
            "minecraft:custom_report_details",
            &encode_config_custom_report_details(&[("engine", "SiliconMC")]),
        );
        assert_oracle_roundtrip(
            "configuration",
            "clientbound",
            "minecraft:server_links",
            &encode_config_server_links(&[(ServerLinkLabel::Known(0), "https://example.com")]).unwrap(),
        );
        assert_oracle_roundtrip(
            "configuration",
            "clientbound",
            "minecraft:clear_dialog",
            &encode_config_clear_dialog(),
        );
        assert_oracle_roundtrip(
            "configuration",
            "clientbound",
            "minecraft:show_dialog",
            &encode_config_show_dialog(&notice_dialog_nbt("Welcome")).unwrap(),
        );
        assert_oracle_roundtrip(
            "configuration",
            "clientbound",
            "minecraft:code_of_conduct",
            &encode_config_code_of_conduct("Be kind and build cool things."),
        );

        // Configuration Serverbound
        assert_oracle_roundtrip(
            "configuration",
            "serverbound",
            "minecraft:cookie_response",
            &encode_sb_config_cookie_response("siliconmc:cfg", None),
        );
        assert_oracle_roundtrip(
            "configuration",
            "serverbound",
            "minecraft:resource_pack",
            &encode_sb_config_resource_pack(uid, ResourcePackAction::SuccessfullyLoaded),
        );
        assert_oracle_roundtrip(
            "configuration",
            "serverbound",
            "minecraft:custom_click_action",
            &encode_sb_config_custom_click_action("siliconmc:agree", Some(&NbtTag::Int(1))).unwrap(),
        );
        assert_oracle_roundtrip(
            "configuration",
            "serverbound",
            "minecraft:accept_code_of_conduct",
            &encode_sb_config_accept_code_of_conduct(),
        );

        // Play Clientbound (remaining 12)
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:add_transient_block",
            &encode_play_add_transient_block(BlockPos::new(1, 64, 2), 1),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:game_test_highlight_pos",
            &encode_play_game_test_highlight_pos(BlockPos::new(10, 64, 10), BlockPos::new(0, 1, 0)),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:test_instance_block_status",
            &encode_play_test_instance_block_status("Running", Some((5, 5, 5))).unwrap(),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:show_dialog",
            &encode_play_show_dialog(&notice_dialog_nbt("Rules")).unwrap(),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:delete_chat",
            &encode_play_delete_chat(Some(3), None),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:player_chat",
            &encode_play_player_chat(
                1,
                uid,
                0,
                None,
                "Hello world",
                1_700_000_000,
                0,
                99,
                None,
                0,
                "Steve",
                None,
            )
            .unwrap(),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:debug_sample",
            &encode_play_debug_sample(&[1000, 1200], DebugSampleType::TickTime),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:debug/block_value",
            &encode_play_debug_block_value(
                BlockPos::new(2, 65, -3),
                DebugSubValue::NeighborUpdates(Some(BlockPos::new(2, 66, -3))),
            ),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:debug/chunk_value",
            &encode_play_debug_chunk_value(1, -2, DebugSubValue::VillageSections(true)),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:debug/entity_value",
            &encode_play_debug_entity_value(
                42,
                DebugSubValue::NeighborUpdates(None),
            ),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:debug/event",
            &encode_play_debug_event_neighbor_update(BlockPos::new(4, 64, 4)),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:waypoint",
            &encode_play_waypoint(
                WaypointOperation::Track,
                uid,
                "minecraft:default",
                Some((255, 128, 0)),
                WaypointPayload::Vec3i(100, 64, -50),
            ),
        );
    }
}
