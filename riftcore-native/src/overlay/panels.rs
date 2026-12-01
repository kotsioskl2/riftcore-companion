//! Overlay HUD panels rendered inside the isolated overlay `egui::Context` (`zoom_factor = 1.0`).
//!
//! Riot Vanguard & Third-Party Policy Compliance:
//! - NO enemy summoner spell cooldown tracking (`render_enemy_spell_timers`, `SPELLS` tab,
//!   or enemy spell callouts).
//! - NO subjective `"rank"` (`S+`/`S`/`A`) labels on Mayhem/Arena cards.
//! - Active-game live coaching (`LiveBuildAdvice` / `CoachInsight`) is strictly gated behind
//!   `crate::domain::protocol::LIVE_COACH_ENABLED` (`false`).
//!
//! Look: one calm panel style (dark glass, hairline border, rounded corners), small muted
//! captions over white values, and colour only where it means something (see [`palette`]).

use crate::domain::benchmarks::{self, Benchmark, CsDiffHistory};
use crate::domain::builds::{self, BuildProfile};
use crate::domain::champions::{self, Champion, Role};
use crate::domain::items;
use crate::domain::live_game::{self, countdown_secs, CsPace, LiveGameState, ObjectiveTimer};
use crate::domain::mayhem::{self, CardMode, CardTier, MayhemCard};
use crate::domain::protocol::LIVE_COACH_ENABLED;
use crate::domain::scouting::{ScoutCard, TagTone};
use crate::overlay::host::{OverlayPanelSettings, OverlayRenderState, OverlayTimerTab};
use crate::overlay::hud_modes::{
    clamp_logical_panel_pos, default_relic_pos, default_toolbar_pos, league_ability_bar_zone,
    league_chat_zone, HudPresentationMode,
};
use crate::overlay::minimap::{
    calibrate_minimap, camp_timer_key, jungle_route_status, league_minimap_frame, map_clock,
    minimap_calibration_rect, minimap_square, render_minimap_overlay,
};
use eframe::egui::{
    self, style::WidgetVisuals, text::LayoutJob, Align, Color32, CornerRadius, FontId, Frame, Id,
    Layout, Margin, Pos2, Rect, RichText, ScrollArea, Stroke, TextFormat, Vec2,
};
use palette::{
    tint, ACCENT, BAD, BORDER, CONTROL, CONTROL_HOVER, CONTROL_PRESSED, DIVIDER, INSET, LABEL,
    PANEL, RAISED, TEXT, TEXT_DIM, WARN,
};
use std::collections::HashMap;

/// Colours of the in-game HUD, in one place: these panels and the minimap pins.
///
/// Calm neutrals carry the chrome and the text. Colour is kept for meaning: the teal accent
/// for good, ready and active, red for bad, amber for what needs attention.
pub(crate) mod palette {
    use eframe::egui::Color32;

    /// Panel glass; its alpha comes from the HUD opacity setting.
    pub const PANEL: Color32 = Color32::from_rgb(13, 16, 22);
    /// Hairline panel border.
    pub const BORDER: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 24);
    /// Dividers and baselines inside a panel.
    pub const DIVIDER: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 20);
    /// Cards and tiles inside a panel.
    pub const RAISED: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 11);
    /// Text fields.
    pub const INSET: Color32 = Color32::from_rgba_unmultiplied_const(0, 0, 0, 96);
    /// Buttons at rest, hovered and pressed.
    pub const CONTROL: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 16);
    pub const CONTROL_HOVER: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 30);
    pub const CONTROL_PRESSED: Color32 = Color32::from_rgba_unmultiplied_const(255, 255, 255, 44);

    /// Values and names.
    pub const TEXT: Color32 = Color32::from_rgb(234, 238, 243);
    /// Secondary text: the other side of a comparison, list items, button labels.
    pub const TEXT_DIM: Color32 = Color32::from_rgb(172, 182, 196);
    /// Small captions and labels.
    pub const LABEL: Color32 = Color32::from_rgb(136, 148, 166);

    /// The one accent: good, ready and active.
    pub const ACCENT: Color32 = Color32::from_rgb(94, 206, 186);
    /// Behind, bad or down.
    pub const BAD: Color32 = Color32::from_rgb(236, 112, 116);
    /// Needs attention: a fair CS pace, no trinket.
    pub const WARN: Color32 = Color32::from_rgb(226, 186, 112);

    /// `color` at `alpha` (0 to 255).
    pub fn tint(color: Color32, alpha: u8) -> Color32 {
        Color32::from_rgba_unmultiplied(color.r(), color.g(), color.b(), alpha)
    }
}

/// Type scale, in points: captions are small, muted and upper-case; values are larger.
const SIZE_CAPTION: f32 = 9.0;
/// Secondary lines and chips.
const SIZE_SMALL: f32 = 9.5;
/// Body text, list rows and buttons.
const SIZE_BODY: f32 = 10.5;
/// Values in rows (timers, benchmark).
const SIZE_ROW_VALUE: f32 = 11.5;
/// Stat values.
const SIZE_VALUE: f32 = 12.5;
/// Drawer titles and the clock in the compact strips.
const SIZE_TITLE: f32 = 14.0;
/// The game clock.
const SIZE_CLOCK: f32 = 17.0;

/// Corner radius of panels, and of the buttons, cards and chips inside them.
const PANEL_RADIUS: u8 = 10;
const CONTROL_RADIUS: u8 = 6;
const CHIP_RADIUS: u8 = 8;
/// Padding of panels, and of the single-row strips (toolbar, bar, pill).
const PANEL_MARGIN: Margin = Margin::symmetric(12, 10);
const STRIP_MARGIN: Margin = Margin::symmetric(10, 6);

/// Compile-time compliance assertion: enemy spell timers remain removed from overlay UI.
pub const OVERLAY_ENEMY_SPELL_TIMERS_REMOVED: bool = true;

fn format_clock(seconds: u64) -> String {
    format!("{:02}:{:02}", seconds / 60, seconds % 60)
}

/// Panel glass at the HUD opacity setting.
fn panel_fill(opacity: f32) -> Color32 {
    let alpha = (opacity.clamp(0.35, 1.0) * 240.0).round() as u8;
    tint(PANEL, alpha)
}

/// The one HUD panel look: dark glass, a hairline border and rounded corners.
fn panel_frame(opacity: f32) -> Frame {
    Frame::new()
        .fill(panel_fill(opacity))
        .stroke(Stroke::new(1.0, BORDER))
        .corner_radius(CornerRadius::same(PANEL_RADIUS))
        .inner_margin(PANEL_MARGIN)
}

/// Widget look inside HUD panels: quiet buttons without outlines that brighten on hover, the
/// accent for selected ones, hairline dividers and muted hint text.
fn apply_hud_style(style: &mut egui::Style) {
    let widget = |fill: Color32, text: Color32| WidgetVisuals {
        bg_fill: fill,
        weak_bg_fill: fill,
        bg_stroke: Stroke::NONE,
        corner_radius: CornerRadius::same(CONTROL_RADIUS),
        fg_stroke: Stroke::new(1.0, text),
        expansion: 0.0,
    };
    let visuals = &mut style.visuals;
    visuals.widgets.noninteractive = WidgetVisuals {
        bg_stroke: Stroke::new(1.0, DIVIDER),
        ..widget(RAISED, TEXT_DIM)
    };
    visuals.widgets.inactive = widget(CONTROL, TEXT_DIM);
    visuals.widgets.hovered = widget(CONTROL_HOVER, TEXT);
    visuals.widgets.active = widget(CONTROL_PRESSED, TEXT);
    visuals.widgets.open = widget(CONTROL_HOVER, TEXT);
    visuals.selection.bg_fill = tint(ACCENT, 46);
    visuals.selection.stroke = Stroke::new(1.0, ACCENT);
    visuals.extreme_bg_color = INSET;
    visuals.text_edit_bg_color = Some(INSET);
    visuals.weak_text_color = Some(LABEL);
    style.spacing.button_padding = Vec2::new(9.0, 2.0);
}

/// A small upper-case caption: panel titles and stat labels.
fn caption(text: &str) -> RichText {
    RichText::new(text)
        .size(SIZE_CAPTION)
        .color(LABEL)
        .extra_letter_spacing(0.5)
}

/// `text` at `size` points in `color`.
fn styled(text: impl Into<String>, size: f32, color: Color32) -> RichText {
    RichText::new(text).size(size).color(color)
}

/// A stat: its caption over its value (never wrapped, even in a narrow grid cell).
fn stat(ui: &mut egui::Ui, label: &str, value: &str, color: Color32) {
    ui.vertical(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        let extend = egui::TextWrapMode::Extend;
        ui.add(egui::Label::new(caption(label)).wrap_mode(extend));
        ui.add(egui::Label::new(styled(value, SIZE_VALUE, color)).wrap_mode(extend));
    });
}

/// A [`stat`] in a fixed-width column of a [`row`].
fn stat_cell(ui: &mut egui::Ui, width: f32, label: &str, value: &str, color: Color32) {
    let height = ui.spacing().interact_size.y;
    ui.allocate_ui_with_layout(
        Vec2::new(width, height),
        Layout::top_down(Align::Min),
        |ui| {
            ui.set_width(width);
            ui.set_min_height(height);
            ui.spacing_mut().item_spacing.y = 1.0;
            ui.add(egui::Label::new(caption(label)).truncate());
            ui.add(egui::Label::new(styled(value, SIZE_VALUE, color)).truncate());
        },
    );
}

/// An ability rank such as "Q 5": the key muted, the rank in white, at one size.
fn ability_rank(slot: &str, rank: u32) -> LayoutJob {
    let font = FontId::proportional(SIZE_ROW_VALUE);
    let mut job = LayoutJob::default();
    job.append(slot, 0.0, TextFormat::simple(font.clone(), LABEL));
    job.append(&rank.to_string(), 4.0, TextFormat::simple(font, TEXT));
    job
}

/// A value and its small muted unit on one baseline ("118 CS"), or the unit first ("LV 10").
fn value_with_unit(value: &str, color: Color32, unit: &str, unit_first: bool) -> LayoutJob {
    let value_format = TextFormat::simple(FontId::proportional(SIZE_VALUE), color);
    let unit_format = TextFormat {
        extra_letter_spacing: 0.5,
        ..TextFormat::simple(FontId::proportional(SIZE_CAPTION), LABEL)
    };
    let mut job = LayoutJob::default();
    if unit_first {
        job.append(unit, 0.0, unit_format);
        job.append(value, 3.0, value_format);
    } else {
        job.append(value, 0.0, value_format);
        job.append(unit, 3.0, unit_format);
    }
    job
}

/// A HUD button: quiet at rest, brighter on hover, accent-tinted while `active` (an open
/// drawer, the chosen tab or filter).
fn hud_button(ui: &mut egui::Ui, label: &str, active: bool) -> egui::Response {
    ui.add(egui::Button::new(RichText::new(label).size(SIZE_BODY)).selected(active))
}

/// The quiet "×" close button in a panel corner (no frame until hovered).
fn close_button(ui: &mut egui::Ui) -> egui::Response {
    ui.add(
        egui::Button::new(RichText::new("×").size(SIZE_TITLE))
            .frame_when_inactive(false)
            .min_size(Vec2::splat(20.0)),
    )
}

/// Drawer title row: a caption, an optional status and the close button on the right.
/// Returns whether close was clicked.
fn drawer_header(ui: &mut egui::Ui, title: &str, status: Option<&str>) -> bool {
    ui.horizontal(|ui| {
        ui.label(caption(title));
        if let Some(status) = status {
            ui.label(styled(status, SIZE_SMALL, TEXT_DIM));
        }
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            close_button(ui).clicked()
        })
        .inner
    })
    .inner
}

/// A tinted pill for a state worth noticing; `color` carries the meaning. It is laid out as
/// one piece, so `horizontal_wrapped` moves it to the next line whole.
fn chip(ui: &mut egui::Ui, text: &str, color: Color32) {
    let galley =
        ui.painter()
            .layout_no_wrap(text.to_owned(), FontId::proportional(SIZE_SMALL), color);
    let (rect, _) =
        ui.allocate_exact_size(galley.size() + Vec2::new(14.0, 5.0), egui::Sense::hover());
    if ui.is_rect_visible(rect) {
        let painter = ui.painter();
        painter.rect_filled(rect, CornerRadius::same(CHIP_RADIUS), tint(color, 34));
        painter.galley(rect.center() - galley.size() / 2.0, galley, color);
    }
}

