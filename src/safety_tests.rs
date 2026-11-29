use serde_json::json;

use super::*;
use crate::openapi::HttpMethod::{Get, Patch};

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
