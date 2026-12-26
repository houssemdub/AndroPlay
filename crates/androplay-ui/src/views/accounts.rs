//! Google Accounts manager view with DPAPI-encrypted credentials, Golden AVD binding,
//! and 1-click instance auto-login actions.

use androplay_core::format_last_used;
use egui::{FontFamily, FontId, RichText, Rounding, Stroke, Ui};
use uuid::Uuid;

use crate::state::{AppState, StatusLevel, AMBER, GREEN, RED};
use crate::theme_apply::{contrasting_text, rgba_to_color32, widget_radius};
use crate::ui_kit::{
    accent_button, card_frame, page_header, section_header, status_badge, subtle_divider,
};

/// Renders the Google Accounts management workspace.
pub fn render_accounts_view(state: &mut AppState, ui: &mut Ui) {
    page_header(
        ui,
        &state.theme,
        "Google Accounts",
        "Manage DPAPI-encrypted accounts, Golden AVDs, and 1-click instance login",
    );
    ui.add_space(10.0);

    let avds = state.runtimes.list_avds();
    render_add_account_card(state, ui, &avds);
    ui.add_space(12.0);
    render_accounts_list(state, ui, &avds);
}

fn render_add_account_card(state: &mut AppState, ui: &mut Ui, avds: &[String]) {
    let theme = state.theme.clone();
    let mut submit_add = false;

    card_frame(&theme, false).show(ui, |ui| {
        section_header(ui, &theme, "ADD", "Add Google Account");
        subtle_divider(ui, &theme);

        egui::Grid::new("add_google_account_grid")
            .num_columns(2)
            .spacing([12.0, 8.0])
            .show(ui, |ui| {
                ui.label("Label:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.new_account_label)
                        .hint_text("e.g. Main Gaming")
                        .desired_width(260.0),
                );
                ui.end_row();

                ui.label("Email:");
                ui.add(
                    egui::TextEdit::singleline(&mut state.new_account_email)
                        .hint_text("player@gmail.com")
                        .desired_width(260.0),
                );
                ui.end_row();

                ui.label("Password (optional, DPAPI-encrypted):");
                ui.add(
                    egui::TextEdit::singleline(&mut state.new_account_password)
                        .password(true)
                        .hint_text("Stored encrypted via Windows DPAPI")
                        .desired_width(260.0),
                );
                ui.end_row();

                ui.label("Golden AVD:");
                let selected_avd_text = state
                    .new_account_golden_avd
                    .as_deref()
                    .unwrap_or("None (fresh instance)");
                egui::ComboBox::from_id_salt("new_account_golden_avd_combo")
                    .selected_text(selected_avd_text)
                    .width(260.0)
                    .show_ui(ui, |ui| {
                        ui.selectable_value(
                            &mut state.new_account_golden_avd,
                            None,
                            "None (fresh instance)",
                        );
                        for avd in avds {
                            ui.selectable_value(
                                &mut state.new_account_golden_avd,
                                Some(avd.clone()),
                                avd,
                            );
                        }
                    });
                ui.end_row();
            });

        ui.add_space(8.0);
        if accent_button(ui, &theme, "+ Add Account").clicked() {
            submit_add = true;
        }
    });

    if submit_add {
        state.add_google_account();
    }
}

enum AccountRowAction {
    NewInstance(Uuid),
    AutoSignIn(Uuid),
    OpenSignIn(Uuid),
    TypeEmail(Uuid),
    CopyPassword(Uuid),
    SetGoldenAvd(Uuid, Option<String>),
    RequestDelete(Uuid),
    CancelDelete,
    ConfirmDelete(Uuid),
}

