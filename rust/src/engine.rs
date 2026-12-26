//! 2D top-down game client (macroquad). Feature parity with Python `engine/game_engine.py`.

use crate::audio::SoundBank;
use crate::model::{f64_prop, fmt_g, GameObject, Level, Player, PLAYER_RADIUS};
use crate::net::{NetEvent, NetworkHandle};
use crate::scripting::ScriptManager;
use macroquad::input::{get_char_pressed, is_key_down, is_key_pressed, KeyCode};
use macroquad::prelude::{Conf, Color};
use macroquad::shapes::{
    draw_circle, draw_circle_lines, draw_line, draw_rectangle, draw_rectangle_lines,
};
use macroquad::text::{draw_text, measure_text, set_default_font};
use macroquad::time::get_frame_time;
use macroquad::window::{clear_background, next_frame, screen_height, screen_width};
use macroquad::Window;
use std::collections::HashMap;
use std::time::{SystemTime, UNIX_EPOCH};

pub struct EngineConfig {
    pub width: i32,
    pub height: i32,
    pub title: String,
    pub multiplayer: bool,
    pub host: String,
    pub port: u16,
    pub name: String,
    pub level_path: Option<String>,
    pub fullscreen: bool,
}

#[derive(Clone)]
struct ChatEntry {
    name: String,
    text: String,
    time: f64,
}

struct Popup {
    text: String,
    x: f32,
    y: f32,
    color: [u8; 3],
    time: f32,
}

struct Notification {
    text: String,
    time: f32,
}

struct Particle {
    x: f32,
    y: f32,
    vx: f32,
    vy: f32,
    color: [u8; 3],
    time: f32,
}

pub fn run(config: EngineConfig) {
    let mut conf = Conf::default();
    conf.window_title = config.title.clone();
    conf.window_width = config.width;
    conf.window_height = config.height;
    conf.fullscreen = config.fullscreen;

    Window::from_config(conf, async move {
        let mut engine = GameEngine::new(config).await;
        engine.run().await;
    });
}

struct GameEngine {
    cfg: EngineConfig,
    world_width: f32,
    world_height: f32,
    players: HashMap<String, Player>,
    game_objects: Vec<GameObject>,
    local_player: Option<Player>,
    spawn_point: (f32, f32),
    camera_x: f32,
    camera_y: f32,
    multiplayer: bool,
    net: Option<NetworkHandle>,
    player_id: Option<String>,
    net_send_acc: f32,
    chat_active: bool,
    chat_input: String,
    chat_log: Vec<ChatEntry>,
    popups: Vec<Popup>,
    notifications: Vec<Notification>,
    particles: Vec<Particle>,
    sounds: SoundBank,
    scripts: ScriptManager,
    trig_heal: f64,
    trig_dmg: HashMap<String, f64>,
    fps_smooth: f32,
    running: bool,
}

impl GameEngine {
    async fn new(cfg: EngineConfig) -> Self {
        load_cyrillic_font().await;

        let mut world_width = 2000.0;
        let mut world_height = 2000.0;
        let mut game_objects = Vec::new();
        let mut spawn_point = (1000.0, 1000.0);

        if let Some(path) = &cfg.level_path {
            match Level::load(path) {
                Ok(level) => {
                    world_width = level.world_width;
                    world_height = level.world_height;
                    game_objects = level.objects;
                    spawn_point = Level {
                        world_width,
                        world_height,
                        objects: game_objects.clone(),
                    }
                    .find_spawn();
                    println!("Level loaded from {path}. Spawn: ({:.0}, {:.0})", spawn_point.0, spawn_point.1);
                }
                Err(e) => eprintln!("Error loading level: {e}"),
            }
        }

        let mut scripts = ScriptManager::new("scripts");
        scripts.load_all();

        let (multiplayer, net, player_id) = if cfg.multiplayer {
            println!("Connecting to server at {}:{}...", cfg.host, cfg.port);
            match NetworkHandle::connect(&cfg.host, cfg.port, &cfg.name) {
                Some((handle, id)) => (true, Some(handle), Some(id)),
                None => {
                    println!("Failed to connect to server, running in single-player mode");
                    (false, None, None)
                }
            }
        } else {
            println!("Starting in single-player mode\nUse --multiplayer to enable multiplayer");
            (false, None, None)
        };

        let mut engine = Self {
            cfg,
            world_width,
            world_height,
            players: HashMap::new(),
            game_objects,
            local_player: None,
            spawn_point,
            camera_x: 0.0,
            camera_y: 0.0,
            multiplayer,
            net,
            player_id,
            net_send_acc: 0.0,
            chat_active: false,
            chat_input: String::new(),
            chat_log: Vec::new(),
            popups: Vec::new(),
            notifications: Vec::new(),
            particles: Vec::new(),
            sounds: SoundBank::new(),
            scripts,
            trig_heal: 0.0,
            trig_dmg: HashMap::new(),
            fps_smooth: 60.0,
            running: true,
        };

        let name = engine.cfg.name.clone();
        let local_player = Player {
            id: engine.player_id.clone().unwrap_or_else(|| "local".to_string()),
            name,
            x: spawn_point.0,
            y: spawn_point.1,
            color: [0, 255, 0],
            speed: 200.0,
            hp: 100.0,
            max_hp: 100.0,
        };
        engine.players.insert(local_player.id.clone(), local_player.clone());
        engine.local_player = Some(local_player);

        for sound in ["beep", "coin", "hit", "jump", "chat"] {
            engine.sounds.play(sound).await;
        }

        println!("Controls: WASD or Arrow Keys - Move | T - Chat | ESC - Quit");
        engine
    }

