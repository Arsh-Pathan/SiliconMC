//! Fifth batch of Minecraft 26.3 (Protocol 777) Play-phase packet encoders and decoders.
//!
//! Covers remaining Play-state world events (`BlockEvent`, `SoundEntity`, `TeleportEntity`,
//! `PlayerRotation`, `ProjectilePower`), common-layer Play packets (`Ping`/`Pong`, `ServerData`,
//! `ResourcePackPush`/`Pop`, `CookieRequest`/`StoreCookie`/`CookieResponse`, `Transfer`,
//! `StartConfiguration`/`ConfigurationAcknowledged`, `LowDiskSpaceWarning`), and creative/admin
//! serverbound packets (`SpectatorAction`, `SetCommandMinecart`, `SetStructureBlock`).

use crate::{PacketReader, PacketWriter, ProtoError, SoundSource, text_component};
use mc_data::packet_ids;
use mc_math::{BlockPos, Vec3};
use uuid::Uuid;

// ======================== Clientbound Packets ========================

/// `ClientboundBlockEventPacket` (`minecraft:block_event`).
/// Animates chests/ender chests/shulkers (`b0 = 1, b1 = viewer_count`), note blocks, bells, pistons.
pub fn encode_play_block_event(pos: BlockPos, b0: u8, b1: u8, block_id: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16);
    w.write_varint(packet_ids::play::clientbound::BLOCK_EVENT);
    w.write_block_pos(pos);
    w.write_u8(b0);
    w.write_u8(b1);
    w.write_varint(block_id);
    w.into_bytes()
}

/// `ClientboundSoundEntityPacket` (`minecraft:sound_entity`).
pub fn encode_play_sound_entity(
    sound_id: i32,
    source: SoundSource,
    entity_id: i32,
    volume: f32,
    pitch: f32,
    seed: i64,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(32);
    w.write_varint(packet_ids::play::clientbound::SOUND_ENTITY);
    w.write_varint(sound_id + 1);
    w.write_varint(source as i32);
    w.write_varint(entity_id);
    w.write_f32(volume);
    w.write_f32(pitch);
    w.write_i64(seed);
    w.into_bytes()
}

/// `ClientboundPlayerRotationPacket` (`minecraft:player_rotation`).
pub fn encode_play_player_rotation(
    yaw: f32,
    relative_yaw: bool,
    pitch: f32,
    relative_pitch: bool,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(14);
    w.write_varint(packet_ids::play::clientbound::PLAYER_ROTATION);
    w.write_f32(yaw);
    w.write_bool(relative_yaw);
    w.write_f32(pitch);
    w.write_bool(relative_pitch);
    w.into_bytes()
}

/// `ClientboundTeleportEntityPacket` (`minecraft:teleport_entity`).
pub fn encode_play_teleport_entity(
    entity_id: i32,
    pos: Vec3,
    delta: Vec3,
    yaw: f32,
    pitch: f32,
    relatives: i32,
    on_ground: bool,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(68);
    w.write_varint(packet_ids::play::clientbound::TELEPORT_ENTITY);
    w.write_varint(entity_id);
    w.write_vec3(pos);
    w.write_vec3(delta);
    w.write_f32(yaw);
    w.write_f32(pitch);
    w.write_i32(relatives);
    w.write_bool(on_ground);
    w.into_bytes()
}

/// `ClientboundProjectilePowerPacket` (`minecraft:projectile_power`).
pub fn encode_play_projectile_power(entity_id: i32, acceleration_power: f64) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(14);
    w.write_varint(packet_ids::play::clientbound::PROJECTILE_POWER);
    w.write_varint(entity_id);
    w.write_f64(acceleration_power);
    w.into_bytes()
}

/// `ClientboundPingPacket` (`minecraft:ping` in Play state).
pub fn encode_play_ping(id: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(8);
    w.write_varint(packet_ids::play::clientbound::PING);
    w.write_i32(id);
    w.into_bytes()
}

