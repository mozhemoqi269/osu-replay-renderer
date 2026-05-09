use std::collections::HashMap;
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::mpsc;
use std::thread;
use std::time::Instant;

use crate::assets;
use crate::beatmap::{Beatmap, HitObjectKind, HitSample};
use crate::cli::{AutoplayArgs, OutputScale, RenderArgs, RenderScale, VideoPrototypeArgs};
use crate::frame;
use crate::osu_mods::{
    MOD_AUTOPLAY, clock_rate_from_mods, is_default_clock_rate, output_duration_from_gameplay,
    output_time_from_gameplay_delta,
};
use crate::render::RenderPlan;

const HITSOUND_SAMPLE_RATE: u32 = 44_100;
const HITSOUND_CHANNELS: usize = 2;
const MIX_ADDITION_HITSOUNDS: bool = false;
const MIX_SLIDER_TICKS: bool = false;
const RESULTS_DISPLAY_DELAY_MS: u32 = 1_000;

#[derive(Debug, Clone, Copy)]
pub struct BitrateBudget {
    max_size_mb: u32,
    audio_kbps: u32,
}

#[derive(Debug)]
pub struct VideoPrototypeResult {
    pub output: String,
    pub render_width: u32,
    pub render_height: u32,
    pub output_width: u32,
    pub output_height: u32,
    pub fps: u32,
    pub frame_count: u32,
    pub duration_ms: u32,
    pub clock_rate: f64,
    pub video_kbps: u32,
    pub elapsed_ms: u128,
    pub output_bytes: u64,
}

#[derive(Debug)]
pub struct RenderVideoResult {
    pub output: String,
    pub audio: Option<String>,
    pub render_width: u32,
    pub render_height: u32,
    pub output_width: u32,
    pub output_height: u32,
    pub fps: u32,
    pub frame_count: u32,
    pub duration_ms: u32,
    pub clock_rate: f64,
    pub video_kbps: u32,
    pub elapsed_ms: u128,
    pub output_bytes: u64,
}

#[derive(Debug)]
pub struct AutoplayVideoResult {
    pub output: String,
    pub beatmap: String,
    pub beatmap_dir: String,
    pub audio: Option<String>,
    pub player_name: String,
    pub mods: i32,
    pub render_width: u32,
    pub render_height: u32,
    pub output_width: u32,
    pub output_height: u32,
    pub fps: u32,
    pub frame_count: u32,
    pub duration_ms: u32,
    pub clock_rate: f64,
    pub video_kbps: u32,
    pub elapsed_ms: u128,
    pub output_bytes: u64,
}

#[derive(Debug, Clone)]
struct VideoEncodeArgs {
    output: PathBuf,
    start_ms: i32,
    duration_ms: u32,
    fps: u32,
    render_width: u32,
    render_height: u32,
    output_width: u32,
    output_height: u32,
    video_kbps: u32,
    audio_kbps: u32,
    hitsound_offset_ms: i32,
}

impl VideoEncodeArgs {
    fn from_prototype(args: &VideoPrototypeArgs) -> Self {
        Self {
            output: args.output.clone(),
            start_ms: args.start_ms,
            duration_ms: args.duration_ms,
            fps: args.fps,
            render_width: args.render_width,
            render_height: args.render_height,
            output_width: args.output_width,
            output_height: args.output_height,
            video_kbps: args.video_kbps,
            audio_kbps: args.audio_kbps,
            hitsound_offset_ms: args.hitsound_offset_ms,
        }
    }
}

pub fn render_video(args: RenderArgs) -> Result<RenderVideoResult, String> {
    let plan = RenderPlan::from_args(args)?;
    let duration_ms = output_duration_with_results_delay(
        plan.duration_ms,
        plan.beatmap_metadata.last_object_end_time(),
        plan.start_ms,
        plan.clock_rate,
    );
    let video_kbps = BitrateBudget::new(plan.max_size_mb, plan.audio_kbps)
        .video_kbps(duration_ms)
        .clamp(700, 3500);
    let audio_path = resolve_audio_path(
        &plan.beatmap_dir,
        plan.beatmap_metadata.audio_filename.as_deref(),
    );
    let render_width = match plan.render_scale {
        RenderScale::Auto => default_render_width(plan.width),
        RenderScale::Native => plan.width,
    };
    let render_height = match plan.render_scale {
        RenderScale::Auto => default_render_height(plan.height),
        RenderScale::Native => plan.height,
    };
    let (output_width, output_height) = match plan.output_scale {
        OutputScale::Render => (render_width, render_height),
        OutputScale::Full => (plan.width, plan.height),
    };
    let prototype_args = VideoPrototypeArgs {
        beatmap: plan.beatmap.clone(),
        replay: plan.replay.clone(),
        output: plan.output.clone(),
        skin: plan.skin.clone(),
        start_ms: plan.start_ms,
        duration_ms,
        fps: plan.fps,
        render_width,
        render_height,
        output_width,
        output_height,
        video_kbps,
        audio_kbps: plan.audio_kbps,
        hitsound_offset_ms: plan.hitsound_offset_ms,
    };
    let result = render_video_with_audio(prototype_args, audio_path.as_deref())?;
    Ok(RenderVideoResult {
        output: result.output,
        audio: audio_path.map(|path| path.display().to_string()),
        render_width: result.render_width,
        render_height: result.render_height,
        output_width: result.output_width,
        output_height: result.output_height,
        fps: result.fps,
        frame_count: result.frame_count,
        duration_ms: result.duration_ms,
        clock_rate: result.clock_rate,
        video_kbps: result.video_kbps,
        elapsed_ms: result.elapsed_ms,
        output_bytes: result.output_bytes,
    })
}

