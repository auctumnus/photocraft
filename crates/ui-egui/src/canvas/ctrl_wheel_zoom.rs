//! The optional Ctrl/Cmd + mouse-wheel zoom for document canvases (#5363).

use craft::ui::canvas::WheelNavigation;
use egui::{Context, Event, LayerId, MouseWheelSource, MouseWheelUnit, Pos2, RawInput, Rect, Vec2, ViewportId};
use photocraft_engine::prefs::WheelAction;
use std::collections::HashMap;

use crate::PhotocraftApp;

/// Installed after Craft's input plugin, so a driver pinch (including any whole lines it took) is
/// already an `Event::Zoom`. We only adapt the remaining mouse notches; Craft routes and applies the zoom.
#[derive(Default)]
pub(crate) struct CtrlWheelZoom {
    canvases: HashMap<ViewportId, Vec<(LayerId, Rect)>>,
}

impl CtrlWheelZoom {
    /// Remember the visible document surfaces for the next input pass, including in floating viewports.
    pub(super) fn shown(app: &PhotocraftApp, ui: &egui::Ui, rect: Rect) {
        if app.session.prefs().general.wheel_action_ctrl != WheelAction::Zoom || app.dialog_open() {
            return;
        }
        let ctx = ui.ctx();
        let layer = ui.layer_id();
        let rect = rect.intersect(ui.clip_rect());
        if rect.is_positive()
            && let Some(plugin) = ctx.plugin_opt::<Self>()
        {
            let rect = ctx.layer_transform_to_global(layer).map_or(rect, |transform| transform * rect);
            plugin.lock().canvases.entry(ctx.viewport_id()).or_default().push((layer, rect));
        }
    }
}

impl egui::Plugin for CtrlWheelZoom {
    fn debug_name(&self) -> &'static str {
        "photocraft.ctrl_wheel_zoom"
    }

    fn input_hook(&mut self, ctx: &Context, input: &mut RawInput) {
        let viewport = input.viewport_id;
        self.canvases.retain(|id, _| input.viewports.contains_key(id));
        let Some(canvases) = self.canvases.remove(&viewport) else { return };
        if !input.focused {
            return;
        }
        let pointer = ctx.input_for(viewport, |input| input.pointer.hover_pos());
        let over_canvas = |at: Pos2| {
            // Before egui enters an immediate native viewport, the layer API can only see its parent. In
            // that case use this viewport's clipped rect; Craft checks the actual input layer in its pass.
            let top = (ctx.viewport_id() == viewport).then(|| ctx.layer_id_at(at)).flatten();
            canvases.iter().any(|(layer, rect)| rect.contains(at) && top.is_none_or(|top| *layer == top))
        };
        adapt(input, pointer, over_canvas);
    }
}

/// Only a pass of compatible, discrete mouse notches can change interpretation. Craft combines a pass's
/// wheel events, so keep a batch with other gestures unchanged rather than mixing motion or stealing it.
fn adapt(input: &mut RawInput, mut pointer: Option<Pos2>, over_canvas: impl Fn(Pos2) -> bool) {
    let mut lines = 0.0;
    for event in &input.events {
        match event {
            Event::PointerMoved(pos) | Event::PointerButton { pos, .. } => pointer = Some(*pos),
            Event::PointerGone => pointer = None,
            Event::MouseWheel { delta, .. } if *delta == Vec2::ZERO => {}
            Event::MouseWheel { unit, delta, source, modifiers, .. }
                if *unit == MouseWheelUnit::Line
                    && matches!(source, MouseWheelSource::Wheel | MouseWheelSource::Unknown)
                    && (modifiers.command || modifiers.ctrl || modifiers.mac_cmd)
                    && !modifiers.shift
                    && !modifiers.alt
                    && delta.x == 0.0
                    && delta.y.is_finite()
                    && delta.y.fract() == 0.0
                    && pointer.is_some_and(&over_canvas) =>
            {
                lines += f64::from(delta.y);
            }
            Event::MouseWheel { .. } | Event::Zoom(_) | Event::Rotate(_) | Event::Touch { .. } => return,
            _ => {}
        }
    }
    // The wheel service anchors on the current pointer. Don't move a zoom to a different surface when a
    // pointer move followed the last wheel event in the same batch.
    if lines == 0.0 || !pointer.is_some_and(over_canvas) {
        return;
    }
    let factor = WheelNavigation::NOTCH.powf(lines) as f32;
    if !factor.is_finite() || factor <= 0.0 {
        return;
    }
    // Leave the modifiers on the wheel carrier. Craft still sends a modified wheel to the right taker
    // (including any tool that claims it) and doesn't mistake it for a plain scroll. A modifier zoom
    // works independently of the user's Zoom with Trackpad Pinch setting.
    for event in &mut input.events {
        if let Event::MouseWheel { delta, .. } = event {
            *delta = Vec2::ZERO;
        }
    }
    input.events.push(Event::Zoom(factor));
}
