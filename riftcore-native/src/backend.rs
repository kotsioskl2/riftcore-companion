use reqwest::{Client, Method};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::mpsc::{self, Receiver, Sender};
use std::thread;
use std::time::{Duration, Instant};

#[derive(Clone, Debug, Serialize, Deserialize)]
#[serde(default, rename_all = "camelCase")]
pub struct AppSettings {
    pub auto_accept: bool,
    pub auto_import_runes: bool,
    pub auto_import_spells: bool,
    pub auto_import_item_sets: bool,
    pub flash_slot_preference: String,
    pub sound_alerts: bool,
    pub always_on_top: bool,
    pub close_to_tray: bool,
    pub close_confirmation_seen: bool,
    pub theme: String,
    pub font_family: String,
    pub first_run_tour_seen: bool,
    pub last_seen_version: String,
    pub riot_region: String,
    pub riot_api_key: String,
    pub hud_gold_lead: bool,
    pub hud_cs_benchmark: bool,
    pub hud_objective_timers: bool,
    pub hud_ally_ult_timers: bool,
    pub hud_enemy_spell_timers: bool,
    pub hud_manual_camp_timers: bool,
    pub hud_skill_order: bool,
    pub hud_item_goal: bool,
    pub hud_trinket_reminder: bool,
    pub hud_mayhem_cards: bool,
    pub hud_jungle_pathing: bool,
    pub hud_map_objective_pins: bool,
    pub hud_map_route_pins: bool,
    pub hud_map_ward_pins: bool,
    pub jungle_start_buff: String,
    pub hud_aram_health_timers: bool,
    pub hud_benchmark: bool,
    pub hud_item_value_diff: bool,
    pub hud_loading_scout: bool,
    pub hud_mode: String,
    pub hud_minimap_scale: f32,
    pub hud_minimap_flip: bool,
    pub hud_minimap_zoom: f32,
    pub hud_minimap_nudge_x: f32,
    pub hud_minimap_nudge_y: f32,
    pub hud_edit_layout: bool,
    pub hud_preview_mode: bool,
    pub hud_auto_borderless: bool,
    pub hud_positions: HashMap<String, [f32; 2]>,
    pub favorite_champions: Vec<u32>,
    pub champion_pool: HashMap<String, Vec<u32>>,
    pub tft_board: Vec<String>,
}

impl Default for AppSettings {
    fn default() -> Self {
        Self {
            auto_accept: true,
            auto_import_runes: true,
            auto_import_spells: true,
            auto_import_item_sets: true,
            flash_slot_preference: "F".to_string(),
            sound_alerts: true,
            always_on_top: false,
            close_to_tray: true,
            close_confirmation_seen: false,
            theme: "hextech".to_string(),
            font_family: "plus-jakarta".to_string(),
            first_run_tour_seen: false,
            last_seen_version: String::new(),
            riot_region: "eun1".to_string(),
            riot_api_key: String::new(),
            hud_gold_lead: true,
            hud_cs_benchmark: true,
            hud_objective_timers: true,
            hud_ally_ult_timers: true,
            hud_enemy_spell_timers: true,
            hud_manual_camp_timers: true,
            hud_skill_order: true,
            hud_item_goal: true,
            hud_trinket_reminder: true,
            hud_mayhem_cards: true,
            hud_jungle_pathing: true,
            hud_map_objective_pins: true,
            hud_map_route_pins: true,
            hud_map_ward_pins: false,
            jungle_start_buff: "red".to_string(),
            hud_aram_health_timers: true,
            hud_benchmark: true,
            hud_item_value_diff: true,
            hud_loading_scout: true,
            hud_mode: "integrated".to_string(),
            hud_minimap_scale: 2.16,
            hud_minimap_flip: false,
            hud_minimap_zoom: 1.0,
            hud_minimap_nudge_x: 0.0,
            hud_minimap_nudge_y: 0.0,
            hud_edit_layout: false,
            hud_preview_mode: false,
            hud_auto_borderless: false,
            hud_positions: HashMap::new(),
            favorite_champions: Vec::new(),
            champion_pool: HashMap::from([
                ("TOP".to_string(), vec![266, 122, 24]),
                ("JUNGLE".to_string(), vec![64, 254, 121]),
                ("MID".to_string(), vec![103, 238, 517]),
                ("ADC".to_string(), vec![222, 51, 67]),
                ("SUPPORT".to_string(), vec![412, 53, 99]),
            ]),
            tft_board: vec![String::new(); 28],
        }
    }
}

#[derive(Clone, Debug, Default)]
pub struct CoreSnapshot {
    pub connected: bool,
    pub riot_client_open: bool,
    pub phase: String,
    pub summoner: Option<Value>,
    pub ranked: Option<Value>,
    pub match_history: Option<Value>,
    pub champ_select: Option<Value>,
    pub ready_check: Option<Value>,
    pub live_game: Option<Value>,
    pub riot_lookup: Option<Value>,
    pub riot_api_status: Option<String>,
    pub latest_release: Option<Value>,
    pub update_status: Option<String>,
    pub notice: Option<String>,
    /// `[General] WindowMode` from League's game.cfg (0 = exclusive Fullscreen).
    pub league_window_mode: Option<u8>,
    /// Windows settings that hide the HUD over League's Fullscreen (checked while League is
    /// set to Fullscreen).
    pub fullscreen_blockers: riftcore_native::platform::fullscreen::FullscreenBlockers,
    /// Windows 11's "Optimizations for windowed games" (Borderless as fast as Fullscreen).
    pub windowed_optimizations: riftcore_native::platform::fullscreen::WindowedGameOptimizations,
    pub last_updated: Option<Instant>,
}

#[derive(Debug)]
pub enum CoreCommand {
    SetAutoAccept(bool),
    AcceptMatch,
    ImportSpells {
        spell1: i64,
        spell2: i64,
    },
    ImportRunes(Value),
    ExportItemSet(Value),
    LookupRiotId {
        riot_id: String,
        region: String,
        api_key: String,
    },
    ValidateRiotApiKey {
        region: String,
        api_key: String,
    },
    CheckUpdates,
    InstallUpdate,
    LaunchLeague,
    SetLeagueWindowMode(u8),
    /// Turns Windows' fullscreen optimizations back on for League (current user's setting).
    EnableFullscreenOptimizations,
    /// Turns on Windows 11's "Optimizations for windowed games" for the current user.
    EnableWindowedGameOptimizations,
    SetAutoBorderless(bool),
    Refresh,
}

#[derive(Clone, Debug)]
struct LcuCredentials {
    port: String,
    token: String,
    install_dir: Option<PathBuf>,
}

