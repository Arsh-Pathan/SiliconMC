//! Sixth batch of Minecraft 26.3 (Protocol 777) Play-phase packet encoders and decoders.
//!
//! Covers Play-state `CustomPayload` (`minecraft:brand`), `UpdateTags`, `ChunksBiomes`,
//! `MoveMinecartAlongTrack`, `MapItemData`, `DisguisedChat`, `CustomChatCompletions`,
//! `CustomReportDetails`, `ServerLinks`, `PostEffects`, `ClearDialog`, and remaining
//! serverbound Play packets (`CustomPayload`, `CustomClickAction`, `SetTestBlock`,
//! `DebugSubscriptionRequest`, `ChatSessionUpdate`).

use crate::{PacketReader, PacketWriter, ProtoError, text_component};
use mc_data::packet_ids;
use mc_math::{BlockPos, Vec3};
use mc_nbt::NbtTag;

#[derive(Debug, Clone, PartialEq)]
pub struct MinecartStepWire {
    pub pos: Vec3,
    pub movement: Vec3,
    pub yaw_byte: u8,
    pub pitch_byte: u8,
    pub weight: f32,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapDecorationWire {
    pub type_id: i32,
    pub x: i8,
    pub y: i8,
    pub rot: i8,
    pub name: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapPatchWire {
    pub start_x: u8,
    pub start_y: u8,
    pub width: u8,
    pub height: u8,
    pub colors: Vec<u8>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(i32)]
pub enum CustomChatAction {
    Add = 0,
    Remove = 1,
    Set = 2,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ServerLinkLabel {
    Known(i32),
    Custom(String),
}

// ======================== Clientbound Packets ========================

/// `ClientboundCustomPayloadPacket` (`minecraft:custom_payload` in Play, `minecraft:brand`).
pub fn encode_play_custom_payload_brand(brand: &str) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(32 + brand.len());
    w.write_varint(packet_ids::play::clientbound::CUSTOM_PAYLOAD);
    w.write_string("minecraft:brand");
    w.write_string(brand);
    w.into_bytes()
}

/// `ClientboundCustomPayloadPacket` for arbitrary plugin/custom channels (`DiscardedPayload`).
pub fn encode_play_custom_payload(channel: &str, data: &[u8]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16 + channel.len() + data.len());
    w.write_varint(packet_ids::play::clientbound::CUSTOM_PAYLOAD);
    w.write_string(channel);
    w.write_raw(data);
    w.into_bytes()
}

/// `ClientboundUpdateTagsPacket` (`minecraft:update_tags` in Play state).
pub fn encode_play_update_tags_raw(tags_payload: &[u8]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(tags_payload.len() + 4);
    w.write_varint(packet_ids::play::clientbound::UPDATE_TAGS);
    w.write_raw(tags_payload);
    w.into_bytes()
}

/// `ClientboundChunksBiomesPacket` (`minecraft:chunks_biomes`).
pub fn encode_play_chunks_biomes(chunks: &[(i32, i32, &[u8])]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16 + chunks.len() * 64);
    w.write_varint(packet_ids::play::clientbound::CHUNKS_BIOMES);
    w.write_varint(chunks.len() as i32);
    for &(cx, cz, buf) in chunks {
        let packed = ((cx as u32) as i64) | (((cz as u32) as i64) << 32);
        w.write_i64(packed);
        w.write_byte_array(buf);
    }
    w.into_bytes()
}

/// `ClientboundMoveMinecartPacket` (`minecraft:move_minecart_along_track`).
pub fn encode_play_move_minecart_along_track(
    entity_id: i32,
    steps: &[MinecartStepWire],
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(12 + steps.len() * 54);
    w.write_varint(packet_ids::play::clientbound::MOVE_MINECART_ALONG_TRACK);
    w.write_varint(entity_id);
    w.write_varint(steps.len() as i32);
    for s in steps {
        w.write_vec3(s.pos);
        w.write_vec3(s.movement);
        w.write_u8(s.yaw_byte);
        w.write_u8(s.pitch_byte);
        w.write_f32(s.weight);
    }
    w.into_bytes()
}

