//! Visual level editor (macroquad), compatible with `level.json` format.

use crate::model::{short_uuid, type_color, GameObject, Level, DEFAULT_WORLD};
use macroquad::input::{
    is_key_down, is_key_pressed, is_mouse_button_down, is_mouse_button_pressed,
    is_mouse_button_released, mouse_position, mouse_wheel, KeyCode, MouseButton,
};
use macroquad::prelude::{Conf, Color};
use macroquad::shapes::{draw_line, draw_rectangle, draw_rectangle_lines};
use macroquad::text::{draw_text, measure_text, set_default_font};
use macroquad::time::get_frame_time;
use macroquad::window::{clear_background, next_frame, screen_height, screen_width};
use macroquad::Window;

const PANEL_WIDTH: f32 = 250.0;
const GRID_SIZE: f32 = 50.0;

pub struct EditorConfig {
    pub width: i32,
    pub height: i32,
    pub level_path: String,
}

#[derive(Clone, Copy, PartialEq)]
enum Tool {
    Select,
    Create,
}

#[derive(Clone, Copy)]
enum Action {
    Tool(Tool),
    CreateType(&'static str),
    Save,
    Load,
    ToggleGrid,
    Delete,
    Export,
}

struct Button {
    x: f32,
    y: f32,
    w: f32,
    h: f32,
    label: &'static str,
    action: Action,
}

impl Button {
    fn contains(&self, x: f32, y: f32) -> bool {
        x >= self.x && x <= self.x + self.w && y >= self.y && y <= self.y + self.h
    }
}

pub fn run(cfg: EditorConfig) {
    let mut conf = Conf::default();
    conf.window_title = "2D Game Level Editor".to_string();
    conf.window_width = cfg.width;
    conf.window_height = cfg.height;
    Window::from_config(conf, async move {
        let mut editor = LevelEditor::new(cfg.level_path).await;
        editor.run().await;
    });
}

struct LevelEditor {
    level: Level,
    file_path: String,
    selected: Option<usize>,
    camera_x: f32,
    camera_y: f32,
    zoom: f32,
    show_grid: bool,
    tool: Tool,
    create_type: &'static str,
    drag_offset: Option<(f32, f32)>,
    pan_last: Option<(f32, f32)>,
    buttons: Vec<Button>,
}

impl LevelEditor {
    async fn new(file_path: String) -> Self {
        load_cyrillic_font().await;
        let level = match Level::load(&file_path) {
            Ok(l) => {
                println!("Loaded level: {file_path} ({} objects)", l.objects.len());
                l
            }
            Err(_) => Level {
                world_width: DEFAULT_WORLD,
                world_height: DEFAULT_WORLD,
                objects: Vec::new(),
            },
        };

        let buttons = vec![
            Button { x: 0.0, y: 70.0, w: 110.0, h: 30.0, label: "Select", action: Action::Tool(Tool::Select) },
            Button { x: 120.0, y: 70.0, w: 110.0, h: 30.0, label: "Create", action: Action::Tool(Tool::Create) },
            Button { x: 0.0, y: 120.0, w: 110.0, h: 30.0, label: "Rectangle", action: Action::CreateType("rectangle") },
            Button { x: 120.0, y: 120.0, w: 110.0, h: 30.0, label: "Spawn", action: Action::CreateType("spawn") },
            Button { x: 0.0, y: 155.0, w: 110.0, h: 30.0, label: "Wall", action: Action::CreateType("wall") },
            Button { x: 120.0, y: 155.0, w: 110.0, h: 30.0, label: "Heal", action: Action::CreateType("heal") },
            Button { x: 0.0, y: 190.0, w: 110.0, h: 30.0, label: "Damage", action: Action::CreateType("damage") },
            Button { x: 120.0, y: 190.0, w: 110.0, h: 30.0, label: "Killbrick", action: Action::CreateType("killbrick") },
            Button { x: 0.0, y: 235.0, w: 110.0, h: 30.0, label: "Save", action: Action::Save },
            Button { x: 120.0, y: 235.0, w: 110.0, h: 30.0, label: "Load", action: Action::Load },
            Button { x: 0.0, y: 275.0, w: 110.0, h: 30.0, label: "Grid", action: Action::ToggleGrid },
            Button { x: 120.0, y: 275.0, w: 110.0, h: 30.0, label: "Delete", action: Action::Delete },
            Button { x: 0.0, y: 315.0, w: 230.0, h: 30.0, label: "Export to JSON", action: Action::Export },
        ];

        Self {
            level,
            file_path,
            selected: None,
            camera_x: 0.0,
            camera_y: 0.0,
            zoom: 1.0,
            show_grid: true,
            tool: Tool::Select,
            create_type: "rectangle",
            drag_offset: None,
            pan_last: None,
            buttons,
        }
    }