/// A row `height` points high, its items `gap` apart; [`cell`]s and buttons in it line up.
///
/// Tables use these rows of fixed-width cells rather than `egui::Grid`: a grid only learns
/// its column widths a layout pass late, which would move panels that are placed by their
/// own size (the first frame must already be final).
fn row<R>(
    ui: &mut egui::Ui,
    height: f32,
    gap: f32,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> R {
    ui.scope(|ui| {
        ui.spacing_mut().interact_size.y = height;
        ui.spacing_mut().item_spacing.x = gap;
        ui.horizontal(|ui| {
            // The same height in egui's sizing pass as in the real one.
            ui.set_min_height(height);
            add_contents(ui)
        })
        .inner
    })
    .inner
}

/// A table cell `width` points wide in a [`row`], its text cut short with "…" when it does
/// not fit.
fn cell(ui: &mut egui::Ui, width: f32, text: impl Into<egui::WidgetText>) {
    let height = ui.spacing().interact_size.y;
    ui.allocate_ui_with_layout(
        Vec2::new(width, height),
        Layout::left_to_right(Align::Center),
        |ui| {
            ui.set_width(width);
            ui.set_min_height(height);
            ui.add(egui::Label::new(text).truncate());
        },
    );
}

/// Objective timers as aligned rows: the objective, then its countdown as on the minimap
/// ("5:21"), or "Up" in the accent while it is alive. `scale` follows the objectives-dock size
/// setting.
fn objective_rows(ui: &mut egui::Ui, timers: &[ObjectiveTimer], scale: f32) {
    let label_size = (SIZE_BODY * scale).clamp(9.5, 14.0);
    let value_size = (SIZE_ROW_VALUE * scale).clamp(10.0, 15.5);
    let height = (value_size * 1.3).round();
    ui.scope(|ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        for timer in timers {
            let ready = timer.ready || timer.remaining_secs == 0;
            row(ui, height, 10.0, |ui| {
                // Wide enough for the longest objective name (HERALD, DRAGON).
                cell(
                    ui,
                    label_size * 5.0,
                    styled(&timer.label, label_size, TEXT_DIM),
                );
                let value = if ready {
                    "Up".to_string()
                } else {
                    map_clock(timer.remaining_secs)
                };
                ui.label(styled(value, value_size, if ready { ACCENT } else { TEXT }));
            });
        }
    });
}

/// League's short lane name for a Live Client position (`None` without one, as in ARAM).
fn short_role(position: &str) -> Option<&'static str> {
    match position {
        "TOP" => Some("TOP"),
        "JUNGLE" => Some("JGL"),
        "MIDDLE" | "MID" => Some("MID"),
        "BOTTOM" | "BOT" => Some("BOT"),
        "UTILITY" | "SUPPORT" => Some("SUP"),
        _ => None,
    }
}

/// Smart-input state: lit while the HUD takes the mouse, dim while clicks go to the game.
fn input_status_dot(ui: &mut egui::Ui, taking_input: bool) {
    let (rect, response) = ui.allocate_exact_size(Vec2::new(14.0, 20.0), egui::Sense::hover());
    let color = if taking_input {
        ACCENT
    } else {
        tint(LABEL, 110)
    };
    ui.painter().circle_filled(rect.center(), 3.0, color);
    response.on_hover_text(
        "Smart input: the HUD takes the mouse while the pointer is over it.\n\
         Alt + ~ shows or hides the HUD, Alt + Shift + ~ switches input.",
    );
}

/// Saves a panel position after an edit-layout drag (same flow as the other movable panels).
fn remember_drag(
    positions: &mut HashMap<String, [f32; 2]>,
    updates: &mut Vec<(String, [f32; 2])>,
    key: &str,
    response: &egui::Response,
) {
    if response.drag_stopped() {
        let pos = [response.rect.min.x, response.rect.min.y];
        positions.insert(key.to_string(), pos);
        updates.push((key.to_string(), pos));
    }
}

/// Player panel default: top-right, under League's own top-right stats.
fn player_default_pos(area: Rect) -> Pos2 {
    Pos2::new((area.right() - 220.0).max(20.0), area.top() + 98.0)
}

/// Rects overlap by more than a hairline.
fn overlap(a: Rect, b: Rect) -> bool {
    a.shrink(0.5).intersects(b.shrink(0.5))
}

/// Gap kept between RiftCore panels, and between them and League's HUD, in points.
const PANEL_GAP: f32 = 6.0;

/// A HUD panel area. No fade-in: the HUD only repaints when something changed, so a fading
/// panel could stay half-transparent until the next game-clock second.
fn overlay_area(id: Id) -> egui::Area {
    egui::Area::new(id).fade_in(false)
}

/// Size the panel `id` had when last laid out (`nominal` before its first layout).
fn measured_size(ctx: &egui::Context, id: Id, nominal: Vec2) -> Vec2 {
    ctx.memory(|mem| mem.area_rect(id))
        .map_or(nominal, |rect| rect.size())
}

/// A saved (dragged) panel position, clamped on screen with the panel's real size so it
/// survives resolution changes; `default` when the panel was never moved.
fn saved_or(
    positions: &HashMap<String, [f32; 2]>,
    key: &str,
    area: Rect,
    size: Vec2,
    default: Pos2,
) -> Pos2 {
    positions
        .get(key)
        .map_or(default, |pos| clamp_logical_panel_pos(*pos, area, size))
}

/// Shows panel `id` in the HUD style; when it had not been laid out yet (egui's invisible
/// sizing pass) or its size changed, asks egui to lay the frame out once more, so the frame
/// that reaches the screen shows every panel at its final size and place.
fn show_settled<R>(
    ctx: &egui::Context,
    id: Id,
    area: egui::Area,
    add_contents: impl FnOnce(&mut egui::Ui) -> R,
) -> egui::InnerResponse<R> {
    let before = ctx.memory(|mem| mem.area_rect(id));
    let shown = area.show(ctx, |ui| {
        apply_hud_style(ui.style_mut());
        add_contents(ui)
    });
    let settled =
        before.is_some_and(|rect| (rect.size() - shown.response.rect.size()).length() < 0.5);
    if !settled {
        ctx.request_discard("RiftCore HUD panel laid out");
    }
    shown
}

/// Whole seconds left on manual timer `key` at game second `now` (0 when not running).
fn timer_left(timers: &HashMap<String, f64>, key: &str, now: f64) -> u64 {
    timers.get(key).map_or(0, |end| countdown_secs(*end, now))
}

/// Sort key for timer lists: running timers first, soonest first; idle entries keep their
/// order (use with a stable sort).
fn soonest_first(remaining: u64) -> (bool, u64) {
    (remaining == 0, remaining)
}

/// Resolves whether the active player is missing a slot-6 vision trinket in their live items.
pub fn missing_trinket_reminder(live: Option<&LiveGameState>) -> bool {
    let Some(live) = live else {
        return false;
    };
    let has_trinket =
        live.active_player.items.iter().any(|item| {
            item.item_id > 0 && (item.slot == 6 || items::has_trinket_tag(item.item_id))
        });
    !has_trinket
}

/// Resolves the personal champion build recommendation for the active player (`activePlayer -> allPlayers[]`).
pub fn resolve_personal_build(live: &LiveGameState) -> Option<(&'static Champion, BuildProfile)> {
    let mut query = live.active_player.champion_name.as_str();
    if query.is_empty() {
        if let Some(idx) = live.active_player.all_players_index {
            if let Some(player) = live.all_players.get(idx) {
                query = if !player.champion_name.is_empty() {
                    player.champion_name.as_str()
                } else {
                    player.raw_champion_name.as_str()
                };
            }
        }
    }
    let champ = champions::champion_by_name_or_key(query)?;
    let requested_role = Role::from_str_lossy(&live.active_player.position);
    let profile = builds::recommend(&champ.key, &champ.name, &champ.roles, requested_role);
    Some((champ, profile))
}

/// Derived live HUD extras (level, next skill/item, KP, team score, CS pace, vision).
#[derive(Default)]
struct HudExtras {
    level: u32,
    next_skill: Option<&'static str>,
    pace: Color32,
    cs10: Option<u32>,
    kp: String,
    score: Option<(u32, u32)>,
    next_item: Option<(String, Option<u32>, bool)>,
    vision: u32,
    /// Next skill points as `(level, ability)` from the recommended order.
    skill_plan: Vec<(u32, &'static str)>,
}

fn hud_extras(
    live: Option<&LiveGameState>,
    cs10: Option<u32>,
    cspm: f64,
    build: bool,
) -> HudExtras {
    let mut x = HudExtras {
        level: 1,
        pace: TEXT,
        cs10,
        kp: "KP —".into(),
        ..Default::default()
    };
    let Some(live) = live else { return x };
    let p = &live.active_player;
    x.level = p.level.max(1);
    x.pace = match live_game::cs_pace(cspm, live.game_time_secs) {
        CsPace::Good => ACCENT,
        CsPace::Fair => WARN,
        CsPace::Low => BAD,
        CsPace::Neutral => TEXT,
    };
    x.vision = p.scores.ward_score.max(0.0).round() as u32;
    if !p.team.is_empty() {
        let (ally, enemy) = live_game::team_kill_score(&live.all_players, &p.team);
        x.score = Some((ally, enemy));
        if let Some(pct) = live_game::kill_participation_pct(p.scores.kills, p.scores.assists, ally)
        {
            x.kp = format!("KP {pct}%");
        }
    }
    if let Some((_, b)) = build.then(|| resolve_personal_build(live)).flatten() {
        let a = &p.abilities;
        let ranks = [
            a.q.ability_level,
            a.w.ability_level,
            a.e.ability_level,
            a.r.ability_level,
        ];
        x.next_skill = live_game::next_skill_up(x.level, ranks, &b.skill_order);
        x.skill_plan = live_game::upcoming_skill_ups(ranks, &b.skill_order, 5);
        let owned: Vec<u32> = p.items.iter().map(|i| i.item_id).collect();
        x.next_item = live_game::next_build_item(&b.core_items, &owned).map(|id| {
            let cost = items::item_total_cost(id).filter(|c| *c > 0);
            let buy = cost.is_some_and(|c| p.current_gold >= c as f64);
            (items::item_name(id), cost, buy)
        });
    }
    x
}

/// Kill participation without its "KP " prefix ("75%", or "—" when unknown).
fn kp_value(x: &HudExtras) -> &str {
    x.kp.trim_start_matches("KP ")
}

/// Whether [`next_chips`] has anything to show.
fn has_next_steps(x: &HudExtras, skill: bool, item: bool) -> bool {
    (skill && x.next_skill.is_some()) || (item && x.next_item.is_some())
}

/// What to do next: a skill point to spend now and the next build item with its cost
/// (gated by the skill-order and item-goal toggles).
fn next_chips(ui: &mut egui::Ui, x: &HudExtras, skill: bool, item: bool) {
    if let Some(s) = x.next_skill.filter(|_| skill) {
        chip(ui, &format!("Level up {s}"), ACCENT);
    }
    if let Some((name, cost, buy)) = x.next_item.as_ref().filter(|_| item) {
        ui.label(caption("NEXT ITEM"));
        ui.label(styled(name.as_str(), SIZE_SMALL, TEXT));
        if let Some(c) = cost {
            ui.label(styled(format!("{c}g"), SIZE_SMALL, TEXT_DIM));
        }
        if *buy {
            chip(ui, "Can buy", ACCENT);
        }
    }
}

/// Filters Mayhem & Arena augment cards cleanly without subjective rank strings.
pub fn filter_mayhem_cards(
    mode_filter: &str,
    tier_filter: &str,
    query: &str,
) -> Vec<&'static MayhemCard> {
    let mode = match mode_filter.trim().to_ascii_lowercase().as_str() {
        "aram" => Some(CardMode::Aram),
        "arena" => Some(CardMode::Arena),
        _ => None,
    };
    let tier = if tier_filter.eq_ignore_ascii_case("ALL") {
        None
    } else {
        CardTier::from_str_lossy(tier_filter)
    };
    mayhem::filter_cards(mode, tier, query)
}

