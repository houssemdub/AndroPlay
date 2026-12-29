//! Apps view for installing local APKs/XAPKs, browsing open-source app catalogs,
//! and installing packages over ADB.

use std::sync::atomic::Ordering;

use androplay_store::{load_cached_entries, search_entries, RepoKind, StoreEntry};
use egui::{Align, FontFamily, FontId, Layout, ProgressBar, RichText, ScrollArea, Ui};
use uuid::Uuid;

use crate::state::AppState;
use crate::theme_apply::{rgba_to_color32, semantic};
use crate::ui_kit::{
    accent_button, card_frame, page_header, section_header, segmented_pill, status_badge,
    subtle_divider,
};

const MAX_VISIBLE_ENTRIES: usize = 150;

const DEFAULT_REPO_IDS: [Uuid; 4] = [
    Uuid::from_u128(0x0000_0000_0000_4000_8000_0000_0000_0001),
    Uuid::from_u128(0x0000_0000_0000_4000_8000_0000_0000_0002),
    Uuid::from_u128(0x0000_0000_0000_4000_8000_0000_0000_0003),
    Uuid::from_u128(0x0000_0000_0000_4000_8000_0000_0000_0004),
];

/// Returns `true` if `repo_id` belongs to one of the built-in default repositories.
pub fn is_default_repo(repo_id: Uuid) -> bool {
    DEFAULT_REPO_IDS.contains(&repo_id)
}

enum StoreCardAction {
    Install {
        url: String,
        title: String,
        sha256: Option<String>,
    },
    Open(String),
}

/// Renders the Apps workspace.
pub fn render_store_view(state: &mut AppState, ui: &mut Ui) {
    if state.store_entries.is_empty() && state.store_fetch_rx.is_none() && !state.store_auto_fetched
    {
        state.store_auto_fetched = true;
        state.refresh_store_repos();
    }

    page_header(
        ui,
        &state.theme,
        "Apps",
        "Install local APKs or browse open-source app catalogs",
    );
    ui.add_space(10.0);

    ScrollArea::vertical()
        .id_salt("apps_page_scroll")
        .auto_shrink([false, false])
        .show(ui, |ui| {
            render_local_and_url_install_bar(state, ui);
            ui.add_space(8.0);
            render_top_bar(state, ui);

            if state.store_install_rx.is_some() {
                ui.add_space(8.0);
                render_download_progress_card(state, ui);
            }

            ui.add_space(10.0);
            render_catalog_list(state, ui);
            ui.add_space(10.0);
            render_repositories_manager(state, ui);
        });
}

fn render_top_bar(state: &mut AppState, ui: &mut Ui) {
    let theme = state.theme.clone();
    let is_fetching = state.store_fetch_rx.is_some();
    let mut trigger_refresh = false;

    card_frame(&theme, false).show(ui, |ui| {
        ui.horizontal(|ui| {
            ui.label("Search:");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let label = if is_fetching {
                    "Refreshing..."
                } else {
                    "Refresh"
                };
                if ui
                    .add_enabled(!is_fetching, egui::Button::new(label))
                    .on_disabled_hover_text("Refreshing repositories...")
                    .clicked()
                {
                    trigger_refresh = true;
                }

                ui.add_space(6.0);
                let search_width = ui.available_width().max(120.0);
                ui.add(
                    egui::TextEdit::singleline(&mut state.store_search)
                        .hint_text("Filter by title, package ID, summary, or category...")
                        .desired_width(search_width),
                );
            });
        });

        ui.add_space(6.0);
        ui.horizontal_wrapped(|ui| {
            let all_selected = state.store_repo_filter.is_none();
            if segmented_pill(ui, &theme, all_selected, "All").clicked() {
                state.store_repo_filter = None;
            }

            let enabled_names: Vec<String> = state
                .repo_config
                .repos
                .iter()
                .filter(|r| r.enabled)
                .map(|r| r.name.clone())
                .collect();

            for repo_name in enabled_names {
                let selected = state.store_repo_filter.as_deref() == Some(repo_name.as_str());
                if segmented_pill(ui, &theme, selected, &repo_name).clicked() {
                    state.store_repo_filter = Some(repo_name);
                }
            }
        });
    });

    if trigger_refresh {
        state.refresh_store_repos();
    }
}

