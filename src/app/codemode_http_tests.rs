use crate::config::{ServiceConfig, ServiceKind, YarrConfig};
use crate::yarr::YarrClient;
use serde_json::json;

#[derive(Debug)]
struct RecordedRequest {
    method: String,
    uri: String,
    headers: reqwest::header::HeaderMap,
    body: Vec<u8>,
}

async fn recording_service() -> (
    crate::app::YarrService,
    tokio::sync::mpsc::UnboundedReceiver<RecordedRequest>,
) {
    use axum::body::{Body, to_bytes};
    use axum::extract::State;
    use axum::http::{Request, Response};

    async fn record(
        State(sender): State<tokio::sync::mpsc::UnboundedSender<RecordedRequest>>,
        request: Request<Body>,
    ) -> Response<Body> {
        let method = request.method().to_string();
        let uri = request.uri().to_string();
        let headers = request.headers().clone();
        let body = to_bytes(request.into_body(), 1024 * 1024)
            .await
            .unwrap()
            .to_vec();
        sender
            .send(RecordedRequest {
                method,
                uri,
                headers,
                body,
            })
            .unwrap();
        Response::builder()
            .header("content-type", "application/json")
            .body(Body::from(r#"{"ok":true}"#))
            .unwrap()
    }

    let (sender, receiver) = tokio::sync::mpsc::unbounded_channel();
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let address = listener.local_addr().unwrap();
    let app = axum::Router::new()
        .fallback(axum::routing::any(record))
        .with_state(sender);
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    let config = YarrConfig {
        services: vec![ServiceConfig {
            name: "sonarr".into(),
            kind: ServiceKind::Sonarr,
            base_url: format!("http://{address}"),
            api_key: Some("secret".into()),
            ..ServiceConfig::default()
        }],
    };
    let client = YarrClient::new(&config).unwrap();
    (crate::app::YarrService::new(client, config), receiver)
}

#[tokio::test]
async fn codemode_body_only_op_lifts_object_payload_into_json_body() {
    let (service, mut requests) = recording_service().await;
    let payload = json!({
        "tvdbId": 121361,
        "title": "Game of Thrones",
        "rootFolderPath": "/tv",
        "qualityProfileId": 1,
        "monitored": true,
        "seasonFolder": true,
        "addOptions": {
            "searchForMissingEpisodes": false,
            "searchForCutoffUnmetEpisodes": false
        }
    });
    let code = format!(
        r#"async () => sonarr.post_series({})"#,
        serde_json::to_string(&payload).unwrap()
    );
    service.codemode(&code).await.unwrap();

    let request = requests.recv().await.unwrap();
    assert_eq!(request.method, "POST");
    assert_eq!(request.uri, "/api/v3/series");
    assert!(
        request.headers["content-type"]
            .to_str()
            .unwrap()
            .starts_with("application/json"),
        "content-type was {:?}",
        request.headers["content-type"]
    );
    let sent: serde_json::Value = serde_json::from_slice(&request.body).unwrap();
    assert_eq!(sent, payload);
}
