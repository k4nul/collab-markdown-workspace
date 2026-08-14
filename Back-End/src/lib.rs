use std::{
    collections::HashMap,
    fs,
    io::{self, Write},
    net::SocketAddr,
    path::{Path as FilePath, PathBuf},
    sync::{Arc, RwLock},
};

#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

use axum::{
    Json, Router,
    extract::{
        Extension, Path, State, WebSocketUpgrade,
        ws::{Message, WebSocket},
    },
    http::{
        HeaderMap, HeaderValue, Method, StatusCode,
        header::{
            ACCESS_CONTROL_ALLOW_CREDENTIALS, ACCESS_CONTROL_ALLOW_HEADERS,
            ACCESS_CONTROL_ALLOW_METHODS, ACCESS_CONTROL_ALLOW_ORIGIN,
            ACCESS_CONTROL_REQUEST_METHOD, COOKIE, HOST, ORIGIN, SET_COOKIE, VARY,
        },
    },
    middleware::{self, Next},
    response::IntoResponse,
    routing::get,
};
use chrono::{DateTime, Duration, Utc};
use serde::{Deserialize, Serialize};
use subtle::ConstantTimeEq;
use tokio::sync::mpsc;
use uuid::Uuid;
use yrs::{
    Doc, ReadTxn, StateVector, Transact, Update,
    sync::{AwarenessUpdate, Message as YjsMessage, SyncMessage, awareness::AwarenessUpdateEntry},
    updates::{decoder::Decode, encoder::Encode},
};

mod workspace;

const MAX_WEBSOCKET_MESSAGE_BYTES: usize = 256 * 1024;
const MAX_DOCUMENT_SNAPSHOT_BYTES: usize = 4 * 1024 * 1024;
const MAX_PENDING_ROOM_MESSAGES: usize = 32;
const MAX_STATE_VECTOR_ENTRIES: usize = 4_096;
const MAX_AWARENESS_CLIENTS: usize = 256;
const MAX_AWARENESS_ROOM_BYTES: usize = 64 * 1024;
const MAX_YJS_UPDATE_CLIENTS: usize = 4_096;
const MAX_YJS_UPDATE_BLOCKS: usize = 16_384;
const MAX_YJS_CONTAINER_ENTRIES: usize = 4_096;
const MAX_YJS_NESTING_DEPTH: usize = 32;
pub const MIN_ADMIN_TOKEN_LENGTH: usize = 32;
const SESSION_COOKIE_NAME: &str = "collab_session";
const SESSION_TTL_SECONDS: i64 = 8 * 60 * 60;

#[derive(Clone)]
pub struct AppState {
    admin_token: Arc<str>,
    members: Arc<MemberDirectory>,
    sessions: Arc<SessionStore>,
    store: Arc<DocumentStore>,
    rooms: Arc<RwLock<HashMap<Uuid, Arc<Room>>>>,
}

impl AppState {
    pub fn new(admin_token: impl Into<String>) -> io::Result<Self> {
        Ok(Self {
            admin_token: Arc::from(validate_admin_token(admin_token.into())?),
            members: Arc::new(MemberDirectory::bootstrap()),
            sessions: Arc::new(SessionStore::default()),
            store: Arc::new(DocumentStore::in_memory()),
            rooms: Arc::new(RwLock::new(HashMap::new())),
        })
    }

    pub fn open(
        admin_token: impl Into<String>,
        data_directory: impl AsRef<FilePath>,
    ) -> io::Result<Self> {
        Ok(Self {
            admin_token: Arc::from(validate_admin_token(admin_token.into())?),
            members: Arc::new(MemberDirectory::bootstrap()),
            sessions: Arc::new(SessionStore::default()),
            store: Arc::new(DocumentStore::open(data_directory)?),
            rooms: Arc::new(RwLock::new(HashMap::new())),
        })
    }

    pub fn with_members(
        admin_token: impl Into<String>,
        members: impl IntoIterator<Item = (String, String)>,
    ) -> io::Result<Self> {
        Ok(Self {
            admin_token: Arc::from(validate_admin_token(admin_token.into())?),
            members: Arc::new(MemberDirectory::from_members(members)),
            sessions: Arc::new(SessionStore::default()),
            store: Arc::new(DocumentStore::in_memory()),
            rooms: Arc::new(RwLock::new(HashMap::new())),
        })
    }

    pub fn open_with_members(
        admin_token: impl Into<String>,
        data_directory: impl AsRef<FilePath>,
        members: impl IntoIterator<Item = (String, String)>,
    ) -> io::Result<Self> {
        Ok(Self {
            admin_token: Arc::from(validate_admin_token(admin_token.into())?),
            members: Arc::new(MemberDirectory::from_members(members)),
            sessions: Arc::new(SessionStore::default()),
            store: Arc::new(DocumentStore::open(data_directory)?),
            rooms: Arc::new(RwLock::new(HashMap::new())),
        })
    }

    fn room(&self, document_id: Uuid) -> Result<Arc<Room>, ApiError> {
        let mut rooms = self.rooms.write().map_err(|_| ApiError::internal())?;
        Ok(rooms
            .entry(document_id)
            .or_insert_with(|| Arc::new(Room::default()))
            .clone())
    }

    fn disconnect_room(&self, document_id: Uuid) -> Result<(), ApiError> {
        let room = self
            .rooms
            .write()
            .map_err(|_| ApiError::internal())?
            .remove(&document_id);
        if let Some(room) = room {
            room.disconnect_all();
        }
        Ok(())
    }

    fn authenticate_member(&self, login: &LoginRequest) -> Option<Member> {
        self.members
            .authenticate(login.user_id.as_deref(), &login.password, &self.admin_token)
    }
}

pub fn app(state: AppState) -> Router {
    Router::new()
        .route("/api/health", get(health))
        .route("/api/session", get(get_session).post(login).delete(logout))
        .route("/api/documents", get(list_documents).post(create_document))
        .route("/api/trash", get(list_trashed_documents))
        .route(
            "/api/documents/{document_id}",
            get(get_document)
                .patch(update_document)
                .delete(trash_document),
        )
        .route(
            "/api/documents/{document_id}/restore",
            axum::routing::post(restore_document),
        )
        .route(
            "/ws/{document_id}",
            get(connect_document).route_layer(middleware::from_fn_with_state(
                state.clone(),
                authorize_websocket,
            )),
        )
        .merge(workspace::routes(state.clone()))
        .layer(middleware::from_fn(cors))
        .layer(middleware::from_fn(validate_loopback_host))
        .with_state(state)
}

async fn validate_loopback_host(
    request: axum::extract::Request,
    next: Next,
) -> axum::response::Response {
    let allowed = request
        .headers()
        .get(HOST)
        .and_then(|host| host.to_str().ok())
        .is_some_and(is_loopback_host);
    if !allowed {
        return ApiError::forbidden().into_response();
    }
    next.run(request).await
}

fn is_loopback_host(host: &str) -> bool {
    match host.rsplit_once(':') {
        Some((name, port)) => {
            matches!(name, "localhost" | "127.0.0.1" | "[::1]") && port.parse::<u16>().is_ok()
        }
        None => matches!(host, "localhost" | "127.0.0.1" | "[::1]"),
    }
}

pub async fn serve(state: AppState, address: SocketAddr) -> std::io::Result<()> {
    validate_loopback_address(address)?;
    let listener = tokio::net::TcpListener::bind(address).await?;
    axum::serve(listener, app(state)).await
}

fn validate_admin_token(token: String) -> io::Result<String> {
    let normalized = token.trim();
    if normalized.len() >= MIN_ADMIN_TOKEN_LENGTH {
        Ok(normalized.to_owned())
    } else {
        Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            format!(
                "API_TOKEN must be an explicit token of at least {MIN_ADMIN_TOKEN_LENGTH} characters"
            ),
        ))
    }
}

pub fn validate_loopback_address(address: SocketAddr) -> io::Result<()> {
    if address.ip().is_loopback() {
        Ok(())
    } else {
        Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            "the backend only supports loopback HOST values until team sessions replace development tokens",
        ))
    }
}

async fn cors(request: axum::extract::Request, next: Next) -> axum::response::Response {
    let origin = request.headers().get(ORIGIN).cloned().filter(|origin| {
        matches!(
            origin.to_str(),
            Ok("http://localhost:5173") | Ok("http://127.0.0.1:5173")
        )
    });

    if request.method() == Method::OPTIONS
        && request
            .headers()
            .contains_key(ACCESS_CONTROL_REQUEST_METHOD)
    {
        let mut response = StatusCode::NO_CONTENT.into_response();
        if let Some(origin) = &origin {
            add_cors_headers(response.headers_mut(), origin);
        }
        return response;
    }

    let mut response = next.run(request).await;
    if let Some(origin) = &origin {
        add_cors_headers(response.headers_mut(), origin);
    }
    response
}

fn add_cors_headers(headers: &mut HeaderMap, origin: &HeaderValue) {
    headers.insert(ACCESS_CONTROL_ALLOW_ORIGIN, origin.clone());
    headers.insert(
        ACCESS_CONTROL_ALLOW_METHODS,
        HeaderValue::from_static("GET, POST, PATCH, DELETE, OPTIONS"),
    );
    headers.insert(
        ACCESS_CONTROL_ALLOW_HEADERS,
        HeaderValue::from_static("content-type"),
    );
    headers.insert(
        ACCESS_CONTROL_ALLOW_CREDENTIALS,
        HeaderValue::from_static("true"),
    );
    headers.insert(VARY, HeaderValue::from_static("Origin"));
}

async fn health() -> Json<HealthResponse> {
    Json(HealthResponse { status: "ok" })
}

async fn login(
    State(state): State<AppState>,
    Json(request): Json<LoginRequest>,
) -> Result<(HeaderMap, Json<SessionResponse>), ApiError> {
    let member = state
        .authenticate_member(&request)
        .ok_or_else(ApiError::unauthorized)?;
    let session = state.sessions.issue(member);
    let mut headers = HeaderMap::new();
    headers.insert(
        SET_COOKIE,
        session_cookie(&session.id.to_string(), SESSION_TTL_SECONDS),
    );
    Ok((headers, Json(SessionResponse::from(session))))
}