/// `ClientboundStartConfigurationPacket` (`minecraft:start_configuration`).
pub fn encode_play_start_configuration() -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(4);
    w.write_varint(packet_ids::play::clientbound::START_CONFIGURATION);
    w.into_bytes()
}

/// `ClientboundLowDiskSpaceWarningPacket` (`minecraft:low_disk_space_warning`).
pub fn encode_play_low_disk_space_warning() -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(4);
    w.write_varint(packet_ids::play::clientbound::LOW_DISK_SPACE_WARNING);
    w.into_bytes()
}

/// `ClientboundServerDataPacket` (`minecraft:server_data`).
pub fn encode_play_server_data(motd: &str, icon_bytes: Option<&[u8]>) -> Result<Vec<u8>, ProtoError> {
    let mut w = PacketWriter::with_capacity(64 + motd.len());
    w.write_varint(packet_ids::play::clientbound::SERVER_DATA);
    w.write_nbt_network(&text_component(motd))?;
    match icon_bytes {
        Some(bytes) => {
            w.write_bool(true);
            w.write_byte_array(bytes);
        }
        None => w.write_bool(false),
    }
    Ok(w.into_bytes())
}

/// `ClientboundTransferPacket` (`minecraft:transfer` in Play state).
pub fn encode_play_transfer(host: &str, port: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16 + host.len());
    w.write_varint(packet_ids::play::clientbound::TRANSFER);
    w.write_string(host);
    w.write_varint(port);
    w.into_bytes()
}

/// `ClientboundCookieRequestPacket` (`minecraft:cookie_request` in Play state).
pub fn encode_play_cookie_request(key: &str) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(12 + key.len());
    w.write_varint(packet_ids::play::clientbound::COOKIE_REQUEST);
    w.write_string(key);
    w.into_bytes()
}

/// `ClientboundStoreCookiePacket` (`minecraft:store_cookie` in Play state).
pub fn encode_play_store_cookie(key: &str, payload: &[u8]) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16 + key.len() + payload.len());
    w.write_varint(packet_ids::play::clientbound::STORE_COOKIE);
    w.write_string(key);
    w.write_byte_array(payload);
    w.into_bytes()
}

/// `ClientboundResourcePackPushPacket` (`minecraft:resource_pack_push` in Play state).
pub fn encode_play_resource_pack_push(
    id: Uuid,
    url: &str,
    hash: &str,
    required: bool,
    prompt: Option<&str>,
) -> Result<Vec<u8>, ProtoError> {
    let mut w = PacketWriter::with_capacity(64 + url.len() + hash.len());
    w.write_varint(packet_ids::play::clientbound::RESOURCE_PACK_PUSH);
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

/// `ClientboundResourcePackPopPacket` (`minecraft:resource_pack_pop` in Play state).
pub fn encode_play_resource_pack_pop(id: Option<Uuid>) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(20);
    w.write_varint(packet_ids::play::clientbound::RESOURCE_PACK_POP);
    match id {
        Some(u) => {
            w.write_bool(true);
            w.write_uuid(u);
        }
        None => w.write_bool(false),
    }
    w.into_bytes()
}

// ======================== Serverbound Packets ========================

#[derive(Debug, Clone, PartialEq)]
pub enum PlayExtra5Serverbound {
    Pong {
        id: i32,
    },
    ResourcePack {
        id: Uuid,
        action: i32,
    },
    CookieResponse {
        key: String,
        payload: Option<Vec<u8>>,
    },
    ConfigurationAcknowledged,
    SpectatorAction {
        entity_id: Option<i32>,
    },
    SetCommandMinecart {
        entity_id: i32,
        command: String,
        track_output: bool,
    },
    SetStructureBlock {
        pos: BlockPos,
        update_type: i32,
        mode: i32,
        name: String,
        offset_x: i8,
        offset_y: i8,
        offset_z: i8,
        size_x: i8,
        size_y: i8,
        size_z: i8,
        mirror: i32,
        rotation: i32,
        data: String,
        integrity: f32,
        seed: i64,
        flags: u8,
    },
}