fn render_accounts_list(state: &mut AppState, ui: &mut Ui, avds: &[String]) {
    let theme = state.theme.clone();
    let accent = rgba_to_color32(theme.accent);
    let muted = rgba_to_color32(theme.text_muted);
    let primary = rgba_to_color32(theme.text_primary);

    ui.label(
        RichText::new(format!("STORED ACCOUNTS ({})", state.account_store.accounts.len()))
            .font(FontId::new(10.5, FontFamily::Monospace))
            .color(muted)
            .strong(),
    );
    ui.add_space(4.0);

    let accounts = state.account_store.accounts.clone();
    let confirm_delete_id = state.confirm_delete_account_id;
    let mut pending_action: Option<AccountRowAction> = None;

    egui::ScrollArea::vertical()
        .id_salt("accounts_scroll")
        .show(ui, |ui| {
            if accounts.is_empty() {
                card_frame(&theme, false).show(ui, |ui| {
                    ui.label(
                        RichText::new(
                            "No Google accounts stored yet. Add an account above to enable 1-click Golden AVD cloning and ADB sign-in.",
                        )
                        .color(muted),
                    );
                });
                return;
            }

            for account in &accounts {
                card_frame(&theme, false).show(ui, |ui| {
                    ui.horizontal_wrapped(|ui| {
                        ui.label(RichText::new(&account.label).size(15.5).color(primary).strong());
                        ui.label(
                            RichText::new(&account.email)
                                .font(FontId::new(12.0, FontFamily::Monospace))
                                .color(muted),
                        );

                        if account.encrypted_secret_hex.is_some() {
                            status_badge(ui, "✓", "DPAPI Secret", GREEN, false);
                        }

                        if let Some(avd) = account.golden_avd_name.as_deref() {
                            status_badge(ui, "", &format!("Golden AVD: {avd}"), accent, false);
                        } else {
                            status_badge(ui, "", "No Golden AVD", muted, false);
                        }

                        ui.label(
                            RichText::new(format!(
                                "Last Used: {}",
                                format_last_used(account.last_used_at)
                            ))
                            .font(FontId::new(11.0, FontFamily::Monospace))
                            .color(muted),
                        );
                    });

                    ui.add_space(8.0);
                    let signin_busy = state.adb_signin_rx.is_some();
                    ui.horizontal_wrapped(|ui| {
                        if accent_button(ui, &theme, "+ New Instance (Auto-Login)").clicked() {
                            pending_action = Some(AccountRowAction::NewInstance(account.id));
                        }
                        let auto_label = if signin_busy {
                            "Signing In..."
                        } else {
                            "Auto Sign-In (ADB)"
                        };
                        if ui
                            .add_enabled(!signin_busy, egui::Button::new(auto_label))
                            .clicked()
                        {
                            pending_action = Some(AccountRowAction::AutoSignIn(account.id));
                        }
                        if ui.button("Open Sign-In (ADB)").clicked() {
                            pending_action = Some(AccountRowAction::OpenSignIn(account.id));
                        }
                        if ui.button("Type Email (ADB)").clicked() {
                            pending_action = Some(AccountRowAction::TypeEmail(account.id));
                        }
                        if ui
                            .add_enabled(
                                account.encrypted_secret_hex.is_some(),
                                egui::Button::new("Copy Password"),
                            )
                            .clicked()
                        {
                            pending_action = Some(AccountRowAction::CopyPassword(account.id));
                        }

                        ui.separator();
                        ui.label("Golden AVD:");
                        let mut selected_avd = account.golden_avd_name.clone();
                        let current_label = selected_avd.as_deref().unwrap_or("None");
                        egui::ComboBox::from_id_salt(("account_golden_avd", account.id))
                            .selected_text(current_label)
                            .width(160.0)
                            .show_ui(ui, |ui| {
                                if ui
                                    .selectable_value(&mut selected_avd, None, "None")
                                    .changed()
                                {
                                    pending_action =
                                        Some(AccountRowAction::SetGoldenAvd(account.id, None));
                                }
                                for avd in avds {
                                    if ui
                                        .selectable_value(
                                            &mut selected_avd,
                                            Some(avd.clone()),
                                            avd,
                                        )
                                        .changed()
                                    {
                                        pending_action = Some(AccountRowAction::SetGoldenAvd(
                                            account.id,
                                            Some(avd.clone()),
                                        ));
                                    }
                                }
                            });

                        ui.separator();
                        if confirm_delete_id == Some(account.id) {
                            let confirm_btn = egui::Button::new(
                                RichText::new("Confirm Delete?")
                                    .color(contrasting_text(RED))
                                    .strong(),
                            )
                            .fill(RED)
                            .stroke(Stroke::new(1.0_f32, AMBER))
                            .rounding(Rounding::same(widget_radius(&theme)));
                            if ui.add(confirm_btn).clicked() {
                                pending_action = Some(AccountRowAction::ConfirmDelete(account.id));
                            }
                            if ui.button("Cancel").clicked() {
                                pending_action = Some(AccountRowAction::CancelDelete);
                            }
                        } else if ui.button("Delete").clicked() {
                            pending_action = Some(AccountRowAction::RequestDelete(account.id));
                        }
                    });
                });
                ui.add_space(6.0);
            }
        });

    if let Some(action) = pending_action {
        match action {
            AccountRowAction::NewInstance(id) => state.create_instance_for_account(id),
            AccountRowAction::AutoSignIn(id) => state.start_auto_google_signin(id),
            AccountRowAction::OpenSignIn(id) => state.open_google_signin_on_adb(id),
            AccountRowAction::TypeEmail(id) => state.type_account_email_on_adb(id),
            AccountRowAction::CopyPassword(id) => match state.decrypt_account_password(id) {
                Ok(Some(secret)) => {
                    ui.ctx().copy_text(secret);
                    state.notify(
                        StatusLevel::Success,
                        "Copied decrypted password to clipboard",
                    );
                }
                Ok(None) => {
                    state.notify(
                        StatusLevel::Warning,
                        "No DPAPI password stored for this account.",
                    );
                }
                Err(err) => {
                    state.notify(
                        StatusLevel::Error,
                        format!("Failed to decrypt password: {err}"),
                    );
                }
            },
            AccountRowAction::SetGoldenAvd(id, avd) => {
                if let Some(acc) = state
                    .account_store
                    .accounts
                    .iter_mut()
                    .find(|a| a.id == id)
                {
                    acc.golden_avd_name = avd.clone();
                }
                if let Err(err) = state.account_store.save(&state.accounts_path) {
                    state.notify(StatusLevel::Error, format!("Failed to save accounts: {err}"));
                } else {
                    state.saved_account_store = state.account_store.clone();
                    let msg = match avd {
                        Some(name) => format!("Bound Golden AVD '{name}'"),
                        None => "Cleared Golden AVD binding".to_string(),
                    };
                    state.notify(StatusLevel::Success, msg);
                }
            }
            AccountRowAction::RequestDelete(id) => {
                state.confirm_delete_account_id = Some(id);
            }
            AccountRowAction::CancelDelete => {
                state.confirm_delete_account_id = None;
            }
            AccountRowAction::ConfirmDelete(id) => {
                let removed_email = state
                    .account_store
                    .accounts
                    .iter()
                    .position(|a| a.id == id)
                    .map(|idx| state.account_store.accounts.remove(idx).email);
                state.confirm_delete_account_id = None;

                // Clear dangling account_id references on instances.
                for inst in &mut state.config.instances {
                    if inst.account_id == Some(id) {
                        inst.account_id = None;
                    }
                }

                if let Err(err) = state.account_store.save(&state.accounts_path) {
                    state.notify(StatusLevel::Error, format!("Failed to save accounts: {err}"));
                } else {
                    state.saved_account_store = state.account_store.clone();
                    if let Some(email) = removed_email {
                        state.notify(StatusLevel::Info, format!("Deleted account '{email}'"));
                    }
                }
            }
        }
    }
}