/// Main entry point rendering the HUD inside an isolated overlay `egui::Context` (`zoom_factor = 1.0`).
pub fn render_overlay_ui(
    ui: &mut egui::Ui,
    state: &mut OverlayRenderState,
    interactive_rects_out: &mut Vec<Rect>,
) {
    interactive_rects_out.clear();
    let ctx = ui.ctx().clone();

    egui::CentralPanel::default()
        .frame(
            Frame::new()
                .fill(Color32::TRANSPARENT)
                .inner_margin(Margin::same(14)),
        )
        .show(ui, |ui| {
            let area = ui.available_rect_before_wrap();
            if let Some(g) = state.live_game.as_ref() {
                if g.game_time_secs < 600.0 {
                    state.cs_at_10 = None;
                } else if g.game_time_secs < 630.0 && state.cs_at_10.is_none() {
                    state.cs_at_10 = Some(g.active_player.scores.creep_score);
                }
                if let Some(diff) = benchmarks::lane_cs_diff(g) {
                    state.cs_diff_history.record(state.clock_secs, diff);
                }
            }
            // Smoothed game clock (whole seconds); every countdown below is derived from it.
            let clock = state.clock_secs;
            let now_secs = clock as f64;
            state.manual_timers.retain(|_, end| *end > now_secs);
            // Augment cards exist only in ARAM Mayhem and Arena; anywhere else they stay closed.
            let cards_ok = cards_available(state);
            if !cards_ok {
                state.show_mayhem_cards = false;
            }
            let live_ref = state.live_game.as_ref();
            let scores = live_ref.map(|g| &g.active_player.scores);
            let (kills, deaths, assists, creep_score) = scores
                .map(|s| (s.kills, s.deaths, s.assists, s.creep_score))
                .unwrap_or((0, 0, 0, 0));
            let kda = format!("{kills} / {deaths} / {assists}");
            let cs_per_minute = creep_score as f64 / (clock as f64 / 60.0).max(1.0);
            let current_gold = live_ref
                .map(|g| g.active_player.current_gold.max(0.0) as u64)
                .unwrap_or(0);
            let set = &state.settings;
            let x = hud_extras(
                live_ref,
                state.cs_at_10,
                cs_per_minute,
                set.hud_skill_order || set.hud_item_goal,
            );
            let (skill_on, item_on) = (set.hud_skill_order, set.hud_item_goal);
            let opacity = set.opacity;

            // Every HUD style covers the whole game: the style only picks the main stats panel
            // (scoreboard and player panel, top bar, minimap pill or tactical card). The other
            // overlays (minimap pins, objectives, ally and relic timers, benchmark, toolbar and
            // drawers) show in every style. League's HUD (ability bar, minimap, chat) scales with
            // the game size; RiftCore's panels keep clear of it and of each other.
            let screen = ctx.content_rect();
            let edit = state.settings.hud_edit_layout;
            // Edit layout: the minimap outline can be dragged and resized onto League's
            // minimap; the result is saved as the map scale and offset settings.
            if edit {
                if let Some(calibration) = calibrate_minimap(ui, screen, &mut state.settings) {
                    state.pending_actions.minimap_calibration = Some(calibration);
                }
            }
            let minimap = minimap_square(screen, &state.settings);
            let minimap_frame = league_minimap_frame(screen, minimap);
            let ability_bar = league_ability_bar_zone(screen);
            render_minimap_overlay(
                &ctx,
                screen,
                live_ref,
                &state.settings,
                clock,
                &state.manual_timers,
            );
            if edit {
                interactive_rects_out.push(minimap_calibration_rect(
                    minimap,
                    state.settings.hud_minimap_flip,
                ));
            }
            let mode = state.settings.hud_mode;

            // The main panel at the top centre (the toolbar goes under it) or top right (the
            // benchmark can go under it), when it is at its default place.
            let mut top_centre: Option<Rect> = None;
            let mut top_right: Option<Rect> = None;
            match mode {
                HudPresentationMode::Bar => {
                    let id = Id::unique("riftcore-hud-bar");
                    let size = measured_size(&ctx, id, Vec2::new(560.0, 40.0));
                    let moved = state.settings.hud_positions.contains_key("bar");
                    let pos = saved_or(
                        &state.settings.hud_positions,
                        "bar",
                        area,
                        size,
                        Pos2::new(area.center().x - size.x / 2.0, area.top()),
                    );
                    let resp = show_settled(
                        &ctx,
                        id,
                        overlay_area(id).current_pos(pos).movable(edit),
                        |ui| {
                            panel_frame(opacity)
                                .inner_margin(STRIP_MARGIN)
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.label(styled(format_clock(clock), SIZE_TITLE, TEXT));
                                        ui.separator();
                                        ui.spacing_mut().item_spacing.x = 12.0;
                                        let level = x.level.to_string();
                                        ui.label(value_with_unit(&level, TEXT, "LV", true));
                                        ui.label(styled(&kda, SIZE_VALUE, TEXT));
                                        let cs = creep_score.to_string();
                                        ui.label(value_with_unit(&cs, TEXT, "CS", false));
                                        if state.settings.hud_cs_benchmark {
                                            let pace = format!("{cs_per_minute:.1}");
                                            ui.label(value_with_unit(&pace, x.pace, "/M", false));
                                        }
                                        if state.settings.hud_gold_lead {
                                            let gold = current_gold.to_string();
                                            ui.label(value_with_unit(&gold, TEXT, "G", false));
                                        }
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        next_chips(ui, &x, skill_on, false);
                                        if cards_ok
                                            && hud_button(ui, "Cards", state.show_mayhem_cards)
                                                .clicked()
                                        {
                                            state.show_mayhem_cards = !state.show_mayhem_cards;
                                        }
                                        if close_button(ui).clicked() {
                                            state.pending_actions.request_close_overlay = true;
                                        }
                                    });
                                })
                        },
                    );
                    remember_drag(
                        &mut state.settings.hud_positions,
                        &mut state.pending_actions.updated_positions,
                        "bar",
                        &resp.response,
                    );
                    interactive_rects_out.push(resp.response.rect);
                    if !moved {
                        top_centre = Some(resp.response.rect);
                    }
                }
                HudPresentationMode::Pill => {
                    let id = Id::unique("riftcore-hud-pill");
                    let size = measured_size(&ctx, id, Vec2::new(400.0, 40.0));
                    let moved = state.settings.hud_positions.contains_key("pill");
                    let pos = saved_or(
                        &state.settings.hud_positions,
                        "pill",
                        area,
                        size,
                        Pos2::new(area.right() - size.x, area.top() + 44.0),
                    );
                    let resp = show_settled(
                        &ctx,
                        id,
                        overlay_area(id).current_pos(pos).movable(edit),
                        |ui| {
                            panel_frame(opacity)
                                .inner_margin(STRIP_MARGIN)
                                .corner_radius(CornerRadius::same(PILL_RADIUS))
                                .show(ui, |ui| {
                                    ui.horizontal(|ui| {
                                        ui.add_space(2.0);
                                        ui.label(styled(format_clock(clock), SIZE_TITLE, TEXT));
                                        ui.separator();
                                        ui.spacing_mut().item_spacing.x = 8.0;
                                        let level = x.level.to_string();
                                        ui.label(value_with_unit(&level, TEXT, "LV", true));
                                        ui.label(styled(&kda, SIZE_VALUE, TEXT));
                                        let cs = creep_score.to_string();
                                        ui.label(value_with_unit(&cs, TEXT, "CS", false));
                                        if state.settings.hud_cs_benchmark {
                                            let pace = format!("{cs_per_minute:.1}");
                                            ui.label(value_with_unit(&pace, x.pace, "/M", false));
                                        }
                                        ui.spacing_mut().item_spacing.x = 6.0;
                                        next_chips(ui, &x, skill_on, false);
                                        if cards_ok
                                            && hud_button(ui, "Cards", state.show_mayhem_cards)
                                                .clicked()
                                        {
                                            state.show_mayhem_cards = !state.show_mayhem_cards;
                                        }
                                        if close_button(ui).clicked() {
                                            state.pending_actions.request_close_overlay = true;
                                        }
                                    });
                                })
                        },
                    );
                    remember_drag(
                        &mut state.settings.hud_positions,
                        &mut state.pending_actions.updated_positions,
                        "pill",
                        &resp.response,
                    );
                    interactive_rects_out.push(resp.response.rect);
                    if !moved {
                        top_right = Some(resp.response.rect);
                    }
                }
                HudPresentationMode::Card => {
                    let id = Id::unique("riftcore-hud-card");
                    let size = measured_size(&ctx, id, Vec2::new(330.0, 300.0));
                    let moved = state.settings.hud_positions.contains_key("card");
                    let pos = saved_or(
                        &state.settings.hud_positions,
                        "card",
                        area,
                        size,
                        Pos2::new(area.right() - size.x, area.top() + 44.0),
                    );
                    let resp = show_settled(
                        &ctx,
                        id,
                        overlay_area(id).current_pos(pos).movable(edit),
                        |ui| {
                            panel_frame(opacity).show(ui, |ui| {
                                ui.set_width(CARD_PANEL_WIDTH);
                                ui.horizontal(|ui| {
                                    ui.label(styled(format_clock(clock), SIZE_CLOCK, TEXT));
                                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                        if close_button(ui).clicked() {
                                            state.pending_actions.request_close_overlay = true;
                                        }
                                    });
                                });
                                // Two rows of stats in the card's fixed columns.
                                let mut first = vec![
                                    ("K / D / A", kda.clone(), TEXT),
                                    ("CS", creep_score.to_string(), TEXT),
                                    ("CS / MIN", format!("{cs_per_minute:.1}"), x.pace),
                                ];
                                if let Some(cs10) = x.cs10 {
                                    first.push(("CS @ 10", cs10.to_string(), TEXT));
                                }
                                let mut second = vec![("LEVEL", x.level.to_string(), TEXT)];
                                if state.settings.hud_gold_lead {
                                    let team =
                                        x.score.map_or("—".into(), |(a, e)| format!("{a} – {e}"));
                                    second.extend([
                                        ("KP", kp_value(&x).to_string(), TEXT),
                                        ("TEAM", team, TEXT),
                                        ("GOLD", current_gold.to_string(), TEXT),
                                    ]);
                                }
                                if state.settings.hud_trinket_reminder {
                                    second.push(("VISION", x.vision.to_string(), TEXT));
                                }
                                for stats in [first, second] {
                                    debug_assert!(stats.len() <= CARD_COLUMNS.len());
                                    ui.add_space(4.0);
                                    row(ui, 28.0, 0.0, |ui| {
                                        for ((label, value, color), width) in
                                            stats.iter().zip(CARD_COLUMNS)
                                        {
                                            stat_cell(ui, width, label, value, *color);
                                        }
                                    });
                                }
                                if has_next_steps(&x, skill_on, item_on) {
                                    ui.add_space(4.0);
                                    ui.horizontal_wrapped(|ui| {
                                        next_chips(ui, &x, skill_on, item_on)
                                    });
                                }
                                if skill_on && !x.skill_plan.is_empty() {
                                    ui.add_space(2.0);
                                    render_skill_plan(ui, &x.skill_plan, x.level);
                                }
                                if state.settings.hud_objective_timers {
                                    if let Some(live) = live_ref {
                                        let timers = live.objective_timers_at(now_secs);
                                        if !timers.is_empty() {
                                            ui.add_space(4.0);
                                            ui.separator();
                                            objective_rows(ui, &timers, 1.0);
                                        }
                                    }
                                }
                                if cards_ok {
                                    ui.add_space(4.0);
                                    if hud_button(ui, "Augment cards", state.show_mayhem_cards)
                                        .clicked()
                                    {
                                        state.show_mayhem_cards = !state.show_mayhem_cards;
                                    }
                                }
                            })
                        },
                    );
                    remember_drag(
                        &mut state.settings.hud_positions,
                        &mut state.pending_actions.updated_positions,
                        "card",
                        &resp.response,
                    );
                    interactive_rects_out.push(resp.response.rect);
                    if !moved {
                        top_right = Some(resp.response.rect);
                    }
                }
                HudPresentationMode::Integrated => {
                    let top_id = Id::unique("riftcore-hud-top");
                    let top_size = measured_size(&ctx, top_id, Vec2::new(560.0, 70.0));
                    let top_moved = state.settings.hud_positions.contains_key("scoreboard");
                    let top_pos = saved_or(
                        &state.settings.hud_positions,
                        "scoreboard",
                        area,
                        top_size,
                        Pos2::new(area.center().x - top_size.x / 2.0, area.top() + 20.0),
                    );
                    let item_board = state
                        .settings
                        .hud_item_value_diff
                        .then(|| live_ref.and_then(benchmarks::item_value_board))
                        .flatten();
                    let top_resp = show_settled(
                        &ctx,
                        top_id,
                        overlay_area(top_id).current_pos(top_pos).movable(edit),
                        |ui| {
                            panel_frame(opacity).show(ui, |ui| {
                                ui.horizontal(|ui| {
                                    ui.label(styled(format_clock(clock), SIZE_CLOCK, TEXT));
                                    ui.add_space(2.0);
                                    ui.separator();
                                    ui.add_space(2.0);
                                    ui.spacing_mut().item_spacing.x = 14.0;
                                    stat(ui, "LEVEL", &x.level.to_string(), TEXT);
                                    stat(ui, "K / D / A", &kda, TEXT);
                                    if state.settings.hud_gold_lead {
                                        stat(ui, "KP", kp_value(&x), TEXT);
                                        if let Some((a, e)) = x.score {
                                            stat(ui, "TEAM", &format!("{a} – {e}"), TEXT);
                                        }
                                    }
                                    stat(ui, "CS", &creep_score.to_string(), TEXT);
                                    if state.settings.hud_cs_benchmark {
                                        let pace = format!("{cs_per_minute:.1}");
                                        stat(ui, "CS / MIN", &pace, x.pace);
                                        if let Some(cs10) = x.cs10 {
                                            stat(ui, "CS @ 10", &cs10.to_string(), TEXT);
                                        }
                                    }
                                    if state.settings.hud_gold_lead {
                                        stat(ui, "GOLD", &current_gold.to_string(), TEXT);
                                    }
                                    if state.settings.hud_trinket_reminder {
                                        stat(ui, "VISION", &x.vision.to_string(), TEXT);
                                    }
                                    if let Some(board) = &item_board {
                                        let diff = board.team_diff();
                                        let text = benchmarks::format_gold_diff(diff);
                                        stat(ui, "ITEMS", &text, diff_color(diff));
                                    }
                                });
                                if has_next_steps(&x, skill_on, item_on) {
                                    ui.add_space(4.0);
                                    ui.horizontal(|ui| next_chips(ui, &x, skill_on, item_on));
                                }
                            });
                        },
                    );
                    remember_drag(
                        &mut state.settings.hud_positions,
                        &mut state.pending_actions.updated_positions,
                        "scoreboard",
                        &top_resp.response,
                    );
                    if edit {
                        interactive_rects_out.push(top_resp.response.rect);
                    }
                    if !top_moved {
                        top_centre = Some(top_resp.response.rect);
                    }
                }
            }
            // Panels at their default places in the left and right columns; drawers open
            // between them.
            let mut left_column: Vec<Rect> = Vec::new();
            let mut right_column: Vec<Rect> = Vec::new();

            // Objectives dock: right above League's minimap frame (the square already includes
            // the nudge), aligned with the map's outer edge. Summoner's Rift only: other maps
            // have no timers.
            let mut dock_rect = None;
            if mode != HudPresentationMode::Card
                && live_ref.is_none_or(LiveGameState::is_summoners_rift)
            {
                let dock_id = Id::unique("riftcore-hud-objectives");
                let dock_size = measured_size(&ctx, dock_id, Vec2::new(172.0, 80.0));
                let dock_default = Pos2::new(
                    if state.settings.hud_minimap_flip {
                        minimap.left()
                    } else {
                        minimap.right() - dock_size.x
                    },
                    minimap_frame.top() - PANEL_GAP - dock_size.y,
                );
                let dock_pos = saved_or(
                    &state.settings.hud_positions,
                    "objectives",
                    area,
                    dock_size,
                    dock_default,
                );
                let dock_resp = show_settled(
                    &ctx,
                    dock_id,
                    overlay_area(dock_id).current_pos(dock_pos).movable(edit),
                    |ui| {
                        render_objectives_dock(ui, live_ref, &state.settings, now_secs);
                    },
                );
                remember_drag(
                    &mut state.settings.hud_positions,
                    &mut state.pending_actions.updated_positions,
                    "objectives",
                    &dock_resp.response,
                );
                dock_rect = Some(dock_resp.response.rect);
                if !state.settings.hud_positions.contains_key("objectives") {
                    // Above the minimap: the right column, or the left one when it is flipped.
                    if state.settings.hud_minimap_flip {
                        left_column.push(dock_resp.response.rect);
                    } else {
                        right_column.push(dock_resp.response.rect);
                    }
                }
                if edit {
                    interactive_rects_out.push(dock_resp.response.rect);
                }
            }

            // Ally ult reference: top-left, under nothing League draws there.
            let mut ally_bottom = None;
            if state.settings.hud_ally_ult_timers {
                if let Some(live) = live_ref {
                    let mut allies: Vec<_> = live
                        .allied_teammates()
                        .into_iter()
                        .map(|ally| {
                            let left = timer_left(&state.manual_timers, &ally.timer_key, now_secs);
                            (ally, left)
                        })
                        .collect();
                    allies.sort_by_key(|(_, left)| soonest_first(*left));
                    if !allies.is_empty() {
                        let ally_id = Id::unique("riftcore-hud-ally-ults");
                        let ally_resp = show_settled(
                            &ctx,
                            ally_id,
                            overlay_area(ally_id)
                                .fixed_pos(Pos2::new(area.left() + 18.0, area.top() + 116.0)),
                            |ui| {
                                panel_frame(opacity).show(ui, |ui| {
                                    ui.label(caption("ALLY ULTS"));
                                    let show_roles = allies
                                        .iter()
                                        .any(|(ally, _)| short_role(&ally.role).is_some());
                                    for (ally, remaining) in allies {
                                        row(ui, 22.0, 6.0, |ui| {
                                            if show_roles {
                                                let role = short_role(&ally.role).unwrap_or("");
                                                cell(ui, 24.0, caption(role));
                                            }
                                            cell(
                                                ui,
                                                ALLY_NAME_WIDTH,
                                                styled(&ally.champion_name, SIZE_BODY, TEXT),
                                            );
                                            // A running ult reference reads as "down" (red).
                                            let label = if remaining > 0 {
                                                RichText::new(format!(
                                                    "{} · Reset",
                                                    format_clock(remaining)
                                                ))
                                                .color(BAD)
                                            } else {
                                                RichText::new("Mark R used")
                                            };
                                            if ui
                                                .add_sized(
                                                    [96.0, 22.0],
                                                    egui::Button::new(label.size(SIZE_SMALL)),
                                                )
                                                .clicked()
                                            {
                                                if remaining > 0 {
                                                    state.manual_timers.remove(&ally.timer_key);
                                                } else {
                                                    state
                                                        .manual_timers
                                                        .insert(ally.timer_key, now_secs + 100.0);
                                                }
                                            }
                                        });
                                    }
                                });
                            },
                        );
                        ally_bottom = Some(ally_resp.response.rect.bottom());
                        left_column.push(ally_resp.response.rect);
                        interactive_rects_out.push(ally_resp.response.rect);
                    }
                }
            }

            // Player panel (Integrated): top-right, under League's own top-right stats.
            if mode == HudPresentationMode::Integrated {
                let player_moved = state.settings.hud_positions.contains_key("player");
                // Player panel: top-right, under League's own top-right stats.
                let player_id = Id::unique("riftcore-hud-player");
                let player_size = measured_size(&ctx, player_id, Vec2::new(200.0, 140.0));
                let player_pos = saved_or(
                    &state.settings.hud_positions,
                    "player",
                    area,
                    player_size,
                    player_default_pos(area),
                );
                let player_resp = show_settled(
                    &ctx,
                    player_id,
                    overlay_area(player_id)
                        .current_pos(player_pos)
                        .movable(edit),
                    |ui| {
                        panel_frame(opacity).show(ui, |ui| {
                            ui.set_min_width(176.0);
                            if state.settings.hud_skill_order {
                                ui.label(caption("ABILITIES"));
                                let (q, w, e, r) = live_ref
                                    .map(|g| {
                                        let a = &g.active_player.abilities;
                                        (
                                            a.q.ability_level,
                                            a.w.ability_level,
                                            a.e.ability_level,
                                            a.r.ability_level,
                                        )
                                    })
                                    .unwrap_or((0, 0, 0, 0));
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = 14.0;
                                    for (slot, rank) in [("Q", q), ("W", w), ("E", e), ("R", r)] {
                                        ui.label(ability_rank(slot, rank));
                                    }
                                });
                                if !x.skill_plan.is_empty() {
                                    ui.add_space(2.0);
                                    render_skill_plan(ui, &x.skill_plan, x.level);
                                }
                            }
                            if state.settings.hud_item_goal {
                                ui.add_space(6.0);
                                ui.label(caption("ITEMS"));
                                if let Some(live) = live_ref {
                                    let equipped: Vec<_> = live
                                        .active_player
                                        .items
                                        .iter()
                                        .filter(|it| it.item_id > 0)
                                        .take(7)
                                        .collect();
                                    if equipped.is_empty() {
                                        ui.label(styled("No items yet", SIZE_SMALL, LABEL));
                                    } else {
                                        for item in equipped {
                                            let name = if item.display_name.is_empty() {
                                                items::item_name(item.item_id)
                                            } else {
                                                item.display_name.clone()
                                            };
                                            let text_label = if item.count > 1 {
                                                format!("{name} ×{}", item.count)
                                            } else {
                                                name
                                            };
                                            ui.label(styled(text_label, SIZE_BODY, TEXT_DIM));
                                        }
                                    }
                                }
                            }
                            if state.settings.hud_trinket_reminder
                                && missing_trinket_reminder(live_ref)
                            {
                                ui.add_space(6.0);
                                chip(ui, "Trinket available", WARN);
                            }
                            // Active-game live coaching gate (LIVE_COACH_ENABLED == false)
                            if LIVE_COACH_ENABLED && state.effective_live_coaching_enabled() {
                                ui.add_space(4.0);
                                ui.label(caption("LIVE COACH INSIGHT"));
                            }
                        });
                    },
                );
                remember_drag(
                    &mut state.settings.hud_positions,
                    &mut state.pending_actions.updated_positions,
                    "player",
                    &player_resp.response,
                );
                if edit {
                    interactive_rects_out.push(player_resp.response.rect);
                }
                if !player_moved {
                    top_right = Some(player_resp.response.rect);
                }
            }

            // Benchmark: left edge, under the ally panel.
            let mut left_bottom = ally_bottom;
            if let Some(bench) = state
                .settings
                .hud_benchmark
                .then(|| live_ref.and_then(benchmarks::benchmark))
                .flatten()
            {
                let bench_id = Id::unique("riftcore-hud-benchmark");
                let bench_size = measured_size(&ctx, bench_id, Vec2::new(196.0, 150.0));
                // Left column under the ally panel; when the objectives dock (minimap on the
                // left) or League's chat leaves no room there, the right column under the
                // player panel.
                let left_default = Pos2::new(
                    area.left() + 18.0,
                    ally_bottom.map_or(area.top() + 116.0, |bottom| bottom + PANEL_GAP),
                );
                let clear = |pos: Pos2| {
                    let rect = Rect::from_min_size(pos, bench_size);
                    let chat = league_chat_zone(screen, state.settings.hud_minimap_flip);
                    area.contains_rect(rect)
                        && !overlap(rect, chat)
                        && !dock_rect.is_some_and(|dock| overlap(rect, dock))
                };
                let bench_default = if clear(left_default) {
                    left_default
                } else {
                    let right_default = Pos2::new(
                        area.right() - 18.0 - bench_size.x,
                        top_right.map_or(area.top() + 92.0, |rect| rect.bottom()) + PANEL_GAP,
                    );
                    if clear(right_default) {
                        right_default
                    } else {
                        left_default
                    }
                };
                let bench_left = bench_default == left_default;
                let bench_moved = state.settings.hud_positions.contains_key("benchmark");
                let bench_pos = saved_or(
                    &state.settings.hud_positions,
                    "benchmark",
                    area,
                    bench_size,
                    bench_default,
                );
                let cs_diff = live_ref.and_then(benchmarks::lane_cs_diff);
                let bench_resp = show_settled(
                    &ctx,
                    bench_id,
                    overlay_area(bench_id).current_pos(bench_pos).movable(edit),
                    |ui| {
                        render_benchmark_panel(
                            ui,
                            &bench,
                            &state.cs_diff_history,
                            cs_diff,
                            state.settings.opacity,
                        );
                    },
                );
                remember_drag(
                    &mut state.settings.hud_positions,
                    &mut state.pending_actions.updated_positions,
                    "benchmark",
                    &bench_resp.response,
                );
                if edit {
                    interactive_rects_out.push(bench_resp.response.rect);
                }
                if !bench_moved && bench_left {
                    left_bottom = Some(bench_resp.response.rect.bottom());
                    left_column.push(bench_resp.response.rect);
                } else if !bench_moved {
                    right_column.push(bench_resp.response.rect);
                }
            }

            if state.settings.hud_aram_health_timers && live_ref.is_some_and(LiveGameState::is_aram)
            {
                // Default: left edge, mid-height (under the ally panel), clear of League's chat.
                let relic_id = Id::unique("riftcore-hud-aram-relics");
                let relic_size = measured_size(&ctx, relic_id, Vec2::new(220.0, 100.0));
                let mut relic_default = default_relic_pos(area);
                // Lined up with the other panels of the left column.
                relic_default.x = area.left() + 18.0;
                if let Some(bottom) = left_bottom {
                    relic_default.y = relic_default.y.max(bottom + PANEL_GAP);
                }
                let relic_pos = saved_or(
                    &state.settings.hud_positions,
                    "relics",
                    area,
                    relic_size,
                    relic_default,
                );
                let relic_resp = show_settled(
                    &ctx,
                    relic_id,
                    overlay_area(relic_id).current_pos(relic_pos).movable(edit),
                    |ui| {
                        render_aram_relic_timers(
                            ui,
                            &mut state.aram_relic_seconds,
                            &mut state.manual_timers,
                            state.settings.opacity,
                            now_secs,
                        );
                    },
                );
                remember_drag(
                    &mut state.settings.hud_positions,
                    &mut state.pending_actions.updated_positions,
                    "relics",
                    &relic_resp.response,
                );
                interactive_rects_out.push(relic_resp.response.rect);
                if !state.settings.hud_positions.contains_key("relics") {
                    left_column.push(relic_resp.response.rect);
                }
            }

            // Toolbar: top-centre under the scoreboard or top bar; with the pill or card at the
            // top right it takes the top centre, left of that panel. Never over League's HUD.
            let toolbar_id = Id::unique("riftcore-hud-bottom");
            let toolbar_size = measured_size(&ctx, toolbar_id, Vec2::new(420.0, 34.0));
            let toolbar_top = match (mode, top_centre) {
                (HudPresentationMode::Integrated, Some(top)) => Pos2::new(
                    area.center().x,
                    default_toolbar_pos(area).y.max(top.bottom() + PANEL_GAP),
                ),
                (HudPresentationMode::Integrated, None) => default_toolbar_pos(area),
                (_, Some(top)) => Pos2::new(area.center().x, top.bottom() + PANEL_GAP),
                (_, None) => {
                    let centre_x = top_right.map_or(area.center().x, |right| {
                        area.center()
                            .x
                            .min(right.left() - PANEL_GAP - toolbar_size.x / 2.0)
                    });
                    Pos2::new(centre_x, area.top() + 20.0)
                }
            };
            let toolbar_area = match state.settings.hud_positions.get("toolbar") {
                Some(pos) => overlay_area(toolbar_id).current_pos(clamp_logical_panel_pos(
                    *pos,
                    area,
                    toolbar_size,
                )),
                None => overlay_area(toolbar_id)
                    .pivot(egui::Align2::CENTER_TOP)
                    .current_pos(toolbar_top),
            };
            // Live-derived toolbar content, read before the toolbar borrows `state`.
            let jungle_status = (state.settings.hud_jungle_pathing
                && live_ref.is_some_and(LiveGameState::is_summoners_rift))
            .then(|| jungle_route_status(clock, &state.settings.jungle_start_buff))
            .flatten();
            let cards_on = cards_ok;
            let gold_on = state.settings.hud_item_value_diff
                && live_ref.is_some_and(|g| benchmarks::item_value_board(g).is_some());
            let scout_on = state.settings.hud_loading_scout;
            let toolbar_resp = show_settled(&ctx, toolbar_id, toolbar_area.movable(edit), |ui| {
                panel_frame(opacity)
                    .inner_margin(STRIP_MARGIN)
                    .show(ui, |ui| {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            // Smart input: lit while the HUD takes the mouse. The hotkeys
                            // are in its tooltip rather than always on screen.
                            input_status_dot(ui, !state.passthrough_active);
                            if state.force_passthrough {
                                // Every click goes to the game, so the dot's tooltip can't
                                // show: say how to get the mouse back.
                                ui.label(styled("Alt + Shift + ~ for input", SIZE_SMALL, TEXT_DIM));
                            }
                            let mut drawer_button = |ui: &mut egui::Ui, label, which| {
                                let open = drawer_open(state, which);
                                if hud_button(ui, label, open).clicked() {
                                    open_only_drawer(state, (!open).then_some(which));
                                    if which == Drawer::Scout && open {
                                        state.scout_dismissed = true;
                                    }
                                }
                            };
                            if cards_on {
                                drawer_button(ui, "Cards", Drawer::Cards);
                            }
                            drawer_button(ui, "Build", Drawer::Build);
                            drawer_button(ui, "Timers", Drawer::Timers);
                            if gold_on {
                                drawer_button(ui, "Gold diff", Drawer::Gold);
                            }
                            if scout_on {
                                drawer_button(ui, "Scout", Drawer::Scout);
                            }
                            if let Some((step, camp, remaining, active)) = jungle_status {
                                ui.add_space(4.0);
                                ui.label(jungle_step_text(step, camp, remaining, active));
                            }
                        });
                    });
            });
            remember_drag(
                &mut state.settings.hud_positions,
                &mut state.pending_actions.updated_positions,
                "toolbar",
                &toolbar_resp.response,
            );
            interactive_rects_out.push(toolbar_resp.response.rect);

            // Drawers share one slot: centred under the toolbar, above League's ability bar.
            // Only one is open at a time (the app can also open the cards drawer directly).
            let first_open = [
                Drawer::Cards,
                Drawer::Build,
                Drawer::Timers,
                Drawer::Gold,
                Drawer::Scout,
            ]
            .into_iter()
            .find(|d| drawer_open(state, *d));
            if first_open.is_some() {
                open_only_drawer(state, first_open);
            }
            let toolbar_bottom = if state.settings.hud_positions.contains_key("toolbar") {
                toolbar_top.y + toolbar_size.y
            } else {
                toolbar_resp.response.rect.bottom()
            };
            right_column.extend(top_right);
            let slot = drawer_slot(
                area,
                toolbar_bottom + PANEL_GAP,
                ability_bar.top() - PANEL_GAP,
                &left_column,
                &right_column,
            );
            if state.show_mayhem_cards {
                render_mayhem_drawer(&ctx, slot, state, interactive_rects_out);
            }
            if state.show_build_panel {
                render_build_drawer(&ctx, area, slot, state, interactive_rects_out);
            }
            if state.show_timers_panel {
                render_timers_drawer(&ctx, area, slot, state, interactive_rects_out);
            }
            if state.show_gold_panel {
                render_gold_drawer(&ctx, area, slot, state, interactive_rects_out);
            }
            // Scouting opens by itself over the loading screen and first seconds of a match.
            let scout_auto = first_open.is_none()
                && state.settings.hud_loading_scout
                && !state.scout_dismissed
                && clock < SCOUT_AUTO_SECS
                && (!state.scouting.is_empty() || state.scout_status.is_some());
            if state.show_scout_panel || scout_auto {
                render_scout_drawer(&ctx, area, slot, state, interactive_rects_out);
            }
        });
}