pub fn start_core(ctx: eframe::egui::Context) -> (Receiver<CoreSnapshot>, Sender<CoreCommand>) {
    let (snapshot_tx, snapshot_rx) = mpsc::channel();
    let (command_tx, command_rx) = mpsc::channel();

    thread::Builder::new()
        .name("riftcore-client-monitor".to_string())
        .spawn(move || {
            let runtime = match tokio::runtime::Builder::new_current_thread()
                .enable_all()
                .build()
            {
                Ok(runtime) => runtime,
                Err(error) => {
                    let _ = snapshot_tx.send(CoreSnapshot {
                        notice: Some(format!(
                            "Unable to start the League connection service: {error}"
                        )),
                        ..Default::default()
                    });
                    return;
                }
            };
            let client = match Client::builder()
                .danger_accept_invalid_certs(true)
                .connect_timeout(Duration::from_millis(500))
                .timeout(Duration::from_millis(1200))
                .user_agent("RiftCore Companion")
                .build()
            {
                Ok(client) => client,
                Err(error) => {
                    let _ = snapshot_tx.send(CoreSnapshot {
                        notice: Some(format!(
                            "Unable to initialize the League connection: {error}"
                        )),
                        ..Default::default()
                    });
                    return;
                }
            };
            let riot_client = match Client::builder()
                .connect_timeout(Duration::from_secs(4))
                .timeout(Duration::from_secs(8))
                .user_agent(format!("RiftCore Companion/{}", env!("CARGO_PKG_VERSION")))
                .build()
            {
                Ok(client) => client,
                Err(error) => {
                    let _ = snapshot_tx.send(CoreSnapshot {
                        notice: Some(format!("Unable to initialize Riot API access: {error}")),
                        ..Default::default()
                    });
                    return;
                }
            };

            let mut snapshot = CoreSnapshot::default();
            let mut credentials: Option<LcuCredentials> = None;
            let mut auto_accept = true;
            let mut auto_borderless = false;
            let mut auto_borderless_failed = false;
            let mut refresh_credentials = Instant::now() - Duration::from_secs(10);
            let mut refresh_profile = Instant::now() - Duration::from_secs(10);
            let mut refresh_history = Instant::now() - Duration::from_secs(60);
            let mut refresh_live = Instant::now() - Duration::from_secs(10);
            let mut refresh_champ_select = Instant::now() - Duration::from_secs(10);
            let mut refresh_ready = Instant::now() - Duration::from_secs(10);
            let mut did_auto_accept = false;

            loop {
                while let Ok(command) = command_rx.try_recv() {
                    match command {
                        CoreCommand::SetAutoAccept(enabled) => auto_accept = enabled,
                        CoreCommand::SetAutoBorderless(enabled) => {
                            auto_borderless = enabled;
                            auto_borderless_failed = false;
                        }
                        CoreCommand::Refresh => {
                            refresh_credentials = Instant::now() - Duration::from_secs(10);
                            refresh_profile = Instant::now() - Duration::from_secs(10);
                        }
                        CoreCommand::AcceptMatch => {
                            snapshot.notice = Some(match credentials.as_ref() {
                                Some(creds) => runtime.block_on(accept_match(&client, creds)),
                                None => "League Client is not connected".to_string(),
                            });
                        }
                        CoreCommand::ImportSpells { spell1, spell2 } => {
                            snapshot.notice = Some(match credentials.as_ref() {
                                Some(creds) => {
                                    runtime.block_on(import_spells(&client, creds, spell1, spell2))
                                }
                                None => "League Client is not connected".to_string(),
                            });
                        }
                        CoreCommand::ImportRunes(page) => {
                            snapshot.notice = Some(match credentials.as_ref() {
                                Some(creds) => runtime.block_on(import_runes(&client, creds, page)),
                                None => "League Client is not connected".to_string(),
                            });
                        }
                        CoreCommand::ExportItemSet(item_set) => {
                            snapshot.notice = Some(match credentials.as_ref() {
                                Some(creds) => {
                                    runtime.block_on(export_item_set(&client, creds, item_set))
                                }
                                None => "League Client is not connected".to_string(),
                            });
                        }
                        CoreCommand::LookupRiotId { riot_id, region, api_key } => {
                            snapshot.riot_lookup = None;
                            snapshot.notice = Some(format!("Looking up {riot_id} through Riot API…"));
                            let _ = snapshot_tx.send(snapshot.clone());
                            snapshot.riot_lookup = Some(match runtime.block_on(lookup_riot_account(
                                &riot_client, &riot_id, &region, &api_key,
                            )) {
                                Ok(data) => data,
                                Err(error) => serde_json::json!({ "error": error }),
                            });
                            snapshot.notice = snapshot.riot_lookup.as_ref()
                                .and_then(|result| result.get("error"))
                                .and_then(Value::as_str)
                                .map(str::to_owned)
                                .or_else(|| Some("Riot account lookup complete".to_string()));
                        }
                        CoreCommand::ValidateRiotApiKey { region, api_key } => {
                            snapshot.riot_api_status = Some(runtime.block_on(validate_riot_key(
                                &riot_client, &region, &api_key,
                            )));
                        }
                        CoreCommand::CheckUpdates => {
                            snapshot.update_status = Some("Checking GitHub Releases…".to_string());
                            let _ = snapshot_tx.send(snapshot.clone());
                            match runtime.block_on(fetch_latest_release(&riot_client)) {
                                Ok(release) => {
                                    let latest = release.get("tag_name").and_then(Value::as_str).unwrap_or("unknown");
                                    let current = env!("CARGO_PKG_VERSION");
                                    snapshot.update_status = Some(if is_newer_version(latest, current) {
                                        if release_asset(&release, "RiftCore.exe").is_some() {
                                            format!("RiftCore {latest} is available")
                                        } else {
                                            format!("RiftCore {latest} is available; download setup from the release page")
                                        }
                                    } else {
                                        format!("You have the latest release ({current})")
                                    });
                                    snapshot.latest_release = Some(release);
                                }
                                Err(error) => {
                                    snapshot.update_status = Some(error.clone());
                                    snapshot.latest_release = Some(serde_json::json!({ "error": error }));
                                }
                            }
                        }
                        CoreCommand::InstallUpdate => {
                            snapshot.update_status = Some("Downloading update package…".to_string());
                            let _ = snapshot_tx.send(snapshot.clone());
                            let result = match snapshot.latest_release.as_ref() {
                                Some(release) => runtime.block_on(download_and_prepare_update(
                                    &riot_client,
                                    release,
                                )),
                                None => Err("Check for updates before installing".to_string()),
                            };
                            snapshot.update_status = Some(match result {
                                Ok(()) => "Installing update and restarting…".to_string(),
                                Err(error) => error,
                            });
                        }
                        CoreCommand::LaunchLeague => {
                            snapshot.notice = Some(launch_league());
                        }
                        CoreCommand::SetLeagueWindowMode(mode) => {
                            let result = set_league_window_mode(mode, credentials.as_ref());
                            if result.is_ok() {
                                snapshot.league_window_mode = Some(mode);
                            }
                            snapshot.notice = Some(result.unwrap_or_else(|error| error));
                        }
                        CoreCommand::EnableFullscreenOptimizations => {
                            use riftcore_native::platform::fullscreen;
                            let blockers = fullscreen::detect();
                            snapshot.notice = Some(
                                match fullscreen::enable_league_optimizations(&blockers) {
                                    Ok(0) => "Nothing to change for your Windows user".to_string(),
                                    Ok(_) => "Fullscreen optimizations are back on for League. \
                                              They apply from your next match."
                                        .to_string(),
                                    Err(error) => format!("Could not change the setting: {error}"),
                                },
                            );
                            snapshot.fullscreen_blockers = fullscreen::detect();
                        }
                        CoreCommand::EnableWindowedGameOptimizations => {
                            use riftcore_native::platform::fullscreen;
                            snapshot.notice =
                                Some(match fullscreen::enable_windowed_game_optimizations() {
                                    Ok(()) => "Optimizations for windowed games are on. \
                                               Borderless games started from now on use them."
                                        .to_string(),
                                    Err(error) => format!("Could not change the setting: {error}"),
                                });
                            snapshot.windowed_optimizations =
                                fullscreen::windowed_game_optimizations();
                        }
                    }
                }

                if refresh_credentials.elapsed() >= Duration::from_secs(2) {
                    credentials = detect_league_client();
                    snapshot.connected = credentials.is_some();
                    snapshot.riot_client_open = is_riot_client_open();
                    refresh_credentials = Instant::now();
                    snapshot.league_window_mode = find_league_game_cfg(credentials.as_ref())
                        .and_then(|path| std::fs::read_to_string(path).ok())
                        .and_then(|cfg| read_window_mode_in_cfg(&cfg));
                    snapshot.windowed_optimizations = if snapshot.league_window_mode.is_some() {
                        riftcore_native::platform::fullscreen::windowed_game_optimizations()
                    } else {
                        Default::default()
                    };
                    snapshot.fullscreen_blockers = if snapshot.league_window_mode == Some(0) {
                        riftcore_native::platform::fullscreen::detect()
                    } else {
                        Default::default()
                    };
                    // League rewrites game.cfg while the game runs, so only fix it while closed.
                    if auto_borderless
                        && !auto_borderless_failed
                        && snapshot.league_window_mode == Some(0)
                        && find_process("League of Legends.exe").is_none()
                    {
                        snapshot.notice = Some(match set_league_window_mode(2, credentials.as_ref()) {
                            Ok(message) => {
                                snapshot.league_window_mode = Some(2);
                                format!("HUD auto-fix: {message}")
                            }
                            Err(error) => {
                                auto_borderless_failed = true;
                                format!("HUD auto-fix failed: {error}")
                            }
                        });
                    }
                    if credentials.is_none() {
                        snapshot.phase = "None".to_string();
                        snapshot.summoner = None;
                        snapshot.ranked = None;
                        snapshot.champ_select = None;
                        snapshot.ready_check = None;
                        snapshot.match_history = None;
                        snapshot.live_game = None;
                        did_auto_accept = false;
                    }
                }

                if let Some(creds) = credentials.as_ref() {
                    if let Some(phase) = runtime.block_on(get_json(
                        &client,
                        creds,
                        "/lol-gameflow/v1/gameflow-phase",
                    )) {
                        snapshot.phase = phase.as_str().unwrap_or("None").to_string();
                    }

                    if refresh_profile.elapsed() >= Duration::from_secs(12) {
                        snapshot.summoner = runtime.block_on(get_json(
                            &client,
                            creds,
                            "/lol-summoner/v1/current-summoner",
                        ));
                        snapshot.ranked = runtime.block_on(get_json(
                            &client,
                            creds,
                            "/lol-ranked/v1/current-ranked-stats",
                        ));
                        refresh_profile = Instant::now();
                    }

                    if refresh_history.elapsed() >= Duration::from_secs(45) {
                        if let Some(puuid) = snapshot.summoner.as_ref()
                            .and_then(|summoner| summoner.get("puuid"))
                            .and_then(Value::as_str)
                        {
                            let endpoint = format!(
                                "/lol-match-history/v1/products/lol/{puuid}/matches?begIndex=0&endIndex=10"
                            );
                            snapshot.match_history = runtime.block_on(get_json(&client, creds, &endpoint));
                        }
                        refresh_history = Instant::now();
                    }

                    if snapshot.phase == "ChampSelect"
                        && refresh_champ_select.elapsed() >= Duration::from_millis(800)
                    {
                        snapshot.champ_select = runtime.block_on(get_json(
                            &client,
                            creds,
                            "/lol-champ-select/v1/session",
                        ));
                        refresh_champ_select = Instant::now();
                    } else if snapshot.phase != "ChampSelect" {
                        snapshot.champ_select = None;
                        refresh_champ_select = Instant::now() - Duration::from_secs(10);
                    }

                    if snapshot.phase == "ReadyCheck"
                        && refresh_ready.elapsed() >= Duration::from_millis(700)
                    {
                        snapshot.ready_check = runtime.block_on(get_json(
                            &client,
                            creds,
                            "/lol-matchmaking/v1/ready-check",
                        ));
                        refresh_ready = Instant::now();
                        let awaiting_response = snapshot
                            .ready_check
                            .as_ref()
                            .map(|data| {
                                data.get("state").and_then(Value::as_str) == Some("InProgress")
                                    && data.get("playerResponse").and_then(Value::as_str)
                                        == Some("None")
                            })
                            .unwrap_or(false);
                        if awaiting_response && auto_accept && !did_auto_accept {
                            did_auto_accept = true;
                            snapshot.notice = Some(runtime.block_on(accept_match(&client, creds)));
                        } else if !awaiting_response {
                            did_auto_accept = false;
                        }
                    } else if snapshot.phase != "ReadyCheck" {
                        snapshot.ready_check = None;
                        refresh_ready = Instant::now() - Duration::from_secs(10);
                        did_auto_accept = false;
                    }
                }

                if refresh_live.elapsed() >= Duration::from_millis(900) {
                    snapshot.live_game = runtime.block_on(get_live_game(&client));
                    refresh_live = Instant::now();
                    if snapshot.live_game.is_some() {
                        snapshot.phase = "InProgress".to_string();
                    }
                }

                snapshot.last_updated = Some(Instant::now());
                let _ = snapshot_tx.send(snapshot.clone());
                ctx.request_repaint();
                thread::sleep(Duration::from_millis(220));
            }
        })
        .expect("failed to start the League client monitor");

    (snapshot_rx, command_tx)
}

