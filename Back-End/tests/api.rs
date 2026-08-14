use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use collab_markdown_backend::{AppState, app, serve, validate_loopback_address};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use tower::ServiceExt;
use uuid::Uuid;
use yrs::{
    Doc, GetString, Text, Transact, Update,
    sync::{AwarenessUpdate, Message as YjsMessage, SyncMessage, awareness::AwarenessUpdateEntry},
    updates::{decoder::Decode, encoder::Encode},
};

fn test_admin_token() -> &'static str {
    "test-admin-token-for-local-validation-12345"
}

fn request(method: &str, uri: &str, token: Option<&str>, body: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "127.0.0.1:4000");
    if let Some(token) = token {
        builder = builder.header("authorization", format!("Bearer {token}"));
    }
    if body.is_some() {
        builder = builder.header("content-type", "application/json");
    }
    builder
        .body(Body::from(body.unwrap_or_default().to_owned()))
        .unwrap()
}

fn websocket_request(uri: &str, origin: Option<&str>) -> Request<Body> {
    let mut builder = Request::builder()
        .method("GET")
        .uri(uri)
        .header(header::HOST, "127.0.0.1:4000")
        .header(header::CONNECTION, "upgrade")
        .header(header::UPGRADE, "websocket")
        .header(header::SEC_WEBSOCKET_VERSION, "13")
        .header(header::SEC_WEBSOCKET_KEY, "dGhlIHNhbXBsZSBub25jZQ==");
    if let Some(origin) = origin {
        builder = builder.header(header::ORIGIN, origin);
    }
    builder.body(Body::empty()).unwrap()
}

async fn login_cookie(app: &axum::Router, user_id: &str) -> String {
    let logged_in = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/session",
            None,
            Some(&format!(
                r#"{{"user_id":"{user_id}","password":"{}"}}"#,
                test_admin_token()
            )),
        ))
        .await
        .unwrap();
    assert_eq!(logged_in.status(), StatusCode::OK);
    logged_in
        .headers()
        .get(header::SET_COOKIE)
        .unwrap()
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}

fn session_request(method: &str, uri: &str, cookie: &str, body: Option<&str>) -> Request<Body> {
    let mut request = request(method, uri, None, body);
    request
        .headers_mut()
        .insert(header::COOKIE, cookie.parse().unwrap());
    request
}