/// Width of the tactical card (TACTICAL CARD style), in points.
const CARD_PANEL_WIDTH: f32 = 300.0;

/// The tactical card's stat columns (they add up to [`CARD_PANEL_WIDTH`]).
const CARD_COLUMNS: [f32; 5] = [70.0, 50.0, 62.0, 58.0, 60.0];

/// Corner radius of the pill style (half the strip's height: a full pill).
const PILL_RADIUS: u8 = 16;

/// Width of the champion names in the ally ult panel, in points.
const ALLY_NAME_WIDTH: f32 = 80.0;

/// Toolbar jungle-route step: "JG 1 Red Buff in 01:27" (the step in progress in the accent).
fn jungle_step_text(step: usize, camp: &str, remaining: u64, active: bool) -> LayoutJob {
    let mut job = LayoutJob::default();
    job.append(
        "JG",
        0.0,
        TextFormat {
            extra_letter_spacing: 0.5,
            ..TextFormat::simple(FontId::proportional(SIZE_CAPTION), LABEL)
        },
    );
    job.append(
        &format!("{step} {camp}"),
        5.0,
        TextFormat::simple(FontId::proportional(SIZE_SMALL), TEXT_DIM),
    );
    job.append(
        &format!(
            "{} {}",
            if active { "now" } else { "in" },
            format_clock(remaining)
        ),
        5.0,
        TextFormat::simple(
            FontId::proportional(SIZE_SMALL),
            if active { ACCENT } else { TEXT },
        ),
    );
    job
}