/// `ClientboundMapItemDataPacket` (`minecraft:map_item_data`).
pub fn encode_play_map_item_data(
    map_id: i32,
    scale: u8,
    locked: bool,
    decorations: Option<&[MapDecorationWire]>,
    patch: Option<&MapPatchWire>,
) -> Result<Vec<u8>, ProtoError> {
    let mut w = PacketWriter::with_capacity(32);
    w.write_varint(packet_ids::play::clientbound::MAP_ITEM_DATA);
    w.write_varint(map_id);
    w.write_u8(scale);
    w.write_bool(locked);
    match decorations {
        Some(decs) => {
            w.write_bool(true);
            w.write_varint(decs.len() as i32);
            for d in decs {
                w.write_varint(d.type_id);
                w.write_i8(d.x);
                w.write_i8(d.y);
                w.write_i8(d.rot);
                match &d.name {
                    Some(n) => {
                        w.write_bool(true);
                        w.write_nbt_network(&text_component(n))?;
                    }
                    None => w.write_bool(false),
                }
            }
        }
        None => w.write_bool(false),
    }
    match patch {
        Some(p) if p.width > 0 && p.height > 0 => {
            w.write_u8(p.width);
            w.write_u8(p.height);
            w.write_u8(p.start_x);
            w.write_u8(p.start_y);
            w.write_byte_array(&p.colors);
        }
        _ => w.write_u8(0),
    }
    Ok(w.into_bytes())
}

/// `ClientboundDisguisedChatPacket` (`minecraft:disguised_chat`).
pub fn encode_play_disguised_chat(
    message: &str,
    chat_type_id: i32,
    sender_name: &str,
    target_name: Option<&str>,
) -> Result<Vec<u8>, ProtoError> {
    let mut w = PacketWriter::with_capacity(64 + message.len() + sender_name.len());
    w.write_varint(packet_ids::play::clientbound::DISGUISED_CHAT);
    w.write_nbt_network(&text_component(message))?;
    w.write_varint(chat_type_id + 1);
    w.write_nbt_network(&text_component(sender_name))?;
    match target_name {
        Some(t) => {
            w.write_bool(true);
            w.write_nbt_network(&text_component(t))?;
        }
        None => w.write_bool(false),
    }
    Ok(w.into_bytes())
}

/// `ClientboundCustomChatCompletionsPacket` (`minecraft:custom_chat_completions`).
pub fn encode_play_custom_chat_completions(action: CustomChatAction, entries: &[&str]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16 + entries.len() * 16);
    w.write_varint(packet_ids::play::clientbound::CUSTOM_CHAT_COMPLETIONS);
    w.write_varint(action as i32);
    w.write_varint(entries.len() as i32);
    for e in entries {
        w.write_string(e);
    }
    w.into_bytes()
}

/// `ClientboundCustomReportDetailsPacket` (`minecraft:custom_report_details`).
pub fn encode_play_custom_report_details(details: &[(&str, &str)]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16 + details.len() * 32);
    w.write_varint(packet_ids::play::clientbound::CUSTOM_REPORT_DETAILS);
    w.write_varint(details.len() as i32);
    for &(k, v) in details {
        w.write_string(k);
        w.write_string(v);
    }
    w.into_bytes()
}

/// `ClientboundServerLinksPacket` (`minecraft:server_links` in Play state).
pub fn encode_play_server_links(links: &[(ServerLinkLabel, &str)]) -> Result<Vec<u8>, ProtoError> {
    let mut w = PacketWriter::with_capacity(16 + links.len() * 32);
    w.write_varint(packet_ids::play::clientbound::SERVER_LINKS);
    w.write_varint(links.len() as i32);
    for (label, url) in links {
        match label {
            ServerLinkLabel::Known(id) => {
                w.write_bool(true);
                w.write_varint(*id);
            }
            ServerLinkLabel::Custom(txt) => {
                w.write_bool(false);
                w.write_nbt_network(&text_component(txt))?;
            }
        }
        w.write_string(url);
    }
    Ok(w.into_bytes())
}