#[tokio::test]
async fn sessions_authorize_team_documents_and_revoke_socket_access() {
    let app = app(AppState::with_members(
        test_admin_token(),
        [
            ("owner".to_owned(), "team-a".to_owned()),
            ("teammate".to_owned(), "team-a".to_owned()),
            ("outsider".to_owned(), "team-b".to_owned()),
        ],
    )
    .unwrap());
    let owner_cookie = login_cookie(&app, "owner").await;
    let teammate_cookie = login_cookie(&app, "teammate").await;
    let outsider_cookie = login_cookie(&app, "outsider").await;

    let created = app
        .clone()
        .oneshot(session_request(
            "POST",
            "/api/documents",
            &owner_cookie,
            Some(r#"{"title":"Team document"}"#),
        ))
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);
    let body = axum::body::to_bytes(created.into_body(), usize::MAX)
        .await
        .unwrap();
    let document_id = serde_json::from_slice::<serde_json::Value>(&body).unwrap()["document"]["id"]
        .as_str()
        .unwrap()
        .to_owned();

    assert_eq!(
        app.clone()
            .oneshot(session_request(
                "GET",
                &format!("/api/documents/{document_id}"),
                &teammate_cookie,
                None
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    assert_eq!(
        app.clone()
            .oneshot(session_request(
                "GET",
                &format!("/api/documents/{document_id}"),
                &outsider_cookie,
                None
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::NOT_FOUND
    );

    let mut websocket =
        websocket_request(&format!("/ws/{document_id}"), Some("http://localhost:5173"));
    websocket
        .headers_mut()
        .insert(header::COOKIE, teammate_cookie.parse().unwrap());
    assert_eq!(
        app.clone().oneshot(websocket).await.unwrap().status(),
        StatusCode::UPGRADE_REQUIRED
    );

    assert_eq!(
        app.clone()
            .oneshot(session_request(
                "DELETE",
                "/api/session",
                &teammate_cookie,
                None
            ))
            .await
            .unwrap()
            .status(),
        StatusCode::OK
    );
    let mut revoked_websocket =
        websocket_request(&format!("/ws/{document_id}"), Some("http://localhost:5173"));
    revoked_websocket
        .headers_mut()
        .insert(header::COOKIE, teammate_cookie.parse().unwrap());
    assert_eq!(
        app.oneshot(revoked_websocket).await.unwrap().status(),
        StatusCode::UNAUTHORIZED
    );
}

#[tokio::test]
async fn trash_is_team_scoped_recoverable_and_durable() {
    let data_directory = std::env::temp_dir().join(format!("collab-trash-test-{}", Uuid::new_v4()));
    let members = || {
        [
            ("owner".to_owned(), "team-a".to_owned()),
            ("outsider".to_owned(), "team-b".to_owned()),
        ]
    };
    let route =
        app(AppState::open_with_members(test_admin_token(), &data_directory, members()).unwrap());
    let owner = login_cookie(&route, "owner").await;
    let outsider = login_cookie(&route, "outsider").await;
    let created = route
        .clone()
        .oneshot(session_request(
            "POST",
            "/api/documents",
            &owner,
            Some(r#"{"title":"Recoverable"}"#),
        ))
        .await
        .unwrap();
    let body = axum::body::to_bytes(created.into_body(), usize::MAX)
        .await
        .unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let document_id = payload["document"]["id"].as_str().unwrap();

    let markdown = route
        .clone()
        .oneshot(session_request(
            "PUT",
            &format!("/api/documents/{document_id}/markdown"),
            &owner,
            Some(r##"{"source":"# Preserved"}"##),
        ))
        .await
        .unwrap();
    assert_eq!(markdown.status(), StatusCode::OK);

    let denied = route
        .clone()
        .oneshot(session_request(
            "DELETE",
            &format!("/api/documents/{document_id}"),
            &outsider,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::NOT_FOUND);

    let trashed = route
        .clone()
        .oneshot(session_request(
            "DELETE",
            &format!("/api/documents/{document_id}"),
            &owner,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(trashed.status(), StatusCode::OK);
    let body = axum::body::to_bytes(trashed.into_body(), usize::MAX)
        .await
        .unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert!(payload["document"]["trashed_at"].is_string());
    assert_eq!(payload["document"]["trashed_by"], "owner");

    for uri in [
        format!("/api/documents/{document_id}"),
        format!("/ws/{document_id}"),
    ] {
        let response = route
            .clone()
            .oneshot(session_request("GET", &uri, &owner, None))
            .await
            .unwrap();
        assert_eq!(response.status(), StatusCode::NOT_FOUND);
    }

    let active = route
        .clone()
        .oneshot(session_request("GET", "/api/documents", &owner, None))
        .await
        .unwrap();
    let body = axum::body::to_bytes(active.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap()["documents"],
        serde_json::json!([])
    );

    let outsider_trash = route
        .clone()
        .oneshot(session_request("GET", "/api/trash", &outsider, None))
        .await
        .unwrap();
    let body = axum::body::to_bytes(outsider_trash.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap()["documents"],
        serde_json::json!([])
    );

    let restarted =
        app(AppState::open_with_members(test_admin_token(), &data_directory, members()).unwrap());
    let owner = login_cookie(&restarted, "owner").await;
    let trash = restarted
        .clone()
        .oneshot(session_request("GET", "/api/trash", &owner, None))
        .await
        .unwrap();
    let body = axum::body::to_bytes(trash.into_body(), usize::MAX)
        .await
        .unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(payload["documents"][0]["id"], document_id);

    let restored = restarted
        .clone()
        .oneshot(session_request(
            "POST",
            &format!("/api/documents/{document_id}/restore"),
            &owner,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(restored.status(), StatusCode::OK);
    let markdown = restarted
        .oneshot(session_request(
            "GET",
            &format!("/api/documents/{document_id}/markdown"),
            &owner,
            None,
        ))
        .await
        .unwrap();
    let body = axum::body::to_bytes(markdown.into_body(), usize::MAX)
        .await
        .unwrap();
    assert_eq!(
        serde_json::from_slice::<serde_json::Value>(&body).unwrap()["source"],
        "# Preserved"
    );
    std::fs::remove_dir_all(data_directory).unwrap();
}

#[tokio::test]
async fn session_cookie_has_eight_hour_lifetime_and_cors_allows_logout() {
    let app = app(AppState::new(test_admin_token()).unwrap());
    let cookie = login_cookie(&app, "local-admin").await;
    assert!(cookie.starts_with("collab_session="));
    let logged_in = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/session",
            None,
            Some(&format!(r#"{{"password":"{}"}}"#, test_admin_token())),
        ))
        .await
        .unwrap();
    assert!(
        logged_in
            .headers()
            .get(header::SET_COOKIE)
            .unwrap()
            .to_str()
            .unwrap()
            .contains("Max-Age=28800")
    );
    let preflight = app
        .oneshot(
            Request::builder()
                .method("OPTIONS")
                .uri("/api/session")
                .header(header::HOST, "127.0.0.1:4000")
                .header(header::ORIGIN, "http://localhost:5173")
                .header(header::ACCESS_CONTROL_REQUEST_METHOD, "DELETE")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(preflight.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        preflight.headers()[header::ACCESS_CONTROL_ALLOW_METHODS],
        "GET, POST, PATCH, DELETE, OPTIONS"
    );
    assert_eq!(
        preflight.headers()[header::ACCESS_CONTROL_ALLOW_CREDENTIALS],
        "true"
    );
}

#[tokio::test]
async fn document_creation_and_access_require_the_correct_credentials() {
    let app = app(AppState::with_members(
        test_admin_token(),
        [
            ("owner".to_owned(), "team-a".to_owned()),
            ("teammate".to_owned(), "team-a".to_owned()),
            ("outsider".to_owned(), "team-b".to_owned()),
        ],
    )
    .unwrap());
    let owner = login_cookie(&app, "owner").await;
    let teammate = login_cookie(&app, "teammate").await;
    let outsider = login_cookie(&app, "outsider").await;

    let unauthorized = app
        .clone()
        .oneshot(request(
            "POST",
            "/api/documents",
            None,
            Some(r#"{"title":"Private"}"#),
        ))
        .await
        .unwrap();
    assert_eq!(unauthorized.status(), StatusCode::UNAUTHORIZED);

    let created = app
        .clone()
        .oneshot(session_request(
            "POST",
            "/api/documents",
            &owner,
            Some(r#"{"title":"Private"}"#),
        ))
        .await
        .unwrap();
    assert_eq!(created.status(), StatusCode::CREATED);
    let body = axum::body::to_bytes(created.into_body(), usize::MAX)
        .await
        .unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let document_id = payload["document"]["id"].as_str().unwrap();
    let denied = app
        .clone()
        .oneshot(session_request(
            "GET",
            &format!("/api/documents/{document_id}"),
            &outsider,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::NOT_FOUND);

    let allowed = app
        .oneshot(session_request(
            "GET",
            &format!("/api/documents/{document_id}"),
            &teammate,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(allowed.status(), StatusCode::OK);
}

#[tokio::test]
async fn document_updates_do_not_disclose_or_change_a_document_for_the_wrong_token() {
    let app = app(AppState::with_members(
        test_admin_token(),
        [
            ("owner".to_owned(), "team-a".to_owned()),
            ("outsider".to_owned(), "team-b".to_owned()),
        ],
    )
    .unwrap());
    let owner = login_cookie(&app, "owner").await;
    let outsider = login_cookie(&app, "outsider").await;
    let created = app
        .clone()
        .oneshot(session_request(
            "POST",
            "/api/documents",
            &owner,
            Some(r#"{"title":"Original"}"#),
        ))
        .await
        .unwrap();
    let body = axum::body::to_bytes(created.into_body(), usize::MAX)
        .await
        .unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let document_id = payload["document"]["id"].as_str().unwrap();
    let denied = app
        .clone()
        .oneshot(session_request(
            "PATCH",
            &format!("/api/documents/{document_id}"),
            &outsider,
            Some(r#"{"title":"Leaked"}"#),
        ))
        .await
        .unwrap();
    assert_eq!(denied.status(), StatusCode::NOT_FOUND);

    let updated = app
        .oneshot(session_request(
            "PATCH",
            &format!("/api/documents/{document_id}"),
            &owner,
            Some(r#"{"title":"Renamed","hide_preview":true}"#),
        ))
        .await
        .unwrap();
    assert_eq!(updated.status(), StatusCode::OK);
    let body = axum::body::to_bytes(updated.into_body(), usize::MAX)
        .await
        .unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    assert_eq!(payload["document"]["title"], "Renamed");
    assert_eq!(payload["document"]["hide_preview"], true);
}

#[tokio::test]
async fn websocket_authorization_is_checked_before_upgrade_validation() {
    let app = app(AppState::new(test_admin_token()).unwrap());
    let owner = login_cookie(&app, "local-admin").await;
    let created = app
        .clone()
        .oneshot(session_request(
            "POST",
            "/api/documents",
            &owner,
            Some(r#"{"title":"WebSocket protected"}"#),
        ))
        .await
        .unwrap();
    let body = axum::body::to_bytes(created.into_body(), usize::MAX)
        .await
        .unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let document_id = payload["document"]["id"].as_str().unwrap();
    let missing = app
        .clone()
        .oneshot(websocket_request(&format!("/ws/{document_id}"), None))
        .await
        .unwrap();
    assert_eq!(missing.status(), StatusCode::UNAUTHORIZED);

    // ServiceExt does not provide the connection upgrade extension, so a valid
    // credential reaches Axum's upgrader and returns its expected 426 response.
    let mut allowed =
        websocket_request(&format!("/ws/{document_id}"), Some("http://localhost:5173"));
    allowed
        .headers_mut()
        .insert(header::COOKIE, owner.parse().unwrap());
    let allowed = app.oneshot(allowed).await.unwrap();
    assert_eq!(allowed.status(), StatusCode::UPGRADE_REQUIRED);
}

#[tokio::test]
async fn direct_vite_requests_receive_a_restricted_cors_preflight_response() {
    let app = app(AppState::new(test_admin_token()).unwrap());
    let response = app
        .clone()
        .oneshot(
            Request::builder()
                .method("OPTIONS")
                .uri("/api/documents")
                .header(header::HOST, "localhost:4000")
                .header(header::ORIGIN, "http://localhost:5173")
                .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
                .header(
                    header::ACCESS_CONTROL_REQUEST_HEADERS,
                    "authorization, content-type",
                )
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();

    assert_eq!(response.status(), StatusCode::NO_CONTENT);
    assert_eq!(
        response
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .unwrap(),
        "http://localhost:5173"
    );
    assert_eq!(
        response
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_HEADERS)
            .unwrap(),
        "content-type"
    );

    let rejected_origin = app
        .oneshot(
            Request::builder()
                .method("OPTIONS")
                .uri("/api/documents")
                .header(header::HOST, "localhost:4000")
                .header(header::ORIGIN, "https://untrusted.example")
                .header(header::ACCESS_CONTROL_REQUEST_METHOD, "POST")
                .body(Body::empty())
                .unwrap(),
        )
        .await
        .unwrap();
    assert_eq!(rejected_origin.status(), StatusCode::NO_CONTENT);
    assert!(
        rejected_origin
            .headers()
            .get(header::ACCESS_CONTROL_ALLOW_ORIGIN)
            .is_none()
    );
}

#[tokio::test]
async fn host_validation_accepts_only_exact_loopback_authorities() {
    let app = app(AppState::new(test_admin_token()).unwrap());
    for host in [
        "localhost",
        "localhost:4000",
        "127.0.0.1:4000",
        "[::1]:4000",
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/health")
                    .header(header::HOST, host)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::OK,
            "expected {host} to be accepted"
        );
    }

    for host in [
        "localhost:invalid",
        "127.0.0.1:65536",
        "[::1].attacker",
        "[::1]:4000.attacker",
        "[::1]attacker:4000",
    ] {
        let response = app
            .clone()
            .oneshot(
                Request::builder()
                    .uri("/api/health")
                    .header(header::HOST, host)
                    .body(Body::empty())
                    .unwrap(),
            )
            .await
            .unwrap();
        assert_eq!(
            response.status(),
            StatusCode::FORBIDDEN,
            "expected {host} to be rejected"
        );
    }
}

#[tokio::test]
async fn durable_document_metadata_survives_a_backend_restart() {
    let data_directory =
        std::env::temp_dir().join(format!("collab-backend-test-{}", Uuid::new_v4()));
    let state = AppState::open(test_admin_token(), &data_directory).unwrap();
    let route = app(state);
    let owner = login_cookie(&route, "local-admin").await;
    let created = route
        .oneshot(session_request(
            "POST",
            "/api/documents",
            &owner,
            Some(r#"{"title":"Persistent"}"#),
        ))
        .await
        .unwrap();
    let body = axum::body::to_bytes(created.into_body(), usize::MAX)
        .await
        .unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let document_id = payload["document"]["id"].as_str().unwrap();
    let restarted = app(AppState::open(test_admin_token(), &data_directory).unwrap());
    let owner = login_cookie(&restarted, "local-admin").await;
    let response = restarted
        .oneshot(session_request(
            "GET",
            &format!("/api/documents/{document_id}"),
            &owner,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    std::fs::remove_dir_all(data_directory).unwrap();
}

#[tokio::test]
async fn authorized_websocket_clients_receive_yjs_updates_from_the_same_document_room() {
    let state = AppState::new(test_admin_token()).unwrap();
    let route = app(state.clone());
    let owner_cookie = login_cookie(&route, "local-admin").await;
    let created = route
        .oneshot(session_request(
            "POST",
            "/api/documents",
            &owner_cookie,
            Some(r#"{"title":"Realtime"}"#),
        ))
        .await
        .unwrap();
    let body = axum::body::to_bytes(created.into_body(), usize::MAX)
        .await
        .unwrap();
    let payload: serde_json::Value = serde_json::from_slice(&body).unwrap();
    let document_id = payload["document"]["id"].as_str().unwrap();
    let created_at = payload["document"]["updated_at"]
        .as_str()
        .unwrap()
        .to_owned();

    let listener = match TcpListener::bind("127.0.0.1:0").await {
        Ok(listener) => listener,
        // A live transport test must never report success when its listener is
        // unavailable; callers need an explicit environment failure instead.
        Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => {
            panic!("live WebSocket test requires a loopback listener: {error}")
        }
        Err(error) => panic!("failed to bind WebSocket test listener: {error}"),
    };
    let port = listener.local_addr().unwrap().port();
    let server_state = state.clone();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app(server_state)).await;
    });

    let mut first = websocket_client(port, document_id, &owner_cookie).await;
    let mut awareness = std::collections::HashMap::new();
    awareness.insert(
        1,
        AwarenessUpdateEntry {
            clock: 1,
            json: r##"{"client":{"id":"client-1","kind":"editor"},"user":{"id":"user-1","name":"Ada","color":"#0f8b8d"}}"##.to_owned(),
        },
    );
    write_binary_frame(
        &mut first,
        &YjsMessage::Awareness(AwarenessUpdate { clients: awareness }).encode_v1(),
    )
    .await;
    write_binary_frame(&mut first, &YjsMessage::AwarenessQuery.encode_v1()).await;
    assert!(matches!(
        YjsMessage::decode_v1(&read_binary_frame(&mut first).await),
        Ok(YjsMessage::Awareness(_))
    ));

    let mut second = websocket_client(port, document_id, &owner_cookie).await;
    assert!(matches!(
        YjsMessage::decode_v1(&read_binary_frame(&mut second).await),
        Ok(YjsMessage::Awareness(_))
    ));
    let source = Doc::with_client_id(1);
    let content = source.get_or_insert_text("content");
    let update = {
        let mut transaction = source.transact_mut();
        content.push(&mut transaction, "realtime update");
        YjsMessage::Sync(SyncMessage::Update(transaction.encode_update_v1())).encode_v1()
    };
    write_binary_frame(&mut first, &update).await;
    let YjsMessage::Sync(SyncMessage::Update(update)) =
        YjsMessage::decode_v1(&read_binary_frame(&mut second).await).unwrap()
    else {
        panic!("the room must relay a validated Yjs update");
    };
    let replica = Doc::new();
    replica
        .transact_mut()
        .apply_update(Update::decode_v1(&update).unwrap());
    assert_eq!(
        replica
            .get_or_insert_text("content")
            .get_string(&replica.transact()),
        "realtime update"
    );
    let metadata = app(state.clone())
        .oneshot(session_request(
            "GET",
            &format!("/api/documents/{document_id}"),
            &owner_cookie,
            None,
        ))
        .await
        .unwrap();
    let metadata = axum::body::to_bytes(metadata.into_body(), usize::MAX)
        .await
        .unwrap();
    let metadata: serde_json::Value = serde_json::from_slice(&metadata).unwrap();
    assert_ne!(
        metadata["document"]["updated_at"].as_str(),
        Some(created_at.as_str())
    );
    let logout = app(state.clone())
        .oneshot(session_request(
            "DELETE",
            "/api/session",
            &owner_cookie,
            None,
        ))
        .await
        .unwrap();
    assert_eq!(logout.status(), StatusCode::OK);
    let mut closed = [0_u8; 1];
    let closed_bytes =
        tokio::time::timeout(std::time::Duration::from_secs(2), first.read(&mut closed))
            .await
            .expect("logout must promptly close an already-upgraded WebSocket")
            .unwrap();
    assert!(
        closed_bytes == 0 || closed[0] & 0x0f == 0x08,
        "logout must yield EOF or a WebSocket close frame"
    );
    server.abort();
}

async fn websocket_client(port: u16, document_id: &str, cookie: &str) -> TcpStream {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let request = format!(
        "GET /ws/{document_id} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nCookie: {cookie}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nOrigin: http://localhost:5173\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = Vec::new();
    loop {
        let mut byte = [0; 1];
        stream.read_exact(&mut byte).await.unwrap();
        response.push(byte[0]);
        if response.ends_with(b"\r\n\r\n") {
            break;
        }
    }
    assert!(
        std::str::from_utf8(&response)
            .unwrap()
            .starts_with("HTTP/1.1 101")
    );
    stream
}

async fn write_binary_frame(stream: &mut TcpStream, payload: &[u8]) {
    assert!(payload.len() < 126);
    let mask = [0x10, 0x20, 0x30, 0x40];
    let mut frame = vec![0x82, 0x80 | payload.len() as u8];
    frame.extend(mask);
    frame.extend(
        payload
            .iter()
            .enumerate()
            .map(|(index, byte)| byte ^ mask[index % 4]),
    );
    stream.write_all(&frame).await.unwrap();
}

async fn read_binary_frame(stream: &mut TcpStream) -> Vec<u8> {
    let mut header = [0; 2];
    stream.read_exact(&mut header).await.unwrap();
    assert_eq!(header[0], 0x82);
    assert!(header[1] < 126);
    let mut payload = vec![0; header[1] as usize];
    stream.read_exact(&mut payload).await.unwrap();
    payload
}

#[test]
fn backend_refuses_non_loopback_bind_addresses() {
    assert!(validate_loopback_address("127.0.0.1:4000".parse().unwrap()).is_ok());
    assert!(validate_loopback_address("[::1]:4000".parse().unwrap()).is_ok());
    assert!(validate_loopback_address("0.0.0.0:4000".parse().unwrap()).is_err());
    assert!(validate_loopback_address("192.0.2.10:4000".parse().unwrap()).is_err());
}

#[test]
fn public_state_constructors_reject_weak_admin_tokens() {
    assert!(AppState::new("short-token").is_err());
    assert!(AppState::new("                                ").is_err());

    let data_directory =
        std::env::temp_dir().join(format!("collab-weak-token-test-{}", Uuid::new_v4()));
    assert!(AppState::open("short-token", &data_directory).is_err());
    assert!(!data_directory.exists());
}

#[tokio::test]
async fn admin_tokens_are_normalized_before_bearer_comparison() {
    let app = app(AppState::new(format!(" \n{}\t ", test_admin_token())).unwrap());
    let cookie = login_cookie(&app, "local-admin").await;

    let created = app
        .oneshot(session_request(
            "POST",
            "/api/documents",
            &cookie,
            Some(r#"{"title":"Normalized admin token"}"#),
        ))
        .await
        .unwrap();

    assert_eq!(created.status(), StatusCode::CREATED);
}

#[tokio::test]
async fn public_serve_boundary_rejects_non_loopback_addresses_before_binding() {
    let error = serve(
        AppState::new(test_admin_token()).unwrap(),
        "192.0.2.10:4000".parse().unwrap(),
    )
    .await
    .expect_err("public serving boundary must reject non-loopback addresses");
    assert_eq!(error.kind(), std::io::ErrorKind::PermissionDenied);
}