async fn get_json(client: &Client, creds: &LcuCredentials, endpoint: &str) -> Option<Value> {
    let url = format!("https://127.0.0.1:{}{}", creds.port, endpoint);
    client
        .get(url)
        .basic_auth("riot", Some(&creds.token))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json::<Value>()
        .await
        .ok()
}

async fn lcu_request(
    client: &Client,
    creds: &LcuCredentials,
    method: Method,
    endpoint: &str,
    body: Option<Value>,
) -> Result<Value, String> {
    let url = format!("https://127.0.0.1:{}{}", creds.port, endpoint);
    let mut request = client
        .request(method, url)
        .basic_auth("riot", Some(&creds.token));
    if let Some(body) = body {
        request = request.json(&body);
    }
    let response = request.send().await.map_err(|error| error.to_string())?;
    let status = response.status();
    let text = response.text().await.map_err(|error| error.to_string())?;
    if !status.is_success() {
        return Err(format!("League Client returned HTTP {status}: {text}"));
    }
    Ok(serde_json::from_str(&text).unwrap_or(Value::Null))
}

async fn accept_match(client: &Client, creds: &LcuCredentials) -> String {
    match lcu_request(
        client,
        creds,
        Method::POST,
        "/lol-matchmaking/v1/ready-check/accept",
        Some(Value::Object(Default::default())),
    )
    .await
    {
        Ok(_) => "Match accepted".to_string(),
        Err(error) => format!("Could not accept the match: {error}"),
    }
}

async fn import_spells(
    client: &Client,
    creds: &LcuCredentials,
    spell1: i64,
    spell2: i64,
) -> String {
    let body = serde_json::json!({"spell1Id": spell1, "spell2Id": spell2});
    match lcu_request(
        client,
        creds,
        Method::PATCH,
        "/lol-champ-select/v1/session/my-selection",
        Some(body),
    )
    .await
    {
        Ok(_) => "Summoner spells sent to League Client".to_string(),
        Err(error) => format!("Could not set summoner spells: {error}"),
    }
}

async fn import_runes(client: &Client, creds: &LcuCredentials, mut page: Value) -> String {
    let pages_url = format!("https://127.0.0.1:{}/lol-perks/v1/pages", creds.port);
    let response = match client
        .get(&pages_url)
        .basic_auth("riot", Some(&creds.token))
        .send()
        .await
    {
        Ok(response) => response,
        Err(error) => return format!("Could not read rune pages from League Client: {error}"),
    };
    let status = response.status();
    let body = match response.text().await {
        Ok(body) => body,
        Err(error) => return format!("Could not read rune pages from League Client: {error}"),
    };
    if !status.is_success() {
        return format!("League Client returned HTTP {status} while reading rune pages: {body}");
    }
    let pages: Vec<Value> = match serde_json::from_str(&body) {
        Ok(pages) => pages,
        Err(error) => return format!("League Client returned invalid rune page data: {error}"),
    };
    // Only ever overwrite an editable page that RiftCore itself named.
    let target = pages.iter().find_map(|entry| {
        let owned = entry
            .get("isEditable")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let name = entry
            .get("name")
            .and_then(Value::as_str)
            .unwrap_or_default();
        if owned && name.to_lowercase().contains("riftcore") {
            entry.get("id").and_then(Value::as_i64)
        } else {
            None
        }
    });
    if let Some(object) = page.as_object_mut() {
        object.insert("current".to_string(), Value::Bool(true));
        object.remove("isActive");
        object.insert(
            "name".to_string(),
            Value::String("RiftCore Build".to_string()),
        );
    }

    let (result, page_id) = if let Some(id) = target {
        if let Some(object) = page.as_object_mut() {
            object.insert("id".to_string(), Value::from(id));
        }
        (
            lcu_request(
                client,
                creds,
                Method::PUT,
                &format!("/lol-perks/v1/pages/{id}"),
                Some(page.clone()),
            )
            .await,
            Some(id),
        )
    } else {
        let inventory =
            lcu_request(client, creds, Method::GET, "/lol-perks/v1/inventory", None).await;
        let owned = inventory
            .ok()
            .and_then(|inventory| inventory.get("ownedPageCount")?.as_u64());
        if rune_slots_full(&pages, owned) {
            return RUNE_PAGES_FULL.to_string();
        }
        (create_rune_page(client, creds, &mut page).await, None)
    };

    match result {
        Ok(created) => {
            let page_id = page_id.or_else(|| created.get("id").and_then(Value::as_i64));
            let Some(id) = page_id else {
                return "Rune page was saved, but League Client did not return its page ID"
                    .to_string();
            };
            match lcu_request(
                client,
                creds,
                Method::PUT,
                "/lol-perks/v1/currentpage",
                Some(Value::from(id)),
            )
            .await
            {
                Ok(_) => "Rune page imported and activated".to_string(),
                Err(error) => format!("Rune page saved, but League could not activate it: {error}"),
            }
        }
        Err(error) if target.is_none() => format!(
            "Could not create a rune page: {error}. If your pages are full, delete one or              rename one to 'RiftCore' and RiftCore will reuse it."
        ),
        Err(error) => format!("Could not import rune page: {error}"),
    }
}