pub fn render_autoplay_video(args: AutoplayArgs) -> Result<AutoplayVideoResult, String> {
    let mods = args.mods | MOD_AUTOPLAY;
    let resolved_inputs = assets::resolve_beatmap_only(&args.beatmap, args.skin.as_deref())?;
    let beatmap_metadata = crate::beatmap::parse_beatmap(&resolved_inputs.beatmap_path)?;
    let clock_rate = clock_rate_from_mods(mods);
    let duration_ms = output_duration_with_results_delay(
        args.duration_ms,
        beatmap_metadata.last_object_end_time(),
        args.start_ms,
        clock_rate,
    );
    let video_kbps = BitrateBudget::new(args.max_size_mb, args.audio_kbps)
        .video_kbps(duration_ms)
        .clamp(700, 3500);
    let audio_path = resolve_audio_path(
        &resolved_inputs.beatmap_dir,
        beatmap_metadata.audio_filename.as_deref(),
    );
    let render_width = match args.render_scale {
        RenderScale::Auto => default_render_width(args.width),
        RenderScale::Native => args.width,
    };
    let render_height = match args.render_scale {
        RenderScale::Auto => default_render_height(args.height),
        RenderScale::Native => args.height,
    };
    let (output_width, output_height) = match args.output_scale {
        OutputScale::Render => (render_width, render_height),
        OutputScale::Full => (args.width, args.height),
    };
    let frame_plan =
        frame::raw_frame_plan_from_autoplay_args(&args, duration_ms, render_width, render_height)?;
    let encode_args = VideoEncodeArgs {
        output: args.output.clone(),
        start_ms: args.start_ms,
        duration_ms,
        fps: args.fps,
        render_width,
        render_height,
        output_width,
        output_height,
        video_kbps,
        audio_kbps: args.audio_kbps,
        hitsound_offset_ms: args.hitsound_offset_ms,
    };
    let result = encode_video_with_audio(encode_args, frame_plan, audio_path.as_deref())?;
    Ok(AutoplayVideoResult {
        output: result.output,
        beatmap: resolved_inputs.beatmap_path.display().to_string(),
        beatmap_dir: resolved_inputs.beatmap_dir.display().to_string(),
        audio: audio_path.map(|path| path.display().to_string()),
        player_name: "auto-play".to_string(),
        mods,
        render_width: result.render_width,
        render_height: result.render_height,
        output_width: result.output_width,
        output_height: result.output_height,
        fps: result.fps,
        frame_count: result.frame_count,
        duration_ms: result.duration_ms,
        clock_rate: result.clock_rate,
        video_kbps: result.video_kbps,
        elapsed_ms: result.elapsed_ms,
        output_bytes: result.output_bytes,
    })
}

pub fn render_video_prototype(args: VideoPrototypeArgs) -> Result<VideoPrototypeResult, String> {
    render_video_with_audio(args, None)
}

fn render_video_with_audio(
    args: VideoPrototypeArgs,
    audio_path: Option<&Path>,
) -> Result<VideoPrototypeResult, String> {
    let plan = frame::raw_frame_plan_from_video_args(&args)?;
    encode_video_with_audio(VideoEncodeArgs::from_prototype(&args), plan, audio_path)
}

