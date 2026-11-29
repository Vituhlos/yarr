use serde_json::json;

use super::*;
use crate::config::{ServiceKind, YarrConfig};

#[test]
fn reads_the_reported_version() {
    let read = |info| reported_version(&info).ok();
    assert_eq!(
        read(json!({ "current": "v3", "deprecated": [] })),
        Some(SonarrApi::V3)
    );
    assert_eq!(
        read(json!({ "current": "v5", "deprecated": ["v3"] })),
        Some(SonarrApi::V5)
    );
    assert_eq!(read(json!({ "current": "v6" })), None);
    assert_eq!(read(json!("<html>")), None);
}

fn sonarr(api_version: SonarrApi) -> YarrService {
    let config = YarrConfig {
        services: vec![ServiceConfig {
            name: "sonarr".into(),
            kind: ServiceKind::Sonarr,
            base_url: "http://127.0.0.1:1".into(),
            api_key: Some("test".into()),
            api_version,
            ..ServiceConfig::default()
        }],
    };
    YarrService::new(YarrClient::new(&config).expect("client builds"), config)
}

#[tokio::test]
async fn an_unreachable_instance_falls_back_to_v3() {
    let service = sonarr(SonarrApi::Auto).detect_api_versions().await;
    assert_eq!(service.services[0].api_version, SonarrApi::V3);
}

#[test]
fn the_catalog_follows_the_selected_generation() {
    let has = |api, path: &str| {
        sonarr(api)
            .codemode_catalog()
            .iter()
            .any(|entry| entry.path() == path)
    };
    // v5 renamed "notification" to "connection"
    assert!(has(SonarrApi::V3, "sonarr.get_notification"));
    assert!(!has(SonarrApi::V3, "sonarr.get_connection"));
    assert!(has(SonarrApi::V5, "sonarr.get_connection"));
    assert!(!has(SonarrApi::V5, "sonarr.get_notification"));
}

#[test]
fn every_v5_delete_asks_for_confirmation() {
    let deletes: Vec<_> = crate::openapi::operations_for(ServiceKind::Sonarr, SonarrApi::V5)
        .iter()
        .filter(|op| op.method == crate::openapi::HttpMethod::Delete)
        .collect();
    assert!(deletes.len() > 25, "{}", deletes.len());
    for op in deletes {
        assert!(
            crate::safety::op_is_destructive(ServiceKind::Sonarr, op.name, None),
            "{}",
            op.name
        );
    }
}

#[test]
fn v5_restore_and_shutdown_ask_for_confirmation() {
    for name in [
        "post_system_backup_restore_by_id",
        "post_system_backup_restore_upload",
        "post_system_shutdown",
    ] {
        assert!(
            crate::openapi::find_operation_for(ServiceKind::Sonarr, SonarrApi::V5, name).is_some(),
            "{name} missing"
        );
        assert!(
            crate::safety::op_is_destructive(ServiceKind::Sonarr, name, None),
            "{name}"
        );
    }
}

#[test]
fn v5_queue_removal_takes_the_new_parameters() {
    for name in ["delete_queue_by_id", "delete_queue_bulk"] {
        let query = |api| {
            crate::openapi::find_operation_for(ServiceKind::Sonarr, api, name)
                .unwrap_or_else(|| panic!("{name} missing"))
                .query_params
        };
        for param in ["removalMethod", "blocklistMethod"] {
            assert!(query(SonarrApi::V5).contains(&param), "{name} {param}");
            assert!(!query(SonarrApi::V3).contains(&param), "{name} {param}");
        }
        assert!(query(SonarrApi::V3).contains(&"removeFromClient"));
        assert!(!query(SonarrApi::V5).contains(&"removeFromClient"));
    }
}
