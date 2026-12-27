//! Integration tests for `bak-client` against frozen `bak-cli` `wire/v1` fixtures.

use bak_client::commands::{
    build_config_set, build_diff, build_export, build_import, build_init, build_list,
    build_restore_apply, build_restore_preview, build_schedule_install, build_snap,
};
use bak_client::state::{ConfigSaveTracker, RequestGuard, RestoreTokenContext};
use bak_client::wire::{
    parse_diff_envelope, parse_doctor_envelope, parse_envelope, parse_envelope_raw,
    parse_import_envelope, parse_list_envelope, parse_restore_envelope, parse_snap_envelope,
    parse_status_envelope,
};
use bak_client::{
    BakClient, ClientError, ConfigData, ConfigKey, ConfigValueUpdate, ExportAuth, ExportData,
    ExportRequest, FakeRunner, ImportAuth, ImportData, ImportRequest, InitData, RepoState,
    RestorePhase, ScheduleData, ScheduleInterval, SnapshotReason, SymlinkPolicy, WireCommand,
    WireErrorCode,
};
use zeroize::Zeroizing;

#[expect(
    clippy::expect_used,
    reason = "integration test helper loads committed fixture"
)]
fn fixture(name: &str) -> String {
    let path = format!("{}/../../tests/fixtures/{name}", env!("CARGO_MANIFEST_DIR"));
    std::fs::read_to_string(&path).expect("fixture file must exist")
}

#[test]
fn parses_all_golden_wire_v1_fixtures() {
    let status = parse_status_envelope(&fixture("status.json"), Some(0)).unwrap();
    assert_eq!(status.data.state, RepoState::Drifted);
    assert_eq!(status.data.drifted_count, 3);
    assert!(!status.data.security.include_credentials);

    let snap = parse_snap_envelope(&fixture("snap.json"), Some(0)).unwrap();
    assert!(snap.data.created);
    assert_eq!(snap.data.reason, SnapshotReason::Hook);

    let list = parse_list_envelope(&fixture("list.json"), Some(0)).unwrap();
    assert_eq!(list.data.snapshots.len(), 2);
    assert!(list.data.next_cursor.is_some());

    let diff = parse_diff_envelope(&fixture("diff.json"), Some(0)).unwrap();
    assert_eq!(diff.data.files.len(), 6);
    assert!(diff.data.files[4].redacted);

    let preview = parse_restore_envelope(
        &fixture("restore-preview.json"),
        WireCommand::Restore,
        Some(0),
    )
    .unwrap();
    assert_eq!(preview.data.phase, RestorePhase::Preview);
    assert_eq!(
        preview.data.confirm_token.as_deref(),
        Some("ctok_e5f6a7b8c9d01234")
    );

    let applied =
        parse_restore_envelope(&fixture("restore.json"), WireCommand::Restore, Some(0)).unwrap();
    assert_eq!(applied.data.phase, RestorePhase::Applied);
    assert_eq!(applied.data.restored_count, 2);

    let undo = parse_restore_envelope(&fixture("undo.json"), WireCommand::Undo, Some(0)).unwrap();
    assert_eq!(undo.data.phase, RestorePhase::Applied);
    assert_eq!(undo.command, WireCommand::Undo);

    let doctor = parse_doctor_envelope(&fixture("doctor.json"), Some(0)).unwrap();
    assert!(doctor.data.healthy);
    assert!(doctor.data.v1_detected_read_only);
    assert_eq!(doctor.data.broken_symlinks.len(), 1);

    let err = parse_envelope_raw(&fixture("envelope.json"), WireCommand::Restore, Some(3))
        .expect_err("error envelope must return Err");
    assert_eq!(err.wire_code(), Some(WireErrorCode::DriftConflict));
    assert!(err.is_token_or_drift_error());
}

