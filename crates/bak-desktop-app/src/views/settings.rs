//! Settings screen: allowlisted `bak config`, `binaryPath`, scheduler cadence, desktop prefs, export/import.

use bak_client::{ScheduleInterval, SymlinkPolicy};
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::form::{Field, Form};
use gpui_kit::component::group_box::GroupBox;
use gpui_kit::component::input::Input;
use gpui_kit::component::radio::RadioGroup;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::switch::Switch;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Sizable as _, StyledExt as _, WindowExt as _,
    h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, IntoElement, ParentElement as _, Styled as _, div};

use crate::shell::BakShell;

const SYMLINK_POLICIES: [SymlinkPolicy; 4] = [
    SymlinkPolicy::PlatformDefault,
    SymlinkPolicy::PreserveRelative,
    SymlinkPolicy::CopyContent,
    SymlinkPolicy::Skip,
];

const INTERVALS: [ScheduleInterval; 4] = [
    ScheduleInterval::FiveMinutes,
    ScheduleInterval::FifteenMinutes,
    ScheduleInterval::ThirtyMinutes,
    ScheduleInterval::OneHour,
];

/// Renders the Settings workspace.
pub(crate) fn render_settings(
    shell: &BakShell,
    cx: &mut Context<'_, BakShell>,
) -> impl IntoElement {
    let error_banner = shell.model.settings.error_feedback.clone();
    let ok_banner = shell.model.settings.status_feedback.clone();
    let (fg, muted) = {
        let theme = cx.theme();
        (theme.foreground, theme.muted_foreground)
    };

    v_flex()
        .size_full()
        .min_h_0()
        .min_w_0()
        .overflow_y_scrollbar()
        .p_6()
        .gap_5()
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .child(
                    v_flex()
                        .gap_1()
                        .child(
                            div()
                                .text_xl()
                                .font_semibold()
                                .text_color(fg)
                                .child("Settings"),
                        )
                        .child(div().text_sm().text_color(muted).child(
                            "Allowlisted bak/v2/config.toml keys and local desktop preferences",
                        )),
                )
                .child(
                    Button::new("settings-refresh")
                        .outline()
                        .small()
                        .icon(IconName::RefreshCw)
                        .label("Reload")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.refresh_settings(Some(window), cx);
                        })),
                ),
        )
        .when_some(error_banner, |el, err| {
            el.child(Alert::error("settings-error-banner", err).title("Settings action failed"))
        })
        .when_some(ok_banner, |el, msg| {
            el.child(Alert::success("settings-ok-banner", msg))
        })
        .child(render_cli_and_desktop_box(shell, muted, cx))
        .child(render_config_box(shell, cx))
        .child(render_schedule_box(shell, cx))
        .child(render_bundles_box(muted, cx))
}

fn render_cli_and_desktop_box(
    shell: &BakShell,
    muted: gpui_kit::Hsla,
    cx: &mut Context<'_, BakShell>,
) -> impl IntoElement {
    GroupBox::new()
        .id("settings-cli-box")
        .title("bak CLI & Desktop Integration")
        .child(
            Form::new()
                .child(
                    Field::new()
                        .label("binaryPath (machine-local)")
                        .child(Input::new(&shell.binary_path_input)),
                )
                .child(
                    Field::new().label_indent(false).child(
                        Switch::new("settings-notifications")
                            .label("Desktop notifications (home paths redacted)")
                            .checked(shell.model.prefs.notifications_enabled)
                            .on_change(cx.listener(|this, checked, _, cx| {
                                this.model.prefs.notifications_enabled = *checked;
                                cx.notify();
                            })),
                    ),
                )
                .child(
                    Field::new().label_indent(false).child(
                        Switch::new("settings-hotkey")
                            .label("Global shortcut Ctrl+Shift+Alt+B (opt-in)")
                            .checked(shell.model.prefs.hotkey_enabled)
                            .on_change(cx.listener(|this, checked, _, cx| {
                                this.toggle_hotkey(*checked, cx);
                            })),
                    ),
                )
                .child(
                    Field::new().label("Tray status").child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(shell.tray.status_message().to_string()),
                    ),
                )
                .child(
                    Field::new().label("Shortcut status").child(
                        div()
                            .text_xs()
                            .text_color(muted)
                            .child(shell.hotkey.status_message().to_string()),
                    ),
                )
                .footer(
                    Button::new("settings-apply-binary")
                        .outline()
                        .label("Apply binaryPath")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.apply_binary_path(window, cx);
                        })),
                ),
        )
}

