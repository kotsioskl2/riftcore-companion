//! Summoner's Rift minimap timers and jungle route, drawn right on League's own minimap.
//!
//! Spots are measured on League's minimap (the map square inside League's frame) and given in
//! % of that square from its bottom-left corner (blue base) to its top-right corner (red base);
//! flipping the minimap to the left moves the whole square, it does not mirror the map.
//!
//! Real data only: objective timers and inhibitor respawns from Live Client events, the fixed
//! first spawns of the jungle camps (1:30) and scuttle crabs (3:30), and the camp timers the
//! user runs in the Timers drawer. The jungle route is the user's plan: an order, no times.
//! Strictly gated to Summoner's Rift (`LiveGameState::is_summoners_rift()`) and uses
//! [`LiveGameState::objective_timers_at`] so BARON is never duplicated.

use crate::domain::live_game::{countdown_secs, LiveGameState, MapLane, MapTeam, ObjectiveKind};
use crate::overlay::host::OverlayPanelSettings;
use crate::overlay::panels::palette::{tint, ACCENT, PANEL, TEXT, TEXT_DIM};
use eframe::egui::{self, text::Galley, Color32, FontId, Pos2, Rect, Sense, Stroke, Vec2};
use std::collections::HashMap;
use std::sync::Arc;

/// One step of the opening jungle clear the user plans: the order only, no times.
#[derive(Clone, Debug, PartialEq)]
pub struct RouteStepPin {
    pub step: usize,
    pub camp_name: &'static str,
    pub x_pct: f32,
    pub y_pct: f32,
}

/// What a minimap timer counts down to.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MapTimerKind {
    /// Dragon, Voidgrubs, Rift Herald or Baron spawning in its pit.
    Objective(ObjectiveKind),
    /// An inhibitor respawning, 5:00 after it fell.
    Inhibitor(MapTeam, MapLane),
    /// The first spawn of a jungle camp (1:30) or scuttle crab (3:30).
    FirstSpawn,
    /// A camp respawn timer the user runs in the Timers drawer.
    ManualCamp,
}

/// A countdown drawn as a plain number on its spot of League's minimap.
#[derive(Clone, Debug, PartialEq)]
pub struct MapTimerPin {
    pub kind: MapTimerKind,
    /// What the timer is for ("Dragon", "Blue Buff", "Top inhibitor").
    pub name: &'static str,
    pub remaining_secs: u64,
    pub x_pct: f32,
    pub y_pct: f32,
}

impl MapTimerPin {
    /// The number shown on the map, `m:ss`.
    pub fn text(&self) -> String {
        map_clock(self.remaining_secs)
    }
}

/// `m:ss` without a leading zero ("1:54", "12:05"), as timers read on the minimap.
pub fn map_clock(secs: u64) -> String {
    format!("{}:{:02}", secs / 60, secs % 60)
}

/// Pins drawn over League's minimap. Map percentages run from League's bottom-left (blue
/// base, 0 %) to top-right (red base, 100 %); flipping the minimap to the left moves the whole
/// square, it does not mirror the map.
#[derive(Clone, Debug, PartialEq)]
pub struct MinimapGuideModel {
    pub is_red_side: bool,
    /// Side length of the minimap square, in HUD points.
    pub size_px: f32,
    pub left: f32,
    pub bottom: f32,
    /// Minimap sits bottom-left (League's flip setting) instead of bottom-right.
    pub flipped_left: bool,
    pub route_pins: Vec<RouteStepPin>,
    /// Running countdowns, at most one per spot.
    pub timer_pins: Vec<MapTimerPin>,
}

/// Minimap square at map scale 1.0, as a share of the HUD height (calibrated at 1080p).
const MINIMAP_SIZE_PER_HEIGHT: f32 = 0.2435;
/// Gap between League's minimap and the screen edges, as a share of the HUD height.
const MINIMAP_MARGIN_PER_HEIGHT: f32 = 0.0204;
/// League's decorative minimap frame around the map square, as a share of the square's side
/// (measured on League's minimap: about 5.5 % on each side).
const MINIMAP_FRAME_PER_SIDE: f32 = 0.06;
/// Minimap side (points) the pin sizes below are designed for (1080p, default map scale).
const PIN_DESIGN_SIZE: f32 = 284.0;
/// Largest minimap offset the settings accept, in points (as on the settings page).
const NUDGE_LIMIT: f32 = 250.0;

/// Jungle camps first spawn at 1:30 and the scuttle crabs at 3:30 (game seconds).
pub const CAMP_FIRST_SPAWN_SECS: u64 = 90;
pub const SCUTTLE_FIRST_SPAWN_SECS: u64 = 210;

/// Spots on League's minimap (% of the map square, from the bottom-left corner), measured on
/// League's minimap image: the centres of League's own pit, camp and inhibitor icons.
mod spot {
    pub const BARON_PIT: (f32, f32) = (33.4, 71.0);
    pub const DRAGON_PIT: (f32, f32) = (67.6, 29.1);
    pub const SCUTTLE_TOP: (f32, f32) = (29.2, 64.5);
    pub const SCUTTLE_BOT: (f32, f32) = (70.9, 34.4);
    /// Blue Buff, Gromp, Wolves, Raptors, Red Buff, Krugs of the ORDER (blue) jungle.
    pub const ORDER_CAMPS: [(f32, f32); 6] = [
        (25.3, 53.8),
        (14.5, 56.8),
        (25.1, 43.8),
        (48.1, 35.4),
        (52.1, 27.3),
        (56.8, 17.0),
    ];
    /// The same camps of the CHAOS (red) jungle.
    pub const CHAOS_CAMPS: [(f32, f32); 6] = [
        (75.7, 46.6),
        (85.9, 43.1),
        (75.4, 56.3),
        (52.5, 64.7),
        (47.6, 74.1),
        (43.8, 83.1),
    ];
    /// Top, mid and bottom inhibitors of ORDER, then of CHAOS.
    pub const ORDER_INHIBITORS: [(f32, f32); 3] = [(7.3, 23.6), (21.2, 21.2), (23.2, 7.8)];
    pub const CHAOS_INHIBITORS: [(f32, f32); 3] = [(76.5, 92.3), (78.8, 78.7), (92.5, 76.3)];
}

/// A camp of each team's jungle (the scuttle crabs live in the river).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum JungleCamp {
    BlueBuff,
    Gromp,
    Wolves,
    Raptors,
    RedBuff,
    Krugs,
}

impl JungleCamp {
    pub const ALL: [Self; 6] = [
        Self::BlueBuff,
        Self::Gromp,
        Self::Wolves,
        Self::Raptors,
        Self::RedBuff,
        Self::Krugs,
    ];

    pub fn name(self) -> &'static str {
        match self {
            Self::BlueBuff => "Blue Buff",
            Self::Gromp => "Gromp",
            Self::Wolves => "Wolves",
            Self::Raptors => "Raptors",
            Self::RedBuff => "Red Buff",
            Self::Krugs => "Krugs",
        }
    }

    /// The camp's spot in `team`'s jungle.
    pub fn spot(self, team: MapTeam) -> (f32, f32) {
        let camps = match team {
            MapTeam::Order => &spot::ORDER_CAMPS,
            MapTeam::Chaos => &spot::CHAOS_CAMPS,
        };
        camps[self as usize]
    }
}