const RUNE_PAGES_FULL: &str =
    "All rune pages are full — delete one or rename one to 'RiftCore' and RiftCore will reuse it.";

/// True when every rune page slot the account owns is already used by its own pages.
fn rune_slots_full(pages: &[Value], owned_page_count: Option<u64>) -> bool {
    let used = pages
        .iter()
        .filter(|page| page.get("isDeletable").and_then(Value::as_bool) == Some(true))
        .count() as u64;
    owned_page_count.is_some_and(|owned| used >= owned)
}

async fn export_item_set(client: &Client, creds: &LcuCredentials, item_set: Value) -> String {
    let summoner = match get_json(client, creds, "/lol-summoner/v1/current-summoner").await {
        Some(summoner) => summoner,
        None => return "League Client could not load the current summoner".to_string(),
    };
    let id = summoner
        .get("accountId")
        .or_else(|| summoner.get("summonerId"))
        .and_then(Value::as_u64)
        .map(|id| id.to_string());
    let Some(id) = id else {
        return "League Client did not provide an item set account ID".to_string();
    };
    let endpoint = format!("/lol-item-sets/v1/item-sets/{id}/sets");
    let mut existing = lcu_request(client, creds, Method::GET, &endpoint, None)
        .await
        .unwrap_or_else(|_| serde_json::json!({"itemSets": [], "timestamp": 0}));
    let Some(sets) = existing.get_mut("itemSets").and_then(Value::as_array_mut) else {
        existing = serde_json::json!({"itemSets": [], "timestamp": 0});
        let Some(sets) = existing.get_mut("itemSets").and_then(Value::as_array_mut) else {
            return "Could not prepare an in-game item set".to_string();
        };
        sets.push(item_set);
        return match lcu_request(client, creds, Method::PUT, &endpoint, Some(existing)).await {
            Ok(_) => "In-game item set added. Open the shop with P to use it.".to_string(),
            Err(error) => format!("Could not export item set: {error}"),
        };
    };
    let champion_id = item_set
        .get("associatedChampions")
        .and_then(Value::as_array)
        .and_then(|ids| ids.first())
        .cloned()
        .unwrap_or(Value::Null);
    sets.retain(|set| {
        let is_riftcore = set
            .get("title")
            .and_then(Value::as_str)
            .is_some_and(is_riftcore_item_set_title);
        let same_champion = set
            .get("associatedChampions")
            .and_then(Value::as_array)
            .is_some_and(|ids| ids.iter().any(|id| id == &champion_id));
        !(is_riftcore && same_champion)
    });
    sets.push(item_set);
    match lcu_request(client, creds, Method::PUT, &endpoint, Some(existing)).await {
        Ok(_) => "In-game item set added. Open the shop with P to use it.".to_string(),
        Err(error) => format!("Could not export item set: {error}"),
    }
}

async fn validate_riot_key(client: &Client, region: &str, api_key: &str) -> String {
    let Some(region) = valid_platform(region) else {
        return "Choose a supported Riot platform region first".to_string();
    };
    if api_key.trim().is_empty() {
        return "Add a Riot API key in Preferences before testing it".to_string();
    }
    let url = format!("https://{region}.api.riotgames.com/lol/status/v4/platform-data");
    match riot_get(client, &url, api_key).await {
        Ok(_) => format!("Riot API key verified for {}", region.to_ascii_uppercase()),
        Err(error) => error,
    }
}

async fn fetch_latest_release(client: &Client) -> Result<Value, String> {
    client
        .get("https://api.github.com/repos/kotsioskl2/riftcore-companion/releases/latest")
        .header("Accept", "application/vnd.github+json")
        .send()
        .await
        .map_err(|error| format!("Could not reach GitHub Releases: {error}"))?
        .error_for_status()
        .map_err(|error| format!("GitHub Releases returned an error: {error}"))?
        .json::<Value>()
        .await
        .map_err(|error| format!("GitHub Releases returned unreadable data: {error}"))
}

fn release_asset<'a>(release: &'a Value, name: &str) -> Option<&'a str> {
    release
        .get("assets")?
        .as_array()?
        .iter()
        .find(|asset| asset.get("name").and_then(Value::as_str) == Some(name))?
        .get("browser_download_url")?
        .as_str()
}

async fn download_and_prepare_update(client: &Client, release: &Value) -> Result<(), String> {
    let latest = release
        .get("tag_name")
        .and_then(Value::as_str)
        .ok_or_else(|| "GitHub release is missing its version tag".to_string())?;
    if !is_newer_version(latest, env!("CARGO_PKG_VERSION")) {
        return Err("This release is not newer than the installed version".to_string());
    }
    let download_url = release_asset(release, "RiftCore.exe").ok_or_else(|| {
        "This release has no automatic update package. Download the setup installer from the release page.".to_string()
    })?;
    let parsed_url = reqwest::Url::parse(download_url)
        .map_err(|_| "GitHub provided an invalid update URL".to_string())?;
    if parsed_url.scheme() != "https"
        || parsed_url.host_str() != Some("github.com")
        || !parsed_url
            .path()
            .starts_with("/kotsioskl2/riftcore-companion/releases/download/")
    {
        return Err("GitHub provided an unexpected update URL".to_string());
    }

    #[cfg(not(windows))]
    {
        let _ = (client, download_url);
        return Err("Automatic app updates are supported on Windows only".to_string());
    }

    #[cfg(windows)]
    {
        let response = client
            .get(parsed_url)
            .timeout(Duration::from_secs(300))
            .send()
            .await
            .map_err(|error| format!("Could not download the update: {error}"))?
            .error_for_status()
            .map_err(|error| format!("GitHub rejected the update download: {error}"))?;
        if response
            .content_length()
            .is_some_and(|length| !(1_000_000..=250_000_000).contains(&length))
        {
            return Err("The update package has an unexpected file size".to_string());
        }
        let bytes = response
            .bytes()
            .await
            .map_err(|error| format!("Could not finish downloading the update: {error}"))?;
        if !(1_000_000..=250_000_000).contains(&bytes.len()) {
            return Err("The downloaded update has an unexpected file size".to_string());
        }

        prepare_self_update(&bytes)
    }
}

#[cfg(windows)]
fn prepare_self_update(bytes: &[u8]) -> Result<(), String> {
    use std::os::windows::process::CommandExt;

    const CREATE_NO_WINDOW: u32 = 0x0800_0000;
    let executable = std::env::current_exe()
        .map_err(|error| format!("Could not locate the running app: {error}"))?;
    let temp_dir = std::env::temp_dir();
    let stem = format!("riftcore-update-{}", std::process::id());
    let downloaded = temp_dir.join(format!("{stem}.exe"));
    let helper = temp_dir.join(format!("{stem}.ps1"));
    std::fs::write(&downloaded, bytes)
        .map_err(|error| format!("Could not save the downloaded update: {error}"))?;

    let quote_ps = |path: &std::path::Path| path.to_string_lossy().replace('\'', "''");
    let script = format!(
        "$ErrorActionPreference = 'Stop'\n$waitForPid = {}\n$source = '{}'\n$target = '{}'\n$backup = $target + '.old'\n$updated = $false\ntry {{\n  Wait-Process -Id $waitForPid -ErrorAction SilentlyContinue\n  Start-Sleep -Milliseconds 400\n  if (Test-Path -LiteralPath $backup) {{ Remove-Item -LiteralPath $backup -Force }}\n  if (Test-Path -LiteralPath $target) {{ Move-Item -LiteralPath $target -Destination $backup -Force }}\n  Move-Item -LiteralPath $source -Destination $target -Force\n  Start-Process -FilePath $target\n  $updated = $true\n}} catch {{ }}\nif (-not $updated) {{\n  if (Test-Path -LiteralPath $backup) {{\n    if (Test-Path -LiteralPath $target) {{ Remove-Item -LiteralPath $target -Force }}\n    Move-Item -LiteralPath $backup -Destination $target -Force\n  }}\n  if (Test-Path -LiteralPath $target) {{ Start-Process -FilePath $target }}\n}} elseif (Test-Path -LiteralPath $backup) {{\n  Remove-Item -LiteralPath $backup -Force -ErrorAction SilentlyContinue\n}}\nif (Test-Path -LiteralPath $source) {{ Remove-Item -LiteralPath $source -Force -ErrorAction SilentlyContinue }}\nRemove-Item -LiteralPath $MyInvocation.MyCommand.Path -Force -ErrorAction SilentlyContinue\n",
        std::process::id(),
        quote_ps(&downloaded),
        quote_ps(&executable),
    );
    if let Err(error) = std::fs::write(&helper, script) {
        let _ = std::fs::remove_file(&downloaded);
        return Err(format!("Could not prepare the update helper: {error}"));
    }
    let spawn_result = std::process::Command::new("powershell.exe")
        .args([
            "-NoProfile",
            "-NonInteractive",
            "-WindowStyle",
            "Hidden",
            "-ExecutionPolicy",
            "Bypass",
            "-File",
        ])
        .arg(&helper)
        .creation_flags(CREATE_NO_WINDOW)
        .spawn();
    if let Err(error) = spawn_result {
        let _ = std::fs::remove_file(&downloaded);
        let _ = std::fs::remove_file(&helper);
        return Err(format!("Could not start the update helper: {error}"));
    }
    Ok(())
}

