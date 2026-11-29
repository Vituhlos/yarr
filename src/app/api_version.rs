//! Sonarr API generation detection.

use anyhow::Result;
use reqwest::Method;
use serde_json::Value;

use super::{YarrService, codemode_services};
use crate::config::{ServiceConfig, SonarrApi};
use crate::yarr::{YarrClient, helpers::build_operation_url};

#[cfg(test)]
#[path = "api_version_tests.rs"]
mod tests;

impl YarrService {
    /// Replace every `auto` Sonarr setting with what the instance reports, then
    /// rebuild the Code Mode catalog. An instance that cannot be asked gets v3,
    /// which Sonarr 4 and 5 both serve. Runs once: restart after an upgrade.
    pub async fn detect_api_versions(mut self) -> Self {
        if self
            .services
            .iter()
            .all(|s| s.api_version != SonarrApi::Auto)
        {
            return self;
        }
        for service in &mut self.services {
            if service.api_version != SonarrApi::Auto {
                continue;
            }
            service.api_version = match probe(&self.client, service).await {
                Ok(api) => {
                    tracing::info!(service = %service.name, ?api, "detected Sonarr API version");
                    api
                }
                Err(error) => {
                    tracing::warn!(
                        service = %service.name,
                        %error,
                        "could not detect the Sonarr API version; using v3"
                    );
                    SonarrApi::V3
                }
            };
        }
        let configured = codemode_services(&self.services);
        self.codemode_preamble = crate::codemode::build_preamble(&configured).into();
        self.codemode_catalog = crate::codemode::catalog::build_catalog(&configured).into();
        self
    }
}

async fn probe(client: &YarrClient, service: &ServiceConfig) -> Result<SonarrApi> {
    // `/api` sits outside the passthrough allowlist, so it is built like an operation.
    let url = build_operation_url(service, "/api", &[], &[])?;
    let info = client
        .request_url(Method::GET, service, url, None, Some("application/json"))
        .await?;
    reported_version(&info)
}

/// Sonarr 4 answers `{"current":"v3",...}`, Sonarr 5 `{"current":"v5",...}`.
fn reported_version(info: &Value) -> Result<SonarrApi> {
    match info.get("current").and_then(Value::as_str) {
        Some("v5") => Ok(SonarrApi::V5),
        Some("v3") => Ok(SonarrApi::V3),
        other => anyhow::bail!("unexpected current API version: {other:?}"),
    }
}
