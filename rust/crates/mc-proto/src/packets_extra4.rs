//! Fourth batch of Minecraft 26.3 (Protocol 777) Play-phase packet encoders and decoders.
//!
//! Verified directly against the decompiled Java 26.3 `net.minecraft.network.protocol.game.*`
//! and `net.minecraft.network.protocol.ping.*` `STREAM_CODEC` definitions, and tested against
//! live Java 26.3 `OracleMain`.

use crate::{PacketReader, PacketWriter, ProtoError, write_item_stack_network};
use mc_data::packet_ids;
use mc_math::{BlockPos, Vec3};
use mc_nbt::{NbtCompound, NbtTag};
use mc_world::ItemStack;
use uuid::Uuid;

// ======================== Clientbound Packets ========================

/// `AttributeModifier.Operation` ordinals for `ClientboundUpdateAttributesPacket`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum AttributeOperation {
    AddValue = 0,
    AddMultipliedBase = 1,
    AddMultipliedTotal = 2,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AttributeModifierWire {
    pub id: String,
    pub amount: f64,
    pub operation: AttributeOperation,
}

#[derive(Debug, Clone, PartialEq)]
pub struct AttributeSnapshotWire {
    pub attribute_id: i32,
    pub base: f64,
    pub modifiers: Vec<AttributeModifierWire>,
}

/// `ClientboundGameRuleValuesPacket` (`minecraft:game_rule_values`).
pub fn encode_play_game_rule_values(values: &[(&str, &str)]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16 + values.len() * 32);
    w.write_varint(packet_ids::play::clientbound::GAME_RULE_VALUES);
    w.write_varint(values.len() as i32);
    for &(key, val) in values {
        w.write_string(key);
        w.write_string(val);
    }
    w.into_bytes()
}

/// Pack `(section_x, section_y, section_z)` matching Minecraft `SectionPos.asLong()`.
#[inline]
pub fn pack_section_pos(sx: i32, sy: i32, sz: i32) -> i64 {
    (((sx as i64) & 0x3F_FFFF) << 42)
        | (((sz as i64) & 0x3F_FFFF) << 20)
        | ((sy as i64) & 0xF_FFFF)
}

/// Pack section-local `(x, y, z)` (`0..16`) matching `SectionPos.sectionRelativePos`.
#[inline]
pub fn pack_section_local(lx: u8, ly: u8, lz: u8) -> u16 {
    (((lx as u16) & 15) << 8) | (((lz as u16) & 15) << 4) | ((ly as u16) & 15)
}

/// `ClientboundSectionBlocksUpdatePacket` (`minecraft:section_blocks_update`).
pub fn encode_play_section_blocks_update(
    section_x: i32,
    section_y: i32,
    section_z: i32,
    changes: &[(u16, u32)],
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16 + changes.len() * 6);
    w.write_varint(packet_ids::play::clientbound::SECTION_BLOCKS_UPDATE);
    w.write_i64(pack_section_pos(section_x, section_y, section_z));
    w.write_varint(changes.len() as i32);
    for &(local_pos, state_id) in changes {
        let packed = ((state_id as i64) << 12) | ((local_pos as i64) & 4095);
        w.write_varlong(packed);
    }
    w.into_bytes()
}

/// `ClientboundUpdateAttributesPacket` (`minecraft:update_attributes`).
pub fn encode_play_update_attributes(entity_id: i32, attrs: &[AttributeSnapshotWire]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16 + attrs.len() * 24);
    w.write_varint(packet_ids::play::clientbound::UPDATE_ATTRIBUTES);
    w.write_varint(entity_id);
    w.write_varint(attrs.len() as i32);
    for a in attrs {
        w.write_varint(a.attribute_id);
        w.write_f64(a.base);
        w.write_varint(a.modifiers.len() as i32);
        for m in &a.modifiers {
            w.write_string(&m.id);
            w.write_f64(m.amount);
            w.write_varint(m.operation as i32);
        }
    }
    w.into_bytes()
}

/// `ClientboundBlockDestructionPacket` (`minecraft:block_destruction`).
pub fn encode_play_block_destruction(breaker_id: i32, pos: BlockPos, progress: u8) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16);
    w.write_varint(packet_ids::play::clientbound::BLOCK_DESTRUCTION);
    w.write_varint(breaker_id);
    w.write_block_pos(pos);
    w.write_u8(progress);
    w.into_bytes()
}

