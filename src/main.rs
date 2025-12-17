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
use serde::Deserialize;

#[derive(Clone)]
struct AppState {
    cmd_tx: mpsc::Sender<AudioCommand>,
}

#[derive(Debug)]
enum AudioCommand {
    StartPlay,
    StopPlay,
    SetChannelMute { left: bool, right: bool },
}

#[derive(RustEmbed)]
#[folder = "web/"] // プロジェクト内の ./web フォルダを埋め込む
struct Asset;

use serde_json::Value;

#[derive(Deserialize)]
struct VolumeRequest {
    volume: u8,   // 0〜100 を想定
}

#[derive(Deserialize)]
struct MuteLRRequest {
    left: bool,
    right: bool,
}
#[derive(Deserialize)]
struct ChannelMuteRequest {
    left: bool,
    right: bool,
}

async fn set_channel_mute(
    State(state): State<Arc<AppState>>,
    Json(req): Json<ChannelMuteRequest>,
) -> Json<Value> {
    let _ = state.cmd_tx.send(AudioCommand::SetChannelMute {
        left: req.left,
        right: req.right,
    }).await;

    Json(serde_json::json!({ "ok": true, "left": req.left, "right": req.right }))
}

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
        .route("/api/volume", post(set_volume)) 
        .route("/api/mute",       post(mute))
        .route("/api/unmute",     post(unmute))
        .route("/api/mute_lr", post(set_mute_lr))
        .route("/api/channel_mute", post(set_channel_mute))
        // WebUI (埋め込み静的ファイルを返す)
        // ※ 最後の catch-all として定義
        .route("/", get(embedded_asset))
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

async fn set_volume(
    Json(req): Json<VolumeRequest>,
) -> Json<Value> {
    // 0〜100 でクランプ
    let vol = req.volume.clamp(0, 100);

    // audio.rs 側で作った音量設定関数を呼ぶ想定
    let result = audio::set_volume(vol);

    match result {
        Ok(()) => {
            Json(serde_json::json!({
                "ok": true,
                "volume": vol,
            }))
        }
        Err(e) => {
            eprintln!("[audio] set_volume error: {e:?}");
            Json(serde_json::json!({
                "ok": false,
                "volume": vol,
                "error": e.to_string(),
            }))
        }
    }
}

// ミュートON
async fn mute() -> Json<Value> {
    let result = audio::set_mute(true);
    match result {
        Ok(()) => Json(serde_json::json!({ "ok": true, "mute": true })),
        Err(e) => {
            eprintln!("[audio] mute error: {e:?}");
            Json(serde_json::json!({
                "ok": false,
                "mute": true,
                "error": e.to_string(),
            }))
        }
    }
}

// ミュートOFF
async fn unmute() -> Json<Value> {
    let result = audio::set_mute(false);
    match result {
        Ok(()) => Json(serde_json::json!({ "ok": true, "mute": false })),
        Err(e) => {
            eprintln!("[audio] unmute error: {e:?}");
            Json(serde_json::json!({
                "ok": false,
                "mute": false,
                "error": e.to_string(),
            }))
        }
    }
}

async fn set_mute_lr(Json(req): Json<MuteLRRequest>) -> Json<Value> {
    let result = audio::set_mute_lr(req.left, req.right);

    match result {
        Ok(()) => Json(serde_json::json!({ "ok": true, "left": req.left, "right": req.right })),
        Err(e) => {
            eprintln!("[audio] set_mute_lr error: {e:?}");
            Json(serde_json::json!({ "ok": false, "error": e.to_string() }))
        }
    }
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