async fn get_session(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<SessionResponse>, ApiError> {
    Ok(Json(SessionResponse::from(require_session(
        &state, &headers,
    )?)))
}

async fn logout(State(state): State<AppState>, headers: HeaderMap) -> HeaderMap {
    if let Some(session_id) = session_id_from_headers(&headers) {
        state.sessions.revoke(session_id);
    }
    let mut response_headers = HeaderMap::new();
    response_headers.insert(SET_COOKIE, session_cookie("", 0));
    response_headers
}

async fn list_documents(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<DocumentsResponse>, ApiError> {
    let session = require_session(&state, &headers)?;
    let documents = state
        .store
        .documents()
        .map_err(|_| ApiError::internal())?
        .values()
        .filter(|document| {
            document.team_id == session.member.team_id && document.trashed_at.is_none()
        })
        .map(StoredDocument::public)
        .collect();
    Ok(Json(DocumentsResponse { documents }))
}

async fn list_trashed_documents(
    State(state): State<AppState>,
    headers: HeaderMap,
) -> Result<Json<DocumentsResponse>, ApiError> {
    let session = require_session(&state, &headers)?;
    let documents = state
        .store
        .documents()
        .map_err(|_| ApiError::internal())?
        .values()
        .filter(|document| {
            document.team_id == session.member.team_id && document.trashed_at.is_some()
        })
        .map(StoredDocument::public)
        .collect();
    Ok(Json(DocumentsResponse { documents }))
}

async fn create_document(
    State(state): State<AppState>,
    headers: HeaderMap,
    payload: Option<Json<CreateDocumentRequest>>,
) -> Result<(StatusCode, Json<CreateDocumentResponse>), ApiError> {
    let session = require_session(&state, &headers)?;
    let id = Uuid::new_v4();
    let document = StoredDocument::owned(
        id,
        payload.and_then(|Json(request)| request.title),
        &session.member,
    );
    let response = CreateDocumentResponse {
        document: document.public(),
    };
    state
        .store
        .insert(document)
        .map_err(|_| ApiError::internal())?;
    Ok((StatusCode::CREATED, Json(response)))
}

async fn get_document(
    State(state): State<AppState>,
    Path(document_id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<DocumentResponse>, ApiError> {
    let session = require_session(&state, &headers)?;
    let document = authorized_document(&state, document_id, &session)?;
    Ok(Json(DocumentResponse {
        document: document.public(),
    }))
}

async fn update_document(
    State(state): State<AppState>,
    Path(document_id): Path<Uuid>,
    headers: HeaderMap,
    Json(request): Json<UpdateDocumentRequest>,
) -> Result<Json<DocumentResponse>, ApiError> {
    let session = require_session(&state, &headers)?;
    let document = state
        .store
        .update(document_id, &session.member, request)
        .map_err(|_| ApiError::internal())??;
    Ok(Json(DocumentResponse {
        document: document.public(),
    }))
}

async fn trash_document(
    State(state): State<AppState>,
    Path(document_id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<DocumentResponse>, ApiError> {
    let session = require_session(&state, &headers)?;
    let document = state
        .store
        .set_trashed(document_id, &session.member, true)
        .map_err(|_| ApiError::internal())??;
    state.disconnect_room(document_id)?;
    Ok(Json(DocumentResponse {
        document: document.public(),
    }))
}

async fn restore_document(
    State(state): State<AppState>,
    Path(document_id): Path<Uuid>,
    headers: HeaderMap,
) -> Result<Json<DocumentResponse>, ApiError> {
    let session = require_session(&state, &headers)?;
    let document = state
        .store
        .set_trashed(document_id, &session.member, false)
        .map_err(|_| ApiError::internal())??;
    Ok(Json(DocumentResponse {
        document: document.public(),
    }))
}

async fn connect_document(
    State(state): State<AppState>,
    Path(document_id): Path<Uuid>,
    Extension(session): Extension<Session>,
    websocket: WebSocketUpgrade,
) -> impl IntoResponse {
    websocket
        .max_message_size(MAX_WEBSOCKET_MESSAGE_BYTES)
        .max_frame_size(MAX_WEBSOCKET_MESSAGE_BYTES)
        .on_upgrade(move |socket| serve_document_socket(state, document_id, session, socket))
}

async fn serve_document_socket(
    state: AppState,
    document_id: Uuid,
    session: Session,
    mut socket: WebSocket,
) {
    let Ok(mut revoked) = state.sessions.register_socket(session.id) else {
        return;
    };
    let Ok(room) = state.room(document_id) else {
        return;
    };
    let (sender, mut receiver) = mpsc::channel(MAX_PENDING_ROOM_MESSAGES);
    let connection_id = Uuid::new_v4();
    if room.register(connection_id, sender).is_err() {
        return;
    }
    if let Ok(Some(payload)) = room.awareness_update()
        && socket.send(Message::Binary(payload.into())).await.is_err()
    {
        if let Some(removal) = room.unregister(connection_id) {
            room.broadcast(connection_id, removal);
        }
        return;
    }

    let session_expiry = tokio::time::sleep(
        (session.expires_at - Utc::now())
            .to_std()
            .unwrap_or_default(),
    );
    tokio::pin!(session_expiry);

    loop {
        tokio::select! {
            _ = revoked.recv() => break,
            _ = &mut session_expiry => {
                state.sessions.revoke(session.id);
                break;
            }
            inbound = socket.recv() => match inbound {
                Some(Ok(Message::Binary(payload))) => {
                    let payload = payload.to_vec();
                    if payload.len() > MAX_WEBSOCKET_MESSAGE_BYTES {
                        break;
                    }
                    match process_yjs_message(&state.store, &room, document_id, connection_id, &payload) {
                        Ok(YjsMessageDisposition::Reply(replies)) => {
                            for reply in replies {
                                if socket.send(Message::Binary(reply.into())).await.is_err() {
                                    if let Some(removal) = room.unregister(connection_id) {
                                        room.broadcast(connection_id, removal);
                                    }
                                    return;
                                }
                            }
                        }
                        Ok(YjsMessageDisposition::Broadcast) => room.broadcast(connection_id, payload),
                        Ok(YjsMessageDisposition::Ignore) => {}
                        Err(()) => break,
                    }
                }
                Some(Ok(Message::Close(_))) | None | Some(Err(_)) => break,
                Some(Ok(Message::Ping(payload))) => {
                    if socket.send(Message::Pong(payload)).await.is_err() {
                        break;
                    }
                }
                Some(Ok(Message::Text(_))) | Some(Ok(Message::Pong(_))) => {}
            },
            outbound = receiver.recv() => match outbound {
                Some(payload) => {
                    if socket.send(Message::Binary(payload.into())).await.is_err() {
                        break;
                    }
                }
                None => break,
            }
        }
    }
    if let Some(removal) = room.unregister(connection_id) {
        room.broadcast(connection_id, removal);
    }
}

async fn authorize_websocket(
    State(state): State<AppState>,
    Path(document_id): Path<Uuid>,
    mut request: axum::extract::Request,
    next: Next,
) -> Result<axum::response::Response, ApiError> {
    let session = require_session(&state, request.headers())?;
    authorized_document(&state, document_id, &session)?;
    require_allowed_websocket_origin(request.headers())?;
    request.extensions_mut().insert(session);
    Ok(next.run(request).await)
}

fn require_allowed_websocket_origin(headers: &HeaderMap) -> Result<(), ApiError> {
    let origin = headers.get(ORIGIN).and_then(|value| value.to_str().ok());
    if matches!(
        origin,
        Some("http://localhost:5173" | "http://127.0.0.1:5173")
    ) {
        Ok(())
    } else {
        Err(ApiError::forbidden())
    }
}

fn authorized_document(
    state: &AppState,
    document_id: Uuid,
    session: &Session,
) -> Result<StoredDocument, ApiError> {
    let documents = state.store.documents().map_err(|_| ApiError::internal())?;
    let document = documents
        .get(&document_id)
        .ok_or_else(ApiError::not_found)?;
    if document.team_id != session.member.team_id || document.trashed_at.is_some() {
        return Err(ApiError::not_found());
    }
    Ok(document.clone())
}

fn session_id_from_headers(headers: &HeaderMap) -> Option<Uuid> {
    headers
        .get(COOKIE)
        .and_then(|value| value.to_str().ok())?
        .split(';')
        .map(str::trim)
        .find_map(|cookie| cookie.strip_prefix(&format!("{SESSION_COOKIE_NAME}=")))
        .and_then(|value| Uuid::parse_str(value).ok())
}

fn require_session(state: &AppState, headers: &HeaderMap) -> Result<Session, ApiError> {
    session_id_from_headers(headers)
        .and_then(|session_id| state.sessions.resolve(session_id))
        .ok_or_else(ApiError::unauthorized)
}

fn token_matches(provided: &str, expected: &str) -> bool {
    provided.len() == expected.len() && provided.as_bytes().ct_eq(expected.as_bytes()).into()
}

#[derive(Clone)]
struct Member {
    id: String,
    team_id: String,
}

struct MemberDirectory {
    members: HashMap<String, Member>,
}

impl MemberDirectory {
    fn bootstrap() -> Self {
        Self {
            members: HashMap::from([(
                "local-admin".to_owned(),
                Member {
                    id: "local-admin".to_owned(),
                    team_id: "local-team".to_owned(),
                },
            )]),
        }
    }

    fn from_members(members: impl IntoIterator<Item = (String, String)>) -> Self {
        let members = members
            .into_iter()
            .filter_map(|(id, team_id)| {
                let id = id.trim().to_owned();
                let team_id = team_id.trim().to_owned();
                (!id.is_empty() && !team_id.is_empty())
                    .then(|| (id.clone(), Member { id, team_id }))
            })
            .collect();
        Self { members }
    }

    fn authenticate(
        &self,
        user_id: Option<&str>,
        password: &str,
        admin_token: &str,
    ) -> Option<Member> {
        let user_id = user_id.unwrap_or("local-admin").trim();
        let member = self.members.get(user_id)?;
        token_matches(password, admin_token).then(|| member.clone())
    }

    fn team_members(&self, team_id: &str) -> Vec<Member> {
        let mut members = self
            .members
            .values()
            .filter(|member| member.team_id == team_id)
            .cloned()
            .collect::<Vec<_>>();
        members.sort_by(|left, right| left.id.cmp(&right.id));
        members
    }

    fn contains_team_member(&self, team_id: &str, member_id: &str) -> bool {
        self.members
            .get(member_id)
            .is_some_and(|member| member.team_id == team_id)
    }
}

#[derive(Clone)]
struct Session {
    id: Uuid,
    member: Member,
    expires_at: DateTime<Utc>,
}

#[derive(Default)]
struct SessionStore {
    sessions: RwLock<HashMap<Uuid, Session>>,
    socket_revocations: RwLock<HashMap<Uuid, Vec<mpsc::Sender<()>>>>,
}

impl SessionStore {
    fn issue(&self, member: Member) -> Session {
        let now = Utc::now();
        let session = Session {
            id: Uuid::new_v4(),
            member,
            expires_at: now + Duration::seconds(SESSION_TTL_SECONDS),
        };
        if let Ok(mut sessions) = self.sessions.write() {
            sessions.retain(|_, current| current.expires_at > now);
            sessions.insert(session.id, session.clone());
        }
        session
    }

    fn resolve(&self, session_id: Uuid) -> Option<Session> {
        let now = Utc::now();
        let mut sessions = self.sessions.write().ok()?;
        sessions.retain(|_, current| current.expires_at > now);
        sessions.get(&session_id).cloned()
    }

    fn register_socket(&self, session_id: Uuid) -> Result<mpsc::Receiver<()>, ()> {
        self.resolve(session_id).ok_or(())?;
        let (sender, receiver) = mpsc::channel(1);
        self.socket_revocations
            .write()
            .map_err(|_| ())?
            .entry(session_id)
            .or_default()
            .push(sender);
        Ok(receiver)
    }

    fn revoke(&self, session_id: Uuid) {
        if let Ok(mut sessions) = self.sessions.write() {
            sessions.remove(&session_id);
        }
        if let Ok(mut sockets) = self.socket_revocations.write()
            && let Some(senders) = sockets.remove(&session_id)
        {
            for sender in senders {
                let _ = sender.try_send(());
            }
        }
    }
}

fn session_cookie(value: &str, max_age_seconds: i64) -> HeaderValue {
    format!(
        "{SESSION_COOKIE_NAME}={value}; HttpOnly; SameSite=Strict; Path=/; Max-Age={max_age_seconds}"
    )
    .parse()
    .expect("session cookie value is generated internally")
}

#[derive(Clone, Deserialize, Serialize)]
struct StoredDocument {
    id: Uuid,
    title: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    hide_preview: bool,
    #[serde(default)]
    trashed_at: Option<DateTime<Utc>>,
    #[serde(default)]
    trashed_by: Option<String>,
    #[serde(default = "bootstrap_member_id")]
    owner_id: String,
    #[serde(default = "bootstrap_team_id")]
    team_id: String,
}

fn bootstrap_member_id() -> String {
    "local-admin".to_owned()
}
fn bootstrap_team_id() -> String {
    "local-team".to_owned()
}

struct Room {
    clients: RwLock<HashMap<Uuid, mpsc::Sender<Vec<u8>>>>,
    awareness: RwLock<RoomAwareness>,
}

#[derive(Default)]
struct RoomAwareness {
    clients: HashMap<u64, AwarenessUpdateEntry>,
    owners: HashMap<u64, Uuid>,
}

#[derive(Deserialize)]
struct AwarenessState {
    client: AwarenessClient,
    user: AwarenessUser,
}

#[derive(Deserialize)]
struct AwarenessClient {
    id: String,
    kind: String,
}

#[derive(Deserialize)]
struct AwarenessUser {
    color: String,
    id: String,
    name: String,
}

impl Default for Room {
    fn default() -> Self {
        Self {
            clients: RwLock::new(HashMap::new()),
            awareness: RwLock::new(RoomAwareness::default()),
        }
    }
}

impl Room {
    fn register(&self, connection_id: Uuid, sender: mpsc::Sender<Vec<u8>>) -> Result<(), ()> {
        self.clients
            .write()
            .map_err(|_| ())?
            .insert(connection_id, sender);
        Ok(())
    }

    fn unregister(&self, connection_id: Uuid) -> Option<Vec<u8>> {
        if let Ok(mut clients) = self.clients.write() {
            clients.remove(&connection_id);
        }
        let mut awareness = self.awareness.write().ok()?;
        let removed = awareness
            .owners
            .iter()
            .filter_map(|(client_id, owner)| (*owner == connection_id).then_some(*client_id))
            .collect::<Vec<_>>();
        if removed.is_empty() {
            return None;
        }
        let mut clients = HashMap::new();
        for client_id in removed {
            awareness.owners.remove(&client_id);
            if let Some(entry) = awareness.clients.remove(&client_id) {
                clients.insert(
                    client_id,
                    AwarenessUpdateEntry {
                        clock: entry.clock.saturating_add(1),
                        json: "null".to_owned(),
                    },
                );
            }
        }
        (!clients.is_empty())
            .then(|| YjsMessage::Awareness(AwarenessUpdate { clients }).encode_v1())
    }

    fn disconnect_all(&self) {
        if let Ok(mut clients) = self.clients.write() {
            clients.clear();
        }
        if let Ok(mut awareness) = self.awareness.write() {
            *awareness = RoomAwareness::default();
        }
    }

    fn broadcast(&self, source: Uuid, payload: Vec<u8>) {
        if let Ok(mut clients) = self.clients.write() {
            clients.retain(|connection_id, sender| {
                *connection_id == source
                    || !matches!(
                        sender.try_send(payload.clone()),
                        Err(mpsc::error::TrySendError::Closed(_))
                    )
            });
        }
    }

    fn apply_awareness(&self, connection_id: Uuid, update: AwarenessUpdate) -> Result<(), ()> {
        let mut awareness = self.awareness.write().map_err(|_| ())?;
        validate_awareness_update(&awareness, connection_id, &update)?;
        for (client_id, entry) in update.clients {
            let replace = awareness.clients.get(&client_id).is_none_or(|current| {
                entry.clock > current.clock
                    || (entry.clock == current.clock && entry.json == "null")
            });
            if !replace {
                continue;
            }
            if entry.json == "null" {
                awareness.clients.remove(&client_id);
                awareness.owners.remove(&client_id);
            } else {
                awareness.owners.insert(client_id, connection_id);
                awareness.clients.insert(client_id, entry);
            }
        }
        Ok(())
    }

    fn awareness_update(&self) -> Result<Option<Vec<u8>>, ()> {
        let awareness = self.awareness.read().map_err(|_| ())?;
        if awareness.clients.is_empty() {
            return Ok(None);
        }
        let clients = awareness
            .clients
            .iter()
            .map(|(&client_id, entry)| {
                (
                    client_id,
                    AwarenessUpdateEntry {
                        clock: entry.clock,
                        json: entry.json.clone(),
                    },
                )
            })
            .collect();
        Ok(Some(
            YjsMessage::Awareness(AwarenessUpdate { clients }).encode_v1(),
        ))
    }
}

fn validate_awareness_update(
    awareness: &RoomAwareness,
    connection_id: Uuid,
    update: &AwarenessUpdate,
) -> Result<(), ()> {
    let owned_client_id = awareness
        .owners
        .iter()
        .find_map(|(client_id, owner)| (*owner == connection_id).then_some(*client_id));
    let mut claimed_client_id = None;
    let retained_bytes = awareness
        .clients
        .iter()
        .filter(|(client_id, _)| !update.clients.contains_key(client_id))
        .map(|(_, entry)| entry.json.len())
        .sum::<usize>();
    let update_bytes = update
        .clients
        .values()
        .filter(|entry| entry.json != "null")
        .map(|entry| entry.json.len())
        .sum::<usize>();
    if retained_bytes.saturating_add(update_bytes) > MAX_AWARENESS_ROOM_BYTES {
        return Err(());
    }
    let retained_clients = awareness
        .clients
        .keys()
        .filter(|client_id| !update.clients.contains_key(client_id))
        .count();
    let added_clients = update
        .clients
        .iter()
        .filter(|(client_id, entry)| {
            entry.json != "null" && !awareness.clients.contains_key(client_id)
        })
        .count();
    if retained_clients.saturating_add(added_clients) > MAX_AWARENESS_CLIENTS {
        return Err(());
    }

    for (client_id, entry) in &update.clients {
        let owner = awareness.owners.get(client_id);
        if owner.is_some_and(|owner| *owner != connection_id) {
            return Err(());
        }
        if entry.json == "null" {
            if owner.is_none() {
                return Err(());
            }
            continue;
        }
        validate_awareness_state(&entry.json)?;
        if owned_client_id.is_some_and(|owned_client_id| owned_client_id != *client_id) {
            return Err(());
        }
        if claimed_client_id.is_some_and(|claimed_client_id| claimed_client_id != *client_id) {
            return Err(());
        }
        claimed_client_id = Some(*client_id);
    }

    Ok(())
}

fn validate_awareness_state(json: &str) -> Result<(), ()> {
    let state: AwarenessState = serde_json::from_str(json).map_err(|_| ())?;
    if [
        state.client.id,
        state.client.kind,
        state.user.id,
        state.user.name,
    ]
    .iter()
    .any(|value| value.trim().is_empty() || value.len() > 128)
    {
        return Err(());
    }
    let color = state.user.color;
    if color.len() != 7
        || !color.starts_with('#')
        || !color.as_bytes()[1..].iter().all(u8::is_ascii_hexdigit)
    {
        return Err(());
    }
    Ok(())
}

#[derive(Clone, Default, Deserialize, Serialize)]
struct StoredState {
    documents: HashMap<Uuid, StoredDocument>,
    snapshots: HashMap<Uuid, Vec<u8>>,
    #[serde(default)]
    pending_updates: HashMap<Uuid, Vec<Vec<u8>>>,
    #[serde(default)]
    pending_delete_updates: HashMap<Uuid, Vec<Vec<u8>>>,
    #[serde(default)]
    workspace: workspace::WorkspaceData,
}

struct DocumentStore {
    path: Option<PathBuf>,
    state: RwLock<StoredState>,
}

impl DocumentStore {
    fn in_memory() -> Self {
        Self {
            path: None,
            state: RwLock::new(StoredState::default()),
        }
    }

    fn open(data_directory: impl AsRef<FilePath>) -> io::Result<Self> {
        let data_directory = data_directory.as_ref();
        let existed = data_directory.exists();
        fs::create_dir_all(data_directory)?;
        #[cfg(unix)]
        if !existed {
            fs::set_permissions(data_directory, fs::Permissions::from_mode(0o700))?;
        }
        let path = data_directory.join("collaboration-state.json");
        let state = match fs::read(&path) {
            Ok(contents) => serde_json::from_slice(&contents).map_err(io::Error::other)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => StoredState::default(),
            Err(error) => return Err(error),
        };
        let store = Self {
            path: Some(path),
            state: RwLock::new(state),
        };
        // Rewriting the parsed state materializes default owner/team fields for
        // documents persisted before the session migration and drops their
        // obsolete per-document credential fields.
        let migrated_state = store
            .state
            .read()
            .map_err(|_| io::Error::other("document store lock poisoned"))?
            .clone();
        store.persist(&migrated_state)?;
        Ok(store)
    }

    fn documents(&self) -> Result<HashMap<Uuid, StoredDocument>, ()> {
        Ok(self.state.read().map_err(|_| ())?.documents.clone())
    }

    fn insert(&self, document: StoredDocument) -> io::Result<()> {
        self.replace_state(|state| {
            state.documents.insert(document.id, document);
        })
    }

    fn update(
        &self,
        document_id: Uuid,
        member: &Member,
        request: UpdateDocumentRequest,
    ) -> Result<Result<StoredDocument, ApiError>, io::Error> {
        let mut state = self
            .state
            .write()
            .map_err(|_| io::Error::other("document store lock poisoned"))?;
        let mut replacement = state.clone();
        let document = replacement
            .documents
            .get(&document_id)
            .cloned()
            .ok_or_else(ApiError::not_found);
        let mut document = match document {
            Ok(document) if document.team_id == member.team_id && document.trashed_at.is_none() => {
                document
            }
            Ok(_) => return Ok(Err(ApiError::not_found())),
            Err(error) => return Ok(Err(error)),
        };
        if let Err(error) = document.apply(request) {
            return Ok(Err(error));
        }
        let updated = document.clone();
        replacement.documents.insert(document_id, document);
        self.persist(&replacement)?;
        *state = replacement;
        Ok(Ok(updated))
    }

    fn set_trashed(
        &self,
        document_id: Uuid,
        member: &Member,
        trashed: bool,
    ) -> Result<Result<StoredDocument, ApiError>, io::Error> {
        let mut state = self
            .state
            .write()
            .map_err(|_| io::Error::other("document store lock poisoned"))?;
        let mut replacement = state.clone();
        let document = replacement
            .documents
            .get_mut(&document_id)
            .ok_or_else(ApiError::not_found);
        let document = match document {
            Ok(document) if document.team_id == member.team_id => document,
            Ok(_) => return Ok(Err(ApiError::not_found())),
            Err(error) => return Ok(Err(error)),
        };
        if trashed == document.trashed_at.is_some() {
            return Ok(Err(ApiError::not_found()));
        }
        let now = Utc::now();
        document.updated_at = now;
        if trashed {
            document.trashed_at = Some(now);
            document.trashed_by = Some(member.id.clone());
        } else {
            document.trashed_at = None;
            document.trashed_by = None;
        }
        let updated = document.clone();
        self.persist(&replacement)?;
        *state = replacement;
        Ok(Ok(updated))
    }

    fn snapshot(&self, document_id: Uuid) -> Result<Vec<u8>, ()> {
        Ok(self
            .state
            .read()
            .map_err(|_| ())?
            .snapshots
            .get(&document_id)
            .cloned()
            .unwrap_or_default())
    }

    #[cfg(test)]
    fn pending_updates(&self, document_id: Uuid) -> Result<Vec<Vec<u8>>, ()> {
        Ok(self
            .state
            .read()
            .map_err(|_| ())?
            .pending_updates
            .get(&document_id)
            .cloned()
            .unwrap_or_default())
    }

    #[cfg(test)]
    fn pending_delete_updates(&self, document_id: Uuid) -> Result<Vec<Vec<u8>>, ()> {
        Ok(self
            .state
            .read()
            .map_err(|_| ())?
            .pending_delete_updates
            .get(&document_id)
            .cloned()
            .unwrap_or_default())
    }

    fn apply_yjs_update(
        &self,
        document_id: Uuid,
        update: Update,
        update_has_delete_set: bool,
    ) -> Result<bool, ()> {
        let mut state = self.state.write().map_err(|_| ())?;
        if state
            .documents
            .get(&document_id)
            .is_none_or(|document| document.trashed_at.is_some())
        {
            return Err(());
        }
        let mut replacement = state.clone();
        let encoded_update = update.encode_v1();
        let previous_snapshot = state
            .snapshots
            .get(&document_id)
            .cloned()
            .unwrap_or_default();
        let previous_pending_updates = state
            .pending_updates
            .get(&document_id)
            .cloned()
            .unwrap_or_default();
        let previous_pending_delete_updates = state
            .pending_delete_updates
            .get(&document_id)
            .cloned()
            .unwrap_or_default();
        let snapshot = replacement.snapshots.entry(document_id).or_default();
        let pending_updates = replacement
            .pending_updates
            .remove(&document_id)
            .unwrap_or_default();
        let pending_delete_updates = replacement
            .pending_delete_updates
            .remove(&document_id)
            .unwrap_or_default();
        let document = document_from_snapshot(snapshot).map_err(|_| ())?;
        let (snapshot, pending_updates, pending_delete_updates) = {
            let mut transaction = document.transact_mut();
            transaction.apply_update(update);
            for pending_update in &pending_updates {
                transaction.apply_update(Update::decode_v1(pending_update).map_err(|_| ())?);
            }
            for pending_delete_update in &pending_delete_updates {
                transaction.apply_update(Update::decode_v1(pending_delete_update).map_err(|_| ())?);
            }
            let snapshot = transaction.encode_state_as_update_v1(&StateVector::default());
            let pending_updates = transaction
                .store()
                .pending_update()
                .map(|pending| vec![pending.update.encode_v1()])
                .unwrap_or_default();
            let mut pending_delete_updates = pending_delete_updates;
            if update_has_delete_set
                && !pending_delete_updates
                    .iter()
                    .any(|pending| pending == &encoded_update)
            {
                pending_delete_updates.push(encoded_update);
            }
            let pending_delete_updates = retain_unresolved_delete_updates(
                pending_delete_updates,
                &transaction.state_vector(),
            )?;
            (snapshot, pending_updates, pending_delete_updates)
        };
        let pending_bytes = pending_updates.iter().map(Vec::len).sum::<usize>()
            + pending_delete_updates.iter().map(Vec::len).sum::<usize>();
        if snapshot.len() + pending_bytes > MAX_DOCUMENT_SNAPSHOT_BYTES {
            return Err(());
        }
        if previous_snapshot == snapshot
            && previous_pending_updates == pending_updates
            && previous_pending_delete_updates == pending_delete_updates
        {
            return Ok(false);
        }
        replacement.snapshots.insert(document_id, snapshot);
        if !pending_updates.is_empty() {
            replacement
                .pending_updates
                .insert(document_id, pending_updates);
        }
        if !pending_delete_updates.is_empty() {
            replacement
                .pending_delete_updates
                .insert(document_id, pending_delete_updates);
        }
        replacement
            .documents
            .get_mut(&document_id)
            .ok_or(())?
            .updated_at = Utc::now();
        self.persist(&replacement).map_err(|_| ())?;
        *state = replacement;
        Ok(true)
    }

    fn replace_state(&self, mutate: impl FnOnce(&mut StoredState)) -> io::Result<()> {
        let mut state = self
            .state
            .write()
            .map_err(|_| io::Error::other("document store lock poisoned"))?;
        let mut replacement = state.clone();
        mutate(&mut replacement);
        self.persist(&replacement)?;
        *state = replacement;
        Ok(())
    }

    fn persist(&self, state: &StoredState) -> io::Result<()> {
        let Some(path) = &self.path else {
            return Ok(());
        };
        let serialized = serde_json::to_vec(state).map_err(io::Error::other)?;
        let file_name = path
            .file_name()
            .and_then(|name| name.to_str())
            .ok_or_else(|| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "state path has no valid file name",
                )
            })?;
        let temporary = path.with_file_name(format!(".{file_name}.{}.tmp", Uuid::new_v4()));
        let mut options = fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        options.mode(0o600);
        let mut file = options.open(&temporary)?;
        file.write_all(&serialized)?;
        file.sync_all()?;
        fs::rename(temporary, path)?;
        sync_parent_directory(path)
    }
}

#[cfg(unix)]
fn sync_parent_directory(path: &FilePath) -> io::Result<()> {
    let parent = path.parent().ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "state path has no parent directory",
        )
    })?;
    fs::File::open(parent)?.sync_all()
}

#[cfg(not(unix))]
fn sync_parent_directory(_: &FilePath) -> io::Result<()> {
    Ok(())
}

enum YjsMessageDisposition {
    Broadcast,
    Ignore,
    Reply(Vec<Vec<u8>>),
}

fn process_yjs_message(
    store: &DocumentStore,
    room: &Room,
    document_id: Uuid,
    connection_id: Uuid,
    payload: &[u8],
) -> Result<YjsMessageDisposition, ()> {
    validate_yjs_message_structure(payload)?;
    let message = YjsMessage::decode_v1(payload).map_err(|_| ())?;
    match message {
        YjsMessage::Sync(SyncMessage::SyncStep1(state_vector)) => {
            let document = document_from_snapshot(&store.snapshot(document_id)?).map_err(|_| ())?;
            let update = document.transact().encode_state_as_update_v1(&state_vector);
            let server_state_vector = document.transact().state_vector();
            Ok(YjsMessageDisposition::Reply(vec![
                YjsMessage::Sync(SyncMessage::SyncStep2(update)).encode_v1(),
                YjsMessage::Sync(SyncMessage::SyncStep1(server_state_vector)).encode_v1(),
            ]))
        }
        YjsMessage::Sync(SyncMessage::SyncStep2(update))
        | YjsMessage::Sync(SyncMessage::Update(update)) => {
            let update_has_delete_set = !validate_yjs_update(&update)?.is_empty();
            let update = Update::decode_v1(&update).map_err(|_| ())?;
            Ok(
                if store.apply_yjs_update(document_id, update, update_has_delete_set)? {
                    YjsMessageDisposition::Broadcast
                } else {
                    YjsMessageDisposition::Ignore
                },
            )
        }
        YjsMessage::Awareness(update) => {
            room.apply_awareness(connection_id, update)?;
            Ok(YjsMessageDisposition::Broadcast)
        }
        YjsMessage::AwarenessQuery => Ok(room
            .awareness_update()?
            .map_or(YjsMessageDisposition::Ignore, |reply| {
                YjsMessageDisposition::Reply(vec![reply])
            })),
        YjsMessage::Auth(_) | YjsMessage::Custom(_, _) => Err(()),
    }
}

/// Applies bounded structural and UTF-8 checks before handing untrusted bytes
/// to the pinned Yrs v1 decoder. That decoder accepts borrowed strings using
/// `from_utf8_unchecked`, so every decoder-facing string must be checked here.
fn validate_yjs_message_structure(payload: &[u8]) -> Result<(), ()> {
    let mut reader = YjsWireReader::new(payload);
    match reader.read_var()? {
        0 => match reader.read_var()? {
            0 => {
                let mut state_vector = YjsWireReader::new(reader.read_buffer()?);
                let entry_count = state_vector.read_count(MAX_STATE_VECTOR_ENTRIES)?;
                if entry_count > MAX_STATE_VECTOR_ENTRIES
                    || entry_count > state_vector.remaining() / 2
                {
                    return Err(());
                }
                for _ in 0..entry_count {
                    state_vector.read_u32()?;
                    state_vector.read_u32()?;
                }
                (state_vector.remaining() == 0).then_some(()).ok_or(())?;
            }
            1 | 2 => {
                validate_yjs_update(reader.read_buffer()?)?;
            }
            _ => return Err(()),
        },
        1 => {
            let mut awareness = YjsWireReader::new(reader.read_buffer()?);
            let entry_count = awareness.read_count(MAX_AWARENESS_CLIENTS)?;
            if entry_count > MAX_AWARENESS_CLIENTS || entry_count > awareness.remaining() / 3 {
                return Err(());
            }
            for _ in 0..entry_count {
                awareness.read_var()?;
                awareness.read_u32()?;
                awareness.read_string()?;
            }
            (awareness.remaining() == 0).then_some(()).ok_or(())?;
        }
        3 => {}
        // The application rejects authentication and custom messages. Reject
        // them before their decoder can inspect an untrusted string or buffer.
        _ => return Err(()),
    }
    (reader.remaining() == 0).then_some(()).ok_or(())
}

fn validate_yjs_update(payload: &[u8]) -> Result<Vec<(u64, u32)>, ()> {
    let mut reader = YjsWireReader::new(payload);
    let client_count = reader.read_count(MAX_YJS_UPDATE_CLIENTS)?;
    if client_count > reader.remaining() / 3 {
        return Err(());
    }
    let mut block_count: usize = 0;
    for _ in 0..client_count {
        let client_blocks = reader.read_count(MAX_YJS_UPDATE_BLOCKS)?;
        block_count = block_count.checked_add(client_blocks).ok_or(())?;
        if block_count > MAX_YJS_UPDATE_BLOCKS || client_blocks > reader.remaining() {
            return Err(());
        }
        reader.read_u32()?;
        let mut clock = reader.read_u32()?;
        for _ in 0..client_blocks {
            clock = clock
                .checked_add(validate_yjs_block(&mut reader)?)
                .ok_or(())?;
        }
    }
    let delete_clients = reader.read_count(MAX_YJS_UPDATE_CLIENTS)?;
    let mut delete_ranges = Vec::new();
    for _ in 0..delete_clients {
        let client_id = u64::from(reader.read_u32()?);
        let ranges = reader.read_count(MAX_YJS_CONTAINER_ENTRIES)?;
        for _ in 0..ranges {
            // This service only accepts v1 updates, whose delete-set clocks and
            // lengths are absolute values. (The delta/+1 encoding is v2-only.)
            let clock = reader.read_u32()?;
            let length = reader.read_u32()?;
            let end_clock = clock.checked_add(length).ok_or(())?;
            delete_ranges.push((client_id, end_clock));
        }
    }
    (reader.remaining() == 0).then_some(delete_ranges).ok_or(())
}

fn retain_unresolved_delete_updates(
    pending_updates: Vec<Vec<u8>>,
    state_vector: &StateVector,
) -> Result<Vec<Vec<u8>>, ()> {
    pending_updates
        .into_iter()
        .map(|update| {
            let delete_ranges = validate_yjs_update(&update)?;
            let resolved = !delete_ranges.is_empty()
                && delete_ranges
                    .iter()
                    .all(|(client_id, end_clock)| state_vector.get(client_id) >= *end_clock);
            Ok((update, resolved))
        })
        .filter_map(|result: Result<(Vec<u8>, bool), ()>| match result {
            Ok((update, false)) => Some(Ok(update)),
            Ok((_, true)) => None,
            Err(()) => Some(Err(())),
        })
        .collect()
}

fn validate_yjs_block(reader: &mut YjsWireReader<'_>) -> Result<u32, ()> {
    let info = reader.read_u8()?;
    match info {
        0 | 10 => reader.read_u32(),
        _ => {
            if info & 0b1000_0000 != 0 {
                reader.read_id()?;
            }
            if info & 0b0100_0000 != 0 {
                reader.read_id()?;
            }
            if info & 0b1100_0000 == 0 {
                if reader.read_u32()? == 1 {
                    reader.read_string()?;
                } else {
                    reader.read_id()?;
                }
            }
            if info & 0b0010_0000 != 0 {
                reader.read_string()?;
            }
            match info & 0b1111 {
                1 => reader.read_u32(),
                2 => {
                    let count = reader.read_count(MAX_YJS_CONTAINER_ENTRIES)?;
                    let count = count.checked_add(1).ok_or(())?;
                    for _ in 0..count {
                        reader.read_string()?;
                    }
                    u32::try_from(count).map_err(|_| ())
                }
                3 => {
                    reader.read_buffer()?;
                    Ok(1)
                }
                4 => {
                    let value = reader.read_string()?;
                    u32::try_from(value.len()).map_err(|_| ())
                }
                5 => {
                    reader.read_json()?;
                    Ok(1)
                }
                6 => {
                    reader.read_string()?;
                    reader.read_json()?;
                    Ok(0)
                }
                7 => {
                    validate_yjs_type_ref(reader)?;
                    Ok(1)
                }
                8 => {
                    let count = reader.read_count(MAX_YJS_CONTAINER_ENTRIES)?;
                    for _ in 0..count {
                        validate_yjs_any(reader, 0)?;
                    }
                    u32::try_from(count).map_err(|_| ())
                }
                9 => {
                    reader.read_string()?;
                    validate_yjs_any(reader, 0)?;
                    Ok(1)
                }
                11 => {
                    let flags = reader.read_u32()?;
                    reader.read_id()?;
                    if flags & 1 == 0 {
                        reader.read_id()?;
                    }
                    Ok(0)
                }
                _ => Err(()),
            }
        }
    }
}

fn validate_yjs_type_ref(reader: &mut YjsWireReader<'_>) -> Result<(), ()> {
    match reader.read_u8()? {
        0..=2 | 4..=6 | 9 | 15 => Ok(()),
        3 => reader.read_string().map(|_| ()),
        _ => Err(()),
    }
}

fn validate_yjs_any(reader: &mut YjsWireReader<'_>, depth: usize) -> Result<(), ()> {
    if depth >= MAX_YJS_NESTING_DEPTH {
        return Err(());
    }
    match reader.read_u8()? {
        120 | 121 | 126 | 127 => Ok(()),
        122 => reader.read_exact(8),
        123 => reader.read_exact(8),
        124 => reader.read_exact(4),
        125 => reader.read_signed_var().map(|_| ()),
        116 => reader.read_buffer().map(|_| ()),
        119 => reader.read_string().map(|_| ()),
        117 => {
            let count = reader.read_count(MAX_YJS_CONTAINER_ENTRIES)?;
            for _ in 0..count {
                validate_yjs_any(reader, depth + 1)?;
            }
            Ok(())
        }
        118 => {
            let count = reader.read_count(MAX_YJS_CONTAINER_ENTRIES)?;
            for _ in 0..count {
                reader.read_string()?;
                validate_yjs_any(reader, depth + 1)?;
            }
            Ok(())
        }
        _ => Err(()),
    }
}

struct YjsWireReader<'a> {
    bytes: &'a [u8],
    position: usize,
}

