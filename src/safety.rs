//! Which upstream calls must be confirmed by the user before Yarr sends them.
//!
//! The one rule every MCP gate shares: **every `DELETE`**, plus the reviewed
//! `POST`/`PUT` (and Tautulli `GET`) calls below that destroy data or take a
//! service down. Generated operations and the raw `api_*` passthrough go through
//! the same function, so the passthrough cannot be used to skip confirmation.

use serde_json::Value;

use crate::config::{ServiceKind, SonarrApi};
use crate::openapi::HttpMethod::{self, Delete, Post, Put};

/// `(kinds, method, path template)`. `{…}` matches exactly one segment and the
/// API version is a placeholder so an upgrade to a new version keeps matching.
pub(crate) const DESTRUCTIVE_ROUTES: &[(&[ServiceKind], HttpMethod, &str)] = {
    use ServiceKind::{Jellyfin, Plex, Prowlarr, Qbittorrent, Radarr, Sonarr};
    const ARR: &[ServiceKind] = &[Sonarr, Radarr, Prowlarr];
    &[
        // restoring a backup overwrites the current database and settings
        (ARR, Post, "/api/{v}/system/backup/restore/upload"),
        (ARR, Post, "/api/{v}/system/backup/restore/{id}"),
        (ARR, Post, "/api/{v}/system/shutdown"),
        (&[Jellyfin], Post, "/Backup/Restore"),
        (&[Jellyfin], Post, "/System/Shutdown"),
        // permanently removes trashed items / unused metadata files
        (&[Plex], Put, "/library/sections/{id}/emptyTrash"),
        (&[Plex], Put, "/library/clean/bundles"),
        (&[Plex], Post, "/status/sessions/terminate"),
        // can delete downloaded files (`deleteFiles=true`)
        (&[Qbittorrent], Post, "/api/v2/torrents/delete"),
        (&[Qbittorrent], Post, "/api/v2/app/shutdown"),
    ]
};

/// `name` values of `POST /api/{v}/command` that permanently delete data.
const DESTRUCTIVE_COMMANDS: &[&str] = &["cleanuprecyclebin", "clearblocklist"];

/// A generated operation by name; unknown names are left to dispatch to reject.
pub(crate) fn op_is_destructive(kind: ServiceKind, op: &str, body: Option<&Value>) -> bool {
    [SonarrApi::V3, SonarrApi::V5]
        .into_iter()
        .filter_map(|api| crate::openapi::find_operation_for(kind, api, op))
        .any(|spec| call_is_destructive(kind, spec.method, spec.path, body))
}

/// A raw `api_get` / `api_post` / `api_put` passthrough.
pub(crate) fn passthrough_is_destructive(
    kind: ServiceKind,
    action: &str,
    path: Option<&str>,
    body: Option<&Value>,
) -> bool {
    let method = match action {
        "api_get" => HttpMethod::Get,
        "api_post" => Post,
        "api_put" => Put,
        _ => return false,
    };
    path.is_some_and(|path| call_is_destructive(kind, method, path, body))
}

/// Whether a call to `path` (query string allowed) needs confirmation.
pub(crate) fn call_is_destructive(
    kind: ServiceKind,
    method: HttpMethod,
    path: &str,
    body: Option<&Value>,
) -> bool {
    if method == Delete {
        return true;
    }
    let (route, query) = path.split_once('?').unwrap_or((path, ""));
    let route = segments(route);

    if kind == ServiceKind::Tautulli {
        return tautulli_is_destructive(query, body);
    }
    if method == Post
        && matches!(
            kind,
            ServiceKind::Sonarr | ServiceKind::Radarr | ServiceKind::Prowlarr
        )
        && matches_template(&route, "/api/{v}/command")
        && field(body, "name").is_some_and(|name| DESTRUCTIVE_COMMANDS.contains(&name.as_str()))
    {
        return true;
    }
    DESTRUCTIVE_ROUTES.iter().any(|(kinds, verb, template)| {
        *verb == method && kinds.contains(&kind) && matches_template(&route, template)
    })
}

/// Tautulli multiplexes everything over `/api/v2?cmd=…`, including deletes.
fn tautulli_is_destructive(query: &str, body: Option<&Value>) -> bool {
    let destructive = |cmd: &str| {
        let cmd = cmd.trim().to_ascii_lowercase();
        cmd.starts_with("delete_")
            || matches!(
                cmd.as_str(),
                "terminate_session" | "import_database" | "import_config"
            )
    };
    url::form_urlencoded::parse(query.as_bytes())
        .any(|(key, value)| key.eq_ignore_ascii_case("cmd") && destructive(&value))
        || field(body, "cmd").is_some_and(|cmd| destructive(&cmd))
}

/// A top-level string field of a JSON object, matched and returned case-insensitively
/// (the upstream .NET services bind property names that way).
fn field(body: Option<&Value>, name: &str) -> Option<String> {
    body?
        .as_object()?
        .iter()
        .find(|(key, _)| key.eq_ignore_ascii_case(name))
        .and_then(|(_, value)| value.as_str())
        .map(str::to_ascii_lowercase)
}

/// Normalise a path the way a lenient upstream router would read it: percent
/// decoded, lower case, without empty segments or a trailing slash.
fn segments(path: &str) -> Vec<String> {
    path.split('/')
        .filter(|segment| !segment.is_empty())
        .map(|segment| {
            crate::yarr::percent_decode(segment)
                .unwrap_or_else(|_| segment.to_string())
                .to_ascii_lowercase()
        })
        .collect()
}

fn matches_template(route: &[String], template: &str) -> bool {
    let template: Vec<&str> = template
        .split('/')
        .filter(|part| !part.is_empty())
        .collect();
    route.len() == template.len()
        && route
            .iter()
            .zip(template)
            .all(|(segment, part)| part.starts_with('{') || segment.eq_ignore_ascii_case(part))
}

#[cfg(test)]
#[path = "safety_tests.rs"]
mod tests;
