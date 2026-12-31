//! Thin native shell: poll once, update, snapshot, paint.
mod controller;
mod deck;
mod layout;
mod motion;
mod portrait;
mod render;
mod rules_text;
mod typography;
#[cfg(all(target_os = "macos", palace_sparkle))]
mod updater;
mod window_size;

use controller::{Input, Table};
use deck::Deck;
use macroquad::prelude::*;
#[cfg(feature = "table-downloads")]
use palace::{
    hard_bot::download::{self, Status},
    RuleSet,
};
use typography::Fonts;

const W: f32 = 1000.;
const H: f32 = 720.;
const CW: f32 = 62.;
const CH: f32 = 84.;
const BG: Color = Color::from_rgba(12, 38, 34, 255);
const FELT: Color = Color::from_rgba(22, 61, 52, 255);
const BELT: Color = Color::from_rgba(17, 48, 42, 255);
const INK: Color = Color::from_rgba(29, 41, 38, 255);
const IVORY: Color = Color::from_rgba(250, 243, 224, 255);
const PAPER_DIM: Color = Color::from_rgba(213, 211, 191, 255);
const MINT: Color = Color::from_rgba(185, 218, 198, 255);
const GOLD: Color = Color::from_rgba(245, 200, 107, 255);
const LINE: Color = Color::from_rgba(69, 104, 89, 255);

const STOCK: Vec2 = vec2(426., 316.);
const PILE: Vec2 = vec2(512., 316.);
const STANDARD: Rect = Rect::new(356., 26., 101., 37.);
const HOUSE: Rect = Rect::new(463., 26., 102., 37.);
const AUTOPLAY: Rect = Rect::new(439., 26., 126., 37.);
const COUNTING: Rect = Rect::new(575., 26., 183., 37.);
const CLEARED: Rect = Rect::new(633., 344., 164., 36.);
const HELP: Rect = Rect::new(768., 26., 76., 37.);
const RESTART: Rect = Rect::new(852., 26., 110., 37.);

const NEXT_GAME: Rect = Rect::new(758., 661., 200., 43.);
const FINISH: Rect = Rect::new(410., 661., 218., 43.);
const PLAY: Rect = Rect::new(640., 661., 150., 43.);
const TAKE: Rect = Rect::new(802., 661., 156., 43.);
const CLOSE: Rect = Rect::new(420., 531., 160., 44.);

fn config() -> Conf {
    #[cfg(all(target_os = "macos", palace_sparkle))]
    if updater::testing() {
        updater::test();
    }
    let (window_width, window_height) = window_size::initial_size();
    Conf {
        window_title: "Palace".into(),
        window_width,
        window_height,
        window_resizable: true,
        high_dpi: true,
        icon: Some(window_icon()),
        ..Default::default()
    }
}

/// The Palace icon for the title bar, taskbar and Dock, in place of
/// miniquad's logo. Regenerate the PNGs with `packaging/icons.sh`.
fn window_icon() -> miniquad::conf::Icon {
    fn rgba<const N: usize>(png: &[u8]) -> [u8; N] {
        let image = Image::from_file_with_format(png, Some(ImageFormat::Png)).expect("the bundled window icon is a valid PNG");
        image.bytes.try_into().expect("the bundled window icon has the right size")
    }
    miniquad::conf::Icon {
        small: rgba(include_bytes!("../assets/icon/icon-16.png")),
        medium: rgba(include_bytes!("../assets/icon/icon-32.png")),
        big: rgba(include_bytes!("../assets/icon/icon-64.png")),
    }
}

fn box_rect(at: Vec2) -> Rect {
    layout::card_rect(at)
}

fn ease(t: f32) -> f32 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

#[cfg(target_arch = "wasm32")]
fn accessible_takeover_pressed() -> bool {
    #[link(wasm_import_module = "env")]
    extern "C" {
        fn palace_takeover_pressed() -> bool;
    }
    // The accessible HTML button sets a single pending request.
    unsafe { palace_takeover_pressed() }
}
#[cfg(not(target_arch = "wasm32"))]
fn accessible_takeover_pressed() -> bool {
    false
}

#[cfg(target_arch = "wasm32")]
fn accessible_takeover_state(button: Option<controller::Button>) {
    #[link(wasm_import_module = "env")]
    extern "C" {
        fn palace_takeover_state(state: u32);
    }
    let state = match button.map(|button| button.label) {
        None => 0,
        Some("Finish the game for me") if button.is_some_and(|b| b.enabled) => 1,
        Some("Stop · Choosing…") => 2,
        Some("Stop · Hard (Neural)") => 3,
        Some("Stop · Neural") => 4,
        Some("Stop · Hard") => 5,
        Some("Stop · Medium") => 6,
        Some("Stop · Easy") => 7,
        _ => 0,
    };
    // Updates the accessible button with the same state as the canvas.
    unsafe {
        palace_takeover_state(state);
    }
}