/// `ClientboundMoveVehiclePacket` (`minecraft:move_vehicle`).
pub fn encode_play_move_vehicle(pos: Vec3, yaw: f32, pitch: f32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(36);
    w.write_varint(packet_ids::play::clientbound::MOVE_VEHICLE);
    w.write_vec3(pos);
    w.write_f32(yaw);
    w.write_f32(pitch);
    w.into_bytes()
}

/// `ClientboundPongResponsePacket` (`minecraft:pong_response` in Play state).
pub fn encode_play_pong_response(time: i64) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(12);
    w.write_varint(packet_ids::play::clientbound::PONG_RESPONSE);
    w.write_i64(time);
    w.into_bytes()
}

/// `ClientboundSetCursorItemPacket` (`minecraft:set_cursor_item`).
pub fn encode_play_set_cursor_item(item: &ItemStack) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16);
    w.write_varint(packet_ids::play::clientbound::SET_CURSOR_ITEM);
    write_item_stack_network(&mut w, item);
    w.into_bytes()
}

/// `ClientboundSetPlayerInventoryPacket` (`minecraft:set_player_inventory`).
pub fn encode_play_set_player_inventory(slot: i32, item: &ItemStack) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16);
    w.write_varint(packet_ids::play::clientbound::SET_PLAYER_INVENTORY);
    w.write_varint(slot);
    write_item_stack_network(&mut w, item);
    w.into_bytes()
}

/// `ClientboundTagQueryPacket` (`minecraft:tag_query`).
pub fn encode_play_tag_query(
    transaction_id: i32,
    tag: Option<&NbtCompound>,
) -> Result<Vec<u8>, ProtoError> {
    let mut w = PacketWriter::with_capacity(32);
    w.write_varint(packet_ids::play::clientbound::TAG_QUERY);
    w.write_varint(transaction_id);
    match tag {
        Some(c) => w.write_nbt_network(&NbtTag::Compound(c.clone()))?,
        None => w.write_u8(0),
    }
    Ok(w.into_bytes())
}

// ======================== Serverbound Packets ========================

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PlayExtra4Serverbound {
    ChangeGameMode {
        gamemode: i32,
    },
    SetGameRule {
        entries: Vec<(String, String)>,
    },
    ClientInformation {
        locale: String,
        view_distance: i8,
        chat_mode: i32,
        chat_colors: bool,
        model_parts: u8,
        main_hand: i32,
        text_filtering: bool,
        allow_listing: bool,
        particle_status: i32,
    },
    PlayerLoaded,
    PingRequest {
        time: i64,
    },
    ContainerSlotStateChanged {
        slot_id: i32,
        container_id: i32,
        new_state: bool,
    },
    BundleItemSelected {
        slot_id: i32,
        selected_item_index: i32,
    },
    BlockEntityTagQuery {
        transaction_id: i32,
        pos: BlockPos,
    },
    EntityTagQuery {
        transaction_id: i32,
        entity_id: i32,
    },
    TeleportToEntity {
        uuid: Uuid,
    },
    SetJigsawBlock {
        pos: BlockPos,
        name: String,
        target: String,
        pool: String,
        final_state: String,
        joint: String,
        selection_priority: i32,
        placement_priority: i32,
    },
}

