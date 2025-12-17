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
use alsa::mixer::{Mixer, SelemChannelId, SelemId};
use anyhow::Context;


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
                
                // 再生時に自動でミュート解除する実装にしているならここで
                if let Err(e) = set_mute(false) {
                    eprintln!("[audio] auto-unmute failed: {e:?}");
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

                    // 停止時に自動でミュート
                    if let Err(e) = set_mute(true) {
                        eprintln!("[audio] auto-mute failed: {e:?}");
                    }

                } else {
                    eprintln!("[audio] StopPlay but not playing");
                }
            }

            AudioCommand::SetChannelMute { left, right } => {
                if let Err(e) = set_mute_lr(left, right) {
                    eprintln!("[audio] set_mute_lr failed: {e:?}");
                } else {
                    eprintln!("[audio] set_mute_lr left={left} right={right}");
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

/// ★ ココを環境に合わせて変更してください
const MIXER_CARD: &str = "default";          // "hw:0" でも OK
const MIXER_SELEM_NAME: &str = "Headphone";    // ← amixer scontrols の表示名に合わせる
const MIXER_SELEM_INDEX: u32 = 0;            // ほとんどの環境は 0

fn with_mixer<F, T>(f: F) -> anyhow::Result<T>
where
    F: FnOnce(&alsa::mixer::Selem<'_>) -> anyhow::Result<T>,
{
    let mixer = Mixer::new(MIXER_CARD, false)
        .context("failed to open ALSA mixer")?;
    let sid = SelemId::new(MIXER_SELEM_NAME, MIXER_SELEM_INDEX);
    let selem = mixer
        .find_selem(&sid)
        .with_context(|| format!("mixer selem not found: {}:{}", MIXER_SELEM_NAME, MIXER_SELEM_INDEX))?;

    f(&selem)
}

// ミュート ON/OFF
pub fn set_mute(mute: bool) -> anyhow::Result<()> {
    let mixer = Mixer::new("default", false)
        .context("open mixer 'default' failed")?;

    let sid = SelemId::new(MIXER_SELEM_NAME, MIXER_SELEM_INDEX as u32);
    let selem = mixer
        .find_selem(&sid)
        .context("selem not found")?;

    // 1 = 有効, 0 = 無効 なので注意
    let val = if mute { 0 } else { 1 };

    selem
        .set_playback_switch_all(val)
        .context("set playback switch failed")?;

    Ok(())
}

/// 左右それぞれのミュートを設定
/// left=true で左をミュート、right=true で右をミュート
pub fn set_mute_lr(left: bool, right: bool) -> anyhow::Result<()> {
    with_mixer(|selem| {
        // ALSA の playback switch は 1=ON(鳴る), 0=OFF(ミュート)
        let l_val = if left { 0 } else { 1 };
        let r_val = if right { 0 } else { 1 };

        // FrontLeft/FrontRight が無い環境もあるので、失敗したら all へフォールバック
        let mut ok = true;

        if selem.set_playback_switch(SelemChannelId::FrontLeft, l_val).is_err() {
            ok = false;
        }
        if selem.set_playback_switch(SelemChannelId::FrontRight, r_val).is_err() {
            ok = false;
        }

        if !ok {
            // チャンネル別が無理なら「両方同じ」になっちゃうけど致命的に落とさない
            // (必要ならここは Err にしてもOK)
            eprintln!("[audio] per-channel mute not supported, fallback to set_playback_switch_all()");
            // どちらかがミュートなら全体ミュート、両方解除なら全体解除、という扱いにする
            let all = if left || right { 0 } else { 1 };
            selem.set_playback_switch_all(all)?;
        }

        Ok(())
    })
}

/// 音量を 0〜100 (%) で設定
pub fn set_volume(percent: u8) -> anyhow::Result<()> {
    let percent = percent.min(100);

    with_mixer(|selem| {
        let (min, max) = selem.get_playback_volume_range();
        let vol = min + (max - min) * (percent as i64) / 100;

        selem.set_playback_volume(SelemChannelId::FrontLeft, vol)?;
        selem.set_playback_volume(SelemChannelId::FrontRight, vol)?;
        Ok(())
    })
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
