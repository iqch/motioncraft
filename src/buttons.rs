use super::*;
use theme::{TOOL_BUTTON,TOOL_ICON,TARGET};
use egui::Color32;
use crate::icons::{self,Icon};
pub fn tool(ui:&mut Ui,icon:Icon,active:bool,name:&str)->egui::Response {
        let (rect, resp) = ui.allocate_exact_size(vec2(TOOL_BUTTON, TOOL_BUTTON), Sense::click());
        // The active tool sits on a lighter gray block with a white icon; the rest are a
        // step dimmer, so the one in hand stands out without colour.
        let bg = if active {
            T.active
        } else if resp.hovered() {
            T.header
        } else {
            Color32::TRANSPARENT
        };
        ui.painter().rect_filled(rect, T.rc(), bg);
        let tint = if active { T.on_active } else if resp.hovered() { T.icon_hot } else { T.icon };
        icons::paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(TOOL_ICON, TOOL_ICON)), icon, tint);

    resp.on_hover_text(name)
}
pub fn icon_button(ui: &mut egui::Ui, tip: &str, on: Option<bool>, icon: Icon) -> egui::Response {
    icon_button_wide(ui, tip, on, icon, TARGET + 4.0)
}

/// [`icon_button`] at another width: narrower at the end of a row of fields in a narrow panel.
pub fn icon_button_wide(ui: &mut egui::Ui, tip: &str, on: Option<bool>, icon: Icon, width: f32) -> egui::Response {
    let active = on == Some(true);
    let (rect, resp) = ui.allocate_exact_size(vec2(width, TARGET), Sense::click());
    // Same language as the tools: a toggle that is on is a lighter gray block, icon white.
    let bg = if active {
        T.active
    } else if resp.hovered() {
        T.header
    } else {
        Color32::TRANSPARENT
    };
    ui.painter().rect_filled(rect, T.rc(), bg);
    icons::paint(ui.painter(), Rect::from_center_size(rect.center(), vec2(16.0, 16.0)), icon, if active { T.on_active } else if resp.hovered() { T.icon_hot } else { T.icon });
    resp.on_hover_text(tip)
}