/// Key of a camp's timer in the Timers drawer ("BLUE BUFF" -> `jungle-camp-blue-buff`).
pub fn camp_timer_key(camp: &str) -> String {
    format!(
        "jungle-camp-{}",
        camp.trim().to_ascii_lowercase().replace(' ', "-")
    )
}

/// Timers-drawer names of the scuttle crabs in the top and bottom river, with their spots.
pub const SCUTTLES: [(&str, (f32, f32)); 2] = [
    ("Scuttle Top", spot::SCUTTLE_TOP),
    ("Scuttle Bot", spot::SCUTTLE_BOT),
];

/// Spot of `team`'s `lane` inhibitor.
pub fn inhibitor_spot(team: MapTeam, lane: MapLane) -> (f32, f32) {
    let inhibitors = match team {
        MapTeam::Order => &spot::ORDER_INHIBITORS,
        MapTeam::Chaos => &spot::CHAOS_INHIBITORS,
    };
    inhibitors[lane as usize]
}

/// The usual full opening clear of `team`'s jungle from the red or blue buff, ending at the
/// scuttle crab next to the last camp: `(camp name, spot)` in order.
fn opening_route(team: MapTeam, start_buff: &str) -> Vec<(&'static str, (f32, f32))> {
    use JungleCamp::*;
    let camps = if start_buff.eq_ignore_ascii_case("blue") {
        [BlueBuff, Gromp, Wolves, Raptors, RedBuff, Krugs]
    } else {
        [RedBuff, Krugs, Raptors, Wolves, BlueBuff, Gromp]
    };
    let mut route: Vec<_> = camps
        .iter()
        .map(|camp| (camp.name(), camp.spot(team)))
        .collect();
    let last = route[route.len() - 1].1;
    let distance = |(x, y): (f32, f32)| (x - last.0).hypot(y - last.1);
    let scuttle = if distance(spot::SCUTTLE_TOP) <= distance(spot::SCUTTLE_BOT) {
        spot::SCUTTLE_TOP
    } else {
        spot::SCUTTLE_BOT
    };
    route.push(("Scuttle Crab", scuttle));
    route
}

impl MinimapGuideModel {
    pub fn map_point(&self, x_pct: f32, y_pct: f32) -> Pos2 {
        Pos2::new(
            self.left + self.size_px * x_pct / 100.0,
            self.bottom - self.size_px * y_pct / 100.0,
        )
    }

    /// League's minimap square the pins are drawn inside.
    pub fn square(&self) -> Rect {
        Rect::from_min_size(
            Pos2::new(self.left, self.bottom - self.size_px),
            Vec2::splat(self.size_px),
        )
    }

    /// Pin and label sizes follow the minimap so they keep their place at any resolution.
    fn pin_scale(&self) -> f32 {
        pin_scale(self.size_px)
    }

    /// Radius of the numbered jungle-route dots.
    pub fn route_pin_radius(&self) -> f32 {
        5.5 * self.pin_scale()
    }

    /// Font size of a timer's number: objectives a little larger than camps and inhibitors.
    pub fn timer_font_size(&self, kind: MapTimerKind) -> f32 {
        let size = match kind {
            MapTimerKind::Objective(_) => 12.5,
            _ => 10.5,
        };
        size * self.pin_scale()
    }

    /// Where a timer's number of `size` goes: centred on its spot, or just under the route
    /// dot when the route plan has a step there; always inside the minimap square.
    pub fn timer_label_rect(&self, pin: &MapTimerPin, size: Vec2) -> Rect {
        let spot = self.map_point(pin.x_pct, pin.y_pct);
        let under_dot = self
            .route_pins
            .iter()
            .any(|step| step.x_pct == pin.x_pct && step.y_pct == pin.y_pct);
        let center = if under_dot {
            spot + Vec2::new(0.0, self.route_pin_radius() + size.y / 2.0)
        } else {
            spot
        };
        keep_inside(Rect::from_center_size(center, size), self.square())
    }
}

fn pin_scale(size: f32) -> f32 {
    (size / PIN_DESIGN_SIZE).clamp(0.6, 1.6)
}

/// Moves `rect` (without resizing) so it lies inside `bounds` where it fits.
fn keep_inside(rect: Rect, bounds: Rect) -> Rect {
    let max = (bounds.max - rect.size()).max(bounds.min);
    rect.translate(rect.min.clamp(bounds.min, max) - rect.min)
}

/// Size multiplier of the "Map scale" setting. The slider (1.0 to 3.0) uses League `game.cfg`
/// `MinimapScale` units (2.0 = 1.0x), so the size grows steadily with it; values below 1.0
/// can only come from old settings files that stored the multiplier itself.
pub fn minimap_scale_factor(setting: f32) -> f32 {
    let setting = if setting.is_finite() { setting } else { 2.0 };
    if setting >= 1.0 {
        setting / 2.0
    } else {
        setting
    }
    .clamp(0.5, 1.5)
}

/// The "Map scale" setting (1.0 to 3.0) that makes the minimap square `size` points on a HUD
/// `height` points tall: the inverse of [`minimap_square`]'s sizing.
pub fn minimap_scale_for_size(size: f32, height: f32) -> f32 {
    let base = height.max(1.0) * MINIMAP_SIZE_PER_HEIGHT;
    let factor = if size.is_finite() { size / base } else { 1.0 };
    (factor * 2.0).clamp(1.0, 3.0)
}

fn finite_or(value: f32, fallback: f32) -> f32 {
    if value.is_finite() {
        value
    } else {
        fallback
    }
}

/// Points per stored nudge unit: the x/y nudge is kept in 1080p pixels and grows with the game
/// height, like League's HUD, so a calibration survives resolution and Windows scaling changes.
fn nudge_unit(screen: Rect) -> f32 {
    screen.height().max(1.0) / 1080.0
}

/// League's minimap square inside the HUD `screen` (the HUD window covering the game, in points):
/// bottom-right, or bottom-left when flipped. Sized from the screen height, it lines up at any
/// resolution and Windows scaling; map scale and the x/y nudge (1080p pixels) apply, and the
/// result always stays on screen. "Dock size" (`hud_minimap_zoom`) sizes only the objectives
/// dock, so it never pulls the pins off League's minimap.
pub fn minimap_square(screen: Rect, settings: &OverlayPanelSettings) -> Rect {
    let height = screen.height().max(1.0);
    let max_size = (height * 0.5).min(screen.width()).max(1.0);
    let size =
        (height * MINIMAP_SIZE_PER_HEIGHT * minimap_scale_factor(settings.hud_minimap_scale))
            .clamp(1.0, max_size);
    let margin = height * MINIMAP_MARGIN_PER_HEIGHT;
    let left = if settings.hud_minimap_flip {
        screen.left() + margin
    } else {
        screen.right() - margin - size
    };
    let nudge = Vec2::new(
        finite_or(settings.hud_minimap_nudge_x, 0.0),
        finite_or(settings.hud_minimap_nudge_y, 0.0),
    ) * nudge_unit(screen);
    let square = Rect::from_min_size(
        Pos2::new(left, screen.bottom() - margin - size) + nudge,
        Vec2::splat(size),
    );
    keep_inside(square, screen)
}