impl<'a> YjsWireReader<'a> {
    fn new(bytes: &'a [u8]) -> Self {
        Self { bytes, position: 0 }
    }

    fn remaining(&self) -> usize {
        self.bytes.len().saturating_sub(self.position)
    }

    fn read_buffer(&mut self) -> Result<&'a [u8], ()> {
        let length = usize::try_from(self.read_var()?).map_err(|_| ())?;
        let end = self.position.checked_add(length).ok_or(())?;
        let buffer = self.bytes.get(self.position..end).ok_or(())?;
        self.position = end;
        Ok(buffer)
    }

    fn read_string(&mut self) -> Result<&'a str, ()> {
        std::str::from_utf8(self.read_buffer()?).map_err(|_| ())
    }

    fn read_json(&mut self) -> Result<(), ()> {
        serde_json::from_str::<serde_json::Value>(self.read_string()?).map_err(|_| ())?;
        Ok(())
    }

    fn read_count(&mut self, maximum: usize) -> Result<usize, ()> {
        let count = usize::try_from(self.read_var()?).map_err(|_| ())?;
        (count <= maximum).then_some(count).ok_or(())
    }

    fn read_u32(&mut self) -> Result<u32, ()> {
        u32::try_from(self.read_var()?).map_err(|_| ())
    }

    fn read_id(&mut self) -> Result<(), ()> {
        self.read_u32()?;
        self.read_u32()?;
        Ok(())
    }

    fn read_exact(&mut self, length: usize) -> Result<(), ()> {
        let end = self.position.checked_add(length).ok_or(())?;
        self.bytes.get(self.position..end).ok_or(())?;
        self.position = end;
        Ok(())
    }

    fn read_u8(&mut self) -> Result<u8, ()> {
        let byte = *self.bytes.get(self.position).ok_or(())?;
        self.position += 1;
        Ok(byte)
    }

    fn read_var(&mut self) -> Result<u64, ()> {
        let mut value = 0_u64;
        for shift in (0..64).step_by(7) {
            let byte = *self.bytes.get(self.position).ok_or(())?;
            self.position += 1;
            let chunk = u64::from(byte & 0x7f);
            if shift == 63 && chunk > 1 {
                return Err(());
            }
            value |= chunk << shift;
            if byte & 0x80 == 0 {
                return Ok(value);
            }
        }
        Err(())
    }

    fn read_signed_var(&mut self) -> Result<(), ()> {
        for _ in 0..10 {
            if self.read_u8()? & 0x80 == 0 {
                return Ok(());
            }
        }
        Err(())
    }
}