fn is_newer_version(latest: &str, current: &str) -> bool {
    let parse = |version: &str| {
        version
            .trim_start_matches(['v', 'V'])
            .split(['-', '+'])
            .next()
            .unwrap_or_default()
            .split('.')
            .map(|part| part.parse::<u64>().unwrap_or(0))
            .collect::<Vec<_>>()
    };
    parse(latest) > parse(current)
}

async fn lookup_riot_account(
    client: &Client,
    riot_id: &str,
    region: &str,
    api_key: &str,
) -> Result<Value, String> {
    let platform = valid_platform(region)
        .ok_or_else(|| "Choose a supported Riot platform region".to_string())?;
    if api_key.trim().is_empty() {
        return Err("Add a Riot API key in Preferences before searching".to_string());
    }
    let trimmed = riot_id.trim();
    let (game_name, tag_line) = trimmed.split_once('#').unwrap_or((trimmed, platform));
    if game_name.trim().is_empty() || tag_line.trim().is_empty() {
        return Err("Enter a Riot ID in the form GameName#TAG".to_string());
    }
    let cluster = platform_cluster(platform);
    let account_url = riot_url(
        &format!("https://{cluster}.api.riotgames.com"),
        &[
            "riot",
            "account",
            "v1",
            "accounts",
            "by-riot-id",
            game_name.trim(),
            tag_line.trim(),
        ],
    )?;
    let account = riot_get(client, &account_url, api_key).await?;
    let puuid = account
        .get("puuid")
        .and_then(Value::as_str)
        .ok_or_else(|| "Riot API returned an account without a PUUID".to_string())?;

    let platform_candidates = platforms_for_cluster(cluster, platform);
    let mut effective_platform = platform.to_string();
    let mut summoner = None;
    let mut last_platform_error = None;
    for candidate in platform_candidates {
        let url = riot_url(
            &format!("https://{candidate}.api.riotgames.com"),
            &["lol", "summoner", "v4", "summoners", "by-puuid", puuid],
        )?;
        match riot_get(client, &url, api_key).await {
            Ok(data) => {
                effective_platform = candidate.to_string();
                summoner = Some(data);
                break;
            }
            Err(error) => {
                let is_auth = error.contains("invalid or expired")
                    || error.contains("forbidden")
                    || error.contains("rate limit");
                last_platform_error = Some(error);
                if is_auth {
                    break;
                }
            }
        }
    }
    let summoner = summoner.ok_or_else(|| last_platform_error.unwrap_or_else(|| "Riot account was found, but its League profile is not available on the selected server".to_string()))?;
    let effective_cluster = platform_cluster(&effective_platform);
    let platform_base = format!("https://{effective_platform}.api.riotgames.com");
    let cluster_base = format!("https://{effective_cluster}.api.riotgames.com");
    let ranked_url = riot_url(
        &platform_base,
        &["lol", "league", "v4", "entries", "by-puuid", puuid],
    )?;
    let mastery_url = riot_url(
        &platform_base,
        &[
            "lol",
            "champion-mastery",
            "v4",
            "champion-masteries",
            "by-puuid",
            puuid,
            "top",
        ],
    )?;
    let match_ids_url =
        format!("{cluster_base}/lol/match/v5/matches/by-puuid/{puuid}/ids?start=0&count=5");
    let (ranked, masteries, match_ids) = tokio::join!(
        riot_get(client, &ranked_url, api_key),
        riot_get(client, &mastery_url, api_key),
        riot_get(client, &match_ids_url, api_key),
    );
    let ranked = ranked.unwrap_or_else(|_| Value::Array(Vec::new()));
    let masteries = masteries.unwrap_or_else(|_| Value::Array(Vec::new()));
    let match_ids = match_ids
        .ok()
        .and_then(|value| value.as_array().cloned())
        .unwrap_or_default();
    let match_requests = match_ids.iter().filter_map(Value::as_str).map(|match_id| {
        let url = format!("{cluster_base}/lol/match/v5/matches/{match_id}");
        async move { riot_get(client, &url, api_key).await }
    });
    let matches = futures::future::join_all(match_requests)
        .await
        .into_iter()
        .filter_map(Result::ok)
        .collect::<Vec<_>>();
    Ok(serde_json::json!({
        "account": account,
        "summoner": summoner,
        "region": effective_platform,
        "ranked": ranked,
        "masteries": masteries,
        "matches": matches
    }))
}

async fn riot_get(client: &Client, url: &str, api_key: &str) -> Result<Value, String> {
    let response = client
        .get(url)
        .header("X-Riot-Token", api_key.trim())
        .send()
        .await
        .map_err(|error| format!("Could not reach Riot API: {error}"))?;
    let status = response.status();
    if status.is_success() {
        return response
            .json::<Value>()
            .await
            .map_err(|error| format!("Riot API returned unreadable data: {error}"));
    }
    Err(match status.as_u16() {
        401 => "Riot API key is invalid or expired".to_string(),
        403 => "Riot API denied this key or endpoint; check the key's permissions".to_string(),
        404 => "Riot ID or League profile was not found in that region".to_string(),
        429 => "Riot API rate limit reached; wait briefly and try again".to_string(),
        code => format!("Riot API returned HTTP {code}"),
    })
}

fn riot_url(base: &str, segments: &[&str]) -> Result<String, String> {
    let mut url = reqwest::Url::parse(base).map_err(|error| error.to_string())?;
    url.path_segments_mut()
        .map_err(|_| "Invalid Riot API URL".to_string())?
        .extend(segments.iter().copied());
    Ok(url.to_string())
}

fn valid_platform(region: &str) -> Option<&'static str> {
    match region.trim().to_ascii_lowercase().as_str() {
        "eun1" => Some("eun1"),
        "euw1" => Some("euw1"),
        "na1" => Some("na1"),
        "kr" => Some("kr"),
        "br1" => Some("br1"),
        "la1" => Some("la1"),
        "la2" => Some("la2"),
        "oc1" => Some("oc1"),
        "tr1" => Some("tr1"),
        "ru" => Some("ru"),
        "jp1" => Some("jp1"),
        "sg2" => Some("sg2"),
        "ph2" => Some("ph2"),
        "tw2" => Some("tw2"),
        "vn2" => Some("vn2"),
        _ => None,
    }
}

fn platform_cluster(platform: &str) -> &'static str {
    match platform {
        "na1" | "br1" | "la1" | "la2" => "americas",
        "kr" | "jp1" => "asia",
        "oc1" | "sg2" | "ph2" | "tw2" | "vn2" => "sea",
        _ => "europe",
    }
}

fn platforms_for_cluster(cluster: &str, preferred: &str) -> Vec<&'static str> {
    let all: &[&str] = match cluster {
        "americas" => &["na1", "br1", "la1", "la2"],
        "asia" => &["kr", "jp1"],
        "sea" => &["oc1", "sg2", "ph2", "tw2", "vn2"],
        _ => &["eun1", "euw1", "tr1", "ru"],
    };
    let mut regions = Vec::with_capacity(all.len());
    if let Some(region) = all.iter().find(|region| **region == preferred) {
        regions.push(*region);
    }
    regions.extend(all.iter().copied().filter(|region| *region != preferred));
    regions
}