/// League's minimap with its decorative frame: the map `square` grown by the frame, cut to
/// `screen`. HUD panels keep clear of it.
pub fn league_minimap_frame(screen: Rect, square: Rect) -> Rect {
    square
        .expand(square.width() * MINIMAP_FRAME_PER_SIDE)
        .intersect(screen)
}

/// The first step of the opening clear while the camps have not spawned yet:
/// `(1, first camp, seconds until the camps spawn at 1:30, false)`. `None` from 1:30 on: the
/// route is a plan, and the HUD can't see which camp the jungler is on.
///
/// The last field (whether a step is in progress) is always `false`: the route is a plan of
/// camp order only, without invented clear times. It stays for the public signature.
pub fn jungle_route_status(
    game_time: u64,
    start_buff: &str,
) -> Option<(usize, &'static str, u64, bool)> {
    let first = opening_route(MapTeam::Order, start_buff)[0].0;
    (game_time < CAMP_FIRST_SPAWN_SECS)
        .then(|| (1, first, CAMP_FIRST_SPAWN_SECS - game_time, false))
}

/// Builds a typed minimap guide model for a HUD window covering the game (`screen`, in points)
/// at whole game second `game_time`, returning `None` outside Summoner's Rift or when all
/// minimap pin categories are disabled. Without the Timers drawer's camp timers; the HUD
/// passes those through [`build_minimap_model`].
pub fn build_minimap_guide_model(
    screen: Rect,
    live: &LiveGameState,
    settings: &OverlayPanelSettings,
    game_time: u64,
) -> Option<MinimapGuideModel> {
    build_minimap_model(screen, live, settings, game_time, &HashMap::new())
}

/// [`build_minimap_guide_model`] with the Timers drawer's running camp timers (`manual_timers`:
/// key to the game second the camp respawns), shown at their camp in the player's jungle.
pub(crate) fn build_minimap_model(
    screen: Rect,
    live: &LiveGameState,
    settings: &OverlayPanelSettings,
    game_time: u64,
    manual_timers: &HashMap<String, f64>,
) -> Option<MinimapGuideModel> {
    if !live.is_summoners_rift() {
        return None;
    }
    let timers_on = settings.hud_map_objective_pins;
    let route_on = settings.hud_map_route_pins && settings.hud_jungle_pathing;
    if !timers_on && !route_on {
        return None;
    }

    let square = minimap_square(screen, settings);
    let is_red_side = live.active_player.team.eq_ignore_ascii_case("CHAOS");
    let team = if is_red_side {
        MapTeam::Chaos
    } else {
        MapTeam::Order
    };

    // The route plan is for the opening clear, which ends when the scuttles spawn.
    let route_pins = if route_on && game_time < SCUTTLE_FIRST_SPAWN_SECS {
        opening_route(team, &settings.jungle_start_buff)
            .into_iter()
            .enumerate()
            .map(|(index, (camp_name, (x_pct, y_pct)))| RouteStepPin {
                step: index + 1,
                camp_name,
                x_pct,
                y_pct,
            })
            .collect()
    } else {
        Vec::new()
    };

    let mut timer_pins: Vec<MapTimerPin> = Vec::new();
    if timers_on {
        // One number per spot: the first timer for a spot wins.
        let mut add = |kind, name, remaining_secs: u64, (x_pct, y_pct): (f32, f32)| {
            let taken = timer_pins
                .iter()
                .any(|pin| pin.x_pct == x_pct && pin.y_pct == y_pct);
            if remaining_secs > 0 && !taken {
                timer_pins.push(MapTimerPin {
                    kind,
                    name,
                    remaining_secs,
                    x_pct,
                    y_pct,
                });
            }
        };

        // Pits: nothing on the map while the objective is up (League shows it).
        let timers = live.objective_timers_at(game_time as f64);
        if let Some(south) = timers
            .iter()
            .find(|t| matches!(t.kind, ObjectiveKind::Dragon | ObjectiveKind::ElderDragon))
        {
            add(
                MapTimerKind::Objective(south.kind),
                objective_name(south.kind),
                south.remaining_secs,
                spot::DRAGON_PIT,
            );
        }
        // North pit: Voidgrubs / Rift Herald pre-20m, transitioning cleanly to canonical BARON.
        let north = if game_time < 1185 {
            timers
                .iter()
                .find(|t| matches!(t.kind, ObjectiveKind::RiftHerald | ObjectiveKind::Voidgrubs))
                .or_else(|| timers.iter().find(|t| t.kind == ObjectiveKind::Baron))
        } else {
            timers.iter().find(|t| t.kind == ObjectiveKind::Baron)
        };
        if let Some(north) = north {
            add(
                MapTimerKind::Objective(north.kind),
                objective_name(north.kind),
                north.remaining_secs,
                spot::BARON_PIT,
            );
        }

        for inhib in live.inhibitor_timers_at(game_time as f64) {
            let name = match inhib.lane {
                MapLane::Top => "Top inhibitor",
                MapLane::Mid => "Mid inhibitor",
                MapLane::Bot => "Bot inhibitor",
            };
            add(
                MapTimerKind::Inhibitor(inhib.team, inhib.lane),
                name,
                inhib.remaining_secs,
                inhibitor_spot(inhib.team, inhib.lane),
            );
        }

        // The Timers drawer's camps are the player's own jungle; scuttles say which river.
        if settings.hud_manual_camp_timers {
            let now = game_time as f64;
            let left = |name: &str| {
                manual_timers
                    .get(&camp_timer_key(name))
                    .map_or(0, |end| countdown_secs(*end, now))
            };
            for camp in JungleCamp::ALL {
                add(
                    MapTimerKind::ManualCamp,
                    camp.name(),
                    left(camp.name()),
                    camp.spot(team),
                );
            }
            for (name, spot) in SCUTTLES {
                add(MapTimerKind::ManualCamp, name, left(name), spot);
            }
        }

        // First spawns, except where the route plan has a step: one mark per spot (the
        // toolbar counts down to the first camp).
        let on_route = |(x, y): (f32, f32)| {
            route_pins
                .iter()
                .any(|step: &RouteStepPin| step.x_pct == x && step.y_pct == y)
        };
        let camps_in = CAMP_FIRST_SPAWN_SECS.saturating_sub(game_time);
        for side in [MapTeam::Order, MapTeam::Chaos] {
            for camp in JungleCamp::ALL {
                if !on_route(camp.spot(side)) {
                    add(
                        MapTimerKind::FirstSpawn,
                        camp.name(),
                        camps_in,
                        camp.spot(side),
                    );
                }
            }
        }
        let scuttles_in = SCUTTLE_FIRST_SPAWN_SECS.saturating_sub(game_time);
        for (name, spot) in SCUTTLES {
            if !on_route(spot) {
                add(MapTimerKind::FirstSpawn, name, scuttles_in, spot);
            }
        }
    }

    Some(MinimapGuideModel {
        is_red_side,
        size_px: square.width(),
        left: square.left(),
        bottom: square.bottom(),
        flipped_left: settings.hud_minimap_flip,
        route_pins,
        timer_pins,
    })
}

fn objective_name(kind: ObjectiveKind) -> &'static str {
    match kind {
        ObjectiveKind::Dragon => "Dragon",
        ObjectiveKind::ElderDragon => "Elder Dragon",
        ObjectiveKind::Voidgrubs => "Voidgrubs",
        ObjectiveKind::RiftHerald => "Rift Herald",
        ObjectiveKind::Baron => "Baron",
    }
}