/// Augment cards are offered only where augments exist (ARAM Mayhem, Arena) or in preview.
fn cards_available(state: &OverlayRenderState) -> bool {
    state.settings.hud_mayhem_cards
        && state
            .live_game
            .as_ref()
            .map_or(state.preview_mode, LiveGameState::has_augments)
}

/// Where drawers open: from `top` to `bottom`, between the panels of the left and right
/// columns (the full width when that gap is too narrow for a drawer).
fn drawer_slot(area: Rect, top: f32, bottom: f32, left: &[Rect], right: &[Rect]) -> Rect {
    let left_edge = left
        .iter()
        .map(|rect| rect.right() + PANEL_GAP)
        .fold(area.left(), f32::max);
    let right_edge = right
        .iter()
        .map(|rect| rect.left() - PANEL_GAP)
        .fold(area.right(), f32::min);
    let (left_edge, right_edge) = if right_edge - left_edge >= MIN_DRAWER_SLOT_WIDTH {
        (left_edge, right_edge)
    } else {
        (area.left(), area.right())
    };
    Rect::from_min_max(
        Pos2::new(left_edge, top),
        Pos2::new(right_edge, bottom.max(top)),
    )
}

/// Narrowest gap between the side columns that still takes a drawer.
const MIN_DRAWER_SLOT_WIDTH: f32 = 560.0;

/// The HUD's drawers; only one is open at a time and they share the slot under the toolbar.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Drawer {
    Cards,
    Build,
    Timers,
    Gold,
    Scout,
}

fn drawer_open(state: &OverlayRenderState, drawer: Drawer) -> bool {
    match drawer {
        Drawer::Cards => state.show_mayhem_cards,
        Drawer::Build => state.show_build_panel,
        Drawer::Timers => state.show_timers_panel,
        Drawer::Gold => state.show_gold_panel,
        Drawer::Scout => state.show_scout_panel,
    }
}

/// Opens `drawer` (closing every other one), or closes all drawers with `None`.
fn open_only_drawer(state: &mut OverlayRenderState, drawer: Option<Drawer>) {
    state.show_mayhem_cards = drawer == Some(Drawer::Cards);
    state.show_build_panel = drawer == Some(Drawer::Build);
    state.show_timers_panel = drawer == Some(Drawer::Timers);
    state.show_gold_panel = drawer == Some(Drawer::Gold);
    state.show_scout_panel = drawer == Some(Drawer::Scout);
}

/// Width of the scouting drawer's ally and enemy columns, in points.
const SCOUT_COLUMN_WIDTH: f32 = 258.0;

/// The scouting drawer opens by itself until this game second (loading screen and fountain).
const SCOUT_AUTO_SECS: u64 = 75;

/// Accent when ahead, red when behind, plain when level.
fn diff_color(diff: i64) -> Color32 {
    match diff.signum() {
        1 => ACCENT,
        -1 => BAD,
        _ => TEXT,
    }
}

/// `250k` / `1.2M` style count.
fn compact_count(n: u64) -> String {
    match n {
        n if n >= 1_000_000 => format!("{:.1}M", n as f64 / 1_000_000.0),
        n if n >= 1_000 => format!("{}k", n / 1_000),
        n => n.to_string(),
    }
}

/// Short column header for a champion name (`"Enemy avg"` stays readable).
fn short_name(name: &str) -> String {
    let upper = name.to_uppercase();
    if upper.chars().count() > 9 {
        upper.chars().take(8).collect::<String>() + "."
    } else {
        upper
    }
}

/// Upcoming skill points (ability letter over the level it is taken at); a point you can
/// spend now is lit in the accent.
fn render_skill_plan(ui: &mut egui::Ui, plan: &[(u32, &'static str)], level: u32) {
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 4.0;
        ui.label(caption("NEXT"));
        ui.add_space(2.0);
        for &(at, slot) in plan {
            let now = at <= level;
            let (fill, letter, number) = if now {
                (tint(ACCENT, 40), ACCENT, ACCENT)
            } else {
                (CONTROL, TEXT, LABEL)
            };
            let (rect, _) = ui.allocate_exact_size(Vec2::new(22.0, 28.0), egui::Sense::hover());
            let painter = ui.painter();
            painter.rect_filled(rect, CornerRadius::same(CONTROL_RADIUS), fill);
            painter.text(
                rect.center_top() + Vec2::new(0.0, 3.0),
                egui::Align2::CENTER_TOP,
                slot,
                FontId::proportional(11.5),
                letter,
            );
            painter.text(
                rect.center_bottom() - Vec2::new(0.0, 3.0),
                egui::Align2::CENTER_BOTTOM,
                at.to_string(),
                FontId::proportional(9.0),
                number,
            );
        }
    });
}

/// Lane CS difference over time, `width` points wide: a line around a zero baseline.
fn cs_sparkline(ui: &mut egui::Ui, samples: &[(u64, i32)], width: f32, color: Color32) {
    let (rect, _) = ui.allocate_exact_size(Vec2::new(width, 18.0), egui::Sense::hover());
    if samples.len() < 2 {
        return;
    }
    let painter = ui.painter_at(rect);
    let peak = samples
        .iter()
        .map(|(_, d)| d.unsigned_abs())
        .max()
        .unwrap_or(0)
        .max(5) as f32;
    let (t0, t1) = (samples[0].0 as f32, samples[samples.len() - 1].0 as f32);
    let span = (t1 - t0).max(1.0);
    let half = rect.height() / 2.0 - 1.5;
    let y = |d: i32| rect.center().y - d as f32 / peak * half;
    painter.line_segment(
        [Pos2::new(rect.left(), y(0)), Pos2::new(rect.right(), y(0))],
        Stroke::new(1.0, DIVIDER),
    );
    let points: Vec<Pos2> = samples
        .iter()
        .map(|&(t, d)| Pos2::new(rect.left() + (t as f32 - t0) / span * rect.width(), y(d)))
        .collect();
    painter.add(egui::Shape::line(points, Stroke::new(1.5, color)));
}

/// Body of the benchmarking panel: you versus your lane opponent (or the enemy average).
fn render_benchmark_panel(
    ui: &mut egui::Ui,
    bench: &Benchmark,
    history: &CsDiffHistory,
    cs_diff: Option<i32>,
    opacity: f32,
) {
    /// Columns: the stat, you, them.
    const WIDTHS: [f32; 3] = [64.0, 40.0, 60.0];
    panel_frame(opacity).show(ui, |ui| {
        ui.spacing_mut().item_spacing.y = 1.0;
        row(ui, 15.0, 8.0, |ui| {
            cell(ui, WIDTHS[0], caption("BENCHMARK"));
            cell(ui, WIDTHS[1], caption("YOU"));
            cell(ui, WIDTHS[2], caption(&short_name(&bench.versus)));
        });
        for line in &bench.lines {
            let color = match line.ahead() {
                Some(true) => ACCENT,
                Some(false) => BAD,
                None => TEXT,
            };
            row(ui, 15.0, 8.0, |ui| {
                cell(ui, WIDTHS[0], caption(line.label));
                cell(
                    ui,
                    WIDTHS[1],
                    styled(line.format(line.you), SIZE_BODY, color),
                );
                cell(
                    ui,
                    WIDTHS[2],
                    styled(line.format(line.them), SIZE_BODY, TEXT_DIM),
                );
            });
        }
        if let Some(diff) = cs_diff {
            ui.add_space(3.0);
            let color = diff_color(diff as i64);
            row(ui, 18.0, 8.0, |ui| {
                cell(ui, WIDTHS[0], caption("CS DIFF"));
                cell(ui, WIDTHS[1], styled(format!("{diff:+}"), SIZE_BODY, color));
                cs_sparkline(ui, &history.samples, WIDTHS[2], color);
            });
        }
    });
}