async fn create_rune_page(
    client: &Client,
    creds: &LcuCredentials,
    page: &mut Value,
) -> Result<Value, String> {
    if let Some(object) = page.as_object_mut() {
        object.remove("id");
    }
    lcu_request(
        client,
        creds,
        Method::POST,
        "/lol-perks/v1/pages",
        Some(page.clone()),
    )
    .await
}

async fn get_live_game(client: &Client) -> Option<Value> {
    client
        .get("https://127.0.0.1:2999/liveclientdata/allgamedata")
        .timeout(Duration::from_millis(750))
        .send()
        .await
        .ok()?
        .error_for_status()
        .ok()?
        .json::<Value>()
        .await
        .ok()
}

fn launch_league() -> String {
    let configured = std::env::var("RIOT_CLIENT_INSTALL_DIR")
        .ok()
        .map(|directory| PathBuf::from(directory).join("RiotClientServices.exe"));
    let candidates = configured
        .into_iter()
        .chain(['C', 'D', 'E', 'F'].into_iter().map(|drive| {
            PathBuf::from(format!(
                "{drive}:\\Riot Games\\Riot Client\\RiotClientServices.exe"
            ))
        }));

    for executable in candidates {
        if executable.is_file() {
            return match Command::new(&executable)
                .args([
                    "--launch-product=league_of_legends",
                    "--launch-patchline=live",
                ])
                .spawn()
            {
                Ok(_) => "Launching League of Legends through Riot Client".to_string(),
                Err(error) => format!("Could not launch Riot Client: {error}"),
            };
        }
    }
    "RiotClientServices.exe was not found. Start League from Riot Client or install it in a standard Riot Games folder.".to_string()
}

fn find_league_game_cfg(credentials: Option<&LcuCredentials>) -> Option<PathBuf> {
    let from_client = credentials
        .and_then(|credentials| credentials.install_dir.as_ref())
        .map(|directory| directory.join("Config").join("game.cfg"));
    let configured = std::env::var("LEAGUE_OF_LEGENDS_INSTALL_DIR")
        .ok()
        .map(|directory| PathBuf::from(directory).join("Config").join("game.cfg"));
    let candidates =
        from_client
            .into_iter()
            .chain(configured)
            .chain(['C', 'D', 'E', 'F'].into_iter().flat_map(|drive| {
                [
                    format!("{drive}:\\Riot Games\\League of Legends\\Config\\game.cfg"),
                    format!("{drive}:\\Riot Games\\League of Legends (PBE)\\Config\\game.cfg"),
                    format!(
                        "{drive}:\\Program Files\\Riot Games\\League of Legends\\Config\\game.cfg"
                    ),
                ]
                .into_iter()
                .map(PathBuf::from)
            }));
    candidates.into_iter().find(|path| path.is_file())
}

fn set_league_window_mode(
    mode: u8,
    credentials: Option<&LcuCredentials>,
) -> Result<String, String> {
    if !matches!(mode, 0 | 2) {
        return Err("Unsupported League display mode".to_string());
    }
    let path = find_league_game_cfg(credentials)
        .ok_or("League game.cfg was not found; launch League once and try again")?;
    let content = std::fs::read_to_string(&path)
        .map_err(|error| format!("Could not read League game.cfg: {error}"))?;
    let name = if mode == 2 {
        "borderless"
    } else {
        "fullscreen"
    };
    if read_window_mode_in_cfg(&content) == Some(mode) {
        return Ok(format!("League display mode is already {name}"));
    }
    if std::fs::metadata(&path).is_ok_and(|meta| meta.permissions().readonly()) {
        return Err(format!(
            "{} is read-only (League settings lock); clear Read-only in its Properties and retry",
            path.display()
        ));
    }
    let backup = path.with_file_name("game.cfg.riftcore.bak");
    if !backup.exists() {
        std::fs::copy(&path, &backup)
            .map_err(|error| format!("Could not back up League game.cfg: {error}"))?;
    }
    // Same-folder temp file + rename, so League never sees a half-written game.cfg.
    let temp = path.with_file_name("game.cfg.riftcore.tmp");
    std::fs::write(&temp, set_window_mode_in_cfg(&content, mode))
        .and_then(|()| std::fs::rename(&temp, &path))
        .map_err(|error| {
            let _ = std::fs::remove_file(&temp);
            format!("Could not update League game.cfg: {error}")
        })?;
    Ok(format!(
        "League display mode set to {name}. It applies the next time the game starts."
    ))
}

/// Value of a `WindowMode=` line, if `line` is one.
fn cfg_window_mode_value(line: &str) -> Option<&str> {
    let (key, value) = line.trim().split_once('=')?;
    (key.trim() == "WindowMode").then_some(value.trim())
}

fn read_window_mode_in_cfg(content: &str) -> Option<u8> {
    let mut in_general = false;
    for line in content.lines() {
        if line.trim().starts_with('[') {
            in_general = line.trim().eq_ignore_ascii_case("[General]");
        } else if let Some(value) = cfg_window_mode_value(line).filter(|_| in_general) {
            return value.parse().ok();
        }
    }
    None
}

/// Sets `[General] WindowMode`, adding the key (or section) if missing; every other byte,
/// including CRLF line endings, is kept as is.
fn set_window_mode_in_cfg(content: &str, mode: u8) -> String {
    let newline = if content.contains("\r\n") {
        "\r\n"
    } else {
        "\n"
    };
    let entry = format!("WindowMode={mode}");
    let mut out = String::with_capacity(content.len() + 32);
    let (mut in_general, mut seen_general, mut done) = (false, false, false);
    for line in content.split_inclusive('\n') {
        let body = line.trim_end_matches(['\r', '\n']);
        if body.trim().starts_with('[') {
            if in_general && !done {
                out.push_str(&entry);
                out.push_str(newline);
                done = true;
            }
            in_general = body.trim().eq_ignore_ascii_case("[General]");
            seen_general |= in_general;
        } else if in_general && cfg_window_mode_value(body).is_some() {
            out.push_str(&body[..body.len() - body.trim_start().len()]);
            out.push_str(&entry);
            out.push_str(&line[body.len()..]);
            done = true;
            continue;
        }
        out.push_str(line);
    }
    if !done {
        if !out.is_empty() && !out.ends_with('\n') {
            out.push_str(newline);
        }
        if !seen_general {
            out.push_str("[General]");
            out.push_str(newline);
        }
        out.push_str(&entry);
        out.push_str(newline);
    }
    out
}

fn detect_league_client() -> Option<LcuCredentials> {
    let mut candidates = Vec::new();
    for drive in ['C', 'D', 'E', 'F'] {
        candidates.push(PathBuf::from(format!(
            "{drive}:\\Riot Games\\League of Legends\\lockfile"
        )));
        candidates.push(PathBuf::from(format!(
            "{drive}:\\Riot Games\\League of Legends (PBE)\\lockfile"
        )));
        candidates.push(PathBuf::from(format!(
            "{drive}:\\Program Files\\Riot Games\\League of Legends\\lockfile"
        )));
    }
    if let Ok(path) = std::env::var("RIFTCORE_LOCKFILE") {
        candidates.insert(0, PathBuf::from(path));
    }
    if let Some(path) = find_process("LeagueClientUx.exe").flatten() {
        if let Some(parent) = path.parent() {
            candidates.insert(0, parent.join("lockfile"));
        }
    }

    candidates.into_iter().find_map(|path| read_lockfile(&path))
}

fn read_lockfile(path: &Path) -> Option<LcuCredentials> {
    let content = std::fs::read_to_string(path).ok()?;
    let fields: Vec<&str> = content.trim().split(':').collect();
    if fields.len() < 5 || fields[2].is_empty() || fields[3].is_empty() {
        return None;
    }
    if let Ok(pid) = fields[1].parse::<u32>() {
        if !is_process_running(pid) {
            return None;
        }
    }
    Some(LcuCredentials {
        port: fields[2].to_string(),
        token: fields[3].to_string(),
        install_dir: path.parent().map(Path::to_path_buf),
    })
}