/// Draws Summoner's Rift minimap route and timers inside the overlay context, clipped to
/// League's minimap square on the HUD window `screen` (without the Timers drawer's camp
/// timers; the HUD draws through [`render_minimap_overlay`]).
pub fn render_minimap_guide_pins(
    ctx: &egui::Context,
    screen: Rect,
    live: Option<&LiveGameState>,
    settings: &OverlayPanelSettings,
    game_time: u64,
) {
    render_minimap_overlay(ctx, screen, live, settings, game_time, &HashMap::new());
}

/// Dark outline around the timer numbers, so they read on any part of the map.
const OUTLINE: Color32 = Color32::from_rgba_unmultiplied_const(4, 6, 10, 225);

/// Draws the minimap route and timers; in edit-layout mode, instead, the outline to line the
/// square up with League's minimap (see [`calibrate_minimap`]).
pub(crate) fn render_minimap_overlay(
    ctx: &egui::Context,
    screen: Rect,
    live: Option<&LiveGameState>,
    settings: &OverlayPanelSettings,
    game_time: u64,
    manual_timers: &HashMap<String, f64>,
) {
    let layer = egui::LayerId::new(
        egui::Order::Foreground,
        egui::Id::unique("riftcore-minimap-guide-pins"),
    );
    if settings.hud_edit_layout {
        // Only the guide while lining up, so League's icons show through the rings.
        let square = minimap_square(screen, settings);
        let marks = live.is_none_or(LiveGameState::is_summoners_rift);
        draw_calibration_guide(
            &ctx.layer_painter(layer).with_clip_rect(screen),
            square,
            settings.hud_minimap_flip,
            marks,
        );
        return;
    }
    let Some(live) = live else {
        return;
    };
    let Some(model) = build_minimap_model(screen, live, settings, game_time, manual_timers) else {
        return;
    };
    let painter = ctx.layer_painter(layer).with_clip_rect(model.square());
    let scale = model.pin_scale();

    // Route plan: small numbered dots joined by a thin line, under the timers.
    let points: Vec<Pos2> = model
        .route_pins
        .iter()
        .map(|pin| model.map_point(pin.x_pct, pin.y_pct))
        .collect();
    for pair in points.windows(2) {
        painter.line_segment([pair[0], pair[1]], Stroke::new(1.0, tint(TEXT, 120)));
    }
    let radius = model.route_pin_radius();
    for (pin, center) in model.route_pins.iter().zip(&points) {
        painter.circle_filled(*center, radius, tint(PANEL, 235));
        painter.circle_stroke(*center, radius, Stroke::new(1.0, tint(TEXT, 170)));
        painter.text(
            *center,
            egui::Align2::CENTER_CENTER,
            pin.step.to_string(),
            FontId::proportional((7.5 * scale).max(6.5)),
            TEXT,
        );
    }

    // Timers: plain numbers with a dark outline, right on their spot.
    for pin in &model.timer_pins {
        let color = if pin.kind == MapTimerKind::FirstSpawn {
            TEXT_DIM
        } else {
            TEXT
        };
        let font = FontId::proportional(model.timer_font_size(pin.kind).max(7.0));
        let galley = painter.layout_no_wrap(pin.text(), font, color);
        let rect = model.timer_label_rect(pin, galley.size());
        outlined_text(&painter, rect.min, galley, color, scale);
    }
}

/// Draws `galley` at `pos` with a dark outline about one point wide.
fn outlined_text(
    painter: &egui::Painter,
    pos: Pos2,
    galley: Arc<Galley>,
    color: Color32,
    scale: f32,
) {
    let width = scale.clamp(0.8, 1.4);
    for (dx, dy) in [
        (-1.0, -1.0),
        (0.0, -1.0),
        (1.0, -1.0),
        (-1.0, 0.0),
        (1.0, 0.0),
        (-1.0, 1.0),
        (0.0, 1.0),
        (1.0, 1.0),
    ] {
        painter.galley_with_override_text_color(
            pos + Vec2::new(dx, dy) * width,
            galley.clone(),
            OUTLINE,
        );
    }
    painter.galley(pos, galley, color);
}

/// Map scale and offset that line RiftCore's minimap square up with League's minimap,
/// stored as the `hud_minimap_scale` / `hud_minimap_nudge_x` / `hud_minimap_nudge_y` settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct MinimapCalibration {
    pub scale: f32,
    pub nudge_x: f32,
    pub nudge_y: f32,
}

impl MinimapCalibration {
    pub fn apply(self, settings: &mut OverlayPanelSettings) {
        settings.hud_minimap_scale = self.scale;
        settings.hud_minimap_nudge_x = self.nudge_x;
        settings.hud_minimap_nudge_y = self.nudge_y;
    }
}

/// Side of the square after dragging its resize corner by `delta`. The corner is top-left
/// (top-right when flipped); the opposite bottom corner stays where League anchors its minimap.
pub fn resized_minimap_side(side: f32, delta: Vec2, flipped: bool) -> f32 {
    if flipped {
        side + (delta.x - delta.y) / 2.0
    } else {
        side - (delta.x + delta.y) / 2.0
    }
}

/// The square's resize corner: top-left, or top-right when the minimap is flipped.
fn resize_handle(square: Rect, flipped: bool) -> Rect {
    let corner = if flipped {
        square.right_top()
    } else {
        square.left_top()
    };
    Rect::from_center_size(corner, Vec2::splat(16.0))
}

/// Area the HUD takes the mouse in while the minimap outline can be moved (edit layout).
pub fn minimap_calibration_rect(square: Rect, flipped: bool) -> Rect {
    square.union(resize_handle(square, flipped))
}

/// Top-left corner of a minimap square of `side` points before any nudge: League's default
/// place, bottom-right (bottom-left when flipped), clear of the screen edges by the margin.
fn unpinned_corner(screen: Rect, side: f32, flipped: bool) -> Pos2 {
    let margin = screen.height().max(1.0) * MINIMAP_MARGIN_PER_HEIGHT;
    Pos2::new(
        if flipped {
            screen.left() + margin
        } else {
            screen.right() - margin - side
        },
        screen.bottom() - margin - side,
    )
}

/// Move or resize in progress: the offset and side being set, in points.
#[derive(Clone, Copy, Debug, PartialEq)]
struct CalibrationDrag {
    nudge: Vec2,
    side: f32,
}

