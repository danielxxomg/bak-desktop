//! Timeline & Diff screen: paginated snapshot history paired with redacted `diff::Diff`.

use bak_client::SnapshotSummaryWire;
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::Button;
use gpui_kit::component::diff::Diff;
use gpui_kit::component::resizable::{h_resizable, resizable_panel};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, IconName, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, ElementId, Hsla, InteractiveElement as _, IntoElement, ParentElement as _, Pixels,
    StatefulInteractiveElement as _, Styled as _, div,
};

use crate::shell::BakShell;
use crate::state::format_bytes;

#[derive(Clone, Copy)]
struct RowColors {
    fg: Hsla,
    muted: Hsla,
    accent: Hsla,
    bg: Hsla,
    primary: Hsla,
    border: Hsla,
    radius: Pixels,
}

/// Renders the Timeline / Diff split workspace.
pub(crate) fn render_timeline(
    shell: &BakShell,
    cx: &mut Context<'_, BakShell>,
) -> impl IntoElement + use<> {
    let list_loading = shell.model.timeline.list_status.is_loading();
    let (fg, border) = {
        let theme = cx.theme();
        (theme.foreground, theme.border)
    };
    let list_col = render_snapshot_list(shell, list_loading, cx);
    let diff_body = render_diff_pane(shell, cx);

    v_flex()
        .size_full()
        .min_h_0()
        .min_w_0()
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .p_4()
                .border_b_1()
                .border_color(border)
                .child(
                    div()
                        .text_xl()
                        .font_semibold()
                        .text_color(fg)
                        .child("Timeline"),
                )
                .child(
                    Button::new("timeline-refresh")
                        .outline()
                        .small()
                        .icon(IconName::RefreshCw)
                        .label("Refresh")
                        .loading(list_loading)
                        .on_click(cx.listener(|this, _, _, cx| this.refresh_timeline(cx))),
                ),
        )
        .child(
            div().flex_1().min_h_0().min_w_0().child(
                h_resizable("timeline-split")
                    .child(resizable_panel().child(list_col))
                    .child(resizable_panel().child(diff_body)),
            ),
        )
}

fn render_snapshot_list(
    shell: &BakShell,
    list_loading: bool,
    cx: &mut Context<'_, BakShell>,
) -> impl IntoElement + use<> {
    let colors = {
        let theme = cx.theme();
        RowColors {
            fg: theme.foreground,
            muted: theme.muted_foreground,
            accent: theme.accent,
            bg: theme.background,
            primary: theme.primary,
            border: theme.border,
            radius: theme.radius,
        }
    };
    let has_next = shell.model.timeline.next_cursor.is_some();
    let selected_id = shell.model.timeline.selected_snapshot_id.as_deref();
    let list_err = shell
        .model
        .timeline
        .list_status
        .error()
        .map(ToOwned::to_owned);

    let mut list_col = v_flex()
        .size_full()
        .min_h_0()
        .p_3()
        .gap_2()
        .overflow_y_scrollbar();

    if let Some(err) = list_err {
        list_col = list_col.child(Alert::error("timeline-list-error", err));
    }

    if shell.model.timeline.snapshots.is_empty() && !list_loading {
        list_col =
            list_col.child(div().p_4().text_sm().text_color(colors.muted).child(
                "No snapshots recorded yet. Take a snapshot from Overview to inspect history.",
            ));
    } else {
        for snap in &shell.model.timeline.snapshots {
            let is_selected = selected_id == Some(snap.id.as_str());
            list_col = list_col.child(render_snapshot_row(snap, is_selected, colors, cx));
        }
    }

    if has_next {
        list_col = list_col.child(
            Button::new("timeline-load-more")
                .outline()
                .small()
                .label("Load More Snapshots")
                .loading(list_loading)
                .on_click(cx.listener(|this, _, _, cx| this.load_more_snapshots(cx))),
        );
    }
    list_col
}

fn render_snapshot_row(
    snap: &SnapshotSummaryWire,
    is_selected: bool,
    colors: RowColors,
    cx: &mut Context<'_, BakShell>,
) -> impl IntoElement + use<> {
    let title = snap
        .label
        .as_deref()
        .map_or_else(|| snap.id.clone(), ToOwned::to_owned);
    let meta = format!(
        "{} • {} • {} files • {}",
        snap.created_at,
        snap.reason.as_str(),
        snap.file_count,
        format_bytes(snap.dedup_bytes)
    );
    let select_id = snap.id.clone();
    let restore_target = snap.id.clone();

    v_flex()
        .id(ElementId::Name(format!("snap-row-{}", snap.id).into()))
        .w_full()
        .p_3()
        .gap_1()
        .rounded(colors.radius)
        .border_1()
        .border_color(if is_selected {
            colors.primary
        } else {
            colors.border
        })
        .bg(if is_selected {
            colors.accent
        } else {
            colors.bg
        })
        .on_click(cx.listener(move |this, _, _, cx| {
            this.select_snapshot(select_id.clone(), cx);
        }))
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .gap_2()
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(colors.fg)
                        .truncate()
                        .child(title),
                )
                .when(snap.contains_credentials, |el| {
                    el.child(Tag::warning().child("creds"))
                }),
        )
        .child(div().text_xs().text_color(colors.muted).child(meta))
        .child(
            h_flex().justify_end().pt_1().child(
                Button::new(ElementId::Name(format!("snap-restore-{}", snap.id).into()))
                    .outline()
                    .xsmall()
                    .icon(IconName::Undo)
                    .label("Restore Snapshot…")
                    .on_click(cx.listener(move |this, _, window, cx| {
                        this.start_restore_preview(restore_target.clone(), window, cx);
                    })),
            ),
        )
}

fn render_diff_pane(shell: &BakShell, cx: &Context<'_, BakShell>) -> impl IntoElement + use<> {
    let theme = cx.theme();
    let heading = shell
        .model
        .timeline
        .selected_snapshot_id
        .as_deref()
        .map_or_else(
            || "Diff vs live".to_string(),
            |id| format!("Diff: {id} -> live"),
        );

    v_flex()
        .size_full()
        .min_h_0()
        .min_w_0()
        .child(
            h_flex()
                .justify_between()
                .items_center()
                .p_3()
                .border_b_1()
                .border_color(theme.border)
                .child(
                    div()
                        .text_sm()
                        .font_semibold()
                        .text_color(theme.foreground)
                        .child(heading),
                )
                .child(Tag::secondary().child("redacted")),
        )
        .when_some(shell.model.timeline.diff.error(), |el, err| {
            el.child(
                div()
                    .p_3()
                    .child(Alert::error("timeline-diff-error", err.to_string())),
            )
        })
        .when(shell.model.timeline.diff.is_loading(), |el| {
            el.child(
                div()
                    .p_4()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("Loading redacted diff…"),
            )
        })
        .child(
            div()
                .flex_1()
                .min_h_0()
                .min_w_0()
                .child(Diff::new(&shell.diff_state).line_number(true)),
        )
}
