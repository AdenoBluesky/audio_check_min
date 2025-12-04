// src/audio.rs

use std::sync::{
    Arc,
    atomic::{AtomicBool, Ordering},
};

use tokio::sync::mpsc;
use tokio::task::JoinHandle;

use alsa::pcm::{Access, Format, HwParams, PCM};
use alsa::{Direction, ValueOr};
use alsa::nix::errno::Errno;

use crate::AudioCommand; // main.rs で定義している enum を参照

/// main.rs から spawn されるワーカー
pub async fn run_audio_worker(
    mut cmd_rx: mpsc::Receiver<AudioCommand>,
) -> anyhow::Result<()> {
    struct PlayHandle {
        stop_flag: Arc<AtomicBool>,
        handle: JoinHandle<anyhow::Result<()>>,
    }

    // 現在再生中のスレッド（なければ None）
    let mut current: Option<PlayHandle> = None;

    while let Some(cmd) = cmd_rx.recv().await {
        match cmd {
            AudioCommand::StartPlay => {
                // すでに再生中なら今回は無視（必要なら一度止めてから再開でもOK）
                if current.is_some() {
                    eprintln!("[audio] already playing, ignore StartPlay");
                    continue;
                }

                let stop_flag = Arc::new(AtomicBool::new(false));
                let stop_for_thread = stop_flag.clone();

                // PCM を開いてブロッキングで再生するスレッド
                let handle = tokio::task::spawn_blocking(move || {
                    playback_loop(stop_for_thread)
                });

                current = Some(PlayHandle { stop_flag, handle });
            }

            AudioCommand::StopPlay => {
                if let Some(p) = current.take() {
                    // 再生ループに停止を通知
                    p.stop_flag.store(true, Ordering::SeqCst);

                    // スレッド終了待ち（エラーはログ出すだけ）
                    match p.handle.await {
                        Ok(Ok(())) => {
                            eprintln!("[audio] playback thread finished");
                        }
                        Ok(Err(e)) => {
                            eprintln!("[audio] playback error: {e:?}");
                        }
                        Err(e) => {
                            eprintln!("[audio] join error: {e:?}");
                        }
                    }
                } else {
                    eprintln!("[audio] StopPlay but not playing");
                }
            }
        }
    }

    // チャンネルが close されたときの後始末
    if let Some(p) = current {
        p.stop_flag.store(true, Ordering::SeqCst);
        let _ = p.handle.await;
    }

    Ok(())
}

/// ここで 440Hz のテストトーンを鳴らす
/// 再生中は stop_flag が true になるまでループ
fn playback_loop(stop_flag: Arc<AtomicBool>) -> anyhow::Result<()> {
    // "default" は環境に合わせて変えてください
    let pcm = PCM::new("default", Direction::Playback, false)?;

    // HW パラメータ設定
    {
        let hwp = HwParams::any(&pcm)?;
        hwp.set_channels(2)?; // ステレオ
        hwp.set_rate(44_100, ValueOr::Nearest)?; // 44.1kHz
        hwp.set_format(Format::s16())?; // i16 サンプル
        hwp.set_access(Access::RWInterleaved)?;
        pcm.hw_params(&hwp)?;
    }

    pcm.prepare()?;
    let io = pcm.io_i16()?;

    let rate = 44_100f32;
    let freq = 440.0f32; // ラの音
    let mut phase: f32 = 0.0;
    let step = 2.0 * std::f32::consts::PI * freq / rate;

    // フレーム（ステレオなので *2）
    const FRAMES: usize = 1024;
    let mut buf = [0i16; FRAMES * 2];

    while !stop_flag.load(Ordering::SeqCst) {
        // 簡単なサイン波生成
        for frame in 0..FRAMES {
            let sample = (phase.sin() * 3000.0) as i16;
            buf[frame * 2] = sample;     // L
            buf[frame * 2 + 1] = sample; // R
            phase += step;
            if phase > 2.0 * std::f32::consts::PI {
                phase -= 2.0 * std::f32::consts::PI;
            }
        }

        // XRUN（EPIPE）が出たら prepare で復帰して再トライ
        match io.writei(&buf) {
            Ok(_written_frames) => {
                // 正常
            }
            Err(e) => {
                // XRUN (EPIPE) だけは recover して続行
                if e.errno() == Errno::EPIPE {
                    eprintln!("[audio] XRUN detected, recovering with prepare()");
                    pcm.prepare()?;
                    continue;
                }

                // それ以外のエラーは抜ける
                return Err(e.into());
            }
        }
    }

    // テスト用なら drop でも良いですが、きれいに終わりたいなら drain
    // let _ = pcm.drain();
    pcm.drop()?;      // ここで ALSA に溜まっているデータを全部捨てる
    pcm.prepare()?;   // 次回の再生開始に備えて初期化

    Ok(())
}
