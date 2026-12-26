//! Two-phase Restore/Undo confirmation dialogs with `TOKEN_EXPIRED` / `DRIFT_CONFLICT` recovery.

use bak_client::{RestoreFileWire, RestoreTokenContext};
use gpui_kit::component::alert::Alert;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants as _};
use gpui_kit::component::description_list::{DescriptionItem, DescriptionList};
use gpui_kit::component::dialog::{DialogButtonProps, DialogContent};
use gpui_kit::component::scroll::ScrollableElement as _;
use gpui_kit::component::tag::Tag;
use gpui_kit::component::{ActiveTheme as _, WindowExt as _, h_flex, v_flex};
use gpui_kit::{App, Entity, ParentElement as _, Styled as _, Window, div};

use crate::shell::BakShell;

/// Opens the focus-trapped two-phase Restore/Undo confirmation dialog.
///
/// Uses explicit object+verb copy (`Restore "snap_..." (N files)?` / `Restore`),
/// never generic `Are you sure?` / `OK`.
pub(crate) fn open_restore_confirm_dialog(
    shell_entity: Entity<BakShell>,
    preview: &RestoreTokenContext,
    is_undo: bool,
    window: &mut Window,
    cx: &mut App,
) {
    let file_count = preview.files.len();
    let title = if is_undo {
        format!(
            "Undo to \"{}\" ({file_count} files)?",
            preview.target_snapshot_id
        )
    } else {
        format!(
            "Restore \"{}\" ({file_count} files)?",
            preview.target_snapshot_id
        )
    };
    let ok_label = if is_undo { "Undo Restore" } else { "Restore" };
    let needs_rerun = preview.needs_rerun_preview;
    let error_msg = preview.last_error.clone();
    let token_present = preview.has_active_token();
    let expires_label = preview
        .expires_at
        .clone()
        .unwrap_or_else(|| "cleared — re-run preview".to_string());
    let files = preview.files.clone();
    let warnings = preview.warnings.clone();
    let target_id = preview.target_snapshot_id.clone();
    let content_target_id = target_id.clone();

    let shell_for_ok = shell_entity.clone();
    let shell_for_rerun = shell_entity;

    window.open_dialog(cx, move |dialog, _, _| {
        let content_target = content_target_id.clone();
        let content_expires = expires_label.clone();
        let content_files = files.clone();
        let content_warnings = warnings.clone();
        let content_error = error_msg.clone();

        let dialog = dialog.title(title.clone()).content(move |_, _, cx| {
            build_restore_body(
                &content_target,
                &content_expires,
                &content_files,
                &content_warnings,
                content_error.as_deref(),
                needs_rerun,
                cx,
            )
        });

        if needs_rerun {
            let rerun_shell = shell_for_rerun.clone();
            let rerun_target = target_id.clone();
            return dialog.footer(
                h_flex().gap_2().justify_end().child(
                    Button::new("restore-rerun-preview")
                        .primary()
                        .label("Re-run preview")
                        .on_click(move |_, window, cx| {
                            window.close_dialog(cx);
                            rerun_shell.update(cx, |shell, cx| {
                                if is_undo {
                                    shell.start_undo_preview(window, cx);
                                } else {
                                    shell.start_restore_preview(rerun_target.clone(), window, cx);
                                }
                            });
                        }),
                ),
            );
        }

        let ok_shell = shell_for_ok.clone();
        dialog
            .button_props(
                DialogButtonProps::default()
                    .ok_text(ok_label)
                    .ok_variant(ButtonVariant::Danger)
                    .cancel_text("Cancel"),
            )
            .on_ok(move |_, window, cx| {
                if !token_present {
                    return false;
                }
                ok_shell.update(cx, |shell, cx| {
                    shell.apply_active_restore(window, cx);
                });
                true
            })
    });
}

fn build_restore_body(
    target_id: &str,
    expires_label: &str,
    files: &[RestoreFileWire],
    warnings: &[String],
    error_msg: Option<&str>,
    needs_rerun: bool,
    cx: &App,
) -> DialogContent {
    let theme = cx.theme();
    let mut body = v_flex().gap_3().child(
        DescriptionList::horizontal()
            .columns(2)
            .bordered(true)
            .child(DescriptionItem::new("Target snapshot").value(target_id.to_string()))
            .child(DescriptionItem::new("Token expires").value(expires_label.to_string()))
            .child(DescriptionItem::new("Files in plan").value(files.len().to_string()))
            .child(DescriptionItem::new("Safety backup").value("Created automatically")),
    );

    if let Some(err) = error_msg {
        body = body.child(Alert::error("restore-dialog-error", err.to_string()).title(
            if needs_rerun {
                "Preview invalidated"
            } else {
                "Restore failed"
            },
        ));
    }

    for (ix, warn) in warnings.iter().enumerate() {
        body = body.child(Alert::warning(
            gpui_kit::ElementId::Name(format!("restore-warn-{ix}").into()),
            warn.clone(),
        ));
    }

    let mut file_list = v_flex().gap_1().max_h_48().overflow_y_scrollbar();
    for entry in files {
        let tag = if entry.is_credential {
            Tag::warning().child("skip credential")
        } else {
            Tag::secondary().child(format!("{:?}", entry.action).to_lowercase())
        };
        file_list = file_list.child(
            h_flex()
                .justify_between()
                .items_center()
                .gap_2()
                .px_2()
                .py_1()
                .rounded(theme.radius)
                .border_1()
                .border_color(theme.border)
                .child(
                    div()
                        .text_xs()
                        .text_color(theme.foreground)
                        .truncate()
                        .child(entry.path.clone()),
                )
                .child(tag),
        );
    }
    DialogContent::new().child(body.child(file_list))
}