fn document_from_snapshot(snapshot: &[u8]) -> Result<Doc, yrs::encoding::read::Error> {
    let document = Doc::new();
    if !snapshot.is_empty() {
        let update = Update::decode_v1(snapshot)?;
        document.transact_mut().apply_update(update);
    }
    Ok(document)
}

impl StoredDocument {
    #[cfg(test)]
    fn new(id: Uuid, title: Option<String>) -> Self {
        Self::owned(
            id,
            title,
            &Member {
                id: bootstrap_member_id(),
                team_id: bootstrap_team_id(),
            },
        )
    }

    fn owned(id: Uuid, title: Option<String>, owner: &Member) -> Self {
        let now = Utc::now();
        let title = title
            .map(|title| title.trim().to_owned())
            .filter(|title| !title.is_empty())
            .unwrap_or_else(|| format!("Document {id}"));
        Self {
            id,
            title,
            created_at: now,
            updated_at: now,
            hide_preview: false,
            trashed_at: None,
            trashed_by: None,
            owner_id: owner.id.clone(),
            team_id: owner.team_id.clone(),
        }
    }

    fn apply(&mut self, request: UpdateDocumentRequest) -> Result<(), ApiError> {
        let mut changed = false;
        if let Some(title) = request.title {
            let title = title.trim();
            if title.is_empty() {
                return Err(ApiError::bad_request("title must not be empty"));
            }
            if self.title != title {
                self.title = title.to_owned();
                changed = true;
            }
        }
        if let Some(hide_preview) = request.hide_preview
            && self.hide_preview != hide_preview
        {
            self.hide_preview = hide_preview;
            changed = true;
        }
        if changed {
            self.updated_at = Utc::now();
        }
        Ok(())
    }

