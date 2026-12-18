mod choices;

use gpui::App;

pub use choices::{Choice, fill, shape};

/// Binds the menu keys and gives menus their check and submenu marks. Call once at startup.
pub fn init(cx: &mut App) {
    // The marks gpui-component's menus drew, so menus look as they did.
    let glyphs = quilt::menu::MenuGlyphs {
        check: "icons/check.svg".into(),
        submenu: "icons/chevron-right.svg".into(),
    };
    quilt::menu::init(cx, glyphs);
}
