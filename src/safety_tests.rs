use serde_json::json;

use super::*;
use crate::config::ServiceConfig;
use crate::openapi::HttpMethod::Patch;

fn post(kind: ServiceKind, path: &str) -> bool {
    call_is_destructive(kind, Post, path, None)
}

#[test]
fn every_delete_needs_confirmation() {
    for kind in [
        ServiceKind::Sonarr,
        ServiceKind::Plex,
        ServiceKind::Tautulli,
    ] {
        assert!(call_is_destructive(kind, Delete, "/anything", None));
    }
}

#[test]
fn restore_and_shutdown_are_destructive_in_any_spelling() {
    for path in [
        "/api/v3/system/backup/restore/7",
        "/api/v3/system/backup/restore/upload",
        "/API/V3/System/Backup/Restore/7/",
        "/api/v3//system/shutdown",
        "/api/v3/system/shut%64own?force=true",
        "/api/v5/system/shutdown",
    ] {
        assert!(post(ServiceKind::Sonarr, path), "{path}");
    }
    assert!(post(ServiceKind::Prowlarr, "/api/v1/system/shutdown"));
    assert!(post(ServiceKind::Jellyfin, "/Backup/Restore"));
    assert!(post(ServiceKind::Qbittorrent, "/api/v2/torrents/delete"));
    assert!(call_is_destructive(
        ServiceKind::Plex,
        Put,
        "/library/sections/3/emptyTrash",
        None
    ));
}

#[test]
fn ordinary_writes_run_without_confirmation() {
    for (kind, path) in [
        (ServiceKind::Sonarr, "/api/v3/series"),
        (ServiceKind::Sonarr, "/api/v3/system/restart"),
        (ServiceKind::Qbittorrent, "/api/v2/torrents/stop"),
        (ServiceKind::Overseerr, "/api/v1/request"),
    ] {
        assert!(!post(kind, path), "{path}");
    }
    assert!(!call_is_destructive(
        ServiceKind::Plex,
        Put,
        "/library/sections/3",
        None
    ));
    assert!(!call_is_destructive(
        ServiceKind::Sonarr,
        Patch,
        "/api/v3/system/shutdown",
        None
    ));
}

#[test]
fn only_destructive_arr_commands_need_confirmation() {
    let run = |body: Value| {
        call_is_destructive(ServiceKind::Radarr, Post, "/api/v3/command", Some(&body))
    };
    assert!(run(json!({ "name": "CleanUpRecycleBin" })));
    assert!(run(json!({ "Name": "clearblocklist" })));
    assert!(!run(json!({ "name": "RefreshMovie" })));
    assert!(!run(json!({})));
    // a second spelling of the key must not hide the command from the check
    assert!(run(
        json!({ "Name": "RefreshMovie", "name": "CleanUpRecycleBin" })
    ));
    assert!(run(
        json!({ "Name": "CleanUpRecycleBin", "name": "RefreshMovie" })
    ));
}

#[test]
fn tautulli_delete_commands_are_destructive_even_as_get() {
    let get = |path: &str| call_is_destructive(ServiceKind::Tautulli, Get, path, None);
    assert!(get("/api/v2?cmd=delete_library&section_id=1"));
    assert!(get("/api/v2?cmd=get_activity&cmd=delete%5Fhistory"));
    assert!(get("/api/v2?CMD=Terminate_Session"));
    assert!(!get("/api/v2?cmd=get_history"));
    assert!(!get("/api/v2?cmd=refresh_libraries_list"));
}

#[test]
fn state_destroying_get_calls_need_confirmation() {
    let get = |kind, path: &str| call_is_destructive(kind, Get, path, None);
    assert!(get(
        ServiceKind::Overseerr,
        "/api/v1/settings/discover/reset"
    ));
    assert!(op_is_destructive(
        ServiceKind::Overseerr,
        "get_settings_discover_reset",
        None
    ));
    assert!(get(
        ServiceKind::Plex,
        "/status/sessions/terminate?sessionId=abc&reason=x"
    ));
    assert!(get(ServiceKind::Plex, "/library/sections/3/emptyTrash"));
    assert!(!get(ServiceKind::Plex, "/status/sessions"));
    assert!(!get(ServiceKind::Overseerr, "/api/v1/settings/discover"));
    assert!(!get(ServiceKind::Sonarr, "/api/v3/system/status"));
}

#[test]
fn destructive_sabnzbd_calls_need_confirmation_with_any_method() {
    for query in [
        "mode=shutdown",
        "mode=queue&name=delete&value=all&del_files=1",
        "mode=queue&name=purge",
        "mode=queue&name=delete_nzf&value=a&value2=b",
        "mode=history&name=delete&value=all",
        "mode=status&name=delete_all_orphan",
        "mode=config&name=set_apikey",
        "MODE=Del_Config&section=servers",
        "mode=version&mode=shut%64own",
    ] {
        for method in [Get, Post] {
            let path = format!("/api?{query}");
            assert!(
                call_is_destructive(ServiceKind::Sabnzbd, method, &path, None),
                "{query}"
            );
        }
    }
    assert!(call_is_destructive(
        ServiceKind::Sabnzbd,
        Post,
        "/api",
        Some(&json!({ "mode": "history", "name": "delete" }))
    ));
    for query in [
        "mode=queue",
        "mode=history&limit=5",
        "mode=queue&name=pause&value=a",
        "mode=addurl&name=delete",
    ] {
        let path = format!("/api?{query}");
        assert!(
            !call_is_destructive(ServiceKind::Sabnzbd, Get, &path, None),
            "{query}"
        );
    }
}

#[test]
fn tautulli_sql_and_bazarr_shutdown_need_confirmation() {
    assert!(call_is_destructive(
        ServiceKind::Tautulli,
        Get,
        "/api/v2?cmd=sql&query=x",
        None
    ));
    assert!(post(ServiceKind::Bazarr, "/api/system?action=shutdown"));
    assert!(!post(ServiceKind::Bazarr, "/api/system?action=restart"));
}

/// Spellings that `build_url` rewrites into a destructive route before sending.
#[test]
fn path_rewrites_done_by_the_transport_do_not_skip_confirmation() {
    let service = ServiceConfig {
        name: "sonarr".into(),
        kind: ServiceKind::Sonarr,
        base_url: "http://sonarr.invalid".into(),
        ..ServiceConfig::default()
    };
    for path in [
        "/api/v3/./system/shutdown",
        "/api/v3/%2e/system/shutdown",
        "/api/v3/system/shut\ndown",
        "/api/v3/system/shut\tdown",
        "/api/v3/sys\rtem/shutdown",
    ] {
        let sent = crate::yarr::build_url(&service, path).expect("transport accepts the path");
        assert_eq!(sent.path(), "/api/v3/system/shutdown", "{path:?}");
        assert!(post(ServiceKind::Sonarr, path), "{path:?}");
    }
}

/// A spec update must not silently orphan a rule: each route of a spec-backed
/// kind still has to exist among the generated operations.
#[test]
fn destructive_routes_exist_in_the_generated_specs() {
    for (kinds, method, template) in DESTRUCTIVE_ROUTES {
        for kind in *kinds {
            let operations = crate::openapi::operations_for_kind(*kind);
            if operations.is_empty() {
                continue;
            }
            assert!(
                operations.iter().any(
                    |op| op.method == *method && matches_template(&segments(op.path), template)
                ),
                "{} has no {} {template}",
                kind.as_str(),
                method.as_str()
            );
        }
    }
}
