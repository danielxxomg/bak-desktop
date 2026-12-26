//! Doctor screen: read-only checks, legacy-v1 notice, Omarchy exclusions, and broken symlinks.

use bak_client::{DoctorCheckStatus, DoctorData};
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::Button;
use gpui_kit::component::clipboard::Clipboard;
use gpui_kit::component::description_list::{DescriptionItem, DescriptionList};
use gpui_kit::component::group_box::GroupBox;
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{
    ActiveTheme as _, IconName, Sizable as _, StyledExt as _, h_flex, v_flex,
};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::{
    Context, ElementId, InteractiveElement as _, IntoElement, ParentElement as _, Styled as _, div,
};

use crate::shell::BakShell;

/// Renders the Doctor diagnostics workspace.
pub(crate) fn render_doctor(shell: &BakShell, cx: &mut Context<'_, BakShell>) -> impl IntoElement {
    let loading = shell.model.doctor.is_loading();
    let error = shell.model.doctor.error().map(ToOwned::to_owned);
    let doctor_opt = shell.model.doctor.value();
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
                        .child(div().text_xl().font_semibold().text_color(fg).child("Doctor"))
                        .child(
                            div()
                                .text_sm()
                                .text_color(muted)
                                .child("Read-only health, permissions, legacy-v1, Omarchy skips, and symlink checks"),
                        ),
                )
                .child(
                    Button::new("doctor-refresh")
                        .outline()
                        .small()
                        .icon(IconName::RefreshCw)
                        .label("Run Doctor")
                        .loading(loading)
                        .on_click(cx.listener(|this, _, _, cx| this.refresh_doctor(cx))),
                ),
        )
        .when_some(error, |el, err| {
            el.child(Alert::error("doctor-error", err).title("Doctor failed"))
        })
        .when_some(doctor_opt, |el, doctor| {
            el.when(doctor.v1_detected_read_only, |c| {
                c.child(
                    Alert::info(
                        "doctor-v1-notice",
                        "Legacy bak v1 config was detected and left untouched in readonly mode.",
                    )
                    .title("Legacy v1 preserved"),
                )
            })
            .child(render_checks_box(doctor, cx))
            .child(render_omarchy_box(doctor))
            .when(!doctor.broken_symlinks.is_empty(), |c| {
                c.child(render_broken_symlinks_box(doctor, cx))
            })
        })
}

fn render_checks_box(doctor: &DoctorData, cx: &Context<'_, BakShell>) -> impl IntoElement {
    let theme = cx.theme();
    let mut checks_col = v_flex().gap_2();
    for check in &doctor.checks {
        let tag = match check.status {
            DoctorCheckStatus::Pass => Tag::success().child("pass"),
            DoctorCheckStatus::Warn => Tag::warning().child("warn"),
            DoctorCheckStatus::Fail => Tag::danger().child("fail"),
            DoctorCheckStatus::Skip => Tag::secondary().child("skip"),
        };
        let row_id = ElementId::Name(format!("doctor-check-{}", check.id).into());
        let copy_id = ElementId::Name(format!("doctor-copy-{}", check.id).into());
        let copy_text = match &check.hint {
            Some(hint) => format!("{}: {} ({hint})", check.id, check.message),
            None => format!("{}: {}", check.id, check.message),
        };
        checks_col = checks_col.child(
            v_flex()
                .id(row_id)
                .p_3()
                .gap_1()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.border)
                .child(
                    h_flex()
                        .justify_between()
                        .items_center()
                        .gap_2()
                        .child(
                            h_flex().gap_2().items_center().child(tag).child(
                                div()
                                    .text_sm()
                                    .font_semibold()
                                    .text_color(theme.foreground)
                                    .child(check.id.clone()),
                            ),
                        )
                        .child(
                            Clipboard::new(copy_id)
                                .value(copy_text)
                                .tooltip("Copy diagnostic"),
                        ),
                )
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.foreground)
                        .child(check.message.clone()),
                )
                .when_some(check.hint.clone(), |c, hint| {
                    c.child(
                        div()
                            .text_xs()
                            .text_color(theme.muted_foreground)
                            .child(hint),
                    )
                }),
        );
    }

    GroupBox::new()
        .id("doctor-checks-box")
        .title(
            h_flex()
                .gap_2()
                .items_center()
                .child("Diagnostic Checks")
                .child(if doctor.healthy {
                    Tag::success().child("Healthy")
                } else {
                    Tag::danger().child("Issues found")
                }),
        )
        .child(checks_col)
}

fn render_omarchy_box(doctor: &DoctorData) -> impl IntoElement {
    GroupBox::new()
        .id("doctor-omarchy-box")
        .title("Omarchy Exclusions")
        .child(
            DescriptionList::horizontal()
                .columns(2)
                .bordered(true)
                .child(DescriptionItem::new("Detected").value(
                    if doctor.omarchy_exclusions.detected {
                        "Yes"
                    } else {
                        "No"
                    },
                ))
                .child(
                    DescriptionItem::new("Skipped symlinks")
                        .value(doctor.omarchy_exclusions.skipped_symlink_count.to_string()),
                )
                .child(DescriptionItem::new("Account store excluded").value(
                    if doctor.omarchy_exclusions.account_store_excluded {
                        "Yes (Tier-0)"
                    } else {
                        "No"
                    },
                ))
                .child(
                    DescriptionItem::new("Rule count")
                        .value(doctor.omarchy_exclusions.rules.len().to_string()),
                ),
        )
}

fn render_broken_symlinks_box(doctor: &DoctorData, cx: &Context<'_, BakShell>) -> impl IntoElement {
    let theme = cx.theme();
    let mut broken_col = v_flex().gap_2();
    for link in &doctor.broken_symlinks {
        broken_col = broken_col.child(
            v_flex()
                .id(ElementId::Name(
                    format!("broken-symlink-{}", link.path).into(),
                ))
                .p_2()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.border)
                .child(
                    div()
                        .text_sm()
                        .text_color(theme.foreground)
                        .child(link.path.clone()),
                )
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.muted_foreground)
                        .child(link.reason.clone()),
                ),
        );
    }
    GroupBox::new()
        .id("doctor-broken-symlinks")
        .title("Broken Symlinks")
        .child(broken_col)
}
