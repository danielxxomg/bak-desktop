//! Overview screen: repository state, credential posture, scheduler heartbeat, and quick actions.

use bak_client::{RepoState, StatusData};
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariants as _};
use gpui_kit::component::description_list::{DescriptionItem, DescriptionList};
use gpui_kit::component::group_box::GroupBox;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, Disableable as _, IconName, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{Context, IntoElement, ParentElement as _, Styled as _, div};

use crate::shell::BakShell;
use crate::state::{NavSection, format_bytes};

/// Renders the Overview workspace region.
pub(crate) fn render_overview(
    shell: &BakShell,
    cx: &mut Context<'_, BakShell>,
) -> impl IntoElement {
    let status_opt = shell.model.status.value();
    let status_err = shell.model.status.error().map(ToOwned::to_owned);
    let loading = shell.model.status.is_loading();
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
        .child(render_header(shell, loading, fg, muted, cx))
        .when_some(status_err, |this, err| {
            this.child(Alert::error("overview-status-error", err).title("Status unavailable"))
        })
        .when_some(status_opt, |this, status| {
            this.when(status.security.include_credentials, |el| {
                let since = status
                    .security
                    .include_credentials_enabled_at
                    .as_deref()
                    .unwrap_or("unknown");
                el.child(
                    Alert::warning(
                        "overview-creds-on",
                        format!(
                            "include_credentials is enabled (since {since}). Rotating OAuth/login files may be included in local snapshots."
                        ),
                    )
                    .title("CREDS ON"),
                )
            })
            .when(status.scheduler.stale, |el| {
                el.child(
                    Alert::warning(
                        "overview-sched-stale",
                        "Background scheduler heartbeat is overdue. Check Doctor or reinstall the timer in Settings.",
                    )
                    .title("Scheduler overdue"),
                )
            })
            .when(status.state == RepoState::Uninitialized, |el| {
                el.child(render_init_card(muted, cx))
            })
            .child(render_summary_box(status))
            .child(render_quick_actions(status.last_snapshot.is_some(), cx))
        })
}

fn render_header(
    shell: &BakShell,
    loading: bool,
    fg: gpui_kit::Hsla,
    muted: gpui_kit::Hsla,
    cx: &mut Context<'_, BakShell>,
) -> impl IntoElement {
    h_flex()
        .justify_between()
        .items_center()
        .gap_3()
        .child(
            v_flex()
                .gap_1()
                .child(
                    div()
                        .text_xl()
                        .font_semibold()
                        .text_color(fg)
                        .child("Overview"),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(muted)
                        .child("Exact local config history via bak wire/v1"),
                ),
        )
        .child(
            h_flex()
                .gap_2()
                .child(
                    Button::new("overview-refresh")
                        .outline()
                        .small()
                        .icon(IconName::RefreshCw)
                        .label("Refresh")
                        .loading(loading)
                        .on_click(cx.listener(|this, _, _, cx| this.refresh_status(cx))),
                )
                .child(
                    Button::new("overview-snap")
                        .primary()
                        .small()
                        .icon(IconName::Plus)
                        .label("Take Snapshot")
                        .loading(shell.model.snap_in_flight)
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.take_snapshot(Some(window), cx);
                        })),
                ),
        )
}

fn render_init_card(muted: gpui_kit::Hsla, cx: &mut Context<'_, BakShell>) -> impl IntoElement {
    GroupBox::new()
        .id("overview-init-card")
        .title("Initialize bak")
        .child(
            v_flex()
                .gap_3()
                .child(div().text_sm().text_color(muted).child(
                    "No snapshot store exists yet. Preview detected agents before initializing.",
                ))
                .child(
                    Button::new("overview-run-init-preview")
                        .primary()
                        .label("Run bak init preview")
                        .on_click(cx.listener(|this, _, window, cx| {
                            this.preview_init(window, cx);
                        })),
                ),
        )
}

fn render_summary_box(status: &StatusData) -> impl IntoElement {
    let state_tag = match status.state {
        RepoState::Clean => Tag::success().child("Clean"),
        RepoState::Drifted => Tag::warning().child("Drifted"),
        RepoState::Uninitialized => Tag::info().child("Uninitialized"),
        RepoState::Degraded => Tag::danger().child("Degraded"),
    };
    let last_snap_label = status
        .last_snapshot
        .as_ref()
        .map_or_else(|| "None yet".to_string(), |s| s.id.clone());
    let last_snap_time = status
        .last_snapshot
        .as_ref()
        .map_or_else(|| "—".to_string(), |s| s.created_at.clone());
    let store_size = status
        .last_snapshot
        .as_ref()
        .map_or_else(|| "0 B".to_string(), |s| format_bytes(s.dedup_bytes));
    let sched_label = if status.scheduler.installed {
        if status.scheduler.stale {
            format!("{:?} (overdue)", status.scheduler.backend)
        } else {
            format!("{:?} (healthy)", status.scheduler.backend)
        }
    } else {
        "Not installed".to_string()
    };

    GroupBox::new()
        .id("overview-summary-box")
        .title(
            h_flex()
                .gap_2()
                .items_center()
                .child("Repository Posture")
                .child(state_tag),
        )
        .child(
            DescriptionList::horizontal()
                .columns(2)
                .bordered(true)
                .child(
                    DescriptionItem::new("Drifted files").value(status.drifted_count.to_string()),
                )
                .child(
                    DescriptionItem::new("Tracked agents")
                        .value(status.tracked_agents.len().to_string()),
                )
                .child(DescriptionItem::new("Latest snapshot").value(last_snap_label))
                .child(DescriptionItem::new("Captured at").value(last_snap_time))
                .child(DescriptionItem::new("Store footprint").value(store_size))
                .child(
                    DescriptionItem::new("Store permissions")
                        .value(status.security.store_mode.clone()),
                )
                .child(DescriptionItem::new("Scheduler").value(sched_label))
                .child(DescriptionItem::new("Credentials").value(
                    if status.security.include_credentials {
                        "ON (warning)"
                    } else {
                        "OFF (default)"
                    },
                )),
        )
}

fn render_quick_actions(has_snapshot: bool, cx: &mut Context<'_, BakShell>) -> impl IntoElement {
    h_flex()
        .gap_2()
        .child(
            Button::new("overview-open-timeline")
                .outline()
                .icon(IconName::Calendar)
                .label("Inspect Timeline")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.select_section(NavSection::Timeline, cx);
                })),
        )
        .child(
            Button::new("overview-undo-preview")
                .outline()
                .icon(IconName::Undo)
                .label("Undo Last Restore…")
                .disabled(!has_snapshot)
                .on_click(cx.listener(|this, _, window, cx| {
                    this.start_undo_preview(window, cx);
                })),
        )
        .child(
            Button::new("overview-open-doctor")
                .ghost()
                .icon(IconName::Inspector)
                .label("Open Doctor")
                .on_click(cx.listener(|this, _, _, cx| {
                    this.select_section(NavSection::Doctor, cx);
                })),
        )
}
