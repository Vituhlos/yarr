//! Which upstream calls must be confirmed by the user before Yarr sends them.
//!
//! The one rule every MCP gate shares: **every `DELETE`**, plus the reviewed calls
//! below that destroy data or take a service down with any other method. Some
//! services do that over `GET`, so the method alone says nothing about safety.
//! Generated operations and the raw `api_*` passthrough go through the same
//! function, so the passthrough cannot be used to skip confirmation.

use reqwest::Url;
use serde_json::Value;

use crate::config::{ServiceKind, SonarrApi};
use crate::openapi::HttpMethod::{self, Delete, Get, Post, Put};

/// `(kinds, method, path template)`. `{…}` matches exactly one segment and the
/// API version is a placeholder so an upgrade to a new version keeps matching.
/// Plex rules also apply to `GET`, which its clients use for the same actions.
pub(crate) const DESTRUCTIVE_ROUTES: &[(&[ServiceKind], HttpMethod, &str)] = {
    use ServiceKind::{Jellyfin, Overseerr, Plex, Prowlarr, Qbittorrent, Radarr, Sonarr};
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
        // deletes every custom discover slider
        (&[Overseerr], Get, "/api/{v}/settings/discover/reset"),
        // can delete downloaded files (`deleteFiles=true`); GET is refused upstream
        (&[Qbittorrent], Post, "/api/v2/torrents/delete"),
        (&[Qbittorrent], Post, "/api/v2/app/shutdown"),
    ]
};

/// `name` values of `POST /api/{v}/command` that permanently delete data.
const DESTRUCTIVE_COMMANDS: &[&str] = &["cleanuprecyclebin", "clearblocklist"];

/// SABnzbd `mode` values that destroy data or stop the service.
const SABNZBD_MODES: &[&str] = &["shutdown", "del_config", "set_config_default"];

/// SABnzbd `mode` + `name` pairs that delete jobs, files, logs or API keys.
const SABNZBD_SUBCOMMANDS: &[(&str, &[&str])] = &[
    (
        "queue",
        &["delete", "delete_nzf", "purge", "change_complete_action"],
    ),
    ("history", &["delete"]),
    ("status", &["delete_orphan", "delete_all_orphan"]),
    ("config", &["purge_log_files", "set_apikey", "set_nzbkey"]),
];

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
        "api_get" => Get,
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

    match kind {
        // both multiplex every action over one path, with any method
        ServiceKind::Tautulli => return tautulli_is_destructive(query, body),
        ServiceKind::Sabnzbd => return sabnzbd_is_destructive(query, body),
        ServiceKind::Sonarr | ServiceKind::Radarr | ServiceKind::Prowlarr
            if method == Post
                && matches_template(&route, "/api/{v}/command")
                && fields(body, "name")
                    .any(|name| DESTRUCTIVE_COMMANDS.contains(&name.as_str())) =>
        {
            return true;
        }
        ServiceKind::Bazarr
            if method == Post
                && matches_template(&route, "/api/system")
                && values(query, body, "action").any(|action| action == "shutdown") =>
        {
            return true;
        }
        _ => {}
    }
    DESTRUCTIVE_ROUTES.iter().any(|(kinds, verb, template)| {
        (*verb == method || (kind == ServiceKind::Plex && method == Get))
            && kinds.contains(&kind)
            && matches_template(&route, template)
    })
}

fn tautulli_is_destructive(query: &str, body: Option<&Value>) -> bool {
    values(query, body, "cmd").any(|cmd| {
        cmd.starts_with("delete_")
            || matches!(
                cmd.as_str(),
                "terminate_session" | "import_database" | "import_config" | "sql"
            )
    })
}

fn sabnzbd_is_destructive(query: &str, body: Option<&Value>) -> bool {
    let names: Vec<String> = values(query, body, "name").collect();
    values(query, body, "mode").any(|mode| {
        SABNZBD_MODES.contains(&mode.as_str())
            || SABNZBD_SUBCOMMANDS.iter().any(|(parent, subcommands)| {
                *parent == mode
                    && names
                        .iter()
                        .any(|name| subcommands.contains(&name.as_str()))
            })
    })
}

/// Every value of parameter `name` in the query string and the body, trimmed and
/// lower-cased. Repeated parameters are all returned: any of them may win upstream.
fn values<'a>(
    query: &'a str,
    body: Option<&'a Value>,
    name: &'a str,
) -> impl Iterator<Item = String> + 'a {
    url::form_urlencoded::parse(query.as_bytes())
        .filter(move |(key, _)| key.eq_ignore_ascii_case(name))
        .map(|(_, value)| value.into_owned())
        .chain(fields(body, name))
        .map(|value| value.trim().to_ascii_lowercase())
}

/// Every top-level string of a JSON object whose key is `name` ignoring case, lower-cased.
/// The upstream .NET services bind names that way, and with several spellings the last one
/// wins there, so all of them count.
fn fields<'a>(body: Option<&'a Value>, name: &'a str) -> impl Iterator<Item = String> + 'a {
    body.and_then(Value::as_object)
        .into_iter()
        .flatten()
        .filter(move |(key, _)| key.eq_ignore_ascii_case(name))
        .filter_map(|(_, value)| value.as_str())
        .map(str::to_ascii_lowercase)
}

/// The path as an upstream router would read it. It first goes through the same
/// `Url::set_path` as `build_url`, which drops tabs and newlines and resolves `.`
/// segments; then percent decoding, lower case, no empty segments.
fn segments(path: &str) -> Vec<String> {
    let mut url = Url::parse("http://upstream.invalid").expect("static URL is valid");
    url.set_path(path);
    url.path()
        .split('/')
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
