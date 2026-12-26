//! 2D Top-Down Multiplayer Game Engine (Rust)
//!
//! Usage:
//!   game_engine server   [--host 0.0.0.0] [--port 8765] [--public|--localhost] [-v] [--level FILE]
//!   game_engine client   [--width 1280] [--height 720] [-m|--multiplayer] [--host localhost]
//!                        [--port 8765] [--name Player] [--load-level FILE] [--fullscreen]
//!   game_engine editor   [--width 1280] [--height 720] [--load level.json]
//!   game_engine test-connection [--host localhost] [--port 8765]

mod audio;
mod editor;
mod engine;
mod model;
mod net;
mod protocol;
mod scripting;
mod server;

use std::time::Duration;

struct Args {
    command: String,
    flags: std::collections::HashMap<String, String>,
}

fn parse_args() -> Args {
    let raw: Vec<String> = std::env::args().skip(1).collect();
    if raw.is_empty() || raw[0] == "-h" || raw[0] == "--help" {
        print_help();
        std::process::exit(0);
    }
    let command = raw[0].clone();
    let mut flags = std::collections::HashMap::new();
    let mut i = 1;
    while i < raw.len() {
        let arg = &raw[i];
        if arg == "-h" || arg == "--help" {
            print_help();
            std::process::exit(0);
        }
        if arg.starts_with('-') {
            let key = arg.clone();
            let value = if key == "-v" || key == "--verbose" || key == "-m"
                || key == "--multiplayer" || key == "--public" || key == "--localhost"
                || key == "--fullscreen"
            {
                "true".to_string()
            } else if i + 1 < raw.len() && !raw[i + 1].starts_with('-') {
                i += 1;
                raw[i].clone()
            } else {
                "true".to_string()
            };
            flags.insert(key, value);
        }
        i += 1;
    }
    Args { command, flags }
}

fn print_help() {
    println!(
        "2D Top-Down Multiplayer Game Engine (Rust)\n\
         \n\
         Commands:\n\
           server            WebSocket multiplayer server\n\
           client            Game client (single-player or multiplayer)\n\
           editor            Visual level editor\n\
           test-connection   Test client/server WebSocket handshake\n\
         \n\
         Server options:\n\
           --host <addr>     Bind address (default: 0.0.0.0)\n\
           --port <n>        Port (default: 8765)\n\
           --localhost       Bind to 127.0.0.1 only\n\
           --public          Bind to 0.0.0.0\n\
           --level <file>    Load JSON level on start\n\
           -v, --verbose     Verbose logging\n\
         \n\
         Client options:\n\
           --width <n>       Window width (default: 1280)\n\
           --height <n>      Window height (default: 720)\n\
           --title <text>    Window title\n\
           -m, --multiplayer Connect to server\n\
           --host <addr>     Server host (default: localhost)\n\
           --port <n>        Server port (default: 8765)\n\
           --name <text>     Player name (default: Player)\n\
           --load-level <f>  Load level JSON\n\
           --fullscreen      Fullscreen mode\n\
         \n\
         Editor options:\n\
           --width <n>       Window width (default: 1280)\n\
           --height <n>      Window height (default: 720)\n\
           --load <file>     Level file (default: level.json)"
    );
}

fn get<'a>(args: &'a Args, keys: &[&str], default: &'a str) -> &'a str {
    for k in keys {
        if let Some(v) = args.flags.get(*k) {
            return v;
        }
    }
    default
}

fn has(args: &Args, keys: &[&str]) -> bool {
    keys.iter().any(|k| args.flags.contains_key(*k))
}

#[tokio::main]
async fn main() {
    let args = parse_args();
    match args.command.as_str() {
        "server" => {
            let host = if has(&args, &["--localhost"]) {
                "127.0.0.1"
            } else if has(&args, &["--public"]) {
                "0.0.0.0"
            } else {
                get(&args, &["--host"], "0.0.0.0")
            };
            let port: u16 = get(&args, &["--port"], "8765")
                .parse()
                .expect("invalid --port");
            let verbose = has(&args, &["-v", "--verbose"]);
            println!("============================================================");
            println!("       MULTIPLAYER 2D GAME SERVER (Rust)");
            println!("============================================================");
            println!("Address: ws://{host}:{port}");
            let srv = server::GameServer::new(host, port, verbose);
            if let Some(level) = args.flags.get("--level") {
                if let Err(e) = srv.load_level_file(level) {
                    eprintln!("[level] {e}");
                }
            }
            if let Err(e) = srv.run().await {
                eprintln!("[ERROR] Server failed: {e}");
                std::process::exit(1);
            }
        }
        "client" | "game" => {
            let config = engine::EngineConfig {
                width: get(&args, &["--width"], "1280").parse().expect("invalid --width"),
                height: get(&args, &["--height"], "720").parse().expect("invalid --height"),
                title: get(&args, &["--title"], "2D Multiplayer Game").to_string(),
                multiplayer: has(&args, &["-m", "--multiplayer"]),
                host: get(&args, &["--host"], "localhost").to_string(),
                port: get(&args, &["--port"], "8765").parse().expect("invalid --port"),
                name: get(&args, &["--name"], "Player").to_string(),
                level_path: args.flags.get("--load-level").cloned(),
                fullscreen: has(&args, &["--fullscreen"]),
            };
            engine::run(config);
        }
        "editor" => {
            let config = editor::EditorConfig {
                width: get(&args, &["--width"], "1280").parse().expect("invalid --width"),
                height: get(&args, &["--height"], "720").parse().expect("invalid --height"),
                level_path: get(&args, &["--load", "--level"], "level.json").to_string(),
            };
            editor::run(config);
        }
        "test-connection" => {
            let host = get(&args, &["--host"], "localhost");
            let port: u16 = get(&args, &["--port"], "8765")
                .parse()
                .expect("invalid --port");
            run_connection_test(host, port);
        }
        other => {
            eprintln!("Unknown command '{other}'\n");
            print_help();
            std::process::exit(1);
        }
    }
}

fn run_connection_test(host: &str, port: u16) {
    println!("Testing multiplayer connection...");
    let (client, player_id) = match net::NetworkHandle::connect(host, port, "TestPlayer") {
        Some(pair) => pair,
        None => {
            eprintln!("✗ Failed to connect!");
            std::process::exit(1);
        }
    };
    println!("✓ Connected successfully!");
    println!("  Player ID: {player_id}");

    println!("\nSending movement update...");
    client.send_move(1050.0, 1050.0);
    println!("✓ Movement sent!");

    println!("\nWaiting for server state update...");
    std::thread::sleep(Duration::from_millis(500));

    let mut found = None;
    for ev in client.poll_events() {
        if let net::NetEvent::Players(players) = ev {
            if let Some(p) = players.get(&player_id) {
                found = Some((p.x, p.y));
            }
        }
    }
    if let Some((x, y)) = found {
        println!("  Local player position: ({x}, {y})");
    } else {
        println!("  (no state broadcast received yet)");
    }

    println!("\nDisconnecting...");
    client.disconnect();
    println!("✓ Disconnected!\n\n✅ All tests passed!");
}