#[test]
fn restore_parser_enforces_exact_9_data_keys_and_3_file_keys() {
    let base: serde_json::Value = serde_json::from_str(&fixture("restore.json")).unwrap();

    // Missing nullable key must fail even though Rust field is Option<String>.
    let mut missing = base.clone();
    missing["data"]
        .as_object_mut()
        .unwrap()
        .remove("confirm_token");
    let err = parse_restore_envelope(&missing.to_string(), WireCommand::Restore, Some(0))
        .expect_err("missing confirm_token must fail");
    assert!(matches!(err, ClientError::ContractViolation { .. }));

    // Extra key on RestoreData must fail.
    let mut extra = base.clone();
    extra["data"]
        .as_object_mut()
        .unwrap()
        .insert("extra".into(), serde_json::json!(true));
    let err = parse_restore_envelope(&extra.to_string(), WireCommand::Restore, Some(0))
        .expect_err("extra key on RestoreData must fail");
    assert!(matches!(err, ClientError::ContractViolation { .. }));

    // Extra key on RestoreFileWire must fail.
    let mut extra_file = base.clone();
    extra_file["data"]["files"][0]
        .as_object_mut()
        .unwrap()
        .insert(
            "mapped_target".into(),
            serde_json::json!("{{HOME}}/.claude"),
        );
    let err = parse_restore_envelope(&extra_file.to_string(), WireCommand::Restore, Some(0))
        .expect_err("extra key on RestoreFileWire must fail");
    assert!(matches!(err, ClientError::ContractViolation { .. }));

    // Missing key on RestoreFileWire must fail.
    let mut missing_file = base;
    missing_file["data"]["files"][0]
        .as_object_mut()
        .unwrap()
        .remove("is_credential");
    let err = parse_restore_envelope(&missing_file.to_string(), WireCommand::Restore, Some(0))
        .expect_err("missing key on RestoreFileWire must fail");
    assert!(matches!(err, ClientError::ContractViolation { .. }));
}

#[test]
fn diff_parser_rejects_unredacted_secret_hunk() {
    let mut diff: serde_json::Value = serde_json::from_str(&fixture("diff.json")).unwrap();
    diff["data"]["files"][4]["hunk"] = serde_json::json!("+TOKEN=super-secret");
    let err = parse_diff_envelope(&diff.to_string(), Some(0))
        .expect_err("redacted entry with raw hunk must be rejected");
    assert!(matches!(err, ClientError::ContractViolation { .. }));
}

#[test]
fn argv_builders_use_attached_flags_and_never_leak_passphrases() {
    let snap = build_snap(Some("--not-a-flag"), SnapshotReason::Manual, true).unwrap();
    assert!(snap.args.contains(&"--label=--not-a-flag".to_string()));

    let list = build_list(50, Some("-cur_abc"), Some("claude")).unwrap();
    assert!(list.args.contains(&"--cursor=-cur_abc".to_string()));
    assert!(list.args.contains(&"--agent=claude".to_string()));

    let diff = build_diff(
        Some("snap_20261225T041812Z_a1b2c3d4"),
        Some("live"),
        Some(".claude/settings.json"),
        false,
        100,
    )
    .unwrap();
    assert!(
        diff.args
            .contains(&"--path=.claude/settings.json".to_string())
    );
    assert!(!diff.args.iter().any(|a| a.contains("show-secrets")));
    assert!(diff.args.contains(&"--".to_string()));

    let preview = build_restore_preview(
        Some("snap_20261225T041812Z_a1b2c3d4"),
        &[".claude/settings.json".into()],
    )
    .unwrap();
    assert!(preview.args.contains(&"--dry-run".to_string()));
    assert!(
        preview
            .args
            .contains(&"--path=.claude/settings.json".to_string())
    );

    let apply = build_restore_apply(
        Some("snap_20261225T041812Z_a1b2c3d4"),
        &[],
        "ctok_e5f6a7b8c9d01234",
    )
    .unwrap();
    assert!(
        apply
            .args
            .contains(&"--confirm-token=ctok_e5f6a7b8c9d01234".to_string())
    );

    let secret = "correct-horse-battery-staple";
    let export = build_export(&ExportRequest {
        to_dir: "/tmp/bak-export".into(),
        auth: ExportAuth::PassphraseStdin(Zeroizing::new(secret.into())),
        include_credentials: true,
        confirm_credentials: true,
        dry_run: true,
    })
    .unwrap();
    assert!(export.args.contains(&"--passphrase-stdin".to_string()));
    assert!(export.args.contains(&"--to=/tmp/bak-export".to_string()));
    assert!(!export.args.iter().any(|a| a.contains(secret)));
    assert_eq!(
        export.stdin.as_deref().map(Vec::as_slice),
        Some(b"correct-horse-battery-staple\n".as_slice())
    );

    let unconfirmed_export = build_export(&ExportRequest {
        to_dir: "/tmp/bak-export".into(),
        auth: ExportAuth::Recipient("age1pq1abcdefghijklmnopqrstuvwxyz0123456789".into()),
        include_credentials: true,
        confirm_credentials: false,
        dry_run: true,
    });
    assert!(unconfirmed_export.is_err());

    let import = build_import(
        &ImportRequest {
            bundle_path: "/tmp/-weird.bakbundle.age".into(),
            auth: ImportAuth::PassphraseStdin(Zeroizing::new(secret.into())),
            agents: vec!["claude".into()],
            include_credentials: false,
        },
        None,
    )
    .unwrap();
    assert!(!import.args.iter().any(|a| a.contains(secret)));
    let dd = import.args.iter().position(|a| a == "--").unwrap();
    assert_eq!(import.args[dd + 1], "/tmp/-weird.bakbundle.age");

    assert!(build_init(true, true, ScheduleInterval::FifteenMinutes, "default").is_err());
    assert!(build_schedule_install(ScheduleInterval::FiveMinutes, "BAD SLUG").is_err());

    let cfg = build_config_set(ConfigValueUpdate::SymlinkPolicy(SymlinkPolicy::CopyContent));
    assert_eq!(
        cfg.args,
        vec!["config", "set", "--json", "symlink_policy", "copy-content"]
    );
}