    fn world_to_screen(&self, x: f32, y: f32) -> (f32, f32) {
        ((x - self.camera_x) * self.zoom, (y - self.camera_y) * self.zoom)
    }

    fn screen_to_world(&self, x: f32, y: f32) -> (f32, f32) {
        (x / self.zoom + self.camera_x, y / self.zoom + self.camera_y)
    }

    fn handle_input(&mut self) {
        let (mx, my) = mouse_position();
        let sw = screen_width();
        let panel_x = sw - PANEL_WIDTH;

        if is_key_pressed(KeyCode::Escape) {
            self.selected = None;
        }
        if is_key_pressed(KeyCode::Delete) || is_key_pressed(KeyCode::Backspace) {
            self.delete_selected();
        }
        if is_key_pressed(KeyCode::G) {
            self.show_grid = !self.show_grid;
        }
        if is_key_pressed(KeyCode::Equal) {
            self.zoom = (self.zoom + 0.1).min(3.0);
        }
        if is_key_pressed(KeyCode::Minus) {
            self.zoom = (self.zoom - 0.1).max(0.1);
        }
        let (_, wheel_y) = mouse_wheel();
        if wheel_y != 0.0 {
            self.zoom = (self.zoom + wheel_y * 0.1).clamp(0.1, 3.0);
        }

        let pan_speed = 400.0 / self.zoom * get_frame_time();
        if is_key_down(KeyCode::W) || is_key_down(KeyCode::Up) {
            self.camera_y -= pan_speed;
        }
        if is_key_down(KeyCode::S) || is_key_down(KeyCode::Down) {
            self.camera_y += pan_speed;
        }
        if is_key_down(KeyCode::A) || is_key_down(KeyCode::Left) {
            self.camera_x -= pan_speed;
        }
        if is_key_down(KeyCode::D) || is_key_down(KeyCode::Right) {
            self.camera_x += pan_speed;
        }

        if is_mouse_button_pressed(MouseButton::Left) {
            if mx >= panel_x {
                for btn in &self.buttons {
                    if btn.contains(mx - panel_x, my) {
                        match btn.action {
                            Action::Tool(t) => self.tool = t,
                            Action::CreateType(t) => self.create_type = t,
                            Action::Save => self.save(),
                            Action::Load => self.load(),
                            Action::ToggleGrid => self.show_grid = !self.show_grid,
                            Action::Delete => self.delete_selected(),
                            Action::Export => self.export_json(),
                        }
                        break;
                    }
                }
            } else {
                let (wx, wy) = self.screen_to_world(mx, my);
                match self.tool {
                    Tool::Select => {
                        self.selected = None;
                        for (i, obj) in self.level.objects.iter().enumerate().rev() {
                            if obj.contains(wx, wy) {
                                self.selected = Some(i);
                                self.drag_offset = Some((wx - obj.x, wy - obj.y));
                                break;
                            }
                        }
                        if self.selected.is_none() {
                            self.pan_last = Some((mx, my));
                        }
                    }
                    Tool::Create => {
                        let c = type_color(self.create_type);
                        let mut props = serde_json::Map::new();
                        props.insert("color".into(), serde_json::json!([c[0], c[1], c[2]]));
                        let obj = GameObject {
                            id: short_uuid(),
                            x: wx,
                            y: wy,
                            width: 100.0,
                            height: 100.0,
                            object_type: self.create_type.to_string(),
                            properties: props,
                        };
                        self.level.objects.push(obj);
                        self.selected = Some(self.level.objects.len() - 1);
                    }
                }
            }
        }

        if is_mouse_button_down(MouseButton::Left) && mx < panel_x {
            let (wx, wy) = self.screen_to_world(mx, my);
            if let (Tool::Select, Some(idx), Some((ox, oy))) = (self.tool, self.selected, self.drag_offset) {
                if let Some(obj) = self.level.objects.get_mut(idx) {
                    obj.x = wx - ox;
                    obj.y = wy - oy;
                }
            } else if let Some((px, py)) = self.pan_last {
                self.camera_x -= (mx - px) / self.zoom;
                self.camera_y -= (my - py) / self.zoom;
                self.pan_last = Some((mx, my));
            }
        }

        if is_mouse_button_released(MouseButton::Left) {
            self.drag_offset = None;
            self.pan_last = None;
        }
    }