pub fn decode_play_extra4_serverbound(
    packet_id: i32,
    body: &[u8],
) -> Result<Option<PlayExtra4Serverbound>, ProtoError> {
    let mut r = PacketReader::new(body);
    match packet_id {
        packet_ids::play::serverbound::CHANGE_GAME_MODE => Ok(Some(
            PlayExtra4Serverbound::ChangeGameMode {
                gamemode: r.read_varint()?,
            },
        )),
        packet_ids::play::serverbound::SET_GAME_RULE => {
            let count = r.read_varint()?;
            if count < 0 {
                return Err(ProtoError::NegativeLength(count));
            }
            let mut entries = Vec::with_capacity((count as usize).min(256));
            for _ in 0..count {
                let key = r.read_string(32767)?;
                let val = r.read_string(32767)?;
                entries.push((key, val));
            }
            Ok(Some(PlayExtra4Serverbound::SetGameRule { entries }))
        }
        packet_ids::play::serverbound::CLIENT_INFORMATION => Ok(Some(
            PlayExtra4Serverbound::ClientInformation {
                locale: r.read_string(16)?,
                view_distance: r.read_i8()?,
                chat_mode: r.read_varint()?,
                chat_colors: r.read_bool()?,
                model_parts: r.read_u8()?,
                main_hand: r.read_varint()?,
                text_filtering: r.read_bool()?,
                allow_listing: r.read_bool()?,
                particle_status: r.read_varint()?,
            },
        )),
        packet_ids::play::serverbound::PLAYER_LOADED => {
            Ok(Some(PlayExtra4Serverbound::PlayerLoaded))
        }
        packet_ids::play::serverbound::PING_REQUEST => Ok(Some(
            PlayExtra4Serverbound::PingRequest {
                time: r.read_i64()?,
            },
        )),
        packet_ids::play::serverbound::CONTAINER_SLOT_STATE_CHANGED => Ok(Some(
            PlayExtra4Serverbound::ContainerSlotStateChanged {
                slot_id: r.read_varint()?,
                container_id: r.read_varint()?,
                new_state: r.read_bool()?,
            },
        )),
        packet_ids::play::serverbound::BUNDLE_ITEM_SELECTED => Ok(Some(
            PlayExtra4Serverbound::BundleItemSelected {
                slot_id: r.read_varint()?,
                selected_item_index: r.read_varint()?,
            },
        )),
        packet_ids::play::serverbound::BLOCK_ENTITY_TAG_QUERY => Ok(Some(
            PlayExtra4Serverbound::BlockEntityTagQuery {
                transaction_id: r.read_varint()?,
                pos: r.read_block_pos()?,
            },
        )),
        packet_ids::play::serverbound::ENTITY_TAG_QUERY => Ok(Some(
            PlayExtra4Serverbound::EntityTagQuery {
                transaction_id: r.read_varint()?,
                entity_id: r.read_varint()?,
            },
        )),
        packet_ids::play::serverbound::TELEPORT_TO_ENTITY => Ok(Some(
            PlayExtra4Serverbound::TeleportToEntity {
                uuid: r.read_uuid()?,
            },
        )),
        packet_ids::play::serverbound::SET_JIGSAW_BLOCK => Ok(Some(
            PlayExtra4Serverbound::SetJigsawBlock {
                pos: r.read_block_pos()?,
                name: r.read_string(32767)?,
                target: r.read_string(32767)?,
                pool: r.read_string(32767)?,
                final_state: r.read_string(32767)?,
                joint: r.read_string(32767)?,
                selection_priority: r.read_varint()?,
                placement_priority: r.read_varint()?,
            },
        )),
        _ => Ok(None),
    }
}

pub fn encode_sb_change_game_mode(gamemode: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(4);
    w.write_varint(packet_ids::play::serverbound::CHANGE_GAME_MODE);
    w.write_varint(gamemode);
    w.into_bytes()
}

pub fn encode_sb_set_game_rule(entries: &[(&str, &str)]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16 + entries.len() * 32);
    w.write_varint(packet_ids::play::serverbound::SET_GAME_RULE);
    w.write_varint(entries.len() as i32);
    for &(k, v) in entries {
        w.write_string(k);
        w.write_string(v);
    }
    w.into_bytes()
}

pub fn encode_sb_play_client_information(locale: &str, view_distance: i8) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(32);
    w.write_varint(packet_ids::play::serverbound::CLIENT_INFORMATION);
    w.write_string(locale);
    w.write_i8(view_distance);
    w.write_varint(0); // chat mode full
    w.write_bool(true); // chat colors
    w.write_u8(0x7F); // all skin parts
    w.write_varint(1); // right main hand
    w.write_bool(false); // text filtering
    w.write_bool(true); // allow listing
    w.write_varint(0); // particle status all
    w.into_bytes()
}

pub fn encode_sb_player_loaded() -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(4);
    w.write_varint(packet_ids::play::serverbound::PLAYER_LOADED);
    w.into_bytes()
}

pub fn encode_sb_play_ping_request(time: i64) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(12);
    w.write_varint(packet_ids::play::serverbound::PING_REQUEST);
    w.write_i64(time);
    w.into_bytes()
}

pub fn encode_sb_container_slot_state_changed(
    slot_id: i32,
    container_id: i32,
    new_state: bool,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(10);
    w.write_varint(packet_ids::play::serverbound::CONTAINER_SLOT_STATE_CHANGED);
    w.write_varint(slot_id);
    w.write_varint(container_id);
    w.write_bool(new_state);
    w.into_bytes()
}

pub fn encode_sb_bundle_item_selected(slot_id: i32, selected_item_index: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(10);
    w.write_varint(packet_ids::play::serverbound::BUNDLE_ITEM_SELECTED);
    w.write_varint(slot_id);
    w.write_varint(selected_item_index);
    w.into_bytes()
}

