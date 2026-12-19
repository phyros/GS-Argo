use crate::browse::{
    local_delete, local_mkdir, local_rename, list_local_dir, list_local_roots, BrowseManager,
};
use crate::clipboard::ClipboardManager;
use crate::db::{StateStore, StoredPeer};
use crate::error::ArgoError;
use crate::identity::{format_device_id, DeviceIdentity};
use crate::pairing::PairingManager;
use crate::transfer::ReceiveManager;
use crate::types::{
    BrowseDeleteRequest, BrowseDownloadManifestRequest, BrowseMkdirRequest, BrowseRenameRequest,
    BrowseUploadOfferRequest, ClipboardPushRequest, DeviceOs, InfoResponse, PairConfirmRequest,
    PairExchangeRequest, PairStartRequest, TransferManifest,
};
use axum::body::Body;
use axum::extract::{ConnectInfo, Extension, Path, Query, State};
use axum::http::{Request, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{delete, get, post, put};
use axum::{Json, Router};
use tokio::io::{AsyncSeekExt, SeekFrom};
use tokio_util::io::ReaderStream;
use hyper::body::Incoming;
use hyper_util::rt::{TokioExecutor, TokioIo};
use hyper_util::server::conn::auto::Builder as ServerBuilder;
use serde::Deserialize;
use std::net::{IpAddr, SocketAddr};
use std::sync::Arc;
use tokio::net::TcpListener;
use tokio_rustls::TlsAcceptor;
use tokio_util::sync::CancellationToken;
use tower::Service;

#[derive(Clone)]
pub struct ServerState {
    pub identity: DeviceIdentity,
    pub db: StateStore,
    pub pairing: PairingManager,
    pub receive: ReceiveManager,
    pub browse: BrowseManager,
    pub clipboard: ClipboardManager,
    pub listen_port: u16,
}

#[derive(Clone)]
struct ClientCertDer(Option<Vec<u8>>);

#[derive(Clone)]
struct AuthenticatedPeer(StoredPeer);

pub async fn start_https_server(
    bind_addr: SocketAddr,
    allow_non_lan: bool,
    tls_config: Arc<rustls::ServerConfig>,
    mut state: ServerState,
    cancel: CancellationToken,
) -> std::io::Result<u16> {
    let listener = TcpListener::bind(bind_addr).await?;
    let actual_port = listener.local_addr()?.port();
    state.listen_port = actual_port;

    let acceptor = TlsAcceptor::from(tls_config);
    let app = build_router(state);

    tokio::spawn(async move {
        loop {
            tokio::select! {
                _ = cancel.cancelled() => break,
                accepted = listener.accept() => {
                    let (tcp, remote_addr) = match accepted {
                        Ok(pair) => pair,
                        Err(e) => {
                            tracing::warn!("TCP accept error: {e}");
                            continue;
                        }
                    };
                    if !allow_non_lan && !is_lan_or_loopback(remote_addr.ip()) {
                        tracing::warn!("Rejected non-LAN connection from {}", remote_addr);
                        continue;
                    }

                    let acceptor = acceptor.clone();
                    let app = app.clone();
                    tokio::spawn(async move {
                        let tls_stream = match acceptor.accept(tcp).await {
                            Ok(s) => s,
                            Err(e) => {
                                tracing::debug!("TLS handshake failed from {remote_addr}: {e}");
                                return;
                            }
                        };

                        let (_, server_conn) = tls_stream.get_ref();
                        let client_cert = server_conn
                            .peer_certificates()
                            .and_then(|certs| certs.first())
                            .map(|c| c.as_ref().to_vec());

                        let io = TokioIo::new(tls_stream);
                        let svc = hyper::service::service_fn(move |mut req: Request<Incoming>| {
                            req.extensions_mut().insert(ConnectInfo(remote_addr));
                            req.extensions_mut().insert(ClientCertDer(client_cert.clone()));
                            let mut router = app.clone();
                            async move { router.call(req).await }
                        });

                        let builder = ServerBuilder::new(TokioExecutor::new());
                        if let Err(e) = builder.serve_connection(io, svc).await {
                            tracing::debug!("HTTP connection error from {remote_addr}: {e}");
                        }
                    });
                }
            }
        }
    });

    Ok(actual_port)
}

fn build_router(state: ServerState) -> Router {
    let public_routes = Router::new()
        .route("/v1/info", get(get_info))
        .route("/v1/pair/start", post(pair_start))
        .route("/v1/pair/exchange", post(pair_exchange))
        .route("/v1/pair/confirm", post(pair_confirm));

    let protected_routes = Router::new()
        .route("/v1/transfers", post(offer_transfer))
        .route("/v1/transfers/:id", get(get_transfer_status))
        .route("/v1/transfers/:id", delete(cancel_transfer))
        .route("/v1/transfers/:id/files/:file_id", put(upload_file))
        .route("/v1/transfers/:id/complete", post(complete_transfer))
        .route("/v1/browse/sessions", post(open_browse_session))
        .route("/v1/browse/sessions/:id", get(get_browse_session_status))
        .route("/v1/browse/sessions/:id", delete(close_browse_session))
        .route("/v1/browse/sessions/:id/roots", get(browse_roots))
        .route("/v1/browse/sessions/:id/list", get(browse_list))
        .route("/v1/browse/sessions/:id/mkdir", post(browse_mkdir))
        .route("/v1/browse/sessions/:id/rename", post(browse_rename))
        .route("/v1/browse/sessions/:id/delete", post(browse_delete))
        .route("/v1/browse/sessions/:id/upload", post(browse_upload_offer))
        .route(
            "/v1/browse/sessions/:id/download/manifest",
            post(browse_download_manifest),
        )
        .route(
            "/v1/browse/sessions/:id/download/:download_id/files/:file_id",
            get(browse_download_file),
        )
        .route(
            "/v1/browse/sessions/:id/download/:download_id",
            delete(browse_download_cleanup),
        )
        .route("/v1/clipboard", post(push_clipboard))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            mtls_auth_middleware,
        ));

    public_routes.merge(protected_routes).with_state(state)
}