    fn now_secs() -> f64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs_f64())
            .unwrap_or(0.0)
    }

    async fn run(&mut self) {
        self.add_notification("Добро пожаловать! Игроков: 1", 3.0);
        self.scripts.start();

        while self.running {
            let dt = get_frame_time().min(0.1) as f32;
            if dt > 0.0 {
                self.fps_smooth = self.fps_smooth * 0.9 + (1.0 / dt) * 0.1;
            }

            self.handle_input();
            self.update(dt);
            self.poll_network();
            self.update_scripts(dt);
            self.draw().await;

            next_frame().await;
        }

        if let Some(net) = &self.net {
            net.disconnect();
        }
    }

    fn handle_input(&mut self) {
        if is_key_pressed(KeyCode::Escape) {
            if self.chat_active {
                self.chat_active = false;
                self.chat_input.clear();
            } else {
                self.running = false;
            }
            return;
        }

        if self.chat_active {
            if is_key_pressed(KeyCode::Enter) {
                let text = self.chat_input.trim().to_string();
                if !text.is_empty() {
                    self.script_send_chat(text);
                    self.sounds.blocking_play("chat");
                }
                self.chat_active = false;
                self.chat_input.clear();
            } else if is_key_pressed(KeyCode::Backspace) {
                self.chat_input.pop();
            } else if let Some(ch) = get_char_pressed() {
                if !ch.is_control() && self.chat_input.chars().count() < 120 {
                    self.chat_input.push(ch);
                }
            }
            return;
        }

        if is_key_pressed(KeyCode::T) || is_key_pressed(KeyCode::Enter) {
            self.chat_active = true;
            self.chat_input.clear();
            return;
        }
        if is_key_pressed(KeyCode::F5) {
            self.scripts.reload_all();
            self.add_notification("Скрипты перезагружены (F5)", 3.0);
            return;
        }
        if is_key_pressed(KeyCode::M) {
            self.sounds.enabled = !self.sounds.enabled;
            self.add_notification(
                if self.sounds.enabled {
                    "Звук: вкл"
                } else {
                    "Звук: выкл"
                },
                2.0,
            );
        }

        let keys = [
            KeyCode::W,
            KeyCode::A,
            KeyCode::S,
            KeyCode::D,
            KeyCode::Up,
            KeyCode::Down,
            KeyCode::Left,
            KeyCode::Right,
            KeyCode::LeftShift,
            KeyCode::RightShift,
            KeyCode::T,
            KeyCode::M,
            KeyCode::F5,
            KeyCode::Space,
            KeyCode::Escape,
            KeyCode::Enter,
            KeyCode::Backspace,
            KeyCode::Delete,
        ];
        for key in keys {
            if is_key_pressed(key) {
                self.scripts
                    .on_key(&format!("{key:?}").to_lowercase());
            }
        }
    }

    fn update(&mut self, dt: f32) {
        if let Some(p) = &mut self.local_player {
            if !self.chat_active {
                let mut dx = 0.0_f32;
                let mut dy = 0.0_f32;
                if is_key_down(KeyCode::W) || is_key_down(KeyCode::Up) {
                    dy -= 1.0;
                }
                if is_key_down(KeyCode::S) || is_key_down(KeyCode::Down) {
                    dy += 1.0;
                }
                if is_key_down(KeyCode::A) || is_key_down(KeyCode::Left) {
                    dx -= 1.0;
                }
                if is_key_down(KeyCode::D) || is_key_down(KeyCode::Right) {
                    dx += 1.0;
                }
                if dx != 0.0 && dy != 0.0 {
                    dx *= 0.707;
                    dy *= 0.707;
                }
                let shift = if is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift) {
                    2.0
                } else {
                    1.0
                };
                let move_dx = dx * p.speed * shift * dt;
                let move_dy = dy * p.speed * shift * dt;
                self.move_with_collision(move_dx, move_dy);

                if self.multiplayer {
                    if let Some(net) = &self.net {
                        self.net_send_acc += dt;
                        if self.net_send_acc >= 1.0 / 15.0 {
                            self.net_send_acc = 0.0;
                            if let Some(p) = &self.local_player {
                                net.send_move(p.x, p.y);
                            }
                        }
                    }
                }
            }
        }

        self.check_triggers();

        for popup in &mut self.popups {
            popup.time -= dt;
            popup.y -= 40.0 * dt;
        }
        self.popups.retain(|p| p.time > 0.0);

        for n in &mut self.notifications {
            n.time -= dt;
        }
        self.notifications.retain(|n| n.time > 0.0);

        for part in &mut self.particles {
            part.time -= dt;
            part.x += part.vx * dt;
            part.y += part.vy * dt;
        }
        self.particles.retain(|p| p.time > 0.0);

        if let Some(p) = &self.local_player {
            self.camera_x = p.x - screen_width() / 2.0;
            self.camera_y = p.y - screen_height() / 2.0;
            self.camera_x = self.camera_x.clamp(0.0, (self.world_width - screen_width()).max(0.0));
            self.camera_y = self
                .camera_y
                .clamp(0.0, (self.world_height - screen_height()).max(0.0));
        }
    }

    fn circle_collides(&self, x: f32, y: f32) -> bool {
        self.game_objects
            .iter()
            .filter(|o| o.is_solid())
            .any(|o| o.contains(x, y))
    }

    fn move_with_collision(&mut self, dx: f32, dy: f32) {
        let r = PLAYER_RADIUS;
        let Some(mut p) = self.local_player.clone() else { return };
        let nx = (p.x + dx).clamp(r, (self.world_width - r).max(r));
        if !self.circle_collides(nx, p.y) {
            p.x = nx;
        }
        let ny = (p.y + dy).clamp(r, (self.world_height - r).max(r));
        if !self.circle_collides(p.x, ny) {
            p.y = ny;
        }
        self.local_player = Some(p);
    }

    fn check_triggers(&mut self) {
        let Some(p) = &self.local_player else { return };
        let px = p.x;
        let py = p.y;
        let now = Self::now_secs();
        for obj in self.game_objects.clone() {
            if !matches!(
                obj.object_type.as_str(),
                "heal" | "damage" | "killbrick" | "checkpoint"
            ) || !obj.contains(px, py)
            {
                continue;
            }
            match obj.object_type.as_str() {
                "heal" => {
                    let amount = f64_prop(&obj.properties, "amount", 25.0) as f32;
                    let cd = f64_prop(&obj.properties, "cooldown", 2.0);
                    if now - self.trig_heal > cd
                        && self.local_player.as_ref().map(|q| q.hp < q.max_hp).unwrap_or(false)
                    {
                        self.trig_heal = now;
                        self.heal_local(amount);
                        self.sounds.blocking_play("coin");
                    }
                }
                "damage" => {
                    let amount = f64_prop(&obj.properties, "amount", 10.0) as f32;
                    let cd = f64_prop(&obj.properties, "cooldown", 1.0);
                    let last = *self.trig_dmg.get(&obj.id).unwrap_or(&-99.0);
                    if now - last > cd {
                        self.trig_dmg.insert(obj.id.clone(), now);
                        self.damage_local(amount, "");
                    }
                }
                "killbrick" => {
                    let hp = self.local_player.as_ref().map(|q| q.hp).unwrap_or(0.0);
                    self.damage_local(hp, "Killbrick");
                }
                _ => {}
            }
        }
    }

    fn damage_local(&mut self, amount: f32, source_name: &str) {
        let Some(mut p) = self.local_player.clone() else { return };
        p.hp = (p.hp - amount).max(0.0);
        self.local_player = Some(p.clone());
        self.add_popup(&format!("-{}", fmt_g(amount)), p.x, p.y - 30.0, [255, 80, 80]);
        self.spawn_particles(p.x, p.y, [255, 80, 80], 8);
        self.sounds.blocking_play("hit");
        if p.hp <= 0.0 {
            self.respawn_local(source_name);
        }
    }

    fn heal_local(&mut self, amount: f32) {
        let Some(mut p) = self.local_player.clone() else { return };
        p.hp = (p.hp + amount).min(p.max_hp);
        self.local_player = Some(p.clone());
        self.add_popup(&format!("+{}", fmt_g(amount)), p.x, p.y - 30.0, [80, 255, 80]);
        self.spawn_particles(p.x, p.y, [80, 255, 80], 6);
    }

    fn respawn_local(&mut self, killer: &str) {
        let Some(mut p) = self.local_player.clone() else { return };
        p.hp = p.max_hp;
        p.x = self.spawn_point.0;
        p.y = self.spawn_point.1;
        self.local_player = Some(p.clone());
        let msg = if killer.is_empty() {
            "Вы возрождены".to_string()
        } else {
            format!("Вы возрождены ({killer} победил вас)")
        };
        self.add_notification(&msg, 3.0);
        if let Some(net) = &self.net {
            net.send_move(p.x, p.y);
        }
    }

    fn add_notification(&mut self, text: &str, duration: f32) {
        self.notifications.push(Notification {
            text: text.to_string(),
            time: duration,
        });
    }

    fn add_popup(&mut self, text: &str, x: f32, y: f32, color: [u8; 3]) {
        self.popups.push(Popup {
            text: text.to_string(),
            x,
            y,
            color,
            time: 1.2,
        });
    }

    fn spawn_particles(&mut self, x: f32, y: f32, color: [u8; 3], count: usize) {
        for _ in 0..count {
            let ang = rand::random::<f32>() * std::f32::consts::TAU;
            let spd = 40.0 + rand::random::<f32>() * 120.0;
            self.particles.push(Particle {
                x,
                y,
                vx: ang.cos() * spd,
                vy: ang.sin() * spd,
                color,
                time: 0.3 + rand::random::<f32>() * 0.5,
            });
        }
    }

    fn add_chat_line(&mut self, name: &str, text: &str) {
        self.chat_log.push(ChatEntry {
            name: name.to_string(),
            text: text.to_string(),
            time: Self::now_secs(),
        });
        let len = self.chat_log.len();
        if len > 8 {
            self.chat_log.drain(..len - 8);
        }
    }

    fn script_send_chat(&mut self, text: String) {
        let name = self
            .local_player
            .as_ref()
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "You".to_string());
        self.add_chat_line(&name, &text);
        if let Some(net) = &self.net {
            if net.is_connected() {
                net.send_chat(&text);
            }
        }
    }

    fn poll_network(&mut self) {
        let Some(net) = &self.net else { return };
        let events = net.poll_events();
        for ev in events {
            match ev {
                NetEvent::Connected(id) => {
                    self.player_id = Some(id.clone());
                    if let Some(p) = &mut self.local_player {
                        p.id = id;
                    }
                }
                NetEvent::Disconnected => {
                    self.multiplayer = false;
                }
                NetEvent::Players(map) => {
                    let mut local_id = None;
                    if let Some(p) = &self.local_player {
                        local_id = Some(p.id.clone());
                    }
                    if let Some(id) = &local_id {
                        if let Some(np) = map.get(id) {
                            if let Some(lp) = &mut self.local_player {
                                if (np.x - lp.x).abs() > 1.0 || (np.y - lp.y).abs() > 1.0 {
                                    lp.x = np.x;
                                    lp.y = np.y;
                                }
                            }
                        }
                    }
                    self.players = map;
                    if let Some(lp) = &self.local_player {
                        self.players.insert(lp.id.clone(), lp.clone());
                    }
                }
                NetEvent::Objects(objs) => {
                    if !objs.is_empty() {
                        self.game_objects = objs;
                    }
                }
                NetEvent::PlayerLeave(id) => {
                    self.players.remove(&id);
                    self.scripts
                        .bridge()
                        .lock()
                        .unwrap()
                        .remote_events
                        .push(("player_leave".into(), "server".into(), serde_json::json!({"player_id": id})));
                }
                NetEvent::Chat {
                    player_id,
                    name,
                    message,
                } => {
                    self.add_chat_line(&name, &message);
                    self.scripts.on_chat(&player_id, &name, &message);
                    self.sounds.blocking_play("chat");
                }
                NetEvent::ScriptEvent {
                    event,
                    data,
                    source,
                } => {
                    if event == "set_speed" {
                        if let Some(v) = data.as_f64() {
                            if let Some(p) = &mut self.local_player {
                                p.speed = v as f32;
                            }
                        }
                    } else {
                        self.scripts
                            .bridge()
                            .lock()
                            .unwrap()
                            .remote_events
                            .push((event, source, data));
                    }
                }
                NetEvent::SpawnPoint(x, y) => {
                    self.spawn_point = (x, y);
                }
            }
        }
    }

    fn update_scripts(&mut self, dt: f32) {
        {
            let b = self.scripts.bridge();
            let mut bridge = b.lock().unwrap();
            bridge.world = (self.world_width, self.world_height);
            bridge.connected = self.multiplayer && self.net.as_ref().map(|n| n.is_connected()).unwrap_or(false);
            bridge.local_player = self.local_player.as_ref().map(|p| (p.x, p.y, p.hp, p.max_hp));
            bridge.players = self
                .players
                .values()
                .map(|p| (p.name.clone(), p.x, p.y, p.hp, p.max_hp))
                .collect();
            bridge.objects = self
                .game_objects
                .iter()
                .map(|o| {
                    (
                        o.id.clone(),
                        o.object_type.clone(),
                        o.x,
                        o.y,
                        o.width,
                        o.height,
                    )
                })
                .collect();
        }

        self.scripts.update(dt as f64);

        // Handle remote events queued by network messages.
        for (event, source, data) in self.scripts.drain_remote_events() {
            self.scripts.on_network_event(&event, &source, data);
        }

        let b = self.scripts.bridge();
        let mut bridge = b.lock().unwrap();
        let chat_out = std::mem::take(&mut bridge.chat_out);
        let notifications = std::mem::take(&mut bridge.notifications);
        let sounds = std::mem::take(&mut bridge.sounds);
        let speed_set = bridge.speed_set.take();
        let teleport = bridge.teleport.take();
        drop(bridge);
        let pending_events = self.scripts.drain_pending_events();

        for text in chat_out {
            self.script_send_chat(text);
        }
        for (text, dur) in notifications {
            self.add_notification(&text, dur as f32);
        }
        if let Some(speed) = speed_set {
            if let Some(p) = &mut self.local_player {
                p.speed = speed;
            }
        }
        if let Some((x, y)) = teleport {
            if let Some(p) = &mut self.local_player {
                let w = self.world_width;
                let h = self.world_height;
                p.x = x.clamp(0.0, w);
                p.y = y.clamp(0.0, h);
            }
        }
        for sound in sounds {
            self.sounds.blocking_play(&sound);
        }
        for (event, data) in pending_events {
            if let Some(net) = &self.net {
                net.fire_event(&event, data);
            }
        }
    }

    async fn draw(&mut self) {
        clear_background(col([30, 30, 30], 255));
        let sw = screen_width();
        let sh = screen_height();
        let cam_x = self.camera_x;
        let cam_y = self.camera_y;

        // World boundary
        draw_rectangle_lines(
            -cam_x,
            -cam_y,
            self.world_width,
            self.world_height,
            2.0,
            col([50, 50, 50], 255),
        );

        // Grid (50 px)
        let grid = 50.0_f32;
        let mut x = 0.0;
        while x <= self.world_width {
            let sx = x - cam_x;
            if sx >= 0.0 && sx <= sw {
                draw_line(sx, -cam_y, sx, self.world_height - cam_y, 1.0, col([40, 40, 40], 255));
            }
            x += grid;
        }
        let mut y = 0.0;
        while y <= self.world_height {
            let sy = y - cam_y;
            if sy >= 0.0 && sy <= sh {
                draw_line(-cam_x, sy, self.world_width - cam_x, sy, 1.0, col([40, 40, 40], 255));
            }
            y += grid;
        }

        // Game objects
        for obj in &self.game_objects {
            let sx = obj.x - cam_x;
            let sy = obj.y - cam_y;
            if sx > sw || sy > sh || sx + obj.width < 0.0 || sy + obj.height < 0.0 {
                continue;
            }
            let c = obj.color();
            match obj.object_type.as_str() {
                "spawn" => {
                    draw_rectangle_lines(sx, sy, obj.width, obj.height, 2.0, col(c, 255));
                    draw_text_centered(
                        "SPAWN",
                        sx + obj.width / 2.0,
                        sy + obj.height / 2.0 + 6.0,
                        18.0,
                        col(c, 255),
                    );
                }
                "heal" | "damage" | "killbrick" | "checkpoint" => {
                    draw_rectangle(sx, sy, obj.width, obj.height, col(c, 90));
                    draw_rectangle_lines(sx, sy, obj.width, obj.height, 2.0, col(c, 255));
                    let icon = match obj.object_type.as_str() {
                        "heal" => "+HP",
                        "damage" => "DMG",
                        "killbrick" => "X",
                        _ => "CP",
                    };
                    draw_text_centered(
                        icon,
                        sx + obj.width / 2.0,
                        sy + obj.height / 2.0 + 6.0,
                        18.0,
                        col(c, 255),
                    );
                }
                _ => {
                    draw_rectangle(sx, sy, obj.width, obj.height, col(c, 255));
                    let bright = [
                        c[0].saturating_add(40),
                        c[1].saturating_add(40),
                        c[2].saturating_add(40),
                    ];
                    draw_rectangle_lines(sx, sy, obj.width, obj.height, 2.0, col(bright, 255));
                }
            }
        }

        // Particles
        for part in &self.particles {
            draw_circle(
                part.x - cam_x,
                part.y - cam_y,
                3.0,
                col(part.color, 255),
            );
        }

        // Other players
        let local_id = self.local_player.as_ref().map(|p| p.id.clone());
        for (id, p) in &self.players {
            if local_id.as_deref() == Some(id.as_str()) {
                continue;
            }
            let sx = p.x - cam_x;
            let sy = p.y - cam_y;
            draw_circle(sx, sy, PLAYER_RADIUS, col(p.color, 255));
            draw_text_centered(&p.name, sx, sy - 30.0, 20.0, col([255, 255, 255], 255));
            if p.max_hp > 0.0 {
                let w = 44.0;
                let ratio = (p.hp / p.max_hp).clamp(0.0, 1.0);
                draw_rectangle(sx - w / 2.0, sy + 24.0, w, 6.0, col([60, 60, 60], 255));
                draw_rectangle(
                    sx - w / 2.0,
                    sy + 24.0,
                    w * ratio,
                    6.0,
                    col(hp_color(ratio), 255),
                );
            }
        }

        // Local player
        if let Some(p) = &self.local_player {
            let sx = p.x - cam_x;
            let sy = p.y - cam_y;
            draw_circle(sx, sy, PLAYER_RADIUS, col(p.color, 255));
            draw_circle_lines(sx, sy, 25.0, 2.0, col([255, 255, 0], 255));
            draw_text_centered(
                &format!("{} (You)", p.name),
                sx,
                sy - 30.0,
                20.0,
                col([255, 255, 0], 255),
            );
        }

        // Floating popups
        for popup in &self.popups {
            let alpha = ((popup.time / 1.2).clamp(0.0, 1.0) * 255.0) as u8;
            draw_text_centered(
                &popup.text,
                popup.x - cam_x,
                popup.y - cam_y,
                20.0,
                col(popup.color, alpha),
            );
        }

        // FPS & connection status
        draw_text(
            &format!("FPS: {}", self.fps_smooth as i32),
            10.0,
            28.0,
            26.0,
            col([255, 255, 255], 255),
        );
        if self.cfg.multiplayer {
            let connected = self
                .net
                .as_ref()
                .map(|n| n.is_connected())
                .unwrap_or(false);
            draw_text(
                &format!("Server: {}", if connected { "Connected" } else { "Disconnected" }),
                10.0,
                60.0,
                24.0,
                col(if connected { [0, 255, 0] } else { [255, 0, 0] }, 255),
            );
        }

        // Chat UI
        let now = Self::now_secs();
        let mut y0 = sh - 20.0;
        let recent: Vec<&ChatEntry> = self
            .chat_log
            .iter()
            .filter(|c| now - c.time < 20.0)
            .rev()
            .take(6)
            .collect();
        for entry in recent {
            let line: String = format!("{}: {}", entry.name, entry.text)
                .chars()
                .take(100)
                .collect();
            let dims = measure_text(&line, None, 18, 1.0);
            draw_rectangle(10.0, y0 - dims.height - 4.0, dims.width + 10.0, dims.height + 4.0, col([0, 0, 0], 120));
            draw_text(&line, 15.0, y0 - 2.0, 18.0, col([255, 255, 255], 255));
            y0 -= dims.height + 6.0;
        }
        if self.chat_active {
            let prompt = format!("> {}▌", self.chat_input);
            let dims = measure_text(&prompt, None, 18, 1.0);
            draw_rectangle(10.0, y0 - dims.height - 8.0, dims.width.max(300.0) + 12.0, dims.height + 8.0, col([0, 0, 0], 170));
            draw_text(&prompt, 14.0, y0 - 4.0, 18.0, col([255, 255, 120], 255));
        } else {
            draw_text(
                "[T] чат  [F5] скрипты  [M] звук  [Shift] бег",
                10.0,
                sh - 12.0,
                16.0,
                col([160, 160, 160], 255),
            );
        }

        // Center notifications
        let mut ny = 90.0;
        for n in &self.notifications {
            let dims = measure_text(&n.text, None, 24, 1.0);
            let bw = dims.width + 24.0;
            draw_rectangle(
                sw / 2.0 - bw / 2.0,
                ny,
                bw,
                dims.height + 12.0,
                col([20, 20, 20], 190),
            );
            draw_text(&n.text, sw / 2.0 - dims.width / 2.0, ny + dims.height + 2.0, 24.0, col([255, 255, 255], 255));
            ny += dims.height + 18.0;
        }

        // Local player HP bar
        if let Some(p) = &self.local_player {
            let w = 260.0;
            let h = 18.0;
            let x = sw / 2.0 - w / 2.0;
            let y = sh - 60.0;
            let ratio = (p.hp / p.max_hp).clamp(0.0, 1.0);
            draw_rectangle(x - 2.0, y - 2.0, w + 4.0, h + 4.0, col([40, 40, 40], 255));
            if ratio > 0.0 {
                draw_rectangle(x, y, w * ratio, h, col(hp_color(ratio), 255));
            }
            draw_text_centered(
                &format!("HP {}/{}", fmt_g(p.hp), fmt_g(p.max_hp)),
                sw / 2.0,
                y + h - 2.0,
                16.0,
                col([255, 255, 255], 255),
            );
        }
    }
}

async fn load_cyrillic_font() {
    let candidates = [
        "/usr/share/fonts/liberation-sans-fonts/LiberationSans-Regular.ttf",
        "/usr/share/fonts/truetype/dejavu/DejaVuSans.ttf",
        "/usr/share/fonts/truetype/liberation/LiberationSans-Regular.ttf",
    ];
    for path in candidates {
        if let Ok(font) = macroquad::text::load_ttf_font(path).await {
            set_default_font(font);
            return;
        }
    }
    eprintln!("[font] no Cyrillic system font found, using built-in font");
}

fn col(c: [u8; 3], a: u8) -> Color {
    Color::new(c[0] as f32 / 255.0, c[1] as f32 / 255.0, c[2] as f32 / 255.0, a as f32 / 255.0)
}

fn hp_color(ratio: f32) -> [u8; 3] {
    if ratio > 0.5 {
        [80, 220, 80]
    } else if ratio > 0.25 {
        [230, 200, 60]
    } else {
        [230, 70, 70]
    }
}

fn draw_text_centered(text: &str, cx: f32, cy: f32, size: f32, color: Color) {
    let dims = measure_text(text, None, size as u16, 1.0);
    draw_text(text, cx - dims.width / 2.0, cy, size, color);
}

