use mc_data::recipes::menu_types;
use mc_data::{
    BlockStateId, PROTOCOL_VERSION, VERSION_NAME, default_state_id, packet_ids,
    static_registry_protocol_id,
};
use mc_math::{BlockPos, Vec3};
use mc_oracle::{OracleClient, with_oracle};
use mc_proto::{
    BlockHitResult, ClientCommandAction, ClientIntent, Direction, FramedConnection,
    HandshakeIntention, HashedStack, InteractionHand, PacketReader, PacketWriter, PlayerActionType,
    encode_sb_block_entity_tag_query, encode_sb_change_game_mode, encode_sb_command_suggestion,
    encode_sb_container_slot_state_changed, encode_sb_edit_book, encode_sb_place_recipe,
    encode_sb_play_client_information, encode_sb_play_ping_request, encode_sb_player_loaded,
    encode_sb_set_beacon, encode_sb_set_game_rule, encode_sb_set_jigsaw_block,
    encode_serverbound_attack, encode_serverbound_chat_command,
    encode_serverbound_client_command, encode_serverbound_container_click,
    encode_serverbound_container_close, encode_serverbound_interact,
    encode_serverbound_player_action, encode_serverbound_player_command,
    encode_serverbound_player_input, encode_serverbound_rename_item,
    encode_serverbound_set_creative_mode_slot, encode_serverbound_sign_update,
    encode_serverbound_use_item, encode_serverbound_use_item_on, player_command_action,
    player_input_flags,
};
use mc_server::{MinecraftServer, ServerConfig};
use mc_world::{ContainerClickType, ItemStack};
use std::collections::HashSet;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpStream, UdpSocket};
use tokio::sync::oneshot;
use uuid::Uuid;

fn encode_serverbound_login_hello(name: &str, uuid: Uuid) -> Vec<u8> {
    let mut w = PacketWriter::new();
    w.write_varint(packet_ids::login::serverbound::HELLO);
    w.write_string(name);
    w.write_uuid(uuid);
    w.into_bytes()
}

fn encode_serverbound_login_ack() -> Vec<u8> {
    let mut w = PacketWriter::new();
    w.write_varint(packet_ids::login::serverbound::LOGIN_ACKNOWLEDGED);
    w.into_bytes()
}

fn encode_serverbound_known_packs() -> Vec<u8> {
    let mut w = PacketWriter::new();
    w.write_varint(packet_ids::configuration::serverbound::SELECT_KNOWN_PACKS);
    w.write_varint(1);
    w.write_string("minecraft");
    w.write_string("core");
    w.write_string(VERSION_NAME);
    w.into_bytes()
}

fn encode_serverbound_finish_config() -> Vec<u8> {
    let mut w = PacketWriter::new();
    w.write_varint(packet_ids::configuration::serverbound::FINISH_CONFIGURATION);
    w.into_bytes()
}

fn encode_serverbound_move_pos(x: f64, y: f64, z: f64) -> Vec<u8> {
    let mut w = PacketWriter::new();
    w.write_varint(packet_ids::play::serverbound::MOVE_PLAYER_POS);
    w.write_f64(x);
    w.write_f64(y);
    w.write_f64(z);
    w.write_u8(1); // on_ground
    w.into_bytes()
}

fn encode_sb_move_pos_air(x: f64, y: f64, z: f64) -> Vec<u8> {
    let mut w = PacketWriter::new();
    w.write_varint(packet_ids::play::serverbound::MOVE_PLAYER_POS);
    w.write_f64(x);
    w.write_f64(y);
    w.write_f64(z);
    w.write_u8(0); // airborne
    w.into_bytes()
}

fn encode_sb_set_carried_item(slot: i16) -> Vec<u8> {
    let mut w = PacketWriter::new();
    w.write_varint(packet_ids::play::serverbound::SET_CARRIED_ITEM);
    w.write_i16(slot);
    w.into_bytes()
}

fn encode_serverbound_chat(msg: &str) -> Vec<u8> {
    let mut w = PacketWriter::new();
    w.write_varint(packet_ids::play::serverbound::CHAT);
    w.write_string(msg);
    w.write_i64(1_700_000_000_000);
    w.write_i64(0);
    w.write_bool(false); // no signature
    w.write_varint(0); // last seen offset
    w.write_raw(&[0u8; 3]); // fixed bitset(20)
    w.write_u8(0); // checksum
    w.into_bytes()
}

async fn connect_and_join_play(
    addr: std::net::SocketAddr,
    username: &str,
    verify_packets_with_oracle: bool,
) -> (FramedConnection, Vec<String>) {
    let stream = TcpStream::connect(addr).await.unwrap();
    let mut conn = FramedConnection::new(stream);

    // Handshake -> Login
    let hs = HandshakeIntention {
        protocol_version: PROTOCOL_VERSION,
        host_name: "127.0.0.1".into(),
        port: addr.port(),
        intent: ClientIntent::Login,
    };
    conn.write_raw_packet(&hs.encode()).await.unwrap();

    // Login Hello
    conn.write_raw_packet(&encode_serverbound_login_hello(username, Uuid::new_v4()))
        .await
        .unwrap();

    // Expect LoginCompression + LoginFinished
    let comp = conn.read_raw_packet().await.unwrap();
    if verify_packets_with_oracle {
        let (pt, _, _) = with_oracle(|o| o.packet_roundtrip("login", "clientbound", &comp)).unwrap();
        assert_eq!(pt, "minecraft:login_compression");
    }
    let mut r = PacketReader::new(&comp);
    assert_eq!(r.read_varint().unwrap(), packet_ids::login::clientbound::LOGIN_COMPRESSION);
    let threshold = r.read_varint().unwrap();
    conn.set_compression_threshold(Some(threshold as usize));

    let fin = conn.read_raw_packet().await.unwrap();
    if verify_packets_with_oracle {
        let (pt, _, _) = with_oracle(|o| o.packet_roundtrip("login", "clientbound", &fin)).unwrap();
        assert_eq!(pt, "minecraft:login_finished");
    }

    // Ack login -> Configuration phase
    conn.write_raw_packet(&encode_serverbound_login_ack()).await.unwrap();

    // Receive Brand + UpdateEnabledFeatures + SelectKnownPacks
    let brand = conn.read_raw_packet().await.unwrap();
    if verify_packets_with_oracle {
        let (pt, _, _) =
            with_oracle(|o| o.packet_roundtrip("configuration", "clientbound", &brand)).unwrap();
        assert_eq!(pt, "minecraft:custom_payload");
    }
    let feat = conn.read_raw_packet().await.unwrap();
    if verify_packets_with_oracle {
        let (pt, _, _) =
            with_oracle(|o| o.packet_roundtrip("configuration", "clientbound", &feat)).unwrap();
        assert_eq!(pt, "minecraft:update_enabled_features");
    }
    let known = conn.read_raw_packet().await.unwrap();
    if verify_packets_with_oracle {
        let (pt, _, _) =
            with_oracle(|o| o.packet_roundtrip("configuration", "clientbound", &known)).unwrap();
        assert_eq!(pt, "minecraft:select_known_packs");
    }

    // Confirm minecraft:core:26.3
    conn.write_raw_packet(&encode_serverbound_known_packs()).await.unwrap();

    // Receive all 32 RegistryData packets + UpdateTags + FinishConfiguration
    let mut reg_count = 0;
    let mut saw_update_tags = false;
    loop {
        let raw = conn.read_raw_packet().await.unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::configuration::clientbound::REGISTRY_DATA {
            if verify_packets_with_oracle && reg_count < 3 {
                let (pt, _, _) =
                    with_oracle(|o| o.packet_roundtrip("configuration", "clientbound", &raw))
                        .unwrap();
                assert_eq!(pt, "minecraft:registry_data");
            }
            reg_count += 1;
        } else if pid == packet_ids::configuration::clientbound::UPDATE_TAGS {
            if verify_packets_with_oracle {
                let (pt, _, _) =
                    with_oracle(|o| o.packet_roundtrip("configuration", "clientbound", &raw))
                        .unwrap();
                assert_eq!(pt, "minecraft:update_tags");
            }
            saw_update_tags = true;
        } else if pid == packet_ids::configuration::clientbound::FINISH_CONFIGURATION {
            if verify_packets_with_oracle {
                let (pt, _, _) =
                    with_oracle(|o| o.packet_roundtrip("configuration", "clientbound", &raw))
                        .unwrap();
                assert_eq!(pt, "minecraft:finish_configuration");
            }
            break;
        }
    }
    assert_eq!(reg_count, 32, "Expected all 32 synced 26.3 registries");
    assert!(saw_update_tags, "Expected minecraft:update_tags during Configuration");

    // Enter Play!
    conn.write_raw_packet(&encode_serverbound_finish_config()).await.unwrap();

    let mut received_play_types = Vec::new();
    let mut seen_types = HashSet::new();
    // Expect PlayLogin, DefaultSpawn, GameEvent, ChunkCacheCenter, ChunkBatchStart,
    // (2*2+1)^2 = 25 chunks, ChunkBatchFinished, PlayerPosition, PlayerInfoUpdate, SystemChat
    loop {
        let raw = conn.read_raw_packet().await.unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();

        if verify_packets_with_oracle && seen_types.insert(pid) {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            if pt == "minecraft:login"
                || pt == "minecraft:update_recipes"
                || pt == "minecraft:update_advancements"
            {
                // ClientboundLoginPacket (`levels`), ClientboundUpdateRecipesPacket (`RecipePropertySet`),
                // and ClientboundUpdateAdvancementsPacket (`progress`/`added`) use unordered Java Set/Map
                // collections on re-encode.
                assert_eq!(reenc.len(), raw.len(), "Live TCP {pt} length mismatch");
            } else {
                assert_eq!(reenc, raw, "Live TCP play packet {pt} differed from Java re-encode");
            }
            received_play_types.push(pt.clone());
            if pt == "minecraft:system_chat" {
                break;
            }
        } else {
            if pid == packet_ids::play::clientbound::SYSTEM_CHAT {
                received_play_types.push("minecraft:system_chat".into());
                break;
            }
            received_play_types.push(format!("id:{pid}"));
        }
    }

    (conn, received_play_types)
}