fn render_config_box(shell: &BakShell, cx: &mut Context<'_, BakShell>) -> impl IntoElement {
    let cfg_opt = shell.model.settings.config.value();
    let creds_on = cfg_opt.is_some_and(|c| c.include_credentials);
    let saving = shell.model.settings.save_tracker.is_saving();
    let selected_policy_ix = shell
        .model
        .settings
        .selected_symlink_policy
        .or_else(|| cfg_opt.map(|c| c.symlink_policy))
        .and_then(|p| {
            SYMLINK_POLICIES
                .iter()
                .position(|candidate| *candidate == p)
        });

    GroupBox::new()
        .id("settings-config-box")
        .title("Allowlisted bak Configuration")
        .child(
            Form::new()
                .child(
                    Field::new()
                        .label("debounce_seconds")
                        .child(Input::new(&shell.debounce_input)),
                )
                .child(
                    Field::new()
                        .label("volatile_debounce_seconds")
                        .child(Input::new(&shell.volatile_debounce_input)),
                )
                .child(
                    Field::new().label("symlink_policy").child(
                        RadioGroup::new("settings-symlink-policy")
                            .children([
                                "platform-default",
                                "preserve-relative",
                                "copy-content",
                                "skip",
                            ])
                            .selected_index(selected_policy_ix)
                            .on_change(cx.listener(|this, ix, _, cx| {
                                if let Some(&policy) = SYMLINK_POLICIES.get(*ix) {
                                    this.model.settings.selected_symlink_policy = Some(policy);
                                    this.save_symlink_policy(policy, cx);
                                }
                            })),
                    ),
                )
                .child(
                    Field::new().label_indent(false).child(
                        Switch::new("settings-include-credentials")
                            .label("include_credentials (Tier-1 opt-in, OFF by default)")
                            .checked(creds_on)
                            .on_change(cx.listener(|this, checked, window, cx| {
                                if *checked {
                                    let shell_entity = cx.entity();
                                    window.open_alert_dialog(cx, move |alert, _, _| {
                                        let ok_entity = shell_entity.clone();
                                        alert
                                            .title("Enable include_credentials?")
                                            .description(
                                                "This allows rotating OAuth/login files in local snapshots and undo. Exports still require --include-credentials, --confirm-credentials, and mandatory age encryption.",
                                            )
                                            .ok_text("Enable Credentials")
                                            .ok_variant(ButtonVariant::Danger)
                                            .cancel_text("Keep OFF")
                                            .on_ok(move |_, _, cx| {
                                                ok_entity.update(cx, |shell, cx| {
                                                    shell.save_include_credentials(true, cx);
                                                });
                                                true
                                            })
                                    });
                                } else {
                                    this.save_include_credentials(false, cx);
                                }
                            })),
                    ),
                )
                .footer(
                    Button::new("settings-save-debounce")
                        .primary()
                        .label("Save Debounce Settings")
                        .disabled(saving)
                        .loading(saving)
                        .on_click(cx.listener(|this, _, _, cx| {
                            this.save_debounce_settings(cx);
                        })),
                ),
        )
}

fn render_schedule_box(shell: &BakShell, cx: &mut Context<'_, BakShell>) -> impl IntoElement {
    let selected_interval_ix = INTERVALS
        .iter()
        .position(|candidate| *candidate == shell.model.settings.selected_interval);

    GroupBox::new()
        .id("settings-schedule-box")
        .title("Background Scheduler")
        .child(
            v_flex()
                .gap_3()
                .child(
                    RadioGroup::new("settings-interval")
                        .children(["5m", "15m", "30m", "1h"])
                        .selected_index(selected_interval_ix)
                        .on_change(cx.listener(|this, ix, _, cx| {
                            if let Some(&interval) = INTERVALS.get(*ix) {
                                this.model.settings.selected_interval = interval;
                                cx.notify();
                            }
                        })),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("schedule-install")
                                .outline()
                                .label("Install / Update Timer")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.install_scheduler(cx);
                                })),
                        )
                        .child(
                            Button::new("schedule-remove")
                                .danger()
                                .label("Remove Timer")
                                .on_click(cx.listener(|this, _, _, cx| {
                                    this.remove_scheduler(cx);
                                })),
                        ),
                ),
        )
}

fn render_bundles_box(muted: gpui_kit::Hsla, cx: &mut Context<'_, BakShell>) -> impl IntoElement {
    GroupBox::new()
        .id("settings-bundles-box")
        .title("Portable Encrypted Bundles (age)")
        .child(
            v_flex()
                .gap_3()
                .child(
                    div().text_xs().text_color(muted).child(
                        "Pick a destination folder or bundle file natively. Passphrases are never stored in settings or passed on argv.",
                    ),
                )
                .child(
                    h_flex()
                        .gap_2()
                        .child(
                            Button::new("settings-pick-export")
                                .outline()
                                .icon(IconName::FolderOpen)
                                .label("Choose Export Folder…")
                                .on_click(cx.listener(|_, _, window, cx| {
                                    BakShell::pick_export_folder(window, cx);
                                })),
                        )
                        .child(
                            Button::new("settings-pick-import")
                                .outline()
                                .icon(IconName::FileText)
                                .label("Choose Bundle to Import…")
                                .on_click(cx.listener(|_, _, window, cx| {
                                    BakShell::pick_import_bundle_file(window, cx);
                                })),
                        ),
                ),
        )
}