/// A quiet corner note while the optional move table is fetched.
#[cfg(feature = "table-downloads")]
fn table_note(status: Status, rules: RuleSet) -> Option<String> {
    let name = if rules == RuleSet::House { "House" } else { "Standard" };
    match status {
        Status::Downloading(bytes) => Some(format!("Downloading {name} move table… {}%", bytes * 100 / download::size(rules))),
        Status::Verifying => Some(format!("Verifying {name} move table…")),
        Status::Checking | Status::Ready | Status::Unavailable => None,
    }
}

#[macroquad::main(config)]
async fn main() {
    // Miniquad runs the first frame on the AppKit thread after menu setup.
    #[cfg(all(target_os = "macos", palace_sparkle))]
    updater::start();
    let fonts = Fonts::load();
    let deck = Deck::load();
    let felt = motion::felt();
    let mut t = Table::at_launch(get_time(), false);
    let mut touched_at = None;
    #[cfg(feature = "table-downloads")]
    let mut updates = [None, None];
    #[cfg(feature = "table-downloads")]
    let mut table_status = [None, None];
    loop {
        let now = get_time();
        // The desktop window keeps one table at every size. Browsers include phones.
        let screen = vec2(screen_width(), screen_height());
        let scene = t.fit_layout(screen, cfg!(target_arch = "wasm32"));
        let mut camera = Camera2D::from_display_rect(scene);
        // Keep screen-space y increasing downward with Macroquad's on-screen pass.
        // Use this same camera for rendering and pointer hit testing.
        camera.zoom.y = camera.zoom.y.abs();
        // screen_width/height and mouse_position are all logical units.
        // Scaling the pointer again by screen_dpi_scale() would offset hits.
        let (x, y) = mouse_position();
        // A lifted finger leaves the simulated mouse behind. Keep it for the
        // release frame, then park it so nothing stays hovered.
        if !touches().is_empty() {
            touched_at = Some((x, y));
        } else if touched_at.is_some_and(|at| at != (x, y)) {
            touched_at = None;
        }
        let parked = touched_at.is_some() && touches().is_empty();
        let m = if parked { vec2(-1e5, -1e5) } else { camera.screen_to_world(vec2(x, y)) };
        let input = Input {
            pointer: m,
            tap_lifts: touched_at.is_some() || layout::portrait().is_some(),
            click: is_mouse_button_pressed(MouseButton::Left),
            right_click: is_mouse_button_pressed(MouseButton::Right),
            down: is_mouse_button_down(MouseButton::Left),
            release: is_mouse_button_released(MouseButton::Left),
            shift: is_key_down(KeyCode::LeftShift) || is_key_down(KeyCode::RightShift),
            cancel: is_key_pressed(KeyCode::Escape),
            help: is_key_pressed(KeyCode::H),
            motion: is_key_pressed(KeyCode::M),
            confirm: is_key_pressed(KeyCode::Enter),
            pickup: is_key_pressed(KeyCode::P),
            left: is_key_pressed(KeyCode::Left),
            right: is_key_pressed(KeyCode::Right),
            mark: is_key_pressed(KeyCode::Space),
            finish: is_key_pressed(KeyCode::F) | accessible_takeover_pressed(),
        };
        t.step(input, now);
        // The hand may have changed, and its size decides the card sizes.
        t.fit_layout(screen, cfg!(target_arch = "wasm32"));
        let frame = t.frame(m, now);
        #[cfg(target_arch = "wasm32")]
        accessible_takeover_state(frame.controls.finish);
        clear_background(if layout::portrait().is_some() { FELT } else { BG });
        set_camera(&camera);
        match layout::portrait() {
            Some(p) => portrait::draw_table(&fonts, &deck, p, &frame),
            None => render::draw_table(&fonts, &deck, &felt, &frame),
        }
        // Activate downloads only while playing a ruleset that needs a table.
        #[cfg(any(target_arch = "wasm32", feature = "table-downloads"))]
        if frame.new_game.is_none() && (frame.counting || frame.opponent != controller::Difficulty::Easy || frame.takeover_table) {
            #[cfg(target_arch = "wasm32")]
            {
                #[link(wasm_import_module = "env")]
                extern "C" {
                    fn table_select(standard: u32);
                }
                // SAFETY: the browser accepts a scalar ruleset selector.
                unsafe {
                    table_select(u32::from(!frame.house));
                }
            }
            #[cfg(feature = "table-downloads")]
            {
                let rules = if frame.house { RuleSet::House } else { RuleSet::Standard };
                let slot = usize::from(frame.house);
                let rx = updates[slot].get_or_insert_with(|| download::start(rules));
                while let Ok(status) = rx.try_recv() {
                    table_status[slot] = Some(status);
                }
                if let Some(note) = table_status[slot].and_then(|s| table_note(s, rules)) {
                    fonts.regular.label(&note, 12).draw(26., H - 6., PAPER_DIM);
                }
            }
        }
        set_default_camera();
        next_frame().await;
    }
}