#[tokio::test]
async fn e2e_status_login_config_play_chunks_movement_and_chat() {
    let root = OracleClient::repo_root();
    let mut cfg = ServerConfig::default();
    cfg.bind_addr = "127.0.0.1".into();
    cfg.port = 0; // Ephemeral port
    cfg.view_distance = 2; // 5x5 = 25 chunks
    cfg.online_mode = false;
    cfg.generator_type = "flat".into();
    cfg.enable_rcon = true;
    cfg.rcon_port = 0;
    cfg.rcon_password = "silicon263".into();
    cfg.enable_query = true;
    cfg.query_port = 0;
    cfg.management_server_enabled = true;
    cfg.management_server_port = 0;
    cfg.management_server_secret = "secret263".into();
    cfg.data_dir = root.join("src").join("main").join("resources").join("data");
    cfg.network_tags_path = Some(root.join("rust").join("fixtures").join("vanilla_network_tags.bin"));
    cfg.world_dir = std::env::temp_dir().join("siliconmc_e2e_world");
    let _ = std::fs::remove_dir_all(&cfg.world_dir);

    let server = MinecraftServer::bind(cfg).await.unwrap();
    let addr = server.local_addr();
    let rcon_addr = server.rcon_addr().unwrap();
    let query_addr = server.query_addr().unwrap();
    let jsonrpc_addr = server.jsonrpc_addr().unwrap();
    let (shutdown_tx, shutdown_rx) = oneshot::channel();
    let server_task = tokio::spawn(async move {
        let _ = server.run(Some(shutdown_rx)).await;
    });

    // 1. Test Status Ping
    {
        let mut conn = FramedConnection::new(TcpStream::connect(addr).await.unwrap());
        let hs = HandshakeIntention {
            protocol_version: PROTOCOL_VERSION,
            host_name: "127.0.0.1".into(),
            port: addr.port(),
            intent: ClientIntent::Status,
        };
        conn.write_raw_packet(&hs.encode()).await.unwrap();
        let mut req = PacketWriter::new();
        req.write_varint(packet_ids::status::serverbound::STATUS_REQUEST);
        conn.write_raw_packet(&req.into_bytes()).await.unwrap();

        let status_raw = conn.read_raw_packet().await.unwrap();
        let (pt, _, _) =
            with_oracle(|o| o.packet_roundtrip("status", "clientbound", &status_raw)).unwrap();
        assert_eq!(pt, "minecraft:status_response");

        let mut ping = PacketWriter::new();
        ping.write_varint(packet_ids::status::serverbound::PING_REQUEST);
        ping.write_i64(777_000);
        conn.write_raw_packet(&ping.into_bytes()).await.unwrap();
        let pong = conn.read_raw_packet().await.unwrap();
        let (pt2, _, _) =
            with_oracle(|o| o.packet_roundtrip("status", "clientbound", &pong)).unwrap();
        assert_eq!(pt2, "minecraft:pong_response");
    }

    // 2. Client 1 joins Play — EVERY unique Play packet verified byte-for-byte against Java 26.3!
    let (mut c1, types1) = connect_and_join_play(addr, "Alice", true).await;
    for required in [
        "minecraft:login",
        "minecraft:player_abilities",
        "minecraft:set_health",
        "minecraft:set_held_slot",
        "minecraft:commands",
        "minecraft:set_time",
        "minecraft:container_set_content",
        "minecraft:set_default_spawn_position",
        "minecraft:game_event",
        "minecraft:set_chunk_cache_center",
        "minecraft:tab_list",
        "minecraft:change_difficulty",
        "minecraft:server_data",
        "minecraft:update_attributes",
        "minecraft:update_recipes",
        "minecraft:recipe_book_add",
        "minecraft:update_advancements",
        "minecraft:chunk_batch_start",
        "minecraft:level_chunk_with_light",
        "minecraft:chunk_batch_finished",
        "minecraft:player_position",
        "minecraft:player_info_update",
        "minecraft:system_chat",
    ] {
        assert!(
            types1.iter().any(|t| t == required),
            "Client 1 did not receive {required}; got {types1:?}"
        );
    }

    // 3. Client 2 joins Play — verify multiplayer visibility, movement sync & chat broadcast!
    let (mut c2, _) = connect_and_join_play(addr, "Bob", false).await;

    // Client 1 moves and sends chat
    c1.write_raw_packet(&encode_serverbound_move_pos(5.5, -60.0, -3.25))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat("Hello from SiliconMC Rust!"))
        .await
        .unwrap();

    // Client 2 should receive EntityPositionSync + SystemChat (verified with Java oracle!)
    let mut got_pos_sync = false;
    let mut got_chat = false;
    for _ in 0..800 {
        let raw = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            c2.read_raw_packet(),
        )
        .await
        .unwrap()
        .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::ENTITY_POSITION_SYNC {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:entity_position_sync");
            assert_eq!(reenc, raw);
            got_pos_sync = true;
        } else if pid == packet_ids::play::clientbound::SYSTEM_CHAT {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:system_chat");
            assert_eq!(reenc, raw);
            let tag = r.read_nbt_network().unwrap();
            let text_opt = match &tag {
                mc_nbt::NbtTag::String(s) => Some(s.as_str()),
                mc_nbt::NbtTag::Compound(c) => c.get_string("text"),
                _ => None,
            };
            if text_opt == Some("<Alice> Hello from SiliconMC Rust!") {
                got_chat = true;
            }
        }
        if got_pos_sync && got_chat {
            break;
        }
    }
    assert!(got_pos_sync, "Client 2 did not receive EntityPositionSync");
    assert!(got_chat, "Client 2 did not receive Alice's chat broadcast");

    // 4. Phase 3 Live Gameplay E2E: Creative slot -> Place torch -> Light update -> Break block -> /setblock -> /save-all!
    let torch_item = ItemStack::from_name("minecraft:torch", 16).unwrap();
    let torch_state = default_state_id("minecraft:torch").unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(36, &torch_item))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(2, -61, 2),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 1.0,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        101,
    ))
    .await
    .unwrap();

    // Client 1 must receive BlockUpdate(2, -60, 2, torch) + LightUpdate + BlockChangedAck(101), all verified by Java oracle!
    let mut got_torch_place = false;
    let mut got_light_update = false;
    let mut got_ack = false;
    for _ in 0..2000 {
        let raw = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            c1.read_raw_packet(),
        )
        .await
        .unwrap()
        .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::BLOCK_UPDATE {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:block_update");
            assert_eq!(reenc, raw);
            let pos = r.read_block_pos().unwrap();
            let st = r.read_varint().unwrap() as u32;
            if pos == BlockPos::new(2, -60, 2) && st == torch_state.0 {
                got_torch_place = true;
            }
        } else if pid == packet_ids::play::clientbound::LIGHT_UPDATE {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:light_update");
            assert_eq!(reenc, raw);
            got_light_update = true;
        } else if pid == packet_ids::play::clientbound::BLOCK_CHANGED_ACK {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:block_changed_ack");
            assert_eq!(reenc, raw);
            if r.read_varint().unwrap() == 101 {
                got_ack = true;
            }
        }
        if got_torch_place && got_light_update && got_ack {
            break;
        }
    }
    assert!(got_torch_place, "Client 1 did not receive torch BlockUpdate");
    assert!(got_light_update, "Client 1 did not receive LightUpdate for torch");
    assert!(got_ack, "Client 1 did not receive BlockChangedAck(101)");

    // Break the torch, run /setblock 3 -60 3 stone, and /save-all
    c1.write_raw_packet(&encode_serverbound_player_action(
        PlayerActionType::StartDestroyBlock,
        BlockPos::new(2, -60, 2),
        Direction::Up,
        102,
    ))
    .await
    .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 3 -60 3 stone"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("gamemode survival"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("save-all"))
        .await
        .unwrap();

    let mut got_break_air = false;
    let mut got_setblock_stone = false;
    let mut got_saved_msg = false;
    for _ in 0..800 {
        let raw = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            c1.read_raw_packet(),
        )
        .await
        .unwrap()
        .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::BLOCK_UPDATE {
            let pos = r.read_block_pos().unwrap();
            let st = r.read_varint().unwrap() as u32;
            if pos == BlockPos::new(2, -60, 2) && st == BlockStateId::AIR.0 {
                got_break_air = true;
            } else if pos == BlockPos::new(3, -60, 3) && st == BlockStateId::STONE.0 {
                got_setblock_stone = true;
            }
        } else if pid == packet_ids::play::clientbound::SYSTEM_CHAT {
            let tag = r.read_nbt_network().unwrap();
            if let mc_nbt::NbtTag::String(s) = tag {
                if s.starts_with("Saved the game") {
                    got_saved_msg = true;
                }
            }
        }
        if got_break_air && got_setblock_stone && got_saved_msg {
            break;
        }
    }
    assert!(got_break_air, "Did not receive AIR BlockUpdate after breaking torch");
    assert!(got_setblock_stone, "Did not receive STONE BlockUpdate from /setblock");
    assert!(got_saved_msg, "Did not receive /save-all confirmation");

    // 5. Phase 5 Live Gameplay E2E: Redstone (lever -> wire -> redstone_lamp) + /summon pig -> AddEntity + SetEntityData!
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 4 -60 4 lever"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 5 -60 4 redstone_wire"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 6 -60 4 redstone_lamp"))
        .await
        .unwrap();
    // Flip lever ON via UseItemOn -> lamp at (6, -60, 4) must light up!
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(4, -60, 4),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 0.5,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        103,
    ))
    .await
    .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("summon pig 1 -60 1"))
        .await
        .unwrap();

    let mut got_lit_lamp = false;
    let mut got_pig_spawn = false;
    let mut got_pig_meta = false;
    for _ in 0..800 {
        let raw = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            c1.read_raw_packet(),
        )
        .await
        .unwrap()
        .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::BLOCK_UPDATE {
            let pos = r.read_block_pos().unwrap();
            let st = r.read_varint().unwrap() as u32;
            if pos == BlockPos::new(6, -60, 4) && mc_data::block_behaviors::block_behavior(st).is_lit() {
                got_lit_lamp = true;
            }
        } else if pid == packet_ids::play::clientbound::ADD_ENTITY {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:add_entity");
            assert_eq!(reenc, raw);
            got_pig_spawn = true;
        } else if pid == packet_ids::play::clientbound::SET_ENTITY_DATA {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:set_entity_data");
            assert_eq!(reenc, raw);
            got_pig_meta = true;
        }
        if got_lit_lamp && got_pig_spawn && got_pig_meta {
            break;
        }
    }
    assert!(got_lit_lamp, "Lever + wire did not light redstone_lamp at (6, -60, 4)");
    assert!(got_pig_spawn, "Did not receive AddEntity after /summon pig");
    assert!(got_pig_meta, "Did not receive SetEntityData after /summon pig");

    // 6. Phase 5c Live Gameplay E2E: Chest + Furnace ignition + Survival fall death + PerformRespawn!
    c1.write_raw_packet(&encode_serverbound_chat_command("gamemode creative"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 8 -60 4 chest"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 9 -60 4 furnace"))
        .await
        .unwrap();
    let raw_iron = ItemStack::from_name("minecraft:raw_iron", 1).unwrap();
    let coal = ItemStack::from_name("minecraft:coal", 1).unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(37, &raw_iron))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(38, &coal))
        .await
        .unwrap();

    // Open Chest at (8, -60, 4) -> expect OpenScreen (container_id = 1)
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(8, -60, 4),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 0.5,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        104,
    ))
    .await
    .unwrap();
    // Close Chest (cid=1) and Open Furnace at (9, -60, 4) (cid=2)
    c1.write_raw_packet(&encode_serverbound_container_close(1))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(9, -60, 4),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 0.5,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        105,
    ))
    .await
    .unwrap();
    // Put raw_iron (furnace menu slot 31 = hotbar slot 1) into furnace input (slot 0),
    // and coal (furnace menu slot 32 = hotbar slot 2) into furnace fuel (slot 1)!
    for (slot_num, btn) in [(31i16, 0i8), (0, 0), (32, 0), (1, 0)] {
        c1.write_raw_packet(&encode_serverbound_container_click(
            2,
            1,
            slot_num,
            btn,
            ContainerClickType::Pickup,
            &[],
            &HashedStack::Empty,
        ))
        .await
        .unwrap();
    }
    c1.write_raw_packet(&encode_serverbound_chat_command("save-all"))
        .await
        .unwrap();

    let mut open_screens_verified = 0usize;
    let mut got_furnace_data = false;
    let mut got_furnace_lit = false;
    for _ in 0..800 {
        let raw = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            c1.read_raw_packet(),
        )
        .await
        .unwrap()
        .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::OPEN_SCREEN {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:open_screen");
            assert_eq!(reenc, raw);
            open_screens_verified += 1;
        } else if pid == packet_ids::play::clientbound::CONTAINER_SET_DATA {
            if !got_furnace_data {
                let (pt, _, reenc) =
                    with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
                assert_eq!(pt, "minecraft:container_set_data");
                assert_eq!(reenc, raw);
                got_furnace_data = true;
            }
        } else if pid == packet_ids::play::clientbound::BLOCK_UPDATE {
            let pos = r.read_block_pos().unwrap();
            let st = r.read_varint().unwrap() as u32;
            if pos == BlockPos::new(9, -60, 4) && mc_data::block_behaviors::block_behavior(st).is_lit() {
                got_furnace_lit = true;
            }
        }
        if open_screens_verified >= 2 && got_furnace_data && got_furnace_lit {
            break;
        }
    }
    assert!(open_screens_verified >= 2, "Expected both Chest and Furnace OpenScreen packets");
    assert!(got_furnace_data, "Expected ContainerSetData for Furnace");
    assert!(got_furnace_lit, "Furnace did not ignite when loaded with raw_iron + coal!");

    // Survival fall damage -> death -> PerformRespawn -> ClientboundRespawnPacket verified vs Java!
    c1.write_raw_packet(&encode_serverbound_chat_command("gamemode survival"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("tp 0 -20 0"))
        .await
        .unwrap();
    // Simulate landing at y = -60 (40-block fall -> 37 damage -> death!)
    c1.write_raw_packet(&encode_serverbound_move_pos(0.0, -60.0, 0.0))
        .await
        .unwrap();

    let mut got_hurt = false;
    let mut got_death_health = false;
    let mut got_death_event = false;
    for _ in 0..800 {
        let raw = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            c1.read_raw_packet(),
        )
        .await
        .unwrap()
        .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::HURT_ANIMATION {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:hurt_animation");
            assert_eq!(reenc, raw);
            got_hurt = true;
        } else if pid == packet_ids::play::clientbound::SET_HEALTH {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:set_health");
            assert_eq!(reenc, raw);
            let hp = r.read_f32().unwrap();
            if hp <= 0.0 {
                got_death_health = true;
            }
        } else if pid == packet_ids::play::clientbound::ENTITY_EVENT {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:entity_event");
            assert_eq!(reenc, raw);
            got_death_event = true;
        }
        if got_hurt && got_death_health && got_death_event {
            break;
        }
    }
    assert!(got_hurt, "Expected HurtAnimation on fatal fall");
    assert!(got_death_health, "Expected SetHealth(0.0) on fatal fall");
    assert!(got_death_event, "Expected EntityEvent(3) death animation");

    // Request respawn -> verify ClientboundRespawnPacket byte-for-byte against Java 26.3 oracle!
    c1.write_raw_packet(&encode_serverbound_client_command(
        ClientCommandAction::PerformRespawn,
    ))
    .await
    .unwrap();
    let mut got_respawn = false;
    for _ in 0..800 {
        let raw = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            c1.read_raw_packet(),
        )
        .await
        .unwrap()
        .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::RESPAWN {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:respawn");
            assert_eq!(reenc, raw);
            got_respawn = true;
            break;
        }
    }
    assert!(got_respawn, "Did not receive ClientboundRespawnPacket after PerformRespawn");

    // 7. Phase 4d + Phase 6 Live E2E: /dimension nether & /dimension end + Live RCON + Live 26.3 JSON-RPC!
    for dim_cmd in ["dimension nether", "dimension end"] {
        c1.write_raw_packet(&encode_serverbound_chat_command(dim_cmd))
            .await
            .unwrap();
        let mut saw_dim_respawn = false;
        let mut saw_dim_chunk = false;
        for _ in 0..800 {
            let raw = tokio::time::timeout(
                std::time::Duration::from_secs(5),
                c1.read_raw_packet(),
            )
            .await
            .unwrap()
            .unwrap();
            let mut r = PacketReader::new(&raw);
            let pid = r.read_varint().unwrap();
            if pid == packet_ids::play::clientbound::RESPAWN {
                let (pt, _, reenc) =
                    with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
                assert_eq!(pt, "minecraft:respawn");
                assert_eq!(reenc, raw);
                saw_dim_respawn = true;
            } else if pid == packet_ids::play::clientbound::LEVEL_CHUNK_WITH_LIGHT && saw_dim_respawn {
                let (pt, _, reenc) =
                    with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
                assert_eq!(pt, "minecraft:level_chunk_with_light");
                assert_eq!(reenc, raw);
                saw_dim_chunk = true;
            }
            if saw_dim_respawn && saw_dim_chunk {
                break;
            }
        }
        assert!(saw_dim_respawn, "Did not receive Respawn for /{dim_cmd}");
        assert!(saw_dim_chunk, "Did not receive valid LevelChunkWithLight for /{dim_cmd}");
    }

    // Live Source RCON test: auth -> `list` -> `op Alice`
    {
        async fn rcon_send(s: &mut TcpStream, req_id: i32, ty: i32, payload: &str) {
            let len = (4 + 4 + payload.len() + 2) as i32;
            let mut buf = Vec::new();
            buf.extend_from_slice(&len.to_le_bytes());
            buf.extend_from_slice(&req_id.to_le_bytes());
            buf.extend_from_slice(&ty.to_le_bytes());
            buf.extend_from_slice(payload.as_bytes());
            buf.extend_from_slice(&[0, 0]);
            s.write_all(&buf).await.unwrap();
        }
        async fn rcon_recv(s: &mut TcpStream) -> (i32, i32, String) {
            let mut lb = [0u8; 4];
            s.read_exact(&mut lb).await.unwrap();
            let len = i32::from_le_bytes(lb) as usize;
            let mut body = vec![0u8; len];
            s.read_exact(&mut body).await.unwrap();
            let id = i32::from_le_bytes(body[0..4].try_into().unwrap());
            let ty = i32::from_le_bytes(body[4..8].try_into().unwrap());
            let text = String::from_utf8_lossy(&body[8..len - 2]).to_string();
            (id, ty, text)
        }
        let mut rcon = TcpStream::connect(rcon_addr).await.unwrap();
        rcon_send(&mut rcon, 1, 3, "silicon263").await;
        let (aid, _, _) = rcon_recv(&mut rcon).await;
        assert_eq!(aid, 1, "RCON auth failed");

        rcon_send(&mut rcon, 2, 2, "list").await;
        let (lid, _, lmsg) = rcon_recv(&mut rcon).await;
        assert_eq!(lid, 2);
        assert!(lmsg.contains("Alice") && lmsg.contains("Bob"), "Unexpected RCON list: {lmsg}");

        rcon_send(&mut rcon, 3, 2, "op Alice").await;
        let (_, _, omsg) = rcon_recv(&mut rcon).await;
        assert!(omsg.contains("Made Alice a server operator"), "Unexpected RCON op: {omsg}");
    }

    // Live Minecraft 26.3 JSON-RPC 2.0 Management API test (Bearer auth + server/status + operators)
    {
        async fn rpc_call(addr: std::net::SocketAddr, secret: &str, body: &str) -> String {
            let mut s = TcpStream::connect(addr).await.unwrap();
            let req = format!(
                "POST / HTTP/1.1\r\nHost: 127.0.0.1\r\nAuthorization: Bearer {secret}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            s.write_all(req.as_bytes()).await.unwrap();
            let mut resp = String::new();
            s.read_to_string(&mut resp).await.unwrap();
            resp
        }
        let status_resp = rpc_call(
            jsonrpc_addr,
            "secret263",
            r#"{"jsonrpc":"2.0","id":1,"method":"minecraft:server/status","params":{}}"#,
        )
        .await;
        assert!(status_resp.contains("200 OK"), "JSON-RPC status HTTP failed: {status_resp}");
        assert!(status_resp.contains("\"protocol\":777"), "Missing protocol 777: {status_resp}");
        assert!(status_resp.contains("\"Alice\""), "Missing Alice in status: {status_resp}");

        let ops_resp = rpc_call(
            jsonrpc_addr,
            "secret263",
            r#"{"jsonrpc":"2.0","id":2,"method":"minecraft:operators","params":{}}"#,
        )
        .await;
        assert!(ops_resp.contains("\"Alice\""), "Alice not found in JSON-RPC operators: {ops_resp}");
    }

    // 8. Batch 7 Live E2E: Hopper OpenScreen + Water/Lava -> Obsidian + UseItem Armor Quick-Equip!
    c1.write_raw_packet(&encode_serverbound_chat_command("dimension overworld"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("gamemode creative"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 10 -60 4 hopper"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(10, -60, 4),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 0.5,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        106,
    ))
    .await
    .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 12 -60 4 lava"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 13 -60 4 water"))
        .await
        .unwrap();
    let dchest = ItemStack::from_name("minecraft:diamond_chestplate", 1).unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(36, &dchest))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item(
        InteractionHand::MainHand,
        107,
        0.0,
        0.0,
    ))
    .await
    .unwrap();

    let obsidian_id = default_state_id("minecraft:obsidian").unwrap().0;
    let mut got_hopper_screen = false;
    let mut got_obsidian = false;
    let mut got_equipped_chest = false;
    for _ in 0..800 {
        let raw = tokio::time::timeout(
            std::time::Duration::from_secs(4),
            c1.read_raw_packet(),
        )
        .await
        .unwrap()
        .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::OPEN_SCREEN {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:open_screen");
            assert_eq!(reenc, raw);
            let _cid = r.read_varint().unwrap();
            let mtype = r.read_varint().unwrap();
            if mtype == mc_data::recipes::menu_types::HOPPER {
                got_hopper_screen = true;
            }
        } else if pid == packet_ids::play::clientbound::BLOCK_UPDATE {
            let pos = r.read_block_pos().unwrap();
            let st = r.read_varint().unwrap() as u32;
            if pos == BlockPos::new(12, -60, 4) && st == obsidian_id {
                got_obsidian = true;
            }
        } else if pid == packet_ids::play::clientbound::CONTAINER_SET_SLOT {
            let cid = r.read_varint().unwrap();
            let _sid = r.read_varint().unwrap();
            let slot = r.read_i16().unwrap();
            if cid == 0 && slot == 6 {
                got_equipped_chest = true;
            }
        }
        if got_hopper_screen && got_obsidian && got_equipped_chest {
            break;
        }
    }
    assert!(got_hopper_screen, "Did not receive OpenScreen(HOPPER)");
    assert!(got_obsidian, "Water next to lava source did not turn into obsidian!");
    assert!(got_equipped_chest, "UseItem did not quick-equip diamond_chestplate to slot 6");

    // 9. Batch 8 Live E2E: /place template igloo/top loading real vanilla 26.3 .nbt structure!
    c1.write_raw_packet(&encode_serverbound_chat_command("place template igloo/top 16 -60 16"))
        .await
        .unwrap();
    let snow_id = default_state_id("minecraft:snow_block").unwrap().0;
    let mut got_structure_msg = false;
    let mut got_igloo_snow = false;
    for _ in 0..400 {
        let raw = tokio::time::timeout(
            std::time::Duration::from_secs(4),
            c1.read_raw_packet(),
        )
        .await
        .unwrap()
        .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::BLOCK_UPDATE {
            let _pos = r.read_block_pos().unwrap();
            let st = r.read_varint().unwrap() as u32;
            if st == snow_id {
                got_igloo_snow = true;
            }
        } else if pid == packet_ids::play::clientbound::SYSTEM_CHAT {
            if let Ok(mc_nbt::NbtTag::String(s)) = r.read_nbt_network() {
                if s.starts_with("Placed template igloo/top") {
                    got_structure_msg = true;
                }
            }
        }
        if got_structure_msg && got_igloo_snow {
            break;
        }
    }
    assert!(got_structure_msg, "Did not receive confirmation for /place template igloo/top");
    assert!(got_igloo_snow, "Did not receive minecraft:snow_block BlockUpdate from igloo/top.nbt!");

    // 10. Batch 9 Live E2E: /xp + /weather + 2-block Oak Door placement + level.dat & playerdata/<uuid>.dat persistence!
    c1.write_raw_packet(&encode_serverbound_chat_command("xp add 55 points"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("weather thunder"))
        .await
        .unwrap();
    let door_item = ItemStack::from_name("minecraft:oak_door", 1).unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(36, &door_item))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(5, -61, 8),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 1.0,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        108,
    ))
    .await
    .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("save-all"))
        .await
        .unwrap();

    let mut got_xp_lvl5 = false;
    let mut got_thunder_event = false;
    let mut got_door_lower = false;
    let mut got_door_upper = false;
    let mut got_save_confirm = false;
    for _ in 0..600 {
        let raw = tokio::time::timeout(
            std::time::Duration::from_secs(4),
            c1.read_raw_packet(),
        )
        .await
        .unwrap()
        .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::SET_EXPERIENCE {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:set_experience");
            assert_eq!(reenc, raw);
            let _prog = r.read_f32().unwrap();
            let lvl = r.read_varint().unwrap();
            let tot = r.read_varint().unwrap();
            if lvl == 5 && tot == 55 {
                got_xp_lvl5 = true;
            }
        } else if pid == packet_ids::play::clientbound::GAME_EVENT {
            let ev = r.read_u8().unwrap();
            let val = r.read_f32().unwrap();
            if ev == 8 && val >= 0.9 {
                let (pt, _, reenc) =
                    with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
                assert_eq!(pt, "minecraft:game_event");
                assert_eq!(reenc, raw);
                got_thunder_event = true;
            }
        } else if pid == packet_ids::play::clientbound::BLOCK_UPDATE {
            let pos = r.read_block_pos().unwrap();
            let st = mc_data::BlockStateId(r.read_varint().unwrap() as u32);
            if pos == BlockPos::new(5, -60, 8) && st.block_name() == "minecraft:oak_door" {
                got_door_lower = true;
            } else if pos == BlockPos::new(5, -59, 8) && st.block_name() == "minecraft:oak_door" {
                got_door_upper = true;
            }
        } else if pid == packet_ids::play::clientbound::SYSTEM_CHAT {
            if let Ok(mc_nbt::NbtTag::String(s)) = r.read_nbt_network() {
                if s.contains("level.dat") && s.contains("playerdata") {
                    got_save_confirm = true;
                }
            }
        }
        if got_xp_lvl5 && got_thunder_event && got_door_lower && got_door_upper && got_save_confirm {
            break;
        }
    }
    assert!(got_xp_lvl5, "Expected ClientboundSetExperiencePacket(level=5, total=55)");
    assert!(got_thunder_event, "Expected GameEvent(THUNDER_LEVEL_CHANGE=1.0)");
    assert!(got_door_lower && got_door_upper, "Expected both lower and upper halves of oak_door!");
    assert!(got_save_confirm, "Expected /save-all confirmation with level.dat and playerdata");

    let e2e_world = std::env::temp_dir().join("siliconmc_e2e_world");
    assert!(e2e_world.join("level.dat").is_file(), "level.dat was not written!");
    let alice_uuid = mc_proto::offline_player_uuid("Alice");
    let loaded_alice = mc_server::playerdata::load_player_data(&e2e_world, alice_uuid)
        .expect("Alice's playerdata/<uuid>.dat was not written!");
    assert_eq!(loaded_alice.xp_level, 5);
    assert_eq!(loaded_alice.xp_total, 55);

    // 11. Batch 10 Live E2E: /effect give & clear + Sign editing + Ender Pearl teleport + Live GameSpy4 UDP Query!
    c1.write_raw_packet(&encode_serverbound_chat_command("effect give regeneration 10 1"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("effect clear"))
        .await
        .unwrap();
    let sign_item = ItemStack::from_name("minecraft:oak_sign", 1).unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(36, &sign_item))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(7, -61, 8),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 1.0,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        109,
    ))
    .await
    .unwrap();
    c1.write_raw_packet(&encode_serverbound_sign_update(
        BlockPos::new(7, -60, 8),
        ["SiliconMC", "26.3", "Rust", "Exact"],
        true,
    ))
    .await
    .unwrap();
    let pearl_item = ItemStack::from_name("minecraft:ender_pearl", 1).unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(36, &pearl_item))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item(
        InteractionHand::MainHand,
        110,
        0.0,
        75.0, // Throw downward so it lands quickly on the flat ground
    ))
    .await
    .unwrap();

    let mut got_update_eff = false;
    let mut got_remove_eff = false;
    let mut got_open_sign = false;
    let mut got_sign_data = false;
    let mut got_pearl_tp = false;
    for _ in 0..200 {
        let raw = tokio::time::timeout(
            std::time::Duration::from_secs(4),
            c1.read_raw_packet(),
        )
        .await
        .unwrap()
        .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::UPDATE_MOB_EFFECT {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:update_mob_effect");
            assert_eq!(reenc, raw);
            got_update_eff = true;
        } else if pid == packet_ids::play::clientbound::REMOVE_MOB_EFFECT {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:remove_mob_effect");
            assert_eq!(reenc, raw);
            got_remove_eff = true;
        } else if pid == packet_ids::play::clientbound::OPEN_SIGN_EDITOR {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:open_sign_editor");
            assert_eq!(reenc, raw);
            got_open_sign = true;
        } else if pid == packet_ids::play::clientbound::BLOCK_ENTITY_DATA {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:block_entity_data");
            // Java CompoundTag uses HashMap (unordered keys), so check exact byte length + decoded content
            assert_eq!(reenc.len(), raw.len());
            assert!(String::from_utf8_lossy(&reenc).contains("SiliconMC"));
            got_sign_data = true;
        } else if pid == packet_ids::play::clientbound::PLAYER_POSITION {
            got_pearl_tp = true;
        }
        if got_update_eff && got_remove_eff && got_open_sign && got_sign_data && got_pearl_tp {
            break;
        }
    }
    assert!(got_update_eff, "Expected ClientboundUpdateMobEffectPacket");
    assert!(got_remove_eff, "Expected ClientboundRemoveMobEffectPacket");
    assert!(got_open_sign, "Expected ClientboundOpenSignEditorPacket");
    assert!(got_sign_data, "Expected ClientboundBlockEntityDataPacket for Sign");
    assert!(got_pearl_tp, "Expected PlayerPosition teleport from landed Ender Pearl");

    // Live GameSpy4 UDP Query test: handshake -> full stat with players!
    {
        let sock = UdpSocket::bind("127.0.0.1:0").await.unwrap();
        let sess: [u8; 4] = [0x01, 0x02, 0x03, 0x04];
        let mut hs = vec![0xFE, 0xFD, 0x09];
        hs.extend_from_slice(&sess);
        sock.send_to(&hs, query_addr).await.unwrap();
        let mut rbuf = [0u8; 1024];
        let (n, _) = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            sock.recv_from(&mut rbuf),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(rbuf[0], 9);
        assert_eq!(&rbuf[1..5], &sess);
        let tok_str = std::str::from_utf8(&rbuf[5..n - 1]).unwrap();
        let token: i32 = tok_str.parse().unwrap();

        let mut req = vec![0xFE, 0xFD, 0x00];
        req.extend_from_slice(&sess);
        req.extend_from_slice(&token.to_be_bytes());
        req.extend_from_slice(&[0, 0, 0, 0]); // Full stat padding -> 15 bytes total
        sock.send_to(&req, query_addr).await.unwrap();
        let (sn, _) = tokio::time::timeout(
            std::time::Duration::from_secs(3),
            sock.recv_from(&mut rbuf),
        )
        .await
        .unwrap()
        .unwrap();
        assert_eq!(rbuf[0], 0);
        let stat_text = String::from_utf8_lossy(&rbuf[5..sn]);
        assert!(stat_text.contains("SiliconMC-Rust"), "Missing SiliconMC-Rust in UDP Query: {stat_text}");
        assert!(stat_text.contains("26.3"), "Missing 26.3 version in UDP Query: {stat_text}");
        assert!(stat_text.contains("Alice"), "Missing Alice player in UDP Query: {stat_text}");
    }

    // 12. Full-Parity Live E2E: GameRules, Difficulty, Scoreboards, BossBars, Titles, /fill, TNT Explode & Advancements!
    c1.write_raw_packet(&encode_serverbound_chat_command("gamerule keepInventory true"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("difficulty hard"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("scoreboard objectives add kills dummy Kills"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("scoreboard objectives setdisplay sidebar kills"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("scoreboard players set Alice kills 42"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("bossbar add dragon EnderDragon"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("bossbar set dragon value 50"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("title title SiliconMC263"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("fill 20 -60 20 21 -60 21 obsidian"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 25 -60 25 tnt"))
        .await
        .unwrap();
    let flint_item = ItemStack::from_name("minecraft:flint_and_steel", 1).unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(36, &flint_item))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(25, -60, 25),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 1.0,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        111,
    ))
    .await
    .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("give diamond 1"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("save-all"))
        .await
        .unwrap();

    let mut got_diff = false;
    let mut got_obj = false;
    let mut got_disp_obj = false;
    let mut got_score = false;
    let mut got_boss = false;
    let mut got_title = false;
    let mut got_explode = false;
    let mut got_adv_chat = false;
    for _ in 0..300 {
        let raw = tokio::time::timeout(
            std::time::Duration::from_secs(4),
            c1.read_raw_packet(),
        )
        .await
        .unwrap()
        .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::CHANGE_DIFFICULTY {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:change_difficulty");
            assert_eq!(reenc, raw);
            got_diff = true;
        } else if pid == packet_ids::play::clientbound::SET_OBJECTIVE {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:set_objective");
            assert_eq!(reenc, raw);
            got_obj = true;
        } else if pid == packet_ids::play::clientbound::SET_DISPLAY_OBJECTIVE {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:set_display_objective");
            assert_eq!(reenc, raw);
            got_disp_obj = true;
        } else if pid == packet_ids::play::clientbound::SET_SCORE {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:set_score");
            assert_eq!(reenc, raw);
            got_score = true;
        } else if pid == packet_ids::play::clientbound::BOSS_EVENT {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:boss_event");
            assert_eq!(reenc, raw);
            got_boss = true;
        } else if pid == packet_ids::play::clientbound::SET_TITLE_TEXT {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:set_title_text");
            assert_eq!(reenc, raw);
            got_title = true;
        } else if pid == packet_ids::play::clientbound::EXPLODE {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:explode");
            assert_eq!(reenc, raw);
            got_explode = true;
        } else if pid == packet_ids::play::clientbound::SYSTEM_CHAT {
            if let Ok(mc_nbt::NbtTag::String(s)) = r.read_nbt_network() {
                if s.contains("has made the advancement [Diamonds!]") {
                    got_adv_chat = true;
                }
            }
        }
        if got_diff
            && got_obj
            && got_disp_obj
            && got_score
            && got_boss
            && got_title
            && got_explode
            && got_adv_chat
        {
            break;
        }
    }
    assert!(got_diff, "Expected ClientboundChangeDifficultyPacket");
    assert!(got_obj, "Expected ClientboundSetObjectivePacket");
    assert!(got_disp_obj, "Expected ClientboundSetDisplayObjectivePacket");
    assert!(got_score, "Expected ClientboundSetScorePacket");
    assert!(got_boss, "Expected ClientboundBossEventPacket");
    assert!(got_title, "Expected ClientboundSetTitleTextPacket");
    assert!(got_explode, "Expected ClientboundExplodePacket from TNT ignition");
    assert!(got_adv_chat, "Expected Diamonds! advancement broadcast");

    // Verify advancements JSON persisted cleanly on disk
    let adv_file = e2e_world
        .join("advancements")
        .join(format!("{alice_uuid}.json"));
    assert!(adv_file.is_file(), "Advancements JSON not saved for Alice!");

    // 13. Full-Parity Live E2E: All 6 Interactive Workstations (Enchanting, Anvil, Brewing Stand,
    //     Smithing Table, Stonecutter) + Villager Merchant Trading (`MerchantOffers` oracle-verified)!
    for (cmd, bp, expected_menu_type, send_rename) in [
        ("setblock 10 -60 10 enchanting_table", BlockPos::new(10, -60, 10), menu_types::ENCHANTMENT, false),
        ("setblock 11 -60 10 anvil", BlockPos::new(11, -60, 10), menu_types::ANVIL, true),
        ("setblock 12 -60 10 brewing_stand", BlockPos::new(12, -60, 10), menu_types::BREWING_STAND, false),
        ("setblock 13 -60 10 smithing_table", BlockPos::new(13, -60, 10), menu_types::SMITHING, false),
        ("setblock 14 -60 10 stonecutter", BlockPos::new(14, -60, 10), menu_types::STONECUTTER, false),
    ] {
        c1.write_raw_packet(&encode_serverbound_chat_command(cmd))
            .await
            .unwrap();
        c1.write_raw_packet(&encode_serverbound_use_item_on(
            InteractionHand::MainHand,
            BlockHitResult {
                pos: bp,
                direction: Direction::Up,
                click_x: 0.5,
                click_y: 1.0,
                click_z: 0.5,
                inside: false,
                world_border_hit: false,
            },
            120,
        ))
        .await
        .unwrap();
        let mut opened_cid = None;
        for _ in 0..200 {
            let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
                .await
                .unwrap()
                .unwrap();
            let mut r = PacketReader::new(&raw);
            let pid = r.read_varint().unwrap();
            if pid == packet_ids::play::clientbound::OPEN_SCREEN {
                let (pt, _, reenc) =
                    with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
                assert_eq!(pt, "minecraft:open_screen");
                assert_eq!(reenc, raw);
                let cid = r.read_varint().unwrap();
                let mtype = r.read_varint().unwrap();
                if mtype == expected_menu_type {
                    opened_cid = Some(cid);
                    break;
                }
            }
        }
        let cid = opened_cid.unwrap_or_else(|| {
            panic!("Expected OpenScreen(menu_type={expected_menu_type}) for `{cmd}`")
        });
        if send_rename {
            c1.write_raw_packet(&encode_serverbound_rename_item("Excalibur"))
                .await
                .unwrap();
        }
        c1.write_raw_packet(&encode_serverbound_container_close(cid))
            .await
            .unwrap();
    }

    // Summon a Villager, right-click to open Merchant screen + oracle-verify MerchantOffers!
    let villager_type_id =
        mc_data::static_registry_protocol_id("minecraft:entity_type", "minecraft:villager")
            .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("summon villager 10 -60 12"))
        .await
        .unwrap();
    let mut villager_eid = None;
    for _ in 0..200 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::ADD_ENTITY {
            let eid = r.read_varint().unwrap();
            let _uuid = r.read_uuid().unwrap();
            let etype = r.read_varint().unwrap();
            if etype == villager_type_id {
                villager_eid = Some(eid);
                break;
            }
        }
    }
    let veid = villager_eid.expect("Expected AddEntity for summoned villager");
    c1.write_raw_packet(&encode_serverbound_interact(
        veid,
        InteractionHand::MainHand,
        Vec3::ZERO,
        false,
    ))
    .await
    .unwrap();
    let mut got_merchant_open = false;
    let mut got_merchant_offers = false;
    let mut merchant_cid = 0;
    for _ in 0..200 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::OPEN_SCREEN {
            let cid = r.read_varint().unwrap();
            let mtype = r.read_varint().unwrap();
            if mtype == menu_types::MERCHANT {
                got_merchant_open = true;
                merchant_cid = cid;
            }
        } else if pid == packet_ids::play::clientbound::MERCHANT_OFFERS {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:merchant_offers");
            assert_eq!(reenc, raw);
            got_merchant_offers = true;
        }
        if got_merchant_open && got_merchant_offers {
            break;
        }
    }
    assert!(got_merchant_open, "Expected OpenScreen(MERCHANT) for Villager");
    assert!(got_merchant_offers, "Expected oracle-verified MerchantOffers packet");
    c1.write_raw_packet(&encode_serverbound_container_close(merchant_cid))
        .await
        .unwrap();

    // 14. Dispenser Redstone Launch + Bed Sleep + Boat Mount/Dismount (`SetPassengers`) +
    //     Chunk Unload (`ForgetLevelChunk`) + Entity `.mca` Persistence!
    let arrow_item = ItemStack::from_name("minecraft:arrow", 4).unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 16 -60 10 dispenser"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(36, &arrow_item))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(16, -60, 10),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 1.0,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        130,
    ))
    .await
    .unwrap();
    let mut disp_cid = None;
    for _ in 0..200 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::OPEN_SCREEN {
            let cid = r.read_varint().unwrap();
            let mtype = r.read_varint().unwrap();
            if mtype == menu_types::GENERIC_3X3 {
                disp_cid = Some(cid);
                break;
            }
        }
    }
    let disp_cid = disp_cid.expect("Expected OpenScreen(GENERIC_3X3) for Dispenser");
    // Quick-move arrow from hotbar slot 0 (index 36 in 3x3 menu: 9 top + 27 main = 36) into dispenser
    c1.write_raw_packet(&encode_serverbound_container_click(
        disp_cid,
        0,
        36,
        0,
        ContainerClickType::QuickMove,
        &[],
        &HashedStack::Empty,
    ))
    .await
    .unwrap();
    c1.write_raw_packet(&encode_serverbound_container_close(disp_cid))
        .await
        .unwrap();
    // Power the dispenser with an adjacent redstone_block (triggers 4-tick DispenserFire -> launches arrow!)
    let redstone_blk = ItemStack::from_name("minecraft:redstone_block", 1).unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(36, &redstone_blk))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(16, -61, 11),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 1.0,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        131,
    ))
    .await
    .unwrap();

    // Place a Red Bed, clear Step 10's thunderstorm, move right next to it, test daytime spawnpoint + night sleep
    c1.write_raw_packet(&encode_serverbound_chat_command("weather clear"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 18 -60 10 red_bed"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("time set 6000"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_move_pos(18.5, -60.0, 11.2))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(18, -60, 10),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 0.5,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        132,
    ))
    .await
    .unwrap();
    // Now switch to night (14000) and right-click bed again -> starts sleeping!
    c1.write_raw_packet(&encode_serverbound_chat_command("time set 14000"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(18, -60, 10),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 0.5,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        134,
    ))
    .await
    .unwrap();

    // Place an Oak Boat via UseItemOn -> mount via Interact -> dismount via Shift PlayerInput!
    let boat_item = ItemStack::from_name("minecraft:oak_boat", 1).unwrap();
    let boat_type_id =
        mc_data::static_registry_protocol_id("minecraft:entity_type", "minecraft:oak_boat")
            .unwrap();
    let arrow_type_id =
        mc_data::static_registry_protocol_id("minecraft:entity_type", "minecraft:arrow").unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(36, &boat_item))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(19, -61, 10),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 1.0,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        133,
    ))
    .await
    .unwrap();

    let mut got_dispenser_arrow = false;
    let mut got_respawn_set_chat = false;
    let mut got_sleeping_bar = false;
    let mut boat_eid = None;
    for _ in 0..450 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::ADD_ENTITY {
            let eid = r.read_varint().unwrap();
            let _uuid = r.read_uuid().unwrap();
            let etype = r.read_varint().unwrap();
            if etype == arrow_type_id {
                got_dispenser_arrow = true;
            } else if etype == boat_type_id {
                boat_eid = Some(eid);
            }
        } else if pid == packet_ids::play::clientbound::SYSTEM_CHAT {
            if let Ok(mc_nbt::NbtTag::String(s)) = r.read_nbt_network() {
                if s.contains("Respawn point set") {
                    got_respawn_set_chat = true;
                }
            }
        } else if pid == packet_ids::play::clientbound::SET_ACTION_BAR_TEXT {
            if let Ok(mc_nbt::NbtTag::String(s)) = r.read_nbt_network() {
                if s.contains("players sleeping") {
                    got_sleeping_bar = true;
                }
            }
        }
        if got_dispenser_arrow && got_respawn_set_chat && got_sleeping_bar && boat_eid.is_some() {
            break;
        }
    }
    assert!(got_dispenser_arrow, "Expected Dispenser to fire an Arrow entity!");
    assert!(got_respawn_set_chat, "Expected Bed right-click to set respawn point!");
    assert!(got_sleeping_bar, "Expected Night Bed right-click to report players sleeping!");
    let beid = boat_eid.expect("Expected Oak Boat AddEntity!");

    // Mount boat, dismount boat, teleport far to verify ForgetLevelChunk, and /save-all to verify entities/r.0.0.mca!
    c1.write_raw_packet(&encode_serverbound_interact(
        beid,
        InteractionHand::MainHand,
        Vec3::ZERO,
        false,
    ))
    .await
    .unwrap();
    c1.write_raw_packet(&encode_serverbound_player_input(player_input_flags::SHIFT))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("save-all"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("tp 240 -60 240"))
        .await
        .unwrap();

    let mut got_mounted = false;
    let mut got_dismounted = false;
    let mut got_forget_chunk = false;
    for _ in 0..350 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::SET_PASSENGERS {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:set_passengers");
            assert_eq!(reenc, raw);
            let vid = r.read_varint().unwrap();
            let cnt = r.read_varint().unwrap();
            if vid == beid {
                if cnt == 1 {
                    got_mounted = true;
                } else if cnt == 0 {
                    got_dismounted = true;
                }
            }
        } else if pid == packet_ids::play::clientbound::FORGET_LEVEL_CHUNK {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:forget_level_chunk");
            assert_eq!(reenc, raw);
            got_forget_chunk = true;
        }
        if got_mounted && got_dismounted && got_forget_chunk {
            break;
        }
    }
    assert!(got_mounted, "Expected oracle-verified SetPassengers([Alice]) mounting Oak Boat");
    assert!(got_dismounted, "Expected oracle-verified SetPassengers([]) dismounting Oak Boat");
    assert!(got_forget_chunk, "Expected oracle-verified ForgetLevelChunk when teleporting far");
    assert!(
        e2e_world.join("entities").join("r.0.0.mca").is_file(),
        "Expected Minecraft 26.3 entities/r.0.0.mca to be saved on /save-all!"
    );

    // 15. Shulker Box (open + anti-nesting), Jukebox (insert + StopSound eject),
    //     Wither T-pattern boss spawn, Beacon 3x3 pyramid + SetBeacon, and /worldborder!
    c1.write_raw_packet(&encode_serverbound_chat_command("tp @p 16 -60 12"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("gamemode creative"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 16 -60 10 shulker_box"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(16, -60, 10),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 1.0,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        140,
    ))
    .await
    .unwrap();

    let mut shulker_cid = None;
    for _ in 0..2000 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::OPEN_SCREEN {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:open_screen");
            assert_eq!(reenc, raw);
            let cid = r.read_varint().unwrap();
            let mtype = r.read_varint().unwrap();
            if mtype == menu_types::SHULKER_BOX {
                shulker_cid = Some(cid);
                break;
            }
        }
    }
    let scid = shulker_cid.expect("Expected Shulker Box OpenScreen!");
    c1.write_raw_packet(&encode_serverbound_container_close(scid))
        .await
        .unwrap();

    // Jukebox: give music_disc_cat, insert -> LevelEvent 1010, eject -> StopSound!
    let disc_stack = ItemStack::from_name("minecraft:music_disc_cat", 1).unwrap();
    c1.write_raw_packet(&encode_sb_set_carried_item(0)).await.unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(36, &disc_stack))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 17 -60 10 jukebox"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(17, -60, 10),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 1.0,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        141,
    ))
    .await
    .unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(17, -60, 10),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 1.0,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        142,
    ))
    .await
    .unwrap();

    // Wither T-pattern: build T base + 2 skulls, then place middle skull via UseItemOn
    let skull_stack = ItemStack::from_name("minecraft:wither_skeleton_skull", 1).unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(36, &skull_stack))
        .await
        .unwrap();
    for cmd in [
        "difficulty normal",
        "setblock 25 -60 10 soul_sand",
        "setblock 24 -59 10 soul_sand",
        "setblock 25 -59 10 soul_sand",
        "setblock 26 -59 10 soul_sand",
        "setblock 24 -58 10 wither_skeleton_skull",
        "setblock 26 -58 10 wither_skeleton_skull",
    ] {
        c1.write_raw_packet(&encode_serverbound_chat_command(cmd))
            .await
            .unwrap();
    }
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(25, -59, 10),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 1.0,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        143,
    ))
    .await
    .unwrap();

    // Beacon 3x3 iron pyramid + beacon + SetBeacon + WorldBorder
    for cmd in [
        "fill 29 -61 9 31 -61 11 iron_block",
        "setblock 30 -60 10 beacon",
        "worldborder set 500",
    ] {
        c1.write_raw_packet(&encode_serverbound_chat_command(cmd))
            .await
            .unwrap();
    }
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(30, -60, 10),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 1.0,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        144,
    ))
    .await
    .unwrap();
    let speed_id = static_registry_protocol_id("minecraft:mob_effect", "minecraft:speed").unwrap();
    c1.write_raw_packet(&encode_sb_set_beacon(Some(speed_id), None))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_sb_command_suggestion(99, "/wor"))
        .await
        .unwrap();

    let wither_type_id =
        static_registry_protocol_id("minecraft:entity_type", "minecraft:wither").unwrap();
    let mut got_jukebox_play = false;
    let mut got_stop_sound = false;
    let mut got_wither_add = false;
    let mut got_beacon_screen = false;
    let mut got_border_size = false;
    let mut got_cmd_sugg = false;
    for _ in 0..5000 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::LEVEL_EVENT {
            let ev = r.read_i32().unwrap();
            if ev == 1010 {
                got_jukebox_play = true;
            }
        } else if pid == packet_ids::play::clientbound::STOP_SOUND {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:stop_sound");
            assert_eq!(reenc, raw);
            got_stop_sound = true;
        } else if pid == packet_ids::play::clientbound::ADD_ENTITY {
            let _eid = r.read_varint().unwrap();
            let _uuid = r.read_uuid().unwrap();
            let etype = r.read_varint().unwrap();
            if etype == wither_type_id {
                got_wither_add = true;
            }
        } else if pid == packet_ids::play::clientbound::OPEN_SCREEN {
            let _cid = r.read_varint().unwrap();
            let mtype = r.read_varint().unwrap();
            if mtype == menu_types::BEACON {
                got_beacon_screen = true;
            }
        } else if pid == packet_ids::play::clientbound::SET_BORDER_SIZE {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:set_border_size");
            assert_eq!(reenc, raw);
            got_border_size = true;
        } else if pid == packet_ids::play::clientbound::COMMAND_SUGGESTIONS {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:command_suggestions");
            assert_eq!(reenc, raw);
            got_cmd_sugg = true;
        }
        if got_jukebox_play
            && got_stop_sound
            && got_wither_add
            && got_beacon_screen
            && got_border_size
            && got_cmd_sugg
        {
            break;
        }
    }
    assert!(got_jukebox_play, "Expected Jukebox record playback LevelEvent(1010)");
    assert!(got_stop_sound, "Expected oracle-verified StopSound on Jukebox eject");
    assert!(got_wither_add, "Expected Wither Boss AddEntity from T-pattern placement");
    assert!(got_beacon_screen, "Expected Beacon OpenScreen");
    assert!(got_border_size, "Expected oracle-verified SetBorderSize from /worldborder");
    assert!(got_cmd_sugg, "Expected oracle-verified CommandSuggestions");

    // 16. Jigsaw structure command, Survival Death Screen (PlayerCombatKill), & End Dragon Fight!
    for cmd in [
        "place jigsaw minecraft:village/plains/town_centers 2 50 -60 50",
        "gamemode survival",
        "kill @p",
    ] {
        c1.write_raw_packet(&encode_serverbound_chat_command(cmd))
            .await
            .unwrap();
    }

    let mut got_jigsaw_chat = false;
    let mut got_combat_kill = false;
    for _ in 0..10_000 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::SYSTEM_CHAT {
            if let Ok(mc_nbt::NbtTag::String(s)) = r.read_nbt_network() {
                if s.contains("Placed jigsaw minecraft:village/plains/town_centers") {
                    got_jigsaw_chat = true;
                }
            }
        } else if pid == packet_ids::play::clientbound::PLAYER_COMBAT_KILL {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:player_combat_kill");
            assert_eq!(reenc, raw);
            got_combat_kill = true;
        }
        if got_jigsaw_chat && got_combat_kill {
            break;
        }
    }
    assert!(got_jigsaw_chat, "Expected /place jigsaw assembly success message");
    assert!(got_combat_kill, "Expected oracle-verified PlayerCombatKill on /kill @p");

    // Respawn & enter The End to trigger EndDragonFight BossBar!
    c1.write_raw_packet(&encode_serverbound_client_command(ClientCommandAction::PerformRespawn))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("dimension the_end"))
        .await
        .unwrap();

    let dragon_type_id =
        static_registry_protocol_id("minecraft:entity_type", "minecraft:ender_dragon").unwrap();
    let crystal_type_id =
        static_registry_protocol_id("minecraft:entity_type", "minecraft:end_crystal").unwrap();
    let mut got_end_respawn = false;
    let mut got_dragon_boss = false;
    let mut got_dragon_entity = false;
    let mut first_crystal_eid = None;
    for _ in 0..10_000 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::RESPAWN {
            got_end_respawn = true;
        } else if pid == packet_ids::play::clientbound::BOSS_EVENT {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:boss_event");
            assert_eq!(reenc, raw);
            got_dragon_boss = true;
        } else if pid == packet_ids::play::clientbound::ADD_ENTITY {
            let eid = r.read_varint().unwrap();
            let _uuid = r.read_uuid().unwrap();
            let etype = r.read_varint().unwrap();
            if etype == dragon_type_id {
                got_dragon_entity = true;
            } else if etype == crystal_type_id && first_crystal_eid.is_none() {
                first_crystal_eid = Some(eid);
            }
        }
        if got_end_respawn && got_dragon_boss && got_dragon_entity && first_crystal_eid.is_some() {
            break;
        }
    }
    assert!(got_end_respawn, "Expected Respawn into minecraft:the_end");
    assert!(got_dragon_boss, "Expected Ender Dragon BossEvent upon entering The End");
    assert!(got_dragon_entity, "Expected visible Ender Dragon AddEntity");
    let crystal_eid = first_crystal_eid.expect("Expected visible End Crystal AddEntity");

    // 17. Option 1 Client Playability: Crystal Destruction, UpdateAdvancements Toast,
    //     EditBook Signing, Elytra Gliding, & Firework Rocket Boost!
    c1.write_raw_packet(&encode_serverbound_attack(crystal_eid))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("give @p obsidian"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("gamemode creative"))
        .await
        .unwrap();
    let writable_book = ItemStack::from_name("minecraft:writable_book", 1).unwrap();
    c1.write_raw_packet(&encode_sb_set_carried_item(0)).await.unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(36, &writable_book))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_sb_edit_book(0, &["SiliconMC 26.3!"], Some("Chronicle")))
        .await
        .unwrap();

    let elytra = ItemStack::from_name("minecraft:elytra", 1).unwrap();
    let firework = ItemStack::from_name("minecraft:firework_rocket", 8).unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(6, &elytra))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(36, &firework))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_sb_move_pos_air(100.5, 55.0, 0.5))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_player_command(
        1,
        player_command_action::START_FALL_FLYING,
        0,
    ))
    .await
    .unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item(
        InteractionHand::MainHand,
        150,
        0.0,
        -15.0,
    ))
    .await
    .unwrap();

    let written_book_id = mc_data::items::item_by_name("minecraft:written_book").unwrap().id;
    let mut got_crystal_removed = false;
    let mut got_adv_toast = false;
    let mut got_written_book_slot = false;
    let mut got_glide_meta = false;
    let mut got_firework_motion = false;
    for _ in 0..5_000 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::REMOVE_ENTITIES {
            let cnt = r.read_varint().unwrap();
            for _ in 0..cnt {
                if r.read_varint().unwrap() == crystal_eid {
                    got_crystal_removed = true;
                }
            }
        } else if pid == packet_ids::play::clientbound::UPDATE_ADVANCEMENTS {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:update_advancements");
            assert_eq!(reenc.len(), raw.len(), "Live TCP {pt} length mismatch");
            got_adv_toast = true;
        } else if pid == packet_ids::play::clientbound::CONTAINER_SET_SLOT {
            let cid = r.read_i8().unwrap_or(0);
            let _sid = r.read_varint().unwrap();
            let slot = r.read_i16().unwrap();
            let count = r.read_varint().unwrap_or(0);
            if cid == 0 && slot == 36 && count > 0 {
                let item_id = r.read_varint().unwrap_or(0) as u16;
                if item_id == written_book_id {
                    got_written_book_slot = true;
                }
            }
        } else if pid == packet_ids::play::clientbound::SET_ENTITY_DATA {
            let _eid = r.read_varint().unwrap();
            let idx = r.read_u8().unwrap_or(255);
            let ser = r.read_varint().unwrap_or(-1);
            if idx == 0 && ser == 0 {
                let flags = r.read_i8().unwrap_or(0);
                if (flags as u8 & 0x80) != 0 {
                    got_glide_meta = true;
                }
            }
        } else if pid == packet_ids::play::clientbound::SET_ENTITY_MOTION {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:set_entity_motion");
            assert_eq!(reenc, raw);
            got_firework_motion = true;
        }
        if got_crystal_removed
            && got_adv_toast
            && got_written_book_slot
            && got_glide_meta
            && got_firework_motion
        {
            break;
        }
    }
    assert!(got_crystal_removed, "Expected End Crystal RemoveEntities upon attack");
    assert!(got_adv_toast, "Expected oracle-verified UpdateAdvancements toast packet");
    assert!(got_written_book_slot, "Expected EditBook to sign slot 36 into written_book");
    assert!(got_glide_meta, "Expected Elytra fall-flying SetEntityData byte(0, 0x80)");
    assert!(got_firework_motion, "Expected oracle-verified SetEntityMotion firework boost");

    // 18. Wave 1 Parity Integration: Extra4 Play codecs, PlaceRecipe, Crafter, CartographyTable, TagQuery
    c1.write_raw_packet(&encode_serverbound_move_pos(100.5, 50.0, 0.5))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_sb_play_client_information("en_us", 6))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_sb_player_loaded()).await.unwrap();
    c1.write_raw_packet(&encode_sb_change_game_mode(0)).await.unwrap();
    c1.write_raw_packet(&encode_sb_change_game_mode(1)).await.unwrap();
    c1.write_raw_packet(&encode_sb_play_ping_request(777_123_456))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_sb_set_game_rule(&[("keepInventory", "true")]))
        .await
        .unwrap();

    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 101 50 0 crafting_table"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 102 50 0 crafter"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 103 50 0 cartography_table"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 104 50 0 jigsaw"))
        .await
        .unwrap();

    let planks = ItemStack::from_name("minecraft:oak_planks", 8).unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(37, &planks))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(101, 50, 0),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 1.0,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        160,
    ))
    .await
    .unwrap();

    let mut crafting_cid: Option<i32> = None;
    let mut got_pong = false;
    let mut got_gamerule = false;
    let mut got_gm_switch = false;
    for _ in 0..1_000 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::PONG_RESPONSE {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:pong_response");
            assert_eq!(reenc, raw);
            assert_eq!(r.read_i64().unwrap(), 777_123_456);
            got_pong = true;
        } else if pid == packet_ids::play::clientbound::GAME_RULE_VALUES {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:game_rule_values");
            assert_eq!(reenc, raw);
            got_gamerule = true;
        } else if pid == packet_ids::play::clientbound::GAME_EVENT {
            if r.read_u8().unwrap_or(0) == 3 {
                got_gm_switch = true;
            }
        } else if pid == packet_ids::play::clientbound::OPEN_SCREEN {
            let cid = r.read_varint().unwrap();
            let mtype = r.read_varint().unwrap();
            if mtype == menu_types::CRAFTING {
                crafting_cid = Some(cid);
            }
        }
        if got_pong && got_gamerule && got_gm_switch && crafting_cid.is_some() {
            break;
        }
    }
    assert!(got_pong, "Expected oracle-verified PongResponse to Play PingRequest");
    assert!(got_gamerule, "Expected oracle-verified GameRuleValues broadcast");
    assert!(got_gm_switch, "Expected GameEvent after ChangeGameMode");
    let craft_cid = crafting_cid.expect("Expected Crafting OpenScreen");

    let planks_id = mc_data::items::item_by_name("minecraft:oak_planks").unwrap().id;
    let craft_tbl_out = mc_data::items::item_by_name("minecraft:crafting_table").unwrap().id;
    let ct_recipe_idx = mc_data::recipes::SHAPED_RECIPES
        .iter()
        .position(|r| r.result_item == craft_tbl_out && r.cells[0].matches(planks_id))
        .unwrap();
    c1.write_raw_packet(&encode_sb_place_recipe(craft_cid, (ct_recipe_idx + 1) as i32, false))
        .await
        .unwrap();

    let mut got_placed_recipe = false;
    for _ in 0..500 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::CONTAINER_SET_CONTENT {
            let cid = r.read_varint().unwrap();
            let _sid = r.read_varint().unwrap();
            let len = r.read_varint().unwrap();
            if cid == craft_cid && len > 0 {
                let cnt = r.read_varint().unwrap_or(0);
                if cnt > 0 && r.read_varint().unwrap_or(0) == craft_tbl_out as i32 {
                    got_placed_recipe = true;
                    break;
                }
            }
        }
    }
    assert!(got_placed_recipe, "Expected PlaceRecipe to populate Crafting Table slot 0 with crafting_table");
    c1.write_raw_packet(&encode_serverbound_container_close(craft_cid))
        .await
        .unwrap();

    // Open Crafter, toggle slot 4 disabled via ContainerSlotStateChanged, verify ContainerSetData
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(102, 50, 0),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 1.0,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        161,
    ))
    .await
    .unwrap();
    let mut crafter_cid: Option<i32> = None;
    for _ in 0..500 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        if r.read_varint().unwrap() == packet_ids::play::clientbound::OPEN_SCREEN {
            let cid = r.read_varint().unwrap();
            if r.read_varint().unwrap() == menu_types::CRAFTER_3X3 {
                crafter_cid = Some(cid);
                break;
            }
        }
    }
    let cr_cid = crafter_cid.expect("Expected Crafter OpenScreen");
    c1.write_raw_packet(&encode_sb_container_slot_state_changed(4, cr_cid, false))
        .await
        .unwrap();
    let mut got_slot_disabled = false;
    for _ in 0..500 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        if r.read_varint().unwrap() == packet_ids::play::clientbound::CONTAINER_SET_DATA {
            let cid = r.read_varint().unwrap();
            let prop = r.read_i16().unwrap();
            let val = r.read_i16().unwrap();
            if cid == cr_cid && prop == 4 && val == 1 {
                got_slot_disabled = true;
                break;
            }
        }
    }
    assert!(got_slot_disabled, "Expected ContainerSetData(slot=4, val=1) on Crafter");
    c1.write_raw_packet(&encode_serverbound_container_close(cr_cid))
        .await
        .unwrap();

    // Open Cartography Table + SetJigsawBlock + BlockEntityTagQuery -> TagQuery
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(103, 50, 0),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 1.0,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        162,
    ))
    .await
    .unwrap();
    c1.write_raw_packet(&encode_sb_set_jigsaw_block(
        BlockPos::new(104, 50, 0),
        "silicon:start",
        "minecraft:empty",
        "minecraft:empty",
        "minecraft:air",
        "rollable",
        0,
        0,
    ))
    .await
    .unwrap();
    c1.write_raw_packet(&encode_sb_block_entity_tag_query(77, BlockPos::new(104, 50, 0)))
        .await
        .unwrap();
    let mut got_cartography = false;
    let mut got_tag_query = false;
    for _ in 0..500 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::OPEN_SCREEN {
            let cid = r.read_varint().unwrap();
            if r.read_varint().unwrap() == menu_types::CARTOGRAPHY_TABLE {
                got_cartography = true;
                c1.write_raw_packet(&encode_serverbound_container_close(cid))
                    .await
                    .unwrap();
            }
        } else if pid == packet_ids::play::clientbound::TAG_QUERY {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:tag_query");
            assert_eq!(reenc, raw);
            assert_eq!(r.read_varint().unwrap(), 77);
            got_tag_query = true;
        }
        if got_cartography && got_tag_query {
            break;
        }
    }
    assert!(got_cartography, "Expected Cartography Table OpenScreen");
    assert!(got_tag_query, "Expected oracle-verified TagQuery response");

    // 19. Wave 2 Parity Integration: EnderChest + BlockEvent, NoteBlock + Bell,
    //     Water Bucket placement/pickup, Totem of Undying (EntityEvent 35 + Postmortal)
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 105 50 0 ender_chest"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 106 50 0 note_block"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 107 50 0 bell"))
        .await
        .unwrap();

    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(105, 50, 0),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 1.0,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        170,
    ))
    .await
    .unwrap();

    let mut ender_cid: Option<i32> = None;
    let mut got_ec_open_anim = false;
    for _ in 0..500 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::OPEN_SCREEN {
            let cid = r.read_varint().unwrap();
            if r.read_varint().unwrap() == menu_types::GENERIC_9X3 {
                ender_cid = Some(cid);
            }
        } else if pid == packet_ids::play::clientbound::BLOCK_EVENT {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:block_event");
            assert_eq!(reenc, raw);
            got_ec_open_anim = true;
        }
        if ender_cid.is_some() && got_ec_open_anim {
            break;
        }
    }
    let ec_cid = ender_cid.expect("Expected Ender Chest OpenScreen");
    assert!(got_ec_open_anim, "Expected oracle-verified BlockEvent open animation on EnderChest");
    c1.write_raw_packet(&encode_serverbound_container_close(ec_cid))
        .await
        .unwrap();

    // Test Note Block + Bell BlockEvents & Sound
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(106, 50, 0),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 1.0,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        171,
    ))
    .await
    .unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(107, 50, 0),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 1.0,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        172,
    ))
    .await
    .unwrap();

    // Give Water Bucket + Totem of Undying in Creative, switch to Survival, place & pickup water,
    // then trigger lethal fall to test Totem of Undying saving life!
    let water_bucket = ItemStack::from_name("minecraft:water_bucket", 1).unwrap();
    let totem = ItemStack::from_name("minecraft:totem_of_undying", 1).unwrap();
    c1.write_raw_packet(&encode_sb_set_carried_item(0)).await.unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(36, &water_bucket))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(45, &totem))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_sb_change_game_mode(0)).await.unwrap();

    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(100, 49, 1),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 1.0,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        173,
    ))
    .await
    .unwrap();
    c1.write_raw_packet(&encode_sb_move_pos_air(100.5, 90.0, 0.5))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_move_pos(100.5, 50.0, 0.5))
        .await
        .unwrap();

    let empty_bucket_id = mc_data::items::item_by_name("minecraft:bucket").unwrap().id;
    let mut got_empty_bucket = false;
    let mut got_totem_event = false;
    let mut got_postmortal_adv = false;
    let mut got_sound = false;
    for _ in 0..1_000 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::CONTAINER_SET_SLOT {
            let cid = r.read_i8().unwrap_or(0);
            let _sid = r.read_varint().unwrap();
            let slot = r.read_i16().unwrap();
            let cnt = r.read_varint().unwrap_or(0);
            if cid == 0 && slot == 36 && cnt > 0 && r.read_varint().unwrap_or(0) == empty_bucket_id as i32 {
                got_empty_bucket = true;
            }
        } else if pid == packet_ids::play::clientbound::ENTITY_EVENT {
            let _eid = r.read_i32().unwrap();
            if r.read_i8().unwrap_or(0) == 35 {
                got_totem_event = true;
            }
        } else if pid == packet_ids::play::clientbound::UPDATE_ADVANCEMENTS {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:update_advancements");
            assert_eq!(reenc.len(), raw.len());
            got_postmortal_adv = true;
        } else if pid == packet_ids::play::clientbound::SOUND {
            got_sound = true;
        }
        if got_empty_bucket && got_totem_event && got_postmortal_adv && got_sound {
            break;
        }
    }
    assert!(got_sound, "Expected Sound packet for NoteBlock/Bell");
    assert!(got_empty_bucket, "Expected water_bucket placement to convert slot 36 into bucket");
    assert!(got_totem_event, "Expected Totem EntityEvent(35) on lethal fall");
    assert!(got_postmortal_adv, "Expected Postmortal UpdateAdvancements toast on Totem use");

    // 20. Wave 3 Parity Integration: Potion drinking (Swiftness -> UpdateMobEffect + UpdateAttributes + glass_bottle)
    //     and Milk Bucket clearing (RemoveMobEffect + bucket)
    let swift_potion = mc_world::make_potion_stack("minecraft:potion", "minecraft:swiftness").unwrap();
    c1.write_raw_packet(&encode_sb_change_game_mode(1)).await.unwrap();
    c1.write_raw_packet(&encode_sb_set_carried_item(0)).await.unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(36, &swift_potion))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_sb_change_game_mode(0)).await.unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item(InteractionHand::MainHand, 180, 0.0, 0.0))
        .await
        .unwrap();

    let glass_bottle_id = mc_data::items::item_by_name("minecraft:glass_bottle").unwrap().id;
    let mut got_speed_effect = false;
    let mut got_speed_attr = false;
    let mut got_glass_bottle = false;
    for _ in 0..500 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::UPDATE_MOB_EFFECT {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:update_mob_effect");
            assert_eq!(reenc, raw);
            got_speed_effect = true;
        } else if pid == packet_ids::play::clientbound::UPDATE_ATTRIBUTES {
            let (pt, _, reenc) =
                with_oracle(|o| o.packet_roundtrip("play", "clientbound", &raw)).unwrap();
            assert_eq!(pt, "minecraft:update_attributes");
            assert_eq!(reenc, raw);
            got_speed_attr = true;
        } else if pid == packet_ids::play::clientbound::CONTAINER_SET_SLOT {
            let cid = r.read_i8().unwrap_or(0);
            let _sid = r.read_varint().unwrap();
            let slot = r.read_i16().unwrap();
            let cnt = r.read_varint().unwrap_or(0);
            if cid == 0 && slot == 36 && cnt > 0 && r.read_varint().unwrap_or(0) == glass_bottle_id as i32 {
                got_glass_bottle = true;
            }
        }
        if got_speed_effect && got_speed_attr && got_glass_bottle {
            break;
        }
    }
    assert!(got_speed_effect, "Expected UpdateMobEffect after drinking swiftness potion");
    assert!(got_speed_attr, "Expected oracle-verified UpdateAttributes for Speed modifier");
    assert!(got_glass_bottle, "Expected slot 36 to become glass_bottle after drinking potion");

    let milk_bucket = ItemStack::from_name("minecraft:milk_bucket", 1).unwrap();
    c1.write_raw_packet(&encode_sb_change_game_mode(1)).await.unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(36, &milk_bucket))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_sb_change_game_mode(0)).await.unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item(InteractionHand::MainHand, 181, 0.0, 0.0))
        .await
        .unwrap();

    let mut got_remove_effect = false;
    let mut got_milk_empty = false;
    for _ in 0..500 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::REMOVE_MOB_EFFECT {
            got_remove_effect = true;
        } else if pid == packet_ids::play::clientbound::CONTAINER_SET_SLOT {
            let cid = r.read_i8().unwrap_or(0);
            let _sid = r.read_varint().unwrap();
            let slot = r.read_i16().unwrap();
            let cnt = r.read_varint().unwrap_or(0);
            if cid == 0 && slot == 36 && cnt > 0 && r.read_varint().unwrap_or(0) == empty_bucket_id as i32 {
                got_milk_empty = true;
            }
        }
        if got_remove_effect && got_milk_empty {
            break;
        }
    }
    assert!(got_remove_effect, "Expected RemoveMobEffect after drinking milk_bucket");
    assert!(got_milk_empty, "Expected slot 36 to become bucket after drinking milk_bucket");

    // 21. Wave 4 Parity Integration: Axe Log Stripping, Hoe Tilling, Ore Mining XP, Bow Arrow Consumption
    c1.write_raw_packet(&encode_sb_change_game_mode(1)).await.unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 100 50 -2 oak_log"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 101 49 -2 grass_block"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 101 50 -2 air"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 102 50 -2 diamond_ore"))
        .await
        .unwrap();

    let diamond_axe = ItemStack::from_name("minecraft:diamond_axe", 1).unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(36, &diamond_axe))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(100, 50, -2),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 1.0,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        190,
    ))
    .await
    .unwrap();

    let diamond_hoe = ItemStack::from_name("minecraft:diamond_hoe", 1).unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(36, &diamond_hoe))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(101, 49, -2),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 1.0,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        191,
    ))
    .await
    .unwrap();

    let bow = ItemStack::from_name("minecraft:bow", 1).unwrap();
    let arrows = ItemStack::from_name("minecraft:arrow", 2).unwrap();
    let iron_pick = ItemStack::from_name("minecraft:iron_pickaxe", 1).unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(36, &iron_pick))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_sb_change_game_mode(0)).await.unwrap();
    c1.write_raw_packet(&encode_serverbound_player_action(
        PlayerActionType::StopDestroyBlock,
        BlockPos::new(102, 50, -2),
        Direction::Up,
        192,
    ))
    .await
    .unwrap();
    c1.write_raw_packet(&encode_sb_change_game_mode(1)).await.unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(36, &bow))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(37, &arrows))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_sb_change_game_mode(0)).await.unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item(InteractionHand::MainHand, 193, 0.0, 0.0))
        .await
        .unwrap();

    let stripped_log_id = mc_data::default_state_id("minecraft:stripped_oak_log").unwrap().0 as i32;
    let farmland_id = mc_data::default_state_id("minecraft:farmland").unwrap().0 as i32;
    let arrow_item_id = mc_data::items::item_by_name("minecraft:arrow").unwrap().id as i32;
    let mut got_stripped = false;
    let mut got_farmland = false;
    let mut got_ore_xp = false;
    let mut got_arrow_consumed = false;
    for _ in 0..800 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::BLOCK_UPDATE {
            let pos = r.read_block_pos().unwrap();
            let st = r.read_varint().unwrap();
            if pos == BlockPos::new(100, 50, -2) && st == stripped_log_id {
                got_stripped = true;
            } else if pos == BlockPos::new(101, 49, -2) && st == farmland_id {
                got_farmland = true;
            }
        } else if pid == packet_ids::play::clientbound::SET_EXPERIENCE {
            got_ore_xp = true;
        } else if pid == packet_ids::play::clientbound::CONTAINER_SET_SLOT {
            let cid = r.read_i8().unwrap_or(0);
            let _sid = r.read_varint().unwrap();
            let slot = r.read_i16().unwrap();
            let cnt = r.read_varint().unwrap_or(0);
            if cid == 0 && slot == 37 && cnt == 1 && r.read_varint().unwrap_or(0) == arrow_item_id {
                got_arrow_consumed = true;
            }
        }
        if got_stripped && got_farmland && got_ore_xp && got_arrow_consumed {
            break;
        }
    }
    assert!(got_stripped, "Expected Axe right-click to strip oak_log -> stripped_oak_log");
    assert!(got_farmland, "Expected Hoe right-click to till grass_block -> farmland");
    assert!(got_ore_xp, "Expected SetExperience upon mining diamond_ore in Survival");
    assert!(got_arrow_consumed, "Expected Bow use in Survival to consume 1 arrow from slot 37");

    // Step 22: Split-TCP chunk burst stability, SwapItemWithOffhand, XP bottle, Fall damage (water vs stone), and wrong-tool harvest gating
    c1.write_raw_packet(&encode_sb_change_game_mode(1)).await.unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("effect give @p minecraft:instant_health 1 5"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 105 49 -2 water"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 105 50 -2 air"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 106 49 -2 stone"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 106 50 -2 air"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 107 50 -2 obsidian"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 108 50 -2 stone"))
        .await
        .unwrap();
    let emerald = ItemStack::from_name("minecraft:emerald", 1).unwrap();
    let xp_bottle = ItemStack::from_name("minecraft:experience_bottle", 1).unwrap();
    let stone_pick = ItemStack::from_name("minecraft:iron_pickaxe", 1).unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(38, &emerald))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(39, &xp_bottle))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_set_creative_mode_slot(40, &stone_pick))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_sb_set_carried_item(2)).await.unwrap();
    c1.write_raw_packet(&encode_serverbound_player_action(
        PlayerActionType::SwapItemWithOffhand,
        BlockPos::new(0, 0, 0),
        Direction::Down,
        194,
    ))
    .await
    .unwrap();

    // Trigger Survival Experience Bottle + view-distance burst + obsidian wrong-tool break + stone pickaxe break + fall in water vs stone
    c1.write_raw_packet(&encode_sb_change_game_mode(0)).await.unwrap();
    c1.write_raw_packet(&encode_sb_set_carried_item(3)).await.unwrap();
    c1.write_raw_packet(&encode_serverbound_use_item(InteractionHand::MainHand, 195, 0.0, 0.0))
        .await
        .unwrap();
    // Mine obsidian with empty hand -> should break without dropping
    c1.write_raw_packet(&encode_sb_set_carried_item(8)).await.unwrap();
    c1.write_raw_packet(&encode_serverbound_player_action(
        PlayerActionType::StopDestroyBlock,
        BlockPos::new(107, 50, -2),
        Direction::Up,
        196,
    ))
    .await
    .unwrap();
    // Mine stone with iron_pickaxe -> MUST spawn dropped item entity (proving earlier obsidian drop window elapsed)
    c1.write_raw_packet(&encode_sb_set_carried_item(4)).await.unwrap();
    c1.write_raw_packet(&encode_serverbound_player_action(
        PlayerActionType::StopDestroyBlock,
        BlockPos::new(108, 50, -2),
        Direction::Up,
        197,
    ))
    .await
    .unwrap();
    // Concurrent view-distance resize + movement bursts across split connection
    c1.write_raw_packet(&encode_sb_play_client_information("en_us", 4))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_sb_move_pos_air(105.5, 58.0, -1.5))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_move_pos(105.5, 49.0, -1.5))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_sb_move_pos_air(106.5, 58.0, -1.5))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_move_pos(106.5, 50.0, -1.5))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_sb_play_client_information("en_us", 2))
        .await
        .unwrap();

    let emerald_id = mc_data::items::item_by_name("minecraft:emerald").unwrap().id as i32;
    let item_etype_id = mc_data::static_registry_protocol_id("minecraft:entity_type", "minecraft:item").unwrap();
    let mut got_offhand_emerald = false;
    let mut got_stone_fall_dmg = false;
    let mut saw_xp_bottle_xp = false;
    let mut obsidian_dropped = false;
    let mut got_cobble_drop = false;
    let mut obs_cleared = false;
    for _ in 0..800 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::CONTAINER_SET_SLOT {
            let cid = r.read_i8().unwrap_or(0);
            let _sid = r.read_varint().unwrap();
            let slot = r.read_i16().unwrap();
            let cnt = r.read_varint().unwrap_or(0);
            if cid == 0 && slot == 45 && cnt == 1 && r.read_varint().unwrap_or(0) == emerald_id {
                got_offhand_emerald = true;
            }
        } else if pid == packet_ids::play::clientbound::SET_HEALTH {
            let hp = r.read_f32().unwrap_or(20.0);
            if (14.5..=15.5).contains(&hp) {
                got_stone_fall_dmg = true;
            }
        } else if pid == packet_ids::play::clientbound::SET_EXPERIENCE {
            saw_xp_bottle_xp = true;
        } else if pid == packet_ids::play::clientbound::BLOCK_UPDATE {
            let pos = r.read_block_pos().unwrap();
            let st = r.read_varint().unwrap();
            if pos == BlockPos::new(107, 50, -2) && st == 0 {
                obs_cleared = true;
            }
        } else if pid == packet_ids::play::clientbound::ADD_ENTITY {
            let _eid = r.read_varint().unwrap();
            let _uid = r.read_uuid().unwrap();
            let etype = r.read_varint().unwrap();
            let ex = r.read_f64().unwrap();
            let _ey = r.read_f64().unwrap();
            let ez = r.read_f64().unwrap();
            if etype == item_etype_id && (ex - 107.5).abs() < 0.5 && (ez - (-1.5)).abs() < 0.5 {
                obsidian_dropped = true;
            } else if etype == item_etype_id && (ex - 108.5).abs() < 0.5 && (ez - (-1.5)).abs() < 0.5 {
                got_cobble_drop = true;
            }
        }
        if got_offhand_emerald && got_stone_fall_dmg && saw_xp_bottle_xp && obs_cleared && got_cobble_drop {
            break;
        }
    }
    assert!(got_offhand_emerald, "Expected SwapItemWithOffhand to move emerald to slot 45");
    assert!(got_stone_fall_dmg, "Expected 8-block fall onto stone (after 0-dmg water fall) to deal fall damage");
    assert!(saw_xp_bottle_xp, "Expected experience_bottle to grant SetExperience");
    assert!(obs_cleared && !obsidian_dropped, "Expected bare-hand obsidian mining to clear block without item drop");
    assert!(got_cobble_drop, "Expected mining stone with iron_pickaxe to drop cobblestone");

    // Step 23: Multi-dimension /fill in The End, Critical Hit melee Animate(CRITICAL_HIT), & clean /dimension overworld return
    c1.write_raw_packet(&encode_serverbound_chat_command("fill 110 50 -2 111 50 -2 gold_block"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("summon cow 106 50 -2"))
        .await
        .unwrap();
    let cow_etype_id = mc_data::static_registry_protocol_id("minecraft:entity_type", "minecraft:cow").unwrap();
    let gold_id = mc_data::default_state_id("minecraft:gold_block").unwrap().0 as i32;
    let mut got_fill_0 = false;
    let mut got_fill_1 = false;
    let mut spawned_cow_eid = None;
    for _ in 0..800 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::BLOCK_UPDATE {
            let pos = r.read_block_pos().unwrap();
            let st = r.read_varint().unwrap();
            if pos == BlockPos::new(110, 50, -2) && st == gold_id {
                got_fill_0 = true;
            } else if pos == BlockPos::new(111, 50, -2) && st == gold_id {
                got_fill_1 = true;
            }
        } else if pid == packet_ids::play::clientbound::ADD_ENTITY {
            let eid = r.read_varint().unwrap();
            let _uid = r.read_uuid().unwrap();
            let etype = r.read_varint().unwrap();
            if etype == cow_etype_id {
                spawned_cow_eid = Some(eid);
            }
        }
        if got_fill_0 && got_fill_1 && spawned_cow_eid.is_some() {
            break;
        }
    }
    assert!(got_fill_0 && got_fill_1, "Expected /fill in active End dimension to place gold_block");
    let cow_eid = spawned_cow_eid.expect("Expected summoned cow entity");

    // Fall slightly in air (on_ground = false, fall_distance > 0) and Attack cow -> CRITICAL_HIT
    c1.write_raw_packet(&encode_sb_move_pos_air(106.5, 52.0, -1.5))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_sb_move_pos_air(106.5, 51.4, -1.5))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_attack(cow_eid))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("dimension overworld"))
        .await
        .unwrap();
    let mut got_crit_anim = false;
    let mut got_overworld_respawn = false;
    for _ in 0..800 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::ANIMATE {
            let eid = r.read_varint().unwrap();
            let act = r.read_u8().unwrap_or(255);
            if eid == cow_eid && act == mc_proto::animate_action::CRITICAL_HIT {
                got_crit_anim = true;
            }
        } else if pid == packet_ids::play::clientbound::RESPAWN {
            got_overworld_respawn = true;
        }
        if got_crit_anim && got_overworld_respawn {
            break;
        }
    }
    assert!(got_crit_anim, "Expected falling Attack to emit Animate(CRITICAL_HIT)");
    assert!(got_overworld_respawn, "Expected /dimension overworld to respawn player cleanly");

    // Step 24: Multi-dimension scheduled ticks & entity dimension isolation (Nether FallingBlock)
    let stone_id = default_state_id("minecraft:stone").unwrap().0 as i32;
    let sand_id = default_state_id("minecraft:sand").unwrap().0 as i32;
    let falling_etype_id =
        static_registry_protocol_id("minecraft:entity_type", "minecraft:falling_block").unwrap() as i32;
    assert_ne!(stone_id, sand_id);
    c1.write_raw_packet(&encode_serverbound_chat_command("dimension nether"))
        .await
        .unwrap();
    let mut got_nether_respawn2 = false;
    let mut got_nether_pos2 = false;
    for _ in 0..2000 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::RESPAWN {
            got_nether_respawn2 = true;
        } else if got_nether_respawn2 && pid == packet_ids::play::clientbound::PLAYER_POSITION {
            got_nether_pos2 = true;
            break;
        }
    }
    assert!(got_nether_respawn2 && got_nether_pos2, "Expected /dimension nether respawn and teleport in Step 24");

    // Create floor at (4, 62, 4), air at (4, 63, 4), then unsupported sand at (4, 64, 4) -> Nether scheduler spawns FallingBlock & solidifies at (4, 63, 4)
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 4 62 4 minecraft:stone"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 4 63 4 minecraft:air"))
        .await
        .unwrap();
    c1.write_raw_packet(&encode_serverbound_chat_command("setblock 4 64 4 minecraft:sand"))
        .await
        .unwrap();

    let mut got_nether_falling_entity = false;
    let mut got_nether_sand_landed = false;
    for _ in 0..2000 {
        let raw = tokio::time::timeout(std::time::Duration::from_secs(4), c1.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::ADD_ENTITY {
            let _eid = r.read_varint().unwrap();
            let _uid = r.read_uuid().unwrap();
            let etype = r.read_varint().unwrap();
            if etype == falling_etype_id {
                got_nether_falling_entity = true;
            }
        } else if pid == packet_ids::play::clientbound::BLOCK_UPDATE {
            let pos = r.read_block_pos().unwrap();
            let st = r.read_varint().unwrap();
            if pos == BlockPos::new(4, 63, 4) && st == sand_id {
                got_nether_sand_landed = true;
            }
        }
        if got_nether_falling_entity && got_nether_sand_landed {
            break;
        }
    }
    assert!(
        got_nether_falling_entity,
        "Expected Nether TickScheduler to spawn FallingBlock entity"
    );
    assert!(
        got_nether_sand_landed,
        "Expected Nether FallingBlock entity to solidify sand at (4, 63, 4)"
    );

    let _ = shutdown_tx.send(());
    let _ = server_task.await;
    let _ = std::fs::remove_dir_all(e2e_world);
}
