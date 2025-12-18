mod audio;

use std::sync::{Arc, Mutex};

use axum::{
    Json, Router,
    body::Body,
    extract::State,
    http::{StatusCode, Uri, header},
    response::Response,
    routing::{get, post},
};
use mime_guess;
use rust_embed::RustEmbed;
use serde::Deserialize;
use serde_json::{Value, json};
use tokio::net::TcpListener;
use tokio::sync::mpsc;

#[derive(Clone)]
struct AppState {
    cmd_tx: mpsc::Sender<AudioCommand>,
    status: Arc<Mutex<AudioStatus>>,
}

impl AppState {
    async fn send_command(&self, cmd: AudioCommand) -> Result<(), StatusCode> {
        self.cmd_tx
            .send(cmd)
            .await
            .map_err(|_| StatusCode::INTERNAL_SERVER_ERROR)
    }

    fn update_status(&self, f: impl FnOnce(&mut AudioStatus)) {
        if let Ok(mut status) = self.status.lock() {
            f(&mut status);
        }
    }
}

#[derive(Debug)]
enum AudioCommand {
    StartPlay,
    StopPlay,
    SetChannelMute { left: bool, right: bool },
}

#[derive(Debug, Clone, serde::Serialize)]
struct AudioStatus {
    playing: bool,
    volume: u8, // 0-100
    mute_left: bool,
    mute_right: bool,
}

impl Default for AudioStatus {
    fn default() -> Self {
        Self {
            playing: false,
            volume: 80,
            mute_left: false,
            mute_right: false,
        }
    }
}

#[derive(RustEmbed)]
#[folder = "web/"] // プロジェクト内の ./web フォルダを埋め込む
struct Asset;

#[derive(Deserialize)]
struct VolumeRequest {
    volume: u8, // 0〜100 を想定
}

#[derive(Deserialize)]
struct MuteLRRequest {
    left: bool,
    right: bool,
}

async fn mute_lr(
    State(state): State<Arc<AppState>>,
    Json(req): Json<MuteLRRequest>,
) -> Result<Json<Value>, StatusCode> {
    state
        .send_command(AudioCommand::SetChannelMute {
            left: req.left,
            right: req.right,
        })
        .await?;

    state.update_status(|status| {
        status.mute_left = req.left;
        status.mute_right = req.right;
    });

    Ok(Json(json!({
        "ok": true,
        "left": req.left,
        "right": req.right
    })))
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let (cmd_tx, cmd_rx) = mpsc::channel::<AudioCommand>(16);

    let status = Arc::new(Mutex::new(AudioStatus::default()));

    // ALSA 再生ワーカー
    tokio::spawn({
        let status_for_worker = status.clone();
        async move {
            if let Err(e) = audio::run_audio_worker(cmd_rx, status_for_worker).await {
                eprintln!("audio worker error: {e:?}");
            }
        }
    });

    let state = Arc::new(AppState { cmd_tx, status });

    let app = Router::new()
        // API エンドポイント
        .route("/api/play/start", post(start_play))
        .route("/api/play/stop", post(stop_play))
        .route("/api/volume", post(set_volume))
        .route("/api/mute_lr", post(mute_lr))
        .route("/api/status", get(get_status))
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

async fn start_play(State(state): State<Arc<AppState>>) -> Result<Json<Value>, StatusCode> {
    state.send_command(AudioCommand::StartPlay).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn stop_play(State(state): State<Arc<AppState>>) -> Result<Json<Value>, StatusCode> {
    state.send_command(AudioCommand::StopPlay).await?;
    Ok(Json(json!({ "ok": true })))
}

async fn set_volume(
    State(state): State<Arc<AppState>>,
    Json(req): Json<VolumeRequest>,
) -> Result<Json<Value>, StatusCode> {
    // 0〜100 でクランプ
    let vol = req.volume.clamp(0, 100);

    // audio.rs 側で作った音量設定関数を呼ぶ想定
    let result = audio::set_volume(vol);

    match result {
        Ok(()) => {
            state.update_status(|status| status.volume = vol);

            Ok(Json(json!({
                "ok": true,
                "volume": vol,
            })))
        }
        Err(e) => {
            eprintln!("[audio] set_volume error: {e:?}");
            Ok(Json(json!({
                "ok": false,
                "volume": vol,
                "error": e.to_string(),
            })))
        }
    }
}

async fn get_status(State(state): State<Arc<AppState>>) -> Json<AudioStatus> {
    let st = state.status.lock().unwrap().clone();
    Json(st)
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