async fn mtls_auth_middleware(
    State(state): State<ServerState>,
    mut req: Request<Body>,
    next: Next,
) -> std::result::Result<Response, StatusCode> {
    let cert_der = req
        .extensions()
        .get::<ClientCertDer>()
        .and_then(|c| c.0.as_ref())
        .ok_or(StatusCode::UNAUTHORIZED)?;

    let peer = state
        .db
        .get_peer_by_cert_der(cert_der)
        .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)?
        .ok_or(StatusCode::UNAUTHORIZED)?;

    if peer.revoked {
        return Err(StatusCode::UNAUTHORIZED);
    }

    req.extensions_mut().insert(AuthenticatedPeer(peer));
    Ok(next.run(req).await)
}

async fn get_info(State(state): State<ServerState>) -> impl IntoResponse {
    let name = state
        .db
        .get_settings()
        .map(|s| s.device_name)
        .unwrap_or_else(|_| "Argo".into());

    Json(InfoResponse {
        v: 1,
        device_id: state.identity.device_id.clone(),
        display_id: format_device_id(&state.identity.device_id),
        name,
        os: DeviceOs::current(),
        port: state.listen_port,
        cert_fp: state.identity.cert_fp.clone(),
        pubkey_b64: state.identity.pubkey_b64(),
        cert_der_b64: state.identity.cert_der_b64(),
        capabilities: vec![
            "v1".into(),
            "resume".into(),
            "folder".into(),
            "parallel-4".into(),
            "clipboard".into(),
        ],
    })
}

async fn pair_start(
    State(state): State<ServerState>,
    ConnectInfo(remote): ConnectInfo<SocketAddr>,
    Json(req): Json<PairStartRequest>,
) -> std::result::Result<impl IntoResponse, ApiError> {
    let resp = state.pairing.handle_start(remote.ip(), req)?;
    Ok(Json(resp))
}