fn render_local_and_url_install_bar(state: &mut AppState, ui: &mut Ui) {
    let theme = state.theme.clone();
    let is_installing = state.store_install_rx.is_some();
    let mut trigger_local = false;
    let mut trigger_url_install = false;

    card_frame(&theme, false).show(ui, |ui| {
        ui.horizontal(|ui| {
            if ui
                .add_enabled_ui(!is_installing, |ui| {
                    accent_button(ui, &theme, "Install local APK / XAPK...")
                })
                .inner
                .on_disabled_hover_text("Download already in progress.")
                .clicked()
            {
                trigger_local = true;
            }

            ui.add_space(8.0);
            ui.label("Direct URL:");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let can_install_url =
                    !is_installing && !state.store_direct_url.trim().is_empty();
                let url_disabled_tip = if is_installing {
                    "Download already in progress."
                } else {
                    "Enter a direct .apk or .xapk URL first."
                };
                if ui
                    .add_enabled(can_install_url, egui::Button::new("Install URL"))
                    .on_disabled_hover_text(url_disabled_tip)
                    .clicked()
                {
                    trigger_url_install = true;
                }

                ui.add_space(6.0);
                let url_width = ui.available_width().max(100.0);
                ui.add(
                    egui::TextEdit::singleline(&mut state.store_direct_url)
                        .hint_text("https://example.com/app.apk or game.xapk")
                        .desired_width(url_width),
                );
            });
        });
    });

    if trigger_local {
        state.install_apk_via_dialog();
    }
    if trigger_url_install {
        let url = state.store_direct_url.trim().to_string();
        state.install_store_url(url, "Direct Package".to_string(), None);
    }
}

fn render_download_progress_card(state: &mut AppState, ui: &mut Ui) {
    let theme = state.theme.clone();
    let sem = semantic(&theme);
    let progress = state.store_progress.lock().ok().and_then(|g| *g);

    card_frame(&theme, true).show(ui, |ui| {
        ui.horizontal(|ui| {
            section_header(ui, &theme, "", "Downloading & Installing");
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if ui
                    .button(RichText::new("Cancel").color(sem.danger).strong())
                    .clicked()
                {
                    state.store_cancel.store(true, Ordering::Relaxed);
                }
            });
        });
        subtle_divider(ui, &theme);

        match progress {
            Some(p) => {
                let downloaded_mb = p.downloaded_bytes as f64 / (1024.0 * 1024.0);
                let (frac, size_text) = match p.total_bytes {
                    Some(total) if total > 0 => {
                        let total_mb = total as f64 / (1024.0 * 1024.0);
                        (
                            (p.downloaded_bytes as f32 / total as f32).clamp(0.0, 1.0),
                            format!("{downloaded_mb:.2} MB / {total_mb:.2} MB"),
                        )
                    }
                    _ => (0.0, format!("{downloaded_mb:.2} MB / ? MB")),
                };

                let bar = ProgressBar::new(frac)
                    .show_percentage()
                    .animate(true);
                ui.add(bar);
                ui.add_space(4.0);
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(size_text)
                            .font(FontId::new(11.5, FontFamily::Monospace)),
                    );
                    ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                        ui.label(
                            RichText::new(format!("{:.2} MB/s", p.speed_mb_s))
                                .font(FontId::new(11.5, FontFamily::Monospace))
                                .color(sem.running)
                                .strong(),
                        );
                    });
                });
            }
            None => {
                ui.add(ProgressBar::new(0.0).animate(true).text("Connecting..."));
            }
        }
    });
}

