// Example local script for the Rust game client.
// Loaded from `scripts/*.rhai` on start and on F5.

fn start(game) {
    game.notify("Скриптинг Rhai активен! F5 — перезагрузка");
}

fn update(game, dt) {
    // game.play_sound("coin");
    // game.fire_event("heartbeat", #{ "time": game.time });
}

fn on_key(game, key) {
    if key == "g" {
        game.notify("Клавиша G нажата");
    }
}

fn on_chat(game, player_id, name, text) {
    if text == "!ping" {
        game.chat("pong!");
        game.play_sound("beep");
    }
}

fn on_event(game, event, data) {
    if event == "hello" {
        game.notify("Получено событие hello");
    }
}
