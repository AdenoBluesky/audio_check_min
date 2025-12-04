mod audio;

use axum::{
    routing::{post},
    Router,
    extract::State,
    Json,
};
use std::sync::Arc;
use tokio::sync::mpsc;
use tokio::net::TcpListener;

#[derive(Clone)]
struct AppState {
    cmd_tx: mpsc::Sender<AudioCommand>,
}

#[derive(Debug)]
enum AudioCommand {
    StartPlay,
    StopPlay,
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
        .route("/api/play/start", post(start_play))
        .route("/api/play/stop", post(stop_play))
        .with_state(state.clone());


    let listener = TcpListener::bind("0.0.0.0:8082").await?;
    println!("Listening on http://0.0.0.0:8082");

    axum::serve(listener, app).await?;

    Ok(())
}

async fn start_play(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let _ = state.cmd_tx.send(AudioCommand::StartPlay).await;
    Json(serde_json::json!({"ok": true}))
}

async fn stop_play(State(state): State<Arc<AppState>>) -> Json<serde_json::Value> {
    let _ = state.cmd_tx.send(AudioCommand::StopPlay).await;
    Json(serde_json::json!({"ok": true}))
}
