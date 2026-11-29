use mc_data::{
    PROTOCOL_VERSION, VERSION_NAME, default_state_id, items::item_by_name, packet_ids,
};
use mc_math::{BlockPos, Vec3};
use mc_oracle::OracleClient;
use mc_proto::{
    BlockHitResult, ClientIntent, Direction, FramedConnection, HandshakeIntention, HashedStack,
    InteractionHand, PacketReader, PacketWriter, encode_sb_play_client_information,
    encode_sb_play_ping_request, encode_sb_player_loaded, encode_serverbound_accept_teleportation,
    encode_serverbound_chat_command, encode_serverbound_container_click,
    encode_serverbound_container_close, encode_serverbound_use_item_on,
};
use mc_server::{MinecraftServer, ServerConfig};
use mc_world::ContainerClickType;
use serde_json::Value;
use std::collections::BTreeSet;
use std::io::{BufRead, BufReader, Write};
use std::net::SocketAddr;
use std::path::PathBuf;
use std::process::{Child, ChildStdin, Command, Stdio};
use std::time::{Duration, Instant};
use tokio::net::TcpStream;
use tokio::sync::oneshot;
use uuid::Uuid;

struct JavaServerGuard {
    child: Child,
    stdin: Option<ChildStdin>,
}

impl Drop for JavaServerGuard {
    fn drop(&mut self) {
        if let Some(mut stdin) = self.stdin.take() {
            let _ = writeln!(stdin, "stop");
            let _ = stdin.flush();
        }
        let deadline = Instant::now() + Duration::from_secs(5);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            std::thread::sleep(Duration::from_millis(100));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn free_tcp_port() -> u16 {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

fn start_real_java_server(port: u16, work_dir: &PathBuf) -> JavaServerGuard {
    let repo_root = OracleClient::repo_root();
    let jar_path = repo_root.join("server.jar");
    assert!(
        jar_path.is_file(),
        "Vanilla server.jar not found at {}",
        jar_path.display()
    );

    std::fs::create_dir_all(work_dir).unwrap();
    // Clean only world state so libraries/versions cache can be reused cleanly across runs
    let _ = std::fs::remove_dir_all(work_dir.join("world"));
    let _ = std::fs::remove_dir_all(work_dir.join("logs"));
    std::fs::write(work_dir.join("eula.txt"), "eula=true\n").unwrap();
    std::fs::write(
        work_dir.join("server.properties"),
        format!(
            "server-ip=127.0.0.1\n\
             server-port={port}\n\
             online-mode=false\n\
             enforce-secure-profile=false\n\
             level-type=minecraft\\:flat\n\
             level-seed=42\n\
             gamemode=survival\n\
             difficulty=normal\n\
             view-distance=2\n\
             simulation-distance=4\n\
             spawn-protection=0\n\
             allow-flight=true\n\
             white-list=false\n\
             enforce-whitelist=false\n\
             pause-when-empty-seconds=0\n\
             enable-status=true\n\
             max-players=20\n"
        ),
    )
    .unwrap();

    let mut child = Command::new("java")
        .arg("-Xmx1G")
        .arg("-jar")
        .arg(&jar_path)
        .arg("--nogui")
        .current_dir(work_dir)
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .expect("Failed to launch vanilla Java server.jar");

    let stdin = child.stdin.take();
    let stdout = child.stdout.take().expect("Missing Java server stdout");
    let stderr = child.stderr.take().expect("Missing Java server stderr");
    // Drain stderr asynchronously so Java never blocks on stderr pipe buffer
    std::thread::spawn(move || {
        let reader = BufReader::new(stderr);
        for _ in reader.lines().map_while(Result::ok) {}
    });

    let (ready_tx, ready_rx) = std::sync::mpsc::channel::<bool>();
    std::thread::spawn(move || {
        let reader = BufReader::new(stdout);
        let mut notified = false;
        for line in reader.lines().map_while(Result::ok) {
            if !notified && line.contains("Done (") {
                notified = true;
                let _ = ready_tx.send(true);
            }
        }
        if !notified {
            let _ = ready_tx.send(false);
        }
    });

    let ready = ready_rx
        .recv_timeout(Duration::from_secs(90))
        .expect("Timed out waiting for vanilla Java server.jar startup");
    assert!(ready, "Vanilla Java server.jar exited before becoming ready");

    JavaServerGuard { child, stdin }
}

async fn query_status(addr: SocketAddr) -> (Value, i64) {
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

    let status_raw = tokio::time::timeout(Duration::from_secs(5), conn.read_raw_packet())
        .await
        .unwrap()
        .unwrap();
    let mut r = PacketReader::new(&status_raw);
    assert_eq!(r.read_varint().unwrap(), packet_ids::status::clientbound::STATUS_RESPONSE);
    let json_str = r.read_string(32767).unwrap();
    let val: Value = serde_json::from_str(&json_str).unwrap();

    let nonce = 0x1122_3344_5566_7788_i64;
    let mut ping = PacketWriter::new();
    ping.write_varint(packet_ids::status::serverbound::PING_REQUEST);
    ping.write_i64(nonce);
    conn.write_raw_packet(&ping.into_bytes()).await.unwrap();

    let pong_raw = tokio::time::timeout(Duration::from_secs(5), conn.read_raw_packet())
        .await
        .unwrap()
        .unwrap();
    let mut pr = PacketReader::new(&pong_raw);
    assert_eq!(pr.read_varint().unwrap(), packet_ids::status::clientbound::PONG_RESPONSE);
    let echoed = pr.read_i64().unwrap();
    (val, echoed)
}

fn offline_player_uuid(username: &str) -> Uuid {
    // Vanilla UUIDUtil.createOfflinePlayerUUID: UUID.nameUUIDFromBytes(("OfflinePlayer:" + name).getBytes(UTF_8))
    let input = format!("OfflinePlayer:{username}");
    let mut hash = md5_bytes(input.as_bytes());
    hash[6] = (hash[6] & 0x0f) | 0x30;
    hash[8] = (hash[8] & 0x3f) | 0x80;
    Uuid::from_bytes(hash)
}

fn md5_bytes(data: &[u8]) -> [u8; 16] {
    const S: [u32; 64] = [
        7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22, 7, 12, 17, 22,
        5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20, 5, 9, 14, 20,
        4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23, 4, 11, 16, 23,
        6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21, 6, 10, 15, 21,
    ];
    const K: [u32; 64] = [
        0xd76aa478, 0xe8c7b756, 0x242070db, 0xc1bdceee, 0xf57c0faf, 0x4787c62a, 0xa8304613, 0xfd469501,
        0x698098d8, 0x8b44f7af, 0xffff5bb1, 0x895cd7be, 0x6b901122, 0xfd987193, 0xa679438e, 0x49b40821,
        0xf61e2562, 0xc040b340, 0x265e5a51, 0xe9b6c7aa, 0xd62f105d, 0x02441453, 0xd8a1e681, 0xe7d3fbc8,
        0x21e1cde6, 0xc33707d6, 0xf4d50d87, 0x455a14ed, 0xa9e3e905, 0xfcefa3f8, 0x676f02d9, 0x8d2a4c8a,
        0xfffa3942, 0x8771f681, 0x6d9d6122, 0xfde5380c, 0xa4beea44, 0x4bdecfa9, 0xf6bb4b60, 0xbebfbc70,
        0x289b7ec6, 0xeaa127fa, 0xd4ef3085, 0x04881d05, 0xd9d4d039, 0xe6db99e5, 0x1fa27cf8, 0xc4ac5665,
        0xf4292244, 0x432aff97, 0xab9423a7, 0xfc93a039, 0x655b59c3, 0x8f0ccc92, 0xffeff47d, 0x85845dd1,
        0x6fa87e4f, 0xfe2ce6e0, 0xa3014314, 0x4e0811a1, 0xf7537e82, 0xbd3af235, 0x2ad7d2bb, 0xeb86d391,
    ];
    let mut msg = data.to_vec();
    let bit_len = (data.len() as u64) * 8;
    msg.push(0x80);
    while msg.len() % 64 != 56 {
        msg.push(0);
    }
    msg.extend_from_slice(&bit_len.to_le_bytes());

    let (mut a0, mut b0, mut c0, mut d0) = (0x67452301_u32, 0xefcdab89_u32, 0x98badcfe_u32, 0x10325476_u32);
    for chunk in msg.chunks_exact(64) {
        let mut m = [0_u32; 16];
        for (i, w) in m.iter_mut().enumerate() {
            *w = u32::from_le_bytes(chunk[i * 4..i * 4 + 4].try_into().unwrap());
        }
        let (mut a, mut b, mut c, mut d) = (a0, b0, c0, d0);
        for i in 0..64 {
            let (f, g) = match i {
                0..=15 => ((b & c) | ((!b) & d), i),
                16..=31 => ((d & b) | ((!d) & c), (5 * i + 1) % 16),
                32..=47 => (b ^ c ^ d, (3 * i + 5) % 16),
                _ => (c ^ (b | (!d)), (7 * i) % 16),
            };
            let temp = d;
            d = c;
            c = b;
            b = b.wrapping_add(a.wrapping_add(f).wrapping_add(K[i]).wrapping_add(m[g]).rotate_left(S[i]));
            a = temp;
        }
        a0 = a0.wrapping_add(a);
        b0 = b0.wrapping_add(b);
        c0 = c0.wrapping_add(c);
        d0 = d0.wrapping_add(d);
    }
    let mut out = [0_u8; 16];
    out[0..4].copy_from_slice(&a0.to_le_bytes());
    out[4..8].copy_from_slice(&b0.to_le_bytes());
    out[8..12].copy_from_slice(&c0.to_le_bytes());
    out[12..16].copy_from_slice(&d0.to_le_bytes());
    out
}

fn encode_sb_full_chat(msg: &str) -> Vec<u8> {
    let mut w = PacketWriter::new();
    w.write_varint(packet_ids::play::serverbound::CHAT);
    w.write_string(msg);
    w.write_i64(1_700_000_000_000);
    w.write_i64(0);
    w.write_bool(false); // signature absent
    w.write_varint(0); // LastSeenMessages.Update offset
    w.write_raw(&[0u8; 3]); // fixedBitSet(20)
    w.write_u8(0); // checksum = IGNORE_CHECKSUM
    w.into_bytes()
}

fn encode_config_brand_and_info() -> (Vec<u8>, Vec<u8>) {
    let mut brand = PacketWriter::new();
    brand.write_varint(packet_ids::configuration::serverbound::CUSTOM_PAYLOAD);
    brand.write_string("minecraft:brand");
    brand.write_string("vanilla");

    let mut info = PacketWriter::new();
    info.write_varint(packet_ids::configuration::serverbound::CLIENT_INFORMATION);
    info.write_string("en_us");
    info.write_u8(2);
    info.write_varint(0);
    info.write_bool(true);
    info.write_u8(0x7f);
    info.write_varint(1);
    info.write_bool(false);
    info.write_bool(true);
    info.write_varint(0);
    (brand.into_bytes(), info.into_bytes())
}

fn skip_paletted_container(r: &mut PacketReader<'_>, max_indirect_bits: u8, entries: usize) -> Result<(), ()> {
    let bits = r.read_u8().map_err(|_| ())?;
    if bits == 0 {
        let _ = r.read_varint().map_err(|_| ())?;
        return Ok(());
    }
    if bits <= max_indirect_bits {
        let len = r.read_varint().map_err(|_| ())?;
        for _ in 0..len {
            let _ = r.read_varint().map_err(|_| ())?;
        }
    }
    let vals_per_long = 64 / (bits as usize).max(1);
    let longs = (entries + vals_per_long - 1) / vals_per_long;
    for _ in 0..longs {
        let _ = r.read_i64().map_err(|_| ())?;
    }
    Ok(())
}

/// Parse `ClientboundLevelChunkWithLightPacket`'s chunk buffer and count exact decoded `LevelChunkSection`s.
fn parse_chunk_section_count(r: &mut PacketReader<'_>) -> usize {
    let _cx = r.read_i32().unwrap();
    let _cz = r.read_i32().unwrap();
    let hm_cnt = r.read_varint().unwrap();
    for _ in 0..hm_cnt {
        let _ht = r.read_varint().unwrap();
        let arr_len = r.read_varint().unwrap();
        for _ in 0..arr_len {
            let _ = r.read_i64().unwrap();
        }
    }
    let data_len = r.read_varint().unwrap() as usize;
    let sec_bytes = r.read_bytes(data_len).unwrap();
    let mut sr = PacketReader::new(sec_bytes);
    let mut sections = 0usize;
    while sr.remaining() > 0 {
        let _blocks = sr.read_i16().unwrap();
        let _fluids = sr.read_i16().unwrap();
        skip_paletted_container(&mut sr, 8, 4096).expect("Invalid block paletted container");
        skip_paletted_container(&mut sr, 3, 64).expect("Invalid biome paletted container");
        sections += 1;
    }
    assert_eq!(sr.remaining(), 0, "Unconsumed trailing bytes in chunk sections buffer");
    sections
}

#[derive(Debug)]
struct JoinSnapshot {
    login_uuid: Uuid,
    login_name: String,
    saw_compression: bool,
    registries: BTreeSet<String>,
    saw_update_tags: bool,
    levels: Vec<String>,
    dimension_name: String,
    sea_level: i32,
    is_flat: bool,
    is_debug: bool,
    initial_game_type: u8,
    initial_difficulty: Option<u8>,
    saw_abilities: bool,
    saw_commands: bool,
    saw_advancements: bool,
    saw_recipe_book_settings: bool,
    saw_recipe_book_add: bool,
    saw_held_slot: bool,
    saw_container_content: bool,
    chunks_received: usize,
    overworld_chunk_sections: Option<usize>,
}

async fn connect_play_and_snapshot(addr: SocketAddr, username: &str) -> (FramedConnection, JoinSnapshot) {
    let mut conn = FramedConnection::new(TcpStream::connect(addr).await.unwrap());
    let hs = HandshakeIntention {
        protocol_version: PROTOCOL_VERSION,
        host_name: "127.0.0.1".into(),
        port: addr.port(),
        intent: ClientIntent::Login,
    };
    conn.write_raw_packet(&hs.encode()).await.unwrap();

    let mut hello = PacketWriter::new();
    hello.write_varint(packet_ids::login::serverbound::HELLO);
    hello.write_string(username);
    hello.write_uuid(offline_player_uuid(username));
    conn.write_raw_packet(&hello.into_bytes()).await.unwrap();

    let mut saw_compression = false;
    let login_uuid;
    let login_name;
    loop {
        let raw = tokio::time::timeout(Duration::from_secs(10), conn.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::login::clientbound::LOGIN_COMPRESSION {
            saw_compression = true;
            let threshold = r.read_varint().unwrap();
            if threshold >= 0 {
                conn.set_compression_threshold(Some(threshold as usize));
            }
        } else if pid == packet_ids::login::clientbound::LOGIN_FINISHED {
            login_uuid = r.read_uuid().unwrap();
            login_name = r.read_string(16).unwrap();
            break;
        }
    }

    let mut ack = PacketWriter::new();
    ack.write_varint(packet_ids::login::serverbound::LOGIN_ACKNOWLEDGED);
    conn.write_raw_packet(&ack.into_bytes()).await.unwrap();

    let (brand_pkt, cfg_info_pkt) = encode_config_brand_and_info();
    conn.write_raw_packet(&brand_pkt).await.unwrap();
    conn.write_raw_packet(&cfg_info_pkt).await.unwrap();

    let mut registries = BTreeSet::new();
    let mut saw_update_tags = false;
    loop {
        let raw = tokio::time::timeout(Duration::from_secs(10), conn.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::configuration::clientbound::SELECT_KNOWN_PACKS {
            let mut kp = PacketWriter::new();
            kp.write_varint(packet_ids::configuration::serverbound::SELECT_KNOWN_PACKS);
            kp.write_varint(1);
            kp.write_string("minecraft");
            kp.write_string("core");
            kp.write_string(VERSION_NAME);
            conn.write_raw_packet(&kp.into_bytes()).await.unwrap();
        } else if pid == packet_ids::configuration::clientbound::REGISTRY_DATA {
            let reg_id = r.read_string(32767).unwrap();
            registries.insert(reg_id);
        } else if pid == packet_ids::configuration::clientbound::UPDATE_TAGS {
            saw_update_tags = true;
        } else if pid == packet_ids::configuration::clientbound::FINISH_CONFIGURATION {
            let mut fc = PacketWriter::new();
            fc.write_varint(packet_ids::configuration::serverbound::FINISH_CONFIGURATION);
            conn.write_raw_packet(&fc.into_bytes()).await.unwrap();
            break;
        }
    }

    let mut levels = Vec::new();
    let mut dimension_name = String::new();
    let mut sea_level = 0;
    let mut is_flat = false;
    let mut is_debug = true;
    let mut initial_game_type = 255;
    let mut initial_difficulty = None;
    let mut saw_abilities = false;
    let mut saw_commands = false;
    let mut saw_advancements = false;
    let mut saw_recipe_book_settings = false;
    let mut saw_recipe_book_add = false;
    let mut saw_held_slot = false;
    let mut saw_container_content = false;
    let mut chunks_received = 0usize;
    let mut overworld_chunk_sections = None;

    for _ in 0..800 {
        let raw = tokio::time::timeout(Duration::from_secs(10), conn.read_raw_packet())
            .await
            .unwrap()
            .unwrap();
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap();
        if pid == packet_ids::play::clientbound::LOGIN {
            let _eid = r.read_i32().unwrap();
            let _hc = r.read_bool().unwrap();
            let lvl_cnt = r.read_varint().unwrap();
            for _ in 0..lvl_cnt {
                levels.push(r.read_string(32767).unwrap());
            }
            let _max_p = r.read_varint().unwrap();
            let _chunk_r = r.read_varint().unwrap();
            let _sim_d = r.read_varint().unwrap();
            let _rdi = r.read_bool().unwrap();
            let _sds = r.read_bool().unwrap();
            let _dlc = r.read_bool().unwrap();
            let _dim_type = r.read_varint().unwrap();
            dimension_name = r.read_string(32767).unwrap();
            let _hashed_seed = r.read_i64().unwrap();
            initial_game_type = r.read_u8().unwrap();
            let _prev_gm = r.read_i8().unwrap();
            is_debug = r.read_bool().unwrap();
            is_flat = r.read_bool().unwrap();
            let has_death = r.read_bool().unwrap();
            if has_death {
                let _d_dim = r.read_string(32767).unwrap();
                let _d_pos = r.read_block_pos().unwrap();
            }
            let _portal_cd = r.read_varint().unwrap();
            sea_level = r.read_varint().unwrap();
        } else if pid == packet_ids::play::clientbound::CHANGE_DIFFICULTY {
            initial_difficulty = Some(r.read_u8().unwrap());
        } else if pid == packet_ids::play::clientbound::PLAYER_ABILITIES {
            saw_abilities = true;
        } else if pid == packet_ids::play::clientbound::COMMANDS {
            saw_commands = true;
        } else if pid == packet_ids::play::clientbound::UPDATE_ADVANCEMENTS {
            saw_advancements = true;
        } else if pid == packet_ids::play::clientbound::RECIPE_BOOK_SETTINGS {
            saw_recipe_book_settings = true;
        } else if pid == packet_ids::play::clientbound::RECIPE_BOOK_ADD {
            saw_recipe_book_add = true;
        } else if pid == packet_ids::play::clientbound::SET_HELD_SLOT {
            saw_held_slot = true;
        } else if pid == packet_ids::play::clientbound::CONTAINER_SET_CONTENT {
            if r.read_varint().unwrap_or(-1) == 0 {
                saw_container_content = true;
            }
        } else if pid == packet_ids::play::clientbound::KEEP_ALIVE {
            let ka_id = r.read_i64().unwrap();
            let mut ka = PacketWriter::new();
            ka.write_varint(packet_ids::play::serverbound::KEEP_ALIVE);
            ka.write_i64(ka_id);
            conn.write_raw_packet(&ka.into_bytes()).await.unwrap();
        } else if pid == packet_ids::play::clientbound::CHUNK_BATCH_FINISHED {
            let _batch_size = r.read_varint().unwrap();
            let mut ack = PacketWriter::new();
            ack.write_varint(packet_ids::play::serverbound::CHUNK_BATCH_RECEIVED);
            ack.write_f32(20.0);
            conn.write_raw_packet(&ack.into_bytes()).await.unwrap();
        } else if pid == packet_ids::play::clientbound::LEVEL_CHUNK_WITH_LIGHT {
            chunks_received += 1;
            if overworld_chunk_sections.is_none() {
                overworld_chunk_sections = Some(parse_chunk_section_count(&mut r));
            }
        } else if pid == packet_ids::play::clientbound::PLAYER_POSITION {
            let tp_id = r.read_varint().unwrap();
            let px = r.read_f64().unwrap();
            let py = r.read_f64().unwrap();
            let pz = r.read_f64().unwrap();
            let _dx = r.read_f64().unwrap();
            let _dy = r.read_f64().unwrap();
            let _dz = r.read_f64().unwrap();
            let pyaw = r.read_f32().unwrap();
            let ppitch = r.read_f32().unwrap();
            let acc_bytes =
                encode_serverbound_accept_teleportation(tp_id, Vec3::new(px, py, pz), pyaw, ppitch);
            conn.write_raw_packet(&acc_bytes).await.unwrap();
            if chunks_received >= 1 {
                conn.write_raw_packet(&encode_sb_player_loaded()).await.unwrap();
                conn.write_raw_packet(&encode_sb_play_client_information("en_us", 2))
                    .await
                    .unwrap();
                break;
            }
        }
    }

    (
        conn,
        JoinSnapshot {
            login_uuid,
            login_name,
            saw_compression,
            registries,
            saw_update_tags,
            levels,
            dimension_name,
            sea_level,
            is_flat,
            is_debug,
            initial_game_type,
            initial_difficulty,
            saw_abilities,
            saw_commands,
            saw_advancements,
            saw_recipe_book_settings,
            saw_recipe_book_add,
            saw_held_slot,
            saw_container_content,
            chunks_received,
            overworld_chunk_sections,
        },
    )
}

#[derive(Debug, Default)]
struct GameplayOutcome {
    got_pong: bool,
    got_chat_hello: bool,
    got_creative_game_event: bool,
    got_gold_block_update: bool,
    got_fill_emerald_0: bool,
    got_fill_emerald_1: bool,
    lit_lamp_state_id: Option<i32>,
    got_diamond_slot_5: bool,
    oak_log_slot: Option<(i16, i32)>,
    got_crafted_oak_planks_4: bool,
    cow_entity_type_id: Option<i32>,
    got_night_time: bool,
    got_rain_start: bool,
    got_rain_stop: bool,
    got_peaceful_difficulty: bool,
    got_xp_level_5: bool,
    nether_respawn: Option<(String, i32, bool)>,
    nether_chunks: usize,
    nether_chunk_sections: Option<usize>,
    end_respawn: Option<(String, i32, bool)>,
    end_chunks: usize,
    end_chunk_sections: Option<usize>,
}

async fn pump_until<F>(
    conn: &mut FramedConnection,
    out: &mut GameplayOutcome,
    timeout: Duration,
    mut done: F,
) where
    F: FnMut(&GameplayOutcome) -> bool,
{
    let gold_id = default_state_id("minecraft:gold_block").unwrap().0 as i32;
    let emerald_id = default_state_id("minecraft:emerald_block").unwrap().0 as i32;
    let unlit_lamp_id = default_state_id("minecraft:redstone_lamp").unwrap().0 as i32;
    let diamond_id = item_by_name("minecraft:diamond").unwrap().id as i32;
    let oak_log_id = item_by_name("minecraft:oak_log").unwrap().id as i32;
    let oak_planks_id = item_by_name("minecraft:oak_planks").unwrap().id as i32;

    let gold_pos = BlockPos::new(4, -60, 4);
    let fill_pos_0 = BlockPos::new(6, -60, 4);
    let fill_pos_1 = BlockPos::new(7, -60, 4);
    let lamp_pos = BlockPos::new(8, -60, 4);

    let deadline = Instant::now() + timeout;
    while Instant::now() < deadline && !done(out) {
        let rem = deadline
            .saturating_duration_since(Instant::now())
            .min(Duration::from_secs(2));
        let raw = match tokio::time::timeout(rem, conn.read_raw_packet()).await {
            Ok(Ok(pkt)) => pkt,
            _ => continue,
        };
        let mut r = PacketReader::new(&raw);
        let pid = r.read_varint().unwrap_or(-1);
        if pid == packet_ids::play::clientbound::KEEP_ALIVE {
            if let Ok(ka_id) = r.read_i64() {
                let mut ka = PacketWriter::new();
                ka.write_varint(packet_ids::play::serverbound::KEEP_ALIVE);
                ka.write_i64(ka_id);
                let _ = conn.write_raw_packet(&ka.into_bytes()).await;
            }
        } else if pid == packet_ids::play::clientbound::PONG_RESPONSE {
            if r.read_i64().ok() == Some(0x4242_1337_i64) {
                out.got_pong = true;
            }
        } else if pid == packet_ids::play::clientbound::PLAYER_CHAT
            || pid == packet_ids::play::clientbound::SYSTEM_CHAT
            || pid == packet_ids::play::clientbound::DISGUISED_CHAT
        {
            if raw.windows(b"hello parity".len()).any(|w| w == b"hello parity") {
                out.got_chat_hello = true;
            }
        } else if pid == packet_ids::play::clientbound::GAME_EVENT {
            let reason = r.read_u8().unwrap_or(255);
            let value = r.read_f32().unwrap_or(-1.0);
            if reason == 3 && (value - 1.0).abs() < 0.01 {
                out.got_creative_game_event = true;
            } else if reason == 1 {
                out.got_rain_start = true;
            } else if reason == 2 {
                out.got_rain_stop = true;
            }
        } else if pid == packet_ids::play::clientbound::BLOCK_UPDATE {
            let bp = r.read_block_pos().unwrap();
            let st = r.read_varint().unwrap();
            if bp == gold_pos && st == gold_id {
                out.got_gold_block_update = true;
            } else if bp == fill_pos_0 && st == emerald_id {
                out.got_fill_emerald_0 = true;
            } else if bp == fill_pos_1 && st == emerald_id {
                out.got_fill_emerald_1 = true;
            } else if bp == lamp_pos && st != unlit_lamp_id {
                out.lit_lamp_state_id = Some(st);
            }
        } else if pid == packet_ids::play::clientbound::SECTION_BLOCKS_UPDATE {
            let sec_packed = r.read_i64().unwrap();
            let sx = (sec_packed >> 42) as i32;
            let sy = ((sec_packed << 44) >> 44) as i32;
            let sz = ((sec_packed << 22) >> 42) as i32;
            let cnt = r.read_varint().unwrap_or(0);
            for _ in 0..cnt {
                let packed = r.read_varlong().unwrap();
                let local = (packed & 4095) as i32;
                let st = (packed >> 12) as i32;
                let lx = (local >> 8) & 15;
                let lz = (local >> 4) & 15;
                let ly = local & 15;
                let bp = BlockPos::new(sx * 16 + lx, sy * 16 + ly, sz * 16 + lz);
                if bp == gold_pos && st == gold_id {
                    out.got_gold_block_update = true;
                } else if bp == fill_pos_0 && st == emerald_id {
                    out.got_fill_emerald_0 = true;
                } else if bp == fill_pos_1 && st == emerald_id {
                    out.got_fill_emerald_1 = true;
                } else if bp == lamp_pos && st != unlit_lamp_id {
                    out.lit_lamp_state_id = Some(st);
                }
            }
        } else if pid == packet_ids::play::clientbound::CONTAINER_SET_SLOT {
            let cid = r.read_i8().unwrap_or(-1);
            let sid = r.read_varint().unwrap_or(0);
            let slot = r.read_i16().unwrap_or(-1);
            let cnt = r.read_varint().unwrap_or(0);
            if cnt > 0 {
                let item_id = r.read_varint().unwrap_or(0);
                if (cid == 0 || cid == -2) && item_id == diamond_id && cnt == 5 {
                    out.got_diamond_slot_5 = true;
                }
                if (cid == 0 || cid == -2) && item_id == oak_log_id && slot >= 9 {
                    let wire_slot = if cid == -2 && (0..=8).contains(&slot) {
                        slot + 36
                    } else {
                        slot
                    };
                    out.oak_log_slot = Some((wire_slot, sid));
                }
                if cid == 0 && slot == 0 && item_id == oak_planks_id && cnt == 4 {
                    out.got_crafted_oak_planks_4 = true;
                }
            }
        } else if pid == packet_ids::play::clientbound::ADD_ENTITY {
            let _eid = r.read_varint().unwrap();
            let _uuid = r.read_uuid().unwrap();
            let etype = r.read_varint().unwrap();
            let cow_id = mc_data::static_registry_protocol_id("minecraft:entity_type", "minecraft:cow");
            if Some(etype) == cow_id {
                out.cow_entity_type_id = Some(etype);
            }
        } else if pid == packet_ids::play::clientbound::SET_TIME {
            let _game_time = r.read_i64().unwrap();
            let clock_cnt = r.read_varint().unwrap_or(0);
            for _ in 0..clock_cnt {
                let _cid = r.read_varint().unwrap();
                let total_ticks = r.read_varlong().unwrap();
                if total_ticks.rem_euclid(24000) == 18000 || total_ticks == 18000 {
                    out.got_night_time = true;
                }
                let _partial = r.read_f32().unwrap();
                let _rate = r.read_f32().unwrap();
            }
        } else if pid == packet_ids::play::clientbound::CHANGE_DIFFICULTY {
            if r.read_u8().ok() == Some(0) {
                out.got_peaceful_difficulty = true;
            }
        } else if pid == packet_ids::play::clientbound::SET_EXPERIENCE {
            let _prog = r.read_f32().unwrap();
            let level = r.read_varint().unwrap_or(0);
            if level >= 5 {
                out.got_xp_level_5 = true;
            }
        } else if pid == packet_ids::play::clientbound::RESPAWN {
            let _dim_type = r.read_varint().unwrap();
            let dim_name = r.read_string(32767).unwrap();
            let _hseed = r.read_i64().unwrap();
            let _gm = r.read_u8().unwrap();
            let _pgm = r.read_i8().unwrap();
            let _is_dbg = r.read_bool().unwrap();
            let r_is_flat = r.read_bool().unwrap();
            if r.read_bool().unwrap() {
                let _ = r.read_string(32767);
                let _ = r.read_block_pos();
            }
            let _pcd = r.read_varint().unwrap();
            let r_sea = r.read_varint().unwrap();
            if dim_name == "minecraft:the_nether" {
                out.nether_respawn = Some((dim_name, r_sea, r_is_flat));
            } else if dim_name == "minecraft:the_end" {
                out.end_respawn = Some((dim_name, r_sea, r_is_flat));
            }
        } else if pid == packet_ids::play::clientbound::LEVEL_CHUNK_WITH_LIGHT {
            let sec_cnt = parse_chunk_section_count(&mut r);
            if out.end_respawn.is_some() {
                out.end_chunks += 1;
                out.end_chunk_sections = Some(sec_cnt);
            } else if out.nether_respawn.is_some() {
                out.nether_chunks += 1;
                out.nether_chunk_sections = Some(sec_cnt);
            }
        } else if pid == packet_ids::play::clientbound::CHUNK_BATCH_FINISHED {
            let _bs = r.read_varint().unwrap();
            let mut ack = PacketWriter::new();
            ack.write_varint(packet_ids::play::serverbound::CHUNK_BATCH_RECEIVED);
            ack.write_f32(20.0);
            let _ = conn.write_raw_packet(&ack.into_bytes()).await;
        } else if pid == packet_ids::play::clientbound::PLAYER_POSITION {
            let tp_id = r.read_varint().unwrap();
            let px = r.read_f64().unwrap();
            let py = r.read_f64().unwrap();
            let pz = r.read_f64().unwrap();
            let _ = r.read_f64();
            let _ = r.read_f64();
            let _ = r.read_f64();
            let pyaw = r.read_f32().unwrap_or(0.0);
            let ppitch = r.read_f32().unwrap_or(0.0);
            let acc = encode_serverbound_accept_teleportation(
                tp_id,
                Vec3::new(px, py, pz),
                pyaw,
                ppitch,
            );
            let _ = conn.write_raw_packet(&acc).await;
        }
    }
}

async fn run_identical_gameplay(conn: &mut FramedConnection, player_name: &str) -> GameplayOutcome {
    let mut out = GameplayOutcome::default();

    // Phase A: Play ping + Chat + World/Player/Entity/Time/Weather/Difficulty/XP commands
    conn.write_raw_packet(&encode_sb_play_ping_request(0x4242_1337_i64))
        .await
        .unwrap();
    conn.write_raw_packet(&encode_sb_full_chat("hello parity"))
        .await
        .unwrap();
    conn.write_raw_packet(&encode_serverbound_chat_command("gamemode creative"))
        .await
        .unwrap();
    conn.write_raw_packet(&encode_serverbound_chat_command(
        "setblock 4 -60 4 minecraft:gold_block",
    ))
    .await
    .unwrap();
    conn.write_raw_packet(&encode_serverbound_chat_command(
        "fill 6 -60 4 7 -60 4 minecraft:emerald_block",
    ))
    .await
    .unwrap();
    conn.write_raw_packet(&encode_serverbound_chat_command(&format!(
        "give {player_name} minecraft:diamond 5"
    )))
    .await
    .unwrap();
    conn.write_raw_packet(&encode_serverbound_chat_command(
        "summon minecraft:cow 5 -60 5",
    ))
    .await
    .unwrap();
    conn.write_raw_packet(&encode_serverbound_chat_command("time set 18000"))
        .await
        .unwrap();
    conn.write_raw_packet(&encode_serverbound_chat_command("weather rain 60"))
        .await
        .unwrap();
    conn.write_raw_packet(&encode_serverbound_chat_command("difficulty peaceful"))
        .await
        .unwrap();
    conn.write_raw_packet(&encode_serverbound_chat_command("xp add @s 5 levels"))
        .await
        .unwrap();

    pump_until(conn, &mut out, Duration::from_secs(6), |o| {
        o.got_pong
            && o.got_chat_hello
            && o.got_creative_game_event
            && o.got_gold_block_update
            && o.got_fill_emerald_0
            && o.got_fill_emerald_1
            && o.got_diamond_slot_5
            && o.cow_entity_type_id.is_some()
            && o.got_night_time
            && o.got_rain_start
            && o.got_peaceful_difficulty
            && o.got_xp_level_5
    })
    .await;

    conn.write_raw_packet(&encode_serverbound_chat_command("weather clear 60"))
        .await
        .unwrap();
    pump_until(conn, &mut out, Duration::from_secs(4), |o| o.got_rain_stop).await;

    // Phase B: Redstone interaction via UseItemOn (lever[face=floor] toggles -> redstone_lamp lights)
    conn.write_raw_packet(&encode_serverbound_chat_command(
        "setblock 8 -60 4 minecraft:redstone_lamp",
    ))
    .await
    .unwrap();
    conn.write_raw_packet(&encode_serverbound_chat_command(
        "setblock 8 -59 4 minecraft:lever[face=floor]",
    ))
    .await
    .unwrap();
    conn.write_raw_packet(&encode_serverbound_chat_command(&format!(
        "tp {player_name} 8 -60 6"
    )))
    .await
    .unwrap();
    pump_until(conn, &mut out, Duration::from_millis(350), |_| false).await;
    conn.write_raw_packet(&encode_serverbound_use_item_on(
        InteractionHand::MainHand,
        BlockHitResult {
            pos: BlockPos::new(8, -59, 4),
            direction: Direction::Up,
            click_x: 0.5,
            click_y: 0.5,
            click_z: 0.5,
            inside: false,
            world_border_hit: false,
        },
        1,
    ))
    .await
    .unwrap();
    pump_until(conn, &mut out, Duration::from_secs(4), |o| {
        o.lit_lamp_state_id.is_some()
    })
    .await;

    // Phase C: 2x2 Crafting via ContainerClick in window 0 (oak_log -> oak_planks x4) + ContainerClose
    conn.write_raw_packet(&encode_serverbound_chat_command(&format!(
        "give {player_name} minecraft:oak_log 1"
    )))
    .await
    .unwrap();
    pump_until(conn, &mut out, Duration::from_secs(4), |o| {
        o.oak_log_slot.is_some()
    })
    .await;
    if let Some((oak_slot, sid)) = out.oak_log_slot {
        conn.write_raw_packet(&encode_serverbound_container_click(
            0,
            sid,
            oak_slot,
            0,
            ContainerClickType::Pickup,
            &[],
            &HashedStack::Empty,
        ))
        .await
        .unwrap();
        conn.write_raw_packet(&encode_serverbound_container_click(
            0,
            sid,
            1,
            0,
            ContainerClickType::Pickup,
            &[],
            &HashedStack::Empty,
        ))
        .await
        .unwrap();
        pump_until(conn, &mut out, Duration::from_secs(4), |o| {
            o.got_crafted_oak_planks_4
        })
        .await;
        conn.write_raw_packet(&encode_serverbound_container_close(0))
            .await
            .unwrap();
    }

    // Phase D: Cross-dimension transfer (/execute in minecraft:the_nether run tp ...)
    conn.write_raw_packet(&encode_serverbound_chat_command(&format!(
        "execute in minecraft:the_nether run tp {player_name} 0 64 0"
    )))
    .await
    .unwrap();
    pump_until(conn, &mut out, Duration::from_secs(6), |o| {
        o.nether_respawn.is_some() && o.nether_chunks >= 1
    })
    .await;

    // Phase E: Cross-dimension transfer to The End (/execute in minecraft:the_end run tp ...)
    conn.write_raw_packet(&encode_serverbound_chat_command(&format!(
        "execute in minecraft:the_end run tp {player_name} 0 80 0"
    )))
    .await
    .unwrap();
    pump_until(conn, &mut out, Duration::from_secs(6), |o| {
        o.end_respawn.is_some() && o.end_chunks >= 1
    })
    .await;

    out
}

#[tokio::test]
async fn blackbox_differential_parity_against_live_java_26_3_server() {
    let root = OracleClient::repo_root();
    let java_port = free_tcp_port();
    let java_work = std::env::temp_dir().join("siliconmc_java_ref_srv");
    let mut java_srv = start_real_java_server(java_port, &java_work);
    let java_addr: SocketAddr = format!("127.0.0.1:{java_port}").parse().unwrap();

    // Start SiliconMC with identical config (flat, seed=42, offline, ParityBot as OP)
    let rust_world = std::env::temp_dir().join("siliconmc_rust_parity_world");
    let _ = std::fs::remove_dir_all(&rust_world);
    std::fs::create_dir_all(&rust_world).unwrap();
    let player_name = "ParityBot";
    let bot_uuid = offline_player_uuid(player_name);
    std::fs::write(
        rust_world.join("ops.json"),
        serde_json::json!([{
            "uuid": bot_uuid.to_string(),
            "name": player_name,
            "level": 4,
            "bypassesPlayerLimit": false
        }])
        .to_string(),
    )
    .unwrap();

    let mut cfg = ServerConfig::default();
    cfg.bind_addr = "127.0.0.1".into();
    cfg.port = 0;
    cfg.view_distance = 2;
    cfg.online_mode = false;
    cfg.gamemode = 0;
    cfg.generator_type = "flat".into();
    cfg.level_seed = 42;
    cfg.data_dir = root.join("src").join("main").join("resources").join("data");
    cfg.network_tags_path = Some(root.join("rust").join("fixtures").join("vanilla_network_tags.bin"));
    cfg.world_dir = rust_world.clone();

    let rust_srv = MinecraftServer::bind(cfg).await.unwrap();
    let rust_addr = rust_srv.local_addr();
    let (shutdown_tx, shutdown_rx) = oneshot::channel();
    let rust_task = tokio::spawn(async move {
        let _ = rust_srv.run(Some(shutdown_rx)).await;
    });

    // 1. Differential Status Protocol Comparison
    let (j_status, j_pong) = query_status(java_addr).await;
    let (r_status, r_pong) = query_status(rust_addr).await;
    assert_eq!(j_pong, 0x1122_3344_5566_7788_i64);
    assert_eq!(r_pong, j_pong);
    assert_eq!(r_status["version"]["protocol"], j_status["version"]["protocol"]);
    assert_eq!(r_status["version"]["name"], j_status["version"]["name"]);
    assert_eq!(r_status["version"]["protocol"].as_i64(), Some(PROTOCOL_VERSION as i64));

    // 2. Differential Login -> Configuration -> Play Join Snapshot
    let (mut j_conn, j_snap) = connect_play_and_snapshot(java_addr, player_name).await;
    let (mut r_conn, r_snap) = connect_play_and_snapshot(rust_addr, player_name).await;
    assert_eq!(r_snap.login_uuid, j_snap.login_uuid, "Offline UUID parity mismatch");
    assert_eq!(r_snap.login_name, j_snap.login_name);
    assert_eq!(r_snap.saw_compression, j_snap.saw_compression);
    assert_eq!(
        r_snap.registries, j_snap.registries,
        "Synced Configuration RegistryData names must match live vanilla Java 26.3 server"
    );
    assert_eq!(r_snap.saw_update_tags, j_snap.saw_update_tags);
    let r_levels: BTreeSet<&String> = r_snap.levels.iter().collect();
    let j_levels: BTreeSet<&String> = j_snap.levels.iter().collect();
    assert_eq!(r_levels, j_levels, "Play Login dimension list mismatch");
    assert_eq!(r_snap.dimension_name, j_snap.dimension_name);
    assert_eq!(r_snap.sea_level, j_snap.sea_level);
    assert_eq!(r_snap.is_flat, j_snap.is_flat);
    assert_eq!(r_snap.is_debug, j_snap.is_debug);
    assert_eq!(r_snap.initial_game_type, j_snap.initial_game_type);
    assert_eq!(r_snap.initial_difficulty, j_snap.initial_difficulty);
    assert_eq!(r_snap.saw_abilities, j_snap.saw_abilities);
    assert_eq!(r_snap.saw_commands, j_snap.saw_commands);
    assert_eq!(r_snap.saw_advancements, j_snap.saw_advancements);
    assert_eq!(r_snap.saw_recipe_book_settings, j_snap.saw_recipe_book_settings);
    assert_eq!(r_snap.saw_recipe_book_add, j_snap.saw_recipe_book_add);
    assert_eq!(r_snap.saw_held_slot, j_snap.saw_held_slot);
    assert_eq!(r_snap.saw_container_content, j_snap.saw_container_content);
    assert!(j_snap.chunks_received >= 1 && r_snap.chunks_received >= 1);
    assert_eq!(r_snap.overworld_chunk_sections, Some(24), "Overworld section count mismatch vs vanilla 24");
    assert_eq!(j_snap.overworld_chunk_sections, Some(24));

    // 3. Grant OP to ParityBot on live Java server.jar console, then execute full differential suite
    if let Some(ref mut stdin) = java_srv.stdin {
        writeln!(stdin, "op {player_name}").unwrap();
        stdin.flush().unwrap();
    }
    tokio::time::sleep(Duration::from_millis(400)).await;

    let (j_out, r_out) = tokio::join!(
        run_identical_gameplay(&mut j_conn, player_name),
        run_identical_gameplay(&mut r_conn, player_name)
    );
    assert!(j_out.got_pong && r_out.got_pong, "Play ping/pong mismatch: java={j_out:?} rust={r_out:?}");
    assert!(j_out.got_chat_hello && r_out.got_chat_hello, "Chat broadcast mismatch: java={j_out:?} rust={r_out:?}");
    assert!(j_out.got_creative_game_event && r_out.got_creative_game_event, "gamemode creative mismatch: java={j_out:?} rust={r_out:?}");
    assert!(j_out.got_gold_block_update && r_out.got_gold_block_update, "setblock gold_block mismatch: java={j_out:?} rust={r_out:?}");
    assert!(j_out.got_fill_emerald_0 && r_out.got_fill_emerald_0 && j_out.got_fill_emerald_1 && r_out.got_fill_emerald_1, "/fill emerald_block mismatch: java={j_out:?} rust={r_out:?}");
    assert!(j_out.lit_lamp_state_id.is_some() && r_out.lit_lamp_state_id == j_out.lit_lamp_state_id, "Redstone lever->lamp state mismatch: java={j_out:?} rust={r_out:?}");
    assert!(j_out.got_diamond_slot_5 && r_out.got_diamond_slot_5, "give diamond 5 mismatch: java={j_out:?} rust={r_out:?}");
    assert!(j_out.got_crafted_oak_planks_4 && r_out.got_crafted_oak_planks_4, "2x2 crafting oak_planks mismatch: java={j_out:?} rust={r_out:?}");
    assert!(j_out.cow_entity_type_id.is_some() && r_out.cow_entity_type_id == j_out.cow_entity_type_id, "/summon cow entity type mismatch: java={j_out:?} rust={r_out:?}");
    assert!(j_out.got_night_time && r_out.got_night_time, "time set 18000 mismatch: java={j_out:?} rust={r_out:?}");
    assert!(j_out.got_rain_start && r_out.got_rain_start && j_out.got_rain_stop && r_out.got_rain_stop, "weather rain/clear mismatch: java={j_out:?} rust={r_out:?}");
    assert!(j_out.got_peaceful_difficulty && r_out.got_peaceful_difficulty, "difficulty peaceful mismatch: java={j_out:?} rust={r_out:?}");
    assert!(j_out.got_xp_level_5 && r_out.got_xp_level_5, "xp add 5 levels mismatch: java={j_out:?} rust={r_out:?}");
    assert!(j_out.nether_respawn.is_some() && r_out.nether_respawn == j_out.nether_respawn, "Nether RESPAWN mismatch: java={j_out:?} rust={r_out:?}");
    assert!(j_out.nether_chunks >= 1 && r_out.nether_chunks >= 1, "Nether chunk stream mismatch: java={j_out:?} rust={r_out:?}");
    assert_eq!(r_out.nether_chunk_sections, j_out.nether_chunk_sections, "Nether chunk sections count mismatch");
    assert_eq!(r_out.nether_chunk_sections, Some(16), "Nether must send 16 sections (height=256)");
    assert!(j_out.end_respawn.is_some() && r_out.end_respawn == j_out.end_respawn, "End RESPAWN mismatch: java={j_out:?} rust={r_out:?}");
    assert!(j_out.end_chunks >= 1 && r_out.end_chunks >= 1, "End chunk stream mismatch: java={j_out:?} rust={r_out:?}");
    assert_eq!(r_out.end_chunk_sections, j_out.end_chunk_sections, "End chunk sections count mismatch");
    assert_eq!(r_out.end_chunk_sections, Some(16), "End must send 16 sections (height=256)");

    drop(j_conn);
    drop(r_conn);
    drop(java_srv);
    let _ = shutdown_tx.send(());
    let _ = rust_task.await;
    let _ = std::fs::remove_dir_all(&rust_world);
}