fn is_riot_client_open() -> bool {
    let path = std::env::var("LOCALAPPDATA")
        .map(PathBuf::from)
        .unwrap_or_default()
        .join("Riot Games")
        .join("Riot Client")
        .join("Config")
        .join("lockfile");
    std::fs::read_to_string(path)
        .ok()
        .and_then(|text| text.split(':').nth(1)?.parse::<u32>().ok())
        .map(is_process_running)
        .unwrap_or(false)
}

#[cfg(windows)]
fn is_process_running(pid: u32) -> bool {
    #[link(name = "kernel32")]
    extern "system" {
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
        fn GetExitCodeProcess(process: *mut std::ffi::c_void, code: *mut u32) -> i32;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }
    unsafe {
        let process = OpenProcess(0x1000, 0, pid);
        if process.is_null() {
            return false;
        }
        let mut exit_code = 0;
        let active = GetExitCodeProcess(process, &mut exit_code) != 0 && exit_code == 259;
        CloseHandle(process);
        active
    }
}

#[cfg(not(windows))]
fn is_process_running(_pid: u32) -> bool {
    true
}

#[cfg(windows)]
#[repr(C)]
struct ProcessEntry32W {
    size: u32,
    usage: u32,
    process_id: u32,
    default_heap_id: usize,
    module_id: u32,
    threads: u32,
    parent_process_id: u32,
    base_priority: i32,
    flags: u32,
    executable: [u16; 260],
}

/// `Some` while a process named `executable` runs; the inner path is `None` if it can't be queried.
#[cfg(windows)]
fn find_process(executable: &str) -> Option<Option<PathBuf>> {
    #[link(name = "kernel32")]
    extern "system" {
        fn CreateToolhelp32Snapshot(flags: u32, process_id: u32) -> *mut std::ffi::c_void;
        fn Process32FirstW(snapshot: *mut std::ffi::c_void, entry: *mut ProcessEntry32W) -> i32;
        fn Process32NextW(snapshot: *mut std::ffi::c_void, entry: *mut ProcessEntry32W) -> i32;
        fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
        fn QueryFullProcessImageNameW(
            process: *mut std::ffi::c_void,
            flags: u32,
            path: *mut u16,
            size: *mut u32,
        ) -> i32;
        fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
    }
    unsafe {
        let snapshot = CreateToolhelp32Snapshot(0x0000_0002, 0);
        if snapshot.is_null() || snapshot as isize == -1 {
            return None;
        }
        let mut entry: ProcessEntry32W = std::mem::zeroed();
        entry.size = std::mem::size_of::<ProcessEntry32W>() as u32;
        let mut found = None;
        if Process32FirstW(snapshot, &mut entry) != 0 {
            loop {
                let name = String::from_utf16_lossy(&entry.executable);
                if name.trim_matches('\0').eq_ignore_ascii_case(executable) {
                    found = Some(None);
                    let process = OpenProcess(0x1000, 0, entry.process_id);
                    if !process.is_null() {
                        let mut buffer = [0u16; 1024];
                        let mut size = buffer.len() as u32;
                        if QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size)
                            != 0
                        {
                            found = Some(Some(PathBuf::from(String::from_utf16_lossy(
                                &buffer[..size as usize],
                            ))));
                        }
                        CloseHandle(process);
                    }
                    break;
                }
                if Process32NextW(snapshot, &mut entry) == 0 {
                    break;
                }
            }
        }
        CloseHandle(snapshot);
        found
    }
}