pub fn encode_sb_block_entity_tag_query(transaction_id: i32, pos: BlockPos) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(14);
    w.write_varint(packet_ids::play::serverbound::BLOCK_ENTITY_TAG_QUERY);
    w.write_varint(transaction_id);
    w.write_block_pos(pos);
    w.into_bytes()
}

pub fn encode_sb_entity_tag_query(transaction_id: i32, entity_id: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(10);
    w.write_varint(packet_ids::play::serverbound::ENTITY_TAG_QUERY);
    w.write_varint(transaction_id);
    w.write_varint(entity_id);
    w.into_bytes()
}

pub fn encode_sb_teleport_to_entity(uuid: Uuid) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(20);
    w.write_varint(packet_ids::play::serverbound::TELEPORT_TO_ENTITY);
    w.write_uuid(uuid);
    w.into_bytes()
}

pub fn encode_sb_set_jigsaw_block(
    pos: BlockPos,
    name: &str,
    target: &str,
    pool: &str,
    final_state: &str,
    joint: &str,
    selection_priority: i32,
    placement_priority: i32,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(64);
    w.write_varint(packet_ids::play::serverbound::SET_JIGSAW_BLOCK);
    w.write_block_pos(pos);
    w.write_string(name);
    w.write_string(target);
    w.write_string(pool);
    w.write_string(final_state);
    w.write_string(joint);
    w.write_varint(selection_priority);
    w.write_varint(placement_priority);
    w.into_bytes()
}

#[cfg(test)]
mod tests {
    use super::*;
    use mc_data::static_registry_protocol_id;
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

    fn decode_frame(bytes: &[u8]) -> Result<Option<PlayExtra4Serverbound>, ProtoError> {
        let mut r = PacketReader::new(bytes);
        let id = r.read_varint()?;
        let body = r.read_bytes(r.remaining())?;
        decode_play_extra4_serverbound(id, body)
    }

    #[test]
    fn diff_all_extra4_protocol_777_packets_against_java_oracle() {
        let gr_pkt = encode_play_game_rule_values(&[("minecraft:keep_inventory", "true")]);
        assert_oracle_roundtrip("play", "clientbound", "minecraft:game_rule_values", &gr_pkt);

        let stone_id = mc_data::default_state_id("minecraft:stone").unwrap().0;
        let sec_pkt = encode_play_section_blocks_update(
            1,
            4,
            -2,
            &[(pack_section_local(3, 5, 7), stone_id)],
        );
        assert_oracle_roundtrip("play", "clientbound", "minecraft:section_blocks_update", &sec_pkt);

        let max_hp = static_registry_protocol_id("minecraft:attribute", "minecraft:max_health")
            .unwrap_or(17);
        let attr_pkt = encode_play_update_attributes(
            9,
            &[AttributeSnapshotWire {
                attribute_id: max_hp,
                base: 20.0,
                modifiers: vec![AttributeModifierWire {
                    id: "siliconmc:boost".into(),
                    amount: 4.0,
                    operation: AttributeOperation::AddValue,
                }],
            }],
        );
        assert_oracle_roundtrip("play", "clientbound", "minecraft:update_attributes", &attr_pkt);

        let blk_dest = encode_play_block_destruction(4, BlockPos::new(10, 65, -20), 6);
        assert_oracle_roundtrip("play", "clientbound", "minecraft:block_destruction", &blk_dest);

        let mv_veh = encode_play_move_vehicle(Vec3::new(12.5, 64.0, -4.25), 90.0, 15.0);
        assert_oracle_roundtrip("play", "clientbound", "minecraft:move_vehicle", &mv_veh);

        let pong = encode_play_pong_response(987654321);
        assert_oracle_roundtrip("play", "clientbound", "minecraft:pong_response", &pong);

        let diamond = ItemStack::from_name("minecraft:diamond", 3).unwrap();
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:set_cursor_item",
            &encode_play_set_cursor_item(&diamond),
        );
        assert_oracle_roundtrip(
            "play",
            "clientbound",
            "minecraft:set_player_inventory",
            &encode_play_set_player_inventory(0, &diamond),
        );

        let mut c = NbtCompound::new();
        c.insert("CustomTag", NbtTag::Int(42));
        let tag_q = encode_play_tag_query(11, Some(&c)).unwrap();
        assert_oracle_roundtrip("play", "clientbound", "minecraft:tag_query", &tag_q);