async fn pair_exchange(
    State(state): State<ServerState>,
    Json(req): Json<PairExchangeRequest>,
) -> std::result::Result<impl IntoResponse, ApiError> {
    let resp = state.pairing.handle_exchange(req)?;
    Ok(Json(resp))
}

async fn pair_confirm(
    State(state): State<ServerState>,
    Json(req): Json<PairConfirmRequest>,
) -> std::result::Result<impl IntoResponse, ApiError> {
    let resp = state.pairing.handle_confirm(req)?;
    Ok(Json(resp))
}

async fn offer_transfer(
    State(state): State<ServerState>,
    Extension(AuthenticatedPeer(peer)): Extension<AuthenticatedPeer>,
    Json(manifest): Json<TransferManifest>,
) -> std::result::Result<impl IntoResponse, ApiError> {
    let resp = state.receive.handle_offer(&peer, manifest).await?;
    Ok(Json(resp))
}

#[derive(Deserialize)]
struct StatusQuery {
    #[serde(default)]
    wait: bool,
}

async fn get_transfer_status(
    State(state): State<ServerState>,
    Extension(AuthenticatedPeer(peer)): Extension<AuthenticatedPeer>,
    Path(id): Path<String>,
    Query(q): Query<StatusQuery>,
) -> std::result::Result<impl IntoResponse, ApiError> {
    let resp = state
        .receive
        .get_status(&id, &peer.device_id, q.wait)
        .await?;
    Ok(Json(resp))
}

#[derive(Deserialize)]
struct UploadQuery {
    #[serde(default)]
    offset: u64,
}

async fn upload_file(
    State(state): State<ServerState>,
    Extension(AuthenticatedPeer(peer)): Extension<AuthenticatedPeer>,
    Path((id, file_id)): Path<(String, u64)>,
    Query(q): Query<UploadQuery>,
    body: Body,
) -> std::result::Result<impl IntoResponse, ApiError> {
    let resp = state
        .receive
        .receive_file_chunk(&id, &peer.device_id, file_id, q.offset, body)
        .await?;
    Ok(Json(resp))
}

async fn complete_transfer(
    State(state): State<ServerState>,
    Extension(AuthenticatedPeer(peer)): Extension<AuthenticatedPeer>,
    Path(id): Path<String>,
) -> std::result::Result<impl IntoResponse, ApiError> {
    let resp = state
        .receive
        .complete_transfer(&id, &peer.device_id)
        .await?;
    Ok(Json(resp))
}

async fn cancel_transfer(
    State(state): State<ServerState>,
    Extension(AuthenticatedPeer(peer)): Extension<AuthenticatedPeer>,
    Path(id): Path<String>,
) -> std::result::Result<impl IntoResponse, ApiError> {
    state
        .receive
        .cancel_transfer(&id, Some(&peer.device_id))
        .await?;
    Ok(StatusCode::OK)
}

// --- Remote File Manager Handlers ---

async fn open_browse_session(
    State(state): State<ServerState>,
    Extension(AuthenticatedPeer(peer)): Extension<AuthenticatedPeer>,
) -> impl IntoResponse {
    Json(state.browse.handle_open_session(&peer))
}

async fn get_browse_session_status(
    State(state): State<ServerState>,
    Extension(AuthenticatedPeer(peer)): Extension<AuthenticatedPeer>,
    Path(id): Path<String>,
    Query(q): Query<StatusQuery>,
) -> std::result::Result<impl IntoResponse, ApiError> {
    let resp = state
        .browse
        .get_session_status(&id, &peer.device_id, q.wait)
        .await?;
    Ok(Json(resp))
}

async fn close_browse_session(
    State(state): State<ServerState>,
    Extension(AuthenticatedPeer(peer)): Extension<AuthenticatedPeer>,
    Path(id): Path<String>,
) -> std::result::Result<impl IntoResponse, ApiError> {
    state.browse.close_session(&id, Some(&peer.device_id))?;
    Ok(StatusCode::OK)
}