#[test]
fn parses_init_config_schedule_export_and_import_envelopes() {
    let init_json = r#"{
        "schema_version": 1, "ok": true, "command": "init",
        "data": {
            "dry_run": true, "detected_agents": ["claude"], "store_ready": true,
            "scheduler_action": "skipped",
            "hook_snippets": [{"agent": "claude", "target_path": ".claude/settings.json", "snippet": "{}"}],
            "mcp_snippet": "bak mcp", "warnings": []
        },
        "warnings": [], "error": null
    }"#;
    let init: InitData = parse_envelope(init_json, WireCommand::Init, Some(0))
        .unwrap()
        .data;
    assert!(init.dry_run);

    let cfg_json = r#"{
        "schema_version": 1, "ok": true, "command": "config",
        "data": {
            "action": "show", "include_credentials": false,
            "include_credentials_enabled_at": null,
            "debounce_seconds": 30, "volatile_debounce_seconds": 900,
            "symlink_policy": "platform-default", "key": null, "value": null
        },
        "warnings": [], "error": null
    }"#;
    let cfg: ConfigData = parse_envelope(cfg_json, WireCommand::Config, Some(0))
        .unwrap()
        .data;
    assert_eq!(cfg.volatile_debounce_seconds, 900);

    let sched_json = r#"{
        "schema_version": 1, "ok": true, "command": "schedule",
        "data": {
            "action": "status", "profile": "default", "backend": "systemd-user",
            "installed": true, "enabled": true, "interval_seconds": 900
        },
        "warnings": [], "error": null
    }"#;
    let sched: ScheduleData = parse_envelope(sched_json, WireCommand::Schedule, Some(0))
        .unwrap()
        .data;
    assert!(sched.installed);

    let export_json = r#"{
        "schema_version": 1, "ok": true, "command": "export",
        "data": {
            "mode": "age", "snapshot_id": "snap_20261225T041812Z_a1b2c3d4",
            "dry_run": true, "entry_count": 4, "plaintext_bytes": 1000,
            "ciphertext_bytes": null, "contains_credentials": false,
            "skipped_credential_count": 1
        },
        "warnings": [], "error": null
    }"#;
    let export: ExportData = parse_envelope(export_json, WireCommand::Export, Some(0))
        .unwrap()
        .data;
    assert!(!export.contains_credentials);

    let import_json = r#"{
        "schema_version": 1, "ok": true, "command": "import",
        "data": {
            "phase": "preview", "target_snapshot_id": "snap_20261225T041812Z_a1b2c3d4",
            "confirm_token": "ctok_e5f6a7b8c9d01234",
            "expires_at": "2026-12-25T04:36:00Z", "safety_snapshot_id": null,
            "restored_count": 0, "skipped_credential_count": 0,
            "files": [{"path": ".claude/settings.json", "action": "restore", "is_credential": false, "mapped_target": "{{HOME}}/.claude/settings.json"}],
            "warnings": [], "source_platform": "linux", "target_platform": "macos",
            "filtered_agents": ["claude"]
        },
        "warnings": [], "error": null
    }"#;
    let import: ImportData = parse_import_envelope(import_json, Some(0)).unwrap().data;
    assert_eq!(
        import.files[0].mapped_target.as_deref(),
        Some("{{HOME}}/.claude/settings.json")
    );
}