/// Edit-layout mode: lets the user drag RiftCore's minimap square onto League's minimap and
/// resize it from its top corner. The square follows the pointer (written to `settings`); the
/// final calibration is returned once, when the drag ends, to be saved.
pub(crate) fn calibrate_minimap(
    ui: &egui::Ui,
    screen: Rect,
    settings: &mut OverlayPanelSettings,
) -> Option<MinimapCalibration> {
    let id = egui::Id::unique("riftcore-minimap-calibration");
    let flipped = settings.hud_minimap_flip;
    let square = minimap_square(screen, settings);
    let body = ui.interact(square, id.with("move"), Sense::drag());
    let handle = ui.interact(
        resize_handle(square, flipped),
        id.with("resize"),
        Sense::drag(),
    );
    if handle.hovered() || handle.dragged() {
        ui.ctx().set_cursor_icon(if flipped {
            egui::CursorIcon::ResizeNeSw
        } else {
            egui::CursorIcon::ResizeNwSe
        });
    } else if body.dragged() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
    } else if body.hovered() {
        ui.ctx().set_cursor_icon(egui::CursorIcon::Grab);
    }

    let started = body.drag_started() || handle.drag_started();
    let mut drag = ui.ctx().data(|d| d.get_temp::<CalibrationDrag>(id));
    let unit = nudge_unit(screen);
    if started || (drag.is_none() && (body.dragged() || handle.dragged())) {
        drag = Some(CalibrationDrag {
            // Start from where the square is shown (it may sit against the screen edge).
            nudge: square.min - unpinned_corner(screen, square.width(), flipped),
            side: square.width(),
        });
    }
    let mut drag = drag?;
    if handle.dragged() {
        drag.side = resized_minimap_side(drag.side, handle.drag_delta(), flipped);
    } else if body.dragged() {
        drag.nudge += body.drag_delta();
    }
    let height = screen.height().max(1.0);
    let base = height * MINIMAP_SIZE_PER_HEIGHT;
    drag.side = drag
        .side
        .clamp(base * 0.5, (base * 1.5).min(height * 0.5).max(base * 0.5));
    // Only offsets that keep the square on screen, so what is saved is what is shown.
    let corner = unpinned_corner(screen, drag.side, flipped);
    let low = screen.min - corner;
    let high = (screen.max - Vec2::splat(drag.side) - corner).max(low);
    drag.nudge = drag.nudge.clamp(low, high).clamp(
        Vec2::splat(-NUDGE_LIMIT * unit),
        Vec2::splat(NUDGE_LIMIT * unit),
    );
    let calibration = MinimapCalibration {
        scale: minimap_scale_for_size(drag.side, height),
        nudge_x: (drag.nudge.x / unit).round(),
        nudge_y: (drag.nudge.y / unit).round(),
    };
    calibration.apply(settings);
    if body.dragged() || handle.dragged() {
        ui.ctx().data_mut(|d| d.insert_temp(id, drag));
        None
    } else {
        // Released (or the HUD lost the pointer): store the result once.
        ui.ctx().data_mut(|d| d.remove::<CalibrationDrag>(id));
        Some(calibration)
    }
}

