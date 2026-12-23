//! Every screen over sample mail; see `kisa_ui::scenes`.
//!
//!   cargo run -p kisa-ui --example kisa_ui_scenes -- --list-scenes
//!   cargo run -p kisa-ui --example kisa_ui_scenes -- --snap out.png --scene inbox --size 900x670 --scale 2 --theme dark --settle

fn main() {
    kisa_ui::scenes::run();
}
