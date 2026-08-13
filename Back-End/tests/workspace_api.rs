use axum::{
    body::Body,
    http::{Request, StatusCode, header},
};
use collab_markdown_backend::{AppState, app};
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpListener, TcpStream},
};
use tower::ServiceExt;
use uuid::Uuid;

fn token() -> &'static str {
    "workspace-api-test-token-with-32-characters"
}

fn request(method: &str, uri: &str, cookie: Option<&str>, body: Option<Value>) -> Request<Body> {
    let mut builder = Request::builder()
        .method(method)
        .uri(uri)
        .header(header::HOST, "127.0.0.1:4000");
    if let Some(cookie) = cookie {
        builder = builder.header(header::COOKIE, cookie);
    }
    if body.is_some() {
        builder = builder.header(header::CONTENT_TYPE, "application/json");
    }
    builder
        .body(Body::from(
            body.map(|body| body.to_string()).unwrap_or_default(),
        ))
        .unwrap()
}

fn websocket_request(uri: &str, cookie: &str) -> Request<Body> {
    Request::builder()
        .method("GET")
        .uri(uri)
        .header(header::HOST, "127.0.0.1:4000")
        .header(header::COOKIE, cookie)
        .header(header::ORIGIN, "http://localhost:5173")
        .header(header::CONNECTION, "upgrade")
        .header(header::UPGRADE, "websocket")
        .header(header::SEC_WEBSOCKET_VERSION, "13")
        .header(header::SEC_WEBSOCKET_KEY, "dGhlIHNhbXBsZSBub25jZQ==")
        .body(Body::empty())
        .unwrap()
}

async fn send(
    router: &axum::Router,
    method: &str,
    uri: &str,
    cookie: Option<&str>,
    body: Option<Value>,
) -> (StatusCode, Value) {
    let response = router
        .clone()
        .oneshot(request(method, uri, cookie, body))
        .await
        .unwrap();
    let status = response.status();
    let bytes = axum::body::to_bytes(response.into_body(), usize::MAX)
        .await
        .unwrap();
    let body = if bytes.is_empty() {
        Value::Null
    } else {
        serde_json::from_slice(&bytes).unwrap()
    };
    (status, body)
}

async fn login(router: &axum::Router, user_id: &str) -> String {
    let response = router
        .clone()
        .oneshot(request(
            "POST",
            "/api/session",
            None,
            Some(json!({"user_id": user_id, "password": token()})),
        ))
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::OK);
    response.headers()[header::SET_COOKIE]
        .to_str()
        .unwrap()
        .split(';')
        .next()
        .unwrap()
        .to_owned()
}

async fn block_socket(port: u16, document_id: &str, block_id: &str, cookie: &str) -> TcpStream {
    let mut stream = TcpStream::connect(("127.0.0.1", port)).await.unwrap();
    let request = format!(
        "GET /ws/{document_id}/blocks/{block_id} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nCookie: {cookie}\r\nConnection: Upgrade\r\nUpgrade: websocket\r\nSec-WebSocket-Version: 13\r\nSec-WebSocket-Key: dGhlIHNhbXBsZSBub25jZQ==\r\nOrigin: http://localhost:5173\r\n\r\n"
    );
    stream.write_all(request.as_bytes()).await.unwrap();
    let mut response = Vec::new();
    while !response.ends_with(b"\r\n\r\n") {
        let mut byte = [0_u8; 1];
        stream.read_exact(&mut byte).await.unwrap();
        response.push(byte[0]);
    }
    assert!(
        std::str::from_utf8(&response)
            .unwrap()
            .starts_with("HTTP/1.1 101")
    );
    stream
}

async fn write_text_frame(stream: &mut TcpStream, payload: &str) {
    assert!(payload.len() < 126);
    let mask = [0x11, 0x22, 0x33, 0x44];
    let mut frame = vec![0x81, 0x80 | payload.len() as u8];
    frame.extend(mask);
    frame.extend(
        payload
            .bytes()
            .enumerate()
            .map(|(index, byte)| byte ^ mask[index % 4]),
    );
    stream.write_all(&frame).await.unwrap();
}