/// `ClientboundPostEffectsPacket` (`minecraft:post_effects`).
pub fn encode_play_post_effects(effect_ids: &[&str]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(8 + effect_ids.len() * 24);
    w.write_varint(packet_ids::play::clientbound::POST_EFFECTS);
    w.write_varint(effect_ids.len() as i32);
    for e in effect_ids {
        w.write_string(e);
    }
    w.into_bytes()
}

/// `ClientboundClearDialogPacket` (`minecraft:clear_dialog`).
pub fn encode_play_clear_dialog() -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(4);
    w.write_varint(packet_ids::play::clientbound::CLEAR_DIALOG);
    w.into_bytes()
}

// ======================== Serverbound Packets ========================

#[derive(Debug, Clone, PartialEq)]
pub enum PlayExtra6Serverbound {
    CustomPayload {
        channel: String,
        data: Vec<u8>,
    },
    CustomClickAction {
        id: String,
        payload: Option<NbtTag>,
    },
    SetTestBlock {
        pos: BlockPos,
        mode: i32,
        message: String,
    },
    DebugSubscriptionRequest {
        subscription_ids: Vec<i32>,
    },
    ChatSessionUpdate {
        raw: Vec<u8>,
    },
    TestInstanceBlockAction {
        pos: BlockPos,
        action: i32,
        test: Option<String>,
        size_x: i32,
        size_y: i32,
        size_z: i32,
        rotation: i32,
        ignore_entities: bool,
        status: i32,
        error_message: Option<NbtTag>,
    },
}

pub fn decode_play_extra6_serverbound(
    packet_id: i32,
    body: &[u8],
) -> Result<Option<PlayExtra6Serverbound>, ProtoError> {
    let mut r = PacketReader::new(body);
    match packet_id {
        packet_ids::play::serverbound::CUSTOM_PAYLOAD => {
            let channel = r.read_string(32767)?;
            let data = r.read_bytes(r.remaining())?.to_vec();
            Ok(Some(PlayExtra6Serverbound::CustomPayload { channel, data }))
        }
        packet_ids::play::serverbound::CUSTOM_CLICK_ACTION => {
            let id = r.read_string(32767)?;
            let byte_len = r.read_varint()?;
            if byte_len < 0 || byte_len > 65536 {
                return Err(ProtoError::NegativeLength(byte_len));
            }
            let slice = r.read_bytes(byte_len as usize)?;
            let mut inner = PacketReader::new(slice);
            let payload = if slice.is_empty() || slice[0] == 0 {
                None
            } else {
                Some(inner.read_nbt_network()?)
            };
            Ok(Some(PlayExtra6Serverbound::CustomClickAction { id, payload }))
        }
        packet_ids::play::serverbound::SET_TEST_BLOCK => Ok(Some(
            PlayExtra6Serverbound::SetTestBlock {
                pos: r.read_block_pos()?,
                mode: r.read_varint()?,
                message: r.read_string(32767)?,
            },
        )),
        packet_ids::play::serverbound::DEBUG_SUBSCRIPTION_REQUEST => {
            let count = r.read_varint()?;
            if count < 0 {
                return Err(ProtoError::NegativeLength(count));
            }
            let mut subscription_ids = Vec::with_capacity((count as usize).min(64));
            for _ in 0..count {
                subscription_ids.push(r.read_varint()?);
            }
            Ok(Some(PlayExtra6Serverbound::DebugSubscriptionRequest {
                subscription_ids,
            }))
        }
        packet_ids::play::serverbound::CHAT_SESSION_UPDATE => Ok(Some(
            PlayExtra6Serverbound::ChatSessionUpdate {
                raw: body.to_vec(),
            },
        )),
        packet_ids::play::serverbound::TEST_INSTANCE_BLOCK_ACTION => {
            let pos = r.read_block_pos()?;
            let action = r.read_varint()?;
            let test = if r.read_bool()? {
                Some(r.read_string(32767)?)
            } else {
                None
            };
            let size_x = r.read_varint()?;
            let size_y = r.read_varint()?;
            let size_z = r.read_varint()?;
            let rotation = r.read_varint()?;
            let ignore_entities = r.read_bool()?;
            let status = r.read_varint()?;
            let error_message = if r.read_bool()? {
                Some(r.read_nbt_network()?)
            } else {
                None
            };
            Ok(Some(PlayExtra6Serverbound::TestInstanceBlockAction {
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
            }))
        }
        _ => Ok(None),
    }
}