async fn browse_roots(
    State(state): State<ServerState>,
    Extension(AuthenticatedPeer(peer)): Extension<AuthenticatedPeer>,
    Path(id): Path<String>,
) -> std::result::Result<impl IntoResponse, ApiError> {
    state.browse.require_active_session(&id, &peer.device_id)?;
    Ok(Json(list_local_roots()))
}

#[derive(Deserialize)]
struct BrowseListQuery {
    #[serde(default)]
    path: String,
}

async fn browse_list(
    State(state): State<ServerState>,
    Extension(AuthenticatedPeer(peer)): Extension<AuthenticatedPeer>,
    Path(id): Path<String>,
    Query(q): Query<BrowseListQuery>,
) -> std::result::Result<impl IntoResponse, ApiError> {
    state.browse.require_active_session(&id, &peer.device_id)?;
    let list = tokio::task::spawn_blocking(move || list_local_dir(&q.path))
        .await
        .map_err(|e| ArgoError::Protocol(format!("list failed: {e}")))??;
    Ok(Json(list))
}

async fn browse_mkdir(
    State(state): State<ServerState>,
    Extension(AuthenticatedPeer(peer)): Extension<AuthenticatedPeer>,
    Path(id): Path<String>,
    Json(req): Json<BrowseMkdirRequest>,
) -> std::result::Result<impl IntoResponse, ApiError> {
    state.browse.require_active_session(&id, &peer.device_id)?;
    let entry =
        tokio::task::spawn_blocking(move || local_mkdir(&req.parent_path, &req.name))
            .await
            .map_err(|e| ArgoError::Protocol(format!("mkdir failed: {e}")))??;
    Ok(Json(entry))
}

async fn browse_rename(
    State(state): State<ServerState>,
    Extension(AuthenticatedPeer(peer)): Extension<AuthenticatedPeer>,
    Path(id): Path<String>,
    Json(req): Json<BrowseRenameRequest>,
) -> std::result::Result<impl IntoResponse, ApiError> {
    state.browse.require_active_session(&id, &peer.device_id)?;
    let entry = tokio::task::spawn_blocking(move || local_rename(&req.path, &req.new_name))
        .await
        .map_err(|e| ArgoError::Protocol(format!("rename failed: {e}")))??;
    Ok(Json(entry))
}

async fn browse_delete(
    State(state): State<ServerState>,
    Extension(AuthenticatedPeer(peer)): Extension<AuthenticatedPeer>,
    Path(id): Path<String>,
    Json(req): Json<BrowseDeleteRequest>,
) -> std::result::Result<impl IntoResponse, ApiError> {
    state.browse.require_active_session(&id, &peer.device_id)?;
    tokio::task::spawn_blocking(move || local_delete(&req.paths))
        .await
        .map_err(|e| ArgoError::Protocol(format!("delete failed: {e}")))??;
    Ok(StatusCode::OK)
}

async fn browse_upload_offer(
    State(state): State<ServerState>,
    Extension(AuthenticatedPeer(peer)): Extension<AuthenticatedPeer>,
    Path(id): Path<String>,
    Json(req): Json<BrowseUploadOfferRequest>,
) -> std::result::Result<impl IntoResponse, ApiError> {
    state.browse.require_active_session(&id, &peer.device_id)?;
    let dest = std::path::PathBuf::from(req.dest_dir);
    let resp = state
        .receive
        .handle_browse_upload_offer(&peer, dest, req.manifest)
        .await?;
    Ok(Json(resp))
}

async fn browse_download_manifest(
    State(state): State<ServerState>,
    Extension(AuthenticatedPeer(peer)): Extension<AuthenticatedPeer>,
    Path(id): Path<String>,
    Json(req): Json<BrowseDownloadManifestRequest>,
) -> std::result::Result<impl IntoResponse, ApiError> {
    let resp = state
        .browse
        .prepare_download_manifest(&id, &peer.device_id, &req.paths)
        .await?;
    Ok(Json(resp))
}