fn encode_video_with_audio(
    args: VideoEncodeArgs,
    plan: frame::RawFrameRenderPlan,
    audio_path: Option<&Path>,
) -> Result<VideoPrototypeResult, String> {
    if let Some(parent) = args
        .output
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)
            .map_err(|error| format!("create output dir {}: {error}", parent.display()))?;
    }

    let frame_count = plan.frame_count;
    let actual_duration_ms = plan.duration_ms;
    let clock_rate = plan.clock_rate();
    let frame_bytes = frame_buffer_bytes(args.render_width, args.render_height)?;
    let hitsound_track = prepare_hitsound_track(&args, &plan)?;
    let temp_output = temporary_video_output_path(&args.output);
    let start = Instant::now();
    let mut command = Command::new("ffmpeg");
    command
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        .arg("-y")
        .arg("-f")
        .arg("rawvideo")
        .arg("-pixel_format")
        .arg("rgb24")
        .arg("-video_size")
        .arg(format!("{}x{}", args.render_width, args.render_height))
        .arg("-framerate")
        .arg(args.fps.to_string())
        .arg("-i")
        .arg("-");
    if let Some(audio_path) = audio_path {
        if args.start_ms > 0 {
            command.arg("-ss").arg(format_seconds(args.start_ms));
        }
        command.arg("-i").arg(audio_path);
    }
    if let Some(hitsound_track) = hitsound_track.as_ref() {
        command.arg("-i").arg(&hitsound_track.path);
    }
    if args.render_width != args.output_width || args.render_height != args.output_height {
        command.arg("-vf").arg(format!(
            "scale={}:{}:flags=fast_bilinear",
            args.output_width, args.output_height
        ));
    }
    command
        .arg("-c:v")
        .arg("libx264")
        .arg("-preset")
        .arg("veryfast")
        .arg("-crf")
        .arg("30")
        .arg("-maxrate")
        .arg(format!("{}k", args.video_kbps))
        .arg("-bufsize")
        .arg(format!("{}k", args.video_kbps.saturating_mul(2)))
        .arg("-pix_fmt")
        .arg("yuv420p");
    command.arg("-map").arg("0:v:0");
    match (audio_path.is_some(), hitsound_track.as_ref()) {
        (true, Some(_)) => {
            let filter = format!(
                "{};{};[bg][hs]amix=inputs=2:duration=first:dropout_transition=0[aout]",
                audio_filter("1:a", clock_rate, Some(0.74), "bg"),
                audio_filter("2:a", 1.0, Some(2.05), "hs")
            );
            command
                .arg("-filter_complex")
                .arg(filter)
                .arg("-map")
                .arg("[aout]")
                .arg("-c:a")
                .arg("aac")
                .arg("-b:a")
                .arg(format!("{}k", args.audio_kbps))
                .arg("-shortest");
        }
        (true, None) => {
            if is_default_clock_rate(clock_rate) {
                command
                    .arg("-map")
                    .arg("1:a:0")
                    .arg("-c:a")
                    .arg("aac")
                    .arg("-b:a")
                    .arg(format!("{}k", args.audio_kbps))
                    .arg("-shortest");
            } else {
                command
                    .arg("-filter_complex")
                    .arg(audio_filter("1:a", clock_rate, None, "aout"))
                    .arg("-map")
                    .arg("[aout]")
                    .arg("-c:a")
                    .arg("aac")
                    .arg("-b:a")
                    .arg(format!("{}k", args.audio_kbps))
                    .arg("-shortest");
            }
        }
        (false, Some(_)) => {
            command
                .arg("-map")
                .arg("1:a:0")
                .arg("-c:a")
                .arg("aac")
                .arg("-b:a")
                .arg(format!("{}k", args.audio_kbps))
                .arg("-shortest");
        }
        (false, None) => {}
    }
    command
        .arg("-movflags")
        .arg("+faststart")
        .arg(&temp_output)
        .stdin(Stdio::piped())
        .stderr(Stdio::piped());
    let mut child = command
        .spawn()
        .map_err(|error| format!("spawn ffmpeg: {error}"))?;

    let write_result = write_frames_pipelined(&mut child, plan, frame_count, frame_bytes);
    if let Err(error) = write_result {
        let output = child
            .wait_with_output()
            .map_err(|wait_error| format!("{error}; wait for ffmpeg: {wait_error}"))?;
        let _ = fs::remove_file(&temp_output);
        return Err(format!(
            "{error}; ffmpeg stderr: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }

    let output = child
        .wait_with_output()
        .map_err(|error| format!("wait for ffmpeg: {error}"))?;
    if !output.status.success() {
        let _ = fs::remove_file(&temp_output);
        return Err(format!(
            "ffmpeg failed: {}",
            String::from_utf8_lossy(&output.stderr)
        ));
    }

    if let Err(error) = fs::rename(&temp_output, &args.output) {
        let _ = fs::remove_file(&temp_output);
        return Err(format!(
            "move temporary output {} to {}: {error}",
            temp_output.display(),
            args.output.display()
        ));
    }

    let elapsed_ms = start.elapsed().as_millis();
    let output_bytes = fs::metadata(&args.output)
        .map_err(|error| format!("stat output {}: {error}", args.output.display()))?
        .len();

    Ok(VideoPrototypeResult {
        output: args.output.display().to_string(),
        render_width: args.render_width,
        render_height: args.render_height,
        output_width: args.output_width,
        output_height: args.output_height,
        fps: args.fps,
        frame_count,
        duration_ms: actual_duration_ms,
        clock_rate,
        video_kbps: args.video_kbps,
        elapsed_ms,
        output_bytes,
    })
}

fn write_frames_pipelined(
    child: &mut std::process::Child,
    mut plan: frame::RawFrameRenderPlan,
    frame_count: u32,
    frame_bytes: usize,
) -> Result<(), String> {
    let (rendered_tx, rendered_rx) = mpsc::sync_channel::<Vec<u8>>(3);
    let (empty_tx, empty_rx) = mpsc::sync_channel::<Vec<u8>>(3);
    for _ in 0..3 {
        empty_tx
            .send(vec![0; frame_bytes])
            .map_err(|error| format!("prime frame buffer pool: {error}"))?;
    }

    let render_handle = thread::spawn(move || -> Result<(), String> {
        for frame_index in 0..plan.frame_count {
            let buffer = empty_rx
                .recv()
                .map_err(|_| format!("frame buffer pool closed before frame {frame_index}"))?;
            let buffer = plan.render_frame_pixels_into_buffer(frame_index, buffer);
            rendered_tx
                .send(buffer)
                .map_err(|_| format!("ffmpeg writer closed before frame {frame_index}"))?;
        }
        Ok(())
    });

    let write_result = (|| -> Result<(), String> {
        let stdin = child
            .stdin
            .as_mut()
            .ok_or_else(|| "failed to open ffmpeg stdin".to_string())?;
        for frame_index in 0..frame_count {
            let buffer = rendered_rx
                .recv()
                .map_err(|_| format!("renderer stopped before frame {frame_index}"))?;
            stdin
                .write_all(&buffer)
                .map_err(|error| format!("write raw frame {frame_index} to ffmpeg: {error}"))?;
            if frame_index + 1 < frame_count {
                let _ = empty_tx.send(buffer);
            }
        }
        Ok(())
    })();

    drop(empty_tx);
    drop(rendered_rx);
    let render_result = render_handle
        .join()
        .map_err(|_| "render thread panicked".to_string())?;
    write_result?;
    render_result
}

#[derive(Debug)]
struct TemporaryHitsoundTrack {
    path: PathBuf,
}

impl Drop for TemporaryHitsoundTrack {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

#[derive(Debug, Clone)]
struct HitsoundSample {
    samples: Vec<f32>,
    frames: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum SampleSet {
    Normal,
    Soft,
    Drum,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
enum SampleKind {
    HitNormal,
    HitWhistle,
    HitFinish,
    HitClap,
    SliderTick,
    ComboBreak,
}

struct HitsoundBank {
    skin_dir: PathBuf,
    cache: HashMap<(SampleSet, SampleKind, i32), Option<HitsoundSample>>,
}

impl HitsoundBank {
    fn new(skin_dir: &Path) -> Self {
        Self {
            skin_dir: skin_dir.to_path_buf(),
            cache: HashMap::new(),
        }
    }

    fn get(
        &mut self,
        sample_set: SampleSet,
        kind: SampleKind,
        index: i32,
    ) -> Result<Option<&HitsoundSample>, String> {
        let key = (sample_set, kind, index.max(0));
        if !self.cache.contains_key(&key) {
            let sample = load_hitsound_sample(&self.skin_dir, sample_set, kind, index)?;
            self.cache.insert(key, sample);
        }
        Ok(self.cache.get(&key).and_then(Option::as_ref))
    }
}

fn prepare_hitsound_track(
    args: &VideoEncodeArgs,
    plan: &frame::RawFrameRenderPlan,
) -> Result<Option<TemporaryHitsoundTrack>, String> {
    let Some(skin_dir) = plan.skin_dir() else {
        return Ok(None);
    };
    let mut bank = HitsoundBank::new(skin_dir);
    let click_events = frame::ReplayClickEvents::new(plan.replay_frames());
    let replay_hit_window = frame::replay_hit_window_ms(plan.beatmap());
    let clock_rate = plan.clock_rate();
    if bank
        .get(SampleSet::Normal, SampleKind::HitNormal, 0)?
        .is_none()
    {
        return Ok(None);
    }

    let duration_frames = ms_to_sample_index(args.duration_ms as i32 + 900).saturating_add(1);
    let mut mix = vec![0.0_f32; duration_frames.saturating_mul(HITSOUND_CHANNELS)];
    let mut event_count = 0_usize;
    let mut combo = 0_u32;

    for (object_index, object) in plan.beatmap().hit_objects.iter().enumerate() {
        let timing = timing_point_at(plan.beatmap(), object.time);
        let volume = object_volume(&object.sample, timing.volume);
        let judgement = plan.judgement_for_object(object_index);
        if judgement == Some(crate::frame::JudgementResult::Miss) {
            let relative_ms =
                output_time_from_gameplay_delta(object.time - args.start_ms, clock_rate)
                    + args.hitsound_offset_ms;
            if relative_ms < -500 || relative_ms > args.duration_ms as i32 + 500 {
                combo = 0;
                continue;
            }
            event_count += mix_miss_hitsound(&mut mix, &mut bank, relative_ms, volume, combo)?;
            combo = 0;
        } else {
            let hit_time = click_events
                .nearest_time(object.time, replay_hit_window)
                .unwrap_or(object.time);
            let relative_ms = output_time_from_gameplay_delta(hit_time - args.start_ms, clock_rate)
                + args.hitsound_offset_ms;
            if relative_ms < -500 || relative_ms > args.duration_ms as i32 + 500 {
                combo = combo.saturating_add(1);
                continue;
            }
            event_count += mix_object_hitsounds(
                &mut mix,
                &mut bank,
                object.hit_sound,
                &object.sample,
                timing,
                relative_ms,
            )?;
            combo = combo.saturating_add(1);
        }
        if MIX_SLIDER_TICKS && let HitObjectKind::Slider { repeat_count, .. } = &object.kind {
            let sample_set = effective_sample_set(object.sample.normal_set, timing.sample_set);
            let sample_index = effective_sample_index(object.sample.index, timing.sample_index);
            let Some(sample) = bank.get(sample_set, SampleKind::SliderTick, sample_index)? else {
                continue;
            };
            event_count += mix_slider_ticks(
                &mut mix,
                sample,
                object.time,
                object.end_time,
                *repeat_count,
                args.start_ms,
                args.duration_ms,
                clock_rate,
                args.hitsound_offset_ms,
                volume * 0.62,
            );
        }
    }

    if event_count == 0 {
        return Ok(None);
    }

    let path = temporary_hitsound_path(&args.output);
    write_wav_i16(&path, &mix)?;
    Ok(Some(TemporaryHitsoundTrack { path }))
}

fn mix_slider_ticks(
    mix: &mut [f32],
    sample: &HitsoundSample,
    object_time: i32,
    object_end_time: i32,
    repeat_count: i32,
    render_start_ms: i32,
    render_duration_ms: u32,
    clock_rate: f64,
    hitsound_offset_ms: i32,
    volume: f32,
) -> usize {
    let span = (object_end_time - object_time).max(1);
    let repeats = repeat_count.max(1);
    let tick_count = ((span / 140).clamp(1, 18) * repeats).clamp(1, 32);
    let mut count = 0_usize;
    for tick_index in 1..=tick_count {
        let tick_time = object_time
            + (f64::from(span) * f64::from(tick_index) / f64::from(tick_count + 1)).round() as i32;
        let relative_ms = output_time_from_gameplay_delta(tick_time - render_start_ms, clock_rate)
            + hitsound_offset_ms;
        if relative_ms < -250 || relative_ms > render_duration_ms as i32 + 250 {
            continue;
        }
        mix_sample(mix, sample, relative_ms, volume);
        count += 1;
    }
    count
}

#[derive(Debug, Clone, Copy)]
struct HitsoundTiming {
    sample_set: i32,
    sample_index: i32,
    volume: i32,
}

fn mix_object_hitsounds(
    mix: &mut [f32],
    bank: &mut HitsoundBank,
    hit_sound: i32,
    hit_sample: &HitSample,
    timing: HitsoundTiming,
    relative_ms: i32,
) -> Result<usize, String> {
    let normal_set = SampleSet::Normal;
    let addition_set = effective_sample_set(hit_sample.addition_set, normal_set.as_i32());
    let sample_index = 0;
    let volume = object_volume(hit_sample, timing.volume);
    let mut count = 0_usize;

    if let Some(sample) = bank.get(normal_set, SampleKind::HitNormal, sample_index)? {
        mix_sample(mix, sample, relative_ms, volume * 0.92);
        count += 1;
    }
    if MIX_ADDITION_HITSOUNDS && hit_sound & 2 != 0 {
        if let Some(sample) = bank.get(addition_set, SampleKind::HitWhistle, sample_index)? {
            mix_sample(mix, sample, relative_ms, volume * 0.78);
            count += 1;
        }
    }
    if MIX_ADDITION_HITSOUNDS && hit_sound & 4 != 0 {
        if let Some(sample) = bank.get(addition_set, SampleKind::HitFinish, sample_index)? {
            mix_sample(mix, sample, relative_ms, volume * 0.78);
            count += 1;
        }
    }
    if MIX_ADDITION_HITSOUNDS && hit_sound & 8 != 0 {
        if let Some(sample) = bank.get(addition_set, SampleKind::HitClap, sample_index)? {
            mix_sample(mix, sample, relative_ms, volume * 0.78);
            count += 1;
        }
    }
    Ok(count)
}

fn mix_miss_hitsound(
    mix: &mut [f32],
    bank: &mut HitsoundBank,
    relative_ms: i32,
    volume: f32,
    combo_before_miss: u32,
) -> Result<usize, String> {
    if combo_before_miss >= 20
        && let Some(sample) = bank.get(SampleSet::Normal, SampleKind::ComboBreak, 0)?
    {
        mix_sample(mix, sample, relative_ms, volume * 1.05);
        return Ok(1);
    }
    Ok(0)
}

fn load_hitsound_sample(
    skin_dir: &Path,
    sample_set: SampleSet,
    kind: SampleKind,
    index: i32,
) -> Result<Option<HitsoundSample>, String> {
    for path in hitsound_candidate_paths(skin_dir, sample_set, kind, index) {
        if path.exists() {
            return decode_audio_sample(&path).map(Some);
        }
    }
    Ok(None)
}

fn hitsound_candidate_paths(
    skin_dir: &Path,
    sample_set: SampleSet,
    kind: SampleKind,
    index: i32,
) -> Vec<PathBuf> {
    if kind == SampleKind::ComboBreak {
        return vec![
            skin_dir.join("combobreak.wav"),
            skin_dir.join("combobreak.ogg"),
        ];
    }

    let base = format!("{}-{}", sample_set.name(), kind.name());
    let mut paths = Vec::new();
    if index > 0 {
        paths.push(skin_dir.join(format!("{base}{index}.wav")));
        paths.push(skin_dir.join(format!("{base}{index}.ogg")));
    }
    paths.push(skin_dir.join(format!("{base}.wav")));
    paths.push(skin_dir.join(format!("{base}.ogg")));
    paths
}

fn timing_point_at(beatmap: &Beatmap, time: i32) -> HitsoundTiming {
    let mut sample_set = 1;
    let mut sample_index = 0;
    let mut volume = 100;
    for point in &beatmap.timing_points {
        if point.time > f64::from(time) {
            break;
        }
        if point.sample_set > 0 {
            sample_set = point.sample_set;
        }
        if point.sample_index > 0 {
            sample_index = point.sample_index;
        }
        volume = point.volume.clamp(0, 100);
    }
    HitsoundTiming {
        sample_set,
        sample_index,
        volume,
    }
}

fn effective_sample_set(value: i32, fallback: i32) -> SampleSet {
    SampleSet::from_i32(if value > 0 { value } else { fallback })
}

fn effective_sample_index(value: i32, fallback: i32) -> i32 {
    if value > 0 { value } else { fallback.max(0) }
}

fn object_volume(hit_sample: &HitSample, timing_volume: i32) -> f32 {
    let volume = if hit_sample.volume > 0 {
        hit_sample.volume
    } else {
        timing_volume
    };
    (volume.clamp(0, 100) as f32 / 100.0).clamp(0.0, 1.0)
}

impl SampleSet {
    fn from_i32(value: i32) -> Self {
        match value {
            2 => Self::Soft,
            3 => Self::Drum,
            _ => Self::Normal,
        }
    }

    fn as_i32(self) -> i32 {
        match self {
            Self::Normal => 1,
            Self::Soft => 2,
            Self::Drum => 3,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Normal => "normal",
            Self::Soft => "soft",
            Self::Drum => "drum",
        }
    }
}

impl SampleKind {
    fn name(self) -> &'static str {
        match self {
            Self::HitNormal => "hitnormal",
            Self::HitWhistle => "hitwhistle",
            Self::HitFinish => "hitfinish",
            Self::HitClap => "hitclap",
            Self::SliderTick => "slidertick",
            Self::ComboBreak => "combobreak",
        }
    }
}

fn decode_audio_sample(path: &Path) -> Result<HitsoundSample, String> {
    let output = Command::new("ffmpeg")
        .arg("-hide_banner")
        .arg("-loglevel")
        .arg("error")
        .arg("-i")
        .arg(path)
        .arg("-f")
        .arg("f32le")
        .arg("-acodec")
        .arg("pcm_f32le")
        .arg("-ar")
        .arg(HITSOUND_SAMPLE_RATE.to_string())
        .arg("-ac")
        .arg(HITSOUND_CHANNELS.to_string())
        .arg("-")
        .output()
        .map_err(|error| format!("decode hitsound {}: {error}", path.display()))?;
    if !output.status.success() {
        return Err(format!(
            "decode hitsound {} failed: {}",
            path.display(),
            String::from_utf8_lossy(&output.stderr)
        ));
    }

    let mut samples = Vec::with_capacity(output.stdout.len() / 4);
    for chunk in output.stdout.chunks_exact(4) {
        samples.push(f32::from_le_bytes([chunk[0], chunk[1], chunk[2], chunk[3]]));
    }
    let frames = samples.len() / HITSOUND_CHANNELS;
    Ok(HitsoundSample { samples, frames })
}

fn mix_sample(mix: &mut [f32], sample: &HitsoundSample, relative_ms: i32, volume: f32) {
    let start_frame = ms_to_sample_index(relative_ms);
    if start_frame >= mix.len() / HITSOUND_CHANNELS {
        return;
    }
    let mix_start = start_frame * HITSOUND_CHANNELS;
    let available = mix.len().saturating_sub(mix_start);
    let sample_len = sample.frames * HITSOUND_CHANNELS;
    let len = available.min(sample_len);
    for index in 0..len {
        let mixed = mix[mix_start + index] + sample.samples[index] * volume;
        mix[mix_start + index] = soft_limit(mixed);
    }
}

fn soft_limit(sample: f32) -> f32 {
    let x = sample.clamp(-4.0, 4.0);
    x / (1.0 + x.abs() * 0.38)
}

fn ms_to_sample_index(ms: i32) -> usize {
    if ms <= 0 {
        return 0;
    }
    ((ms as u64 * u64::from(HITSOUND_SAMPLE_RATE)) / 1000) as usize
}

fn write_wav_i16(path: &Path, samples: &[f32]) -> Result<(), String> {
    let mut output = Vec::with_capacity(44 + samples.len() * 2);
    let data_bytes = (samples.len() * 2) as u32;
    let byte_rate = HITSOUND_SAMPLE_RATE * HITSOUND_CHANNELS as u32 * 2;
    let block_align = HITSOUND_CHANNELS as u16 * 2;
    output.extend_from_slice(b"RIFF");
    output.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    output.extend_from_slice(b"WAVEfmt ");
    output.extend_from_slice(&16_u32.to_le_bytes());
    output.extend_from_slice(&1_u16.to_le_bytes());
    output.extend_from_slice(&(HITSOUND_CHANNELS as u16).to_le_bytes());
    output.extend_from_slice(&HITSOUND_SAMPLE_RATE.to_le_bytes());
    output.extend_from_slice(&byte_rate.to_le_bytes());
    output.extend_from_slice(&block_align.to_le_bytes());
    output.extend_from_slice(&16_u16.to_le_bytes());
    output.extend_from_slice(b"data");
    output.extend_from_slice(&data_bytes.to_le_bytes());
    for &sample in samples {
        let clamped = (sample * 0.85).clamp(-1.0, 1.0);
        let pcm = (clamped * i16::MAX as f32) as i16;
        output.extend_from_slice(&pcm.to_le_bytes());
    }
    fs::write(path, output)
        .map_err(|error| format!("write hitsound wav {}: {error}", path.display()))
}

fn temporary_hitsound_path(output: &Path) -> PathBuf {
    let mut path = output.to_path_buf();
    let filename = output
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("render.mp4");
    path.set_file_name(format!("{filename}.hitsounds.wav"));
    path
}

fn temporary_video_output_path(output: &Path) -> PathBuf {
    let mut path = output.to_path_buf();
    let filename = output
        .file_name()
        .and_then(|value| value.to_str())
        .unwrap_or("render.mp4");
    path.set_file_name(format!("{filename}.partial.mp4"));
    path
}

fn frame_buffer_bytes(width: u32, height: u32) -> Result<usize, String> {
    usize::try_from(u64::from(width) * u64::from(height) * 3)
        .map_err(|_| "video frame dimensions are too large".to_string())
}

impl VideoPrototypeResult {
    pub fn to_json(&self) -> String {
        format!(
            concat!(
                "{{\n",
                "  \"output\": \"{}\",\n",
                "  \"render_width\": {},\n",
                "  \"render_height\": {},\n",
                "  \"output_width\": {},\n",
                "  \"output_height\": {},\n",
                "  \"fps\": {},\n",
                "  \"frame_count\": {},\n",
                "  \"duration_ms\": {},\n",
                "  \"clock_rate\": {},\n",
                "  \"video_kbps\": {},\n",
                "  \"elapsed_ms\": {},\n",
                "  \"output_bytes\": {}\n",
                "}}"
            ),
            escape_json(&self.output),
            self.render_width,
            self.render_height,
            self.output_width,
            self.output_height,
            self.fps,
            self.frame_count,
            self.duration_ms,
            self.clock_rate,
            self.video_kbps,
            self.elapsed_ms,
            self.output_bytes
        )
    }
}

impl RenderVideoResult {
    pub fn to_json(&self) -> String {
        let audio = self
            .audio
            .as_ref()
            .map(|path| format!("\"{}\"", escape_json(path)))
            .unwrap_or_else(|| "null".to_string());
        format!(
            concat!(
                "{{\n",
                "  \"output\": \"{}\",\n",
                "  \"audio\": {},\n",
                "  \"render_width\": {},\n",
                "  \"render_height\": {},\n",
                "  \"output_width\": {},\n",
                "  \"output_height\": {},\n",
                "  \"fps\": {},\n",
                "  \"frame_count\": {},\n",
                "  \"duration_ms\": {},\n",
                "  \"clock_rate\": {},\n",
                "  \"video_kbps\": {},\n",
                "  \"elapsed_ms\": {},\n",
                "  \"output_bytes\": {}\n",
                "}}"
            ),
            escape_json(&self.output),
            audio,
            self.render_width,
            self.render_height,
            self.output_width,
            self.output_height,
            self.fps,
            self.frame_count,
            self.duration_ms,
            self.clock_rate,
            self.video_kbps,
            self.elapsed_ms,
            self.output_bytes
        )
    }
}

impl AutoplayVideoResult {
    pub fn to_json(&self) -> String {
        let audio = self
            .audio
            .as_ref()
            .map(|path| format!("\"{}\"", escape_json(path)))
            .unwrap_or_else(|| "null".to_string());
        format!(
            concat!(
                "{{\n",
                "  \"output\": \"{}\",\n",
                "  \"beatmap\": \"{}\",\n",
                "  \"beatmap_dir\": \"{}\",\n",
                "  \"audio\": {},\n",
                "  \"player_name\": \"{}\",\n",
                "  \"mods\": {},\n",
                "  \"render_width\": {},\n",
                "  \"render_height\": {},\n",
                "  \"output_width\": {},\n",
                "  \"output_height\": {},\n",
                "  \"fps\": {},\n",
                "  \"frame_count\": {},\n",
                "  \"duration_ms\": {},\n",
                "  \"clock_rate\": {},\n",
                "  \"video_kbps\": {},\n",
                "  \"elapsed_ms\": {},\n",
                "  \"output_bytes\": {}\n",
                "}}"
            ),
            escape_json(&self.output),
            escape_json(&self.beatmap),
            escape_json(&self.beatmap_dir),
            audio,
            escape_json(&self.player_name),
            self.mods,
            self.render_width,
            self.render_height,
            self.output_width,
            self.output_height,
            self.fps,
            self.frame_count,
            self.duration_ms,
            self.clock_rate,
            self.video_kbps,
            self.elapsed_ms,
            self.output_bytes
        )
    }
}

fn escape_json(value: &str) -> String {
    value
        .replace('\\', "\\\\")
        .replace('"', "\\\"")
        .replace('\n', "\\n")
        .replace('\r', "\\r")
        .replace('\t', "\\t")
}

fn resolve_audio_path(beatmap_dir: &Path, audio_filename: Option<&str>) -> Option<PathBuf> {
    let filename = audio_filename?;
    let path = Path::new(filename);
    if path.is_absolute()
        || path.components().any(|component| {
            matches!(
                component,
                std::path::Component::ParentDir
                    | std::path::Component::RootDir
                    | std::path::Component::Prefix(_)
            )
        })
    {
        return None;
    }
    let audio_path = beatmap_dir.join(path);
    audio_path.exists().then_some(audio_path)
}

fn default_render_width(output_width: u32) -> u32 {
    if output_width >= 1600 {
        960
    } else if output_width >= 1200 {
        854
    } else {
        output_width
    }
}

fn default_render_height(output_height: u32) -> u32 {
    if output_height >= 900 {
        540
    } else if output_height >= 700 {
        480
    } else {
        output_height
    }
}

fn format_seconds(ms: i32) -> String {
    format!("{:.3}", f64::from(ms) / 1000.0)
}

fn output_duration_with_results_delay(
    explicit_duration_ms: Option<u32>,
    last_object_end_time: Option<i32>,
    start_ms: i32,
    clock_rate: f64,
) -> u32 {
    if let Some(duration_ms) = explicit_duration_ms {
        return output_duration_from_gameplay(duration_ms, clock_rate);
    }

    let render_start_ms = start_ms.max(0) as u32;
    let last_object_end_ms = last_object_end_time
        .map(|time| time.max(0) as u32)
        .unwrap_or(0);
    output_duration_from_gameplay(
        last_object_end_ms
            .saturating_sub(render_start_ms)
            .saturating_add(RESULTS_DISPLAY_DELAY_MS),
        clock_rate,
    )
}

fn audio_filter(input: &str, clock_rate: f64, volume: Option<f64>, output: &str) -> String {
    let mut filters = Vec::new();
    if !is_default_clock_rate(clock_rate) {
        filters.push(format!("atempo={clock_rate:.6}"));
    }
    if let Some(volume) = volume {
        filters.push(format!("volume={volume:.2}"));
    }

    if filters.is_empty() {
        format!("[{input}]anull[{output}]")
    } else {
        format!("[{input}]{}[{output}]", filters.join(","))
    }
}

impl BitrateBudget {
    pub fn new(max_size_mb: u32, audio_kbps: u32) -> Self {
        Self {
            max_size_mb,
            audio_kbps,
        }
    }

    pub fn video_kbps(self, duration_ms: u32) -> u32 {
        if duration_ms == 0 {
            return 0;
        }

        let total_kbits = u64::from(self.max_size_mb) * 1024 * 1024 * 8 / 1000;
        let duration_seconds = u64::from(duration_ms).div_ceil(1000);
        let container_overhead_kbps = 64_u64;
        let total_kbps = total_kbits / duration_seconds;
        total_kbps
            .saturating_sub(u64::from(self.audio_kbps))
            .saturating_sub(container_overhead_kbps)
            .max(250) as u32
    }
}

#[cfg(test)]
mod tests {
    use super::{BitrateBudget, output_duration_with_results_delay};

    #[test]
    fn estimates_video_bitrate_from_size_budget() {
        let bitrate = BitrateBudget::new(50, 128).video_kbps(180_000);
        assert!((2000..=2200).contains(&bitrate));
    }

    #[test]
    fn adds_results_display_delay_after_last_object() {
        assert_eq!(
            output_duration_with_results_delay(None, Some(98_500), 0, 1.0),
            99_500
        );
        assert_eq!(
            output_duration_with_results_delay(None, Some(98_500), 90_000, 1.0),
            9_500
        );
    }

    #[test]
    fn respects_explicit_duration_without_results_delay() {
        assert_eq!(
            output_duration_with_results_delay(Some(15_000), Some(98_500), 0, 1.0),
            15_000
        );
    }
}