pub fn encode_sb_play_custom_payload_brand(brand: &str) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(24 + brand.len());
    w.write_varint(packet_ids::play::serverbound::CUSTOM_PAYLOAD);
    w.write_string("minecraft:brand");
    w.write_string(brand);
    w.into_bytes()
}

pub fn encode_sb_custom_click_action(id: &str, payload: Option<&NbtTag>) -> Result<Vec<u8>, ProtoError> {
    let mut inner = PacketWriter::with_capacity(32);
    match payload {
        Some(tag) => inner.write_nbt_network(tag)?,
        None => inner.write_u8(0),
    }
    let inner_bytes = inner.into_bytes();
    let mut w = PacketWriter::with_capacity(16 + id.len() + inner_bytes.len());
    w.write_varint(packet_ids::play::serverbound::CUSTOM_CLICK_ACTION);
    w.write_string(id);
    w.write_byte_array(&inner_bytes);
    Ok(w.into_bytes())
}

pub fn encode_sb_set_test_block(pos: BlockPos, mode: i32, message: &str) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(24 + message.len());
    w.write_varint(packet_ids::play::serverbound::SET_TEST_BLOCK);
    w.write_block_pos(pos);
    w.write_varint(mode);
    w.write_string(message);
    w.into_bytes()
}

pub fn encode_sb_debug_subscription_request(ids: &[i32]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(8 + ids.len() * 4);
    w.write_varint(packet_ids::play::serverbound::DEBUG_SUBSCRIPTION_REQUEST);
    w.write_varint(ids.len() as i32);
    for &id in ids {
        w.write_varint(id);
    }
    w.into_bytes()
}