#[test]
fn fake_runner_drives_bak_client_and_state_guards() {
    let runner = FakeRunner::new();
    runner.push_ok_stdout(fixture("status.json"));
    runner.push_err_stdout(3, fixture("envelope.json"));
    runner.push_ok_stdout(fixture("restore-preview.json"));
    runner.push_ok_stdout(fixture("restore.json"));

    let client = BakClient::new("bak", runner.clone()).unwrap();
    let status = client.status().unwrap();
    assert_eq!(status.data.drifted_count, 3);

    let err = client
        .restore_apply(
            Some("snap_20261225T030000Z_11223344"),
            &[],
            "ctok_e5f6a7b8c9d01234",
        )
        .unwrap_err();
    assert_eq!(err.wire_code(), Some(WireErrorCode::DriftConflict));

    let preview = client
        .restore_preview(Some("snap_20261225T030000Z_11223344"), &[])
        .unwrap();
    let mut ctx = RestoreTokenContext::from_preview(&preview.data, vec![]).unwrap();
    assert!(ctx.has_active_token());
    ctx.record_apply_error(&err);
    assert!(!ctx.has_active_token());
    assert!(ctx.needs_rerun_preview);

    let applied = client
        .restore_apply(
            Some("snap_20261225T030000Z_11223344"),
            &[],
            "ctok_e5f6a7b8c9d01234",
        )
        .unwrap();
    assert_eq!(applied.data.restored_count, 2);

    assert_eq!(runner.recorded().len(), 4);

    let mut guard = RequestGuard::new();
    let s1 = guard.begin();
    let s2 = guard.begin();
    assert!(!guard.is_current(s1));
    assert!(guard.is_current(s2));

    let mut save_tracker = ConfigSaveTracker::new();
    let c1 = save_tracker.begin_save();
    let c2 = save_tracker.begin_save();
    assert!(!save_tracker.finish_save(c1));
    assert!(save_tracker.is_saving());
    assert!(save_tracker.finish_save(c2));
    assert!(!save_tracker.is_saving());

    // Ensure ConfigKey enum stays exercised cleanly.
    assert_eq!(
        ConfigKey::IncludeCredentials.as_str(),
        "include_credentials"
    );
}

#[cfg(unix)]
#[test]
fn process_runner_enforces_timeout_and_stdout_bounds() {
    use std::time::Duration;

    use bak_client::runner::{CommandRequest, CommandRunner, ProcessRunner};

    let runner = ProcessRunner;

    let timeout_err = runner
        .run(&CommandRequest {
            binary_path: "/bin/sh".into(),
            args: vec!["-c".into(), "sleep 5".into()],
            stdin: None,
            timeout: Duration::from_millis(80),
            max_stdout_bytes: 1024,
            max_stderr_bytes: 1024,
        })
        .unwrap_err();
    assert!(matches!(timeout_err, ClientError::Timeout { .. }));

    let limit_err = runner
        .run(&CommandRequest {
            binary_path: "/bin/sh".into(),
            args: vec!["-c".into(), "printf '0123456789abcdef'".into()],
            stdin: None,
            timeout: Duration::from_secs(5),
            max_stdout_bytes: 8,
            max_stderr_bytes: 1024,
        })
        .unwrap_err();
    assert!(matches!(
        limit_err,
        ClientError::OutputLimitExceeded {
            stream: "stdout",
            max_bytes: 8
        }
    ));

    let echo = runner
        .run(&CommandRequest {
            binary_path: "/bin/sh".into(),
            args: vec!["-c".into(), "cat".into()],
            stdin: Some(Zeroizing::new(b"stdin-ok\n".to_vec())),
            timeout: Duration::from_secs(5),
            max_stdout_bytes: 1024,
            max_stderr_bytes: 1024,
        })
        .unwrap();
    assert_eq!(echo.stdout, "stdin-ok\n");
}