pub fn decode_play_extra5_serverbound(
    packet_id: i32,
    body: &[u8],
) -> Result<Option<PlayExtra5Serverbound>, ProtoError> {
    let mut r = PacketReader::new(body);
    match packet_id {
        packet_ids::play::serverbound::PONG => Ok(Some(PlayExtra5Serverbound::Pong {
            id: r.read_i32()?,
        })),
        packet_ids::play::serverbound::RESOURCE_PACK => Ok(Some(
            PlayExtra5Serverbound::ResourcePack {
                id: r.read_uuid()?,
                action: r.read_varint()?,
            },
        )),
        packet_ids::play::serverbound::COOKIE_RESPONSE => {
            let key = r.read_string(32767)?;
            let payload = if r.read_bool()? {
                Some(r.read_byte_array(5120)?)
            } else {
                None
            };
            Ok(Some(PlayExtra5Serverbound::CookieResponse { key, payload }))
        }
        packet_ids::play::serverbound::CONFIGURATION_ACKNOWLEDGED => {
            Ok(Some(PlayExtra5Serverbound::ConfigurationAcknowledged))
        }
        packet_ids::play::serverbound::SPECTATOR_ACTION => {
            let v = r.read_varint()?;
            let entity_id = if v == 0 { None } else { Some(v - 1) };
            Ok(Some(PlayExtra5Serverbound::SpectatorAction { entity_id }))
        }
        packet_ids::play::serverbound::SET_COMMAND_MINECART => Ok(Some(
            PlayExtra5Serverbound::SetCommandMinecart {
                entity_id: r.read_varint()?,
                command: r.read_string(32767)?,
                track_output: r.read_bool()?,
            },
        )),
        packet_ids::play::serverbound::SET_STRUCTURE_BLOCK => Ok(Some(
            PlayExtra5Serverbound::SetStructureBlock {
                pos: r.read_block_pos()?,
                update_type: r.read_varint()?,
                mode: r.read_varint()?,
                name: r.read_string(32767)?,
                offset_x: r.read_i8()?,
                offset_y: r.read_i8()?,
                offset_z: r.read_i8()?,
                size_x: r.read_i8()?,
                size_y: r.read_i8()?,
                size_z: r.read_i8()?,
                mirror: r.read_varint()?,
                rotation: r.read_varint()?,
                data: r.read_string(128)?,
                integrity: r.read_f32()?,
                seed: r.read_varlong()?,
                flags: r.read_u8()?,
            },
        )),
        _ => Ok(None),
    }
}

pub fn encode_sb_play_pong(id: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(8);
    w.write_varint(packet_ids::play::serverbound::PONG);
    w.write_i32(id);
    w.into_bytes()
}

pub fn encode_sb_resource_pack(id: Uuid, action: i32) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(24);
    w.write_varint(packet_ids::play::serverbound::RESOURCE_PACK);
    w.write_uuid(id);
    w.write_varint(action);
    w.into_bytes()
}

pub fn encode_sb_cookie_response(key: &str, payload: Option<&[u8]>) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16 + key.len());
    w.write_varint(packet_ids::play::serverbound::COOKIE_RESPONSE);
    w.write_string(key);
    match payload {
        Some(bytes) => {
            w.write_bool(true);
            w.write_byte_array(bytes);
        }
        None => w.write_bool(false),
    }
    w.into_bytes()
}

pub fn encode_sb_configuration_acknowledged() -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(4);
    w.write_varint(packet_ids::play::serverbound::CONFIGURATION_ACKNOWLEDGED);
    w.into_bytes()
}