fn render_catalog_list(state: &mut AppState, ui: &mut Ui) {
    let theme = state.theme.clone();
    let muted = rgba_to_color32(theme.text_muted);
    let primary = rgba_to_color32(theme.text_primary);
    let is_installing = state.store_install_rx.is_some();
    let has_install_target = !state.cached_running.is_empty()
        || state.adb_devices.iter().any(|d| d.state == "device");
    let can_install = !is_installing && has_install_target;
    let install_disabled_tip = if is_installing {
        "Download already in progress."
    } else {
        "Start an instance or connect ADB to install."
    };

    let matches: Vec<StoreEntry> = search_entries(
        &state.store_entries,
        &state.store_search,
        state.store_repo_filter.as_deref(),
    )
    .into_iter()
    .cloned()
    .collect();

    let total_matches = matches.len();
    let visible_count = total_matches.min(MAX_VISIBLE_ENTRIES);
    let mut pending_action: Option<StoreCardAction> = None;

    ui.horizontal(|ui| {
        section_header(ui, &theme, "", "Catalog");
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let count_text = if total_matches > MAX_VISIBLE_ENTRIES {
                format!("Showing {visible_count} of {total_matches} apps (refine search)")
            } else {
                format!("{total_matches} app(s)")
            };
            ui.label(
                RichText::new(count_text)
                    .font(FontId::new(11.0, FontFamily::Monospace))
                    .color(muted),
            );
        });
    });
    ui.add_space(4.0);

    if matches.is_empty() {
        card_frame(&theme, false).show(ui, |ui| {
            ui.vertical_centered(|ui| {
                ui.add_space(12.0);
                ui.label(
                    RichText::new("No cached apps found. Click 'Refresh' above to fetch catalogs.")
                        .color(muted),
                );
                ui.add_space(12.0);
            });
        });
        return;
    }

    for entry in matches.iter().take(MAX_VISIBLE_ENTRIES) {
        let show_open = is_app_known_or_installed(state, entry);
        card_frame(&theme, false).show(ui, |ui| {
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    if ui
                        .add_enabled_ui(can_install, |ui| accent_button(ui, &theme, "Install"))
                        .inner
                        .on_disabled_hover_text(install_disabled_tip)
                        .clicked()
                    {
                        pending_action = Some(StoreCardAction::Install {
                            url: entry.download_url.clone(),
                            title: entry.title.clone(),
                            sha256: entry.sha256.clone(),
                        });
                    }

                    if show_open
                        && ui
                            .button("Open")
                            .on_hover_text("Open installed app via ADB")
                            .clicked()
                    {
                        pending_action = Some(StoreCardAction::Open(entry.package_name.clone()));
                    }

                    ui.add_space(8.0);
                    ui.with_layout(Layout::left_to_right(Align::Min), |ui| {
                        ui.vertical(|ui| {
                            ui.horizontal_wrapped(|ui| {
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&entry.title)
                                            .size(14.5)
                                            .color(primary)
                                            .strong(),
                                    )
                                    .truncate(),
                                );
                                let sem = semantic(&theme);
                                status_badge(ui, "", &entry.repo_name, sem.focus, false);
                                if !entry.version.is_empty() {
                                    status_badge(
                                        ui,
                                        "",
                                        &format!("v{}", entry.version),
                                        sem.running,
                                        false,
                                    );
                                }
                                if let Some(bytes) = entry.size_bytes {
                                    status_badge(ui, "", &format_size(bytes), sem.warn, false);
                                }
                            });
                            ui.add(
                                egui::Label::new(
                                    RichText::new(&entry.package_name)
                                        .font(FontId::new(11.0, FontFamily::Monospace))
                                        .color(muted),
                                )
                                .truncate(),
                            );
                        });
                    });
                });
            });

            if !entry.summary.trim().is_empty() {
                ui.add_space(4.0);
                ui.add(
                    egui::Label::new(RichText::new(&entry.summary).size(12.0).color(muted))
                        .truncate(),
                );
            }
        });
        ui.add_space(6.0);
    }

    match pending_action {
        Some(StoreCardAction::Install { url, title, sha256 }) => {
            state.install_store_url(url, title, sha256);
        }
        Some(StoreCardAction::Open(pkg)) => {
            state.launch_store_package(&pkg);
        }
        None => {}
    }
}

/// Returns `true` if `entry` has a matching input profile or was installed in the current session.
fn is_app_known_or_installed(state: &AppState, entry: &StoreEntry) -> bool {
    if state
        .profile_library
        .find_by_package(&entry.package_name)
        .is_some()
    {
        return true;
    }
    let install_marker = format!("Installed '{}'", entry.title);
    state.activity_log.iter().any(|line| {
        line.contains(&install_marker)
            || (!entry.package_name.is_empty()
                && line.contains("Installed ")
                && line.contains(&entry.package_name))
    })
}