    fn public(&self) -> PublicDocument {
        PublicDocument {
            id: self.id,
            title: self.title.clone(),
            created_at: self.created_at,
            updated_at: self.updated_at,
            hide_preview: self.hide_preview,
            trashed_at: self.trashed_at,
            trashed_by: self.trashed_by.clone(),
        }
    }
}

#[derive(Serialize)]
struct HealthResponse {
    status: &'static str,
}

#[derive(Serialize)]
struct DocumentsResponse {
    documents: Vec<PublicDocument>,
}

#[derive(Serialize)]
struct DocumentResponse {
    document: PublicDocument,
}

#[derive(Serialize)]
struct CreateDocumentResponse {
    document: PublicDocument,
}

#[derive(Deserialize)]
struct LoginRequest {
    #[serde(default)]
    user_id: Option<String>,
    password: String,
}

#[derive(Serialize)]
struct SessionResponse {
    user_id: String,
    team_id: String,
    expires_at: DateTime<Utc>,
}

impl From<Session> for SessionResponse {
    fn from(session: Session) -> Self {
        Self {
            user_id: session.member.id,
            team_id: session.member.team_id,
            expires_at: session.expires_at,
        }
    }
}

#[derive(Serialize)]
struct PublicDocument {
    id: Uuid,
    title: String,
    created_at: DateTime<Utc>,
    updated_at: DateTime<Utc>,
    hide_preview: bool,
    trashed_at: Option<DateTime<Utc>>,
    trashed_by: Option<String>,
}