/// Item value difference: item gold held per lane matchup and per team.
fn render_gold_drawer(
    ctx: &egui::Context,
    area: Rect,
    slot: Rect,
    state: &mut OverlayRenderState,
    interactive_rects_out: &mut Vec<Rect>,
) {
    let Some(board) = state
        .live_game
        .as_ref()
        .and_then(benchmarks::item_value_board)
    else {
        return;
    };
    /// Columns: your laner, their item gold, the difference, the opponent's item gold, them.
    const WIDTHS: [f32; 5] = [84.0, 42.0, 46.0, 42.0, 84.0];
    const GAP: f32 = 8.0;
    let id = Id::unique("riftcore-overlay-gold");
    let size = measured_size(ctx, id, Vec2::new(356.0, 200.0));
    let (pos, _) = drawer_place(state, "gold", area, slot, size);
    let mut close = false;
    let area_builder = overlay_area(id)
        .current_pos(pos)
        .movable(state.settings.hud_edit_layout);
    let resp = show_settled(ctx, id, area_builder, |ui| {
        panel_frame(state.settings.opacity).show(ui, |ui| {
            ui.set_width(WIDTHS.iter().sum::<f32>() + GAP * (WIDTHS.len() - 1) as f32);
            close = drawer_header(ui, "ITEM VALUE DIFFERENCE", None);
            ui.add_space(2.0);
            ui.spacing_mut().item_spacing.y = 2.0;
            // Team totals first, then each lane: your item gold, the difference, theirs.
            let team = board.team_diff();
            row(ui, 20.0, GAP, |ui| {
                cell(ui, WIDTHS[0], caption("TEAM"));
                let ally_total = benchmarks::format_gold(board.ally_total as u64);
                cell(ui, WIDTHS[1], styled(ally_total, SIZE_VALUE, TEXT));
                let team_diff = benchmarks::format_gold_diff(team);
                cell(
                    ui,
                    WIDTHS[2],
                    styled(team_diff, SIZE_VALUE, diff_color(team)),
                );
                let enemy_total = benchmarks::format_gold(board.enemy_total as u64);
                cell(ui, WIDTHS[3], styled(enemy_total, SIZE_VALUE, TEXT));
            });
            for lane in &board.rows {
                // Your own lane is marked with the accent.
                let name_color = if lane.is_me { ACCENT } else { TEXT };
                let (ally_name, ally_gold) = lane
                    .ally
                    .as_ref()
                    .map(|(n, g)| (n.as_str(), benchmarks::format_gold(*g as u64)))
                    .unwrap_or(("—", String::new()));
                let (enemy_name, enemy_gold) = lane
                    .enemy
                    .as_ref()
                    .map(|(n, g)| (n.as_str(), benchmarks::format_gold(*g as u64)))
                    .unwrap_or(("—", String::new()));
                let diff = lane.diff();
                row(ui, 17.0, GAP, |ui| {
                    cell(ui, WIDTHS[0], styled(ally_name, SIZE_BODY, name_color));
                    cell(ui, WIDTHS[1], styled(ally_gold, SIZE_BODY, TEXT_DIM));
                    let diff_text = benchmarks::format_gold_diff(diff);
                    cell(
                        ui,
                        WIDTHS[2],
                        styled(diff_text, SIZE_BODY, diff_color(diff)),
                    );
                    cell(ui, WIDTHS[3], styled(enemy_gold, SIZE_BODY, TEXT_DIM));
                    cell(ui, WIDTHS[4], styled(enemy_name, SIZE_BODY, TEXT));
                });
            }
            ui.add_space(4.0);
            ui.label(styled(
                "Shop value of items held; unspent gold is not counted.",
                SIZE_SMALL,
                LABEL,
            ));
        });
    });
    interactive_rects_out.push(resp.response.rect);
    remember_drag(
        &mut state.settings.hud_positions,
        &mut state.pending_actions.updated_positions,
        "gold",
        &resp.response,
    );
    if close {
        state.show_gold_panel = false;
    }
}

/// One scouted player: name, rank, champion experience, recent form and tags.
fn render_scout_card(ui: &mut egui::Ui, card: &ScoutCard) {
    Frame::new()
        .fill(RAISED)
        .corner_radius(CornerRadius::same(8))
        .inner_margin(Margin::same(8))
        .show(ui, |ui| {
            // Column width minus this frame's margin.
            ui.set_width(SCOUT_COLUMN_WIDTH - 16.0);
            ui.spacing_mut().item_spacing.y = 3.0;
            ui.horizontal(|ui| {
                ui.label(styled(card.display_name(), SIZE_BODY, TEXT));
                ui.label(styled(&card.champion_name, SIZE_SMALL, TEXT_DIM));
            });
            if let Some(error) = card.error.as_deref() {
                ui.label(styled(error, SIZE_SMALL, BAD));
                return;
            }
            ui.horizontal(|ui| {
                ui.label(styled(&card.rank, SIZE_SMALL, TEXT));
                if let Some(wr) = card.ranked_win_rate() {
                    let (w, l) = card.ranked_record.unwrap_or_default();
                    ui.label(styled(
                        format!("{wr}% · {w}W {l}L"),
                        SIZE_SMALL,
                        if wr >= 50 { ACCENT } else { TEXT_DIM },
                    ));
                }
            });
            let mut facts = Vec::new();
            if card.recent_games > 0 {
                facts.push(format!(
                    "{}/{} recent on champ",
                    card.champ_games, card.recent_games
                ));
            }
            if let Some(points) = card.mastery_points {
                facts.push(format!("{} mastery", compact_count(points)));
            }
            if let Some(kda) = card.recent_kda {
                facts.push(format!("{kda:.1} KDA"));
            }
            if !facts.is_empty() {
                ui.label(styled(facts.join(" · "), SIZE_SMALL, TEXT_DIM));
            }
            if !card.tags.is_empty() {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = Vec2::new(4.0, 4.0);
                    for tag in &card.tags {
                        let color = match tag.tone {
                            TagTone::Good => ACCENT,
                            TagTone::Bad => BAD,
                            TagTone::Neutral => TEXT_DIM,
                        };
                        chip(ui, &tag.text, color);
                    }
                });
            }
        });
}

/// Loading-screen scouting: allies and enemies side by side.
fn render_scout_drawer(
    ctx: &egui::Context,
    area: Rect,
    slot: Rect,
    state: &mut OverlayRenderState,
    interactive_rects_out: &mut Vec<Rect>,
) {
    let id = Id::unique("riftcore-overlay-scout");
    let size = measured_size(ctx, id, Vec2::new(560.0, 320.0));
    let (pos, bottom_limit) = drawer_place(state, "scout", area, slot, size);
    let mut close = false;
    let area_builder = overlay_area(id)
        .current_pos(pos)
        .movable(state.settings.hud_edit_layout);
    let resp = show_settled(ctx, id, area_builder, |ui| {
        panel_frame(state.settings.opacity).show(ui, |ui| {
            ui.set_width(2.0 * SCOUT_COLUMN_WIDTH + 8.0);
            close = drawer_header(ui, "SCOUTING", state.scout_status.as_deref());
            if state.scouting.is_empty() {
                if state.scout_status.is_none() {
                    ui.label(styled(
                        "Scouting starts when the match loads.",
                        SIZE_SMALL,
                        TEXT_DIM,
                    ));
                }
                return;
            }
            let list_height = (bottom_limit - ui.cursor().top() - 16.0).clamp(120.0, 640.0);
            ScrollArea::vertical()
                .id_salt("overlay-scout-cards")
                .max_height(list_height)
                .show(ui, |ui| {
                    ui.horizontal_top(|ui| {
                        for (ally, title) in [(true, "ALLIES"), (false, "ENEMIES")] {
                            ui.allocate_ui_with_layout(
                                Vec2::new(SCOUT_COLUMN_WIDTH, 0.0),
                                Layout::top_down(Align::Min),
                                |ui| {
                                    ui.set_width(SCOUT_COLUMN_WIDTH);
                                    ui.spacing_mut().item_spacing.y = 6.0;
                                    ui.label(caption(title));
                                    for card in state.scouting.iter().filter(|c| c.ally == ally) {
                                        render_scout_card(ui, card);
                                    }
                                },
                            );
                        }
                    });
                });
        });
    });
    interactive_rects_out.push(resp.response.rect);
    remember_drag(
        &mut state.settings.hud_positions,
        &mut state.pending_actions.updated_positions,
        "scout",
        &resp.response,
    );
    if close {
        state.show_scout_panel = false;
        state.scout_dismissed = true;
    }
}

/// Body of the objectives dock: soonest objective first, sized by the dock-size setting.
fn render_objectives_dock(
    ui: &mut egui::Ui,
    live: Option<&LiveGameState>,
    settings: &OverlayPanelSettings,
    now_secs: f64,
) {
    let zoom = if settings.hud_minimap_zoom.is_nan() {
        1.0
    } else {
        settings.hud_minimap_zoom.clamp(0.75, 1.35)
    };
    panel_frame(settings.opacity).show(ui, |ui| {
        ui.set_min_width(140.0 * zoom);
        ui.label(caption("OBJECTIVES"));
        if !settings.hud_objective_timers {
            return;
        }
        let Some(live) = live else {
            return;
        };
        objective_rows(ui, &live.objective_timers_at(now_secs), zoom);
    });
}

/// Where a drawer goes: its saved spot (kept on screen, may use the space down to the
/// bottom), else centred at the top of `slot` and no taller than the slot.
fn drawer_place(
    state: &OverlayRenderState,
    key: &str,
    area: Rect,
    slot: Rect,
    size: Vec2,
) -> (Pos2, f32) {
    match state.settings.hud_positions.get(key) {
        Some(pos) => (clamp_logical_panel_pos(*pos, area, size), area.bottom()),
        None => (
            Pos2::new(
                (slot.center().x - size.x / 2.0).max(slot.left()),
                slot.top(),
            ),
            slot.bottom(),
        ),
    }
}

fn render_aram_relic_timers(
    ui: &mut egui::Ui,
    relic_seconds: &mut String,
    timers: &mut HashMap<String, f64>,
    opacity: f32,
    now: f64,
) {
    /// Longest relic respawn the entry box accepts (anything else is a typo).
    const MAX_RELIC_SECS: u64 = 600;
    panel_frame(opacity).show(ui, |ui| {
        ui.label(caption("HEALTH RELICS"));
        ui.horizontal(|ui| {
            ui.label(styled("Respawn", SIZE_SMALL, TEXT_DIM));
            ui.add(
                egui::TextEdit::singleline(relic_seconds)
                    .hint_text("sec")
                    .desired_width(40.0)
                    .font(FontId::proportional(SIZE_BODY))
                    .text_color(TEXT),
            );
            ui.label(styled("s", SIZE_SMALL, LABEL));
        });
        let mut sides = ["LEFT", "RIGHT"].map(|side| {
            let key = format!("aram-relic-{side}");
            let remaining = timer_left(timers, &key, now);
            (side, key, remaining)
        });
        sides.sort_by_key(|(_, _, remaining)| soonest_first(*remaining));
        ui.horizontal(|ui| {
            for (side, key, remaining) in sides {
                if remaining > 0 {
                    ui.label(value_with_unit(&format_clock(remaining), TEXT, side, true));
                    if hud_button(ui, "Reset", false).clicked() {
                        timers.remove(&key);
                    }
                } else {
                    let secs = relic_seconds
                        .trim()
                        .parse::<u64>()
                        .ok()
                        .filter(|s| (1..=MAX_RELIC_SECS).contains(s));
                    let label = format!("Start {}", side.to_ascii_lowercase());
                    if ui
                        .add_enabled(
                            secs.is_some(),
                            egui::Button::new(RichText::new(label).size(SIZE_BODY)),
                        )
                        .clicked()
                    {
                        if let Some(s) = secs {
                            timers.insert(key, now + s as f64);
                        }
                    }
                }
            }
        });
    });
}

/// Cards drawer, centred at the top of `slot` and no taller than it (in compact modes the
/// slot is the whole HUD window).
fn render_mayhem_drawer(
    ctx: &egui::Context,
    slot: Rect,
    state: &mut OverlayRenderState,
    interactive_rects_out: &mut Vec<Rect>,
) {
    const MARGIN: f32 = 12.0;
    let width = 390.0_f32.min(slot.width() - 2.0 * MARGIN - 2.0).max(200.0);
    let pos = Pos2::new(
        (slot.center().x - width / 2.0 - MARGIN - 1.0).max(slot.left()),
        slot.top(),
    );
    let id = Id::unique("riftcore-overlay-mayhem-cards");
    let resp = show_settled(
        ctx,
        id,
        overlay_area(id)
            .order(egui::Order::Foreground)
            .fixed_pos(pos),
        |ui| {
            panel_frame(state.settings.opacity)
                .inner_margin(Margin::same(MARGIN as i8))
                .show(ui, |ui| {
                    ui.set_width(width);
                    ui.horizontal(|ui| {
                        ui.vertical(|ui| {
                            ui.label(caption("MAYHEM & ARENA"));
                            ui.label(styled("Augment guide", SIZE_TITLE, TEXT));
                        });
                        ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                            if close_button(ui).clicked() {
                                state.show_mayhem_cards = false;
                            }
                        });
                    });
                    ui.add_space(2.0);
                    ui.horizontal_wrapped(|ui| {
                        for mode in ["Both", "ARAM", "Arena"] {
                            if hud_button(ui, mode, state.mayhem_mode.eq_ignore_ascii_case(mode))
                                .clicked()
                            {
                                state.mayhem_mode = mode.to_string();
                            }
                        }
                    });
                    ui.add(
                        egui::TextEdit::singleline(&mut state.mayhem_search)
                            .hint_text("Search augments or champion fit…")
                            .desired_width(ui.available_width())
                            .font(FontId::proportional(SIZE_BODY))
                            .text_color(TEXT),
                    );
                    ui.horizontal_wrapped(|ui| {
                        for (tier, label) in [
                            ("ALL", "All"),
                            ("Prismatic", "Prismatic"),
                            ("Gold", "Gold"),
                            ("Silver", "Silver"),
                        ] {
                            if hud_button(ui, label, state.mayhem_tier.eq_ignore_ascii_case(tier))
                                .clicked()
                            {
                                state.mayhem_tier = tier.to_string();
                            }
                        }
                    });
                    let filtered = filter_mayhem_cards(
                        &state.mayhem_mode,
                        &state.mayhem_tier,
                        &state.mayhem_search,
                    );
                    // The card list scrolls inside what is left of the slot.
                    let list_height =
                        (slot.bottom() - ui.cursor().top() - MARGIN - 1.0).clamp(80.0, 440.0);
                    ScrollArea::vertical()
                        .id_salt("overlay-mayhem-scroll")
                        .max_height(list_height)
                        .show(ui, |ui| {
                            if filtered.is_empty() {
                                ui.label(styled(
                                    "No augments match those filters.",
                                    SIZE_BODY,
                                    TEXT_DIM,
                                ));
                            }
                            for card in filtered {
                                ui.add_space(3.0);
                                Frame::new()
                                    .fill(RAISED)
                                    .corner_radius(CornerRadius::same(8))
                                    .inner_margin(Margin::same(8))
                                    .show(ui, |ui| {
                                        ui.set_width(ui.available_width());
                                        ui.horizontal(|ui| {
                                            ui.label(styled(&card.name, 11.0, TEXT));
                                            ui.label(styled(
                                                format!(
                                                    "{} · {}",
                                                    card.tier.as_str(),
                                                    card.mode.as_str()
                                                ),
                                                SIZE_SMALL,
                                                LABEL,
                                            ));
                                        });
                                        ui.label(styled(&card.archetype, SIZE_SMALL, TEXT_DIM));
                                        ui.label(styled(&card.tip, SIZE_SMALL, TEXT));
                                    });
                            }
                        });
                });
        },
    );
    interactive_rects_out.push(resp.response.rect);
}