        // Serverbound
        let sb_gm = encode_sb_change_game_mode(1);
        assert_oracle_roundtrip("play", "serverbound", "minecraft:change_game_mode", &sb_gm);
        assert_eq!(decode_frame(&sb_gm).unwrap(), Some(PlayExtra4Serverbound::ChangeGameMode { gamemode: 1 }));

        let sb_gr = encode_sb_set_game_rule(&[("minecraft:do_daylight_cycle", "false")]);
        assert_oracle_roundtrip("play", "serverbound", "minecraft:set_game_rule", &sb_gr);
        assert_eq!(
            decode_frame(&sb_gr).unwrap(),
            Some(PlayExtra4Serverbound::SetGameRule {
                entries: vec![("minecraft:do_daylight_cycle".into(), "false".into())]
            })
        );

        let sb_ci = encode_sb_play_client_information("en_us", 10);
        assert_oracle_roundtrip("play", "serverbound", "minecraft:client_information", &sb_ci);
        assert!(matches!(
            decode_frame(&sb_ci).unwrap(),
            Some(PlayExtra4Serverbound::ClientInformation { view_distance: 10, .. })
        ));

        let sb_pl = encode_sb_player_loaded();
        assert_oracle_roundtrip("play", "serverbound", "minecraft:player_loaded", &sb_pl);
        assert_eq!(decode_frame(&sb_pl).unwrap(), Some(PlayExtra4Serverbound::PlayerLoaded));

        let sb_pr = encode_sb_play_ping_request(123456);
        assert_oracle_roundtrip("play", "serverbound", "minecraft:ping_request", &sb_pr);
        assert_eq!(decode_frame(&sb_pr).unwrap(), Some(PlayExtra4Serverbound::PingRequest { time: 123456 }));

        let sb_cs = encode_sb_container_slot_state_changed(2, 1, true);
        assert_oracle_roundtrip(
            "play",
            "serverbound",
            "minecraft:container_slot_state_changed",
            &sb_cs,
        );
        assert_eq!(
            decode_frame(&sb_cs).unwrap(),
            Some(PlayExtra4Serverbound::ContainerSlotStateChanged {
                slot_id: 2,
                container_id: 1,
                new_state: true,
            })
        );

        let sb_bi = encode_sb_bundle_item_selected(36, 1);
        assert_oracle_roundtrip("play", "serverbound", "minecraft:bundle_item_selected", &sb_bi);
        assert_eq!(
            decode_frame(&sb_bi).unwrap(),
            Some(PlayExtra4Serverbound::BundleItemSelected {
                slot_id: 36,
                selected_item_index: 1,
            })
        );

        let sb_bq = encode_sb_block_entity_tag_query(5, BlockPos::new(1, 64, 2));
        assert_oracle_roundtrip("play", "serverbound", "minecraft:block_entity_tag_query", &sb_bq);
        assert_eq!(
            decode_frame(&sb_bq).unwrap(),
            Some(PlayExtra4Serverbound::BlockEntityTagQuery {
                transaction_id: 5,
                pos: BlockPos::new(1, 64, 2),
            })
        );

        let sb_eq = encode_sb_entity_tag_query(6, 77);
        assert_oracle_roundtrip("play", "serverbound", "minecraft:entity_tag_query", &sb_eq);
        assert_eq!(
            decode_frame(&sb_eq).unwrap(),
            Some(PlayExtra4Serverbound::EntityTagQuery {
                transaction_id: 6,
                entity_id: 77,
            })
        );

        let tuuid = Uuid::from_u128(0x11223344_5566_7788_99aa_bbccddeeff00);
        let sb_tp = encode_sb_teleport_to_entity(tuuid);
        assert_oracle_roundtrip("play", "serverbound", "minecraft:teleport_to_entity", &sb_tp);
        assert_eq!(
            decode_frame(&sb_tp).unwrap(),
            Some(PlayExtra4Serverbound::TeleportToEntity { uuid: tuuid })
        );

        let sb_jg = encode_sb_set_jigsaw_block(
            BlockPos::new(4, 70, -8),
            "minecraft:bottom",
            "minecraft:street",
            "minecraft:village/plains/streets",
            "minecraft:air",
            "aligned",
            0,
            1,
        );
        assert_oracle_roundtrip("play", "serverbound", "minecraft:set_jigsaw_block", &sb_jg);
        assert!(matches!(
            decode_frame(&sb_jg).unwrap(),
            Some(PlayExtra4Serverbound::SetJigsawBlock { placement_priority: 1, .. })
        ));
    }
}
