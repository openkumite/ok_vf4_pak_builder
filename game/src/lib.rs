//! Virtua Fighter 4 Evolution (alpha) as a game pak: its title, menus, Arcade, VS and both trainings, the fights and
//! their picture. The fight's rules are `crate::rules`; the disc's data is the pak's `assets`.
mod art;
pub mod front;
mod hud;
mod menu;
mod net;
mod party;
mod play;
pub mod rules;
mod save;
mod selector;

pub(crate) use kumite_sdk::gpu;
pub use play::Play;

macro_rules! note {
    ($($t:tt)*) => { kumite_sdk::log(&format!($($t)*)) };
}
pub(crate) use note;

/// None: it could not start, and said so.
pub struct Vf4(Option<Box<Play>>);
fn told<T>(r: anyhow::Result<T>) -> Option<T> {
    r.map_err(|e| kumite_sdk::exit(&format!("Virtua Fighter 4 stopped. {e:#}"))).ok()
}
/// Guard, punch and kick by their names; the chords are the pad's shoulder buttons.
fn touch_pad() {
    use kumite_sdk::{TouchButton, TouchPlace as At};
    use kumite_settings::controls::PadButton as B;
    let named = [
        (At::Left, "G", B::West),
        (At::Bottom, "P", B::South),
        (At::Right, "K", B::East),
        (At::Top, "P+K", B::R1),
        (At::TopLeft, "G+P", B::L1),
        (At::BottomRight, "G+K", B::R2),
        (At::TopRight, "G+P+K", B::L2),
    ];
    kumite_sdk::touch_pad(named.map(|(place, label, b)| TouchButton { place, label: label.into(), buttons: 1 << b as u16 }).into());
}
impl kumite_sdk::Game for Vf4 {
    fn new() -> Self {
        kumite_fs::set_source(|path| kumite_sdk::file(path.to_str()?), |path| kumite_sdk::file_size(path.to_str()?));
        touch_pad();
        // the PS2's picture: its textures filtered (the GS's bilinear); smooth silhouettes where the screen is large
        gpu::Renderer { size: [1.; 2] }.look(true, 4);
        Self(told(Play::new(std::path::Path::new("assets"), &kumite_sdk::args())).map(Box::new))
    }
    fn tick(&mut self, input: &kumite_sdk::Input) {
        if let Some(play) = &mut self.0 {
            told(play.tick(&gpu::Renderer { size: [1.; 2] }, input));
        }
    }
    fn draw(&mut self, size: [f32; 2]) {
        if let Some(play) = &mut self.0 {
            told(play.draw(&mut gpu::Renderer { size }, size));
        }
    }
}
#[cfg(all(target_os = "wasi", feature = "game"))]
kumite_sdk::game!(Vf4);