#[cfg(not(windows))]
fn find_process(_executable: &str) -> Option<Option<PathBuf>> {
    None
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct WindowBounds {
    pub left: i32,
    pub top: i32,
    pub right: i32,
    pub bottom: i32,
}

#[cfg(windows)]
#[repr(C)]
#[derive(Clone, Copy, Debug)]
struct Point {
    x: i32,
    y: i32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct LeagueWindowInfo {
    pub hwnd: isize,
    pub process_id: u32,
    pub bounds: [i32; 4],
    pub dpi: u32,
}

#[cfg(windows)]
pub fn league_game_window() -> Option<LeagueWindowInfo> {
    #[link(name = "user32")]
    extern "system" {
        fn EnumWindows(
            callback: unsafe extern "system" fn(*mut std::ffi::c_void, isize) -> i32,
            parameter: isize,
        ) -> i32;
    }

    struct SearchResult {
        window: Option<LeagueWindowInfo>,
        area: i64,
    }

    unsafe extern "system" fn find_game_window(
        hwnd: *mut std::ffi::c_void,
        parameter: isize,
    ) -> i32 {
        #[link(name = "user32")]
        extern "system" {
            fn GetWindowThreadProcessId(hwnd: *mut std::ffi::c_void, process_id: *mut u32) -> u32;
            fn GetClientRect(hwnd: *mut std::ffi::c_void, rect: *mut WindowBounds) -> i32;
            fn ClientToScreen(hwnd: *mut std::ffi::c_void, point: *mut Point) -> i32;
            fn GetDpiForWindow(hwnd: *mut std::ffi::c_void) -> u32;
            fn IsWindowVisible(hwnd: *mut std::ffi::c_void) -> i32;
            fn IsIconic(hwnd: *mut std::ffi::c_void) -> i32;
            fn GetClassNameW(
                hwnd: *mut std::ffi::c_void,
                class_name: *mut u16,
                max_count: i32,
            ) -> i32;
            fn GetWindowTextW(hwnd: *mut std::ffi::c_void, text: *mut u16, max_count: i32) -> i32;
        }
        #[link(name = "kernel32")]
        extern "system" {
            fn OpenProcess(access: u32, inherit: i32, pid: u32) -> *mut std::ffi::c_void;
            fn QueryFullProcessImageNameW(
                process: *mut std::ffi::c_void,
                flags: u32,
                path: *mut u16,
                size: *mut u32,
            ) -> i32;
            fn CloseHandle(handle: *mut std::ffi::c_void) -> i32;
        }

        if IsWindowVisible(hwnd) == 0 || IsIconic(hwnd) != 0 {
            return 1;
        }
        let mut pid = 0;
        GetWindowThreadProcessId(hwnd, &mut pid);

        // Check window class and window title directly (immune to Vanguard process restrictions)
        let mut class_buf = [0u16; 128];
        let class_len = GetClassNameW(hwnd, class_buf.as_mut_ptr(), class_buf.len() as i32);
        let class_name = if class_len > 0 {
            String::from_utf16_lossy(&class_buf[..class_len as usize])
        } else {
            String::new()
        };

        let mut title_buf = [0u16; 128];
        let title_len = GetWindowTextW(hwnd, title_buf.as_mut_ptr(), title_buf.len() as i32);
        let title = if title_len > 0 {
            String::from_utf16_lossy(&title_buf[..title_len as usize])
        } else {
            String::new()
        };

        let mut is_league = class_name.eq_ignore_ascii_case("RiotWindowClass")
            || title.contains("League of Legends (TM) Client");

        if !is_league && pid != 0 {
            let process = OpenProcess(0x1000, 0, pid);
            if !process.is_null() {
                let mut buffer = [0u16; 1024];
                let mut size = buffer.len() as u32;
                is_league = QueryFullProcessImageNameW(process, 0, buffer.as_mut_ptr(), &mut size)
                    != 0
                    && Path::new(&String::from_utf16_lossy(&buffer[..size as usize]))
                        .file_name()
                        .is_some_and(|name| name.eq_ignore_ascii_case("League of Legends.exe"));
                CloseHandle(process);
            }
        }

        if !is_league {
            return 1;
        }
        let mut client = WindowBounds {
            left: 0,
            top: 0,
            right: 0,
            bottom: 0,
        };
        if GetClientRect(hwnd, &mut client) == 0 {
            return 1;
        }
        let width = client.right - client.left;
        let height = client.bottom - client.top;
        if width < 600 || height < 400 {
            return 1;
        }
        let mut origin = Point {
            x: client.left,
            y: client.top,
        };
        if ClientToScreen(hwnd, &mut origin) == 0 {
            return 1;
        }

        let area = i64::from(width) * i64::from(height);
        let result = &mut *(parameter as *mut SearchResult);
        if area > result.area {
            result.area = area;
            result.window = Some(LeagueWindowInfo {
                hwnd: hwnd as isize,
                process_id: pid,
                bounds: [origin.x, origin.y, origin.x + width, origin.y + height],
                dpi: GetDpiForWindow(hwnd).max(96),
            });
        }
        1
    }

    let mut result = SearchResult {
        window: None,
        area: 0,
    };
    unsafe {
        EnumWindows(find_game_window, &mut result as *mut SearchResult as isize);
    }
    result.window
}

#[cfg(windows)]
pub fn league_window_is_foreground(window: LeagueWindowInfo) -> bool {
    #[link(name = "user32")]
    extern "system" {
        fn GetForegroundWindow() -> *mut std::ffi::c_void;
        fn GetWindowThreadProcessId(hwnd: *mut std::ffi::c_void, process_id: *mut u32) -> u32;
        fn GetWindowTextW(hwnd: *mut std::ffi::c_void, text: *mut u16, max_count: i32) -> i32;
        fn GetClassNameW(hwnd: *mut std::ffi::c_void, class_name: *mut u16, max_count: i32) -> i32;
    }
    // Check foreground window directly

    let foreground = unsafe { GetForegroundWindow() };
    if foreground.is_null() {
        return false;
    }

    if (foreground as isize) == window.hwnd {
        return true;
    }

    let mut foreground_pid = 0;
    unsafe { GetWindowThreadProcessId(foreground, &mut foreground_pid) };
    if window.process_id != 0 && foreground_pid == window.process_id {
        return true;
    }

    let mut class_buf = [0u16; 64];
    let class_len = unsafe { GetClassNameW(foreground, class_buf.as_mut_ptr(), 64) };
    if class_len > 0
        && String::from_utf16_lossy(&class_buf[..class_len as usize])
            .eq_ignore_ascii_case("RiotWindowClass")
    {
        return true;
    }

    let mut title = [0u16; 128];
    let length = unsafe { GetWindowTextW(foreground, title.as_mut_ptr(), title.len() as i32) };
    if length > 0 {
        let title_str = String::from_utf16_lossy(&title[..length as usize]);
        if title_str.contains("League of Legends (TM) Client") {
            return true;
        }
    }

    false
}

#[cfg(windows)]
pub fn cursor_screen_position() -> Option<[i32; 2]> {
    #[link(name = "user32")]
    extern "system" {
        fn GetCursorPos(point: *mut Point) -> i32;
    }
    let mut point = Point { x: 0, y: 0 };
    (unsafe { GetCursorPos(&mut point) } != 0).then_some([point.x, point.y])
}

#[cfg(windows)]
pub fn maintain_native_overlay() {
    use std::ffi::c_void;

    #[link(name = "user32")]
    extern "system" {
        fn FindWindowW(class_name: *const u16, window_name: *const u16) -> *mut c_void;
        fn GetWindowThreadProcessId(hwnd: *mut c_void, process_id: *mut u32) -> u32;
        fn GetWindowLongPtrW(hwnd: *mut c_void, index: i32) -> isize;
        fn SetWindowLongPtrW(hwnd: *mut c_void, index: i32, value: isize) -> isize;
        fn SetLayeredWindowAttributes(
            hwnd: *mut c_void,
            color_key: u32,
            alpha: u8,
            flags: u32,
        ) -> i32;
        fn SetWindowPos(
            hwnd: *mut c_void,
            insert_after: *mut c_void,
            x: i32,
            y: i32,
            width: i32,
            height: i32,
            flags: u32,
        ) -> i32;
    }
    // Check foreground window directly

    const GWL_EXSTYLE: i32 = -20;
    const WS_EX_APPWINDOW: isize = 0x0004_0000;
    const WS_EX_TOOLWINDOW: isize = 0x0000_0080;
    const WS_EX_NOACTIVATE: isize = 0x0800_0000;
    const WS_EX_LAYERED: isize = 0x0008_0000;
    const LWA_COLORKEY: u32 = 0x0000_0001;
    const SWP_NOSIZE: u32 = 0x0001;
    const SWP_NOMOVE: u32 = 0x0002;
    const SWP_NOACTIVATE: u32 = 0x0010;
    const SWP_FRAMECHANGED: u32 = 0x0020;

    let title: Vec<u16> = "RiftCore In-Game HUD\0".encode_utf16().collect();
    unsafe {
        let hwnd = FindWindowW(std::ptr::null(), title.as_ptr());
        if hwnd.is_null() {
            return;
        }
        let mut owner = 0;
        GetWindowThreadProcessId(hwnd, &mut owner);
        if owner != std::process::id() {
            return;
        }
        let style = GetWindowLongPtrW(hwnd, GWL_EXSTYLE);
        let style =
            (style | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED) & !WS_EX_APPWINDOW;
        SetWindowLongPtrW(hwnd, GWL_EXSTYLE, style);
        // Some Windows GL drivers drop the framebuffer alpha on borderless
        // full-screen games. Treat the clear color as a color key as a fallback
        // so the unused HUD surface cannot turn the whole game black.
        let _ = SetLayeredWindowAttributes(hwnd, 0, u8::MAX, LWA_COLORKEY);
        SetWindowPos(
            hwnd,
            (-1isize) as *mut c_void,
            0,
            0,
            0,
            0,
            // eframe controls visibility. Re-showing the HUD from SetWindowPos
            // can make focus transitions flicker; keep this strictly no-activate.
            SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_FRAMECHANGED,
        );
    }
}

#[cfg(not(windows))]
pub fn league_game_window() -> Option<LeagueWindowInfo> {
    None
}

#[cfg(not(windows))]
pub fn league_window_is_foreground(_window: LeagueWindowInfo) -> bool {
    false
}

#[cfg(not(windows))]
pub fn cursor_screen_position() -> Option<[i32; 2]> {
    None
}

#[cfg(not(windows))]
pub fn maintain_native_overlay() {}

/// Matches item sets written by any RiftCore version, including the old
/// Electron app's "⚡ RiftCore: …" titles, so re-exports replace them.
fn is_riftcore_item_set_title(title: &str) -> bool {
    title
        .trim_start_matches(|c: char| !c.is_alphanumeric())
        .starts_with("RiftCore")
}

#[cfg(test)]
mod rune_page_tests {
    use super::rune_slots_full;
    use serde_json::json;

    #[test]
    fn detects_full_rune_page_slots() {
        let pages = [
            json!({"isDeletable": true}),
            json!({"isDeletable": true}),
            json!({"isDeletable": false}),
        ];
        assert!(rune_slots_full(&pages, Some(2)));
        assert!(!rune_slots_full(&pages, Some(3)));
        assert!(!rune_slots_full(&pages, None));
    }
}

#[cfg(test)]
mod window_mode_tests {
    use super::{read_window_mode_in_cfg, set_window_mode_in_cfg};

    #[test]
    fn replaces_only_general_key_and_keeps_crlf() {
        let cfg =
            "[General]\r\nWidth=2560\r\n  WindowMode=0\r\nHeight=1440\r\n[HUD]\r\nWindowMode=0\r\n";
        let out = set_window_mode_in_cfg(cfg, 2);
        assert_eq!(
            out,
            "[General]\r\nWidth=2560\r\n  WindowMode=2\r\nHeight=1440\r\n[HUD]\r\nWindowMode=0\r\n"
        );
        assert_eq!(read_window_mode_in_cfg(cfg), Some(0));
        assert_eq!(read_window_mode_in_cfg(&out), Some(2));
    }

    #[test]
    fn adds_missing_key_to_general_section() {
        let cfg = "[General]\r\nWidth=1920\r\n[HUD]\r\nWindowMode=0\r\n";
        assert_eq!(
            set_window_mode_in_cfg(cfg, 2),
            "[General]\r\nWidth=1920\r\nWindowMode=2\r\n[HUD]\r\nWindowMode=0\r\n"
        );
        assert_eq!(read_window_mode_in_cfg(cfg), None);
        assert_eq!(
            set_window_mode_in_cfg("[General]\nWidth=1920", 2),
            "[General]\nWidth=1920\nWindowMode=2\n"
        );
    }

    #[test]
    fn adds_general_section_when_missing() {
        assert_eq!(
            set_window_mode_in_cfg("[HUD]\nScale=1\n", 2),
            "[HUD]\nScale=1\n[General]\nWindowMode=2\n"
        );
        assert_eq!(set_window_mode_in_cfg("", 0), "[General]\nWindowMode=0\n");
    }
}