async fn browse_download_file(
    State(state): State<ServerState>,
    Extension(AuthenticatedPeer(peer)): Extension<AuthenticatedPeer>,
    Path((id, download_id, file_id)): Path<(String, String, u64)>,
    Query(q): Query<UploadQuery>,
) -> std::result::Result<Response, ApiError> {
    let abs_path = state
        .browse
        .resolve_download_file(&id, &peer.device_id, &download_id, file_id)?;
    let mut file = tokio::fs::File::open(&abs_path)
        .await
        .map_err(ArgoError::Io)?;
    if q.offset > 0 {
        file.seek(SeekFrom::Start(q.offset))
            .await
            .map_err(ArgoError::Io)?;
    }
    let stream = ReaderStream::with_capacity(file, 256 * 1024);
    let body = Body::from_stream(stream);
    Ok((StatusCode::OK, body).into_response())
}

async fn browse_download_cleanup(
    State(state): State<ServerState>,
    Extension(AuthenticatedPeer(peer)): Extension<AuthenticatedPeer>,
    Path((id, download_id)): Path<(String, String)>,
) -> impl IntoResponse {
    state
        .browse
        .cleanup_download(&id, &peer.device_id, &download_id);
    StatusCode::OK
}

async fn push_clipboard(
    State(state): State<ServerState>,
    Extension(AuthenticatedPeer(peer)): Extension<AuthenticatedPeer>,
    Json(req): Json<ClipboardPushRequest>,
) -> std::result::Result<impl IntoResponse, ApiError> {
    let resp = state.clipboard.handle_incoming(&peer, req)?;
    Ok(Json(resp))
}

fn is_lan_or_loopback(ip: IpAddr) -> bool {
    match ip {
        IpAddr::V4(v4) => v4.is_loopback() || v4.is_private() || v4.is_link_local(),
        IpAddr::V6(v6) => v6.is_loopback() || v6.is_unicast_link_local() || v6.is_unique_local(),
    }
}

struct ApiError(ArgoError);

impl From<ArgoError> for ApiError {
    fn from(value: ArgoError) -> Self {
        Self(value)
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        match self.0 {
            ArgoError::InvalidPin { attempts_remaining } => (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({
                    "error": "invalid_pin",
                    "attemptsRemaining": attempts_remaining
                })),
            )
                .into_response(),
            ArgoError::PinExpired => (
                StatusCode::GONE,
                Json(serde_json::json!({ "error": "pin_expired" })),
            )
                .into_response(),
            ArgoError::RateLimited => (
                StatusCode::TOO_MANY_REQUESTS,
                Json(serde_json::json!({ "error": "rate_limited" })),
            )
                .into_response(),
            ArgoError::PathInvalid(msg) => (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "path_invalid", "message": msg })),
            )
                .into_response(),
            ArgoError::InsufficientSpace { needed, available } => (
                StatusCode::INSUFFICIENT_STORAGE,
                Json(serde_json::json!({
                    "error": "insufficient_space",
                    "needed": needed,
                    "available": available
                })),
            )
                .into_response(),
            ArgoError::ChecksumMismatch(file) => (
                StatusCode::UNPROCESSABLE_ENTITY,
                Json(serde_json::json!({ "error": "checksum_mismatch", "file": file })),
            )
                .into_response(),
            ArgoError::TransferNotFound(id) => (
                StatusCode::NOT_FOUND,
                Json(serde_json::json!({ "error": "not_found", "id": id })),
            )
                .into_response(),
            ArgoError::Cancelled => (
                StatusCode::CONFLICT,
                Json(serde_json::json!({ "error": "cancelled" })),
            )
                .into_response(),
            ArgoError::TransferRejected(msg) => (
                StatusCode::FORBIDDEN,
                Json(serde_json::json!({ "error": "rejected", "message": msg })),
            )
                .into_response(),
            other => (
                StatusCode::BAD_REQUEST,
                Json(serde_json::json!({ "error": "protocol_error", "message": other.to_string() })),
            )
                .into_response(),
        }
    }
}