async fn read_server_frame(stream: &mut TcpStream) -> (u8, Vec<u8>) {
    let mut header = [0_u8; 2];
    stream.read_exact(&mut header).await.unwrap();
    assert_eq!(header[1] & 0x80, 0, "server frames must not be masked");
    let length = match header[1] & 0x7f {
        126 => {
            let mut extended = [0_u8; 2];
            stream.read_exact(&mut extended).await.unwrap();
            usize::from(u16::from_be_bytes(extended))
        }
        127 => {
            let mut extended = [0_u8; 8];
            stream.read_exact(&mut extended).await.unwrap();
            usize::try_from(u64::from_be_bytes(extended)).unwrap()
        }
        length => usize::from(length),
    };
    let mut payload = vec![0_u8; length];
    stream.read_exact(&mut payload).await.unwrap();
    (header[0] & 0x0f, payload)
}

async fn create_document(router: &axum::Router, cookie: &str) -> String {
    let (status, body) = send(
        router,
        "POST",
        "/api/documents",
        Some(cookie),
        Some(json!({"title": "Workspace"})),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    body["document"]["id"].as_str().unwrap().to_owned()
}

fn state() -> AppState {
    AppState::with_members(
        token(),
        [
            ("owner".to_owned(), "team-a".to_owned()),
            ("editor".to_owned(), "team-a".to_owned()),
            ("viewer".to_owned(), "team-a".to_owned()),
            ("outsider".to_owned(), "team-b".to_owned()),
        ],
    )
    .unwrap()
}

#[tokio::test]
async fn markdown_is_canonical_persisted_content_and_is_team_private() {
    let data_directory =
        std::env::temp_dir().join(format!("markdown-workspace-{}", Uuid::new_v4()));
    let members = [
        ("owner".to_owned(), "team-a".to_owned()),
        ("teammate".to_owned(), "team-a".to_owned()),
        ("outsider".to_owned(), "team-b".to_owned()),
    ];
    let router =
        app(AppState::open_with_members(token(), &data_directory, members.clone()).unwrap());
    let owner = login(&router, "owner").await;
    let document_id = create_document(&router, &owner).await;
    let source = "# Plan @teammate\n\n<script>alert(1)</script> [unsafe](javascript:alert(2))";
    let (status, saved) = send(
        &router,
        "PUT",
        &format!("/api/documents/{document_id}/markdown"),
        Some(&owner),
        Some(json!({"source": source})),
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(saved["source"], source);

    drop(router);
    let reopened = app(AppState::open_with_members(token(), &data_directory, members).unwrap());
    let owner = login(&reopened, "owner").await;
    let teammate = login(&reopened, "teammate").await;
    let outsider = login(&reopened, "outsider").await;
    let (status, loaded) = send(
        &reopened,
        "GET",
        &format!("/api/documents/{document_id}/markdown"),
        Some(&owner),
        None,
    )
    .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(loaded["source"], source);
    let (_, activity) = send(
        &reopened,
        "GET",
        &format!("/api/documents/{document_id}/activity"),
        Some(&teammate),
        None,
    )
    .await;
    assert!(
        activity["activity"]
            .as_array()
            .unwrap()
            .iter()
            .any(|item| { item["kind"] == "mentioned" && item["recipient_id"] == "teammate" })
    );
    assert_eq!(
        send(
            &reopened,
            "GET",
            &format!("/api/documents/{document_id}/markdown"),
            Some(&outsider),
            None,
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    std::fs::remove_dir_all(data_directory).unwrap();
}

#[tokio::test]
async fn database_rows_enforce_all_five_property_types() {
    let data_directory =
        std::env::temp_dir().join(format!("database-workspace-{}", Uuid::new_v4()));
    let members = [
        ("owner".to_owned(), "team-a".to_owned()),
        ("outsider".to_owned(), "team-b".to_owned()),
    ];
    let router =
        app(AppState::open_with_members(token(), &data_directory, members.clone()).unwrap());
    let owner = login(&router, "owner").await;
    let outsider = login(&router, "outsider").await;
    let document_id = create_document(&router, &owner).await;
    let (status, database) = send(
        &router,
        "POST",
        &format!("/api/documents/{document_id}/databases"),
        Some(&owner),
        Some(json!({
            "name": "Tasks",
            "properties": [
                {"name":"Task","kind":"text"},
                {"name":"Points","kind":"number"},
                {"name":"State","kind":"select","options":["Todo","Done"]},
                {"name":"Shipped","kind":"checkbox"},
                {"name":"Due","kind":"date"}
            ]
        })),
    )
    .await;
    assert_eq!(status, StatusCode::CREATED);
    let database_id = database["database"]["id"].as_str().unwrap();
    let properties = database["database"]["properties"].as_array().unwrap();
    let values = json!({
        properties[0]["id"].as_str().unwrap(): "Ship MVP",
        properties[1]["id"].as_str().unwrap(): 8,
        properties[2]["id"].as_str().unwrap(): "Done",
        properties[3]["id"].as_str().unwrap(): true,
        properties[4]["id"].as_str().unwrap(): "2026-08-13T09:00:00Z"
    });
    assert_eq!(
        send(
            &router,
            "POST",
            &format!("/api/documents/{document_id}/databases/{database_id}/rows"),
            Some(&owner),
            Some(json!({"values": values})),
        )
        .await
        .0,
        StatusCode::CREATED
    );
    let invalid_values = json!({properties[1]["id"].as_str().unwrap(): "eight"});
    assert_eq!(
        send(
            &router,
            "POST",
            &format!("/api/documents/{document_id}/databases/{database_id}/rows"),
            Some(&owner),
            Some(json!({"values": invalid_values})),
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        send(
            &router,
            "GET",
            &format!("/api/documents/{document_id}/databases"),
            Some(&outsider),
            None,
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    drop(router);
    let reopened = app(AppState::open_with_members(token(), &data_directory, members).unwrap());
    let owner = login(&reopened, "owner").await;
    let (_, persisted) = send(
        &reopened,
        "GET",
        &format!("/api/documents/{document_id}/databases"),
        Some(&owner),
        None,
    )
    .await;
    assert_eq!(
        persisted["databases"][0]["rows"].as_array().unwrap().len(),
        1
    );
    std::fs::remove_dir_all(data_directory).unwrap();
}

#[tokio::test]
async fn block_permissions_filter_blocks_rows_comments_mentions_and_activity() {
    let data_directory =
        std::env::temp_dir().join(format!("permission-workspace-{}", Uuid::new_v4()));
    let members = [
        ("owner".to_owned(), "team-a".to_owned()),
        ("editor".to_owned(), "team-a".to_owned()),
        ("viewer".to_owned(), "team-a".to_owned()),
        ("outsider".to_owned(), "team-b".to_owned()),
    ];
    let router =
        app(AppState::open_with_members(token(), &data_directory, members.clone()).unwrap());
    let owner = login(&router, "owner").await;
    let editor = login(&router, "editor").await;
    let viewer = login(&router, "viewer").await;
    let outsider = login(&router, "outsider").await;
    let document_id = create_document(&router, &owner).await;
    let (_, block) = send(
        &router,
        "POST",
        &format!("/api/documents/{document_id}/blocks"),
        Some(&owner),
        Some(json!({"markdown":"## Restricted"})),
    )
    .await;
    let block_id = block["block"]["id"].as_str().unwrap();
    assert_eq!(
        send(
            &router,
            "PUT",
            &format!("/api/documents/{document_id}/blocks/{block_id}/permissions"),
            Some(&owner),
            Some(json!({"viewer_ids":["owner","viewer"],"editor_ids":["owner"]})),
        )
        .await
        .0,
        StatusCode::OK
    );
    let block_socket = format!("/ws/{document_id}/blocks/{block_id}");
    for cookie in [&owner, &viewer] {
        assert_eq!(
            router
                .clone()
                .oneshot(websocket_request(&block_socket, cookie))
                .await
                .unwrap()
                .status(),
            StatusCode::UPGRADE_REQUIRED
        );
    }
    for (member, cookie) in [("editor", &editor), ("outsider", &outsider)] {
        assert_eq!(
            router
                .clone()
                .oneshot(websocket_request(&block_socket, cookie))
                .await
                .unwrap()
                .status(),
            StatusCode::NOT_FOUND,
            "{member} must not upgrade a restricted block socket"
        );
    }
    for (cookie, expected) in [(&viewer, 1), (&editor, 0), (&outsider, 0)] {
        let (status, search) = send(
            &router,
            "GET",
            "/api/search?q=restricted",
            Some(cookie),
            None,
        )
        .await;
        assert_eq!(status, StatusCode::OK);
        assert_eq!(search["hits"].as_array().unwrap().len(), expected);
    }
    let (_, database) = send(
        &router,
        "POST",
        &format!("/api/documents/{document_id}/databases"),
        Some(&owner),
        Some(json!({"name":"Restricted references","properties":[{"name":"Name","kind":"text"}]})),
    )
    .await;
    let database_id = database["database"]["id"].as_str().unwrap();
    let property_id = database["database"]["properties"][0]["id"]
        .as_str()
        .unwrap();
    assert_eq!(
        send(
            &router,
            "POST",
            &format!("/api/documents/{document_id}/databases/{database_id}/rows"),
            Some(&owner),
            Some(json!({"block_id":block_id,"values":{(property_id):"Secret row"}})),
        )
        .await
        .0,
        StatusCode::CREATED
    );
    for (cookie, expected) in [(&viewer, 1), (&editor, 0)] {
        let (_, databases) = send(
            &router,
            "GET",
            &format!("/api/documents/{document_id}/databases"),
            Some(cookie),
            None,
        )
        .await;
        assert_eq!(
            databases["databases"][0]["rows"].as_array().unwrap().len(),
            expected
        );
    }
    assert_eq!(
        send(
            &router,
            "PATCH",
            &format!("/api/documents/{document_id}/blocks/{block_id}"),
            Some(&editor),
            Some(json!({"markdown":"leak"})),
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    let (_, comment) = send(
        &router,
        "POST",
        &format!("/api/documents/{document_id}/comments"),
        Some(&viewer),
        Some(json!({"block_id":block_id,"body":"Please review","mention_ids":["owner"]})),
    )
    .await;
    let comment_id = comment["comment"]["id"].as_str().unwrap();
    assert_eq!(
        send(
            &router,
            "POST",
            &format!("/api/documents/{document_id}/comments/{comment_id}/replies"),
            Some(&owner),
            Some(json!({"body":"Reviewed","mention_ids":["viewer"]})),
        )
        .await
        .0,
        StatusCode::CREATED
    );
    assert_eq!(
        send(
            &router,
            "PATCH",
            &format!("/api/documents/{document_id}/comments/{comment_id}"),
            Some(&owner),
            Some(json!({"resolved":true})),
        )
        .await
        .0,
        StatusCode::OK
    );
    for (cookie, expected) in [(&viewer, 1), (&editor, 0)] {
        let (_, comments) = send(
            &router,
            "GET",
            &format!("/api/documents/{document_id}/comments"),
            Some(cookie),
            None,
        )
        .await;
        assert_eq!(comments["comments"].as_array().unwrap().len(), expected);
    }
    let (_, owner_activity) = send(
        &router,
        "GET",
        &format!("/api/documents/{document_id}/activity"),
        Some(&owner),
        None,
    )
    .await;
    assert!(
        owner_activity["activity"]
            .as_array()
            .unwrap()
            .iter()
            .any(|activity| {
                activity["kind"] == "mentioned" && activity["recipient_id"] == "owner"
            })
    );
    assert_eq!(
        send(
            &router,
            "POST",
            &format!("/api/documents/{document_id}/comments"),
            Some(&viewer),
            Some(json!({"body":"bad mention","mention_ids":["outsider"]})),
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        send(
            &router,
            "GET",
            &format!("/api/documents/{document_id}/blocks"),
            Some(&outsider),
            None,
        )
        .await
        .0,
        StatusCode::NOT_FOUND
    );
    drop(router);
    let reopened = app(AppState::open_with_members(token(), &data_directory, members).unwrap());
    let viewer = login(&reopened, "viewer").await;
    let (_, comments) = send(
        &reopened,
        "GET",
        &format!("/api/documents/{document_id}/comments"),
        Some(&viewer),
        None,
    )
    .await;
    assert_eq!(comments["comments"][0]["resolved"], true);
    assert_eq!(
        comments["comments"][0]["replies"].as_array().unwrap().len(),
        1
    );
    std::fs::remove_dir_all(data_directory).unwrap();
}

#[tokio::test]
async fn only_document_owner_can_set_valid_team_block_permissions() {
    let router = app(state());
    let owner = login(&router, "owner").await;
    let editor = login(&router, "editor").await;
    let document_id = create_document(&router, &owner).await;
    let (_, block) = send(
        &router,
        "POST",
        &format!("/api/documents/{document_id}/blocks"),
        Some(&owner),
        Some(json!({"markdown":"safe"})),
    )
    .await;
    let block_id = block["block"]["id"].as_str().unwrap();
    let uri = format!("/api/documents/{document_id}/blocks/{block_id}/permissions");
    assert_eq!(
        send(
            &router,
            "PUT",
            &uri,
            Some(&editor),
            Some(json!({"viewer_ids":null,"editor_ids":null}))
        )
        .await
        .0,
        StatusCode::FORBIDDEN
    );
    assert_eq!(
        send(
            &router,
            "PUT",
            &uri,
            Some(&owner),
            Some(json!({"viewer_ids":["owner"],"editor_ids":["editor"]}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
    assert_eq!(
        send(
            &router,
            "PUT",
            &uri,
            Some(&owner),
            Some(json!({"viewer_ids":["outsider"],"editor_ids":[]}))
        )
        .await
        .0,
        StatusCode::BAD_REQUEST
    );
}

#[tokio::test]
async fn block_websocket_rechecks_edit_permission_and_relays_authorized_updates() {
    let state = state();
    let router = app(state.clone());
    let owner = login(&router, "owner").await;
    let viewer = login(&router, "viewer").await;
    let document_id = create_document(&router, &owner).await;
    let (_, block) = send(
        &router,
        "POST",
        &format!("/api/documents/{document_id}/blocks"),
        Some(&owner),
        Some(json!({"markdown":"Initial"})),
    )
    .await;
    let block_id = block["block"]["id"].as_str().unwrap();
    assert_eq!(
        send(
            &router,
            "PUT",
            &format!("/api/documents/{document_id}/blocks/{block_id}/permissions"),
            Some(&owner),
            Some(json!({"viewer_ids":["owner","viewer"],"editor_ids":["owner"]})),
        )
        .await
        .0,
        StatusCode::OK
    );

    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let port = listener.local_addr().unwrap().port();
    let server = tokio::spawn(async move {
        let _ = axum::serve(listener, app(state)).await;
    });
    let mut owner_socket = block_socket(port, &document_id, block_id, &owner).await;
    let mut viewer_socket = block_socket(port, &document_id, block_id, &viewer).await;
    assert_eq!(read_server_frame(&mut owner_socket).await.0, 2);
    assert_eq!(read_server_frame(&mut viewer_socket).await.0, 2);

    write_text_frame(&mut owner_socket, r#"{"markdown":"Realtime block"}"#).await;
    let (_, owner_update) = read_server_frame(&mut owner_socket).await;
    let (_, viewer_update) = read_server_frame(&mut viewer_socket).await;
    for update in [owner_update, viewer_update] {
        let update: Value = serde_json::from_slice(&update).unwrap();
        assert_eq!(update["block"]["markdown"], "Realtime block");
    }

    write_text_frame(&mut viewer_socket, r#"{"markdown":"Forbidden write"}"#).await;
    let mut closed = [0_u8; 1];
    let bytes = tokio::time::timeout(
        std::time::Duration::from_secs(2),
        viewer_socket.read(&mut closed),
    )
    .await
    .expect("a viewer write must promptly close the block socket")
    .unwrap();
    assert!(bytes == 0 || closed[0] & 0x0f == 0x08);
    server.abort();
}
