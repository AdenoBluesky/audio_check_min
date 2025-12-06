mod audio;

use std::sync::Arc;

use axum::{
    body::Body,
    extract::State,
    http::{header, StatusCode, Uri},
    response::Response,
    routing::{get, post},
    Json, Router,
};
use mime_guess;
use rust_embed::RustEmbed;
use tokio::net::TcpListener;
use tokio::sync::mpsc;

#[derive(Clone)]
struct AppState {
    cmd_tx: mpsc::Sender<AudioCommand>,
}

#[derive(Debug)]
enum AudioCommand {
    StartPlay,
    StopPlay,
}

#[derive(RustEmbed)]
#[folder = "web/"] // プロジェクト内の ./web フォルダを埋め込む
struct Asset;

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let (cmd_tx, cmd_rx) = mpsc::channel::<AudioCommand>(16);

    // ALSA 再生ワーカーを起動
    tokio::spawn(async move {
        if let Err(e) = audio::run_audio_worker(cmd_rx).await {
            eprintln!("audio worker error: {e:?}");
        }
    });

    let state = Arc::new(AppState { cmd_tx });

    let app = Router::new()
        // API エンドポイント
        .route("/api/play/start", post(start_play))
        .route("/api/play/stop", post(stop_play))
        // WebUI (埋め込み静的ファイルを返す)
        // ※ 最後の catch-all として定義
        .route("/*path", get(embedded_asset))
        .with_state(state);

    let listener = TcpListener::bind("0.0.0.0:8082").await?;
    println!("Listening on http://0.0.0.0:8082");

    axum::serve(listener, app).await?;

    Ok(())
}

// ---- API ハンドラ ----

async fn start_play(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let _ = state.cmd_tx.send(AudioCommand::StartPlay).await;
    Json(serde_json::json!({ "ok": true }))
}

async fn stop_play(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let _ = state.cmd_tx.send(AudioCommand::StopPlay).await;
    Json(serde_json::json!({ "ok": true }))
}

// ---- 埋め込み静的ファイル配信 ----

async fn embedded_asset(uri: Uri) -> Response<Body> {
    // パスを取得。空なら index.html にフォールバック
    let path = uri.path().trim_start_matches('/');
    let path = if path.is_empty() { "index.html" } else { path };

    match Asset::get(path) {
        Some(content) => {
            let body = Body::from(content.data.into_owned());
            let mime = mime_guess::from_path(path).first_or_octet_stream();

            Response::builder()
                .status(StatusCode::OK)
                .header(header::CONTENT_TYPE, mime.as_ref())
                .body(body)
                .unwrap()
        }
        None => Response::builder()
            .status(StatusCode::NOT_FOUND)
            .body(Body::from("Not Found"))
            .unwrap(),
    }
}