fn render_build_drawer(
    ctx: &egui::Context,
    area: Rect,
    slot: Rect,
    state: &mut OverlayRenderState,
    interactive_rects_out: &mut Vec<Rect>,
) {
    let Some(live) = state.live_game.as_ref() else {
        return;
    };
    let Some((champ, build)) = resolve_personal_build(live) else {
        return;
    };

    let id = Id::unique("riftcore-overlay-build");
    let size = measured_size(ctx, id, Vec2::new(318.0, 250.0));
    let (pos, bottom_limit) = drawer_place(state, "build", area, slot, size);
    let current_gold = live.active_player.current_gold.max(0.0) as u64;
    let mut export = false;
    let mut close = false;
    let area_builder = overlay_area(id)
        .current_pos(pos)
        .movable(state.settings.hud_edit_layout);
    let resp = show_settled(ctx, id, area_builder, |ui| {
        panel_frame(state.settings.opacity).show(ui, |ui| {
            ui.set_width(292.0);
            ui.horizontal(|ui| {
                ui.vertical(|ui| {
                    ui.label(caption("PERSONAL BUILD"));
                    ui.label(styled(
                        format!("{} · {}", champ.name, build.role),
                        SIZE_TITLE,
                        TEXT,
                    ));
                });
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    close = close_button(ui).clicked();
                });
            });
            ui.add_space(4.0);
            if let Some(&target_item) = build.core_items.get(1).or(build.core_items.first()) {
                ui.horizontal(|ui| {
                    ui.label(caption("NEXT CORE"));
                    ui.label(styled(items::item_name(target_item), SIZE_BODY, TEXT));
                    ui.label(styled(
                        format!("{current_gold}g held"),
                        SIZE_SMALL,
                        TEXT_DIM,
                    ));
                });
            }
            let starting_text = build
                .starting_items
                .iter()
                .map(|&id| items::item_name(id))
                .collect::<Vec<_>>()
                .join(" · ");
            ui.horizontal_wrapped(|ui| {
                ui.label(caption("STARTING"));
                ui.label(styled(starting_text, SIZE_SMALL, TEXT_DIM));
            });
            // Leave room under the list for the skill order and sync button.
            let list_height = (bottom_limit - ui.cursor().top() - 70.0).clamp(60.0, 168.0);
            ScrollArea::vertical()
                .id_salt("overlay-live-build-items")
                .max_height(list_height)
                .show(ui, |ui| {
                    ui.add_space(6.0);
                    ui.label(caption("CORE BUILD"));
                    for (idx, &id) in build.core_items.iter().enumerate() {
                        ui.label(styled(
                            format!("{}. {}", idx + 1, items::item_name(id)),
                            SIZE_BODY,
                            TEXT,
                        ));
                    }
                    ui.add_space(6.0);
                    ui.label(caption("SITUATIONAL"));
                    for &id in &build.situational_items {
                        ui.label(styled(items::item_name(id), SIZE_BODY, TEXT_DIM));
                    }
                });
            ui.add_space(6.0);
            ui.horizontal(|ui| {
                ui.label(caption("SKILL ORDER"));
                ui.label(styled(&build.skill_priority, SIZE_BODY, TEXT));
            });
            ui.add_space(2.0);
            if hud_button(ui, "Sync build to League shop", false).clicked() {
                export = true;
            }
            if LIVE_COACH_ENABLED && state.effective_live_coaching_enabled() {
                ui.label(styled(&build.tip, SIZE_SMALL, LABEL));
            }
        });
    });
    interactive_rects_out.push(resp.response.rect);
    remember_drag(
        &mut state.settings.hud_positions,
        &mut state.pending_actions.updated_positions,
        "build",
        &resp.response,
    );
    if close {
        state.show_build_panel = false;
    }
    if export {
        let item_set = builds::champion_item_set(champ, &build).to_json();
        state.pending_actions.export_item_set = Some(item_set);
        state.pending_actions.notice =
            Some("Sending recommended build to League shop…".to_string());
    }
}

fn render_timers_drawer(
    ctx: &egui::Context,
    area: Rect,
    slot: Rect,
    state: &mut OverlayRenderState,
    interactive_rects_out: &mut Vec<Rect>,
) {
    let now = state.clock_secs as f64;
    let id = Id::unique("riftcore-overlay-timers");
    let size = measured_size(ctx, id, Vec2::new(354.0, 260.0));
    let (pos, bottom_limit) = drawer_place(state, "timers", area, slot, size);
    let mut copy_callout = false;
    let mut close = false;
    let area_builder = overlay_area(id)
        .current_pos(pos)
        .movable(state.settings.hud_edit_layout);
    let resp = show_settled(ctx, id, area_builder, |ui| {
        panel_frame(state.settings.opacity).show(ui, |ui| {
            ui.set_width(330.0);
            ui.horizontal(|ui| {
                ui.label(caption("TIMERS"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    close = close_button(ui).clicked();
                    if hud_button(ui, "Copy call-out", false).clicked() {
                        copy_callout = true;
                    }
                });
            });
            ui.add_space(2.0);
            ui.horizontal(|ui| {
                if state.settings.hud_manual_camp_timers
                    && hud_button(ui, "Camps", state.timer_tab == OverlayTimerTab::Camps).clicked()
                {
                    state.timer_tab = OverlayTimerTab::Camps;
                }
                if state.settings.hud_objective_timers
                    && hud_button(
                        ui,
                        "Objectives",
                        state.timer_tab == OverlayTimerTab::Objectives,
                    )
                    .clicked()
                {
                    state.timer_tab = OverlayTimerTab::Objectives;
                }
            });
            ui.separator();
            // The list scrolls inside what is left of the drawer's slot.
            let max_height = (bottom_limit - ui.cursor().top() - 12.0).clamp(80.0, 360.0);
            ScrollArea::vertical()
                .id_salt("riftcore-overlay-timer-list")
                .max_height(max_height)
                .show(ui, |ui| match state.timer_tab {
                    OverlayTimerTab::Camps if state.settings.hud_manual_camp_timers => {
                        render_manual_camp_timers(ui, &mut state.manual_timers, now);
                    }
                    OverlayTimerTab::Objectives if state.settings.hud_objective_timers => {
                        if let Some(live) = state.live_game.as_ref() {
                            let timers = live.objective_timers_at(now);
                            if timers.is_empty() {
                                ui.label(styled(
                                    "Objective timers activate on Summoner's Rift.",
                                    SIZE_BODY,
                                    TEXT_DIM,
                                ));
                            } else {
                                objective_rows(ui, &timers, 1.1);
                            }
                        }
                    }
                    _ => {
                        ui.label(styled(
                            "Turn on camp or objective timers in the Overlay settings.",
                            SIZE_BODY,
                            TEXT_DIM,
                        ));
                    }
                });
        });
    });
    interactive_rects_out.push(resp.response.rect);
    remember_drag(
        &mut state.settings.hud_positions,
        &mut state.pending_actions.updated_positions,
        "timers",
        &resp.response,
    );
    if close {
        state.show_timers_panel = false;
    }
    if copy_callout {
        // (seconds left, text), soonest first.
        let mut callouts = Vec::new();
        if let Some(live) = state.live_game.as_ref() {
            for timer in live.objective_timers_at(now) {
                callouts.push((
                    timer.remaining_secs,
                    format!(
                        "{} {}",
                        timer.label.to_ascii_lowercase(),
                        timer.formatted_remaining()
                    ),
                ));
            }
        }
        for (camp, key) in [
            ("blue", "jungle-camp-blue-buff"),
            ("red", "jungle-camp-red-buff"),
        ] {
            let left = timer_left(&state.manual_timers, key, now);
            if left > 0 {
                // Call out the game time the camp respawns at.
                callouts.push((left, format!("{camp} {}", format_clock(now as u64 + left))));
            }
        }
        callouts.sort_by_key(|(left, _)| *left);
        let message = if callouts.is_empty() {
            "[RiftCore] No active timers".to_string()
        } else {
            let texts: Vec<_> = callouts.into_iter().map(|(_, text)| text).collect();
            format!("[RiftCore] {}", texts.join(" | "))
        };
        ctx.copy_text(message.clone());
        state.pending_actions.copy_clipboard = Some(message);
        state.pending_actions.notice = Some("Timer call-out copied to clipboard".to_string());
    }
}

fn render_manual_camp_timers(ui: &mut egui::Ui, timers: &mut HashMap<String, f64>, now: f64) {
    for (camp, duration, key, remaining) in manual_camp_rows(timers, now) {
        row(ui, 24.0, 8.0, |ui| {
            let running = remaining > 0;
            cell(
                ui,
                120.0,
                styled(camp, SIZE_BODY, if running { TEXT } else { TEXT_DIM }),
            );
            // A respawning camp reads in white; an idle one offers to start its timer.
            let label = if running {
                RichText::new(format!("Respawns {} · Reset", format_clock(remaining))).color(TEXT)
            } else {
                RichText::new(format!("Start {}", format_clock(duration)))
            };
            if ui
                .add_sized([190.0, 24.0], egui::Button::new(label.size(SIZE_BODY)))
                .clicked()
            {
                if running {
                    timers.remove(&key);
                } else {
                    timers.insert(key, now + duration as f64);
                }
            }
        });
    }
}