    fn delete_selected(&mut self) {
        if let Some(i) = self.selected.take() {
            if i < self.level.objects.len() {
                self.level.objects.remove(i);
            }
        }
    }

    fn save(&self) {
        match self.level.save(&self.file_path) {
            Ok(()) => println!("Level saved to {}", self.file_path),
            Err(e) => eprintln!("Save failed: {e}"),
        }
    }

    fn load(&mut self) {
        match Level::load(&self.file_path) {
            Ok(level) => {
                println!("Level loaded from {} ({} objects)", self.file_path, level.objects.len());
                self.level = level;
                self.selected = None;
            }
            Err(e) => eprintln!("Load failed: {e}"),
        }
    }

    fn export_json(&self) {
        match serde_json::to_string_pretty(&self.level) {
            Ok(s) => println!("\n=== LEVEL DATA ===\n{s}\n==================\n"),
            Err(e) => eprintln!("Export failed: {e}"),
        }
    }

    async fn run(&mut self) {
        loop {
            self.handle_input();
            self.draw();
            next_frame().await;
        }
    }

    fn draw(&self) {
        clear_background(c([30, 30, 30]));
        let sw = screen_width();
        let sh = screen_height();
        let panel_x = sw - PANEL_WIDTH;

        // Grid
        if self.show_grid {
            let start_x = (self.camera_x / GRID_SIZE).floor() * GRID_SIZE;
            let start_y = (self.camera_y / GRID_SIZE).floor() * GRID_SIZE;
            let end_x = self.camera_x + panel_x / self.zoom;
            let end_y = self.camera_y + sh / self.zoom;
            let mut x = start_x;
            while x <= end_x {
                let sx = (x - self.camera_x) * self.zoom;
                if sx <= panel_x {
                    draw_line(sx, 0.0, sx, sh, 1.0, c([50, 50, 50]));
                }
                x += GRID_SIZE;
            }
            let mut y = start_y;
            while y <= end_y {
                let sy = (y - self.camera_y) * self.zoom;
                draw_line(0.0, sy, panel_x, sy, 1.0, c([50, 50, 50]));
                y += GRID_SIZE;
            }
        }

        // World border
        let (wx0, wy0) = self.world_to_screen(0.0, 0.0);
        draw_rectangle_lines(
            wx0,
            wy0,
            self.level.world_width * self.zoom,
            self.level.world_height * self.zoom,
            2.0,
            c([100, 100, 100]),
        );

        // Objects
        for (i, obj) in self.level.objects.iter().enumerate() {
            let (sx, sy) = self.world_to_screen(obj.x, obj.y);
            let w = obj.width * self.zoom;
            let h = obj.height * self.zoom;
            if sx > panel_x || sy > sh || sx + w < 0.0 || sy + h < 0.0 {
                continue;
            }
            draw_rectangle(sx, sy, w, h, c(obj.color()));
            draw_rectangle_lines(sx, sy, w, h, 1.0, c([255, 255, 255]));
            if self.selected == Some(i) {
                draw_rectangle_lines(sx - 2.0, sy - 2.0, w + 4.0, h + 4.0, 2.0, c([255, 255, 0]));
            }
            draw_text(&obj.object_type, sx + 5.0, sy + 18.0, 16.0, c([255, 255, 255]));
        }

        // Right panel
        draw_rectangle(panel_x, 0.0, PANEL_WIDTH, sh, c([40, 40, 40]));
        draw_text("Editor Panel", panel_x + 10.0, 28.0, 22.0, c([255, 255, 255]));
        for (y, label) in [
            (62.0, "Tools"),
            (112.0, "Object Type"),
            (227.0, "Actions"),
            (267.0, "View"),
            (307.0, "Export"),
        ] {
            draw_text(label, panel_x + 10.0, y, 16.0, c([200, 200, 200]));
        }

        let (mx, my) = mouse_position();
        for btn in &self.buttons {
            let hover = mx >= panel_x + btn.x
                && mx <= panel_x + btn.x + btn.w
                && my >= btn.y
                && my <= btn.y + btn.h;
            draw_rectangle(
                panel_x + btn.x,
                btn.y,
                btn.w,
                btn.h,
                c(if hover { [80, 80, 80] } else { [60, 60, 60] }),
            );
            draw_rectangle_lines(panel_x + btn.x, btn.y, btn.w, btn.h, 1.0, c([255, 255, 255]));
            let dims = measure_text(btn.label, None, 16, 1.0);
            draw_text(
                btn.label,
                panel_x + btn.x + (btn.w - dims.width) / 2.0,
                btn.y + 21.0,
                16.0,
                c([255, 255, 255]),
            );
        }

        let mut info_y = 365.0;
        let info = [
            format!("Objects: {}", self.level.objects.len()),
            format!("Camera: ({:.0}, {:.0})", self.camera_x, self.camera_y),
            format!("Zoom: {:.1}x", self.zoom),
            format!("Create: {}", self.create_type),
            "WASD - Pan | +/- - Zoom".to_string(),
            "G - Grid | Del - Delete".to_string(),
        ];
        for line in info {
            draw_text(&line, panel_x + 10.0, info_y, 15.0, c([220, 220, 220]));
            info_y += 20.0;
        }
        if let Some(idx) = self.selected {
            if let Some(obj) = self.level.objects.get(idx) {
                info_y += 10.0;
                draw_text("Selected:", panel_x + 10.0, info_y, 16.0, c([255, 255, 0]));
                info_y += 20.0;
                for line in [
                    format!("ID: {}", obj.id),
                    format!("Type: {}", obj.object_type),
                    format!("X: {:.0}  Y: {:.0}", obj.x, obj.y),
                    format!("W: {:.0}  H: {:.0}", obj.width, obj.height),
                ] {
                    draw_text(&line, panel_x + 10.0, info_y, 15.0, c([255, 255, 255]));
                    info_y += 18.0;
                }
            }
        }

        // Cursor coordinates
        let (cwx, cwy) = self.screen_to_world(mx, my);
        draw_text(
            &format!("({:.0}, {:.0})", cwx, cwy),
            10.0,
            24.0,
            18.0,
            c([255, 255, 255]),
        );
    }
}

fn c(rgb: [u8; 3]) -> Color {
    Color::new(rgb[0] as f32 / 255.0, rgb[1] as f32 / 255.0, rgb[2] as f32 / 255.0, 1.0)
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
}