/// Edit-layout guide: the square RiftCore assumes League's minimap is in, its resize corner,
/// and (on Summoner's Rift) rings where League's pit, camp and inhibitor icons should sit.
fn draw_calibration_guide(painter: &egui::Painter, square: Rect, flipped: bool, marks: bool) {
    let scale = pin_scale(square.width());
    painter.rect_filled(square, 0.0, tint(ACCENT, 14));
    painter.rect_stroke(
        square,
        0.0,
        Stroke::new(1.5, tint(ACCENT, 220)),
        egui::StrokeKind::Middle,
    );
    if marks {
        let point = |(x, y): (f32, f32)| {
            Pos2::new(
                square.left() + square.width() * x / 100.0,
                square.bottom() - square.height() * y / 100.0,
            )
        };
        let spots = [
            spot::BARON_PIT,
            spot::DRAGON_PIT,
            spot::SCUTTLE_TOP,
            spot::SCUTTLE_BOT,
        ]
        .into_iter()
        .chain(spot::ORDER_CAMPS)
        .chain(spot::CHAOS_CAMPS)
        .chain(spot::ORDER_INHIBITORS)
        .chain(spot::CHAOS_INHIBITORS);
        for at in spots {
            painter.circle_stroke(point(at), 5.0 * scale, Stroke::new(1.0, tint(ACCENT, 200)));
        }
    }
    let handle = resize_handle(square, flipped).shrink(4.0);
    painter.rect_filled(handle, 2.0, ACCENT);
    let hint = painter.layout_no_wrap(
        "Drag onto League's minimap · corner resizes".to_string(),
        FontId::proportional(9.5),
        TEXT,
    );
    let pill = Rect::from_center_size(
        Pos2::new(
            square.center().x,
            square.top() + 6.0 + hint.size().y / 2.0 + 3.0,
        ),
        hint.size() + Vec2::new(12.0, 6.0),
    );
    painter.rect_filled(pill, 6.0, tint(PANEL, 230));
    painter.galley(pill.min + Vec2::new(6.0, 3.0), hint, TEXT);
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::live_game::LiveGameState;
    use serde_json::{json, Value};

    fn sr_game(team: &str, events: Value) -> LiveGameState {
        LiveGameState::from_allgamedata(&json!({
            "gameData": { "gameTime": 100.0, "gameMode": "CLASSIC", "mapNumber": 11 },
            "activePlayer": { "summonerName": "P1" },
            "allPlayers": [{ "summonerName": "P1", "team": team, "championName": "Lee Sin" }],
            "events": { "Events": events }
        }))
        .expect("valid SR payload")
    }

    fn sr_live() -> LiveGameState {
        sr_game("CHAOS", json!([]))
    }

    const SCREEN: Rect = Rect {
        min: Pos2::ZERO,
        max: Pos2::new(1919.0, 1079.0),
    };

    fn pin_at(model: &MinimapGuideModel, spot: (f32, f32)) -> Option<&MapTimerPin> {
        model
            .timer_pins
            .iter()
            .find(|pin| (pin.x_pct, pin.y_pct) == spot)
    }

    #[test]
    fn minimap_pins_stay_inside_a_square_that_scales_with_the_game_not_windows_scaling() {
        // Early game: route, first spawns, objectives and a running camp timer all show.
        let live = sr_live();
        let mut manual = HashMap::new();
        manual.insert(camp_timer_key("Scuttle Bot"), 150.0);
        for (w, h) in [(1280, 720), (1920, 1080), (2560, 1440), (3840, 2160)] {
            // The square measured in physical pixels must not depend on Windows scaling.
            let mut physical: Option<Rect> = None;
            for dpi in [96, 120, 144, 192] {
                let ppp = crate::overlay::hud_modes::hud_pixels_per_point(dpi, [w, h]);
                // The Integrated HUD window keeps a 1 px inset inside the game.
                let screen = Rect::from_min_size(
                    Pos2::ZERO,
                    Vec2::new((w - 1) as f32 / ppp, (h - 1) as f32 / ppp),
                );
                for flip in [false, true] {
                    let settings = OverlayPanelSettings {
                        hud_minimap_flip: flip,
                        ..OverlayPanelSettings::default()
                    };
                    let model = build_minimap_model(screen, &live, &settings, 60, &manual)
                        .expect("SR model");
                    let square = model.square();
                    let tag = format!("{w}x{h}@{dpi} flip={flip}");
                    assert!(screen.contains_rect(square), "{tag}");
                    // Bottom-right normally, bottom-left when flipped.
                    assert_eq!(square.center().x < screen.center().x, flip, "{tag}");
                    assert!(
                        square.bottom() > screen.bottom() - 0.03 * screen.height(),
                        "{tag}"
                    );
                    assert_eq!(model.route_pins.len(), 7, "{tag}");
                    assert!(model.timer_pins.len() >= 10, "{tag}");
                    for pin in &model.route_pins {
                        let center = model.map_point(pin.x_pct, pin.y_pct);
                        let dot = Rect::from_center_size(
                            center,
                            Vec2::splat(model.route_pin_radius() * 2.0),
                        );
                        assert!(square.contains_rect(dot), "{tag} route {}", pin.step);
                    }
                    for pin in &model.timer_pins {
                        // About the size of "12:34" at that font size.
                        let font = model.timer_font_size(pin.kind);
                        let label = model.timer_label_rect(pin, Vec2::new(font * 2.6, font * 1.2));
                        assert!(square.contains_rect(label), "{tag} {}", pin.name);
                    }
                    if !flip {
                        let px = Rect::from_min_max(
                            (square.min.to_vec2() * ppp).to_pos2(),
                            (square.max.to_vec2() * ppp).to_pos2(),
                        );
                        match physical {
                            Some(first) => {
                                assert!((px.min - first.min).length() < 1.5, "{tag}");
                                assert!((px.width() - first.width()).abs() < 1.5, "{tag}");
                            }
                            None => physical = Some(px),
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn map_spots_mirror_across_the_map_like_summoners_rift() {
        // The Rift is point-symmetric: each team's camps and inhibitors mirror the other's.
        let mirrored = |a: (f32, f32), b: (f32, f32)| {
            ((a.0 + b.0) - 100.0).abs() < 3.0 && ((a.1 + b.1) - 100.0).abs() < 3.0
        };
        for camp in JungleCamp::ALL {
            let (order, chaos) = (camp.spot(MapTeam::Order), camp.spot(MapTeam::Chaos));
            assert!(mirrored(order, chaos), "{camp:?} {order:?} {chaos:?}");
        }
        for (lane, opposite) in [
            (MapLane::Top, MapLane::Bot),
            (MapLane::Mid, MapLane::Mid),
            (MapLane::Bot, MapLane::Top),
        ] {
            assert!(mirrored(
                inhibitor_spot(MapTeam::Order, lane),
                inhibitor_spot(MapTeam::Chaos, opposite)
            ));
        }
        assert!(mirrored(spot::BARON_PIT, spot::DRAGON_PIT));
        assert!(mirrored(spot::SCUTTLE_TOP, spot::SCUTTLE_BOT));
        // Blue base bottom-left: ORDER's inhibitors sit near (0, 0).
        for lane in [MapLane::Top, MapLane::Mid, MapLane::Bot] {
            let (x, y) = inhibitor_spot(MapTeam::Order, lane);
            assert!(x < 25.0 && y < 25.0, "{lane:?}");
        }
    }

    #[test]
    fn first_spawns_count_down_on_every_camp_then_leave() {
        let live = sr_game("ORDER", json!([]));
        let settings = OverlayPanelSettings {
            hud_map_route_pins: false,
            ..OverlayPanelSettings::default()
        };
        let model = |t: u64| build_minimap_guide_model(SCREEN, &live, &settings, t).unwrap();

        let start = model(15);
        let first: Vec<_> = start
            .timer_pins
            .iter()
            .filter(|pin| pin.kind == MapTimerKind::FirstSpawn)
            .collect();
        // Twelve camps at 1:30, both scuttles at 3:30.
        assert_eq!(first.len(), 14);
        assert_eq!(first.iter().filter(|p| p.remaining_secs == 75).count(), 12);
        assert_eq!(first.iter().filter(|p| p.remaining_secs == 195).count(), 2);
        let red = pin_at(&start, JungleCamp::RedBuff.spot(MapTeam::Chaos)).unwrap();
        assert_eq!(red.text(), "1:15");
        // Dragon and grubs count down on their pits.
        assert_eq!(pin_at(&start, spot::DRAGON_PIT).unwrap().text(), "4:45");
        assert_eq!(pin_at(&start, spot::BARON_PIT).unwrap().text(), "7:45");

        // Camps are up at 1:30, scuttles at 3:30; nothing is left over.
        let camps_up = model(90);
        let left: Vec<_> = camps_up
            .timer_pins
            .iter()
            .filter(|pin| pin.kind == MapTimerKind::FirstSpawn)
            .map(|pin| (pin.name, pin.remaining_secs))
            .collect();
        assert_eq!(left, [("Scuttle Top", 120), ("Scuttle Bot", 120)]);
        assert!(model(210)
            .timer_pins
            .iter()
            .all(|pin| pin.kind != MapTimerKind::FirstSpawn));
        // An objective that is up leaves its pit empty (League shows it): dragon at 5:00.
        assert!(pin_at(&model(300), spot::DRAGON_PIT).is_none());
    }

    #[test]
    fn manual_camp_timers_show_at_their_camp_in_the_players_jungle() {
        let mut manual = HashMap::new();
        manual.insert(camp_timer_key("BLUE BUFF"), 700.0);
        manual.insert(camp_timer_key("SCUTTLE TOP"), 650.0);
        manual.insert(camp_timer_key("KRUGS"), 500.0); // already respawned
        for team in ["ORDER", "CHAOS"] {
            let live = sr_game(team, json!([]));
            let side = if team == "CHAOS" {
                MapTeam::Chaos
            } else {
                MapTeam::Order
            };
            let settings = OverlayPanelSettings::default();
            let model = build_minimap_model(SCREEN, &live, &settings, 600, &manual).unwrap();
            let manual_pins: Vec<_> = model
                .timer_pins
                .iter()
                .filter(|pin| pin.kind == MapTimerKind::ManualCamp)
                .map(|pin| (pin.name, pin.remaining_secs, (pin.x_pct, pin.y_pct)))
                .collect();
            assert_eq!(
                manual_pins,
                [
                    ("Blue Buff", 100, JungleCamp::BlueBuff.spot(side)),
                    ("Scuttle Top", 50, spot::SCUTTLE_TOP),
                ],
                "{team}"
            );
            // Off with the camp timers setting.
            let off = OverlayPanelSettings {
                hud_manual_camp_timers: false,
                ..settings
            };
            let model = build_minimap_model(SCREEN, &live, &off, 600, &manual).unwrap();
            assert!(model
                .timer_pins
                .iter()
                .all(|pin| pin.kind != MapTimerKind::ManualCamp));
        }
        // A running camp timer takes the camp's spot instead of its first-spawn countdown.
        let mut early = HashMap::new();
        early.insert(camp_timer_key("Gromp"), 100.0);
        let live = sr_game("ORDER", json!([]));
        let model =
            build_minimap_model(SCREEN, &live, &OverlayPanelSettings::default(), 40, &early)
                .unwrap();
        let gromp = pin_at(&model, JungleCamp::Gromp.spot(MapTeam::Order)).unwrap();
        assert_eq!(
            (gromp.kind, gromp.remaining_secs),
            (MapTimerKind::ManualCamp, 60)
        );
    }

    #[test]
    fn inhibitor_timers_sit_on_the_fallen_inhibitor() {
        let live = sr_game(
            "ORDER",
            json!([
                { "EventName": "InhibKilled", "EventTime": 1500.0, "InhibKilled": "Barracks_T2_L1" },
                { "EventName": "InhibKilled", "EventTime": 1550.0, "InhibKilled": "Barracks_T1_R1" }
            ]),
        );
        let model =
            build_minimap_guide_model(SCREEN, &live, &OverlayPanelSettings::default(), 1600)
                .unwrap();
        let chaos_top = pin_at(&model, inhibitor_spot(MapTeam::Chaos, MapLane::Top)).unwrap();
        assert_eq!(
            chaos_top.kind,
            MapTimerKind::Inhibitor(MapTeam::Chaos, MapLane::Top)
        );
        assert_eq!(chaos_top.text(), "3:20");
        let order_bot = pin_at(&model, inhibitor_spot(MapTeam::Order, MapLane::Bot)).unwrap();
        assert_eq!(order_bot.text(), "4:10");
        // Back up after 5:00.
        let later =
            build_minimap_guide_model(SCREEN, &live, &OverlayPanelSettings::default(), 1850)
                .unwrap();
        assert!(later
            .timer_pins
            .iter()
            .all(|pin| !matches!(pin.kind, MapTimerKind::Inhibitor(..))));
    }

    #[test]
    fn route_is_an_ordered_plan_for_the_opening_clear_without_times() {
        let live = sr_game("ORDER", json!([]));
        let settings = OverlayPanelSettings::default();
        let model = |t: u64, buff: &str| {
            let settings = OverlayPanelSettings {
                jungle_start_buff: buff.to_string(),
                ..settings.clone()
            };
            build_minimap_guide_model(SCREEN, &live, &settings, t).unwrap()
        };
        let red = model(30, "red");
        let names: Vec<_> = red.route_pins.iter().map(|p| p.camp_name).collect();
        assert_eq!(
            names,
            [
                "Red Buff",
                "Krugs",
                "Raptors",
                "Wolves",
                "Blue Buff",
                "Gromp",
                "Scuttle Crab"
            ]
        );
        // Ends at the scuttle next to the last camp; steps are numbered 1 to 7.
        let last = red.route_pins.last().unwrap();
        assert_eq!((last.x_pct, last.y_pct), spot::SCUTTLE_TOP);
        assert!(red
            .route_pins
            .iter()
            .enumerate()
            .all(|(i, p)| p.step == i + 1));
        let blue = model(30, "blue");
        assert_eq!(blue.route_pins[0].camp_name, "Blue Buff");
        let last = blue.route_pins.last().unwrap();
        assert_eq!((last.x_pct, last.y_pct), spot::SCUTTLE_BOT);
        // One mark per spot: a camp on the route shows its step, not the shared 1:30
        // countdown (the enemy camps keep theirs); a timer the user runs there goes just
        // below the dot instead of covering it.
        let red_buff = JungleCamp::RedBuff.spot(MapTeam::Order);
        assert!(pin_at(&red, red_buff).is_none());
        let enemy_red = pin_at(&red, JungleCamp::RedBuff.spot(MapTeam::Chaos)).unwrap();
        assert_eq!(enemy_red.kind, MapTimerKind::FirstSpawn);
        let mut manual = HashMap::new();
        manual.insert(camp_timer_key("Red Buff"), 100.0);
        let timed = build_minimap_model(SCREEN, &live, &settings, 30, &manual).unwrap();
        let pin = pin_at(&timed, red_buff).unwrap();
        let label = timed.timer_label_rect(pin, Vec2::new(20.0, 10.0));
        let spot = timed.map_point(pin.x_pct, pin.y_pct);
        assert!(label.top() >= spot.y + timed.route_pin_radius() - 0.01);
        // The plan leaves once the opening clear is over (scuttles spawn at 3:30).
        assert!(model(209, "red").route_pins.len() == 7);
        assert!(model(210, "red").route_pins.is_empty());
        // Toolbar: the first camp and the real camp spawn, then nothing.
        assert_eq!(
            jungle_route_status(30, "red"),
            Some((1, "Red Buff", 60, false))
        );
        assert_eq!(
            jungle_route_status(0, "Blue"),
            Some((1, "Blue Buff", 90, false))
        );
        assert_eq!(jungle_route_status(90, "red"), None);
        // Nothing when both map toggles are off, and nothing outside Summoner's Rift.
        let off = OverlayPanelSettings {
            hud_map_objective_pins: false,
            hud_map_route_pins: false,
            ..OverlayPanelSettings::default()
        };
        assert!(build_minimap_guide_model(SCREEN, &live, &off, 30).is_none());
        let mut aram = live.clone();
        aram.game_mode = "ARAM".into();
        aram.map_number = 12;
        assert!(build_minimap_guide_model(SCREEN, &aram, &settings, 30).is_none());
    }

    #[test]
    fn calibration_maps_a_dragged_or_resized_square_back_to_the_settings() {
        for flip in [false, true] {
            let settings = OverlayPanelSettings {
                hud_minimap_flip: flip,
                ..OverlayPanelSettings::default()
            };
            let base = minimap_square(SCREEN, &settings);
            // Resizing from the top corner keeps the bottom corner League anchors to.
            let grow = if flip {
                Vec2::new(12.0, -12.0)
            } else {
                Vec2::new(-12.0, -12.0)
            };
            let side = resized_minimap_side(base.width(), grow, flip);
            assert!((side - base.width() - 12.0).abs() < 0.01, "flip={flip}");
            let mut resized = settings.clone();
            resized.hud_minimap_scale = minimap_scale_for_size(side, SCREEN.height());
            let square = minimap_square(SCREEN, &resized);
            assert!((square.width() - side).abs() < 0.01, "flip={flip}");
            assert!((square.bottom() - base.bottom()).abs() < 0.01);
            if flip {
                assert!((square.left() - base.left()).abs() < 0.01);
            } else {
                assert!((square.right() - base.right()).abs() < 0.01);
            }
            // Moving stores the offset the square moved by.
            let moved = MinimapCalibration {
                scale: settings.hud_minimap_scale,
                nudge_x: -11.0,
                nudge_y: 5.0,
            };
            let mut nudged = settings.clone();
            moved.apply(&mut nudged);
            let square = minimap_square(SCREEN, &nudged);
            // Nudges are 1080p pixels: on this 1079-point canvas, 0.999 points each.
            let unit = SCREEN.height() / 1080.0;
            assert!((square.min - base.min - Vec2::new(-11.0, 5.0) * unit).length() < 0.01);
            assert!(minimap_calibration_rect(square, flip).contains_rect(square));
        }
        // The scale setting stays in the slider's range whatever the size.
        assert_eq!(minimap_scale_for_size(1.0, 1079.0), 1.0);
        assert_eq!(minimap_scale_for_size(5000.0, 1079.0), 3.0);
        assert_eq!(minimap_scale_for_size(f32::NAN, 1079.0), 2.0);
        // League's frame sits around the square and stays on screen.
        let square = minimap_square(SCREEN, &OverlayPanelSettings::default());
        let frame = league_minimap_frame(SCREEN, square);
        assert!(frame.contains_rect(square) && SCREEN.contains_rect(frame));
        assert!(square.top() - frame.top() > 15.0);
    }

    #[test]
    fn calibration_drag_moves_the_square_and_saves_when_released() {
        let ctx = egui::Context::default();
        let mut settings = OverlayPanelSettings {
            hud_edit_layout: true,
            ..OverlayPanelSettings::default()
        };
        let base = minimap_square(SCREEN, &settings);
        let start = base.center();
        let mut saved = Vec::new();
        let steps = [
            vec![egui::Event::PointerMoved(start)],
            vec![egui::Event::PointerButton {
                pos: start,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            }],
            vec![egui::Event::PointerMoved(start + Vec2::new(-20.0, 0.0))],
            vec![egui::Event::PointerMoved(start + Vec2::new(-30.0, -8.0))],
            vec![egui::Event::PointerButton {
                pos: start + Vec2::new(-30.0, -8.0),
                button: egui::PointerButton::Primary,
                pressed: false,
                modifiers: Default::default(),
            }],
            vec![],
        ];
        for events in steps {
            let input = egui::RawInput {
                screen_rect: Some(SCREEN),
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                if let Some(calibration) = calibrate_minimap(ui, SCREEN, &mut settings) {
                    saved.push(calibration);
                }
            })
            .drop_without_applying_deltas();
        }
        assert_eq!(saved.len(), 1, "{saved:?}");
        assert_eq!((saved[0].nudge_x, saved[0].nudge_y), (-30.0, -8.0));
        let moved = minimap_square(SCREEN, &settings);
        let unit = SCREEN.height() / 1080.0;
        assert!((moved.min - base.min - Vec2::new(-30.0, -8.0) * unit).length() < 0.01);
        assert!((moved.width() - base.width()).abs() < 0.01);
    }

    #[test]
    fn minimap_square_honours_scale_and_nudge_and_stays_on_screen() {
        let screen = SCREEN;
        let base = minimap_square(screen, &OverlayPanelSettings::default());
        // Calibrated at 1080p: ~284 pt square, ~22 pt from the bottom-right corner.
        assert!((base.width() - 283.75).abs() < 1.0, "{base:?}");
        assert!(
            (screen.right() - base.right() - 22.0).abs() < 1.0,
            "{base:?}"
        );
        let with = |f: fn(&mut OverlayPanelSettings)| {
            let mut settings = OverlayPanelSettings::default();
            f(&mut settings);
            minimap_square(screen, &settings)
        };
        assert!(with(|s| s.hud_minimap_scale = 3.0).width() > base.width());
        // "Dock size" resizes the dock only; the pins stay on League's minimap.
        assert_eq!(with(|s| s.hud_minimap_zoom = 1.35), base);
        // The map scale slider (1.0 to 3.0) only ever grows the square as it moves right.
        let mut last = 0.0;
        for step in 0..=200 {
            let setting = 1.0 + step as f32 * 0.01;
            let factor = minimap_scale_factor(setting);
            assert!(factor >= last, "{setting}: {factor} < {last}");
            last = factor;
        }
        let nudged = with(|s| {
            s.hud_minimap_nudge_x = -40.0;
            s.hud_minimap_nudge_y = -25.0;
        });
        let unit = screen.height() / 1080.0;
        assert!((nudged.min - base.min - Vec2::new(-40.0, -25.0) * unit).length() < 0.01);
        // Nudges past the edge (or garbage values) never push the square off screen.
        for settings in [
            OverlayPanelSettings {
                hud_minimap_nudge_x: 250.0,
                hud_minimap_nudge_y: 250.0,
                ..OverlayPanelSettings::default()
            },
            OverlayPanelSettings {
                hud_minimap_flip: true,
                hud_minimap_nudge_x: -250.0,
                hud_minimap_scale: f32::NAN,
                hud_minimap_zoom: f32::INFINITY,
                ..OverlayPanelSettings::default()
            },
        ] {
            let square = minimap_square(screen, &settings);
            assert!(screen.contains_rect(square), "{square:?}");
            assert!(square.width() > 100.0, "{square:?}");
        }
    }

    /// Drags with the primary button from `from` to `to` over a few frames; returns what
    /// `calibrate_minimap` asked to save.
    fn drag_minimap(
        ctx: &egui::Context,
        screen: Rect,
        settings: &mut OverlayPanelSettings,
        from: Pos2,
        to: Pos2,
    ) -> Vec<MinimapCalibration> {
        let mut saved = Vec::new();
        let mut frames = vec![
            vec![egui::Event::PointerMoved(from)],
            vec![egui::Event::PointerButton {
                pos: from,
                button: egui::PointerButton::Primary,
                pressed: true,
                modifiers: Default::default(),
            }],
        ];
        for i in 1..=4 {
            frames.push(vec![egui::Event::PointerMoved(
                from + (to - from) * (i as f32 / 4.0),
            )]);
        }
        frames.push(vec![egui::Event::PointerButton {
            pos: to,
            button: egui::PointerButton::Primary,
            pressed: false,
            modifiers: Default::default(),
        }]);
        frames.push(vec![]);
        for events in frames {
            let input = egui::RawInput {
                screen_rect: Some(screen),
                events,
                ..Default::default()
            };
            ctx.run_ui(input, |ui| {
                if let Some(calibration) = calibrate_minimap(ui, screen, settings) {
                    saved.push(calibration);
                }
            })
            .drop_without_applying_deltas();
        }
        saved
    }

    #[test]
    fn outline_follows_the_pointer_after_a_drag_into_the_screen_edge() {
        let ctx = egui::Context::default();
        let mut settings = OverlayPanelSettings {
            hud_edit_layout: true,
            ..OverlayPanelSettings::default()
        };
        let base = minimap_square(SCREEN, &settings);
        // 60 pt right: the square stops at the screen edge, and the saved offset says so.
        drag_minimap(
            &ctx,
            SCREEN,
            &mut settings,
            base.center(),
            base.center() + Vec2::new(60.0, 0.0),
        );
        let first = minimap_square(SCREEN, &settings);
        assert!(SCREEN.contains_rect(first), "{first:?}");
        // 30 pt back: the outline moves the full 30 pt.
        drag_minimap(
            &ctx,
            SCREEN,
            &mut settings,
            first.center(),
            first.center() - Vec2::new(30.0, 0.0),
        );
        let second = minimap_square(SCREEN, &settings);
        assert!(
            (second.min.x - (first.min.x - 30.0)).abs() < 0.75,
            "moved {} for a 30 pt drag",
            second.min.x - first.min.x
        );
    }

    #[test]
    fn calibrated_offset_survives_windows_scaling_and_resolution() {
        // Calibrated at 1920x1080, 100 %: 20 px left, 10 px down.
        let settings = OverlayPanelSettings {
            hud_minimap_nudge_x: -20.0,
            hud_minimap_nudge_y: 10.0,
            ..OverlayPanelSettings::default()
        };
        let zero = OverlayPanelSettings::default();
        // Offset of the square in physical pixels on a w x h game at `ppp`.
        let offset = |w: f32, h: f32, ppp: f32| {
            let screen = Rect::from_min_size(Pos2::ZERO, Vec2::new(w, h) / ppp);
            (minimap_square(screen, &settings).min - minimap_square(screen, &zero).min) * ppp
        };
        let at100 = offset(1920.0, 1080.0, 1.0);
        assert!((at100 - Vec2::new(-20.0, 10.0)).length() < 0.5, "{at100:?}");
        // League's minimap scales with the game height, not with Windows scaling.
        let at150 = offset(1920.0, 1080.0, 1.5);
        assert!((at150 - at100).length() < 0.5, "{at100:?} vs {at150:?}");
        let at1440 = offset(2560.0, 1440.0, 1.0);
        assert!(
            (at1440 - at100 * (1440.0 / 1080.0)).length() < 0.5,
            "{at1440:?}"
        );
    }
}