/// Manual camp rows `(camp, respawn secs, timer key, secs left)`: respawning camps first,
/// soonest first, then the idle camps in map order.
fn manual_camp_rows(
    timers: &HashMap<String, f64>,
    now: f64,
) -> Vec<(&'static str, u64, String, u64)> {
    // The player's own camps, and the scuttle crab of each river (shown at its spot on the map).
    const CAMPS: [(&str, u64); 8] = [
        ("BLUE BUFF", 300),
        ("GROMP", 135),
        ("WOLVES", 135),
        ("RAPTORS", 135),
        ("RED BUFF", 300),
        ("KRUGS", 135),
        ("SCUTTLE TOP", 150),
        ("SCUTTLE BOT", 150),
    ];
    let mut rows: Vec<_> = CAMPS
        .into_iter()
        .map(|(camp, duration)| {
            let key = camp_timer_key(camp);
            let remaining = timer_left(timers, &key, now);
            (camp, duration, key, remaining)
        })
        .collect();
    rows.sort_by_key(|row| soonest_first(row.3));
    rows
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::overlay::hud_modes::hud_pixels_per_point;
    use serde_json::json;

    /// A busy late-game snapshot: big numbers, full inventory, four allies.
    fn busy_game(mode: &str, map: u32) -> LiveGameState {
        let item = |id: u32, slot: i32, name: &str| json!({ "itemID": id, "slot": slot, "count": 1, "displayName": name });
        let player = |name: &str, champ: &str, team: &str, role: &str| {
            json!({ "summonerName": name, "championName": champ, "team": team,
                    "position": role, "scores": { "kills": 9 } })
        };
        LiveGameState::from_allgamedata(&json!({
            "gameData": { "gameTime": 1985.4, "gameMode": mode, "mapNumber": map },
            "activePlayer": {
                "summonerName": "PlayerOne", "championName": "Ahri", "level": 18,
                "currentGold": 12345.0,
                "abilities": { "Q": {"abilityLevel": 5}, "W": {"abilityLevel": 5},
                               "E": {"abilityLevel": 5}, "R": {"abilityLevel": 2} },
                "scores": { "kills": 25, "deaths": 15, "assists": 30, "creepScore": 450,
                            "wardScore": 88.0 },
                "items": [
                    item(6655, 0, "Luden's Companion"), item(3089, 1, "Rabadon's Deathcap"),
                    item(3157, 2, "Zhonya's Hourglass"), item(3135, 3, "Void Staff"),
                    item(3165, 4, "Morellonomicon"), item(3020, 5, "Sorcerer's Shoes"),
                    item(2003, 6, "Health Potion")
                ]
            },
            "allPlayers": [
                player("PlayerOne", "Ahri", "ORDER", "MIDDLE"),
                player("A1", "Aurelion Sol", "ORDER", "TOP"),
                player("A2", "Nunu & Willump", "ORDER", "JUNGLE"),
                player("A3", "Miss Fortune", "ORDER", "BOTTOM"),
                player("A4", "Nautilus", "ORDER", "UTILITY"),
                player("E1", "Garen", "CHAOS", "TOP")
            ],
            "events": { "Events": [
                { "EventName": "DragonKill", "EventTime": 1500.0, "DragonType": "Fire" }
            ] }
        }))
        .expect("valid payload")
    }

    /// Nine scouted players with long names and a full set of tags (the widest cards).
    fn scout_cards() -> Vec<ScoutCard> {
        use crate::domain::scouting::{ScoutTag, ScoutTarget};
        (0..9)
            .map(|i| {
                let target = ScoutTarget {
                    riot_id: format!("AVeryLongName{i}#EUW"),
                    champion_name: "Nunu & Willump".into(),
                    champion_id: 20,
                    position: "JUNGLE".into(),
                    ally: i < 4,
                };
                let mut card = ScoutCard::failed(&target, "");
                card.error = (i == 8).then(|| "Riot API rate limit reached".to_string());
                card.rank = "Grandmaster 1234 LP (Flex)".into();
                card.ranked_record = Some((120, 98));
                card.mastery_points = Some(1_234_567);
                card.recent_games = 4;
                card.champ_games = 3;
                card.recent_kda = Some(4.25);
                card.tags = [
                    ("Nunu & Willump main", TagTone::Good),
                    ("Autofilled (Support main)", TagTone::Bad),
                    ("3 win streak", TagTone::Good),
                    ("High team damage", TagTone::Good),
                    ("New to this tier", TagTone::Neutral),
                ]
                .map(|(text, tone)| ScoutTag {
                    text: text.into(),
                    tone,
                })
                .to_vec();
                card
            })
            .collect()
    }

    /// Renders one HUD frame headlessly on a `screen` (points) at `ppp` and returns the
    /// interactive rects `render_overlay_ui` reports.
    fn frame(
        ctx: &egui::Context,
        state: &mut OverlayRenderState,
        screen: Vec2,
        ppp: f32,
    ) -> Vec<Rect> {
        let mut raw = egui::RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, screen)),
            ..Default::default()
        };
        if let Some(viewport) = raw.viewports.get_mut(&egui::ViewportId::ROOT) {
            viewport.native_pixels_per_point = Some(ppp);
        }
        let mut rects = Vec::new();
        ctx.run_ui(raw, |ui| render_overlay_ui(ui, state, &mut rects))
            .drop_without_applying_deltas();
        rects
    }

    fn overlaps(a: Rect, b: Rect) -> bool {
        a.shrink(0.5).intersects(b.shrink(0.5))
    }

    /// Game resolutions with Windows scaling (DPI).
    const DISPLAYS: [([i32; 2], u32); 9] = [
        ([1280, 720], 96),
        ([1600, 900], 120),
        ([1920, 1080], 96),
        ([1920, 1080], 144),
        ([1920, 1080], 192),
        ([2560, 1440], 120),
        ([2560, 1440], 192),
        ([3840, 2160], 144),
        ([3840, 2160], 192),
    ];

    /// Integrated HUD canvas (points): the game minus the 1 px inset, at the HUD's scale.
    fn canvas(display: ([i32; 2], u32)) -> (Vec2, f32) {
        let ([w, h], dpi) = display;
        let ppp = hud_pixels_per_point(dpi, [w, h]);
        (Vec2::new((w - 1) as f32 / ppp, (h - 1) as f32 / ppp), ppp)
    }

    /// Panels a style shows with every panel reported (edit mode) and no drawer open.
    fn expected_panels(mode: HudPresentationMode, game: &str) -> usize {
        let sr = game == "CLASSIC";
        // Ally ults, benchmark and toolbar in every style; relics in ARAM; the objectives
        // dock on the Rift unless the tactical card lists the timers itself.
        let shared = 3 + usize::from(!sr) + usize::from(sr && mode != HudPresentationMode::Card);
        match mode {
            // Scoreboard and player panel.
            HudPresentationMode::Integrated => shared + 2,
            // The bar, pill or card.
            _ => shared + 1,
        }
    }

    #[test]
    fn every_style_shows_every_overlay_clear_of_each_other_and_league_hud() {
        const MODES: [HudPresentationMode; 4] = [
            HudPresentationMode::Integrated,
            HudPresentationMode::Bar,
            HudPresentationMode::Pill,
            HudPresentationMode::Card,
        ];
        for display in DISPLAYS {
            let (size, ppp) = canvas(display);
            let screen = Rect::from_min_size(Pos2::ZERO, size);
            for mode in MODES {
                // (game mode, minimap flipped, drawer, largest map). Augment cards (drawer 1)
                // open only in ARAM Mayhem ("KIWI").
                for (game, flip, drawer, big_map) in [
                    ("CLASSIC", false, 0, false),
                    ("KIWI", false, 1, false),
                    ("CLASSIC", false, 2, false),
                    ("CLASSIC", false, 3, false),
                    ("CLASSIC", false, 4, false),
                    ("CLASSIC", false, 5, false),
                    ("CLASSIC", true, 0, false),
                    ("CLASSIC", true, 3, false),
                    ("CLASSIC", true, 4, false),
                    ("ARAM", false, 0, false),
                    ("ARAM", false, 4, false),
                    ("KIWI", true, 1, false),
                    ("ARAM", true, 5, false),
                    // Largest map scale and dock size the settings sliders allow.
                    ("CLASSIC", false, 0, true),
                    ("CLASSIC", true, 0, true),
                    ("CLASSIC", false, 3, true),
                    ("CLASSIC", false, 5, true),
                ] {
                    let mut state = OverlayRenderState::default();
                    let map = if game == "CLASSIC" { 11 } else { 12 };
                    state.apply_live_game(Some(busy_game(game, map)));
                    // Edit mode reports every panel as interactive; passthrough off shows the
                    // widest toolbar.
                    state.settings.hud_mode = mode;
                    state.settings.hud_edit_layout = true;
                    state.settings.hud_minimap_flip = flip;
                    if big_map {
                        state.settings.hud_minimap_scale = 3.0;
                        state.settings.hud_minimap_zoom = 1.35;
                    }
                    state.passthrough_active = false;
                    state.show_mayhem_cards = drawer == 1;
                    state.show_build_panel = drawer == 2;
                    state.show_timers_panel = drawer == 3;
                    state.show_gold_panel = drawer == 4;
                    state.show_scout_panel = drawer == 5;
                    // With the gold drawer, input is also forced to the game: the toolbar
                    // then shows the "Alt + Shift + ~ for input" hint (its widest form).
                    state.force_passthrough = drawer == 4;
                    state.scouting = scout_cards();
                    let ctx = egui::Context::default();
                    let first = frame(&ctx, &mut state, size, ppp);
                    let rects = frame(&ctx, &mut state, size, ppp);
                    let tag = format!(
                        "{display:?} {mode:?} {game} flip={flip} drawer={drawer} big_map={big_map}"
                    );
                    assert_eq!(first, rects, "first frame already final: {tag}");
                    // In edit layout the first rect is the minimap outline the user lines up
                    // with League's minimap; the panels follow.
                    let outline =
                        minimap_calibration_rect(minimap_square(screen, &state.settings), flip);
                    let close = |a: Rect| {
                        (a.min - outline.min).length() < 0.5 && (a.max - outline.max).length() < 0.5
                    };
                    assert!(rects.first().is_some_and(|r| close(*r)), "{tag}: {rects:?}");
                    let rects = &rects[1..];
                    let panels = expected_panels(mode, game) + usize::from(drawer > 0);
                    assert_eq!(rects.len(), panels, "{tag}: {rects:?}");

                    let zones = [
                        ("ability bar", league_ability_bar_zone(screen)),
                        (
                            "minimap",
                            league_minimap_frame(screen, minimap_square(screen, &state.settings)),
                        ),
                        ("chat", league_chat_zone(screen, flip)),
                    ];
                    for (i, rect) in rects.iter().enumerate() {
                        assert!(
                            screen.expand(0.5).contains_rect(*rect),
                            "{tag}: {rect:?} off screen"
                        );
                        for (name, zone) in zones {
                            assert!(
                                !overlaps(*rect, zone),
                                "{tag}: {rect:?} covers League's {name} {zone:?}"
                            );
                        }
                        for other in &rects[i + 1..] {
                            assert!(
                                !overlaps(*rect, *other),
                                "{tag}: {rect:?} overlaps {other:?}"
                            );
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn aram_mayhem_gets_the_same_panels_as_aram() {
        let (size, ppp) = canvas(([1920, 1080], 96));
        let rects_for = |mode: &str| {
            let mut state = OverlayRenderState::default();
            state.apply_live_game(Some(busy_game(mode, 12)));
            state.settings.hud_edit_layout = true;
            state.passthrough_active = false;
            let ctx = egui::Context::default();
            frame(&ctx, &mut state, size, ppp);
            frame(&ctx, &mut state, size, ppp)
        };
        let aram = rects_for("ARAM");
        // The minimap outline (edit layout), scoreboard, ally ults, player panel, benchmark,
        // the health relics and the toolbar.
        assert_eq!(aram.len(), 7, "{aram:?}");
        // ARAM Mayhem reports gameMode "KIWI"; only its toolbar differs (the cards button).
        let kiwi = rects_for("KIWI");
        assert_eq!(kiwi.len(), aram.len());
        assert_eq!(kiwi[..kiwi.len() - 1], aram[..aram.len() - 1]);
    }

    #[test]
    fn augment_cards_open_only_in_aram_mayhem_and_arena() {
        let (size, ppp) = canvas(([1920, 1080], 96));
        for mode in [
            HudPresentationMode::Integrated,
            HudPresentationMode::Bar,
            HudPresentationMode::Pill,
            HudPresentationMode::Card,
        ] {
            for (game, map, allowed) in [
                ("CLASSIC", 11, false),
                ("ARAM", 12, false),
                ("URF", 11, false),
                ("KIWI", 12, true),
                ("CHERRY", 30, true),
            ] {
                let mut state = OverlayRenderState::default();
                state.apply_live_game(Some(busy_game(game, map)));
                state.settings.hud_mode = mode;
                // The app asked for the cards (e.g. a stray click on an old CARDS button).
                state.show_mayhem_cards = true;
                let ctx = egui::Context::default();
                frame(&ctx, &mut state, size, ppp);
                frame(&ctx, &mut state, size, ppp);
                assert_eq!(state.show_mayhem_cards, allowed, "{mode:?} {game}");
                let shown = ctx
                    .memory(|mem| mem.area_rect(Id::unique("riftcore-overlay-mayhem-cards")))
                    .is_some();
                assert_eq!(shown, allowed, "{mode:?} {game}");
            }
        }
    }

    #[test]
    fn saved_positions_stay_on_screen_after_a_resolution_change() {
        let (size, ppp) = canvas(([1280, 720], 96));
        let screen = Rect::from_min_size(Pos2::ZERO, size);
        for saved in [[3200.0, 1900.0], [-400.0, -250.0], [1200.0, 700.0]] {
            let mut state = OverlayRenderState::default();
            state.apply_live_game(Some(busy_game("CLASSIC", 11)));
            state.settings.hud_edit_layout = true;
            for key in [
                "scoreboard",
                "objectives",
                "player",
                "toolbar",
                "build",
                "timers",
                "benchmark",
                "gold",
                "scout",
            ] {
                state.settings.hud_positions.insert(key.to_string(), saved);
            }
            state.scouting = scout_cards();
            for drawer in [2, 3, 4, 5] {
                state.show_build_panel = drawer == 2;
                state.show_timers_panel = drawer == 3;
                state.show_gold_panel = drawer == 4;
                state.show_scout_panel = drawer == 5;
                let ctx = egui::Context::default();
                frame(&ctx, &mut state, size, ppp);
                let rects = frame(&ctx, &mut state, size, ppp);
                // Six panels, the drawer and the minimap outline (edit layout).
                assert_eq!(rects.len(), 8, "{saved:?} drawer={drawer}");
                for rect in rects {
                    assert!(
                        screen.expand(0.5).contains_rect(rect),
                        "{saved:?}: {rect:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn manual_timers_follow_the_game_clock_and_list_soonest_first() {
        let mut timers = HashMap::new();
        timers.insert("jungle-camp-krugs".to_string(), 600.0 + 135.0);
        timers.insert("jungle-camp-blue-buff".to_string(), 540.0 + 300.0);
        let rows = |timers: &HashMap<String, f64>, now: f64| {
            manual_camp_rows(timers, now)
                .into_iter()
                .map(|(camp, _, _, left)| (camp, left))
                .collect::<Vec<_>>()
        };
        let at_600 = rows(&timers, 600.0);
        assert_eq!(at_600[..2], [("KRUGS", 135), ("BLUE BUFF", 240)]);
        // Idle camps follow in map order.
        let idle: Vec<_> = at_600[2..].iter().map(|row| row.0).collect();
        assert_eq!(
            idle,
            [
                "GROMP",
                "WOLVES",
                "RAPTORS",
                "RED BUFF",
                "SCUTTLE TOP",
                "SCUTTLE BOT"
            ]
        );
        // Last second reads 00:01; at respawn the camp is idle again (never negative).
        assert_eq!(rows(&timers, 734.0)[0], ("KRUGS", 1));
        assert_eq!(rows(&timers, 735.0)[0], ("BLUE BUFF", 105));
        assert!(rows(&timers, 5000.0).iter().all(|row| row.1 == 0));
        assert_eq!(timer_left(&timers, "jungle-camp-krugs", f64::NAN), 0);

        // The panels drop finished timers and count on the HUD's game clock.
        let mut state = OverlayRenderState::default();
        state.apply_live_game(Some(busy_game("CLASSIC", 11)));
        state.manual_timers = timers;
        state
            .manual_timers
            .insert("ally-ult-A1".to_string(), 1985.0 + 40.0);
        let ctx = egui::Context::default();
        frame(&ctx, &mut state, Vec2::new(1919.0, 1079.0), 1.0);
        assert_eq!(state.clock_secs, 1985);
        assert_eq!(
            state.manual_timers.len(),
            1,
            "finished camp timers are dropped"
        );
        assert_eq!(timer_left(&state.manual_timers, "ally-ult-A1", 1985.0), 40);
    }
}