pub fn encode_sb_spectator_action(entity_id: Option<i32>) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(8);
    w.write_varint(packet_ids::play::serverbound::SPECTATOR_ACTION);
    w.write_optional_varint(entity_id);
    w.into_bytes()
}

pub fn encode_sb_set_command_minecart(entity_id: i32, command: &str, track_output: bool) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(16 + command.len());
    w.write_varint(packet_ids::play::serverbound::SET_COMMAND_MINECART);
    w.write_varint(entity_id);
    w.write_string(command);
    w.write_bool(track_output);
    w.into_bytes()
}

#[allow(clippy::too_many_arguments)]
pub fn encode_sb_set_structure_block(
    pos: BlockPos,
    update_type: i32,
    mode: i32,
    name: &str,
    offset: (i8, i8, i8),
    size: (i8, i8, i8),
    mirror: i32,
    rotation: i32,
    data: &str,
    integrity: f32,
    seed: i64,
    flags: u8,
) -> Vec<u8> {
    let mut w = PacketWriter::with_capacity(64);
    w.write_varint(packet_ids::play::serverbound::SET_STRUCTURE_BLOCK);
    w.write_block_pos(pos);
    w.write_varint(update_type);
    w.write_varint(mode);
    w.write_string(name);
    w.write_i8(offset.0);
    w.write_i8(offset.1);
    w.write_i8(offset.2);
    w.write_i8(size.0);
    w.write_i8(size.1);
    w.write_i8(size.2);
    w.write_varint(mirror);
    w.write_varint(rotation);
    w.write_string(data);
    w.write_f32(integrity);
    w.write_varlong(seed);
    w.write_u8(flags);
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

    fn decode_frame(bytes: &[u8]) -> Result<Option<PlayExtra5Serverbound>, ProtoError> {
        let mut r = PacketReader::new(bytes);
        let id = r.read_varint()?;
        let body = r.read_bytes(r.remaining())?;
        decode_play_extra5_serverbound(id, body)
    }

    #[test]
    fn diff_all_extra5_protocol_777_packets_against_java_oracle() {
        let chest_id = static_registry_protocol_id("minecraft:block", "minecraft:chest").unwrap();
        let blk_ev = encode_play_block_event(BlockPos::new(10, 64, -5), 1, 2, chest_id);
        assert_oracle_roundtrip("play", "clientbound", "minecraft:block_event", &blk_ev);

        let snd_id = static_registry_protocol_id("minecraft:sound_event", "minecraft:entity.experience_orb.pickup").unwrap();
        let snd_ent = encode_play_sound_entity(snd_id, SoundSource::Players, 7, 1.0, 1.0, 42);
        assert_oracle_roundtrip("play", "clientbound", "minecraft:sound_entity", &snd_ent);

        let rot = encode_play_player_rotation(45.0, false, -10.0, true);
        assert_oracle_roundtrip("play", "clientbound", "minecraft:player_rotation", &rot);

        let tp = encode_play_teleport_entity(
            5,
            Vec3::new(10.0, 65.0, -3.5),
            Vec3::new(0.0, 0.1, 0.0),
            90.0,
            0.0,
            0,
            false,
        );
        assert_oracle_roundtrip("play", "clientbound", "minecraft:teleport_entity", &tp);

        let ppow = encode_play_projectile_power(11, 0.1);
        assert_oracle_roundtrip("play", "clientbound", "minecraft:projectile_power", &ppow);

        let ping = encode_play_ping(12345);
        assert_oracle_roundtrip("play", "clientbound", "minecraft:ping", &ping);

        let sc = encode_play_start_configuration();
        assert_oracle_roundtrip("play", "clientbound", "minecraft:start_configuration", &sc);

        let disk = encode_play_low_disk_space_warning();
        assert_oracle_roundtrip("play", "clientbound", "minecraft:low_disk_space_warning", &disk);

        let srv = encode_play_server_data("SiliconMC", Some(b"\x89PNG\r\n")).unwrap();
        assert_oracle_roundtrip("play", "clientbound", "minecraft:server_data", &srv);

        let trf = encode_play_transfer("play.example.net", 25565);
        assert_oracle_roundtrip("play", "clientbound", "minecraft:transfer", &trf);

        let creq = encode_play_cookie_request("siliconmc:session");
        assert_oracle_roundtrip("play", "clientbound", "minecraft:cookie_request", &creq);

        let cstore = encode_play_store_cookie("siliconmc:session", b"abc123");
        assert_oracle_roundtrip("play", "clientbound", "minecraft:store_cookie", &cstore);

        let rp_uuid = Uuid::new_v4();
        let rpush = encode_play_resource_pack_push(
            rp_uuid,
            "https://example.com/pack.zip",
            "0123456789abcdef0123456789abcdef01234567",
            false,
            Some("Accept pack"),
        )
        .unwrap();
        assert_oracle_roundtrip("play", "clientbound", "minecraft:resource_pack_push", &rpush);

        let rpop = encode_play_resource_pack_pop(Some(rp_uuid));
        assert_oracle_roundtrip("play", "clientbound", "minecraft:resource_pack_pop", &rpop);

        // Serverbound roundtrips
        let sb_pong = encode_sb_play_pong(12345);
        assert_oracle_roundtrip("play", "serverbound", "minecraft:pong", &sb_pong);
        assert_eq!(decode_frame(&sb_pong).unwrap(), Some(PlayExtra5Serverbound::Pong { id: 12345 }));

        let sb_rp = encode_sb_resource_pack(rp_uuid, 0);
        assert_oracle_roundtrip("play", "serverbound", "minecraft:resource_pack", &sb_rp);
        assert_eq!(decode_frame(&sb_rp).unwrap(), Some(PlayExtra5Serverbound::ResourcePack { id: rp_uuid, action: 0 }));

        let sb_cr = encode_sb_cookie_response("siliconmc:session", Some(b"ok"));
        assert_oracle_roundtrip("play", "serverbound", "minecraft:cookie_response", &sb_cr);
        assert_eq!(
            decode_frame(&sb_cr).unwrap(),
            Some(PlayExtra5Serverbound::CookieResponse {
                key: "siliconmc:session".into(),
                payload: Some(b"ok".to_vec())
            })
        );

        let sb_ca = encode_sb_configuration_acknowledged();
        assert_oracle_roundtrip("play", "serverbound", "minecraft:configuration_acknowledged", &sb_ca);
        assert_eq!(decode_frame(&sb_ca).unwrap(), Some(PlayExtra5Serverbound::ConfigurationAcknowledged));

        let sb_sa = encode_sb_spectator_action(Some(9));
        assert_oracle_roundtrip("play", "serverbound", "minecraft:spectator_action", &sb_sa);
        assert_eq!(decode_frame(&sb_sa).unwrap(), Some(PlayExtra5Serverbound::SpectatorAction { entity_id: Some(9) }));

        let sb_cm = encode_sb_set_command_minecart(12, "say hi", true);
        assert_oracle_roundtrip("play", "serverbound", "minecraft:set_command_minecart", &sb_cm);
        assert_eq!(
            decode_frame(&sb_cm).unwrap(),
            Some(PlayExtra5Serverbound::SetCommandMinecart {
                entity_id: 12,
                command: "say hi".into(),
                track_output: true
            })
        );

        let sb_sb = encode_sb_set_structure_block(
            BlockPos::new(1, 64, 2),
            1,
            0,
            "minecraft:house",
            (0, 1, 0),
            (5, 6, 7),
            0,
            1,
            "",
            1.0,
            777,
            0x02,
        );
        assert_oracle_roundtrip("play", "serverbound", "minecraft:set_structure_block", &sb_sb);
        assert!(matches!(decode_frame(&sb_sb).unwrap(), Some(PlayExtra5Serverbound::SetStructureBlock { .. })));
    }
}