#[derive(Deserialize)]
struct CreateDocumentRequest {
    title: Option<String>,
}

#[derive(Deserialize)]
struct UpdateDocumentRequest {
    title: Option<String>,
    hide_preview: Option<bool>,
}

struct ApiError {
    status: StatusCode,
    code: &'static str,
    message: &'static str,
}

impl ApiError {
    fn bad_request(_message: &'static str) -> Self {
        Self {
            status: StatusCode::BAD_REQUEST,
            code: "bad_request",
            message: "invalid document request",
        }
    }

    fn unauthorized() -> Self {
        Self {
            status: StatusCode::UNAUTHORIZED,
            code: "unauthorized",
            message: "authentication is required",
        }
    }

    fn forbidden() -> Self {
        Self {
            status: StatusCode::FORBIDDEN,
            code: "forbidden",
            message: "the supplied token cannot perform this operation",
        }
    }

    fn not_found() -> Self {
        Self {
            status: StatusCode::NOT_FOUND,
            code: "not_found",
            message: "document was not found",
        }
    }

    fn internal() -> Self {
        Self {
            status: StatusCode::INTERNAL_SERVER_ERROR,
            code: "internal_error",
            message: "unexpected server error",
        }
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> axum::response::Response {
        (
            self.status,
            Json(serde_json::json!({
                "error": self.code,
                "message": self.message,
            })),
        )
            .into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use yrs::{Any, GetString, Text, types::Attrs};

    #[tokio::test]
    async fn disconnecting_a_trashed_document_closes_existing_room_receivers() {
        let state = AppState::new("test-admin-token-for-local-validation-12345").unwrap();
        let document_id = Uuid::new_v4();
        let Ok(room) = state.room(document_id) else {
            panic!("room should be available");
        };
        let (sender, mut receiver) = mpsc::channel(1);
        room.register(Uuid::new_v4(), sender).unwrap();

        assert!(state.disconnect_room(document_id).is_ok());

        assert!(receiver.recv().await.is_none());
        assert!(!state.rooms.read().unwrap().contains_key(&document_id));
    }

    #[test]
    fn two_in_process_clients_relay_updates_and_reconnect_from_persisted_snapshot() {
        let data_directory =
            std::env::temp_dir().join(format!("collab-yjs-relay-test-{}", Uuid::new_v4()));
        let document_id = Uuid::new_v4();
        let store = DocumentStore::open(&data_directory).unwrap();
        let room = Room::default();
        let source_connection = Uuid::new_v4();
        let peer_connection = Uuid::new_v4();
        let (source_sender, mut source_messages) = mpsc::channel(1);
        let (peer_sender, mut peer_messages) = mpsc::channel(1);
        room.register(source_connection, source_sender).unwrap();
        room.register(peer_connection, peer_sender).unwrap();
        store
            .insert(StoredDocument::new(
                document_id,
                Some("Two client relay".to_owned()),
            ))
            .unwrap();

        let source = Doc::with_client_id(1);
        let content = source.get_or_insert_text("content");
        let update = {
            let mut transaction = source.transact_mut();
            content.push(&mut transaction, "relay survives reconnect");
            transaction.encode_update_v1()
        };
        let payload = YjsMessage::Sync(SyncMessage::Update(update)).encode_v1();

        assert!(matches!(
            process_yjs_message(&store, &room, document_id, source_connection, &payload,),
            Ok(YjsMessageDisposition::Broadcast)
        ));
        room.broadcast(source_connection, payload);
        assert!(source_messages.try_recv().is_err());
        let relayed = peer_messages
            .try_recv()
            .expect("a peer must receive the validated source update");
        let YjsMessage::Sync(SyncMessage::Update(relayed_update)) =
            YjsMessage::decode_v1(&relayed).unwrap()
        else {
            panic!("the room must relay a Yjs update");
        };
        let peer = Doc::new();
        peer.transact_mut()
            .apply_update(Update::decode_v1(&relayed_update).unwrap());
        assert_eq!(
            peer.get_or_insert_text("content")
                .get_string(&peer.transact()),
            "relay survives reconnect"
        );

        drop(store);
        let restarted = DocumentStore::open(&data_directory).unwrap();
        let sync_request =
            YjsMessage::Sync(SyncMessage::SyncStep1(StateVector::default())).encode_v1();
        let YjsMessageDisposition::Reply(replies) = process_yjs_message(
            &restarted,
            &room,
            document_id,
            peer_connection,
            &sync_request,
        )
        .unwrap() else {
            panic!("a reconnect must receive the persisted snapshot");
        };
        let YjsMessage::Sync(SyncMessage::SyncStep2(snapshot)) =
            YjsMessage::decode_v1(&replies[0]).unwrap()
        else {
            panic!("the reconnect response must contain a Yjs snapshot");
        };
        let reconnected = Doc::new();
        reconnected
            .transact_mut()
            .apply_update(Update::decode_v1(&snapshot).unwrap());
        assert_eq!(
            reconnected
                .get_or_insert_text("content")
                .get_string(&reconnected.transact()),
            "relay survives reconnect"
        );

        std::fs::remove_dir_all(data_directory).unwrap();
    }

    #[test]
    fn valid_yjs_updates_are_compacted_and_restored_after_restart() {
        let data_directory =
            std::env::temp_dir().join(format!("collab-yjs-test-{}", Uuid::new_v4()));
        let document_id = Uuid::new_v4();
        let store = DocumentStore::open(&data_directory).unwrap();
        let room = Room::default();
        let connection_id = Uuid::new_v4();
        store
            .insert(StoredDocument::new(
                document_id,
                Some("Realtime".to_owned()),
            ))
            .unwrap();
        let source = Doc::with_client_id(1);
        let text = source.get_or_insert_text("content");
        let update = {
            let mut transaction = source.transact_mut();
            text.push(&mut transaction, "survives reconnect");
            transaction.encode_update_v1()
        };
        let payload = YjsMessage::Sync(SyncMessage::Update(update)).encode_v1();

        assert!(matches!(
            process_yjs_message(&store, &room, document_id, connection_id, &payload),
            Ok(YjsMessageDisposition::Broadcast)
        ));
        assert!(
            process_yjs_message(&store, &room, document_id, connection_id, &[0, 2, 1, 0]).is_err()
        );

        let offline_client = Doc::with_client_id(2);
        let offline_text = offline_client.get_or_insert_text("content");
        let offline_update = {
            let mut transaction = offline_client.transact_mut();
            offline_text.push(&mut transaction, " offline contribution");
            transaction.encode_update_v1()
        };
        let sync_step_2 = YjsMessage::Sync(SyncMessage::SyncStep2(offline_update)).encode_v1();
        assert!(matches!(
            process_yjs_message(&store, &room, document_id, connection_id, &sync_step_2),
            Ok(YjsMessageDisposition::Broadcast)
        ));

        let restarted = DocumentStore::open(&data_directory).unwrap();
        let sync_request =
            YjsMessage::Sync(SyncMessage::SyncStep1(StateVector::default())).encode_v1();
        let YjsMessageDisposition::Reply(replies) =
            process_yjs_message(&restarted, &room, document_id, connection_id, &sync_request)
                .unwrap()
        else {
            panic!("a sync step 1 must receive server sync replies");
        };
        assert_eq!(replies.len(), 2);
        let YjsMessage::Sync(SyncMessage::SyncStep2(update)) =
            YjsMessage::decode_v1(&replies[0]).unwrap()
        else {
            panic!("reply must contain a valid Yjs sync step 2");
        };
        let replica = Doc::new();
        replica
            .transact_mut()
            .apply_update(Update::decode_v1(&update).unwrap());
        let content = replica
            .get_or_insert_text("content")
            .get_string(&replica.transact());
        assert!(content.contains("survives reconnect"));
        assert!(content.contains("offline contribution"));
        assert!(matches!(
            YjsMessage::decode_v1(&replies[1]),
            Ok(YjsMessage::Sync(SyncMessage::SyncStep1(_)))
        ));
        let restored = Doc::new();
        restored
            .transact_mut()
            .apply_update(Update::decode_v1(&update).unwrap());
        let content = restored
            .get_or_insert_text("content")
            .get_string(&restored.transact());
        assert!(content.contains("survives reconnect"));
        assert!(content.contains("offline contribution"));

        std::fs::remove_dir_all(data_directory).unwrap();
    }

    #[test]
    fn pending_yjs_updates_survive_restart_until_their_predecessor_arrives() {
        let data_directory =
            std::env::temp_dir().join(format!("collab-yjs-pending-test-{}", Uuid::new_v4()));
        let document_id = Uuid::new_v4();
        let store = DocumentStore::open(&data_directory).unwrap();
        let room = Room::default();
        let connection_id = Uuid::new_v4();
        store
            .insert(StoredDocument::new(
                document_id,
                Some("Ordered updates".to_owned()),
            ))
            .unwrap();

        let source = Doc::with_client_id(42);
        let text = source.get_or_insert_text("content");
        let predecessor = {
            let mut transaction = source.transact_mut();
            text.push(&mut transaction, "first");
            transaction.encode_update_v1()
        };
        let dependent = {
            let mut transaction = source.transact_mut();
            text.push(&mut transaction, " second");
            transaction.encode_update_v1()
        };

        let dependent = YjsMessage::Sync(SyncMessage::Update(dependent)).encode_v1();
        assert!(matches!(
            process_yjs_message(&store, &room, document_id, connection_id, &dependent),
            Ok(YjsMessageDisposition::Broadcast)
        ));
        assert!(
            !DocumentStore::open(&data_directory)
                .unwrap()
                .pending_updates(document_id)
                .unwrap()
                .is_empty()
        );

        let restarted = DocumentStore::open(&data_directory).unwrap();
        let predecessor = YjsMessage::Sync(SyncMessage::Update(predecessor)).encode_v1();
        assert!(matches!(
            process_yjs_message(&restarted, &room, document_id, connection_id, &predecessor),
            Ok(YjsMessageDisposition::Broadcast)
        ));
        assert!(restarted.pending_updates(document_id).unwrap().is_empty());

        let restored = document_from_snapshot(&restarted.snapshot(document_id).unwrap()).unwrap();
        assert_eq!(
            restored
                .get_or_insert_text("content")
                .get_string(&restored.transact()),
            "first second"
        );
        std::fs::remove_dir_all(data_directory).unwrap();
    }

    #[test]
    fn pending_yjs_deletes_survive_restart_until_their_predecessor_arrives() {
        let data_directory =
            std::env::temp_dir().join(format!("collab-yjs-pending-delete-test-{}", Uuid::new_v4()));
        let document_id = Uuid::new_v4();
        let store = DocumentStore::open(&data_directory).unwrap();
        let room = Room::default();
        let connection_id = Uuid::new_v4();
        store
            .insert(StoredDocument::new(
                document_id,
                Some("Ordered deletes".to_owned()),
            ))
            .unwrap();

        let source = Doc::with_client_id(43);
        let text = source.get_or_insert_text("content");
        let predecessor = {
            let mut transaction = source.transact_mut();
            text.push(&mut transaction, "delete me");
            transaction.encode_update_v1()
        };
        let delete = {
            let mut transaction = source.transact_mut();
            text.remove_range(&mut transaction, 0, 9);
            transaction.encode_update_v1()
        };

        let delete = YjsMessage::Sync(SyncMessage::Update(delete)).encode_v1();
        assert!(matches!(
            process_yjs_message(&store, &room, document_id, connection_id, &delete),
            Ok(YjsMessageDisposition::Broadcast)
        ));
        assert!(
            !DocumentStore::open(&data_directory)
                .unwrap()
                .pending_delete_updates(document_id)
                .unwrap()
                .is_empty()
        );

        let restarted = DocumentStore::open(&data_directory).unwrap();
        let predecessor = YjsMessage::Sync(SyncMessage::Update(predecessor)).encode_v1();
        assert!(matches!(
            process_yjs_message(&restarted, &room, document_id, connection_id, &predecessor),
            Ok(YjsMessageDisposition::Broadcast)
        ));
        assert!(
            restarted
                .pending_delete_updates(document_id)
                .unwrap()
                .is_empty()
        );

        let restored = document_from_snapshot(&restarted.snapshot(document_id).unwrap()).unwrap();
        assert_eq!(
            restored
                .get_or_insert_text("content")
                .get_string(&restored.transact()),
            ""
        );
        std::fs::remove_dir_all(data_directory).unwrap();
    }

    #[test]
    fn duplicate_yjs_updates_do_not_refresh_document_metadata_or_broadcast() {
        let document_id = Uuid::new_v4();
        let store = DocumentStore::in_memory();
        let room = Room::default();
        let connection_id = Uuid::new_v4();
        store
            .insert(StoredDocument::new(
                document_id,
                Some("Duplicate-safe".to_owned()),
            ))
            .unwrap();

        let source = Doc::with_client_id(7);
        let text = source.get_or_insert_text("content");
        let update = {
            let mut transaction = source.transact_mut();
            text.push(&mut transaction, "only once");
            transaction.encode_update_v1()
        };
        let payload = YjsMessage::Sync(SyncMessage::Update(update)).encode_v1();
        assert!(matches!(
            process_yjs_message(&store, &room, document_id, connection_id, &payload),
            Ok(YjsMessageDisposition::Broadcast)
        ));

        let document_after_first_update = store.documents().unwrap()[&document_id].clone();
        let snapshot_after_first_update = store.snapshot(document_id).unwrap();
        assert!(matches!(
            process_yjs_message(&store, &room, document_id, connection_id, &payload),
            Ok(YjsMessageDisposition::Ignore)
        ));
        assert_eq!(
            store.documents().unwrap()[&document_id].updated_at,
            document_after_first_update.updated_at
        );
        assert_eq!(
            store.snapshot(document_id).unwrap(),
            snapshot_after_first_update
        );
    }

    #[test]
    fn pending_yjs_journal_is_canonical_and_deduplicated() {
        let document_id = Uuid::new_v4();
        let store = DocumentStore::in_memory();
        let room = Room::default();
        let connection_id = Uuid::new_v4();
        store
            .insert(StoredDocument::new(
                document_id,
                Some("Ordered updates".to_owned()),
            ))
            .unwrap();

        let ordered_source = Doc::with_client_id(42);
        let ordered_text = ordered_source.get_or_insert_text("content");
        let predecessor = {
            let mut transaction = ordered_source.transact_mut();
            ordered_text.push(&mut transaction, "first");
            transaction.encode_update_v1()
        };
        let dependent = {
            let mut transaction = ordered_source.transact_mut();
            ordered_text.push(&mut transaction, " second");
            transaction.encode_update_v1()
        };
        let dependent = YjsMessage::Sync(SyncMessage::Update(dependent)).encode_v1();
        assert!(matches!(
            process_yjs_message(&store, &room, document_id, connection_id, &dependent),
            Ok(YjsMessageDisposition::Broadcast)
        ));
        let pending_after_dependent = store.pending_updates(document_id).unwrap();
        assert_eq!(pending_after_dependent.len(), 1);

        assert!(matches!(
            process_yjs_message(&store, &room, document_id, connection_id, &dependent),
            Ok(YjsMessageDisposition::Ignore)
        ));
        assert_eq!(
            store.pending_updates(document_id).unwrap(),
            pending_after_dependent
        );

        let independent_source = Doc::with_client_id(99);
        let independent_text = independent_source.get_or_insert_text("content");
        let independent = {
            let mut transaction = independent_source.transact_mut();
            independent_text.push(&mut transaction, "independent ");
            transaction.encode_update_v1()
        };
        let independent = YjsMessage::Sync(SyncMessage::Update(independent)).encode_v1();
        assert!(matches!(
            process_yjs_message(&store, &room, document_id, connection_id, &independent),
            Ok(YjsMessageDisposition::Broadcast)
        ));
        assert_eq!(
            store.pending_updates(document_id).unwrap(),
            pending_after_dependent
        );
        assert!(matches!(
            process_yjs_message(&store, &room, document_id, connection_id, &independent),
            Ok(YjsMessageDisposition::Ignore)
        ));
        assert_eq!(
            store.pending_updates(document_id).unwrap(),
            pending_after_dependent
        );

        let predecessor = YjsMessage::Sync(SyncMessage::Update(predecessor)).encode_v1();
        assert!(matches!(
            process_yjs_message(&store, &room, document_id, connection_id, &predecessor),
            Ok(YjsMessageDisposition::Broadcast)
        ));
        assert!(store.pending_updates(document_id).unwrap().is_empty());
        let restored = document_from_snapshot(&store.snapshot(document_id).unwrap()).unwrap();
        assert_eq!(
            restored
                .get_or_insert_text("content")
                .get_string(&restored.transact()),
            "first secondindependent "
        );
    }

    #[test]
    fn awareness_queries_return_current_state_and_disconnect_removes_it() {
        let room = Room::default();
        let connection_id = Uuid::new_v4();
        let mut clients = HashMap::new();
        clients.insert(
            7,
            AwarenessUpdateEntry {
                clock: 3,
                json: valid_awareness_json("Ada"),
            },
        );
        room.apply_awareness(connection_id, AwarenessUpdate { clients })
            .unwrap();

        let reply = room.awareness_update().unwrap().unwrap();
        let YjsMessage::Awareness(update) = YjsMessage::decode_v1(&reply).unwrap() else {
            panic!("awareness query must return awareness state");
        };
        assert_eq!(
            update.clients.get(&7).unwrap().json,
            valid_awareness_json("Ada")
        );

        let removal = room.unregister(connection_id).unwrap();
        let YjsMessage::Awareness(update) = YjsMessage::decode_v1(&removal).unwrap() else {
            panic!("disconnect must broadcast an awareness removal");
        };
        assert_eq!(update.clients.get(&7).unwrap().clock, 4);
        assert_eq!(update.clients.get(&7).unwrap().json, "null");
        assert!(room.awareness_update().unwrap().is_none());
    }

    #[test]
    fn awareness_updates_ignore_equal_clock_state_replacements() {
        let room = Room::default();
        let connection_id = Uuid::new_v4();
        let mut initial_clients = HashMap::new();
        initial_clients.insert(
            7,
            AwarenessUpdateEntry {
                clock: 3,
                json: valid_awareness_json("Ada"),
            },
        );
        room.apply_awareness(
            connection_id,
            AwarenessUpdate {
                clients: initial_clients,
            },
        )
        .unwrap();

        let mut equal_clock_clients = HashMap::new();
        equal_clock_clients.insert(
            7,
            AwarenessUpdateEntry {
                clock: 3,
                json: valid_awareness_json("Grace"),
            },
        );
        room.apply_awareness(
            connection_id,
            AwarenessUpdate {
                clients: equal_clock_clients,
            },
        )
        .unwrap();

        let reply = room.awareness_update().unwrap().unwrap();
        let YjsMessage::Awareness(update) = YjsMessage::decode_v1(&reply).unwrap() else {
            panic!("awareness query must return awareness state");
        };
        assert_eq!(update.clients.get(&7).unwrap().clock, 3);
        assert_eq!(
            update.clients.get(&7).unwrap().json,
            valid_awareness_json("Ada")
        );

        let mut removal_clients = HashMap::new();
        removal_clients.insert(
            7,
            AwarenessUpdateEntry {
                clock: 3,
                json: "null".to_owned(),
            },
        );
        room.apply_awareness(
            connection_id,
            AwarenessUpdate {
                clients: removal_clients,
            },
        )
        .unwrap();
        assert!(room.awareness_update().unwrap().is_none());
    }

    #[test]
    fn awareness_updates_require_a_valid_state_and_connection_ownership() {
        let room = Room::default();
        let owner = Uuid::new_v4();
        let attacker = Uuid::new_v4();
        let mut valid_clients = HashMap::new();
        valid_clients.insert(
            7,
            AwarenessUpdateEntry {
                clock: 1,
                json: valid_awareness_json("Ada"),
            },
        );
        room.apply_awareness(
            owner,
            AwarenessUpdate {
                clients: valid_clients,
            },
        )
        .unwrap();

        let mut malformed_clients = HashMap::new();
        malformed_clients.insert(
            8,
            AwarenessUpdateEntry {
                clock: 1,
                json: valid_awareness_json("Mallory"),
            },
        );
        malformed_clients.insert(
            9,
            AwarenessUpdateEntry {
                clock: 1,
                json: r#"{"user":"unvalidated"}"#.to_owned(),
            },
        );
        assert!(
            room.apply_awareness(
                attacker,
                AwarenessUpdate {
                    clients: malformed_clients
                }
            )
            .is_err()
        );

        let mut multiple_client_ids = HashMap::new();
        multiple_client_ids.insert(
            8,
            AwarenessUpdateEntry {
                clock: 1,
                json: valid_awareness_json("Mallory"),
            },
        );
        multiple_client_ids.insert(
            9,
            AwarenessUpdateEntry {
                clock: 1,
                json: valid_awareness_json("Eve"),
            },
        );
        assert!(
            room.apply_awareness(
                attacker,
                AwarenessUpdate {
                    clients: multiple_client_ids
                }
            )
            .is_err()
        );

        let mut spoofed_removal = HashMap::new();
        spoofed_removal.insert(
            7,
            AwarenessUpdateEntry {
                clock: 2,
                json: "null".to_owned(),
            },
        );
        assert!(
            room.apply_awareness(
                attacker,
                AwarenessUpdate {
                    clients: spoofed_removal
                }
            )
            .is_err()
        );
        assert!(room.awareness_update().unwrap().is_some());
        let YjsMessage::Awareness(update) =
            YjsMessage::decode_v1(&room.awareness_update().unwrap().unwrap()).unwrap()
        else {
            panic!("room awareness must remain a valid awareness message");
        };
        assert_eq!(update.clients.len(), 1);
        assert!(update.clients.contains_key(&7));
    }

    #[test]
    fn hostile_state_vector_and_awareness_counts_are_rejected_before_yjs_decoding() {
        let mut oversized_state_vector = vec![0, 0];
        append_varint(&mut oversized_state_vector, 5);
        append_varint(&mut oversized_state_vector, u64::from(u32::MAX));
        assert!(validate_yjs_message_structure(&oversized_state_vector).is_err());

        let mut oversized_awareness = vec![1];
        append_varint(&mut oversized_awareness, 10);
        append_varint(&mut oversized_awareness, u64::MAX);
        assert!(validate_yjs_message_structure(&oversized_awareness).is_err());

        let mut oversized_update = vec![0, 2, 5];
        append_varint(&mut oversized_update, u64::from(u32::MAX));
        assert!(validate_yjs_message_structure(&oversized_update).is_err());

        let mut nested_any = vec![1, 1, 1, 0, 8, 1, 4];
        nested_any.extend_from_slice(b"root");
        nested_any.extend_from_slice(&[1, 117]);
        append_varint(&mut nested_any, u64::from(u32::MAX));
        let mut message = vec![0, 2];
        append_varint(&mut message, nested_any.len() as u64);
        message.extend_from_slice(&nested_any);
        assert!(validate_yjs_message_structure(&message).is_err());
    }

    #[test]
    fn normal_yjs_state_vectors_and_awareness_pass_structural_validation() {
        let state_vector =
            YjsMessage::Sync(SyncMessage::SyncStep1(StateVector::default())).encode_v1();
        assert!(validate_yjs_message_structure(&state_vector).is_ok());

        let mut clients = HashMap::new();
        clients.insert(
            7,
            AwarenessUpdateEntry {
                clock: 1,
                json: valid_awareness_json("Ada"),
            },
        );
        let awareness = YjsMessage::Awareness(AwarenessUpdate { clients }).encode_v1();
        assert!(validate_yjs_message_structure(&awareness).is_ok());

        let document = Doc::with_client_id(7);
        let text = document.get_or_insert_text("content");
        let update = {
            let mut transaction = document.transact_mut();
            text.push(&mut transaction, "safe update");
            transaction.encode_update_v1()
        };
        let update = YjsMessage::Sync(SyncMessage::Update(update)).encode_v1();
        assert!(validate_yjs_message_structure(&update).is_ok());

        let state_vector = document.transact().state_vector();
        text.remove_range(&mut document.transact_mut(), 0, 4);
        let delete = document.transact().encode_diff_v1(&state_vector);
        let delete = YjsMessage::Sync(SyncMessage::Update(delete)).encode_v1();
        assert!(validate_yjs_message_structure(&delete).is_ok());
    }

    #[test]
    fn rich_text_format_and_link_updates_pass_structural_validation() {
        let document = Doc::with_client_id(7);
        let text = document.get_or_insert_text("content");
        let update = {
            let mut transaction = document.transact_mut();
            text.insert(&mut transaction, 0, "formatted link");
            text.format(
                &mut transaction,
                0,
                9,
                Attrs::from([("bold".into(), Any::Bool(true))]),
            );
            text.format(
                &mut transaction,
                10,
                4,
                Attrs::from([("link".into(), Any::from("https://example.test/document"))]),
            );
            text.insert_embed(
                &mut transaction,
                14,
                Any::from_json(r#"{"kind":"mention","id":7}"#).unwrap(),
            );
            transaction.encode_update_v1()
        };
        let update = YjsMessage::Sync(SyncMessage::Update(update)).encode_v1();

        assert!(validate_yjs_message_structure(&update).is_ok());
        assert!(YjsMessage::decode_v1(&update).is_ok());
    }

    #[test]
    fn preflight_rejects_invalid_utf8_and_clock_overflow_before_yjs_decoding() {
        let mut invalid_awareness = vec![1];
        let awareness_payload = [1, 1, 1, 1, 0xff];
        append_varint(&mut invalid_awareness, awareness_payload.len() as u64);
        invalid_awareness.extend_from_slice(&awareness_payload);
        assert!(validate_yjs_message_structure(&invalid_awareness).is_err());

        let mut invalid_format_update = vec![1, 1, 1, 0, 6, 1, 7];
        invalid_format_update.extend_from_slice(b"content");
        invalid_format_update.extend_from_slice(&[4]);
        invalid_format_update.extend_from_slice(b"bold");
        invalid_format_update.extend_from_slice(&[1, 0xff, 0]);
        let mut invalid_format = vec![0, 2];
        append_varint(&mut invalid_format, invalid_format_update.len() as u64);
        invalid_format.extend_from_slice(&invalid_format_update);
        assert!(validate_yjs_message_structure(&invalid_format).is_err());

        let mut overflowing_block_update = vec![1, 1, 1];
        append_varint(&mut overflowing_block_update, u64::from(u32::MAX));
        overflowing_block_update.extend_from_slice(&[10, 1, 0]);
        let mut overflowing_block = vec![0, 2];
        append_varint(
            &mut overflowing_block,
            overflowing_block_update.len() as u64,
        );
        overflowing_block.extend_from_slice(&overflowing_block_update);
        assert!(validate_yjs_message_structure(&overflowing_block).is_err());

        let mut overflowing_delete_update = vec![0, 1, 1, 1];
        append_varint(&mut overflowing_delete_update, u64::from(u32::MAX));
        overflowing_delete_update.push(1);
        let mut overflowing_delete = vec![0, 2];
        append_varint(
            &mut overflowing_delete,
            overflowing_delete_update.len() as u64,
        );
        overflowing_delete.extend_from_slice(&overflowing_delete_update);
        assert!(validate_yjs_message_structure(&overflowing_delete).is_err());
    }

    #[tokio::test]
    async fn a_full_outbound_queue_keeps_the_client_registered() {
        let room = Room::default();
        let connection_id = Uuid::new_v4();
        let (sender, mut receiver) = mpsc::channel(1);
        room.register(connection_id, sender).unwrap();

        room.broadcast(Uuid::new_v4(), vec![1]);
        room.broadcast(Uuid::new_v4(), vec![2]);
        assert_eq!(receiver.recv().await, Some(vec![1]));

        room.broadcast(Uuid::new_v4(), vec![3]);
        assert_eq!(receiver.recv().await, Some(vec![3]));
    }

    #[test]
    fn rooms_reject_awareness_beyond_the_retained_client_limit() {
        let room = Room::default();
        for client_id in 0..MAX_AWARENESS_CLIENTS as u64 {
            let mut clients = HashMap::new();
            clients.insert(
                client_id,
                AwarenessUpdateEntry {
                    clock: 1,
                    json: valid_awareness_json(&client_id.to_string()),
                },
            );
            room.apply_awareness(Uuid::new_v4(), AwarenessUpdate { clients })
                .unwrap();
        }

        let mut clients = HashMap::new();
        clients.insert(
            MAX_AWARENESS_CLIENTS as u64,
            AwarenessUpdateEntry {
                clock: 1,
                json: valid_awareness_json("overflow"),
            },
        );
        assert!(
            room.apply_awareness(Uuid::new_v4(), AwarenessUpdate { clients })
                .is_err()
        );
    }

    fn append_varint(bytes: &mut Vec<u8>, mut value: u64) {
        while value >= 0x80 {
            bytes.push((value as u8 & 0x7f) | 0x80);
            value >>= 7;
        }
        bytes.push(value as u8);
    }

    fn valid_awareness_json(name: &str) -> String {
        format!(
            r##"{{"client":{{"id":"client-{name}","kind":"editor"}},"user":{{"id":"user-{name}","name":"{name}","color":"#0f8b8d"}}}}"##
        )
    }

    #[cfg(unix)]
    #[test]
    fn atomic_persistence_does_not_follow_the_legacy_temporary_path() {
        use std::os::unix::fs::symlink;

        let data_directory =
            std::env::temp_dir().join(format!("collab-persistence-test-{}", Uuid::new_v4()));
        let store = DocumentStore::open(&data_directory).unwrap();
        let protected = data_directory.join("protected-state");
        std::fs::write(&protected, "must remain intact").unwrap();
        symlink(
            &protected,
            data_directory.join("collaboration-state.json.tmp"),
        )
        .unwrap();

        store
            .insert(StoredDocument::new(
                Uuid::new_v4(),
                Some("Private".to_owned()),
            ))
            .unwrap();

        assert_eq!(
            std::fs::read_to_string(protected).unwrap(),
            "must remain intact"
        );
        assert_eq!(
            std::fs::metadata(data_directory.join("collaboration-state.json"))
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o600
        );
        std::fs::remove_dir_all(data_directory).unwrap();
    }

    #[cfg(unix)]
    #[test]
    fn opening_an_existing_data_directory_preserves_its_permissions() {
        use std::os::unix::fs::PermissionsExt;

        let data_directory =
            std::env::temp_dir().join(format!("collab-permissions-test-{}", Uuid::new_v4()));
        std::fs::create_dir(&data_directory).unwrap();
        std::fs::set_permissions(&data_directory, std::fs::Permissions::from_mode(0o755)).unwrap();

        DocumentStore::open(&data_directory).unwrap();

        assert_eq!(
            std::fs::metadata(&data_directory)
                .unwrap()
                .permissions()
                .mode()
                & 0o777,
            0o755
        );
        std::fs::remove_dir_all(data_directory).unwrap();
    }
}