fn render_repositories_manager(state: &mut AppState, ui: &mut Ui) {
    let theme = state.theme.clone();
    let muted = rgba_to_color32(theme.text_muted);
    let mut toggled_repo: Option<(Uuid, bool)> = None;
    let mut remove_repo_id: Option<Uuid> = None;
    let mut add_clicked = false;

    card_frame(&theme, false).show(ui, |ui| {
        let primary = rgba_to_color32(theme.text_primary);
        egui::CollapsingHeader::new(
            RichText::new("Repositories Manager")
                .size(14.0)
                .color(primary)
                .strong(),
        )
        .default_open(false)
        .show(ui, |ui| {
            subtle_divider(ui, &theme);
            let sem = semantic(&theme);
            for repo in &mut state.repo_config.repos {
                let is_custom = !is_default_repo(repo.id);
                ui.horizontal(|ui| {
                    if is_custom {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            if ui
                                .button(RichText::new("×").color(sem.danger).strong())
                                .on_hover_text("Remove custom repository")
                                .clicked()
                            {
                                remove_repo_id = Some(repo.id);
                            }

                            ui.add_space(6.0);
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                if ui.checkbox(&mut repo.enabled, &repo.name).changed() {
                                    toggled_repo = Some((repo.id, repo.enabled));
                                }
                                status_badge(ui, "", repo_kind_label(repo.kind), sem.focus, false);
                                ui.add(
                                    egui::Label::new(
                                        RichText::new(&repo.url)
                                            .font(FontId::new(10.5, FontFamily::Monospace))
                                            .color(muted),
                                    )
                                    .truncate(),
                                );
                            });
                        });
                    } else {
                        if ui.checkbox(&mut repo.enabled, &repo.name).changed() {
                            toggled_repo = Some((repo.id, repo.enabled));
                        }
                        status_badge(ui, "", repo_kind_label(repo.kind), sem.focus, false);
                        ui.add(
                            egui::Label::new(
                                RichText::new(&repo.url)
                                    .font(FontId::new(10.5, FontFamily::Monospace))
                                    .color(muted),
                            )
                            .truncate(),
                        );
                    }
                });
            }

            ui.add_space(8.0);
            subtle_divider(ui, &theme);
            ui.label(RichText::new("Add Custom Repository").strong());
            ui.add_space(4.0);

            ui.horizontal_wrapped(|ui| {
                ui.add(
                    egui::TextEdit::singleline(&mut state.new_repo_name)
                        .hint_text("Name")
                        .desired_width(140.0),
                );
                egui::ComboBox::from_id_salt("new_repo_kind_combo")
                    .selected_text(repo_kind_label(state.new_repo_kind))
                    .width(130.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut state.new_repo_kind,
                            RepoKind::FDroidIndex,
                            repo_kind_label(RepoKind::FDroidIndex),
                        );
                        ui.selectable_value(
                            &mut state.new_repo_kind,
                            RepoKind::GitHubReleases,
                            repo_kind_label(RepoKind::GitHubReleases),
                        );
                        ui.selectable_value(
                            &mut state.new_repo_kind,
                            RepoKind::CustomJson,
                            repo_kind_label(RepoKind::CustomJson),
                        );
                    });
                ui.add(
                    egui::TextEdit::singleline(&mut state.new_repo_url)
                        .hint_text("https://.../index-v1.json")
                        .desired_width(260.0),
                );
                if accent_button(ui, &theme, "+ Add Repo").clicked() {
                    add_clicked = true;
                }
            });
        });
    });

    if let Some((repo_id, enabled)) = toggled_repo {
        state.save_repo_config();
        state.reload_cached_store_entries();
        if enabled
            && matches!(load_cached_entries(repo_id), Ok(None))
            && state.store_fetch_rx.is_none()
        {
            state.refresh_store_repos();
        }
    }
    if let Some(repo_id) = remove_repo_id {
        state.remove_store_repo(repo_id);
    }
    if add_clicked {
        state.add_store_repo();
    }
}

fn repo_kind_label(kind: RepoKind) -> &'static str {
    match kind {
        RepoKind::FDroidIndex => "F-Droid Index",
        RepoKind::GitHubReleases => "GitHub Releases",
        RepoKind::CustomJson => "Custom JSON",
    }
}

fn format_size(bytes: u64) -> String {
    const MB: f64 = 1024.0 * 1024.0;
    const KB: f64 = 1024.0;
    if bytes as f64 >= MB {
        format!("{:.1} MB", bytes as f64 / MB)
    } else if bytes as f64 >= KB {
        format!("{:.0} KB", bytes as f64 / KB)
    } else {
        format!("{bytes} B")
    }
}

#[cfg(test)]
mod tests {
    use androplay_store::RepoConfig;

    use super::*;

    #[test]
    fn format_size_formats_units_cleanly() {
        assert_eq!(format_size(512), "512 B");
        assert_eq!(format_size(2048), "2 KB");
        assert_eq!(format_size(5 * 1024 * 1024), "5.0 MB");
    }

    #[test]
    fn default_repo_ids_match_repo_config_defaults() {
        for repo in &RepoConfig::default().repos {
            assert!(is_default_repo(repo.id));
        }
        assert!(!is_default_repo(Uuid::new_v4()));
    }
}