#[allow(clippy::too_many_arguments)]
pub fn encode_sb_test_instance_block_action(
    pos: BlockPos,
    action: i32,
    test: Option<&str>,
    size: (i32, i32, i32),
    rotation: i32,
    ignore_entities: bool,
    status: i32,
    error_message: Option<&str>,
) -> Result<Vec<u8>, ProtoError> {
    let mut w = PacketWriter::with_capacity(64);
    w.write_varint(packet_ids::play::serverbound::TEST_INSTANCE_BLOCK_ACTION);
    w.write_block_pos(pos);
    w.write_varint(action);
    match test {
        Some(t) => {
            w.write_bool(true);
            w.write_string(t);
        }
        None => w.write_bool(false),
    }
    w.write_varint(size.0);
    w.write_varint(size.1);
    w.write_varint(size.2);
    w.write_varint(rotation);
    w.write_bool(ignore_entities);
    w.write_varint(status);
    match error_message {
        Some(msg) => {
            w.write_bool(true);
            w.write_nbt_network(&text_component(msg))?;
        }
        None => w.write_bool(false),
    }
    Ok(w.into_bytes())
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

    fn decode_frame(bytes: &[u8]) -> Result<Option<PlayExtra6Serverbound>, ProtoError> {
        let mut r = PacketReader::new(bytes);
        let id = r.read_varint()?;
        let body = r.read_bytes(r.remaining())?;
        decode_play_extra6_serverbound(id, body)
    }

    #[test]
    fn diff_all_extra6_protocol_777_packets_against_java_oracle() {
        let brand = encode_play_custom_payload_brand("SiliconMC");
        assert_oracle_roundtrip("play", "clientbound", "minecraft:custom_payload", &brand);

        let cb = encode_play_chunks_biomes(&[(1, -2, &[0u8; 4])]);
        assert_oracle_roundtrip("play", "clientbound", "minecraft:chunks_biomes", &cb);

        let mm = encode_play_move_minecart_along_track(
            8,
            &[MinecartStepWire {
                pos: Vec3::new(1.0, 64.0, 2.0),
                movement: Vec3::new(0.25, 0.0, 0.0),
                yaw_byte: 64,
                pitch_byte: 0,
                weight: 1.0,
            }],
        );
        assert_oracle_roundtrip("play", "clientbound", "minecraft:move_minecart_along_track", &mm);

        let map = encode_play_map_item_data(
            5,
            2,
            false,
            Some(&[MapDecorationWire {
                type_id: 0,
                x: 10,
                y: -10,
                rot: 4,
                name: Some("Home".into()),
            }]),
            Some(&MapPatchWire {
                start_x: 0,
                start_y: 0,
                width: 2,
                height: 2,
                colors: vec![1, 2, 3, 4],
            }),
        )
        .unwrap();
        assert_oracle_roundtrip("play", "clientbound", "minecraft:map_item_data", &map);

        let dchat = encode_play_disguised_chat("Hello", 0, "Alice", None).unwrap();
        assert_oracle_roundtrip("play", "clientbound", "minecraft:disguised_chat", &dchat);

        let ccomp = encode_play_custom_chat_completions(CustomChatAction::Add, &["@dev", "@ops"]);
        assert_oracle_roundtrip("play", "clientbound", "minecraft:custom_chat_completions", &ccomp);

        let rep = encode_play_custom_report_details(&[("server", "SiliconMC")]);
        assert_oracle_roundtrip("play", "clientbound", "minecraft:custom_report_details", &rep);

        let sl = encode_play_server_links(&[
            (ServerLinkLabel::Known(0), "https://example.com/bugs"),
            (ServerLinkLabel::Custom("Docs".into()), "https://example.com/docs"),
        ])
        .unwrap();
        assert_oracle_roundtrip("play", "clientbound", "minecraft:server_links", &sl);

        let pe = encode_play_post_effects(&["minecraft:blur"]);
        assert_oracle_roundtrip("play", "clientbound", "minecraft:post_effects", &pe);

        let cd = encode_play_clear_dialog();
        assert_oracle_roundtrip("play", "clientbound", "minecraft:clear_dialog", &cd);

        // Serverbound
        let sb_brand = encode_sb_play_custom_payload_brand("vanilla");
        assert_oracle_roundtrip("play", "serverbound", "minecraft:custom_payload", &sb_brand);
        assert!(matches!(
            decode_frame(&sb_brand).unwrap(),
            Some(PlayExtra6Serverbound::CustomPayload { channel, .. }) if channel == "minecraft:brand"
        ));

        let sb_click = encode_sb_custom_click_action("siliconmc:ok", Some(&NbtTag::Int(1))).unwrap();
        assert_oracle_roundtrip("play", "serverbound", "minecraft:custom_click_action", &sb_click);
        assert!(matches!(
            decode_frame(&sb_click).unwrap(),
            Some(PlayExtra6Serverbound::CustomClickAction { id, .. }) if id == "siliconmc:ok"
        ));

        let sb_tb = encode_sb_set_test_block(BlockPos::new(1, 64, 1), 0, "pass");
        assert_oracle_roundtrip("play", "serverbound", "minecraft:set_test_block", &sb_tb);
        assert!(matches!(
            decode_frame(&sb_tb).unwrap(),
            Some(PlayExtra6Serverbound::SetTestBlock { .. })
        ));

        let sb_dbg = encode_sb_debug_subscription_request(&[0]);
        assert_oracle_roundtrip("play", "serverbound", "minecraft:debug_subscription_request", &sb_dbg);
        assert_eq!(
            decode_frame(&sb_dbg).unwrap(),
            Some(PlayExtra6Serverbound::DebugSubscriptionRequest {
                subscription_ids: vec![0]
            })
        );

        let sb_ti = encode_sb_test_instance_block_action(
            BlockPos::new(3, 64, -2),
            1,
            Some("minecraft:always_pass"),
            (5, 5, 5),
            0,
            false,
            0,
            None,
        )
        .unwrap();
        assert_oracle_roundtrip("play", "serverbound", "minecraft:test_instance_block_action", &sb_ti);
        assert!(matches!(
            decode_frame(&sb_ti).unwrap(),
            Some(PlayExtra6Serverbound::TestInstanceBlockAction { .. })
        ));
    }
}
